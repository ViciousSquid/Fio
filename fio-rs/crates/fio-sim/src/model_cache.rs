//! What collision reads from model files, kept for the whole process: each
//! model's bounds, its triangles and its simplified collision, read once
//! per version of its files and shared by the editor and every Play
//! session.
//!
//! Python reference: `engine/logic_collision.py`'s module caches
//! (`_MODEL_BOUNDS`, `_MODEL_MESHES`, `_SIMPLE_MESHES`, keyed by
//! `asset_stamp`, an older version of a file dropped when a newer one is
//! read) and `warm_level_collision` (the open map's models read on a
//! background thread, so Play reads none).
//!
//! Each value is keyed by the model's path and its file's
//! [`Stamp`](crate::assets::Stamp) (for simplified collision, the collision
//! file's too), so an edited model or a saved `.collision.json` is read
//! afresh and what was read of the old version is dropped. A value is a
//! slot that is filled once: two threads asking for the same model at once
//! (the background warm and F5) wait for one reading, never read it twice.
//! Every value depends only on the files' bytes, so who fills it, on which
//! core and in which order, cannot change it.
//!
//! [`prefetch`] reads what a list of [`Want`]s needs: the files in turn,
//! then inflating, parsing and simplifying on every core.
//!
//! Rust deviation: no size limits (Python keeps at most 4,096 bounds, 1,024
//! meshes or 256 MiB, 256 simplified meshes, the oldest dropped). Here
//! nothing is dropped but older versions and [`clear`], so nothing is read
//! twice (owner rule, ARCHITECTURE.md).

use std::collections::HashMap;
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use fio_json::Map;
use fio_physics::collision_file as cf;
use fio_physics::model_mesh::{self, ModelMesh, SimpleCollision, SimpleSource};

use crate::assets::{Assets, Deferred, Stamp};
use crate::model_collision::Shape;
use crate::obj_bounds::{model_file_path, Bounds, ModelBounds};

/// What one model's collision needs read (Python's `read_key`, then
/// `_read_for`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Want {
    /// `model_file_path(model_path)`.
    pub path: String,
    pub shape: Shape,
    /// A `prop_physics`: its own box is the model's bounds.
    pub body: bool,
}

impl Want {
    /// `LogicCollision.read_key(thing)`: what building the thing's
    /// collision reads from its model file, or `None` (no model, an
    /// authored `collision_size`, a billboard).
    pub fn of(kind: fio_world::Kind, props: &Map) -> Option<Want> {
        let path = model_file_path(
            &props
                .get("model_path")
                .map(fio_logic::pystr::py_str)
                .unwrap_or_default(),
        );
        if path.is_empty() {
            return None;
        }
        let mode = props
            .get("render_mode")
            .map(fio_logic::pystr::py_str)
            .unwrap_or_else(|| "model".into());
        if mode.to_lowercase() == "billboard" {
            return None;
        }
        let sized = props
            .get("collision_size")
            .and_then(fio_json::Value::as_array)
            .filter(|a| a.len() == 3)
            .is_some_and(|a| {
                a.iter().any(|v| {
                    fio_logic::pystr::py_float_of(v).is_some_and(|f| f != 0.0 && f.is_finite())
                })
            });
        if sized {
            return None;
        }
        let body = kind == fio_world::Kind::PropPhysics
            || props.get("type").and_then(fio_json::Value::as_str) == Some("prop_physics");
        Some(Want {
            path,
            shape: Shape::of(props),
            body,
        })
    }

    /// Every distinct want of `world`'s things, in a fixed order.
    pub fn of_world(world: &fio_world::World) -> Vec<Want> {
        let t = &world.things;
        let mut wants: Vec<Want> =
            fio_par::map_range(t.len(), 512, |r| Want::of(t.kinds[r], &t.props[r]))
                .into_iter()
                .flatten()
                .collect();
        wants.sort_by(|a, b| {
            (&a.path, a.shape as u8, a.body).cmp(&(&b.path, b.shape as u8, b.body))
        });
        wants.dedup();
        wants
    }

    /// Python's `_read_for` reads bounds for `'aabb'` and bodies only;
    /// Rust's scenery build asks every model's bounds (its fallback box),
    /// so they are all read ahead.
    fn bounds(&self) -> bool {
        true
    }
    fn mesh(&self) -> bool {
        self.shape != Shape::Aabb
    }
}

type Slot<V> = Arc<OnceLock<V>>;

/// One cache: a slot per key, the newest key per file location (an older
/// version's slot is dropped when a newer one is made).
struct Table<K, V> {
    slots: HashMap<K, Slot<V>>,
    newest: HashMap<(PathBuf, Option<String>), K>,
}

impl<K, V> Default for Table<K, V> {
    fn default() -> Self {
        Table {
            slots: HashMap::new(),
            newest: HashMap::new(),
        }
    }
}

impl<K: Clone + Eq + Hash, V> Table<K, V> {
    fn slot(&mut self, at: (PathBuf, Option<String>), key: K) -> Slot<V> {
        if let Some(s) = self.slots.get(&key) {
            return s.clone();
        }
        if let Some(old) = self.newest.insert(at, key.clone()) {
            self.slots.remove(&old);
        }
        let s: Slot<V> = Arc::default();
        self.slots.insert(key, s.clone());
        s
    }
}

#[derive(Default)]
struct Tables {
    bounds: Table<(String, Stamp), Option<Bounds>>,
    meshes: Table<(String, Stamp), Option<Arc<ModelMesh>>>,
    simple: Table<(String, Stamp, Option<Stamp>), SimpleCollision>,
}

fn tables() -> std::sync::MutexGuard<'static, Tables> {
    static TABLES: OnceLock<Mutex<Tables>> = OnceLock::new();
    TABLES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn location(s: &Stamp) -> (PathBuf, Option<String>) {
    match s {
        Stamp::File { path, .. } => (path.clone(), None),
        Stamp::Member {
            archive, member, ..
        } => (archive.clone(), Some(member.clone())),
    }
}

/// Values read so far, for measurements and tests: `(bounds, meshes,
/// simplified)` filled.
pub fn counts() -> (usize, usize, usize) {
    let t = tables();
    (
        t.bounds
            .slots
            .values()
            .filter(|s| s.get().is_some())
            .count(),
        t.meshes
            .slots
            .values()
            .filter(|s| s.get().is_some())
            .count(),
        t.simple
            .slots
            .values()
            .filter(|s| s.get().is_some())
            .count(),
    )
}

/// Forget everything read (Settings > Clear Cache, `clear_caches`).
pub fn clear() {
    *tables() = Tables::default();
    crate::placed_cache::clear();
}

// -- bounds -----------------------------------------------------------------

/// The bounds slot of `path` (`None`: neither an OBJ nor a GLB, or no
/// such asset), with where its bytes are.
fn bounds_slot(assets: &mut Assets, path: &str) -> Option<(Slot<Option<Bounds>>, String)> {
    let full = ModelBounds::locate(assets, path)?;
    let stamp = assets.stamp(&full)?;
    let at = location(&stamp);
    Some((tables().bounds.slot(at, (path.to_string(), stamp)), full))
}

/// `compute_model_bounds(model_path)`: the model file's bounds, read once
/// per version of the file.
pub fn bounds(assets: &mut Assets, model_path: &str) -> Option<Bounds> {
    let path = model_file_path(model_path);
    if path.is_empty() {
        return None;
    }
    let (slot, full) = bounds_slot(assets, &path)?;
    if let Some(found) = slot.get() {
        return *found;
    }
    let bytes = assets.bytes(&full);
    *slot.get_or_init(|| bytes.and_then(|b| ModelBounds::parse(&path, &b)))
}

// -- triangles --------------------------------------------------------------

/// `resolved_model_path`: `assets/models/<path>` when that is an asset,
/// else the path as given.
pub fn resolved(assets: &mut Assets, path: &str) -> String {
    let nested = format!("assets/models/{path}");
    if assets.exists(&nested) {
        nested
    } else {
        path.to_string()
    }
}

fn mesh_slot(assets: &mut Assets, path: &str) -> Option<(Slot<Option<Arc<ModelMesh>>>, String)> {
    let full = resolved(assets, path);
    let stamp = assets.stamp(&full)?;
    let at = location(&stamp);
    Some((tables().meshes.slot(at, (path.to_string(), stamp)), full))
}

/// `_model_file_mesh(model_path)`: the model's triangles in its own space,
/// read once per version of the file.
pub fn mesh(assets: &mut Assets, model_path: &str) -> Option<Arc<ModelMesh>> {
    let path = model_file_path(model_path);
    if path.is_empty() {
        return None;
    }
    let (slot, full) = mesh_slot(assets, &path)?;
    if let Some(found) = slot.get() {
        return found.clone();
    }
    let bytes = assets.bytes(&full);
    slot.get_or_init(|| {
        bytes
            .and_then(|b| model_mesh::model_mesh(&path, &b))
            .map(Arc::new)
    })
    .clone()
}

// -- simplified collision ---------------------------------------------------

fn none_simple() -> SimpleCollision {
    SimpleCollision {
        mesh: None,
        source: SimpleSource::None,
        candidate: None,
    }
}

/// The slot of `path`'s simplified collision, with its collision file's
/// path. `None` when the model is not an asset.
fn simple_slot(assets: &mut Assets, path: &str) -> Option<(Slot<SimpleCollision>, String)> {
    let full = resolved(assets, path);
    let stamp = assets.stamp(&full)?;
    let cpath = cf::collision_path_of(&full);
    let cstamp = assets.stamp(&cpath);
    let at = location(&stamp);
    Some((
        tables().simple.slot(at, (path.to_string(), stamp, cstamp)),
        cpath,
    ))
}

/// `load_pieces`: the collision file's pieces (a file that cannot be read
/// is reported and gives none).
fn pieces_of(
    cpath: &str,
    bytes: Option<Vec<u8>>,
) -> Option<Vec<Vec<fio_physics::collision_simplify::V3>>> {
    match bytes.map(|b| cf::parse_pieces(&b)) {
        Some(Ok(p)) => p,
        Some(Err(e)) => {
            eprintln!("[Collision] Cannot read {}: {e}", fio_format::user_files::said(&cpath));
            None
        }
        None => None,
    }
}

/// `_read_simple_mesh`: the pieces when they make a mesh, else the model
/// (`model`, read only then) simplified.
fn read_simple(
    pieces: Option<Vec<Vec<fio_physics::collision_simplify::V3>>>,
    model: impl FnOnce() -> Option<Arc<ModelMesh>>,
) -> SimpleCollision {
    if let Some(p) = pieces.as_deref() {
        let found = model_mesh::simple_collision(Some(p), None);
        if found.source != SimpleSource::None {
            return found;
        }
    }
    model_mesh::simple_collision(None, model().as_deref())
}

/// `simple_collision(model_path)`: read or generated once per version of
/// the model file and of its collision file.
pub fn simple(assets: &mut Assets, model_path: &str) -> SimpleCollision {
    let path = model_file_path(model_path);
    if path.is_empty() {
        return none_simple();
    }
    let Some((slot, cpath)) = simple_slot(assets, &path) else {
        return none_simple();
    };
    if let Some(found) = slot.get() {
        return found.clone();
    }
    let pieces = pieces_of(&cpath, assets.bytes(&cpath));
    if let Some(p) = pieces.as_deref() {
        let found = model_mesh::simple_collision(Some(p), None);
        if found.source != SimpleSource::None {
            return slot.get_or_init(|| found).clone();
        }
    }
    // The model is read only when the pieces make no mesh.
    let model = mesh(assets, &path);
    slot.get_or_init(|| model_mesh::simple_collision(None, model.as_deref()))
        .clone()
}

// -- reading ahead ----------------------------------------------------------

/// Read everything `wants` needs that is not read yet: the files one after
/// another (one archive reader), then inflating, parsing and simplifying
/// on every core. What [`bounds`], [`mesh`] and [`simple`] answer is
/// unchanged; they find it read.
pub fn prefetch(assets: &mut Assets, wants: &[Want]) {
    fio_prof::scope!("model prefetch");
    let paths = |f: fn(&Want) -> bool| {
        let mut v: Vec<&str> = wants
            .iter()
            .filter(|w| f(w))
            .map(|w| w.path.as_str())
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let bounds_paths = paths(Want::bounds);
    let mesh_paths = paths(Want::mesh);
    let simple_paths = paths(|w| w.shape == Shape::Simple);

    // Bounds.
    let jobs: Vec<(String, Slot<Option<Bounds>>, Option<Deferred>)> = bounds_paths
        .iter()
        .filter_map(|p| {
            let (slot, full) = bounds_slot(assets, p)?;
            (slot.get().is_none()).then(|| (p.to_string(), slot, assets.bytes_deferred(&full)))
        })
        .collect();
    fio_par::map_owned(jobs, 2, |(p, slot, raw)| {
        slot.get_or_init(|| {
            raw.and_then(Deferred::finish)
                .and_then(|b| ModelBounds::parse(&p, &b))
        });
    });

    // Triangles (Mesh and Simplified both may read them).
    let jobs: Vec<(String, Slot<Option<Arc<ModelMesh>>>, Option<Deferred>)> = mesh_paths
        .iter()
        .filter_map(|p| {
            let (slot, full) = mesh_slot(assets, p)?;
            (slot.get().is_none()).then(|| (p.to_string(), slot, assets.bytes_deferred(&full)))
        })
        .collect();
    fio_par::map_owned(jobs, 2, |(p, slot, raw)| {
        slot.get_or_init(|| {
            raw.and_then(Deferred::finish)
                .and_then(|b| model_mesh::model_mesh(&p, &b))
                .map(Arc::new)
        });
    });

    // Simplified collision, from the triangles just read.
    type SimpleJob = (
        Slot<SimpleCollision>,
        String,
        Option<Vec<u8>>,
        Option<Arc<ModelMesh>>,
    );
    let jobs: Vec<SimpleJob> = simple_paths
        .iter()
        .filter_map(|p| {
            let (slot, cpath) = simple_slot(assets, p)?;
            if slot.get().is_some() {
                return None;
            }
            let model = mesh(assets, p);
            let bytes = assets.bytes(&cpath);
            Some((slot, cpath, bytes, model))
        })
        .collect();
    fio_par::map_owned(jobs, 2, |(slot, cpath, bytes, model)| {
        slot.get_or_init(|| read_simple(pieces_of(&cpath, bytes), || model));
    });
}

/// `warm_level_collision(things)`: read what `wants` needs on the
/// background pool, without waiting (the editor, as a map opens). Play
/// started meanwhile waits only for the models being read when it asks.
pub fn warm(root: PathBuf, wants: Vec<Want>) {
    if wants.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("fio-model-warm".into())
        .spawn(move || {
            fio_par::background(|| {
                let mut assets = Assets::new(&root);
                prefetch(&mut assets, &wants);
            })
        });
    if let Err(e) = spawned {
        eprintln!("[Collision] model collision not read ahead: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn project() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }

    fn world(map: &str) -> fio_world::World {
        let mut r = fio_entities::Registry::core(fio_entities::EntityEnv::default());
        fio_entities::plugins::register_shipped_plugins(&mut r).unwrap();
        let doc = fio_json::parse_bytes(&fio_format::pack_maps::read(&project().join("maps").join(map)).unwrap())
            .unwrap();
        let mut cx = fio_entities::EntityContext::deterministic();
        let mut ids = fio_format::ids::SeqUuids { next: 0 };
        fio_world::load::load_map(&doc, &r, &mut cx, &mut ids, || "2026-01-01T00:00:00".into())
            .unwrap()
            .0
    }

    /// What each value is, read straight from the files (no cache).
    fn direct(assets: &mut Assets, w: &Want) -> String {
        let bounds = ModelBounds::locate(assets, &w.path)
            .and_then(|full| assets.bytes(&full))
            .and_then(|b| ModelBounds::parse(&w.path, &b));
        let full = resolved(assets, &w.path);
        let model = assets
            .bytes(&full)
            .and_then(|b| model_mesh::model_mesh(&w.path, &b));
        let cpath = cf::collision_path_of(&full);
        let pieces = match assets.bytes(&cpath).map(|b| cf::parse_pieces(&b)) {
            Some(Ok(p)) => p,
            _ => None,
        };
        let mut simple = model_mesh::simple_collision(pieces.as_deref(), model.as_ref());
        if simple.source == SimpleSource::None && pieces.is_some() {
            simple = model_mesh::simple_collision(None, model.as_ref());
        }
        format!("{bounds:?} {model:?} {simple:?}")
    }

    fn cached(assets: &mut Assets, w: &Want) -> String {
        let model = mesh(assets, &w.path).map(|m| (*m).clone());
        format!(
            "{:?} {model:?} {:?}",
            bounds(assets, &w.path),
            simple(assets, &w.path)
        )
    }

    /// Every model of four shipped maps: read ahead on 1 and on 4 threads,
    /// and one by one, the cache answers what the files give.
    #[test]
    fn the_cache_answers_what_the_files_give() {
        for map in [
            "Lift_1970s_Test.json",
            "physics_test.json",
            "DevTest.json",
            "Email_Terminals_Test.json",
        ] {
            let wants: Vec<Want> = Want::of_world(&world(map))
                .into_iter()
                .map(|mut w| {
                    // Ask for everything, whatever the shape.
                    w.shape = Shape::Simple;
                    w.body = true;
                    w
                })
                .collect();
            assert!(!wants.is_empty(), "{map} has models");
            let mut assets = Assets::new(&project());
            let want: Vec<String> = wants.iter().map(|w| direct(&mut assets, w)).collect();
            for threads in [1, 4] {
                let got: Vec<String> = fio_par::with_threads(threads, || {
                    let mut assets = Assets::new(&project());
                    prefetch(&mut assets, &wants);
                    wants.iter().map(|w| cached(&mut assets, w)).collect()
                });
                assert_eq!(got, want, "{map} on {threads} threads");
            }
        }
    }

    /// The same model asked for by two readers at once (the editor's read
    /// ahead and F5): both get the one value.
    #[test]
    fn two_readers_share_one_value() {
        let wants: Vec<Want> = Want::of_world(&world("Lift_1970s_Test.json"))
            .into_iter()
            .map(|mut w| {
                w.shape = Shape::Mesh;
                w
            })
            .collect();
        let read = || {
            let wants = wants.clone();
            std::thread::spawn(move || {
                let mut assets = Assets::new(&project());
                prefetch(&mut assets, &wants);
                wants
                    .iter()
                    .map(|w| mesh(&mut assets, &w.path))
                    .collect::<Vec<_>>()
            })
        };
        let (a, b) = (read(), read());
        let (a, b) = (a.join().unwrap(), b.join().unwrap());
        for (x, y) in a.iter().zip(&b) {
            match (x, y) {
                (Some(x), Some(y)) => assert!(Arc::ptr_eq(x, y)),
                (None, None) => {}
                _ => panic!("the readers disagree"),
            }
        }
    }

    /// An edited model, or a collision file saved or removed, is read
    /// afresh; the older version is dropped.
    #[test]
    fn a_changed_file_is_read_again() {
        let root = std::env::temp_dir().join(format!("fio-model-cache-{}", std::process::id()));
        let models = root.join("assets/models");
        std::fs::create_dir_all(&models).unwrap();
        let obj = models.join("cache_test_box.obj");
        let cube = |s: f64| {
            let mut t = String::new();
            for v in 0..8 {
                let c = |b: usize| if v & b != 0 { s } else { 0.0 };
                t += &format!("v {} {} {}\n", c(4), c(2), c(1));
            }
            t += "f 1 2 4 3\nf 5 7 8 6\nf 1 5 6 2\nf 3 4 8 7\nf 1 3 7 5\nf 2 6 8 4\n";
            t
        };
        std::fs::write(&obj, cube(10.0)).unwrap();
        let mut assets = Assets::new(&root);
        let path = "cache_test_box.obj";
        let first = bounds(&mut assets, path).unwrap();
        let m1 = mesh(&mut assets, path).unwrap();
        assert!(
            Arc::ptr_eq(&m1, &mesh(&mut assets, path).unwrap()),
            "unchanged: kept"
        );
        std::fs::write(&obj, cube(20.0) + "# bigger\n").unwrap();
        let second = bounds(&mut assets, path).unwrap();
        assert_ne!(first, second);
        let m2 = mesh(&mut assets, path).unwrap();
        assert!(!Arc::ptr_eq(&m1, &m2) && *m1 != *m2);
        {
            let t = tables();
            let mine = |k: &(String, Stamp)| k.0 == path;
            assert_eq!(
                t.meshes.slots.keys().filter(|k| mine(k)).count(),
                1,
                "the old version is dropped"
            );
        }
        // A collision file saved, then removed.
        let without = simple(&mut assets, path).source;
        assert_ne!(without, SimpleSource::File);
        let cfile = models.join("cache_test_box.collision.json");
        let piece: Vec<String> = (0..8)
            .map(|v| {
                let c = |b: usize| if v & b != 0 { 5.0 } else { 0.0 };
                format!("[{}, {}, {}]", c(4), c(2), c(1))
            })
            .collect();
        std::fs::write(
            &cfile,
            format!(
                r#"{{"version": 1, "pieces": [{{"points": [{}]}}]}}"#,
                piece.join(", ")
            ),
        )
        .unwrap();
        assert_eq!(simple(&mut assets, path).source, SimpleSource::File);
        std::fs::remove_file(&cfile).unwrap();
        assert_eq!(simple(&mut assets, path).source, without);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Play on a map read cold and on the same map read from the cache:
    /// the same world after a second of ticks.
    #[test]
    fn play_is_the_same_cold_or_warm() {
        let run = || {
            let mut w = world("physics_test.json");
            let mut s = crate::session::PlaySession::start_in(&mut w, &project()).unwrap();
            for _ in 0..60 {
                s.tick(&mut w, Default::default());
            }
            let t = &w.things;
            let state: Vec<String> = (0..t.len())
                .map(|r| format!("{:?} {:?}", t.pos[r], t.props[r].get("rotation")))
                .collect();
            s.stop(&mut w);
            state
        };
        assert_eq!(run(), run());
    }
}

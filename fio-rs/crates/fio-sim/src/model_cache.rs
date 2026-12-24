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
//! Each value is keyed by the model file's
//! [`Stamp`](crate::assets::Stamp) (for simplified collision, the collision
//! file's too), so an edited model or a saved `.collision.json` is read
//! afresh and what was read of the old version is dropped. A value is a
//! slot that is filled once: two threads asking for the same model at once
//! (the background warm and F5) wait for one reading, never read it twice.
//! Every value depends only on the files' bytes, so who fills it, on which
//! core and in which order, cannot change it.
//!
//! The files themselves are read through [`crate::model_file`], which the
//! renderer's loader reads them through too: a model wanted for its
//! triangles is parsed whole, once for all of them, and its bounds come of
//! that; one wanted for its bounds alone, that no one else is reading, is
//! only looked through for them.
//!
//! [`prefetch`] reads what a list of [`Want`]s needs: the files in turn,
//! then inflating, parsing and simplifying on every core.
//!
//! Rust deviation: no size limits (Python keeps at most 4,096 bounds, 1,024
//! meshes or 256 MiB, 256 simplified meshes, the oldest dropped). Here
//! nothing is dropped but older versions and [`clear`], so nothing is read
//! twice (owner rule, ARCHITECTURE.md).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use fio_json::Map;
use fio_physics::collision_file as cf;
use fio_physics::model_mesh::{self, ModelMesh, SimpleCollision, SimpleSource};

use crate::assets::{Assets, Deferred, Stamp};
use crate::model_collision::Shape;
use crate::model_file::{self, Reader, Reading};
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

    /// Whether its triangles are read. (Python's `_read_for` reads bounds
    /// for `'aabb'` and bodies only; Rust's scenery build asks every
    /// model's bounds, its fallback box, so they are all read ahead.)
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
    bounds: Table<Stamp, Option<Bounds>>,
    meshes: Table<Stamp, Option<Arc<ModelMesh>>>,
    simple: Table<(Stamp, Option<Stamp>), SimpleCollision>,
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

/// A slot, the file its value is read from and that file's version.
struct Place<V> {
    slot: Slot<V>,
    file: String,
    stamp: Stamp,
}

/// The bounds slot of `path` (`None`: neither an OBJ nor a GLB, or no
/// such asset).
fn bounds_place(assets: &mut Assets, path: &str) -> Option<Place<Option<Bounds>>> {
    let file = ModelBounds::locate(assets, path)?;
    let stamp = assets.stamp(&file)?;
    let slot = tables().bounds.slot(location(&stamp), stamp.clone());
    Some(Place { slot, file, stamp })
}

/// Keep the bounds of a model parsed whole, for whoever asks next.
fn note_bounds(file: &Reading) {
    let bounds = file.parsed().bounds;
    if bounds.is_some() {
        let stamp = file.stamp();
        let slot = tables().bounds.slot(location(stamp), stamp.clone());
        let _ = slot.set(bounds);
    }
}

/// The models whose triangles the open map collides with ([`want`]).
fn wanted() -> std::sync::MutexGuard<'static, HashSet<String>> {
    static WANTED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    WANTED
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// A map is opened with these wants: whoever parses one of its models, the
/// renderer first of all, makes what collision needs of it too ([`note`]).
pub fn want(wants: &[Want]) {
    let meshes = wants.iter().filter(|w| w.mesh()).map(|w| w.path.clone());
    *wanted() = meshes.collect();
}

/// The renderer has parsed a model, and will drop it: keep its bounds and,
/// where the open map collides with them, its triangles.
pub fn note(file: &Reading) {
    note_bounds(file);
    let path = file.path();
    let short = path.strip_prefix("assets/models/").unwrap_or(path);
    let collides = {
        let w = wanted();
        w.contains(path) || w.contains(short)
    };
    if collides && model_mesh::is_model(path) {
        let stamp = file.stamp();
        let slot = tables().meshes.slot(location(stamp), stamp.clone());
        slot.get_or_init(|| file.parsed().mesh().map(Arc::new));
    }
}

/// `compute_model_bounds(model_path)`: the model file's bounds, read once
/// per version of the file.
pub fn bounds(assets: &mut Assets, model_path: &str) -> Option<Bounds> {
    let path = model_file_path(model_path);
    if path.is_empty() {
        return None;
    }
    let at = bounds_place(assets, &path)?;
    if let Some(found) = at.slot.get() {
        return *found;
    }
    if model_file::is_open(&at.stamp) {
        let file = model_file::open_as(&at.file, at.stamp, Reader::Collision);
        file.read(assets);
        return *at.slot.get_or_init(|| file.parsed().bounds);
    }
    let bytes = assets.bytes(&at.file);
    *at.slot
        .get_or_init(|| bytes.and_then(|b| ModelBounds::parse(&path, &b)))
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

/// The slot of `path`'s triangles (`None`: a file of another kind has
/// none, or no such asset).
fn mesh_place(assets: &mut Assets, path: &str) -> Option<Place<Option<Arc<ModelMesh>>>> {
    if !model_mesh::is_model(path) {
        return None;
    }
    let file = resolved(assets, path);
    let stamp = assets.stamp(&file)?;
    let slot = tables().meshes.slot(location(&stamp), stamp.clone());
    Some(Place { slot, file, stamp })
}

/// `_model_file_mesh(model_path)`: the model's triangles in its own space,
/// read once per version of the file.
pub fn mesh(assets: &mut Assets, model_path: &str) -> Option<Arc<ModelMesh>> {
    let path = model_file_path(model_path);
    if path.is_empty() {
        return None;
    }
    let at = mesh_place(assets, &path)?;
    if let Some(found) = at.slot.get() {
        return found.clone();
    }
    let file = model_file::open_as(&at.file, at.stamp, Reader::Collision);
    file.read(assets);
    note_bounds(&file);
    at.slot
        .get_or_init(|| file.parsed().mesh().map(Arc::new))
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
    Some((tables().simple.slot(at, (stamp, cstamp)), cpath))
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
            eprintln!(
                "[Collision] Cannot read {}: {e}",
                fio_format::user_files::said(&cpath)
            );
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

/// What one model still needs read, and the file held for it.
#[derive(Default)]
struct Job {
    path: String,
    bounds: Option<Slot<Option<Bounds>>>,
    mesh: Option<Slot<Option<Arc<ModelMesh>>>>,
    /// Its simplified collision, and its collision file: the path and what
    /// it holds.
    simple: Option<(Slot<SimpleCollision>, String, Option<Vec<u8>>)>,
    /// The model file, to be parsed whole.
    file: Option<Reading>,
    /// Its bytes, to be looked through for its bounds alone.
    bytes: Option<Deferred>,
}

impl Job {
    /// What `path` needs that is not read yet; `None`: nothing. `whole`:
    /// the file is parsed for the renderer anyway.
    fn of(assets: &mut Assets, path: &str, shape: (bool, bool), whole: bool) -> Option<Job> {
        let (mesh, simple) = shape;
        let mut job = Job::default();
        let mut file = None;
        if let Some(at) = bounds_place(assets, path).filter(|at| at.slot.get().is_none()) {
            job.bounds = Some(at.slot);
            file = Some((at.file, at.stamp, whole));
        }
        if mesh {
            if let Some(at) = mesh_place(assets, path).filter(|at| at.slot.get().is_none()) {
                job.mesh = Some(at.slot);
                file = Some((at.file, at.stamp, true));
            }
        }
        if simple {
            job.simple = simple_slot(assets, path)
                .filter(|(slot, _)| slot.get().is_none())
                .map(|(slot, cpath)| {
                    let bytes = assets.bytes(&cpath);
                    (slot, cpath, bytes)
                });
        }
        if let Some((file, stamp, whole)) = file {
            if whole || model_file::is_open(&stamp) {
                job.file = Some(model_file::open_as(&file, stamp, Reader::Collision));
            } else {
                job.bytes = assets.bytes_deferred(&file);
            }
        } else if job.simple.is_none() {
            return None;
        }
        job.path = path.to_string();
        Some(job)
    }

    /// Inflate, parse and simplify it. `read`: its triangles, where they
    /// were read before.
    fn finish(self, read: Option<Arc<ModelMesh>>) {
        if let Some(file) = &self.file {
            note_bounds(file);
        }
        if let Some(slot) = self.bounds {
            slot.get_or_init(|| match &self.file {
                Some(file) => file.parsed().bounds,
                None => {
                    let bytes = self.bytes.and_then(Deferred::finish);
                    bytes.and_then(|b| ModelBounds::parse(&self.path, &b))
                }
            });
        }
        let model = match (&self.mesh, &self.file) {
            (Some(slot), Some(file)) => slot
                .get_or_init(|| file.parsed().mesh().map(Arc::new))
                .clone(),
            _ => read,
        };
        // The parsed form is done with before the slowest part.
        drop(self.file);
        if let Some((slot, cpath, bytes)) = self.simple {
            slot.get_or_init(|| read_simple(pieces_of(&cpath, bytes), || model));
        }
    }
}

/// Read everything `wants` needs that is not read yet: the files one after
/// another (one archive reader), then inflating, parsing and simplifying
/// on every core. What [`bounds`], [`mesh`] and [`simple`] answer is
/// unchanged; they find it read.
pub fn prefetch(assets: &mut Assets, wants: &[Want]) {
    read_ahead(assets, wants, false, || {});
}

/// [`prefetch`]; `drawn`: the renderer reads the same models. `taken` is
/// called when every file is held.
fn read_ahead(assets: &mut Assets, wants: &[Want], drawn: bool, taken: impl FnOnce()) {
    fio_prof::scope!("model prefetch");
    // Each model once: whether its triangles are wanted, and simplified.
    let mut models: BTreeMap<&str, (bool, bool)> = BTreeMap::new();
    for w in wants {
        let shape = models.entry(&w.path).or_default();
        shape.0 |= w.mesh();
        shape.1 |= w.shape == Shape::Simple;
    }
    let jobs: Vec<Job> = models
        .into_iter()
        .filter_map(|(path, shape)| Job::of(assets, path, shape, drawn))
        .collect();
    taken();
    let jobs: Vec<(Job, Option<Arc<ModelMesh>>)> = jobs
        .into_iter()
        .map(|job| {
            if let Some(file) = &job.file {
                file.read(assets);
            }
            let read =
                (job.simple.is_some() && job.mesh.is_none()).then(|| mesh(assets, &job.path));
            (job, read.flatten())
        })
        .collect();
    fio_par::map_owned(jobs, 2, |(job, read)| job.finish(read));
}

/// `warm_level_collision(things)`: read what `wants` needs on the
/// background pool, without waiting (the editor, as a map opens). Play
/// started meanwhile waits only for the models being read when it asks.
/// The map is drawn too, by a loader that reads the same models at the same
/// time: each file is parsed for both ([`model_file::expect`]). To be called
/// before the renderer sees the map, or what it has read by then is parsed
/// again.
pub fn warm(root: PathBuf, wants: Vec<Want>) {
    if wants.is_empty() {
        return;
    }
    want(&wants);
    model_file::expect();
    let spawned = std::thread::Builder::new()
        .name("fio-model-warm".into())
        .spawn(move || {
            fio_par::background(|| {
                let mut assets = Assets::new(&root);
                read_ahead(&mut assets, &wants, true, model_file::all_taken);
            })
        });
    if let Err(e) = spawned {
        model_file::all_taken();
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
        let doc = fio_json::parse_bytes(
            &fio_format::pack_maps::read(&project().join("maps").join(map)).unwrap(),
        )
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
            let mine = |k: &Stamp| location(k).0.ends_with(path);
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

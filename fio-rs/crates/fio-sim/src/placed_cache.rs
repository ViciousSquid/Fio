//! Placed model triangles, kept between Play sessions: a Prop's model put
//! where the Prop stands (`compute_model_collision_mesh`), and what Play
//! works out from that — a body's height columns (`MeshColumns`) or a
//! scenery proxy's triangle boxes (`MeshShape`) — worked out once for each
//! model, place and turn, and found again by the next F5.
//!
//! Python reference: `engine/logic_collision.py::_placed_mesh` (a
//! session's placed meshes, per thing; made again at every Play start).
//!
//! An entry is keyed by the source mesh it places (the model's triangles or
//! its simplified collision, as [`crate::model_cache`] holds them, by
//! address; the entry holds the mesh, so the address cannot be reused while
//! the entry lives), the Prop's position and its basis (rotation and scale),
//! all bit for bit. A changed model file gives a new source mesh, and so a
//! new key; a moved or turned Prop gives a new key. Each derived value is a
//! slot filled once, from the source alone, so it is the same whoever fills
//! it, on whichever core.
//!
//! Only Play's start keeps what it places (`keep`): a thing placed while
//! Play runs (a spawn, debris) uses an entry there is but adds none, so a
//! long session does not grow the cache. [`sweep`], after a start, drops
//! what that start did not use: the cache holds one session's worth.
//!
//! Rust deviation (no change to any result): Python places every Prop again
//! at each Play start.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use fio_physics::collision_file::Mat3;
use fio_physics::collision_simplify::SimpleMesh;
use fio_physics::mesh::{MeshShape, Tri};
use fio_physics::mesh_columns::MeshColumns;
use fio_physics::model_mesh::{ModelMesh, PlacedMesh};

/// The mesh an entry places.
#[derive(Clone)]
pub enum Source {
    /// The model's own triangles (`Mesh`, or `Simple` with no simplified
    /// mesh).
    Model(Arc<ModelMesh>),
    /// The simplified collision mesh (`Simple`).
    Simple(Arc<SimpleMesh>),
}

impl Source {
    fn id(&self) -> (u8, usize) {
        match self {
            Source::Model(m) => (0, Arc::as_ptr(m) as usize),
            Source::Simple(m) => (1, Arc::as_ptr(m) as usize),
        }
    }

    fn place(&self, pos: [f64; 3], basis: &Mat3) -> Option<PlacedMesh> {
        match self {
            Source::Model(m) => PlacedMesh::of_model(m, pos, basis),
            Source::Simple(m) => PlacedMesh::place(&m.vertices, &m.triangles, pos, basis),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    source: (u8, usize),
    pos: [u64; 3],
    basis: [[u64; 3]; 3],
}

/// One placed model: the source and where it is, and what is worked out
/// from them, each when first asked.
pub struct Entry {
    source: Source,
    pos: [f64; 3],
    basis: Mat3,
    columns: OnceLock<Option<Arc<MeshColumns>>>,
    shape: OnceLock<Option<Arc<MeshShape>>>,
    used: AtomicU64,
}

/// What [`fill`] works out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    /// A body's height columns ([`Entry::columns`]).
    Columns,
    /// A scenery proxy's shape ([`Entry::shape`]).
    Shape,
}

impl Entry {
    fn new(source: Source, pos: [f64; 3], basis: Mat3) -> Entry {
        Entry {
            source,
            pos,
            basis,
            columns: OnceLock::new(),
            shape: OnceLock::new(),
            used: AtomicU64::new(0),
        }
    }

    /// The placed triangles (made afresh: an entry keeps only what is
    /// worked out from them).
    pub fn placed(&self) -> Option<PlacedMesh> {
        self.source.place(self.pos, &self.basis)
    }

    /// `MeshColumns::prepare` of the placed corners: a body's mesh
    /// (`register_body`'s `_mesh`).
    pub fn columns(&self) -> Option<Arc<MeshColumns>> {
        self.columns
            .get_or_init(|| {
                self.placed()
                    .and_then(|p| MeshColumns::prepare(p.corners.iter()))
                    .map(Arc::new)
            })
            .clone()
    }

    /// The placed triangles with their normals and boxes: a scenery
    /// proxy's (`build_model_collision_brushes`' `'mesh'` proxy).
    pub fn shape(&self) -> Option<Arc<MeshShape>> {
        self.shape
            .get_or_init(|| {
                let p = self.placed()?;
                let tris: Vec<Tri> = p.corners.into_iter().zip(p.normals).collect();
                MeshShape::new(tris).map(Arc::new)
            })
            .clone()
    }

    fn form(&self, form: Form) {
        match form {
            Form::Columns => drop(self.columns()),
            Form::Shape => drop(self.shape()),
        }
    }
}

#[derive(Default)]
struct Cache {
    entries: HashMap<Key, Arc<Entry>>,
    /// Bumped by each [`sweep`]; an entry's `used` is the epoch it was
    /// last asked for in.
    epoch: u64,
}

fn cache() -> std::sync::MutexGuard<'static, Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// The entry for `source` at `pos`, turned by `basis`: the one kept when
/// there is one, else a new one, kept when `keep` (Play's start).
pub fn entry(source: Source, pos: [f64; 3], basis: &Mat3, keep: bool) -> Arc<Entry> {
    cache().entry(source, pos, basis, keep)
}

/// Work out `form` of every entry not worked out yet, on every core.
pub fn fill<'a>(entries: impl IntoIterator<Item = &'a Arc<Entry>>, form: Form) {
    let todo: Vec<&Arc<Entry>> = entries
        .into_iter()
        .filter(|e| match form {
            Form::Columns => e.columns.get().is_none(),
            Form::Shape => e.shape.get().is_none(),
        })
        .collect();
    fio_prof::scope!("placed meshes");
    fio_par::map(&todo, 4, |e| e.form(form));
}

/// Drop the entries not asked for since the last sweep (after a Play
/// start: what it did not place is no longer where it was).
pub fn sweep() {
    cache().sweep();
}

impl Cache {
    fn entry(&mut self, source: Source, pos: [f64; 3], basis: &Mat3, keep: bool) -> Arc<Entry> {
        let key = Key {
            source: source.id(),
            pos: pos.map(f64::to_bits),
            basis: basis.map(|r| r.map(f64::to_bits)),
        };
        let epoch = self.epoch;
        if let Some(e) = self.entries.get(&key) {
            e.used.store(epoch, Ordering::Relaxed);
            return e.clone();
        }
        let e = Arc::new(Entry::new(source, pos, *basis));
        e.used.store(epoch, Ordering::Relaxed);
        if keep {
            self.entries.insert(key, e.clone());
        }
        e
    }

    fn sweep(&mut self) {
        let epoch = self.epoch;
        self.entries
            .retain(|_, e| e.used.load(Ordering::Relaxed) == epoch);
        self.epoch += 1;
    }
}

/// Entries kept, for measurements and tests.
pub fn count() -> usize {
    cache().entries.len()
}

/// Forget every entry (with [`crate::model_cache::clear`]).
pub fn clear() {
    cache().entries.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::Assets;
    use crate::model_collision::{ModelCollision, Shape};
    use std::path::{Path, PathBuf};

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

    /// Every Mesh / Simplified model of two shipped maps (and each as the
    /// other shape): what an entry works out, on 1 and on 4 threads, kept
    /// or not (and so found worked out by an earlier ask), is what placing
    /// the model afresh gives.
    #[test]
    fn an_entry_gives_what_placing_afresh_gives() {
        for map in ["Lift_1970s_Test.json", "Email_Terminals_Test.json"] {
            let w = world(map);
            let mut assets = Assets::new(&project());
            let mut mc = ModelCollision::default();
            let t = &w.things;
            let mut seen = 0;
            for r in 0..t.len() {
                let Some(path) = t.props[r].get("model_path").filter(|v| v.truthy()) else {
                    continue;
                };
                let path = fio_logic::pystr::py_str(path);
                for shape in [Shape::Mesh, Shape::Simple] {
                    let pos = t.pos[r].to_array();
                    let props = &t.props[r];
                    // Placed here, without the cache.
                    let basis = fio_physics::collision_file::PropFrame::of(pos, props).basis;
                    let simple = (shape == Shape::Simple)
                        .then(|| mc.simple(&mut assets, &path).mesh)
                        .flatten();
                    let fresh = match simple {
                        Some(m) => PlacedMesh::place(&m.vertices, &m.triangles, pos, &basis),
                        None => mc
                            .model(&mut assets, &path)
                            .and_then(|m| PlacedMesh::of_model(&m, pos, &basis)),
                    };
                    let want_cols = fresh
                        .as_ref()
                        .and_then(|p| MeshColumns::prepare(p.corners.iter()));
                    let want_shape = fresh.as_ref().and_then(|p| {
                        MeshShape::new(
                            p.corners
                                .iter()
                                .copied()
                                .zip(p.normals.iter().copied())
                                .collect(),
                        )
                    });
                    for (threads, keep) in [(1, false), (4, false), (1, true), (4, true)] {
                        mc.keep_placed = keep;
                        let e = mc.placed_entry(&mut assets, &path, shape, pos, props);
                        mc.keep_placed = false;
                        let Some(e) = e else {
                            assert!(fresh.is_none());
                            continue;
                        };
                        // A kept entry may be found already worked out.
                        fio_par::with_threads(threads, || {
                            fill([&e], Form::Columns);
                            fill([&e], Form::Shape);
                        });
                        assert_eq!(e.placed(), fresh, "{map} row {r}");
                        assert_eq!(e.columns().as_deref(), want_cols.as_ref(), "{map} row {r}");
                        assert_eq!(e.shape().as_deref(), want_shape.as_ref(), "{map} row {r}");
                        // (Whether it is found again is not asked here:
                        // other tests' Play starts sweep the process's
                        // cache. `a_moved_prop_is_another_entry` asks it
                        // of a cache of its own.)
                        seen += 1;
                    }
                }
            }
            assert!(seen > 0, "{map} has placed models");
        }
    }

    /// A kept entry is found again; a moved or turned Prop is another
    /// entry; one not kept is not found.
    #[test]
    fn a_moved_prop_is_another_entry() {
        let m = Arc::new(ModelMesh {
            vertices: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            triangles: vec![[0, 1, 2]],
        });
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        // A cache of its own: other tests' Play starts sweep the process's.
        let mut c = Cache::default();
        let mut entry = |s, p, b: &Mat3, k| c.entry(s, p, b, k);
        let a = entry(Source::Model(m.clone()), [5.0, 0.0, 0.0], &id, true);
        let b = entry(Source::Model(m.clone()), [5.0, 0.0, 0.0], &id, true);
        assert!(Arc::ptr_eq(&a, &b));
        let moved = entry(Source::Model(m.clone()), [6.0, 0.0, 0.0], &id, true);
        assert!(!Arc::ptr_eq(&a, &moved));
        let turned = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
        assert!(!Arc::ptr_eq(
            &a,
            &entry(Source::Model(m.clone()), [5.0, 0.0, 0.0], &turned, true)
        ));
        let loose = entry(Source::Model(m.clone()), [7.0, 0.0, 0.0], &id, false);
        let other = entry(Source::Model(m.clone()), [7.0, 0.0, 0.0], &id, false);
        assert!(!Arc::ptr_eq(&loose, &other));
        assert_eq!(
            a.shape().unwrap().bounds,
            ([5.0, 0.0, 0.0], [6.0, 0.0, 1.0])
        );
        assert_eq!(
            moved.shape().unwrap().bounds,
            ([6.0, 0.0, 0.0], [7.0, 0.0, 1.0])
        );
    }

    /// A sweep keeps what was asked for since the one before, no more.
    #[test]
    fn a_sweep_drops_what_the_last_start_did_not_use() {
        let m = Arc::new(ModelMesh::default());
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mut c = Cache::default();
        let ask = |c: &mut Cache, x: f64| {
            let key = Key {
                source: (0, Arc::as_ptr(&m) as usize),
                pos: [x.to_bits(), 0, 0],
                basis: [[0; 3]; 3],
            };
            let epoch = c.epoch;
            let e = c.entries.entry(key).or_insert_with(|| {
                Arc::new(Entry::new(Source::Model(m.clone()), [x, 0.0, 0.0], id))
            });
            e.used.store(epoch, Ordering::Relaxed);
        };
        ask(&mut c, 1.0);
        ask(&mut c, 2.0);
        c.sweep();
        assert_eq!(c.entries.len(), 2);
        ask(&mut c, 2.0);
        ask(&mut c, 3.0);
        c.sweep();
        assert_eq!(c.entries.len(), 2, "1.0 was not asked for");
        c.sweep();
        assert!(c.entries.is_empty());
    }

    /// A map's Play, started with nothing kept and again with everything
    /// kept, is the same world after a second of ticks.
    #[test]
    fn play_is_the_same_with_placed_meshes_kept() {
        let run = |cold: bool| {
            if cold {
                clear();
            }
            let mut w = world("Lift_1970s_Test.json");
            let mut s = crate::session::PlaySession::start_in(&mut w, &project()).unwrap();
            let meshes: Vec<String> = s
                .meshes
                .proxies
                .iter()
                .map(|p| format!("{:?} {:?}", p.source, p.shape))
                .collect();
            for _ in 0..60 {
                s.tick(&mut w, Default::default());
            }
            let t = &w.things;
            let state: Vec<String> = (0..t.len())
                .map(|r| format!("{:?} {:?}", t.pos[r], t.props[r].get("rotation")))
                .collect();
            s.stop(&mut w);
            (meshes, state)
        };
        let cold = run(true);
        assert!(!cold.0.is_empty(), "Lift has mesh proxies");
        assert_eq!(cold, run(false));
    }
}

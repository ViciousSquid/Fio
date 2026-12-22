//! A play session's model collision geometry, read once per model: the
//! model file's triangles, its simplified collision, and a Prop's placed
//! mesh.
//!
//! Python reference: `engine/logic_collision.py::LogicCollision`
//! (`_model_file_mesh` / `_read_model_file_mesh`, `simple_mesh` /
//! `simple_collision` / `_read_simple_mesh`, `_placed_mesh`,
//! `compute_model_collision_mesh`) and `engine/collision_file.py`
//! (`resolved_model_path`, `collision_path`, `load_pieces`). The parsing
//! and the geometry are `fio_physics::{model_mesh, collision_simplify,
//! collision_file}`; this is where they meet the session's assets.
//!
//! What is read from the model files is kept for the whole process, per
//! version of each file, as Python's module caches keep it
//! (`crate::model_cache`); a session keeps its own answers by path on top
//! (a model file does not change during Play). Reading ahead
//! ([`ModelCollision::prefetch`]) reads the files one after another and
//! parses and simplifies them on every core.
//!
//! [`scenery`] is `build_model_collision_brushes` for the models that are
//! not bodies: the solid scenery the player (and the grid's other readers)
//! collide with, built once at Play start.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use fio_geometry::brush::Solver;
use fio_json::{Map, Value};
use fio_logic::pystr::{py_float_of, py_str};
use fio_physics::collision_file::{self as cf, PropFrame};
use fio_physics::grid::{collider_from_record, scenery_handle, Collider};
use fio_physics::mesh::MeshProxy;
use fio_physics::model_mesh::{ModelMesh, PlacedMesh, SimpleCollision};
use fio_world::{Handle, World};

use crate::assets::Assets;
use crate::obj_bounds::{model_file_path, ModelBounds};

/// The Collision Shape a model Prop asks for (`collision_shape`): `aabb`
/// (and anything else), `mesh` or `simple`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Aabb,
    Mesh,
    Simple,
}

impl Shape {
    /// `str(props.get('collision_shape', 'aabb')).lower()`.
    pub fn of(props: &Map) -> Shape {
        let s = props
            .get("collision_shape")
            .map(fio_logic::pystr::py_str)
            .unwrap_or_default()
            .to_lowercase();
        match s.as_str() {
            "mesh" => Shape::Mesh,
            "simple" => Shape::Simple,
            _ => Shape::Aabb,
        }
    }
}

/// The session's cache of model collision geometry.
#[derive(Default)]
pub struct ModelCollision {
    meshes: HashMap<String, Option<Arc<ModelMesh>>>,
    simple: HashMap<String, SimpleCollision>,
    /// Whether what is placed now is kept for the next session (Play's
    /// start, [`crate::placed_cache`]), or only used (Play running).
    pub keep_placed: bool,
}

impl ModelCollision {
    /// `resolved_model_path`: `assets/models/<path>` when that is an
    /// asset, else the path as given.
    pub fn resolved(assets: &mut Assets, path: &str) -> String {
        crate::model_cache::resolved(assets, path)
    }

    /// `_model_file_mesh(model_path)`: from the process's model cache
    /// (`crate::model_cache`), kept for the session.
    pub fn model(&mut self, assets: &mut Assets, model_path: &str) -> Option<Arc<ModelMesh>> {
        let path = model_file_path(model_path);
        if let Some(found) = self.meshes.get(&path) {
            return found.clone();
        }
        let found = crate::model_cache::mesh(assets, &path);
        self.meshes.insert(path, found.clone());
        found
    }

    /// `simple_collision(model_path)`: from the process's model cache,
    /// kept for the session.
    pub fn simple(&mut self, assets: &mut Assets, model_path: &str) -> SimpleCollision {
        let path = model_file_path(model_path);
        if let Some(found) = self.simple.get(&path) {
            return found.clone();
        }
        let found = crate::model_cache::simple(assets, &path);
        self.simple.insert(path, found.clone());
        found
    }

    /// Read the models `wants` names (and, for `Simple`, their simplified
    /// collision) now, into the process's model cache: the files in turn,
    /// their parsing and simplifying on every core
    /// ([`crate::model_cache::prefetch`]). What [`model`](Self::model) and
    /// [`simple`](Self::simple) answer is unchanged.
    pub fn prefetch(&mut self, assets: &mut Assets, wants: &[(String, Shape)]) {
        let wants: Vec<crate::model_cache::Want> = wants
            .iter()
            .filter(|(_, shape)| *shape != Shape::Aabb)
            .map(|(p, shape)| crate::model_cache::Want {
                path: model_file_path(p),
                shape: *shape,
                body: false,
            })
            .collect();
        crate::model_cache::prefetch(assets, &wants);
    }

    /// `_placed_mesh(thing)`: the model's triangles put where the Prop is,
    /// turned and scaled as it is (`compute_model_collision_mesh`), with the
    /// collision shape's choice of triangles (`Simple`: the simplified
    /// collision when there is one); `None` for `Aabb` or no model. The
    /// entry of the process's placed-mesh cache
    /// ([`crate::placed_cache`]): what it works out is worked out once.
    pub fn placed_entry(
        &mut self,
        assets: &mut Assets,
        model_path: &str,
        shape: Shape,
        pos: [f64; 3],
        props: &Map,
    ) -> Option<Arc<crate::placed_cache::Entry>> {
        use crate::placed_cache::{entry, Source};
        if shape == Shape::Aabb || model_file_path(model_path).is_empty() {
            return None;
        }
        let frame = PropFrame::of(pos, props);
        let mut source = None;
        if shape == Shape::Simple {
            source = self.simple(assets, model_path).mesh.map(Source::Simple);
        }
        let source = match source {
            Some(s) => s,
            None => Source::Model(self.model(assets, model_path)?),
        };
        Some(entry(source, pos, &frame.basis, self.keep_placed))
    }

    /// The triangles of [`placed_entry`](Self::placed_entry), placed
    /// afresh.
    pub fn placed(
        &mut self,
        assets: &mut Assets,
        model_path: &str,
        shape: Shape,
        pos: [f64; 3],
        props: &Map,
    ) -> Option<PlacedMesh> {
        self.placed_entry(assets, model_path, shape, pos, props)?
            .placed()
    }
}

/// The solid scenery of a play session: `build_model_collision_brushes`'
/// proxies of the models that are not bodies, in thing order.
#[derive(Default)]
pub struct Scenery {
    /// Each proxy's thing, by its index ([`scenery_handle`]).
    pub things: Vec<Handle>,
    /// The `'aabb'` proxies, as the grid files them.
    pub boxes: Vec<Collider>,
    /// The `'mesh'` proxies (Mesh and Simplified), as the player meets them.
    pub meshes: Vec<MeshProxy>,
    /// Each `'aabb'` proxy's record, by its index (what a brush group or
    /// Rotate turns into a mover: `logic_groups.CarriedModels.carry`, which
    /// adds those of the `'mesh'` ones it carries).
    pub records: Vec<(usize, Map)>,
}

/// NumPy's `(3, 3) @ (3,)` (OpenBLAS `dgemv`) for one row of `m`.
#[inline]
fn gemv_row(a: [f64; 3], v: [f64; 3]) -> f64 {
    a[2].mul_add(v[2], a[0].mul_add(v[0], a[1] * v[1]))
}

/// `model_world_box(bounds, pos, rotation, scale)`: `(centre, size)` of the
/// world box round a model's turned bounds (`None`: the 64-unit cube).
pub fn model_world_box(
    bounds: Option<&([f64; 3], [f64; 3])>,
    pos: [f64; 3],
    rotation: Option<[f64; 3]>,
    scale: [f64; 3],
) -> ([f64; 3], [f64; 3]) {
    let (low, high) = bounds.copied().unwrap_or(([-32.0; 3], [32.0; 3]));
    let basis = cf::model_basis(rotation, scale);
    let mid = [0, 1, 2].map(|k| (low[k] + high[k]) * 0.5);
    let ext = [0, 1, 2].map(|k| (high[k] - low[k]) * 0.5);
    let mut centre = [0.0; 3];
    let mut size = [0.0; 3];
    for i in 0..3 {
        centre[i] = pos[i] + gemv_row(basis[i], mid);
        size[i] = gemv_row(basis[i].map(f64::abs), ext) * 2.0;
    }
    (centre, size)
}

fn floats3(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array().filter(|a| a.len() >= 3)?;
    Some([
        py_float_of(&a[0])?,
        py_float_of(&a[1])?,
        py_float_of(&a[2])?,
    ])
}

/// `_float(rotation[i])` of `model_basis`: unturned when unreadable.
fn rotation_of(props: &Map) -> Option<[f64; 3]> {
    props.get("rotation").and_then(floats3)
}

/// The proxy record Python builds (the keys the grid's classification
/// reads).
pub(crate) fn proxy_record(pos: [f64; 3], size: Vec<Value>, mode: &str) -> Map {
    let mut m = Map::new();
    let f = |v: [f64; 3]| Value::Array(v.iter().map(|x| Value::Float(*x)).collect());
    m.insert("pos", f(pos));
    m.insert("size", Value::Array(size));
    for k in [
        "hidden",
        "is_trigger",
        "is_mover",
        "is_door",
        "is_water",
        "is_fog",
    ] {
        m.insert(k, Value::Bool(false));
    }
    m.insert("_model_collision", Value::Bool(true));
    m.insert("_physics_body", Value::Bool(false));
    m.insert("_passes_through", Value::Bool(false));
    m.insert("_collision_mode", Value::Str(mode.into()));
    m
}

/// Rows from which [`scenery`] works on every core.
const SCENERY_PARALLEL_MIN: usize = 512;

/// `build_model_collision_brushes()` at Play start for the models that are
/// not bodies (physics on: a `prop_physics` with `physics_enabled` is a
/// body, `crate::props`). Left out as Python leaves them out: no model, no
/// collision, a non-finite transform, a billboard without a
/// `collision_size`, a Simplified Prop whose collision is being edited (its
/// pieces' brushes collide). Models carried by a brush group or turning
/// (Rotate) are built here too; `groups::Groups::carry_models` makes their
/// proxies movers (Python's `CarriedModels`). Not ported: Big World's deferral of the far models
/// (`on_play_prepare`; here every model is built at start) and the
/// rebuilds when things come, go or explode (`sync_bodies`). `bounds` and
/// `collision` are read as needed (all at once first).
pub fn scenery(
    world: &World,
    assets: &mut Assets,
    bounds: &mut ModelBounds,
    collision: &mut ModelCollision,
    solver: &dyn Solver,
    cell_size: f64,
) -> Scenery {
    let records = &world.brushes.records;
    let edited: HashSet<String> = fio_par::map(records, SCENERY_PARALLEL_MIN, |b| {
        b.get(cf::PIECE_KEY).filter(|v| v.truthy()).map(py_str)
    })
    .into_iter()
    .flatten()
    .collect();
    let truthy = |props: &Map, k: &str, d: bool| props.get(k).map_or(d, Value::truthy);
    // Which things build, and how (a first pass: every model is read at once).
    struct Want {
        row: usize,
        pos: [f64; 3],
        scale: [f64; 3],
        shape: Shape,
        model_path: String,
        size: Option<Vec<Value>>,
    }
    let t = &world.things;
    let want = |r: usize| -> Option<Want> {
        let props = &t.props[r];
        if !props.get("model_path").is_some_and(Value::truthy) {
            return None;
        }
        let physics = !world.physics_off;
        if physics && &*t.kind[r] == "propphysics" && truthy(props, "physics_enabled", true) {
            return None; // a body (crate::props)
        }
        if truthy(props, "no_collision", false) {
            return None;
        }
        let pos = t.pos[r].to_array();
        let scale = match props.get("scale") {
            None => [1.0; 3],
            Some(v @ (Value::Int(_) | Value::Float(_) | Value::Bool(_))) => match py_float_of(v) {
                Some(f) => [f; 3],
                None => return None,
            },
            Some(v) => match floats3(v) {
                Some(s) => s,
                None => return None,
            },
        };
        if !pos.iter().chain(scale.iter()).all(|v| v.is_finite()) {
            return None;
        }
        let shape = Shape::of(props);
        if shape == Shape::Simple
            && edited.contains(
                &props
                    .get("id")
                    .filter(|v| v.truthy())
                    .map(py_str)
                    .unwrap_or_default(),
            )
        {
            return None;
        }
        let size = props
            .get("collision_size")
            .and_then(Value::as_array)
            .filter(|a| a.len() == 3 && a.iter().any(|v| py_float_of(v).is_some_and(|f| f != 0.0)))
            .cloned();
        if size.is_none() {
            let mode = props
                .get("render_mode")
                .map(py_str)
                .unwrap_or_else(|| "model".into());
            if mode.to_lowercase() == "billboard" {
                return None;
            }
        }
        let model_path = model_file_path(&py_str(props.get("model_path").unwrap()));
        Some(Want {
            row: r,
            pos,
            scale,
            shape,
            model_path,
            size,
        })
    };
    let wants: Vec<Want> = fio_par::map_range(t.len(), SCENERY_PARALLEL_MIN, want)
        .into_iter()
        .flatten()
        .collect();
    bounds.collect();
    for w in &wants {
        bounds.get(assets, &w.model_path);
    }
    bounds.read_asked(assets);
    let meshes: Vec<(String, Shape)> = wants
        .iter()
        .filter(|w| w.size.is_none())
        .map(|w| (w.model_path.clone(), w.shape))
        .collect();
    collision.prefetch(assets, &meshes);

    // The Mesh / Simplified models placed (kept from the last session, or
    // worked out now on every core), then the proxies in thing order.
    collision.keep_placed = true;
    let placed: Vec<Option<Arc<crate::placed_cache::Entry>>> = wants
        .iter()
        .map(|w| {
            (w.size.is_none() && w.shape != Shape::Aabb)
                .then(|| {
                    collision.placed_entry(assets, &w.model_path, w.shape, w.pos, &t.props[w.row])
                })
                .flatten()
        })
        .collect();
    collision.keep_placed = false;
    crate::placed_cache::fill(placed.iter().flatten(), crate::placed_cache::Form::Shape);

    // Each proxy's place, worked out on every core; those that have one are
    // numbered in thing order, then made (again on every core).
    enum Place {
        Box([f64; 3], Vec<Value>),
        Mesh(Arc<fio_physics::mesh::MeshShape>),
    }
    let bounds = &*bounds;
    let jobs: Vec<(Want, Option<Arc<crate::placed_cache::Entry>>)> =
        wants.into_iter().zip(placed).collect();
    let places: Vec<(usize, Handle, Place)> =
        fio_par::map_owned(jobs, SCENERY_PARALLEL_MIN, |(w, placed)| {
            let place = if let Some(size) = w.size {
                Place::Box(w.pos, size)
            } else if let Some(shape) = placed.and_then(|e| e.shape()) {
                Place::Mesh(shape)
            } else {
                let found = bounds.known(&w.model_path);
                let rotation = rotation_of(&t.props[w.row]);
                let (centre, size) = model_world_box(found.as_ref(), w.pos, rotation, w.scale);
                if !centre.iter().chain(size.iter()).all(|v| v.is_finite()) {
                    return None;
                }
                Place::Box(centre, size.iter().map(|v| Value::Float(*v)).collect())
            };
            Some((t.handle(w.row), place))
        })
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, (thing, place))| (i, thing, place))
        .collect();
    let mut out = Scenery {
        things: places.iter().map(|(_, thing, _)| *thing).collect(),
        ..Scenery::default()
    };
    enum Proxy {
        Box(Map, Collider),
        Mesh(MeshProxy),
    }
    let proxies = fio_par::map_owned(places, SCENERY_PARALLEL_MIN, |(i, _, place)| {
        let h = scenery_handle(i);
        let proxy = match place {
            Place::Box(centre, size) => {
                let rec = proxy_record(centre, size, "aabb");
                let passes = fio_geometry::kinds::passes_mask(&rec);
                let c = collider_from_record(h, &rec, solver, None, passes);
                Proxy::Box(rec, c)
            }
            Place::Mesh(shape) => Proxy::Mesh(MeshProxy::of_shape(h, shape, cell_size)),
        };
        (i, proxy)
    });
    for (i, proxy) in proxies {
        match proxy {
            Proxy::Box(rec, c) => {
                out.records.push((i, rec));
                out.boxes.push(c);
            }
            Proxy::Mesh(m) => out.meshes.push(m),
        }
    }
    out
}

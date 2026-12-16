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
//! Python keeps what it read across sessions per file stamp
//! (`_MODEL_MESHES`, `_SIMPLE_MESHES`); here a session reads each model
//! once, keyed by path (a model file does not change during Play), the
//! files one after another and their parsing and simplifying on every core
//! ([`ModelCollision::prefetch`]).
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
use fio_physics::mesh::{MeshProxy, Tri};
use fio_physics::model_mesh::{self, ModelMesh, PlacedMesh, SimpleCollision};
use fio_world::{Handle, World};

use crate::assets::Assets;
use crate::obj_bounds::{model_file_path, ModelBounds};

/// The Collision Shape a model Prop asks for (`collision_shape`): `aabb`
/// (and anything else), `mesh` or `simple`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Aabb,
    Mesh,
    Simple,
}

impl Shape {
    /// `str(props.get('collision_shape', 'aabb')).lower()`.
    pub fn of(props: &Map) -> Shape {
        let s = props.get("collision_shape").map(fio_logic::pystr::py_str).unwrap_or_default().to_lowercase();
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
}

impl ModelCollision {
    /// `resolved_model_path`: `assets/models/<path>` when that is an
    /// asset, else the path as given.
    pub fn resolved(assets: &mut Assets, path: &str) -> String {
        let nested = format!("assets/models/{path}");
        if assets.exists(&nested) {
            nested
        } else {
            path.to_string()
        }
    }

    /// `_model_file_mesh(model_path)`.
    pub fn model(&mut self, assets: &mut Assets, model_path: &str) -> Option<Arc<ModelMesh>> {
        let path = model_file_path(model_path);
        if let Some(found) = self.meshes.get(&path) {
            return found.clone();
        }
        let full = Self::resolved(assets, &path);
        let found = assets.bytes(&full).and_then(|b| model_mesh::model_mesh(&path, &b)).map(Arc::new);
        self.meshes.insert(path, found.clone());
        found
    }

    /// `simple_collision(model_path)`.
    pub fn simple(&mut self, assets: &mut Assets, model_path: &str) -> SimpleCollision {
        let path = model_file_path(model_path);
        if path.is_empty() {
            return SimpleCollision { mesh: None, source: model_mesh::SimpleSource::None, candidate: None };
        }
        if let Some(found) = self.simple.get(&path) {
            return found.clone();
        }
        let cpath = cf::collision_path_of(&Self::resolved(assets, &path));
        let pieces = match assets.bytes(&cpath).map(|b| cf::parse_pieces(&b)) {
            Some(Ok(p)) => p,
            Some(Err(e)) => {
                eprintln!("[Collision] Cannot read {cpath}: {e}");
                None
            }
            None => None,
        };
        let model = if pieces.is_some() { None } else { self.model(assets, &path) };
        let mut found = model_mesh::simple_collision(pieces.as_deref(), model.as_deref());
        if found.source == model_mesh::SimpleSource::None && pieces.is_some() {
            // Pieces that make no mesh: the model's own, simplified.
            let model = self.model(assets, &path);
            found = model_mesh::simple_collision(None, model.as_deref());
        }
        self.simple.insert(path, found.clone());
        found
    }

    /// Read the models `wants` names (and, for `Simple`, their simplified
    /// collision) now: the files in turn, then parsing and simplifying on
    /// every core. What [`model`](Self::model) and
    /// [`simple`](Self::simple) answer is unchanged: each depends only on
    /// the files' bytes.
    pub fn prefetch(&mut self, assets: &mut Assets, wants: &[(String, Shape)]) {
        let mut models: Vec<String> = Vec::new();
        let mut simple: Vec<String> = Vec::new();
        for (path, shape) in wants {
            let path = model_file_path(path);
            if path.is_empty() || *shape == Shape::Aabb {
                continue;
            }
            if !self.meshes.contains_key(&path) {
                models.push(path.clone());
            }
            if *shape == Shape::Simple && !self.simple.contains_key(&path) {
                simple.push(path);
            }
        }
        models.sort();
        models.dedup();
        simple.sort();
        simple.dedup();
        let jobs: Vec<(String, Option<crate::assets::Deferred>)> = models
            .into_iter()
            .map(|p| {
                let full = Self::resolved(assets, &p);
                let raw = assets.bytes_deferred(&full);
                (p, raw)
            })
            .collect();
        let read = fio_par::map_owned(jobs, 2, |(p, raw)| {
            let found = raw.and_then(|r| r.finish()).and_then(|b| model_mesh::model_mesh(&p, &b)).map(Arc::new);
            (p, found)
        });
        self.meshes.extend(read);
        let jobs: Vec<(String, Option<Vec<u8>>, Option<Arc<ModelMesh>>)> = simple
            .into_iter()
            .map(|p| {
                let cpath = cf::collision_path_of(&Self::resolved(assets, &p));
                let file = assets.bytes(&cpath);
                let model = self.meshes.get(&p).cloned().flatten();
                (p, file, model)
            })
            .collect();
        let made = fio_par::map_owned(jobs, 2, |(p, file, model)| {
            let pieces = match file.map(|b| cf::parse_pieces(&b)) {
                Some(Ok(p)) => p,
                Some(Err(_)) => None,
                None => None,
            };
            let mut found = model_mesh::simple_collision(pieces.as_deref(), model.as_deref());
            if found.source == model_mesh::SimpleSource::None && pieces.is_some() {
                found = model_mesh::simple_collision(None, model.as_deref());
            }
            (p, found)
        });
        self.simple.extend(made);
    }

    /// `_placed_mesh(thing, model_path, pos, scale, rot, simple)`: the
    /// model's triangles -- or, for `Simple`, its simplified mesh when it
    /// has a usable one -- where the Prop is. `None` when there are none
    /// (the Prop then collides as its box).
    pub fn placed(&mut self, assets: &mut Assets, model_path: &str, shape: Shape, pos: [f64; 3], props: &Map) -> Option<PlacedMesh> {
        if shape == Shape::Aabb || model_file_path(model_path).is_empty() {
            return None;
        }
        let frame = PropFrame::of(pos, props);
        if shape == Shape::Simple {
            if let Some(mesh) = self.simple(assets, model_path).mesh {
                return PlacedMesh::place(&mesh.vertices, &mesh.triangles, pos, &frame.basis);
            }
        }
        let model = self.model(assets, model_path)?;
        PlacedMesh::of_model(&model, pos, &frame.basis)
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
    Some([py_float_of(&a[0])?, py_float_of(&a[1])?, py_float_of(&a[2])?])
}

/// `_float(rotation[i])` of `model_basis`: unturned when unreadable.
fn rotation_of(props: &Map) -> Option<[f64; 3]> {
    props.get("rotation").and_then(floats3)
}

/// A thing in a group whose brushes have a leader (a mover or door that is
/// not a follower): `logic_groups.carried_entities` -- its collision is
/// carried by the group (not ported: it is left out).
fn carried_things(world: &World) -> HashSet<String> {
    let t = |rec: &Map, k: &str| rec.get(k).is_some_and(Value::truthy);
    let mut found = HashSet::new();
    for rec in &world.brushes.records {
        let name = rec.get("brush_group").filter(|v| v.truthy()).map(py_str).unwrap_or_default();
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        if (t(rec, "is_mover") || t(rec, "is_door")) && !t(rec, "group_follower") {
            found.insert(name.to_string());
        }
    }
    found
}

/// The proxy record Python builds (the keys the grid's classification
/// reads).
fn proxy_record(pos: [f64; 3], size: Vec<Value>, mode: &str) -> Map {
    let mut m = Map::new();
    let f = |v: [f64; 3]| Value::Array(v.iter().map(|x| Value::Float(*x)).collect());
    m.insert("pos", f(pos));
    m.insert("size", Value::Array(size));
    for k in ["hidden", "is_trigger", "is_mover", "is_door", "is_water", "is_fog"] {
        m.insert(k, Value::Bool(false));
    }
    m.insert("_model_collision", Value::Bool(true));
    m.insert("_physics_body", Value::Bool(false));
    m.insert("_passes_through", Value::Bool(false));
    m.insert("_collision_mode", Value::Str(mode.into()));
    m
}

/// `build_model_collision_brushes()` at Play start for the models that are
/// not bodies (physics on: a `prop_physics` with `physics_enabled` is a
/// body, `crate::props`). Left out as Python leaves them out: no model, no
/// collision, a non-finite transform, a billboard without a
/// `collision_size`, a Simplified Prop whose collision is being edited (its
/// pieces' brushes collide). Also left out, not ported: models carried by
/// a brush group or turning (Rotate), which Python's `CarriedModels` makes
/// movers. Not ported either: Big World's deferral of the far models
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
    let edited: HashSet<String> = world
        .brushes
        .records
        .iter()
        .filter_map(|b| b.get(cf::PIECE_KEY).filter(|v| v.truthy()).map(py_str))
        .collect();
    let groups = carried_things(world);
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
    let mut wants: Vec<Want> = Vec::new();
    let t = &world.things;
    for r in 0..t.len() {
        let props = &t.props[r];
        if !props.get("model_path").is_some_and(Value::truthy) {
            continue;
        }
        if &*t.kind[r] == "propphysics" && truthy(props, "physics_enabled", true) {
            continue; // a body (crate::props)
        }
        if truthy(props, "no_collision", false) {
            continue;
        }
        let pos = t.pos[r].to_array();
        let scale = match props.get("scale") {
            None => [1.0; 3],
            Some(v @ (Value::Int(_) | Value::Float(_) | Value::Bool(_))) => match py_float_of(v) {
                Some(f) => [f; 3],
                None => continue,
            },
            Some(v) => match floats3(v) {
                Some(s) => s,
                None => continue,
            },
        };
        if !pos.iter().chain(scale.iter()).all(|v| v.is_finite()) {
            continue;
        }
        let shape = Shape::of(props);
        if shape == Shape::Simple && edited.contains(&props.get("id").filter(|v| v.truthy()).map(py_str).unwrap_or_default()) {
            continue;
        }
        // Carried or turning (not ported).
        let group = props.get("brush_group").filter(|v| v.truthy()).map(py_str).unwrap_or_default();
        let lit_path = &*t.kind[r] == "light" && !props.get("path_target").filter(|v| v.truthy()).map(py_str).unwrap_or_default().trim().is_empty();
        if (groups.contains(group.trim()) && !truthy(props, "parent_mover", false) && !lit_path)
            || truthy(props, "rotate_enabled", false)
        {
            continue;
        }
        let size = props
            .get("collision_size")
            .and_then(Value::as_array)
            .filter(|a| a.len() == 3 && a.iter().any(|v| py_float_of(v).is_some_and(|f| f != 0.0)))
            .cloned();
        if size.is_none() {
            let mode = props.get("render_mode").map(py_str).unwrap_or_else(|| "model".into());
            if mode.to_lowercase() == "billboard" {
                continue;
            }
        }
        let model_path = model_file_path(&py_str(props.get("model_path").unwrap()));
        wants.push(Want { row: r, pos, scale, shape, model_path, size });
    }
    bounds.collect();
    for w in &wants {
        bounds.get(assets, &w.model_path);
    }
    bounds.read_asked(assets);
    let meshes: Vec<(String, Shape)> =
        wants.iter().filter(|w| w.size.is_none()).map(|w| (w.model_path.clone(), w.shape)).collect();
    collision.prefetch(assets, &meshes);

    let mut out = Scenery::default();
    for w in wants {
        let props = &t.props[w.row];
        let i = out.things.len();
        let h = scenery_handle(i);
        let boxed = |centre: [f64; 3], size: Vec<Value>| {
            let rec = proxy_record(centre, size, "aabb");
            collider_from_record(h, &rec, solver, None, fio_geometry::kinds::passes_mask(&rec))
        };
        if let Some(size) = w.size {
            out.boxes.push(boxed(w.pos, size));
            out.things.push(t.handle(w.row));
            continue;
        }
        let rotation = rotation_of(props);
        if w.shape != Shape::Aabb {
            let placed = collision.placed(assets, &w.model_path, w.shape, w.pos, props);
            let tris: Vec<Tri> = placed
                .map(|p| p.corners.iter().zip(&p.normals).map(|(c, n)| (*c, *n)).collect())
                .unwrap_or_default();
            if let Some(proxy) = MeshProxy::new(h, tris, cell_size) {
                out.meshes.push(proxy);
                out.things.push(t.handle(w.row));
                continue;
            }
        }
        let found = bounds.get(assets, &w.model_path);
        let (centre, size) = model_world_box(found.as_ref(), w.pos, rotation, w.scale);
        if !centre.iter().chain(size.iter()).all(|v| v.is_finite()) {
            continue;
        }
        out.boxes.push(boxed(centre, size.iter().map(|v| Value::Float(*v)).collect()));
        out.things.push(t.handle(w.row));
    }
    out
}

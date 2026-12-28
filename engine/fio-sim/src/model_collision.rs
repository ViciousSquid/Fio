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
//! collide with, made at Play start. In a Big World a model far away whose
//! file is needed for it is only noted there ([`Waiting`]) and built when
//! its cell comes near ([`build`], `crate::approach`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use fio_geometry::brush::Solver;
use fio_json::{Map, Value};
use fio_logic::pystr::{py_float_of, py_str};
use fio_physics::collision_file::{self as cf, PropFrame};
use fio_physics::grid::{
    box_collider, collider_from_record, scenery_handle, scenery_index, Collider,
};
use fio_physics::mesh::MeshProxy;
use fio_physics::model_mesh::{ModelMesh, PlacedMesh, SimpleCollision};
use fio_world::{Handle, Kind, World};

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
        if shape == Shape::Aabb || model_file_path(model_path).is_empty() {
            return None;
        }
        let frame = PropFrame::of(pos, props);
        self.placed_at(assets, model_path, shape, pos, &frame.basis)
    }

    /// [`placed_entry`](Self::placed_entry) with the Prop's turn and scale
    /// read already.
    fn placed_at(
        &mut self,
        assets: &mut Assets,
        model_path: &str,
        shape: Shape,
        pos: [f64; 3],
        basis: &cf::Mat3,
    ) -> Option<Arc<crate::placed_cache::Entry>> {
        use crate::placed_cache::{entry, Source};
        if shape == Shape::Aabb || model_file_path(model_path).is_empty() {
            return None;
        }
        let mut source = None;
        if shape == Shape::Simple {
            source = self.simple(assets, model_path).mesh.map(Source::Simple);
        }
        let source = match source {
            Some(s) => s,
            None => Source::Model(self.model(assets, model_path)?),
        };
        Some(entry(source, pos, basis, self.keep_placed))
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
    /// The proxies a brush group or Rotate turns into movers, by index.
    pub carried: Vec<usize>,
    /// The record of each `'aabb'` one of them, by its index
    /// (`logic_groups.CarriedModels.carry` adds those of the `'mesh'`
    /// ones).
    pub records: Vec<(usize, Map)>,
    /// The far ones that need their model's file: not built yet.
    pub waiting: Vec<Waiting>,
}

/// A scenery model whose collision needs its model's file: all that is to
/// be known of the thing, as it was when Play started.
#[derive(Clone, Debug)]
pub struct Waiting {
    /// Its place among the proxies ([`scenery_handle`]).
    pub index: usize,
    /// Where it is authored.
    pub pos: [f64; 3],
    scale: [f64; 3],
    rotation: Option<[f64; 3]>,
    /// Its turn and scale as its triangles are placed (Mesh / Simplified).
    basis: Option<cf::Mat3>,
    shape: Shape,
    model_path: String,
}

impl Waiting {
    /// What is read of its model.
    pub fn want(&self) -> crate::model_cache::Want {
        crate::model_cache::Want {
            path: self.model_path.clone(),
            shape: self.shape,
            body: false,
        }
    }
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

/// A proxy that is known from its record alone, or a model to be read.
enum Found {
    Box(Collider, Option<Map>),
    Model(Waiting),
}

/// The box of an `'aabb'` proxy, `size` round `centre` (no index yet).
fn proxy_box(centre: [f64; 3], size: &[Value], solver: &dyn Solver) -> Collider {
    // Python's rule for a plain box, without its record.
    let plain = |v: &Value| match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    };
    if let [a, b, c] = size {
        if let (Some(a), Some(b), Some(c)) = (plain(a), plain(b), plain(c)) {
            return box_collider(scenery_handle(0), centre, [a, b, c]);
        }
    }
    let rec = proxy_record(centre, size.to_vec(), "aabb");
    let passes = fio_geometry::kinds::passes_mask(&rec);
    collider_from_record(scenery_handle(0), &rec, solver, None, passes)
}

/// Thing row `r`'s part in the scenery, if it has one.
fn found(
    world: &World,
    r: usize,
    edited: &HashSet<String>,
    solver: &dyn Solver,
    carried: &(dyn Fn(Handle, &Map) -> bool + Sync),
) -> Option<(Found, bool)> {
    let truthy = |props: &Map, k: &str, d: bool| props.get(k).map_or(d, Value::truthy);
    let t = &world.things;
    let props = &t.props[r];
    if !props.get("model_path").is_some_and(Value::truthy) {
        return None;
    }
    let physics = !world.physics_off;
    if physics && t.kinds[r] == Kind::PropPhysics && truthy(props, "physics_enabled", true) {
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
        .filter(|a| a.len() == 3 && a.iter().any(|v| py_float_of(v).is_some_and(|f| f != 0.0)));
    if let Some(size) = size {
        let carried = carried(t.handle(r), props);
        let rec = carried.then(|| proxy_record(pos, size.clone(), "aabb"));
        return Some((Found::Box(proxy_box(pos, size, solver), rec), carried));
    }
    let mode = props
        .get("render_mode")
        .map(py_str)
        .unwrap_or_else(|| "model".into());
    if mode.to_lowercase() == "billboard" {
        return None;
    }
    let model = Waiting {
        index: 0,
        pos,
        scale,
        rotation: rotation_of(props),
        basis: (shape != Shape::Aabb).then(|| PropFrame::of(pos, props).basis),
        shape,
        model_path: model_file_path(&py_str(props.get("model_path").unwrap())),
    };
    Some((Found::Model(model), carried(t.handle(r), props)))
}

/// [`scenery_near`] with everything built, and nothing carried.
pub fn scenery(
    world: &World,
    assets: &mut Assets,
    bounds: &mut ModelBounds,
    collision: &mut ModelCollision,
    solver: &dyn Solver,
    cell_size: f64,
) -> Scenery {
    let (near, carried) = (|_: Handle| true, |_: Handle, _: &Map| false);
    scenery_near(
        world, assets, bounds, collision, solver, cell_size, &near, &carried,
    )
}

/// `build_model_collision_brushes()` at Play start for the models that are
/// not bodies (physics on: a `prop_physics` with `physics_enabled` is a
/// body, `crate::props`). Left out as Python leaves them out: no model, no
/// collision, a non-finite transform, a billboard without a
/// `collision_size`, a Simplified Prop whose collision is being edited (its
/// pieces' brushes collide). Models carried by a brush group or turning
/// (Rotate; `carried` tells them) are built here too;
/// `groups::Groups::carry_models` makes their proxies movers (Python's
/// `CarriedModels`).
///
/// A Prop with a `collision_size` is its box, whatever its distance: its
/// record says all there is to it, and what looks across the map (sight,
/// sound, a blast) meets it there. The others need their model's file:
/// those of the thing rows `near` says are built now, as are the carried
/// ones, which move from afar; the rest are left in [`Scenery::waiting`]
/// (Python defers them too, `on_play_prepare`).
#[allow(clippy::too_many_arguments)]
pub fn scenery_near(
    world: &World,
    assets: &mut Assets,
    bounds: &mut ModelBounds,
    collision: &mut ModelCollision,
    solver: &dyn Solver,
    cell_size: f64,
    near: &dyn Fn(Handle) -> bool,
    carried: &(dyn Fn(Handle, &Map) -> bool + Sync),
) -> Scenery {
    let edited = edited_props(world);
    let t = &world.things;
    let all = fio_par::map_range(t.len(), SCENERY_PARALLEL_MIN, |r| {
        found(world, r, &edited, solver, carried).map(|f| (t.handle(r), f))
    });
    let mut out = Scenery::default();
    let mut now = Vec::new();
    for (thing, (found, moves)) in all.into_iter().flatten() {
        let index = out.things.len();
        out.things.push(thing);
        if moves {
            out.carried.push(index);
        }
        match found {
            Found::Box(mut c, rec) => {
                c.handle = scenery_handle(index);
                out.boxes.push(c);
                out.records.extend(rec.map(|r| (index, r)));
            }
            Found::Model(mut m) => {
                m.index = index;
                if moves || near(thing) {
                    now.push(m);
                } else {
                    out.waiting.push(m);
                }
            }
        }
    }
    let built = build(assets, bounds, collision, cell_size, &now, true);
    for (c, centre, size) in built.boxes {
        let index = scenery_index(c.handle).unwrap_or_default();
        if out.carried.binary_search(&index).is_ok() {
            let size = size.iter().map(|v| Value::Float(*v)).collect();
            out.records
                .push((index, proxy_record(centre, size, "aabb")));
        }
        out.boxes.push(c);
    }
    // (In things' order, those with a size of their own among the others.)
    out.boxes.sort_by_key(|c| c.handle.slot);
    out.meshes = built.meshes;
    out
}

/// What the thing in row `r` collides as now that its model is another, as
/// the scenery of index `index`: its box, or its triangles.
pub(crate) fn again(
    world: &World,
    r: usize,
    index: usize,
    assets: &mut Assets,
    bounds: &mut ModelBounds,
    collision: &mut ModelCollision,
    solver: &dyn Solver,
    cell_size: f64,
) -> (Option<Collider>, Option<MeshProxy>) {
    let stays = |_: Handle, _: &Map| false;
    match found(world, r, &edited_props(world), solver, &stays) {
        Some((Found::Box(mut c, _), _)) => {
            c.handle = scenery_handle(index);
            (Some(c), None)
        }
        Some((Found::Model(mut m), _)) => {
            m.index = index;
            let mut built = build(assets, bounds, collision, cell_size, &[m], true);
            (built.boxes.pop().map(|b| b.0), built.meshes.pop())
        }
        None => (None, None),
    }
}

/// The solid models that stay where they are, as navigation goes round them:
/// the box of each, as Play has it round an `aabb` one, or that of each piece
/// a Simplified one is made of (an arch has a way through). Not among them:
/// what physics moves, what a brush group carries and what turns.
pub fn furniture(world: &World, assets: &mut Assets) -> Vec<fio_nav::Furniture> {
    let solver = fio_geometry::GeoCache::new();
    let edited = edited_props(world);
    let led = crate::groups::led(world);
    let (mut bounds, mut collision) = (ModelBounds::default(), ModelCollision::default());
    let t = &world.things;
    let mut out = Vec::new();
    for r in 0..t.len() {
        let moves = |_: Handle, p: &Map| !crate::groups::stays(&led, p);
        let Some((found, false)) = found(world, r, &edited, &solver, &moves) else { continue };
        let mut put = |lo: [f64; 3], hi: [f64; 3]| {
            let (id, name) = (t.ids[r].to_string(), t.names[r].to_string());
            out.push(fio_nav::Furniture { id, name, lo, hi });
        };
        let m = match found {
            Found::Box(c, _) => {
                let b = c.bounds;
                put([b[0], b[1], b[2]], [b[3], b[4], b[5]]);
                continue;
            }
            Found::Model(m) => m,
        };
        let pieces = m.basis.filter(|_| m.shape == Shape::Simple).and_then(|basis| {
            let mesh = collision.simple(assets, &m.model_path).mesh?;
            (!mesh.pieces.is_empty()).then_some((mesh, basis))
        });
        if let Some((mesh, basis)) = pieces {
            for piece in &mesh.pieces {
                let at = cf::place(piece, &basis, m.pos);
                let edge = |k: usize, f: fn(f64, f64) -> f64, from: f64| at.iter().map(|p| p[k]).fold(from, f);
                let lo = [0, 1, 2].map(|k| edge(k, f64::min, f64::INFINITY));
                put(lo, [0, 1, 2].map(|k| edge(k, f64::max, f64::NEG_INFINITY)));
            }
            continue;
        }
        let of = bounds.get(assets, &m.model_path);
        let (centre, size) = model_world_box(of.as_ref(), m.pos, m.rotation, m.scale);
        let side = |sign: f64| [0, 1, 2].map(|k| centre[k] + sign * size[k] * 0.5);
        put(side(-1.0), side(1.0));
    }
    out
}

/// The props whose collision is being edited: their pieces' brushes collide.
fn edited_props(world: &World) -> HashSet<String> {
    let of = |b: &Map| b.get(cf::PIECE_KEY).filter(|v| v.truthy()).map(py_str);
    fio_par::map(&world.brushes.records, SCENERY_PARALLEL_MIN, of).into_iter().flatten().collect()
}

/// What [`build`] made.
#[derive(Default)]
pub struct Built {
    /// The `'aabb'` proxies, each with its box's centre and size.
    pub boxes: Vec<(Collider, [f64; 3], [f64; 3])>,
    /// The `'mesh'` ones.
    pub meshes: Vec<MeshProxy>,
}

/// The proxies of `models`, in their order: their files read (all at once,
/// unless they are in the process's caches), their triangles placed on every
/// core. `keep`: what is placed is kept for the next session
/// (`crate::placed_cache`).
pub fn build(
    assets: &mut Assets,
    bounds: &mut ModelBounds,
    collision: &mut ModelCollision,
    cell_size: f64,
    models: &[Waiting],
    keep: bool,
) -> Built {
    if models.is_empty() {
        return Built::default();
    }
    bounds.collect();
    for m in models {
        bounds.get(assets, &m.model_path);
    }
    bounds.read_asked(assets);
    let meshes: Vec<(String, Shape)> = models
        .iter()
        .map(|m| (m.model_path.clone(), m.shape))
        .collect();
    collision.prefetch(assets, &meshes);
    // The Mesh / Simplified models placed (kept from the last session, or
    // worked out now), then the proxies in order.
    collision.keep_placed = keep;
    let placed: Vec<Option<Arc<crate::placed_cache::Entry>>> = models
        .iter()
        .map(|m| {
            let basis = m.basis.as_ref()?;
            collision.placed_at(assets, &m.model_path, m.shape, m.pos, basis)
        })
        .collect();
    collision.keep_placed = false;
    crate::placed_cache::fill(placed.iter().flatten(), crate::placed_cache::Form::Shape);
    let bounds = &*bounds;
    enum Proxy {
        Box((Collider, [f64; 3], [f64; 3])),
        Mesh(MeshProxy),
    }
    let jobs: Vec<_> = models.iter().zip(placed).collect();
    let proxies = fio_par::map_owned(jobs, SCENERY_PARALLEL_MIN, |(m, placed)| {
        let h = scenery_handle(m.index);
        if let Some(shape) = placed.and_then(|e| e.shape()) {
            return Some(Proxy::Mesh(MeshProxy::of_shape(h, shape, cell_size)));
        }
        let found = bounds.known(&m.model_path);
        let (centre, size) = model_world_box(found.as_ref(), m.pos, m.rotation, m.scale);
        let finite = centre.iter().chain(size.iter()).all(|v| v.is_finite());
        finite.then(|| Proxy::Box((box_collider(h, centre, size), centre, size)))
    });
    let mut out = Built::default();
    for proxy in proxies.into_iter().flatten() {
        match proxy {
            Proxy::Box(b) => out.boxes.push(b),
            Proxy::Mesh(m) => out.meshes.push(m),
        }
    }
    out
}

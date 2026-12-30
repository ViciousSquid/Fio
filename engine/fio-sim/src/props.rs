//! Physics props in a play session: which things are Soma bodies, and the
//! hand-back of their poses to the world.
//!
//! Python reference:
//! * `engine/logic_collision.py::build_model_collision_brushes` -- which
//!   things get a body and its own box (`_physics_body`, `_body_local`);
//! * `engine/logic_session.py` (Play start: `physics_world.rebuild`, then
//!   the spawn outputs, then `prepare_first_tick`);
//! * `engine/physics/soma.py::register_body` (the material read from the
//!   properties), `_sync` (the entity writes, `set_positions` /
//!   `set_turns`);
//! * `engine/logic_thread.py::_tick_play_mode` (`physics_world.step`,
//!   `prop_runtime.sync_physics_positions`).
//!
//! Every property a body needs is read **once**, when it is registered; a
//! tick reads no property and allocates nothing (the pose writes go through
//! a scratch list held here). Positions are written through the session's
//! [`WriteLog`], so Stop puts the authored world back.
//!
//! The Prop interaction domain (`engine/prop_runtime.py`: collecting,
//! carrying, holding and throwing bodies) is `crate::pickups`; it reaches
//! the bodies through [`PropPhysics::row_of`] and re-files the ones that
//! crossed a cell through [`PropPhysics::changed_cell`].
//!
//! Brushes made `prop_physics` (`brush_body.py`) are bodies too, registered
//! after the models (`crate::brush_bodies`): their rows have no thing
//! ([`NO_THING`] in `things`, the brush in `brushes`), Soma's pose writes
//! for them go nowhere but `written` (Python writes them to the
//! `BrushBody` stand-in, which nothing else writes), and their published
//! poses ([`fio_physics::soma::Soma::brush_poses`]) become the brushes'
//! runtime transforms ([`PropPhysics::brush_poses`]).
//!
//! The scenery models (not bodies) are `crate::model_collision::scenery`,
//! filed in the grid before the bodies are registered and settled.
//! `update_rotations` is `crate::model_rotate`.

use fio_geometry::placement::Runtime;
use fio_json::{Map, Value};
use fio_logic::pystr::py_float_of;
use fio_math::DVec3;
use fio_physics::gravity_volumes::GravityVolumes;
use fio_physics::player::Player;
use fio_physics::soma::aboard::{Body, Moved};
use fio_physics::soma::player::SteppedPlayer;
use fio_physics::soma::{stow, BodyDesc, Soma, SyncWrite, TIER_NEAR};
use fio_physics::{rules, MoverRuntime, SpatialGrid};
use fio_world::fasthash::FastMap;
use fio_world::journal::{Cursor, Drained, STATE, TIER, VISIBILITY};
use fio_world::spatial::{cell_of_point, Cell, CELL_SIZE};
use fio_world::store::thing_flags::{DISABLED_ITSELF, HIDDEN_ITSELF};
use fio_world::{Handle, ObjectRef, World};

use crate::assets::Assets;
use crate::model_cache::Want;
use crate::model_collision::{ModelCollision, Shape};
use crate::obj_bounds::{body_local_box, ModelBounds};
use crate::players::{PlayerSlot, Players};
use crate::writes::WriteLog;
use std::collections::HashMap;
use std::sync::Arc;

/// `_float(value, default)`.
fn float_or(v: Option<&Value>, default: f64) -> f64 {
    v.and_then(py_float_of).unwrap_or(default)
}

/// "Soma: Object XXX has no mass (defaulting to 20KG)": the thing named by
/// its `name`, else its id, else its kind.
fn no_mass_notice(things: &fio_world::store::ThingStore, r: usize) -> String {
    let name = match things.props[r].get("name") {
        Some(Value::Str(s)) if !s.is_empty() => s.clone(),
        _ if !things.ids[r].is_empty() => things.ids[r].to_string(),
        _ => things.kind[r].to_string(),
    };
    fio_entities::prop::no_mass_notice(&name)
}

fn truthy(props: &Map, key: &str, default: bool) -> bool {
    props.get(key).map_or(default, Value::truthy)
}

fn vec3_of(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    (a.len() >= 3).then_some(())?;
    Some([
        py_float_of(&a[0])?,
        py_float_of(&a[1])?,
        py_float_of(&a[2])?,
    ])
}

/// A barrel (`_model_key(path) in TOPPLING_MODELS`).
fn is_barrel_model(path: &str) -> bool {
    let path = path.replace('\\', "/");
    let key = path
        .rfind("assets/models/")
        .map_or(&path[..], |at| &path[at..]);
    fio_entities::prop::is_barrel(&key)
}

/// The properties a body is made of ([`body_parts`]).
const BODY_KEYS: [&str; 24] = [
    "model_path",
    "physics_enabled",
    "scale",
    "collision_size",
    "collision_shape",
    "render_mode",
    "rotation",
    "mass",
    "rolls",
    "topples",
    "brush_body",
    "bounciness",
    "gravity",
    "is_debris",
    "angular_damping",
    "drop_angular_velocity",
    "friction",
    "linear_damping",
    "no_collision",
    "disabled",
    "hidden",
    "id",
    "pos",
    "type",
];

fn has_mass(props: &Map) -> bool {
    props.get("mass").and_then(py_float_of).is_some()
}

/// Whether a `prop_physics` with these properties has a body, as
/// [`body_parts`] has it (a scale or place that is no number apart); no
/// model is read for it.
pub(crate) fn is_body(props: &Map) -> bool {
    let sized = || {
        let size = props.get("collision_size").and_then(Value::as_array);
        size.is_some_and(|a| {
            let n: Vec<f64> = a.iter().filter_map(py_float_of).collect();
            a.len() == 3 && n.len() == 3 && n.iter().any(|v| *v != 0.0)
        })
    };
    let billboard = || {
        let mode = props.get("render_mode").map(fio_logic::pystr::py_str);
        mode.is_some_and(|m| m.to_lowercase() == "billboard")
    };
    props.get("model_path").is_some_and(Value::truthy)
        && truthy(props, "physics_enabled", true)
        && (!billboard() || sized())
}

/// The body `build_model_collision_brushes` + `register_body` make of one
/// thing, or `None` when it is not a physics body.
fn body_of(
    world: &World,
    r: usize,
    assets: &mut Assets,
    bounds: &mut ModelBounds,
    collision: &mut ModelCollision,
) -> Option<BodyDesc> {
    let (mut desc, placed) = body_parts(world, r, assets, bounds, collision)?;
    desc.mesh = placed.and_then(|e| e.columns());
    Some(desc)
}

/// The type of thing row `r` as [`body_of`] asks it: nothing with the
/// Physics setting Off, when a prop_physics is the scenery it looks like.
fn body_kind(world: &World, r: usize) -> &str {
    if world.physics_off {
        ""
    } else {
        &world.things.kind[r]
    }
}

/// [`body_of`] with its mesh not worked out yet: the body with no mesh, and
/// the placed model (`placed_cache` entry) whose columns are its mesh.
fn body_parts(
    world: &World,
    r: usize,
    assets: &mut Assets,
    bounds: &mut ModelBounds,
    collision: &mut ModelCollision,
) -> Option<(BodyDesc, Option<Arc<crate::placed_cache::Entry>>)> {
    let things = &world.things;
    let (pos, props) = (things.pos[r].to_array(), &things.props[r]);
    let (mut desc, mesh) = parts_from(body_kind(world, r), pos, props, assets, bounds, collision)?;
    desc.inactive = things.is_off(r);
    desc.tier = things.tier_of(r) as i8;
    Some((desc, mesh))
}

/// [`body_parts`] of a thing with these properties at `pos`, as its record
/// has it: hidden or disabled by that alone, and near.
fn parts_from(
    kind: &str,
    pos: [f64; 3],
    props: &Map,
    assets: &mut Assets,
    bounds: &mut ModelBounds,
    collision: &mut ModelCollision,
) -> Option<(BodyDesc, Option<Arc<crate::placed_cache::Entry>>)> {
    let model_path = props.get("model_path").filter(|v| v.truthy())?;
    let model_path = fio_logic::pystr::py_str(model_path);
    // Only a prop_physics is ever a body.
    if kind != "propphysics" || !truthy(props, "physics_enabled", true) {
        return None;
    }
    let scale = match props.get("scale") {
        None => [1.0; 3],
        Some(v @ (Value::Int(_) | Value::Float(_) | Value::Bool(_))) => [py_float_of(v)?; 3],
        Some(v) => vec3_of(v)?,
    };
    if !pos.iter().chain(scale.iter()).all(|v| v.is_finite()) {
        return None;
    }
    let collision_size = props
        .get("collision_size")
        .and_then(Value::as_array)
        .filter(|a| a.len() == 3)
        .and_then(|a| {
            Some([
                py_float_of(&a[0])?,
                py_float_of(&a[1])?,
                py_float_of(&a[2])?,
            ])
        })
        .filter(|s| s.iter().any(|v| *v != 0.0));
    let shape = Shape::of(props);
    let mut mesh = None;
    let (local_centre, local_half) = if let Some(size) = collision_size {
        ([0.0; 3], size.map(|v| v.abs() * 0.5))
    } else {
        // A Prop drawn as a sprite has no model-shaped collision.
        let mode = props
            .get("render_mode")
            .map(fio_logic::pystr::py_str)
            .unwrap_or_else(|| "model".into());
        if mode.to_lowercase() == "billboard" {
            return None;
        }
        let found = bounds.get(assets, &model_path);
        // Mesh / Simplified: the placed triangles (`_placed_mesh`), met as
        // the body's model while it stands (`register_body`'s `_mesh`). Not
        // read while the bounds are only being collected (no file is).
        if found.is_some() {
            mesh = collision.placed_entry(assets, &model_path, shape, pos, props);
        }
        body_local_box(found.as_ref(), scale)
    };
    let mass = rules::MIN_MASS.max(float_or(props.get("mass"), rules::STANDARD_MASS));
    let desc = BodyDesc {
        origin: pos,
        rotation: props.get("rotation").and_then(vec3_of),
        local_centre,
        local_half,
        rolls: truthy(props, "rolls", false),
        topples: truthy(props, "topples", false) && !truthy(props, "brush_body", false),
        round: is_barrel_model(&model_path),
        mass,
        bounciness: if truthy(props, "bounciness", false) {
            float_or(props.get("bounciness"), 0.0)
        } else {
            0.0
        },
        falls: truthy(props, "gravity", true),
        coarse: truthy(props, "is_debris", false),
        angular_damping: float_or(props.get("angular_damping"), 0.0),
        drop_spin: props
            .get("drop_angular_velocity")
            .filter(|v| v.truthy())
            .and_then(vec3_of)
            .unwrap_or([0.0; 3]),
        friction: float_or(props.get("friction"), 0.55),
        linear_damping: float_or(props.get("linear_damping"), 0.08),
        solid: !truthy(props, "no_collision", true),
        physics_enabled: truthy(props, "physics_enabled", false),
        inactive: truthy(props, "disabled", false) || truthy(props, "hidden", false),
        tier: TIER_NEAR,
        mesh: None,
        faces: None,
    };
    Some((desc, mesh))
}

/// `things[row]` of a row that stands for a brush made `prop_physics`: no
/// thing (it resolves to none).
pub const NO_THING: Handle = Handle {
    slot: u32::MAX,
    gen: u32::MAX,
};

/// Where the body of a thing is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Place {
    /// It has none.
    #[default]
    None,
    Row(u32),
    /// Parked: a place in `stowed`.
    Stowed(u32),
}

/// The session's physics world and the things its rows stand for.
#[derive(Default)]
pub struct PropPhysics {
    /// The bodies monsters threw last, and who did.
    throwers: Vec<(ObjectRef, Handle)>,
    pub soma: Soma,
    /// Row -> thing ([`NO_THING`] for a brush body).
    pub things: Vec<Handle>,
    /// Row -> brush, for the brushes made `prop_physics` (`body._brush`).
    pub brushes: Vec<Option<Handle>>,
    /// The rows of those, in order: what looks for one goes over no others.
    pub brush_rows: Vec<u32>,
    /// Their poses as published (`Soma.runtime_entries` for brushes).
    pub brush_poses: crate::brush_bodies::BrushPoses,
    /// Scratch for [`Soma::take_brush_poses`].
    published: Vec<(usize, fio_physics::soma::player::Transform)>,
    /// What `_sync` last wrote to each row's entity (`_written`).
    written: Vec<(Option<[f64; 3]>, Option<[f64; 3]>)>,
    writes: Vec<SyncWrite>,
    /// `_reported_cell` of `entities_that_changed_cell`: each row's origin
    /// cell.
    reported_cell: Vec<Cell>,
    /// The things of the parked bodies, in Soma's stash order (`_stowed`).
    pub stowed: Vec<Handle>,
    /// The physics models a Big World left without a body at Play start,
    /// and where each stood: parked like those in `stowed`, their bodies
    /// made as their cells come near ([`PropPhysics::make_bodies`]).
    waiting: HashMap<Handle, DVec3>,
    /// The bodies the map has in a floor, lifted onto it as they were made:
    /// where from, where to and how turned.
    lifted: HashMap<Handle, (DVec3, DVec3, Option<[f64; 3]>)>,
    /// Where each thing's body is, by the thing's slot ([`Place`]): made of
    /// `things` and `stowed`, and written with them alone ([`Self::filed`],
    /// [`Self::renumbered`]).
    place: Vec<Place>,
    /// The models' bounds read so far (bodies added later read theirs).
    pub(crate) bounds: ModelBounds,
    /// The models' collision meshes read so far (Mesh bodies' models).
    pub(crate) collision: ModelCollision,
    /// The thing journal's cursor `_refresh_flags` drains.
    cursor: Option<Cursor>,
    /// Where each mover away from its authored place was at the last step
    /// of the bodies, and which generation of the movers that was.
    movers_at: FastMap<Handle, Runtime>,
    movers_seen: Option<u64>,
    /// A save was put back: the movers, and at the head of the next tick
    /// what follows them, go where it has them and carry nothing there.
    pub movers_loaded: bool,
    /// There was no body to go with them: nobody has followed them since.
    movers_missed: bool,
    /// The parked things their movers have carried since
    /// [`changed_cell`](Self::changed_cell) was last asked.
    carried: Vec<Handle>,
    /// The bodies that went with a mover in the last step, and which it was
    /// ([`Soma::went_with`], by what the rows were then: a body's moves in a
    /// repack, and a mover's when the grid is filed again). Ascending.
    rides: Vec<(ObjectRef, Handle)>,
    /// Scratch.
    moved: Vec<Moved>,
    parked_writes: Vec<SyncWrite>,
    rows: Vec<usize>,
    parked: Vec<usize>,
    changed: Vec<Handle>,
    flags: Vec<(usize, bool, i8)>,
    audit: Vec<usize>,
    /// Console toasts for the app ([`PropPhysics::take_notices`]): a body
    /// registered without a usable `mass`, once per thing per session.
    notices: Vec<String>,
    /// The Props whose bodies came to rest in the step just made, for their
    /// `OnRest` (`PropSession._on_rest`), as [`PropPhysics::take_impacts`]
    /// found them.
    pub rested: Vec<Handle>,
    noted: std::collections::HashSet<Handle>,
}

/// A hard knock of a Prop that is listened to.
#[derive(Clone, Copy, Debug)]
pub struct Knock {
    pub thing: Handle,
    pub speed: f64,
    /// The player whose doing it is, by id.
    pub player: Option<u32>,
}

impl PropPhysics {
    /// Play start: `Soma(grid)` + `rebuild(_physics_body_brushes)`: every
    /// physics model registered in thing order, the sunk ones lifted onto
    /// their floors and written back.
    ///
    /// The brushes made `prop_physics` that `grid` leaves to Soma
    /// ([`SpatialGrid::is_physics_body`]) are registered after the models,
    /// in brush order (`_bodies_of`), and drawn where their bodies are from
    /// the start (`rebuild`'s `_publish(self._brushes)`).
    pub fn start(
        world: &mut World,
        grid: &SpatialGrid,
        log: &mut WriteLog,
        assets: &mut Assets,
        solver: &dyn fio_geometry::brush::Solver,
    ) -> PropPhysics {
        Self::start_with(
            world,
            grid,
            log,
            assets,
            solver,
            ModelBounds::default(),
            ModelCollision::default(),
            &|_| true,
        )
    }

    /// [`PropPhysics::start`] with the models' bounds and collision read so
    /// far (the scenery's, `crate::model_collision::scenery`), and only the
    /// bodies of the things `near` says are to be live: the others are
    /// [`waiting`](Self::waiting).
    #[allow(clippy::too_many_arguments)]
    pub fn start_with(
        world: &mut World,
        grid: &SpatialGrid,
        log: &mut WriteLog,
        assets: &mut Assets,
        solver: &dyn fio_geometry::brush::Solver,
        bounds: ModelBounds,
        collision: ModelCollision,
        near: &dyn Fn(Handle) -> bool,
    ) -> PropPhysics {
        let mut p = PropPhysics {
            soma: Soma::new(),
            bounds,
            collision,
            ..Default::default()
        };
        let t = &world.things;
        let mut rows = Vec::new();
        for r in 0..t.len() {
            if body_kind(world, r) != "propphysics" {
                continue;
            }
            let h = t.handle(r);
            if near(h) {
                rows.push(r);
            } else if is_body(&t.props[r]) {
                p.waiting.insert(h, t.pos[r]);
            }
        }
        p.soma.unmade = p.waiting.len();
        let mut soma = std::mem::take(&mut p.soma);
        let made = p.register(&mut soma, world, None, assets, &rows);
        p.soma = soma;
        // The console's word on those without a mass, far ones too, in
        // things' order.
        let mut of_bodies: Vec<usize> = p
            .waiting
            .keys()
            .filter_map(|&h| world.things.row(h))
            .filter(|&r| !has_mass(&world.things.props[r]))
            .collect();
        for h in made {
            of_bodies.extend(world.things.row(h));
            p.filed(h);
        }
        of_bodies.sort_unstable();
        for r in of_bodies {
            p.note_mass(&world.things, r);
        }
        let store = &world.brushes;
        for r in 0..store.len() {
            let h = store.handle(r);
            if grid.is_physics_body(h) {
                let desc = crate::brush_bodies::body_of(
                    &store.records[r],
                    solver,
                    grid.is_baked(h).then(|| grid.baked_columns(h)),
                );
                let row = p.soma.register(&desc);
                p.soma.mark_brush(row);
                p.brush_rows.push(p.things.len() as u32);
                p.things.push(NO_THING);
                p.brushes.push(Some(h));
                p.written.push((None, None));
            }
        }
        // `rebuild`'s `_pack()`: the new rows are looked at by the first
        // `_recover` (bodies placed inside each other are parted).
        p.soma.packed(0, grid, None);
        let mut writes = std::mem::take(&mut p.writes);
        p.soma.settle_sunk_bodies(grid, &mut writes);
        p.soma.publish_brushes();
        for w in &writes {
            p.note_lifted(world, p.things[w.row], w);
        }
        p.apply(world, log, &mut writes);
        p.writes = writes;
        // `JOURNAL.drain(self)`: from now on, the flags written are heard.
        p.cursor = Some(world.subscribe_things(STATE | VISIBILITY | TIER));
        p
    }

    /// The bodies of the things in `rows` registered in `soma`, in that
    /// order: their models' files first (all at once, unless they are in the
    /// process's caches), then the bodies from them. With `log`, each is made
    /// of its thing as it was when Play started. The things that are bodies.
    fn register(
        &mut self,
        soma: &mut Soma,
        world: &World,
        log: Option<&WriteLog>,
        assets: &mut Assets,
        rows: &[usize],
    ) -> Vec<Handle> {
        let t = &world.things;
        let mut wants: Vec<Want> = rows
            .iter()
            .filter_map(|&r| Want::of(t.kinds[r], &t.props[r]))
            .collect();
        wants.sort_by(|a, b| (&a.path, a.shape as u8).cmp(&(&b.path, b.shape as u8)));
        wants.dedup();
        crate::model_cache::prefetch(assets, &wants);
        // Their placed meshes: kept from the last session, or worked out now
        // on every core (`placed_cache`).
        self.collision.keep_placed = true;
        let mut bodies = Vec::new();
        for &r in rows {
            let h = t.handle(r);
            let (bounds, models) = (&mut self.bounds, &mut self.collision);
            let parts = match log {
                None => body_parts(world, r, assets, bounds, models),
                Some(log) => {
                    let o = ObjectRef::Thing(h);
                    let written = log
                        .writes(o)
                        .filter(|w| w.keys.iter().any(|(k, _)| BODY_KEYS.contains(&k.as_str())))
                        .and_then(|_| log.authored(world, o));
                    let props = written.as_ref().unwrap_or(&t.props[r]);
                    let pos = self.waiting.get(&h).copied().unwrap_or(t.pos[r]).to_array();
                    parts_from(body_kind(world, r), pos, props, assets, bounds, models)
                }
            };
            if let Some(parts) = parts {
                bodies.push((h, parts));
            }
        }
        self.collision.keep_placed = false;
        crate::placed_cache::fill(
            bodies.iter().filter_map(|(_, (_, e))| e.as_ref()),
            crate::placed_cache::Form::Columns,
        );
        let mut made = Vec::with_capacity(bodies.len());
        for (h, (mut desc, placed)) in bodies {
            desc.mesh = placed.and_then(|e| e.columns());
            let row = soma.register(&desc);
            soma.set_rest_callback(row, true);
            made.push(h);
        }
        made
    }

    /// The physics models without a body yet, and where each stands.
    pub fn waiting(&self) -> impl Iterator<Item = (Handle, DVec3)> + '_ {
        self.waiting.iter().map(|(&h, &at)| (h, at))
    }

    /// Whether any is without a body yet.
    pub(crate) fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Whether `h` is a physics model without a body yet.
    pub fn is_waiting(&self, h: Handle) -> bool {
        self.waiting.contains_key(&h)
    }

    /// Whether `h` waits for its body and has been moved or turned since
    /// Play started.
    pub(crate) fn waits_elsewhere(&self, world: &World, log: &WriteLog, h: Handle) -> bool {
        let (Some(at), Some(r)) = (self.waiting.get(&h), world.things.row(h)) else {
            return false;
        };
        let o = ObjectRef::Thing(h);
        world.things.pos[r] != *at
            || log.authored_value(world, o, "rotation") != world.things.props[r].get("rotation")
    }

    /// The bodies of those of `hs` that wait for one, made as Play's start
    /// makes them (registered, the sunk ones lifted onto their floors and
    /// written back) and put among the parked ones: what
    /// [`refresh_flags`](Self::refresh_flags) brings in then is what it
    /// would have brought in had they been there all along.
    pub fn make_bodies(
        &mut self,
        world: &mut World,
        grid: &SpatialGrid,
        log: &mut WriteLog,
        assets: &mut Assets,
        hs: &[Handle],
    ) {
        let rows: Vec<usize> = hs
            .iter()
            .filter(|h| self.waiting.contains_key(h))
            .filter_map(|&h| world.things.row(h))
            .collect();
        if rows.is_empty() {
            return;
        }
        fio_prof::scope!("bodies made");
        for &r in &rows {
            let h = world.things.handle(r);
            // (One that something has given a value since keeps it.)
            if !world.things.props[r].contains_key("collect_collected") {
                crate::pickups::uncollected(world, log, h);
            }
        }
        let mut fresh = Soma::new();
        let made = self.register(&mut fresh, world, Some(log), assets, &rows);
        let put: Vec<bool> = made
            .iter()
            .map(|&h| self.waits_elsewhere(world, log, h))
            .collect();
        for h in hs {
            self.waiting.remove(h);
        }
        self.soma.unmade = self.waiting.len();
        fresh.packed(0, grid, None);
        let mut writes = std::mem::take(&mut self.writes);
        fresh.settle_sunk_bodies(grid, &mut writes);
        for w in writes.drain(..) {
            let h = made[w.row];
            self.note_lifted(world, h, &w);
            // (Not where something else has put it meanwhile.)
            if put[w.row] {
                continue;
            }
            if let Some(pos) = w.pos {
                log.set_thing_pos(world, h, DVec3::from_array(pos), false);
            }
            if let Some(turn) = w.turn {
                log.set_thing_turn(world, h, turn);
            }
        }
        self.writes = writes;
        self.soma.stow_fresh(&fresh);
        for h in made {
            self.put(h, Place::Stowed(self.stowed.len() as u32));
            self.stowed.push(h);
        }
    }

    fn note_lifted(&mut self, world: &World, h: Handle, w: &SyncWrite) {
        if let (Some(to), Some(r)) = (w.pos, world.things.row(h)) {
            let from = world.things.pos[r];
            self.lifted.insert(h, (from, DVec3::from_array(to), w.turn));
        }
    }

    /// Where the body of `h` was lifted to, if its thing is back where it
    /// was lifted from: a saved game has one there that had no body yet.
    pub(crate) fn lifted(&self, world: &World, h: Handle) -> Option<(DVec3, Option<[f64; 3]>)> {
        let (from, to, turn) = self.lifted.get(&h)?;
        let at = world.things.pos[world.things.row(h)?];
        (at == *from).then_some((*to, *turn))
    }

    /// The parked bodies whose things are not parked brought back at once:
    /// before the streaming has parked anything, that is all there are.
    pub(crate) fn bring_all(&mut self, world: &World) {
        let back: Vec<_> = (0..self.stowed.len())
            .filter_map(|k| flags_of(world, self.stowed[k]).map(|(off, tier)| (k, off, tier)))
            .filter(|&(_, off, tier)| !stow::parked(off, tier))
            .collect();
        if !back.is_empty() {
            self.unstow(&back);
            self.renumbered();
        }
    }

    /// Stop listening to `world`'s thing journal (Play stopped).
    pub fn detach(&mut self, world: &mut World) {
        if let Some(c) = self.cursor.take() {
            world.unsubscribe_things(c);
        }
    }

    /// `set_positions` / `set_turns` for the rows `_sync` chose.
    fn apply(&mut self, world: &mut World, log: &mut WriteLog, writes: &mut Vec<SyncWrite>) {
        for w in writes.drain(..) {
            if self.brushes[w.row].is_some() {
                // The `BrushBody` stand-in, written by Soma alone.
                if w.pos.is_some() {
                    self.written[w.row].0 = w.pos;
                }
                if w.turn.is_some() {
                    self.written[w.row].1 = w.turn;
                }
                continue;
            }
            let h = self.things[w.row];
            if let Some(pos) = w.pos {
                log.set_thing_pos(world, h, DVec3::from_array(pos), false);
                self.written[w.row].0 = Some(pos);
            }
            if let Some(turn) = w.turn {
                log.set_thing_turn(world, h, turn);
                self.written[w.row].1 = Some(turn);
            }
        }
        self.take_brush_poses();
    }

    /// The brush bodies Soma published since the last call, drawn where
    /// their bodies were then. Called after every Soma call that may
    /// publish, before rows can be renumbered.
    fn take_brush_poses(&mut self) {
        self.soma.take_brush_poses(&mut self.published);
        for (row, t) in self.published.drain(..) {
            if let Some(Some(h)) = self.brushes.get(row) {
                self.brush_poses.publish(*h, t);
            }
        }
    }

    /// `prepare_first_tick`'s physics part (`Soma.prepare`): the flags
    /// written since the bodies were made taken in (streaming parked the
    /// world), then the bodies placed in the air woken.
    pub fn prepare(
        &mut self,
        world: &mut World,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
    ) {
        if self.soma.is_empty() && self.waiting.is_empty() {
            return;
        }
        self.refresh_flags(world);
        self.soma.prepare_play(grid, field);
    }

    /// `prepare()`'s last part: bodies placed inside each other parted
    /// (`_recover`, over every body, once), their poses written back.
    pub fn prepare_recover(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
    ) {
        if self.soma.is_empty() || !self.soma.recover_all {
            return;
        }
        let mut writes = std::mem::take(&mut self.writes);
        {
            let intact = Self::intact(world, &self.things, &self.written);
            self.soma.recover(grid, field, intact, &mut writes);
        }
        self.apply(world, log, &mut writes);
        self.writes = writes;
    }

    /// The tick's `physics_world.step(delta, player)` (`Soma.step`; the
    /// order is `fio_physics::soma::fixed`'s): the bodies stepped as the
    /// clock says, their poses written back to their things (journalled),
    /// the players shoved, carried or crushed (`PlayerSlot::crushed`: the
    /// caller applies `CRUSH_DAMAGE` and clears it).
    ///
    /// A player whose own physics is off (noclip, a spectator's free
    /// camera) touches no body: it pushes nothing and is pushed by nothing.
    ///
    /// `movers`: the runtimes `grid` has its movers from. What rests on one
    /// that moved goes with it ([`Soma::board`]).
    pub fn step(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        grid: &SpatialGrid,
        movers: &dyn MoverRuntime,
        field: Option<&GravityVolumes>,
        players: &mut Players,
        delta: f64,
    ) {
        if self.soma.is_empty() && self.stowed.is_empty() && self.waiting.is_empty() {
            self.movers_missed = true;
            return;
        }
        let mut writes = std::mem::take(&mut self.writes);
        self.soma.step_head(grid, field);
        let touching = |p: &&mut PlayerSlot| p.body.physics_enabled;
        for (i, slot) in players.iter_mut().filter(touching).enumerate() {
            let p = &slot.body;
            if !self.soma.is_empty() {
                self.soma.set_player_axes(p.gravity_frame.as_ref());
                // Shown or enabled this tick, it is in the player's way now.
                if i == 0 {
                    self.refresh_flags(world);
                }
                self.soma.acting = slot.id;
                self.soma.player_push(p);
                {
                    // The body the player stands on (`_proxy_row[id(ground)]`).
                    let ground = self.soma.ground_row(p.ground_object);
                    let mut intact = Self::intact(world, &self.things, &self.written);
                    self.soma
                        .player_clear(grid, p, ground, &mut intact, &mut writes);
                }
                self.apply(world, log, &mut writes);
            }
        }
        let mut audit = std::mem::take(&mut self.audit);
        let mut found = Vec::new();
        let mut stepped: Vec<SteppedPlayer<'_>> = players
            .iter_mut()
            .filter(touching)
            .map(|p| SteppedPlayer {
                body: &mut p.body,
                ground: None,
                crushed: None,
            })
            .collect();
        for _ in 0..self.soma.fixed_steps_due(delta) {
            if !self.soma.fixed_step_open() {
                continue;
            }
            self.refresh_flags(world);
            self.movers_that_moved(grid, movers);
            self.board(world, log, grid, field, true, &mut writes);
            {
                let things = &self.things;
                let w: &World = world;
                let placement = |row: usize| Self::placement(w, things[row]);
                let intact = Self::intact(w, things, &self.written);
                for p in &mut stepped {
                    p.ground = self.soma.ground_row(p.body.ground_object);
                }
                self.soma.fixed_step(
                    grid,
                    field,
                    &mut stepped,
                    placement,
                    intact,
                    &mut writes,
                    &mut audit,
                );
            }
            self.apply(world, log, &mut writes);
            if !audit.is_empty() {
                self.audit_flags(world, &audit, &mut found);
            }
        }
        let mut crushed = [None; crate::players::MAX_PLAYERS];
        for (to, p) in crushed.iter_mut().zip(&stepped) {
            *to = p.crushed;
        }
        drop(stepped);
        for (row, p) in crushed.into_iter().zip(players.iter_mut().filter(touching)) {
            if let Some(row) = row {
                p.crushed = Some(self.by(row));
            }
        }
        self.audit = audit;
        self.writes = writes;
    }

    /// The movers are where they are and have carried nothing there: Play
    /// begins, or a save has put them back.
    pub fn movers_put(&mut self, grid: &SpatialGrid, movers: &dyn MoverRuntime) {
        self.movers_at.clear();
        for row in grid.mover_rows() {
            let h = grid.handle(row);
            if let Some(at) = movers.runtime(h) {
                self.movers_at.insert(h, at);
            }
        }
        self.movers_seen = Some(movers.generation());
        self.movers_loaded = false;
    }

    /// The movers that moved since the last step, from their table's list of
    /// them (all are asked only when that does not go back so far), into
    /// `moved`, in the grid's order.
    fn movers_that_moved(&mut self, grid: &SpatialGrid, movers: &dyn MoverRuntime) {
        self.moved.clear();
        if std::mem::take(&mut self.movers_missed) {
            self.movers_put(grid, movers);
            return;
        }
        // (As the grid has them, which the bodies meet.)
        let now = grid.mover_generation();
        if self.movers_seen == now {
            return;
        }
        let since = self.movers_seen.and_then(|g| movers.moved_since(g));
        self.movers_seen = now;
        // One that is hidden has no row: it carries nothing, wherever it goes
        // until it is shown.
        let unseen: Vec<Handle> = match &since {
            Some(hs) => hs.clone(),
            None => self.movers_at.keys().copied().collect(),
        };
        for h in unseen {
            if grid.row_of(h).is_none() {
                match movers.runtime(h) {
                    Some(at) => _ = self.movers_at.insert(h, at),
                    None => _ = self.movers_at.remove(&h),
                }
            }
        }
        let of = |h: &Handle| grid.row_of(*h);
        let mut rows: Vec<u32> = match &since {
            Some(hs) => hs.iter().filter_map(of).collect(),
            None => grid.mover_rows().collect(),
        };
        rows.sort_unstable();
        rows.dedup();
        for row in rows {
            let (h, at) = (grid.handle(row), grid.mover_at(row));
            let was = match at {
                Some(at) => self.movers_at.insert(h, at),
                None => self.movers_at.remove(&h),
            };
            if was != at {
                let from = was.or_else(|| grid.mover_home(row));
                self.moved.extend(from.map(|from| Moved { row, from }));
            }
        }
    }

    /// The bodies stand still in this tick, and the movers have gone on (a
    /// cutscene plays): what is on them is put where they are.
    pub fn carry_alone(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        grid: &SpatialGrid,
        movers: &dyn MoverRuntime,
        field: Option<&GravityVolumes>,
    ) {
        if self.soma.is_empty() && self.stowed.is_empty() {
            self.movers_missed = true;
            return;
        }
        self.movers_that_moved(grid, movers);
        if self.moved.is_empty() {
            return;
        }
        // (Not `refresh_flags`: bodies come and go between the rows and the
        // stash in a step only, and this is none.)
        let mut writes = std::mem::take(&mut self.writes);
        self.board(world, log, grid, field, false, &mut writes);
        self.writes = writes;
    }

    /// What the movers in `moved` have on them, before a step (or, with
    /// `steps` false, in place of one).
    #[allow(clippy::too_many_arguments)]
    fn board(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        grid: &SpatialGrid,
        field: Option<&GravityVolumes>,
        steps: bool,
        writes: &mut Vec<SyncWrite>,
    ) {
        let (rows, stowed) = (&self.things, &self.stowed);
        let things = &world.things;
        // (One the map or an input has hidden or switched off is not there,
        // parked or not.)
        let there = |b: Body| {
            let h = if b.parked { stowed[b.row] } else { rows[b.row] };
            things
                .row(h)
                .is_some_and(|r| things.flags[r] & (HIDDEN_ITSELF | DISABLED_ITSELF) == 0)
        };
        let mut parked = std::mem::take(&mut self.parked_writes);
        let cell = |p: [f64; 3]| cell_of_point(p[0], p[2], CELL_SIZE);
        self.soma
            .board(grid, field, &self.moved, steps, there, writes, &mut parked);
        self.rides.clear();
        for i in 0..self.soma.went_with.len() {
            let (body, on) = self.soma.went_with[i];
            self.rides.push((self.who(body as usize), grid.handle(on)));
        }
        self.rides.sort_unstable();
        self.apply(world, log, writes);
        for w in parked.drain(..) {
            let h = self.stowed[w.row];
            if let Some(pos) = w.pos {
                let was = world.things.row(h).map(|r| world.things.pos[r]);
                log.set_thing_pos(world, h, DVec3::from_array(pos), false);
                if was.is_some_and(|was| cell(was.to_array()) != cell(pos)) {
                    self.carried.push(h);
                }
            }
            if let Some(turn) = w.turn {
                log.set_thing_turn(world, h, turn);
            }
        }
        self.parked_writes = parked;
    }

    /// `logic_player._bodies_near(player)`: the bodies near the player as
    /// the colliders its collision meets this tick (`Soma::body_colliders`);
    /// none for a player whose own physics is off.
    pub fn body_colliders(&mut self, player: &Player, out: &mut Vec<fio_physics::Collider>) {
        out.clear();
        if player.physics_enabled && !self.soma.is_empty() {
            self.soma.body_colliders(player, out);
        }
    }

    /// [`Self::body_colliders`], for who only looks: nothing changes by it.
    pub(crate) fn colliders_seen(&self, player: &Player) -> Vec<fio_physics::Collider> {
        match player.physics_enabled && !self.soma.is_empty() {
            true => self.soma.colliders_seen(player),
            false => Vec::new(),
        }
    }

    /// How far a shot along the unit ray gets before a physics Prop, within
    /// `reach`: the body as it stands now. Not one carried or collected, a
    /// physics brush (a brush of the world: where its body is) nor one of
    /// `past` (explosive Props, met by their own box).
    ///
    /// Python tests the box a Prop's collision was built with, which stays
    /// where the Prop stood when Play started.
    pub fn stops_shot(
        &self,
        world: &World,
        origin: [f64; 3],
        dir: [f64; 3],
        reach: f64,
        past: &[Handle],
    ) -> Option<f64> {
        self.soma.first_body(origin, dir, reach, |i| {
            self.brushes[i].is_none()
                && !self.soma.held[i]
                && !past.contains(&self.things[i])
                && world.things.row(self.things[i]).is_some_and(|r| {
                    !world.things.props[r]
                        .get("collect_collected")
                        .is_some_and(fio_json::Value::truthy)
                })
        })
    }

    /// Whether a projectile at `point` is in a physics Prop
    /// ([`stops_shot`](Self::stops_shot)'s).
    pub fn stops_shot_at(&self, world: &World, point: [f64; 3], past: &[Handle]) -> bool {
        self.stops_shot(world, point, [0.0; 3], 0.0, past).is_some()
    }

    /// The hard knocks of the last step's bodies that are listened to
    /// (`Soma.on_impact`), in Python's order. One in the hands is not
    /// knocked by the world it is carried against (Rust only).
    pub fn take_impacts(&mut self) -> Vec<Knock> {
        use fio_physics::soma::after::Notice;
        if self.soma.notices.is_empty() {
            return Vec::new();
        }
        let mut hard = Vec::new();
        for n in self.soma.notices.drain(..) {
            match n {
                Notice::Impact {
                    row, other: None, ..
                } if self.soma.held[row] => {}
                Notice::Impact {
                    row, speed, other, ..
                } => {
                    // The player whose doing it is: whoever set the Prop
                    // going, else what it met.
                    let by = [Some(row), other]
                        .into_iter()
                        .flatten()
                        .find(|&r| self.soma.blame[r]);
                    hard.push(Knock {
                        thing: self.things[row],
                        speed,
                        player: by.map(|r| self.soma.blamer[r]),
                    });
                }
                Notice::RestCallback { row } => self.rested.push(self.things[row]),
                _ => {}
            }
        }
        hard
    }

    /// The mover (or a carried or turning model's proxy) the body of `who`
    /// went with in the last step, for whoever draws it.
    pub(crate) fn rides(&self, who: ObjectRef) -> Option<Handle> {
        let at = self.rides.binary_search_by_key(&who, |r| r.0).ok()?;
        Some(self.rides[at].1)
    }

    /// Whose the body in `row` is.
    pub(crate) fn who(&self, row: usize) -> ObjectRef {
        match self.brushes[row] {
            Some(h) => ObjectRef::Brush(h),
            None => ObjectRef::Thing(self.things[row]),
        }
    }

    /// `get_body(thing)`: the row of the thing's body.
    pub fn row_of(&self, h: Handle) -> Option<usize> {
        // Every brush body's row holds NO_THING: none of them is "its" row.
        if h == NO_THING {
            return None;
        }
        match self.place_of(h) {
            Place::Row(row) => Some(row as usize),
            _ => None,
        }
    }

    /// Where the thing's body is.
    fn place_of(&self, h: Handle) -> Place {
        let place = self.place.get(h.slot as usize).copied().unwrap_or_default();
        let there = match place {
            Place::None => return Place::None,
            Place::Row(row) => self.things[row as usize],
            Place::Stowed(k) => self.stowed[k as usize],
        };
        if there == h {
            return place;
        }
        // Two things have had this slot and the other's body is filed under
        // it: this one's, if it is not yet taken away, is looked for.
        let at = |v: &[Handle]| v.iter().position(|t| *t == h).map(|k| k as u32);
        match (at(&self.things), at(&self.stowed)) {
            (Some(row), _) => Place::Row(row),
            (_, Some(k)) => Place::Stowed(k),
            _ => Place::None,
        }
    }

    /// A body registered for the thing `h`, as the last row.
    fn filed(&mut self, h: Handle) {
        self.put(h, Place::Row(self.things.len() as u32));
        self.things.push(h);
        self.brushes.push(None);
        self.written.push((None, None));
    }

    fn put(&mut self, h: Handle, place: Place) {
        let slot = h.slot as usize;
        if slot >= self.place.len() {
            self.place.resize(slot + 1, Place::None);
        }
        self.place[slot] = place;
    }

    /// The bodies' rows or the parked ones' places are others now (Soma has
    /// just packed as many): every thing's place again.
    fn renumbered(&mut self) {
        self.place.fill(Place::None);
        for k in 0..self.stowed.len() {
            self.put(self.stowed[k], Place::Stowed(k as u32));
        }
        for row in 0..self.things.len() {
            if self.things[row] != NO_THING {
                self.put(self.things[row], Place::Row(row as u32));
            }
        }
        let rows = (0..self.brushes.len()).filter(|&r| self.brushes[r].is_some());
        self.brush_rows.clear();
        self.brush_rows.extend(rows.map(|r| r as u32));
    }

    /// Rows went from Soma: the columns beside its own follow. Then the
    /// places are to be [`renumbered`](Self::renumbered).
    fn follow_rows(&mut self) {
        self.soma.follow_rows(&mut self.things);
        self.soma.follow_rows(&mut self.brushes);
        self.soma.follow_rows(&mut self.written);
    }

    /// Whether `place` says of every body what looking for it does.
    fn places_hold(&self) -> bool {
        let row = |(row, h): (usize, &Handle)| *h == NO_THING || self.row_of(*h) == Some(row);
        let stowed = |(k, h): (usize, &Handle)| self.place_of(*h) == Place::Stowed(k as u32);
        let filed = self.place.iter().filter(|p| **p != Place::None).count();
        self.things.iter().enumerate().all(row)
            && self.stowed.iter().enumerate().all(stowed)
            && filed <= self.things.len() + self.stowed.len()
            && self.brush_rows.len() == self.brushes.iter().flatten().count()
    }

    /// The row of a brush made `prop_physics` (`body._brush == brush`).
    pub fn row_of_brush(&self, h: Handle) -> Option<usize> {
        let mut rows = self.brush_rows.iter().map(|&r| r as usize);
        rows.find(|&r| self.brushes[r] == Some(h))
    }

    /// Whose doing it is what the body in `row` strikes: the player's who set
    /// it going, else its own.
    pub(crate) fn by(&self, row: usize) -> fio_ai::blow::By {
        use fio_ai::blow::By;
        if self.soma.blame[row] {
            return By::Player(self.soma.blamer[row]);
        }
        if let Some((_, m)) = self.throwers.iter().find(|t| t.0 == self.entity(row)) {
            return By::Object(ObjectRef::Thing(*m));
        }
        By::Object(self.brushes[row].map_or(ObjectRef::Thing(self.things[row]), ObjectRef::Brush))
    }

    /// A monster threw `body`: what that does is its doing.
    pub(crate) fn thrown_by(&mut self, body: ObjectRef, monster: Handle) {
        self.throwers.retain(|t| t.0 != body);
        if self.throwers.len() >= 32 {
            self.throwers.remove(0);
        }
        self.throwers.push((body, monster));
    }

    /// The row of the body `o` is: a physics Prop's, or a physics brush's.
    pub fn row_of_body(&self, o: ObjectRef) -> Option<usize> {
        match o {
            ObjectRef::Thing(h) => self.row_of(h),
            ObjectRef::Brush(h) => self.row_of_brush(h),
        }
    }

    /// What the body in `row` is: a physics Prop, or a physics brush.
    pub fn entity(&self, row: usize) -> ObjectRef {
        match self.brushes[row] {
            Some(b) => ObjectRef::Brush(b),
            None => ObjectRef::Thing(self.things[row]),
        }
    }

    /// The thing's entity placement as Soma reads it (`_origin_of`,
    /// `properties['rotation']`).
    pub fn placement(world: &World, h: Handle) -> (Option<[f64; 3]>, Option<[f64; 3]>) {
        let Some(r) = world.things.row(h) else {
            return (None, None);
        };
        let rotation = world.things.props[r].get("rotation").and_then(vec3_of);
        (Some(world.things.pos[r].to_array()), rotation)
    }

    /// `set_kinematic(entity, value)`, with the turn a carried body is
    /// stood up to written to its properties (and journalled).
    pub fn set_kinematic(&mut self, world: &mut World, log: &mut WriteLog, h: Handle, value: bool) {
        let Some(row) = self.row_of(h) else { return };
        let (origin, rotation) = Self::placement(world, h);
        if let Some(turn) = self.soma.set_kinematic(row, value, origin, rotation) {
            log.set_thing_turn(world, h, turn);
        }
    }

    /// `entities_that_changed_cell()`: the things whose body's origin
    /// crossed a cell boundary since the last call (none on the first call,
    /// or when the rows changed: registration filed them where they are).
    pub fn changed_cell(&mut self, out: &mut Vec<ObjectRef>) {
        out.clear();
        out.extend(self.carried.drain(..).map(ObjectRef::Thing));
        let mut moved = std::mem::take(&mut self.rows);
        let same_rows = self.soma.take_moved(&mut moved);
        let origins = &self.soma.origin;
        if self.reported_cell.len() != origins.len() {
            self.reported_cell.clear();
            self.reported_cell
                .extend(origins.iter().map(|o| cell_of_point(o[0], o[2], CELL_SIZE)));
            self.rows = moved;
            return;
        }
        if !same_rows {
            // As many as there were, but not the same ones: all of them.
            moved.clear();
            moved.extend(0..origins.len());
        }
        for &row in &moved {
            let o = origins[row];
            let cell = cell_of_point(o[0], o[2], CELL_SIZE);
            if cell != self.reported_cell[row] {
                self.reported_cell[row] = cell;
                out.push(match self.brushes[row] {
                    Some(b) => ObjectRef::Brush(b),
                    None => ObjectRef::Thing(self.things[row]),
                });
            }
        }
        self.rows = moved;
    }

    /// `_refresh_flags`: the `hidden` / `disabled` flags and simulation
    /// tiers the thing journal says have changed,
    /// the only way Soma hears of them; an overflowing journal falls back to
    /// every body. One shown again is settled at the next step, one hidden
    /// lets what rests on it fall; a parked one (hidden or disabled, and
    /// DORMANT) leaves the arrays, and a parked one no longer parked comes
    /// back, last -- each in the order the journal saw them change.
    pub fn refresh_flags(&mut self, world: &mut World) {
        let Some(cursor) = self.cursor else { return };
        fio_prof::scope!("body flags");
        let mut changed = std::mem::take(&mut self.changed);
        changed.clear();
        // (Most of what a cell switches has no body.)
        let body = |slot: u32| {
            let place = self.place.get(slot as usize);
            !matches!(place, None | Some(Place::None))
        };
        let all = match world.drain_things_of(cursor, body) {
            Drained::Overflow => true,
            Drained::Rows(rows) => {
                changed.extend(rows.iter().filter_map(|&(slot, _)| {
                    world.things.slot_row(slot).map(|r| world.things.handle(r))
                }));
                false
            }
        };
        if !all && changed.is_empty() {
            self.changed = changed;
            return;
        }
        debug_assert!(self.places_hold(), "a thing's place is where its body is");
        let mut flags = std::mem::take(&mut self.flags);
        flags.clear();
        if all {
            changed.extend_from_slice(&self.things);
        }
        for &h in &changed {
            if let (Some(row), Some((inactive, tier))) = (self.row_of(h), flags_of(world, h)) {
                flags.push((row, inactive, tier));
            }
        }
        let mut parked = std::mem::take(&mut self.parked);
        self.soma.refresh_flags(&flags, &mut parked);
        // The parked ones that changed (all of them, on overflow), in that
        // order.
        if all {
            changed.clear();
            changed.extend_from_slice(&self.stowed);
        }
        flags.clear();
        for &h in &changed {
            let Place::Stowed(k) = self.place_of(h) else {
                continue;
            };
            if let Some((inactive, tier)) = flags_of(world, h) {
                if !stow::parked(inactive, tier) {
                    flags.push((k as usize, inactive, tier));
                }
            }
        }
        self.unstow(&flags);
        self.stow(&parked);
        if !(flags.is_empty() && parked.is_empty()) {
            self.renumbered();
        }
        self.parked = parked;
        self.changed = changed;
        self.flags = flags;
    }

    /// The bodies in `rows` parked, and their things with them, in that
    /// order. Their places are the caller's to renumber.
    fn stow(&mut self, rows: &[usize]) {
        if rows.is_empty() {
            return;
        }
        self.soma.stow(rows);
        self.stowed.extend(rows.iter().map(|&row| self.things[row]));
        self.follow_rows();
    }

    /// The parked bodies at `back` ([`stow`]'s `unstow`) and their things
    /// back among the rows, in that order. Their places are the caller's to
    /// renumber.
    fn unstow(&mut self, back: &[(usize, bool, i8)]) {
        if back.is_empty() {
            return;
        }
        self.soma.unstow(back);
        let mut stays = vec![true; self.stowed.len()];
        for &(k, ..) in back {
            self.things.push(self.stowed[k]);
            self.brushes.push(None);
            self.written.push((None, None));
            stays[k] = false;
        }
        let mut stays = stays.into_iter();
        self.stowed.retain(|_| stays.next().unwrap_or(true));
    }

    /// Whether each row's entity is as `_sync` last wrote it: `(pos, rotation)`
    /// (`_written`; compared by value where Python compares the objects).
    fn intact<'a>(
        world: &'a World,
        things: &'a [Handle],
        written: &'a [(Option<[f64; 3]>, Option<[f64; 3]>)],
    ) -> impl FnMut(usize) -> (bool, bool) + 'a {
        move |row| {
            let (wp, wr) = written[row];
            if things[row] == NO_THING {
                // A brush body's stand-in: only Soma writes it.
                return (wp.is_some(), wr.is_some());
            }
            let (pos, rotation) = Self::placement(world, things[row]);
            if wp.is_none() && wr.is_none() {
                return (false, false); // never written here
            }
            (pos == wp, rotation == wr)
        }
    }

    /// Queues the "no mass" toast for the thing at row `r` when its body was
    /// given [`rules::STANDARD_MASS`] for want of a usable `mass` (Rust-only:
    /// Python defaults silently). Once per thing per session.
    fn note_mass(&mut self, things: &fio_world::store::ThingStore, r: usize) {
        if has_mass(&things.props[r]) || !self.noted.insert(things.handle(r)) {
            return;
        }
        self.notices.push(no_mass_notice(things, r));
    }

    /// The toasts queued since the last call, oldest first.
    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// `add_body(brush)` for a thing that came into Play (a spawn, debris):
    /// its body registered, settled and woken as the others carry on. Its
    /// row, or `None` when it is no physics body.
    pub fn add_thing(
        &mut self,
        world: &mut World,
        grid: &SpatialGrid,
        log: &mut WriteLog,
        assets: &mut Assets,
        h: Handle,
    ) -> Option<usize> {
        let r = world.things.row(h)?;
        let desc = body_of(world, r, assets, &mut self.bounds, &mut self.collision)?;
        let mut writes = std::mem::take(&mut self.writes);
        let row = self.soma.add_body(&desc, grid, &mut writes);
        self.soma.set_rest_callback(row, true);
        self.note_mass(&world.things, r);
        self.filed(h);
        self.apply(world, log, &mut writes);
        self.writes = writes;
        Some(row)
    }

    /// `add_bodies(brushes)`: [`PropPhysics::add_thing`] for several at
    /// once, one settle and wake over them all.
    pub fn add_things(
        &mut self,
        world: &mut World,
        grid: &SpatialGrid,
        log: &mut WriteLog,
        assets: &mut Assets,
        hs: &[Handle],
    ) {
        let mut descs = Vec::new();
        for &h in hs {
            let Some(r) = world.things.row(h) else {
                continue;
            };
            if let Some(d) = body_of(world, r, assets, &mut self.bounds, &mut self.collision) {
                descs.push(d);
                self.note_mass(&world.things, r);
                self.filed(h);
            }
        }
        let mut writes = std::mem::take(&mut self.writes);
        let mut rows = std::mem::take(&mut self.rows);
        self.soma.add_bodies(&descs, grid, &mut writes, &mut rows);
        for &row in &rows {
            self.soma.set_rest_callback(row, true);
        }
        self.apply(world, log, &mut writes);
        self.writes = writes;
        self.rows = rows;
    }

    /// `collision_runtime.sync_things(present, gone)` for the bodies:
    /// the things of `present` came or changed what they collide as (debris
    /// made, a barrel blown up, a husk expiring), those of `gone` left.
    /// A body goes for each that had one and has none now (`blown`: blown
    /// up this session and not a husk, so nothing is there), and one is
    /// made for each that has none and is a physics model now; the rest
    /// keep theirs. Removals first, in row order, then the additions
    /// (`add_bodies` for several, `add_body` for one).
    #[allow(clippy::too_many_arguments)]
    pub fn sync_things(
        &mut self,
        world: &mut World,
        grid: &SpatialGrid,
        log: &mut WriteLog,
        assets: &mut Assets,
        present: &[Handle],
        gone: &[Handle],
        blown: &[Handle],
    ) {
        let has = |p: &Self, h: Handle| p.place_of(h) != Place::None || p.is_waiting(h);
        let mut remove: Vec<Handle> = gone.iter().copied().filter(|&h| has(self, h)).collect();
        let mut add = Vec::new();
        for &h in present {
            let wants = !blown.contains(&h)
                && world.things.row(h).is_some_and(|r| {
                    body_of(world, r, assets, &mut self.bounds, &mut self.collision).is_some()
                });
            match (has(self, h), wants) {
                (true, false) => remove.push(h),
                (false, true) => add.push(h),
                _ => {}
            }
        }
        remove.sort_by_key(|&h| self.row_of(h).unwrap_or(usize::MAX));
        remove.dedup();
        for h in remove {
            self.remove_thing(h);
        }
        match add.len() {
            0 => {}
            1 => {
                self.add_thing(world, grid, log, assets, add[0]);
            }
            _ => self.add_things(world, grid, log, assets, &add),
        }
    }

    /// `remove_body(entity)`: the thing's body is gone (despawned), live or
    /// parked; what stood on it falls, and the rows behind it move down
    /// (`things` and `written` follow). Whether it had one.
    pub fn remove_thing(&mut self, h: Handle) -> bool {
        let cleared = match self.place_of(h) {
            Place::Row(row) => self.remove_row(row as usize),
            Place::Stowed(k) => {
                self.stowed.remove(k as usize);
                self.renumbered();
                self.soma.remove_stowed(k as usize)
            }
            Place::None if self.waiting.remove(&h).is_some() => self.soma.remove_unmade(),
            Place::None => return false,
        };
        if cleared {
            self.clear_rows();
        }
        true
    }

    /// [`remove_thing`](Self::remove_thing) for a brush made prop_physics.
    pub fn remove_brush(&mut self, h: Handle) -> bool {
        let Some(row) = self.row_of_brush(h) else {
            return false;
        };
        if self.remove_row(row) {
            self.clear_rows();
        }
        true
    }

    fn remove_row(&mut self, row: usize) -> bool {
        let cleared = self.soma.remove_body(row);
        self.follow_rows();
        self.renumbered();
        cleared
    }

    /// `clear()`: nothing is left to report crossing a cell.
    fn clear_rows(&mut self) {
        self.things.clear();
        self.brushes.clear();
        self.brush_rows.clear();
        self.written.clear();
        self.stowed.clear();
        self.place.clear();
        self.reported_cell.clear();
    }

    /// `sync_entity_position(entity, wake)`: the engine moved the thing (a
    /// teleport, a cutscene); its body takes where it is now.
    pub fn sync_entity_position(&mut self, world: &World, h: Handle, wake: bool) {
        let Some(row) = self.row_of(h) else { return };
        let (origin, rotation) = Self::placement(world, h);
        self.soma.sync_entity_position(row, origin, rotation, wake);
    }

    /// `restore_placements(entities)`: a saved game put the things back
    /// where they were saved.
    pub fn restore_placements(&mut self, world: &World, grid: &SpatialGrid, hs: &[Handle]) {
        // A parked body is put back too: brought out of the stash, placed
        // and stowed again (Rust-only: Python leaves it where it was parked,
        // and it goes back there when its cell comes in).
        let parked_from = self.things.len();
        if !self.stowed.is_empty() {
            let mut wanted: Vec<usize> = hs
                .iter()
                .filter_map(|&h| match self.place_of(h) {
                    Place::Stowed(k) => Some(k as usize),
                    _ => None,
                })
                .collect();
            wanted.sort_unstable_by(|a, b| b.cmp(a));
            wanted.dedup();
            let out: Vec<_> = wanted
                .into_iter()
                .filter_map(|k| {
                    flags_of(world, self.stowed[k]).map(|(inactive, tier)| (k, inactive, tier))
                })
                .collect();
            self.unstow(&out);
            self.renumbered();
        }
        let mut rows = std::mem::take(&mut self.rows);
        rows.clear();
        rows.extend(hs.iter().filter_map(|h| self.row_of(*h)));
        let things = &self.things;
        self.soma
            .restore_placements(grid, &rows, |row| Self::placement(world, things[row]));
        self.rows = rows;
        if self.things.len() > parked_from {
            let back: Vec<usize> = (parked_from..self.things.len()).collect();
            self.stow(&back);
            self.renumbered();
        }
    }

    /// The body of a brush made `prop_physics` put where a save had it,
    /// stopped, and drawn there.
    pub(crate) fn restore_brush_body(
        &mut self,
        world: &World,
        row: usize,
        centre: [f64; 3],
        orientation: [f64; 4],
    ) {
        let mut writes = std::mem::take(&mut self.writes);
        let still = Some([0.0; 3]);
        self.soma.teleport_body(
            row,
            centre,
            orientation,
            still,
            still,
            Self::intact(world, &self.things, &self.written),
            &mut writes,
        );
        writes.clear(); // a brush's record is not written
        self.writes = writes;
        self.take_brush_poses();
    }

    /// `teleport_body(entity, centre, orientation, velocity, spin)`: a
    /// portal transit; the thing is written where its body is now.
    #[allow(clippy::too_many_arguments)]
    pub fn teleport(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        o: ObjectRef,
        centre: [f64; 3],
        orientation: [f64; 4],
        velocity: Option<[f64; 3]>,
        spin: Option<[f64; 3]>,
    ) -> bool {
        let Some(row) = self.row_of_body(o) else {
            return false;
        };
        let mut writes = std::mem::take(&mut self.writes);
        let done = self.soma.teleport_body(
            row,
            centre,
            orientation,
            velocity,
            spin,
            Self::intact(world, &self.things, &self.written),
            &mut writes,
        );
        self.apply(world, log, &mut writes);
        self.writes = writes;
        done
    }

    /// The body in `row` is as the host of the match says; its thing is
    /// written where it is.
    pub(crate) fn take_state(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        row: usize,
        to: &fio_physics::soma::told::BodyState,
    ) {
        let mut writes = std::mem::take(&mut self.writes);
        let intact = Self::intact(world, &self.things, &self.written);
        self.soma.take_state(row, to, intact, &mut writes);
        self.apply(world, log, &mut writes);
        self.writes = writes;
    }

    /// Whether `h` has a body, one that is parked too.
    pub(crate) fn has_body(&self, h: Handle) -> bool {
        h != NO_THING && !matches!(self.place_of(h), Place::None)
    }

    /// Whose body is in `row`: a thing's ([`NO_THING`]: none's), or a brush's.
    pub(crate) fn whose(&self, row: usize) -> (Handle, Option<Handle>) {
        (self.things[row], self.brushes[row])
    }

    /// `stand(entity)`: a lying body stood up again, its thing written.
    pub fn stand(&mut self, world: &mut World, log: &mut WriteLog, h: Handle) -> bool {
        let Some(row) = self.row_of(h) else {
            return false;
        };
        let mut writes = std::mem::take(&mut self.writes);
        let done = self.soma.stand(
            row,
            Self::intact(world, &self.things, &self.written),
            &mut writes,
        );
        self.apply(world, log, &mut writes);
        self.writes = writes;
        done
    }

    /// `_audit_flags(rows)`: the things of `rows` whose `hidden` /
    /// `disabled` or simulation tier was changed behind the journal's back
    /// (each reported once, on the console), into `out`. It reports; it
    /// does not repair.
    pub fn audit_flags(&mut self, world: &World, rows: &[usize], out: &mut Vec<Handle>) {
        out.clear();
        let mut found = std::mem::take(&mut self.parked);
        let mut asked = std::mem::take(&mut self.rows);
        asked.clear();
        // An entity without properties is not looked at.
        asked.extend(
            rows.iter()
                .copied()
                .filter(|&row| flags_of(world, self.things[row]).is_some()),
        );
        let things = &self.things;
        self.soma.audit_flags(
            &asked,
            |row| flags_of(world, things[row]).unwrap_or((false, TIER_NEAR)),
            &mut found,
        );
        self.rows = asked;
        for &row in &found {
            let h = self.things[row];
            let name = world.things.row(h).map_or(String::new(), |r| {
                match world.things.props[r].get("name").filter(|v| v.truthy()) {
                    Some(v) => fio_logic::pystr::py_str(v).to_string(),
                    None => world.things.kind[r].to_string(),
                }
            });
            println!(
                "{}",
                stow::audit_message(&fio_format::user_files::said(&name))
            );
            out.push(h);
        }
        found.clear();
        self.parked = found;
    }

    /// `meet_monster(row, normal, keep, depth)`, its thing written if the
    /// body was put out of the monster.
    #[allow(clippy::too_many_arguments)]
    pub fn meet_monster(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        grid: &SpatialGrid,
        row: usize,
        normal: [f64; 3],
        keep: f64,
        depth: f64,
    ) {
        let mut writes = std::mem::take(&mut self.writes);
        let intact = Self::intact(world, &self.things, &self.written);
        self.soma
            .meet_monster(grid, row, normal, keep, depth, intact, &mut writes);
        self.apply(world, log, &mut writes);
        self.writes = writes;
    }

    /// `pushed_by_monster(row, direction, target, depth)`, its thing
    /// written if the body was put out of the monster.
    #[allow(clippy::too_many_arguments)]
    pub fn pushed_by_monster(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        grid: &SpatialGrid,
        row: usize,
        direction: [f64; 3],
        target: f64,
        depth: f64,
    ) {
        let mut writes = std::mem::take(&mut self.writes);
        let intact = Self::intact(world, &self.things, &self.written);
        self.soma
            .pushed_by_monster(grid, row, direction, target, depth, intact, &mut writes);
        self.apply(world, log, &mut writes);
        self.writes = writes;
    }
}

impl PropPhysics {
    /// [`PropPhysics::meet_monster`] within a monster pass
    /// (`crate::monster_physics`): the pose is handed back at
    /// [`PropPhysics::flush_writes`].
    #[allow(clippy::too_many_arguments)]
    pub fn meet_monster_deferred(
        &mut self,
        world: &World,
        grid: &SpatialGrid,
        row: usize,
        normal: [f64; 3],
        keep: f64,
        depth: f64,
    ) {
        let intact = Self::intact(world, &self.things, &self.written);
        self.soma
            .meet_monster(grid, row, normal, keep, depth, intact, &mut self.writes);
    }

    /// [`PropPhysics::pushed_by_monster`] within a monster pass, the pose
    /// handed back at [`PropPhysics::flush_writes`].
    #[allow(clippy::too_many_arguments)]
    pub fn pushed_by_monster_deferred(
        &mut self,
        world: &World,
        grid: &SpatialGrid,
        row: usize,
        direction: [f64; 3],
        target: f64,
        depth: f64,
    ) {
        let intact = Self::intact(world, &self.things, &self.written);
        self.soma.pushed_by_monster(
            grid,
            row,
            direction,
            target,
            depth,
            intact,
            &mut self.writes,
        );
    }

    /// Write the poses the deferred calls handed back to their things.
    pub fn flush_writes(&mut self, world: &mut World, log: &mut WriteLog) {
        if self.writes.is_empty() {
            return;
        }
        let mut writes = std::mem::take(&mut self.writes);
        self.apply(world, log, &mut writes);
        self.writes = writes;
    }
}

/// The thing's `(disabled or hidden, _sim_tier or NEAR)`, as `_pack` and
/// `_refresh_flags` read them.
fn flags_of(world: &World, h: Handle) -> Option<(bool, i8)> {
    let r = world.things.row(h)?;
    Some((world.things.is_off(r), world.things.tier_of(r) as i8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_geometry::GeoCache;
    use fio_physics::Still;

    /// What asking every mover costs: once at Play start and after a load
    /// ([`PropPhysics::movers_put`]), and in a step for which the table's
    /// list does not go back far enough; beside a step of which the list
    /// tells one mover. A tenth of them are away from home. Middle of 41,
    /// microseconds. `cargo test --release -p fio-sim --lib -- --ignored
    /// --nocapture every_mover_asked`.
    #[test]
    #[ignore]
    fn every_mover_asked_timed() {
        use fio_physics::inputs::RuntimeTable;
        /// The table, with a list of its last mover or with none.
        struct Told(RuntimeTable, Option<Handle>);
        impl MoverRuntime for Told {
            fn runtime(&self, h: Handle) -> Option<Runtime> {
                self.0.runtime(h)
            }
            fn generation(&self) -> u64 {
                self.0.generation
            }
            fn moved_since(&self, _: u64) -> Option<Vec<Handle>> {
                self.1.map(|h| vec![h])
            }
        }
        println!("movers |  movers_put  no list  one told");
        for n in [10usize, 100, 1000, 5000] {
            let brush = |k: usize| {
                let (x, z) = (k % 71 * 100, k / 71 * 100);
                format!(
                    r#"{{"id":"b{k}","pos":[{x},0,{z}],"size":[64,16,64],"is_mover":true,"distance":64,"speed":10,"direction":[0,1,0]}}"#
                )
            };
            let brushes: Vec<String> = (0..n).map(brush).collect();
            let doc = format!(
                r#"{{"version":5,"brushes":[{}],"things":[]}}"#,
                brushes.join(",")
            );
            let mut world = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
            let mut told = Told(RuntimeTable::default(), None);
            let up = |r: usize, y: f64| {
                let (x, z) = ((r % 71 * 100) as f64, (r / 71 * 100) as f64);
                Runtime::moved([x, y, z])
            };
            for r in (0..n).step_by(10) {
                told.0.set(world.brushes.handle(r), up(r, 8.0));
            }
            let mut grid = SpatialGrid::new();
            grid.populate(&mut world, &told, &GeoCache::new());
            let mut p = PropPhysics::default();
            let us = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e6;
            let mut took: [Vec<f64>; 3] = Default::default();
            for round in 0..41 {
                let t = std::time::Instant::now();
                p.movers_put(&grid, &told);
                took[0].push(us(t));
                for (k, list) in [(1, None), (2, Some(world.brushes.handle(0)))] {
                    let y = 9.0 + (2 * round + k) as f64 * 0.1;
                    told.0.set(world.brushes.handle(0), up(0, y));
                    told.1 = list;
                    grid.refresh_movers(&told);
                    let t = std::time::Instant::now();
                    p.movers_that_moved(&grid, &told);
                    took[k].push(us(t));
                    assert_eq!(p.moved.len(), 1);
                }
            }
            let [a, b, c] = took.map(|mut v| {
                v.sort_by(f64::total_cmp);
                v[20]
            });
            println!("{n:>6} | {a:>11.2} {b:>8.2} {c:>9.2}");
        }
    }

    fn world_of(things: &str) -> World {
        let doc = fio_json::parse(&format!(
            r#"{{"version":5,"mass_unit":"kg","brushes":[{{"pos":[0,-8,0],"size":[512,16,512],"id":"floor"}}],"things":[{things}]}}"#
        ))
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    fn started(world: &mut World) -> (PropPhysics, WriteLog) {
        let mut grid = SpatialGrid::new();
        grid.populate(world, &Still, &GeoCache::new());
        let mut log = WriteLog::default();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let p = PropPhysics::start(
            world,
            &grid,
            &mut log,
            &mut Assets::new(&root),
            &GeoCache::new(),
        );
        (p, log)
    }

    /// tests/engine/test_prop_physics.py: only a prop_physics with a model
    /// and physics on is a body; a Prop, a billboard and one switched off
    /// are scenery.
    #[test]
    fn only_physics_models_are_bodies() {
        let mut world = world_of(
            r#"{"type":"prop","pos":[0,0,0],"properties":{"model_path":"m.obj","collision_size":[8,8,8]}},
               {"type":"prop_physics","pos":[0,0,0],"properties":{"model_path":"","collision_size":[8,8,8]}},
               {"type":"prop_physics","pos":[0,0,0],"properties":{"model_path":"m.obj","render_mode":"billboard"}},
               {"type":"prop_physics","pos":[0,0,0],"properties":{"model_path":"m.obj","physics_enabled":false,"collision_size":[8,8,8]}},
               {"type":"prop_physics","pos":[64,40,0],"properties":{"model_path":"m.obj","physics_enabled":true,"no_collision":false,"collision_size":[8,8,8]}}"#,
        );
        let (p, _) = started(&mut world);
        assert_eq!(p.things, [world.things.handle(4)]);
        assert_eq!(p.soma.rows.half[0], [4.0; 3]);
        // In the air: not lifted, not written.
        assert_eq!(world.things.pos[4].to_array(), [64.0, 40.0, 0.0]);
    }

    /// tests/physics/test_soma_solver.py (spawn): a body placed sunk into
    /// the floor is lifted onto it, its entity written, and Stop puts the
    /// authored position back.
    #[test]
    fn a_sunk_body_is_lifted_onto_its_floor_and_restored_at_stop() {
        let mut world = world_of(
            r#"{"type":"prop_physics","pos":[0,1,0],"properties":{"model_path":"m.obj","physics_enabled":true,"no_collision":false,"rotation":[0,90,0],"collision_size":[8,8,8]}}"#,
        );
        let authored = world.to_level();
        let (p, mut log) = started(&mut world);
        assert_eq!(p.soma.rows.position[0], [0.0, 4.0, 0.0]);
        assert_eq!(world.things.pos[0].to_array(), [0.0, 4.0, 0.0]);
        let turn = world.things.props[0]
            .get("rotation")
            .and_then(vec3_of)
            .unwrap();
        assert_eq!(turn[1], 89.99999999999999);
        log.restore(&mut world, crate::writes::StopPolicy::RestoreAuthored);
        assert_eq!(world.to_level(), authored);
    }

    /// A body without a usable `mass` is given the standard mass and named
    /// in a toast, once; one with a mass is not.
    #[test]
    fn a_body_without_mass_is_reported_once() {
        let mut world = world_of(
            r#"{"type":"prop_physics","pos":[0,40,0],"properties":{"name":"Crate","model_path":"m.obj","physics_enabled":true,"collision_size":[8,8,8]}},
               {"type":"prop_physics","pos":[64,40,0],"properties":{"name":"Drum","mass":12,"model_path":"m.obj","physics_enabled":true,"collision_size":[8,8,8]}},
               {"type":"prop_physics","pos":[-64,40,0],"properties":{"id":"odd","mass":"heavy","model_path":"m.obj","physics_enabled":true,"collision_size":[8,8,8]}}"#,
        );
        let (mut p, _) = started(&mut world);
        assert_eq!(
            p.take_notices(),
            [
                "Soma: Object Crate has no mass (defaulting to 20KG)".to_string(),
                "Soma: Object odd has no mass (defaulting to 20KG)".to_string(),
            ]
        );
        assert!(p.take_notices().is_empty());
        assert_eq!(p.soma.mass[0], rules::STANDARD_MASS);
        assert_eq!(p.soma.mass[1], 12.0);
    }
}

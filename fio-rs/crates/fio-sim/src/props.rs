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
//! Not ported: `update_rotations`, brushes made `prop_physics`, the simulation step itself (see
//! `fio_physics::soma`), and the collision boxes of scenery models in the
//! grid (a body is settled onto brush floors only).

use fio_json::{Map, Value};
use fio_logic::pystr::py_float_of;
use fio_math::DVec3;
use fio_physics::soma::{BodyDesc, Soma, SyncWrite, TIER_NEAR};
use fio_physics::{rules, SpatialGrid};
use fio_world::journal::TURNED;
use fio_world::spatial::{cell_of_point, Cell, CELL_SIZE};
use fio_world::{Handle, ObjectRef, World};

use crate::assets::Assets;
use crate::obj_bounds::{body_local_box, ModelBounds};
use crate::writes::WriteLog;

/// `_float(value, default)`.
fn float_or(v: Option<&Value>, default: f64) -> f64 {
    v.and_then(py_float_of).unwrap_or(default)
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

/// `_model_key(path) in TOPPLING_MODELS`.
fn is_barrel_model(path: &str) -> bool {
    let path = path.replace('\\', "/");
    let key = path
        .rfind("assets/models/")
        .map_or(&path[..], |at| &path[at..]);
    fio_entities::prop::TOPPLING_MODELS.contains(&key)
}

/// The body `build_model_collision_brushes` + `register_body` make of one
/// thing, or `None` when it is not a physics body.
pub fn body_of(
    kind: &str,
    pos: [f64; 3],
    props: &Map,
    assets: &mut Assets,
    bounds: &mut ModelBounds,
) -> Option<BodyDesc> {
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
    let shape = props
        .get("collision_shape")
        .map(fio_logic::pystr::py_str)
        .unwrap_or_default()
        .to_lowercase();
    let mut meshed = false;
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
        meshed = found.is_some() && matches!(shape.as_str(), "mesh" | "simple");
        body_local_box(found.as_ref(), scale)
    };
    let mass = rules::MIN_MASS.max(float_or(props.get("mass"), rules::STANDARD_MASS));
    Some(BodyDesc {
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
        meshed,
    })
}

/// The session's physics world and the things its rows stand for.
#[derive(Default)]
pub struct PropPhysics {
    pub soma: Soma,
    /// Row -> thing.
    pub things: Vec<Handle>,
    /// What `_sync` last wrote to each row's entity (`_written`).
    written: Vec<(Option<[f64; 3]>, Option<[f64; 3]>)>,
    writes: Vec<SyncWrite>,
    /// `_reported_cell` / `_reported_at` of `entities_that_changed_cell`:
    /// each row's origin cell and the origins it was read from.
    reported_cell: Vec<Cell>,
    reported_at: Vec<[f64; 3]>,
}

impl PropPhysics {
    /// Play start: `Soma(grid)` + `rebuild(_physics_body_brushes)`: every
    /// physics model registered in thing order, the sunk ones lifted onto
    /// their floors and written back.
    pub fn start(
        world: &mut World,
        grid: &SpatialGrid,
        log: &mut WriteLog,
        assets: &mut Assets,
    ) -> PropPhysics {
        let mut p = PropPhysics {
            soma: Soma::new(),
            ..Default::default()
        };
        // Every prop's model first (read and parsed on every core), then
        // the bodies from them, in row order.
        let mut bounds = ModelBounds::collecting();
        for r in 0..world.things.len() {
            let t = &world.things;
            body_of(&t.kind[r], t.pos[r].to_array(), &t.props[r], assets, &mut bounds);
        }
        bounds.read_asked(assets);
        for r in 0..world.things.len() {
            let t = &world.things;
            if let Some(desc) = body_of(
                &t.kind[r],
                t.pos[r].to_array(),
                &t.props[r],
                assets,
                &mut bounds,
            ) {
                p.soma.register(&desc);
                p.things.push(t.handle(r));
                p.written.push((None, None));
            }
        }
        let mut writes = std::mem::take(&mut p.writes);
        p.soma.settle_sunk_bodies(grid, &mut writes);
        p.apply(world, log, &mut writes);
        p.writes = writes;
        p
    }

    /// `set_positions` / `set_turns` for the rows `_sync` chose.
    fn apply(&mut self, world: &mut World, log: &mut WriteLog, writes: &mut Vec<SyncWrite>) {
        for w in writes.drain(..) {
            let h = self.things[w.row];
            if let Some(pos) = w.pos {
                log.set_thing_pos(world, h, DVec3::from_array(pos), false);
                self.written[w.row].0 = Some(pos);
            }
            if let Some(turn) = w.turn {
                let o = ObjectRef::Thing(h);
                log.begin(world, o, false);
                if let Some(props) = world.thing_props_mut(h) {
                    props.insert(
                        "rotation",
                        Value::Array(turn.iter().map(|v| Value::Float(*v)).collect()),
                    );
                }
                if log.flush_one(world, o) {
                    world.commit_thing(h, TURNED);
                }
                self.written[w.row].1 = Some(turn);
            }
        }
    }

    /// `prepare_first_tick`'s physics part.
    pub fn prepare(&mut self, grid: &SpatialGrid) {
        self.soma.prepare(grid);
    }

    /// The tick's `physics_world.step(delta, player)`.
    pub fn step(&mut self, delta: f64) {
        if !self.soma.is_empty() {
            self.soma.step(delta);
        }
    }

    /// `get_body(thing)`: the row of the thing's body.
    pub fn row_of(&self, h: Handle) -> Option<usize> {
        self.things.iter().position(|t| *t == h)
    }

    /// The thing's entity placement as Soma reads it (`_origin_of`,
    /// `properties['rotation']`).
    pub fn placement(world: &World, h: Handle) -> (Option<[f64; 3]>, Option<[f64; 3]>) {
        let Some(r) = world.things.row(h) else { return (None, None) };
        let rotation = world.things.props[r].get("rotation").and_then(vec3_of);
        (Some(world.things.pos[r].to_array()), rotation)
    }

    /// `set_kinematic(entity, value)`, with the turn a carried body is
    /// stood up to written to its properties (and journalled).
    pub fn set_kinematic(&mut self, world: &mut World, log: &mut WriteLog, h: Handle, value: bool) {
        let Some(row) = self.row_of(h) else { return };
        let (origin, rotation) = Self::placement(world, h);
        if let Some(turn) = self.soma.set_kinematic(row, value, origin, rotation) {
            let o = ObjectRef::Thing(h);
            log.begin(world, o, false);
            if let Some(props) = world.thing_props_mut(h) {
                props.insert("rotation", Value::Array(turn.iter().map(|v| Value::Float(*v)).collect()));
            }
            if log.flush_one(world, o) {
                world.commit_thing(h, TURNED);
            }
        }
    }

    /// `entities_that_changed_cell()`: the things whose body's origin
    /// crossed a cell boundary since the last call (none on the first call,
    /// or when the rows changed: registration filed them where they are).
    pub fn changed_cell(&mut self, out: &mut Vec<Handle>) {
        out.clear();
        let origins = &self.soma.origin;
        if origins.is_empty() {
            self.reported_cell.clear();
            self.reported_at.clear();
            return;
        }
        let same_rows = self.reported_cell.len() == origins.len();
        if same_rows && self.reported_at.iter().zip(origins).all(|(a, b)| {
            a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
        }) {
            return;
        }
        self.reported_at.clear();
        self.reported_at.extend_from_slice(origins);
        if !same_rows {
            self.reported_cell.clear();
            self.reported_cell.extend(origins.iter().map(|o| cell_of_point(o[0], o[2], CELL_SIZE)));
            return;
        }
        for (row, o) in origins.iter().enumerate() {
            let cell = cell_of_point(o[0], o[2], CELL_SIZE);
            if cell != self.reported_cell[row] {
                self.reported_cell[row] = cell;
                out.push(self.things[row]);
            }
        }
    }

    /// The thing's `hidden` / `disabled` changed (`_refresh_flags`).
    pub fn refresh_flags(&mut self, world: &World) {
        for (row, h) in self.things.iter().enumerate() {
            if let Some(r) = world.things.row(*h) {
                let p = &world.things.props[r];
                self.soma.set_inactive(
                    row,
                    truthy(p, "disabled", false) || truthy(p, "hidden", false),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_geometry::GeoCache;
    use fio_physics::Still;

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
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let p = PropPhysics::start(world, &grid, &mut log, &mut Assets::new(&root));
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
}

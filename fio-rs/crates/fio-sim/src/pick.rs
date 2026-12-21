//! The physics side of the console's `pick` (`engine/view_picking.py::
//! _physics_body_at`, `editor/console_commands.py::_pick_physics`,
//! `engine/prop_runtime.py::freeze` / `unfreeze`): the physics Prop a pick
//! ray meets before the nearest wall or actor, and holding a picked one
//! where it is (kinematic: still in others' way, never moved by them,
//! never carried) until Play stops or it is let go.
//!
//! The app's `pick` command (freeze the world, click, the verbs) calls these
//! through the session (`PlaySession::freeze_prop`). A frozen body needs nothing at Stop:
//! the session's physics world ends with it, and the WriteLog puts the
//! authored world back (Python's `_release` sets each one loose).

use fio_json::Value;
use fio_world::{Handle, World};

use crate::props::PropPhysics;
use crate::writes::WriteLog;

/// `_physics_body_at(ray, limit)`: the physics Prop the ray from `origin`
/// along `direction` meets before `limit` (the nearest wall, actor, door
/// or mover; infinite: none), or `None`. A hidden or disabled one is not
/// picked.
pub fn physics_body_at(props: &mut PropPhysics, world: &World, origin: [f64; 3], direction: [f64; 3], limit: f64) -> Option<Handle> {
    let reach = if limit < f64::INFINITY { limit } else { 1e6 };
    let (row, distance) = props.soma.raycast(origin, direction, reach)?;
    let h = *props.things.get(row)?;
    let r = world.things.row(h)?;
    let p = &world.things.props[r];
    let set = |k: &str| p.get(k).is_some_and(Value::truthy);
    if set("hidden") || set("disabled") || distance > reach {
        return None;
    }
    Some(h)
}

/// `prop_runtime.frozen`: the Props `pick` froze.
#[derive(Clone, Debug, Default)]
pub struct Frozen {
    pub things: Vec<Handle>,
}

impl Frozen {
    /// `freeze(prop)`: hold its body where it is until Play stops (or
    /// [`unfreeze`](Frozen::unfreeze)); a held one is let go of first.
    /// `false` when it has no body.
    pub fn freeze(&mut self, props: &mut PropPhysics, held: &mut Option<Handle>, world: &mut World, log: &mut WriteLog, h: Handle) -> bool {
        if props.row_of(h).is_none() {
            return false;
        }
        if *held == Some(h) {
            *held = None;
        }
        props.set_kinematic(world, log, h, true);
        if !self.things.contains(&h) {
            self.things.push(h);
        }
        true
    }

    /// `unfreeze(prop)`: a frozen Prop let go: it falls and can be carried
    /// again. `false` when it was not frozen.
    pub fn unfreeze(&mut self, props: &mut PropPhysics, world: &mut World, log: &mut WriteLog, h: Handle) -> bool {
        let Some(k) = self.things.iter().position(|t| *t == h) else {
            return false;
        };
        self.things.remove(k);
        props.set_kinematic(world, log, h, false);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::Assets;
    use fio_geometry::GeoCache;
    use fio_physics::{SpatialGrid, Still};

    fn world() -> World {
        let doc = fio_json::parse(
            r#"{"version":5,"mass_unit":"kg","brushes":[{"pos":[0,-8,0],"size":[2048,16,2048],"id":"floor"}],"things":[
            {"type":"prop_physics","pos":[0,8,0],"properties":{"model_path":"m.obj","physics_enabled":true,"no_collision":false,"collision_size":[16,16,16]}},
            {"type":"prop_physics","pos":[100,8,0],"properties":{"model_path":"m.obj","physics_enabled":true,"no_collision":false,"collision_size":[16,16,16],"hidden":true}}]}"#,
        )
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    fn started(world: &mut World) -> (PropPhysics, WriteLog, SpatialGrid) {
        let mut grid = SpatialGrid::new();
        grid.populate(world, &Still, &GeoCache::new());
        let mut log = WriteLog::default();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let p = PropPhysics::start(world, &grid, &mut log, &mut Assets::new(&root), &GeoCache::new());
        (p, log, grid)
    }

    /// A ray meets the nearest body before the limit; a hidden one, or
    /// one beyond the wall, is not picked.
    #[test]
    fn the_ray_picks_the_visible_body_before_the_wall() {
        let mut w = world();
        let (mut p, _, _) = started(&mut w);
        let first = w.things.handle(0);
        assert_eq!(physics_body_at(&mut p, &w, [-100.0, 8.0, 0.0], [1.0, 0.0, 0.0], f64::INFINITY), Some(first));
        assert_eq!(physics_body_at(&mut p, &w, [-100.0, 8.0, 0.0], [1.0, 0.0, 0.0], 50.0), None, "a wall before it");
        assert_eq!(physics_body_at(&mut p, &w, [100.0, 100.0, 0.0], [0.0, -1.0, 0.0], f64::INFINITY), None, "hidden");
        assert_eq!(physics_body_at(&mut p, &w, [-100.0, 8.0, 0.0], [-1.0, 0.0, 0.0], f64::INFINITY), None);
    }

    /// `freeze` makes the body kinematic (and lets go of it if held);
    /// `unfreeze` only a frozen one.
    #[test]
    fn a_frozen_body_is_kinematic_until_let_go() {
        let mut w = world();
        let (mut p, mut log, _) = started(&mut w);
        let h = w.things.handle(0);
        let mut frozen = Frozen::default();
        let mut held = Some(h);
        assert!(!frozen.unfreeze(&mut p, &mut w, &mut log, h), "not frozen");
        assert!(frozen.freeze(&mut p, &mut held, &mut w, &mut log, h));
        assert_eq!(held, None);
        assert!(p.soma.kinematic[0]);
        assert!(frozen.unfreeze(&mut p, &mut w, &mut log, h));
        assert!(!p.soma.kinematic[0]);
        let scenery = Handle { slot: 99, gen: 0 };
        assert!(!frozen.freeze(&mut p, &mut held, &mut w, &mut log, scenery), "no body");
    }
}

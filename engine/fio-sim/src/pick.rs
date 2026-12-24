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

use fio_geometry::brush::Solver;
use fio_geometry::kinds;
use fio_geometry::placement::rotation_matrix;
use fio_json::{Map, Value};
use fio_physics::MoverRuntime;
use fio_world::{Handle, Kind, ObjectRef, World};

use crate::brush_table::{resolve_row, Row};
use crate::props::PropPhysics;
use crate::writes::WriteLog;

/// `_physics_body_at(ray, limit)`: the physics Prop the ray from `origin`
/// along `direction` meets before `limit` (the nearest wall, actor, door
/// or mover; infinite: none), or `None`. A hidden or disabled one is not
/// picked.
pub fn physics_body_at(
    props: &mut PropPhysics,
    world: &World,
    origin: [f64; 3],
    direction: [f64; 3],
    limit: f64,
) -> Option<Handle> {
    let reach = if limit < f64::INFINITY { limit } else { 1e6 };
    let (row, distance) = props.soma.raycast(origin, direction, reach)?;
    let h = *props.things.get(row)?;
    let r = world.things.row(h)?;
    if world.things.is_off(r) || distance > reach {
        return None;
    }
    Some(h)
}

/// Smallest sphere an actor is picked by, so a tiny sprite can be clicked.
const MIN_RADIUS: f64 = 24.0;

/// `CLASS_SHADOW_CASTER`: a visible solid brush, which hides what is
/// behind it; a volume, glass, glow or clip does not.
fn hides(rec: &Map) -> bool {
    let on = |k: &str| rec.get(k).is_some_and(Value::truthy);
    let is = |k: &str, v: &str| rec.get(k).and_then(Value::as_str) == Some(v);
    !(on("authored_hidden")
        || on("is_trigger")
        || kinds::is_gravity_volume(rec)
        || kinds::is_section(rec)
        || kinds::is_water_or_fog(rec)
        || is("shader", "Fog")
        || is("shader", "Glass")
        || (is("shader", "Glow") && !on("glow_off"))
        || is("operation", "subtract")
        || kinds::is_clip(rec))
}

/// `_box_entries` of one row: where the ray enters its box as it is drawn;
/// infinite when it misses, or starts inside.
fn entry(row: &Row, o: [f64; 3], d: [f64; 3]) -> f64 {
    let b = &row.bounds;
    let mut o = [o[0] - b[0], o[1] - b[1], o[2] - b[2]];
    let mut d = d;
    let [x, y, z, angle] = row.rot.map(f64::from);
    if let Some(m) = rotation_matrix([x, y, z], angle) {
        let back = |v: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|i| m[0][i] * v[0] + m[1][i] * v[1] + m[2][i] * v[2])
        };
        (o, d) = (back(o), back(d));
    }
    let (mut enter, mut leave) = (f64::NEG_INFINITY, f64::INFINITY);
    for i in 0..3 {
        let half = b[3 + i];
        if d[i] == 0.0 {
            if o[i] < -half || o[i] > half {
                return f64::INFINITY;
            }
            continue;
        }
        let (a, c) = ((-half - o[i]) / d[i], (half - o[i]) / d[i]);
        enter = enter.max(a.min(c));
        leave = leave.min(a.max(c));
    }
    if enter <= leave && enter > 0.0 {
        enter
    } else {
        f64::INFINITY
    }
}

/// `pick_target_hit`: the actor, door or mover a ray (`d` of length 1)
/// meets first, before every wall, and how far it is; or none, and the
/// nearest wall's distance. A brush made prop_physics only hides (Python
/// picks it and calls it a mover, which takes none of a mover's words).
pub fn target_at(
    world: &World,
    solver: &dyn Solver,
    runtime: &dyn MoverRuntime,
    o: [f64; 3],
    d: [f64; 3],
) -> (Option<ObjectRef>, f64) {
    let brushes = &world.brushes;
    let placed: Vec<_> = (0..brushes.len())
        .map(|r| runtime.runtime(brushes.handle(r)))
        .collect();
    // Per brush: where the ray meets it if it hides, and if it is one.
    let met = fio_par::map_range(brushes.len(), 512, |r| {
        let rec = &brushes.records[r];
        let on = |k: &str| rec.get(k).is_some_and(Value::truthy);
        let (hides, moves) = (hides(rec), on("is_door") || on("is_mover"));
        if !hides && !moves {
            return (f64::INFINITY, f64::INFINITY);
        }
        let row = resolve_row(rec, solver, placed[r].as_ref());
        let t = if brushes.hidden(r) {
            f64::INFINITY
        } else {
            entry(&row, o, d)
        };
        (
            if hides { t } else { f64::INFINITY },
            if moves { t } else { f64::INFINITY },
        )
    });
    let wall = met.iter().fold(f64::INFINITY, |a, m| a.min(m.0));
    let mut best: Option<(ObjectRef, f64)> = None;
    for (r, m) in met.iter().enumerate() {
        // A door hides what is behind it, itself too: a hair of slack.
        if m.1.is_finite() && m.1 <= wall + 1e-6 && best.is_none_or(|b| m.1 < b.1) {
            best = Some((ObjectRef::Brush(brushes.handle(r)), m.1));
        }
    }
    let things = &world.things;
    let mut actor: Option<(ObjectRef, f64)> = None;
    for r in 0..things.len() {
        let p = &things.props[r];
        if !matches!(things.kinds[r], Kind::Monster | Kind::DeathmatchBot) || things.hidden(r) {
            continue;
        }
        let side = |k: &str| crate::entity_rows::float_property(p, k, 128.0);
        let radius = (side("sprite_width").max(side("sprite_height")) * 0.5).max(MIN_RADIUS);
        let c = things.pos[r].to_array();
        let oc = [o[0] - c[0], o[1] - c[1], o[2] - c[2]];
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let b = dot(oc, d);
        let disc = b * b - (dot(oc, oc) - radius * radius);
        if disc < 0.0 {
            continue;
        }
        // The eye inside: the far crossing is the one in front of it.
        let t = if -b - disc.sqrt() > 0.0 {
            -b - disc.sqrt()
        } else {
            disc.sqrt() - b
        };
        if t > 0.0 && t < wall && actor.is_none_or(|a| t < a.1) {
            actor = Some((ObjectRef::Thing(things.handle(r)), t));
        }
    }
    match (best, actor) {
        (Some(b), Some(a)) if b.1 < a.1 => (Some(b.0), b.1),
        (_, Some(a)) => (Some(a.0), a.1),
        (Some(b), None) => (Some(b.0), b.1),
        (None, None) => (None, wall),
    }
}

impl crate::session::PlaySession {
    /// `ViewPicking.actor_at(brushes=True)`: what a click along the ray
    /// picks: a monster, a door, a mover, or the physics Prop before them.
    /// `d` is of length 1.
    pub fn pick_at(&mut self, world: &World, o: [f64; 3], d: [f64; 3]) -> Option<ObjectRef> {
        let (target, limit) = target_at(world, &self.solver, &self.drawn_runtime(), o, d);
        let body = physics_body_at(&mut self.props, world, o, d, limit);
        body.map(ObjectRef::Thing).or(target)
    }

    /// Where `o` is now: a thing's position, a brush's centre where its
    /// runtime transform has it (`view_io_links.entity_position`).
    pub fn position_now(&self, world: &World, o: ObjectRef) -> Option<[f64; 3]> {
        match o {
            ObjectRef::Thing(h) => Some(world.things.pos[world.things.row(h)?].to_array()),
            ObjectRef::Brush(h) => {
                let row = world.brushes.row(h)?;
                if world.brushes.is_away(row) {
                    // Paged out: none that moves is.
                    return Some(crate::streaming::paging::centre_away(world, row));
                }
                let rec = &world.brushes.records[row];
                let b =
                    resolve_row(rec, &self.solver, self.drawn_runtime().runtime(h).as_ref()).bounds;
                Some([b[0], b[1], b[2]])
            }
        }
    }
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
    pub fn freeze(
        &mut self,
        props: &mut PropPhysics,
        held: &mut Option<Handle>,
        world: &mut World,
        log: &mut WriteLog,
        h: Handle,
    ) -> bool {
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
    pub fn unfreeze(
        &mut self,
        props: &mut PropPhysics,
        world: &mut World,
        log: &mut WriteLog,
        h: Handle,
    ) -> bool {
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

    /// A wall hides, a trigger does not; a door is picked where it is; the
    /// nearest of an actor and a door wins.
    #[test]
    fn a_ray_picks_the_first_actor_or_door_in_sight() {
        let doc = fio_json::parse(
            r#"{"brushes":[{"pos":[200,0,0],"size":[16,200,200],"id":"door","is_door":true},
              {"pos":[50,0,0],"size":[16,200,200],"id":"volume","is_trigger":true},
              {"pos":[0,0,200],"size":[200,200,16],"id":"wall"}],"things":[
              {"type":"monster","pos":[120,0,0],"properties":{"sprite_width":20.0,"sprite_height":20.0}},
              {"type":"monster","pos":[0,0,300],"properties":{}},
              {"type":"monster","pos":[0,300,0],"properties":{"hidden":true}}]}"#,
        )
        .unwrap();
        let w = World::from_level(&doc).unwrap();
        let geo = GeoCache::new();
        let at = |o, d| target_at(&w, &geo, &Still, o, d);
        let door = Some(ObjectRef::Brush(w.brushes.handle(0)));
        let actor = Some(ObjectRef::Thing(w.things.handle(0)));
        assert_eq!(at([0.0; 3], [1.0, 0.0, 0.0]), (actor, 96.0));
        assert_eq!(at([0.0, 30.0, 0.0], [1.0, 0.0, 0.0]), (door, 192.0));
        assert_eq!(
            at([0.0; 3], [0.0, 0.0, 1.0]),
            (None, 192.0),
            "behind the wall"
        );
        assert_eq!(
            at([0.0; 3], [0.0, 1.0, 0.0]),
            (None, f64::INFINITY),
            "hidden"
        );
        assert_eq!(
            at([200.0, 0.0, 0.0], [1.0, 0.0, 0.0]).0,
            None,
            "from inside the door"
        );
    }

    fn started(world: &mut World) -> (PropPhysics, WriteLog, SpatialGrid) {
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
        (p, log, grid)
    }

    /// A ray meets the nearest body before the limit; a hidden one, or
    /// one beyond the wall, is not picked.
    #[test]
    fn the_ray_picks_the_visible_body_before_the_wall() {
        let mut w = world();
        let (mut p, _, _) = started(&mut w);
        let first = w.things.handle(0);
        assert_eq!(
            physics_body_at(
                &mut p,
                &w,
                [-100.0, 8.0, 0.0],
                [1.0, 0.0, 0.0],
                f64::INFINITY
            ),
            Some(first)
        );
        assert_eq!(
            physics_body_at(&mut p, &w, [-100.0, 8.0, 0.0], [1.0, 0.0, 0.0], 50.0),
            None,
            "a wall before it"
        );
        assert_eq!(
            physics_body_at(
                &mut p,
                &w,
                [100.0, 100.0, 0.0],
                [0.0, -1.0, 0.0],
                f64::INFINITY
            ),
            None,
            "hidden"
        );
        assert_eq!(
            physics_body_at(
                &mut p,
                &w,
                [-100.0, 8.0, 0.0],
                [-1.0, 0.0, 0.0],
                f64::INFINITY
            ),
            None
        );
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
        assert!(
            !frozen.freeze(&mut p, &mut held, &mut w, &mut log, scenery),
            "no body"
        );
    }
}

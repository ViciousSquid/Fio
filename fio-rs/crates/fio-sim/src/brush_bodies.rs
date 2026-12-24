//! Brushes made `prop_physics` in a play session: which brushes Soma
//! simulates, the body each is registered as, and where each is drawn.
//!
//! Python reference:
//! * `engine/logic_collision.py::prepare_physics_brushes` -- with physics
//!   on, every `is_physics` brush that is not hidden and is playable
//!   (`brush_kinds.playable`: not also a trigger, mover, door, water, fog or
//!   gravity volume) is left to Soma: out of the static world (the spatial
//!   grid skips `_physics_body` brushes), registered after the physics
//!   models (`_bodies_of`);
//! * `engine/physics/brush_body.py::prepare` / `BrushBody` /
//!   `body_properties` -- the entity Soma knows the brush by: its centre
//!   (`world_box`), its settings as prop_physics properties, its mass its
//!   volume times its density;
//! * `engine/physics/soma.py::_shape_of` (a brush's box, or its baked mesh
//!   bounds with Collision Shape Mesh) and `_publish` (the body's pose as
//!   the brush's runtime transform, which the render table draws it at).
//!
//! Rust keeps none of Python's play keys on the record (`_physics_body`,
//! `_physics_entity`, `_body_geometry`, `_aabb_runtime`): the grid holds the
//! session's body set ([`fio_physics::SpatialGrid::set_physics_bodies`]),
//! [`crate::props::PropPhysics`] the row -> brush map, and [`BrushPoses`]
//! the published transforms, which [`PlayRuntime`] hands the brush table
//! beside the movers'. Stop therefore has nothing to undo.
//!
//! With Settings > Physics off (`World::physics_off`, Python's
//! `session_runtime.physics_enabled`) a physics brush stays scenery.

use std::sync::Arc;

use fio_geometry::brush::{brush_has_geometry, get_convex, local_convex, Solver};
use fio_geometry::kinds;
use fio_geometry::placement::{self, Runtime};
use fio_json::{Map, Value};
use fio_physics::brush_body;
use fio_physics::mesh_columns::MeshColumns;
use fio_physics::soma::player::Transform;
use fio_physics::soma::{BodyDesc, TIER_NEAR};
use fio_physics::MoverRuntime;
use fio_world::change_log::ChangeLog;
use fio_world::fasthash::FastMap as HashMap;
use fio_world::{Handle, World};

fn truthy(rec: &Map, key: &str) -> bool {
    rec.get(key).is_some_and(Value::truthy)
}

/// `prepare_physics_brushes`' choice: the brushes Soma simulates this
/// session, in brush order.
pub fn session_bodies(world: &World) -> Vec<Handle> {
    if world.physics_off {
        return Vec::new();
    }
    let store = &world.brushes;
    (0..store.len())
        .filter(|&r| {
            let rec = &store.records[r];
            brush_body::is_physics_brush(rec) && !truthy(rec, "hidden") && kinds::playable(rec)
        })
        .map(|r| store.handle(r))
        .collect()
}

/// `brush.get(key) or default` as three floats.
fn seq3(rec: &Map, key: &str, default: [f64; 3]) -> [f64; 3] {
    rec.get(key)
        .filter(|v| v.truthy())
        .and_then(Value::as_vec3)
        .unwrap_or(default)
}

/// The body `prepare` + `register_body` make of one brush made
/// `prop_physics`. `baked`: the brush was baked to Mesh collision at Play
/// start (`_collision_mode == 'mesh'`, [`fio_physics::SpatialGrid::is_baked`]),
/// with its prepared triangles if any is usable.
pub fn body_of(
    rec: &Map,
    solver: &dyn Solver,
    baked: Option<Option<Arc<MeshColumns>>>,
) -> BodyDesc {
    // `body_properties`, read straight from the brush's settings (no
    // properties map is built): `setting` gives the default when unset.
    let num = |k: &str, d: f64| match fio_geometry::py::py_float(&brush_body::setting(rec, k)) {
        Some(x) if x.is_finite() => x,
        _ => d,
    };
    let flag = |k: &str| brush_body::setting(rec, k).truthy();
    // `prepare`: an unclipped brush is its box whatever its Collision
    // Shape says (the common case: nothing is solved for it); a clipped
    // one with Mesh keeps its baked faces' bounds.
    let mesh = brush_has_geometry(rec)
        && baked.is_some()
        && fio_geometry::py::py_str(&brush_body::setting(rec, "physics_collision")).to_lowercase()
            != "aabb";
    // `BrushBody.pos`: the brush's centre (`world_box`, no runtime yet).
    let wb = placement::authored_box(rec, solver);
    let origin = [wb[0], wb[1], wb[2]];
    // `_shape_of` with no `_body_local`.
    let bounds = if mesh {
        get_convex(rec, solver)
            .filter(|c| c.is_valid())
            .map(|c| c.collision_bounds())
    } else {
        None
    };
    let (world_centre, half) = match bounds {
        Some((lo, hi)) => (
            [
                (lo.x + hi.x) * 0.5,
                (lo.y + hi.y) * 0.5,
                (lo.z + hi.z) * 0.5,
            ],
            [
                (hi.x - lo.x) * 0.5,
                (hi.y - lo.y) * 0.5,
                (hi.z - lo.z) * 0.5,
            ],
        ),
        None => {
            let size = seq3(rec, "size", [64.0; 3]);
            (
                seq3(rec, "pos", [0.0; 3]),
                [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5],
            )
        }
    };
    // `qmat(q).T @ (world_centre - origin)` with the unturned `q`: BLAS's
    // sum from +0 (a -0.0 comes out +0.0).
    let local_centre = std::array::from_fn(|k| (world_centre[k] - origin[k]) + 0.0);
    // `np.maximum(half, 0.5)` (Soma::shape_of takes `abs` first, for a
    // model's box; a brush's half is not made positive).
    let local_half = half.map(|h| if h.is_nan() { h } else { h.max(0.5) });
    let bounciness = num("physics_bounciness", 0.0);
    BodyDesc {
        origin,
        rotation: Some([0.0; 3]),
        local_centre,
        local_half,
        rolls: flag("physics_rolls"),
        topples: flag("physics_topples"),
        // `brush_body`: a brush that topples goes over as a box, never as
        // a barrel.
        round: false,
        // Its volume times its density (only a clipped brush's shape is
        // solved for it).
        mass: brush_body::mass(rec, solver),
        // `if props.get('bounciness')`.
        bounciness: if bounciness != 0.0 { bounciness } else { 0.0 },
        falls: flag("physics_gravity"),
        coarse: false,
        angular_damping: num("physics_angular_damping", 0.12),
        // A carryable brush's `drop_angular_velocity`, as a prop_physics's
        // (Rust-only: Python never carries a brush).
        drop_spin: rec
            .get("drop_angular_velocity")
            .filter(|v| v.truthy())
            .and_then(Value::as_vec3)
            .unwrap_or([0.0; 3]),
        friction: num("physics_friction", 0.55),
        linear_damping: num("physics_linear_damping", 0.08),
        solid: flag("physics_solid"),
        physics_enabled: true,
        // `BrushBody.properties` has no `disabled`, `hidden` or tier.
        inactive: false,
        tier: TIER_NEAR,
        // A clipped brush with Mesh collision meets bodies as its faces
        // while it stands as placed, and the player as them always.
        mesh: if mesh { baked.flatten() } else { None },
        faces: if mesh {
            local_convex(rec, solver)
        } else {
            None
        },
    }
}

/// `Soma.runtime_entries` for the brushes made `prop_physics`: each body's
/// pose as its brush's runtime transform, as last published.
#[derive(Clone, Debug, Default)]
pub struct BrushPoses {
    entries: HashMap<Handle, Runtime>,
    /// Every change of any transform (`note_runtime_change`).
    changes: ChangeLog<Handle>,
}

impl BrushPoses {
    /// `_publish`'s brush part: the brush drawn at `t` from now on.
    pub fn publish(&mut self, h: Handle, t: Transform) {
        let rt = Runtime {
            centre: [t[0], t[1], t[2]],
            axis: [t[3], t[4], t[5]],
            angle: t[6],
        };
        if self.entries.insert(h, rt) != Some(rt) {
            self.changes.note(h);
            self.changes.trim(0);
        }
    }

    /// Moves with every change of any transform.
    pub fn generation(&self) -> u64 {
        self.changes.version()
    }

    /// The brushes whose transforms have changed since `generation` was this
    /// ([`MoverRuntime::moved_since`]).
    pub fn moved_since(&self, generation: u64) -> Option<&[Handle]> {
        self.changes.since(generation)
    }

    pub fn get(&self, h: Handle) -> Option<Runtime> {
        self.entries.get(&h).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Every runtime source of a play session, as `brush_placement.runtime_of`
/// asks them: the mover table, then Soma's brushes.
pub struct PlayRuntime<'a> {
    pub movers: &'a dyn MoverRuntime,
    pub bodies: &'a BrushPoses,
}

impl MoverRuntime for PlayRuntime<'_> {
    fn runtime(&self, brush: Handle) -> Option<Runtime> {
        self.movers
            .runtime(brush)
            .or_else(|| self.bodies.get(brush))
    }
    fn generation(&self) -> u64 {
        // Both only grow: the sum moves whenever either does.
        self.movers
            .generation()
            .wrapping_add(self.bodies.generation())
    }
}

impl crate::session::PlaySession {
    /// Where Play's dynamic brushes are now: the movers and doors, then the
    /// brushes made prop_physics (what the brush table reads; the 3D view
    /// draws them where [`Self::drawn_runtime`] has them).
    pub fn brush_runtime(&self) -> PlayRuntime<'_> {
        PlayRuntime {
            movers: &self.gameplay.state.movers,
            bodies: &self.props.brush_poses,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_geometry::brush::Solve;

    fn world(brushes: &str) -> World {
        let doc = fio_json::parse(&format!(
            r#"{{"version":5,"brushes":{brushes},"things":[]}}"#
        ))
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    /// `prepare_physics_brushes`: hidden ones and ones that are also
    /// another kind stay scenery.
    #[test]
    fn only_playable_shown_physics_brushes_are_bodies() {
        let w = world(
            r#"[{"id":"a","pos":[0,32,0],"size":[64,64,64],"is_physics":true},
                {"id":"b","pos":[0,32,0],"size":[64,64,64]},
                {"id":"c","pos":[0,32,0],"size":[64,64,64],"is_physics":true,"hidden":true},
                {"id":"d","pos":[0,32,0],"size":[64,64,64],"is_physics":true,"is_trigger":true},
                {"id":"e","pos":[9,32,0],"size":[32,32,32],"is_physics":true}]"#,
        );
        let got = session_bodies(&w);
        assert_eq!(got, [w.brushes.handle(0), w.brushes.handle(4)]);
    }

    /// `body_properties` + `_shape_of`: a box brush is its box, centred on
    /// itself, weighing its volume at its density; a toppling one stays a box.
    #[test]
    fn a_box_brush_is_its_box() {
        let w = world(
            r#"[{"id":"a","pos":[1,32,-2],"size":[96,80,72],"is_physics":true,"physics_topples":true,"physics_density":2.0,"physics_friction":0.2}]"#,
        );
        let d = body_of(&w.brushes.records[0], &Solve, None);
        assert_eq!(d.origin, [1.0, 32.0, -2.0]);
        assert_eq!(d.local_centre, [0.0; 3]);
        assert_eq!(d.local_half, [48.0, 40.0, 36.0]);
        assert!(d.topples && !d.round && !d.rolls);
        assert_eq!(d.mass, 2.0 * 20.0 * 96.0 * 80.0 * 72.0 / 262144.0);
        assert_eq!(d.friction, 0.2);
        assert!(d.solid && d.falls && d.physics_enabled && d.mesh.is_none());
        assert_eq!(
            fio_physics::soma::Soma::shape_of(&d).0,
            fio_physics::rigid::BOX
        );
    }

    /// A carryable brush let go of spins as its `drop_angular_velocity`
    /// says, as a prop_physics does (Rust-only).
    #[test]
    fn a_brush_drops_with_its_drop_spin() {
        let w = world(
            r#"[{"id":"a","pos":[0,32,0],"size":[64,64,64],"is_physics":true,"drop_angular_velocity":[0,90,0]},
                {"id":"b","pos":[0,32,0],"size":[64,64,64],"is_physics":true}]"#,
        );
        assert_eq!(
            body_of(&w.brushes.records[0], &Solve, None).drop_spin,
            [0.0, 90.0, 0.0]
        );
        assert_eq!(
            body_of(&w.brushes.records[1], &Solve, None).drop_spin,
            [0.0; 3]
        );
    }

    #[test]
    fn poses_bump_the_generation_only_when_they_change() {
        let mut p = BrushPoses::default();
        let h = Handle { slot: 3, gen: 1 };
        p.publish(h, [1.0, 2.0, 3.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(p.generation(), 1);
        p.publish(h, [1.0, 2.0, 3.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(p.generation(), 1);
        p.publish(h, [1.0, 2.0, 3.0, 1.0, 0.0, 0.0, 30.0]);
        assert_eq!(p.generation(), 2);
        let rt = PlayRuntime {
            movers: &fio_physics::Still,
            bodies: &p,
        };
        assert_eq!(rt.runtime(h).unwrap().angle, 30.0);
        assert_eq!(rt.generation(), 2);
    }
}

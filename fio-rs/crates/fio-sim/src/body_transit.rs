//! The session's physics world as the portals see it
//! ([`crate::portals::BodyWorld`]): Soma's broad phase, its bodies' poses,
//! `teleport_body` + `gravity_moved`, and the walls a body must come out
//! clear of (`LogicPortals._box_fits` with no holes); and the body part of
//! `_push_from_exit`.

use fio_physics::{Extras, MeshWorld, MoverRuntime, Player, Scene, SpatialGrid};
use fio_geometry::GeoCache;
use fio_world::{Handle, World};

use crate::portals::{BodyCandidate, BodyState, BodyWorld, EXIT_PUSH_BODY_SPEED};
use crate::props::PropPhysics;
use crate::writes::WriteLog;

type P3 = [f64; 3];

/// One tick's borrow of what a body transit touches.
pub struct SessionBodies<'a> {
    pub world: &'a mut World,
    pub log: &'a mut WriteLog,
    pub props: &'a mut PropPhysics,
    pub grid: &'a SpatialGrid,
    pub movers: &'a [Handle],
    pub doors: &'a [Handle],
    pub runtime: &'a dyn MoverRuntime,
    pub solver: &'a GeoCache,
    pub meshes: &'a MeshWorld,
    /// Scratch for the broad phase.
    pub rows: Vec<fio_physics::soma::query::PortalCandidate>,
}

impl BodyWorld for SessionBodies<'_> {
    fn has_bodies(&self) -> bool {
        !self.props.soma.is_empty()
    }

    fn physics_steps(&self) -> u64 {
        self.props.soma.physics_steps
    }

    fn candidates(&mut self, lo: P3, hi: P3, out: &mut Vec<BodyCandidate>) {
        out.clear();
        self.props.soma.portal_candidates(lo, hi, &mut self.rows);
        let things = &self.props.things;
        // Brush bodies (no thing) do not go through portals yet.
        out.extend(
            self.rows
                .iter()
                .filter(|c| things[c.row] != crate::props::NO_THING)
                .map(|c| BodyCandidate {
                    entity: things[c.row],
                    centre: c.centre,
                    reach: c.reach,
                }),
        );
    }

    fn body(&self, entity: Handle) -> Option<BodyState> {
        let row = self.props.row_of(entity)?;
        let s = &self.props.soma;
        Some(BodyState {
            centre: s.rows.position[row],
            orientation: s.rows.orientation[row],
            velocity: s.rows.velocity[row],
            spin: s.rows.spin[row],
            half_extents: s.half_extents(row),
            sphere: s.shape(row) == "sphere",
        })
    }

    fn fits(&self, lo: P3, hi: P3) -> bool {
        let scene = Scene {
            world: self.world,
            grid: Some(self.grid),
            movers: self.movers,
            doors: self.doors,
            runtime: self.runtime,
            terrain: None,
            solver: self.solver,
            gravity: None,
            zero_g: false,
        };
        let ex = Extras {
            holes: &[],
            meshes: Some(self.meshes),
            frame: None,
            bodies: &[],
        };
        Player::box_fits(&scene, &ex, lo, hi)
    }

    fn teleport(&mut self, entity: Handle, at: P3, q: [f64; 4], velocity: P3, spin: P3) -> bool {
        if !self.props.teleport(self.world, self.log, entity, at, q, Some(velocity), Some(spin)) {
            return false;
        }
        // The exit's gravity at once, with no grace from the entrance's.
        if let Some(row) = self.props.row_of(entity) {
            self.props.soma.gravity_moved(row);
        }
        true
    }
}

/// `_push_from_exit`'s bodies: each body in `lo..hi` pushed out along the
/// exit's `normal` at [`EXIT_PUSH_BODY_SPEED`] (an impulse of that speed
/// times its mass), at once.
pub fn push_bodies_from_exit(props: &mut PropPhysics, lo: P3, hi: P3, normal: P3, scratch: &mut Vec<usize>) {
    if props.soma.is_empty() {
        return;
    }
    props.soma.bodies_in_box(lo, hi, scratch);
    for &row in scratch.iter() {
        let speed = EXIT_PUSH_BODY_SPEED * props.soma.mass[row];
        props.soma.impulse(row, [normal[0] * speed, normal[1] * speed, normal[2] * speed], None);
    }
}

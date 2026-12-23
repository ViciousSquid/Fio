//! **The physics seam.** Everything an explosion asks of the physics world
//! goes through [`BlastPush`] and nowhere else: the blast's shove of
//! physics Props (`physics.impulse(prop, vec, point=near)`), a shot's jolt
//! (`LogicCombat._jolt`), a husk thrown and debris flung (`physics.wake`
//! plus `body.angular_velocity`), the player's blame (`blame_player`), and
//! the bodies made or taken away mid-session (`collision_runtime.sync_things`).
//!
//! The one implementation is on [`PropPhysics`], over Soma:
//! `Soma::impulse` (`fio_physics::soma::control`), `Soma::wake` then the
//! row's `spin` (`body.angular_velocity = ...`), `Soma::blame_player`, and
//! [`PropPhysics::sync_things`] for bodies made or taken away mid-session.
//!
//! (`Soma::impulse_radial`, the engine's own radial push, is not what
//! Python's blast uses: it pushes each Prop from `props_within` at the
//! point of its box nearest the blast, solid or not.)

use fio_physics::SpatialGrid;
use fio_world::Handle;

use crate::io_host::Parts;

use crate::props::PropPhysics;

/// A body as `_throw` reads it (`body.mass`, `orientation`, `centre`,
/// `half_extents`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyPose {
    /// Kilograms.
    pub mass: f64,
    /// `(w, x, y, z)`.
    pub orientation: [f64; 4],
    pub centre: [f64; 3],
    pub half_extents: [f64; 3],
}

/// What explosions ask of the physics world.
pub trait BlastPush {
    /// `physics.get_body(thing)`: the body standing for the thing, if any.
    fn body(&self, thing: Handle) -> Option<BodyPose>;
    /// `physics.impulse(thing, impulse, point=point)`: kilograms times
    /// units a second, at `point` (`None`: the centre of mass). True when
    /// a body took it.
    fn impulse(&mut self, thing: Handle, impulse: [f64; 3], point: Option<[f64; 3]>) -> bool;
    /// `physics.wake(thing, velocity)`, then `body.angular_velocity =
    /// spin` when given.
    fn wake(&mut self, thing: Handle, velocity: [f64; 3], spin: Option<[f64; 3]>);
    /// `physics.blame_player(thing)`: what the body does next is the
    /// doing of player `by`.
    fn blame_player(&mut self, thing: Handle, by: u32);
    /// `collision_runtime.sync_things(present, gone)`: bodies made for
    /// things added (debris) or re-read (a barrel blown up, a husk gone),
    /// and taken away for things removed. `blown`: the things of `present`
    /// blown up this session and not husks (nothing is there).
    fn sync_bodies(&mut self, parts: &mut Parts<'_>, grid: &SpatialGrid, present: &[Handle], gone: &[Handle], blown: &[Handle]);
    /// `len(physics.bodies)`.
    fn count(&self) -> usize;
    /// `physics.on_impact(thing, ...)`: its hard knocks are told from now on
    /// ([`PropPhysics::take_impacts`]).
    fn on_impact(&mut self, thing: Handle);
    /// How many are listened to so.
    fn listened(&self) -> usize;
    /// The brushes made `prop_physics` (`_physics_brushes`) that have a
    /// body: the brush, its centre and its runtime transform.
    fn brushes(&self) -> Vec<(Handle, [f64; 3], Option<fio_geometry::placement::Runtime>)>;
    /// [`impulse`](Self::impulse) and [`blame_player`](Self::blame_player)
    /// for a brush's body.
    fn impulse_brush(&mut self, brush: Handle, impulse: [f64; 3], point: [f64; 3], blamed: Option<u32>);
}

impl BlastPush for PropPhysics {
    fn body(&self, thing: Handle) -> Option<BodyPose> {
        let row = self.row_of(thing)?;
        let rows = &self.soma.rows;
        Some(BodyPose {
            mass: self.soma.mass[row],
            orientation: rows.orientation[row],
            centre: rows.position[row],
            half_extents: rows.half[row],
        })
    }

    fn impulse(&mut self, thing: Handle, impulse: [f64; 3], point: Option<[f64; 3]>) -> bool {
        match self.row_of(thing) {
            Some(row) => self.soma.impulse(row, impulse, point),
            None => false,
        }
    }

    fn wake(&mut self, thing: Handle, velocity: [f64; 3], spin: Option<[f64; 3]>) {
        let Some(row) = self.row_of(thing) else { return };
        self.soma.wake(row, Some(velocity));
        if let Some(spin) = spin {
            self.soma.rows.spin[row] = spin;
        }
    }

    fn blame_player(&mut self, thing: Handle, by: u32) {
        if let Some(row) = self.row_of(thing) {
            self.soma.acting = by;
            self.soma.blame_player(row);
        }
    }

    fn sync_bodies(&mut self, parts: &mut Parts<'_>, grid: &SpatialGrid, present: &[Handle], gone: &[Handle], blown: &[Handle]) {
        let mut assets = crate::assets::Assets::new(parts.root);
        self.sync_things(parts.world, grid, parts.writes, &mut assets, present, gone, blown);
    }

    fn count(&self) -> usize {
        self.soma.len()
    }

    fn listened(&self) -> usize {
        self.soma.impact_listeners.len()
    }

    fn on_impact(&mut self, thing: Handle) {
        if let Some(row) = self.row_of(thing) {
            self.soma.on_impact(row, 0);
        }
    }

    fn brushes(&self) -> Vec<(Handle, [f64; 3], Option<fio_geometry::placement::Runtime>)> {
        let of = |(row, b): (usize, &Option<Handle>)| {
            b.map(|b| (b, self.soma.rows.position[row], self.brush_poses.get(b)))
        };
        self.brushes.iter().enumerate().filter_map(of).collect()
    }

    fn impulse_brush(&mut self, brush: Handle, impulse: [f64; 3], point: [f64; 3], blamed: Option<u32>) {
        if let Some(row) = self.row_of_brush(brush) {
            self.soma.impulse(row, impulse, Some(point));
            if let Some(by) = blamed {
                self.soma.acting = by;
                self.soma.blame_player(row);
            }
        }
    }
}

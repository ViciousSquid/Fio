//! **The physics seam.** Everything an explosion asks of the physics world
//! goes through [`BlastPush`] and nowhere else: the blast's shove of
//! physics Props (`physics.impulse(prop, vec, point=near)`), a shot's jolt
//! (`LogicCombat._jolt`), a husk thrown and debris flung (`physics.wake`
//! plus `body.angular_velocity`), the player's blame (`blame_player`), and
//! the bodies made or taken away mid-session (`collision_runtime.sync_things`).
//!
//! The one implementation is on [`PropPhysics`]: it reads bodies from
//! Soma's rows but **moves nothing yet**. The integrator wires the four
//! mutating methods below to `Soma::impulse` (`fio_physics::soma::control`),
//! `Soma::wake` and the rows' `spin`, Soma's `blame`, and Soma's
//! mid-session registration, in this one place; nothing else in
//! `crate::explosions` or `crate::combat` needs to change.
//!
//! (`Soma::impulse_radial`, the engine's own radial push, is not what
//! Python's blast uses: it pushes each Prop from `props_within` at the
//! point of its box nearest the blast, solid or not.)

use fio_world::Handle;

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
    /// player's doing.
    fn blame_player(&mut self, thing: Handle);
    /// `collision_runtime.sync_things(present, gone)`: bodies made for
    /// things added (debris) or re-read (a barrel blown up, a husk gone),
    /// and taken away for things removed.
    fn sync_bodies(&mut self, present: &[Handle], gone: &[Handle]);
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
        // SEAM (not wired yet): `self.soma.impulse(row, impulse, point)`.
        let _ = (self.row_of(thing), impulse, point);
        false
    }

    fn wake(&mut self, thing: Handle, velocity: [f64; 3], spin: Option<[f64; 3]>) {
        // SEAM (not wired yet): `self.soma.wake(row, Some(velocity))`, then
        // the row's spin set to `spin`.
        let _ = (self.row_of(thing), velocity, spin);
    }

    fn blame_player(&mut self, thing: Handle) {
        // SEAM (not wired yet): `self.soma.blame[row] = true`.
        let _ = self.row_of(thing);
    }

    fn sync_bodies(&mut self, present: &[Handle], gone: &[Handle]) {
        // SEAM (not wired yet): register the bodies of `present` that are
        // physics models and are not rows yet (debris), drop the rows of
        // `gone`. A hidden barrel's body already sleeps through
        // `PropPhysics::refresh_flags`.
        let _ = (present, gone);
    }
}

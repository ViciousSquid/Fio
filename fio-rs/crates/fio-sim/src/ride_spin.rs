//! A player standing on something that turns turns with it (owner,
//! 2026-12-16: a deliberate deviation from Python, whose movers, doors and
//! group followers only carry a rider by how far their centre moved).
//!
//! Once a tick, after the movers, doors, groups, Rotate animations and the
//! carried models have run and carried the rider by their translation, the
//! brush the player stands on is compared with how it was placed at the
//! head of the tick (`MoverTable::runtime`: movers, rotating movers,
//! swinging doors, group followers turning with their leader, and the
//! collision proxies of Rotate / carried models). When its spin changed,
//! the player's position orbits its centre by the change
//! (`p' = c + R_now R_then^T (p - c)`) and their view yaw turns by the
//! angle's vertical component (a tilted axis never rolls or pitches the
//! view). A model proxy's rider is already orbited by
//! `CarriedModels::follow` (as in Python): it only turns the view.

use fio_geometry::brush::Solver;
use fio_geometry::placement::{authored_box, rotation_matrix, Rot3, Runtime};
use fio_physics::player::Player;
use fio_physics::{Ground, MoverRuntime};
use fio_world::{Handle, World};

use crate::movers::MoverTable;

/// What the player stood on at the head of the tick, and how it was placed.
#[derive(Clone, Copy, Debug)]
pub struct SpinStart {
    ground: Handle,
    runtime: Option<Runtime>,
}

/// The brush (or model proxy) the player stands on now, and its transform.
pub fn start(table: &MoverTable, player: &Player) -> Option<SpinStart> {
    match player.ground_object {
        Some(Ground::Brush(h)) => Some(SpinStart {
            ground: h,
            runtime: table.runtime(h),
        }),
        _ => None,
    }
}

fn turn_of(rt: Option<&Runtime>) -> (Option<Rot3>, f64, [f64; 3]) {
    match rt {
        Some(r) if r.angle != 0.0 && r.angle.is_finite() => {
            (rotation_matrix(r.axis, r.angle), r.angle, r.axis)
        }
        _ => (None, 0.0, [0.0, 1.0, 0.0]),
    }
}

/// Where the centre of the brush `h` is: its runtime's, or as authored.
fn centre_of(rt: Option<&Runtime>, h: Handle, world: &World, solver: &dyn Solver) -> Option<[f64; 3]> {
    match rt {
        Some(r) => Some(r.centre),
        None => world.brushes.record(h).map(|rec| {
            let b = authored_box(rec, solver);
            [b[0], b[1], b[2]]
        }),
    }
}

/// [`start`] for a rider nothing else carries (split screen's Player 2),
/// with where the brush was.
pub fn start_whole(
    table: &MoverTable,
    world: &World,
    solver: &dyn Solver,
    player: &Player,
) -> Option<(SpinStart, [f64; 3])> {
    let s = start(table, player)?;
    let at = centre_of(s.runtime.as_ref(), s.ground, world, solver)?;
    Some((s, at))
}

/// Carry that rider by the brush's whole move, then round its spin.
pub fn carry_whole(
    start: Option<(SpinStart, [f64; 3])>,
    table: &MoverTable,
    world: &World,
    solver: &dyn Solver,
    player: &mut Player,
) {
    let Some((s, was)) = start else { return };
    let now = table.runtime(s.ground);
    let Some(at) = centre_of(now.as_ref(), s.ground, world, solver) else {
        return;
    };
    if at != was {
        player.pos.x += (at[0] - was[0]) as f32;
        player.pos.y += (at[1] - was[1]) as f32;
        player.pos.z += (at[2] - was[2]) as f32;
    }
    carry(Some(s), table, world, solver, player);
}

/// Carry the rider round the spin made since [`start`].
pub fn carry(
    start: Option<SpinStart>,
    table: &MoverTable,
    world: &World,
    solver: &dyn Solver,
    player: &mut Player,
) {
    let Some(s) = start else { return };
    if player.ground_object != Some(Ground::Brush(s.ground)) {
        return;
    }
    let now = table.runtime(s.ground);
    let (r0, a0, axis0) = turn_of(s.runtime.as_ref());
    let (r1, a1, axis1) = turn_of(now.as_ref());
    if a0 == a1 && (r0.is_none() || axis0 == axis1) {
        return; // no turn this tick
    }
    // The yaw: the turn's vertical component, about a steady axis (a turn
    // from rest or to rest has one axis too).
    let axis = if r1.is_some() { axis1 } else { axis0 };
    if r0.is_none() || r1.is_none() || axis0 == axis1 {
        let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
        if len > 0.0 {
            player.angle += (a1 - a0).to_radians() * (axis[1] / len);
        }
    }
    if fio_physics::grid::scenery_index(s.ground).is_some() {
        return; // CarriedModels::follow orbited the rider
    }
    // The centre now: the runtime's, or where it was authored.
    let centre = match &now {
        Some(r) => r.centre,
        None => match world.brushes.record(s.ground) {
            Some(rec) => {
                let b = authored_box(rec, solver);
                [b[0], b[1], b[2]]
            }
            None => return,
        },
    };
    // R_now R_then^T (p - c).
    let p = [
        f64::from(player.pos.x),
        f64::from(player.pos.y),
        f64::from(player.pos.z),
    ];
    let mut d = [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]];
    if let Some(t) = r0 {
        d = [
            t[0][0] * d[0] + t[1][0] * d[1] + t[2][0] * d[2],
            t[0][1] * d[0] + t[1][1] * d[1] + t[2][1] * d[2],
            t[0][2] * d[0] + t[1][2] * d[1] + t[2][2] * d[2],
        ];
    }
    if let Some(t) = r1 {
        d = [
            t[0][0] * d[0] + t[0][1] * d[1] + t[0][2] * d[2],
            t[1][0] * d[0] + t[1][1] * d[1] + t[1][2] * d[2],
            t[2][0] * d[0] + t[2][1] * d[1] + t[2][2] * d[2],
        ];
    }
    player.pos.x = (centre[0] + d[0]) as f32;
    player.pos.y = (centre[1] + d[1]) as f32;
    player.pos.z = (centre[2] + d[2]) as f32;
}

//! Which way is up. Under a gravity volume a wall or a ceiling is somebody's
//! floor; everything navigation knows of floors, steps and walls it asks in
//! a frame of theirs, where up is +y as ever ([`Turned`]).

use crate::body::{Block, Walls, DEEPEST_DROP};
use crate::P3;
use fio_geometry::gravity::DIRECTIONS;

/// The six ways up a body can stand, by their numbers (as the monsters'
/// `SPRITE_UPS`): 0 is the world's.
pub const UPS: [P3; 6] = [
    [0.0, 1.0, 0.0],
    [0.0, -1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.0, 0.0, -1.0],
    [1.0, 0.0, 0.0],
    [-1.0, 0.0, 0.0],
];

/// The number of the up opposite `down`; 0, when it is none of them.
pub fn up_of(down: P3) -> u8 {
    let up = down.map(|v| 0.0 - v);
    UPS.iter().position(|u| *u == up).unwrap_or(0) as u8
}

/// Upside down to one who stands so.
pub fn opposite(up: u8) -> u8 {
    up ^ 1
}

/// The gravity that holds a body standing so: a volume's direction, by name.
pub fn gravity_name(up: u8) -> &'static str {
    fio_geometry::gravity::direction_name(UPS[usize::from(up)].map(|v| 0.0 - v))
}

/// The up under the gravity of that name.
pub fn up_named(gravity: &str) -> Option<u8> {
    let found = DIRECTIONS.iter().find(|d| d.0 == gravity)?;
    Some(up_of(found.1))
}

/// The world's axis an up lies along, and its sign.
fn axis(up: u8) -> (usize, f64) {
    [(1, 1.0), (1, -1.0), (2, 1.0), (2, -1.0), (0, 1.0), (0, -1.0)][usize::from(up)]
}

/// A place of the world in the frame of one who stands so.
pub fn local(up: u8, p: P3) -> P3 {
    let (k, s) = axis(up);
    let mut out = p;
    out.swap(1, k);
    out[1] *= s;
    out
}

/// And back.
pub fn world(up: u8, p: P3) -> P3 {
    let (k, s) = axis(up);
    let mut out = p;
    out[1] *= s;
    out.swap(1, k);
    out
}

/// A place `by` above `p`, for one who stands so.
pub fn above(up: u8, p: P3, by: f64) -> P3 {
    let (k, s) = axis(up);
    let mut out = p;
    out[k] += s * by;
    out
}

/// How far apart two places are across the floor of one who stands so.
pub fn flat(up: u8, a: P3, b: P3) -> f64 {
    let (a, b) = (local(up, a), local(up, b));
    fio_physics::num::py_hypot(a[0] - b[0], a[2] - b[2])
}

/// How much higher `a` is than `b`.
pub fn rise(up: u8, a: P3, b: P3) -> f64 {
    local(up, a)[1] - local(up, b)[1]
}

/// Where somebody stands: their feet, and which way up they are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Foot {
    pub at: P3,
    pub up: u8,
}

impl From<P3> for Foot {
    fn from(at: P3) -> Foot {
        Foot { at, up: 0 }
    }
}

impl Foot {
    /// The middle of one so tall.
    pub fn middle(self, tall: f64) -> P3 {
        above(self.up, self.at, tall * 0.5)
    }
}

/// What gravity does somewhere, for a monster.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pull {
    pub up: u8,
    /// The volume it is from (its place in some list); `None`: the world.
    pub volume: Option<usize>,
    /// It holds nobody.
    pub adrift: bool,
}

impl Pull {
    /// Whether one stands there that way up.
    pub fn holds(self, up: u8) -> bool {
        self.up == up && !self.adrift
    }
}

/// The walls as one sees them who stands another way up, or in a volume:
/// each is its box, as it is for whoever a volume holds.
pub struct Turned<'a, W> {
    pub walls: &'a W,
    pub up: u8,
}

impl<W: Walls> Walls for Turned<'_, W> {
    fn each(&self, mut lo: P3, hi: P3, f: &mut dyn FnMut(&Block) -> bool) -> bool {
        // (Down is as far as anybody falls: it may be along the squares that
        // walls are filed under.)
        lo[1] = lo[1].max(hi[1] - DEEPEST_DROP - 256.0);
        let (a, b) = (world(self.up, lo), world(self.up, hi));
        let (lo, hi) = ([0, 1, 2].map(|k| a[k].min(b[k])), [0, 1, 2].map(|k| a[k].max(b[k])));
        self.walls.each(lo, hi, &mut |b| {
            let (p, q) = (local(self.up, b.lo), local(self.up, b.hi));
            f(&Block {
                lo: [0, 1, 2].map(|k| p[k].min(q[k])),
                hi: [0, 1, 2].map(|k| p[k].max(q[k])),
                planes: &[],
                is_door: b.is_door,
                is_mover: b.is_mover,
                id: b.id,
                row: b.row,
            })
        })
    }

    fn ground(&self, x: f64, z: f64) -> Option<f64> {
        (self.up == 0).then(|| self.walls.ground(x, z)).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_there_and_back() {
        let p = [3.0, 5.0, -7.0];
        for up in 0..6u8 {
            assert_eq!(world(up, local(up, p)), p);
            assert_eq!(local(up, UPS[usize::from(up)]), [0.0, 1.0, 0.0], "{up}");
            assert_eq!(rise(up, above(up, p, 9.0), p), 9.0);
            assert_eq!(flat(up, above(up, p, 9.0), p), 0.0);
            assert_eq!(up_named(gravity_name(up)), Some(up));
        }
        assert_eq!((gravity_name(0), gravity_name(1), gravity_name(4)), ("down", "up", "west"));
    }
}

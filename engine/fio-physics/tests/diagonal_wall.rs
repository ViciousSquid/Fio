//! A drum pushed hard at a diagonal wall built of pieces, one on the other
//! (Rust only).

mod common;

use common::{angled_brush, box_brush};
use fio_physics::rigid::bodies::{Bodies, Contacts};
use fio_physics::rigid::step::{step, StepScratch};
use fio_physics::rigid::{inertia, CYLINDER, UNTURNED};

fn drum(at: [f64; 3]) -> Bodies {
    let half = [24.5, 35.0, 24.5];
    let m = inertia(CYLINDER, half, 40.0);
    Bodies {
        position: vec![at],
        orientation: vec![UNTURNED],
        velocity: vec![[0.0; 3]],
        spin: vec![[0.0; 3]],
        still: vec![0.0],
        awake: vec![true],
        kind: vec![CYLINDER],
        half: vec![half],
        inv_mass: vec![1.0 / 40.0],
        inv_moments: vec![[1.0 / m[0], 1.0 / m[1], 1.0 / m[2]]],
        friction: vec![0.55],
        restitution: vec![0.2],
        falls: vec![true],
        damping: vec![0.08],
        spin_damping: vec![0.6],
        moves: vec![true],
        solid: vec![true],
        fixed: vec![false],
        coarse: vec![false],
        gravity: vec![[f64::NAN; 3]],
        meshes: None,
    }
}

/// The wall's face is the plane `x == z`; it is solid where `z < x`. Its foot
/// is lower than the drum: pushed at it, a drum was lifted out through the
/// top of the foot, into the piece above, and slept in the wall in the air.
#[test]
fn a_drum_pushed_at_a_diagonal_wall_stays_on_the_floor() {
    let pieces = [
        ("foot", 0.0, 60.0),
        ("middle", 60.0, 180.0),
        ("head", 180.0, 256.0),
    ];
    let mut brushes = vec![box_brush(
        "floor",
        [0.0, -8.0, 0.0],
        [800.0, 16.0, 800.0],
        &[],
    )];
    brushes.extend(pieces.map(|(name, low, high)| {
        angled_brush(
            name,
            [0.0, 0.5 * (low + high), 0.0],
            [400.0, high - low, 400.0],
            [-1.0, 0.0, 1.0],
            Some(0.0),
        )
    }));
    let mut world = common::world_of(brushes);
    let grid = common::grid_of(&mut world);
    for (row, y) in [(1, 30.0), (2, 120.0), (3, 220.0)] {
        assert!(grid.solid_at(row, [50.0, y, -50.0]) && !grid.solid_at(row, [-50.0, y, 50.0]));
    }
    for speed in [150.0, 300.0, 600.0] {
        for along in [-0.6, 0.0, 0.6] {
            let (mut s, mut c) = (StepScratch::default(), Contacts::default());
            let mut b = drum([-30.0, 35.0, 30.0]);
            for n in 0..90 {
                if n < 4 {
                    // (Again and again: a blast, and somebody walking at it.)
                    b.velocity[0][0] = speed * (0.7 + along);
                    b.velocity[0][2] = -speed * (0.7 - along);
                    b.awake[0] = true;
                }
                step(
                    &mut b,
                    &grid,
                    1.0 / 30.0,
                    -800.0,
                    true,
                    None,
                    &mut c,
                    &mut s,
                );
                let p = b.position[0];
                assert!(p[1] < 60.0, "at {speed}, {along}: lifted to {p:?}");
            }
            let p = b.position[0];
            let off = (p[2] - p[0]) / 2f64.sqrt();
            assert!(
                off > 20.0 && p[1] < 40.0,
                "at {speed}, {along}: ends at {p:?}"
            );
        }
    }
}

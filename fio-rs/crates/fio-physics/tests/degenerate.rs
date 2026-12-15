//! Degenerate contacts: a body met exactly on a brush's edge, corner or
//! face gives finite unit normals and finite motion (PARITY.md, Soma: the
//! Rust-only guards). Python's `_world_edges` hands the solver a zero normal
//! when an edge runs through a ball's centre or a drum's axis, and the
//! solver divides by zero (found by fuzzing Python's Soma).

mod common;

use common::*;
use fio_physics::rigid::edges::{world_edges, WorldEdges};
use fio_physics::rigid::{qmat, Mat3, BOX, CYLINDER, SPHERE, UNTURNED};

/// Edge contacts of one body at `at` against a pillar 0..64 on x and z,
/// 0..128 high.
fn edges_at(kind: u8, half: [f64; 3], at: [f64; 3]) -> WorldEdges {
    let mut world = world_of(vec![box_brush("pillar", [32.0, 64.0, 32.0], [64.0, 128.0, 64.0], &[])]);
    let grid = grid_of(&mut world);
    let rot: Vec<Mat3> = vec![qmat(UNTURNED)];
    let mut out = WorldEdges::default();
    world_edges(&grid, &[kind], &[half], &[at], &rot, &[0], &mut out);
    out
}

fn unit(n: [f64; 3]) -> bool {
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    (l - 1.0).abs() < 1e-12
}

#[test]
fn an_edge_through_a_balls_centre_pushes_it_away_from_the_box() {
    // On the vertical edge at (0, y, 0), and on the top edge at (x, 128, 0).
    for at in [[0.0, 64.0, 0.0], [32.0, 128.0, 0.0], [0.0, 128.0, 0.0]] {
        let e = edges_at(SPHERE, [16.0; 3], at);
        for (i, n) in e.normal.iter().enumerate() {
            assert!(unit(*n), "{at:?}: normal {n:?} depth {}", e.depth[i]);
            assert!(e.point[i].iter().all(|v| v.is_finite()));
        }
    }
    let e = edges_at(SPHERE, [16.0; 3], [0.0, 64.0, 0.0]);
    assert!(!e.normal.is_empty(), "the vertical edge is met");
    // Pushed out of the pillar across its (-x, -z) edge, as a ball just
    // outside it is: the normal points into the body, out of the box.
    let n = e.normal[0];
    assert!(n[0] < 0.0 && n[2] < 0.0 && n[1].abs() < 1e-12, "{n:?}");
    let outside = edges_at(SPHERE, [16.0; 3], [-3.0, 64.0, -3.0]);
    assert!((0..3).all(|i| (outside.normal[0][i] - n[i]).abs() < 1e-12), "{:?}", outside.normal[0]);
}

#[test]
fn an_edge_through_a_drums_axis_and_any_box_give_unit_normals() {
    for (kind, half) in [(CYLINDER, [25.0, 50.0, 25.0]), (BOX, [20.0, 20.0, 20.0]), (CYLINDER, [50.0, 10.0, 50.0])] {
        for at in [[0.0, 64.0, 0.0], [0.0, 128.0, 0.0], [32.0, 128.0, 0.0], [0.0, 64.0, 32.0]] {
            let e = edges_at(kind, half, at);
            for n in &e.normal {
                assert!(unit(*n), "kind {kind} at {at:?}: {n:?}");
            }
        }
    }
}

/// An edge within rounding of the centre: the normal is the away
/// direction, not noise scaled up to full strength.
#[test]
fn an_edge_a_hair_from_the_centre_is_not_noise() {
    let e = edges_at(SPHERE, [16.0; 3], [1e-14, 64.0, -1e-14]);
    for n in &e.normal {
        assert!(unit(*n), "{n:?}");
        assert!(n[0] < -0.5 && n[2] < -0.5, "{n:?}");
    }
}


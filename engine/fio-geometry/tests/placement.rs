//! Ports of the headless parts of tests/brush_model/test_placement.py and
//! test_local_frame.py (the bounds resolver, spin rules against an
//! independent quaternion oracle, rays, frames, localisation and exports).

mod common;
use common::*;

use fio_geometry::placement::{self as bp, Runtime, RuntimeOverrides, RuntimeSource};
use fio_geometry::*;
use fio_json::{Map, Value};
use fio_math::DVec3;

const ORIENTATIONS: [([f64; 3], f64); 22] = [
    ([0.0, 1.0, 0.0], 0.0),
    ([0.0, 1.0, 0.0], 1e-9),
    ([0.0, 1.0, 0.0], 0.5),
    ([0.0, 1.0, 0.0], 45.0),
    ([0.0, 1.0, 0.0], 89.999),
    ([0.0, 1.0, 0.0], 90.0),
    ([0.0, 1.0, 0.0], 135.0),
    ([0.0, 1.0, 0.0], 180.0),
    ([0.0, 1.0, 0.0], 270.0),
    ([0.0, 1.0, 0.0], 359.999),
    ([0.0, 1.0, 0.0], 360.0),
    ([0.0, 1.0, 0.0], -45.0),
    ([0.0, 1.0, 0.0], 725.0),
    ([1.0, 0.0, 0.0], 45.0),
    ([1.0, 0.0, 0.0], 90.0),
    ([0.0, 0.0, 1.0], 60.0),
    ([1.0, 1.0, 1.0], 120.0),
    ([1.0, 2.0, 3.0], 33.0),
    ([-0.3, 0.9, 0.2], 211.0),
    ([0.0, 100.0, 0.0], 45.0),
    ([0.0, 0.0, 0.0], 45.0),
    ([0.0, 1e-4, 0.0], 45.0),
];

/// `_quaternion_turn`: a different construction from the engine's matrices.
fn quaternion_turn(points: &[DVec3], centre: DVec3, axis: DVec3, angle: f64) -> Vec<DVec3> {
    let len = axis.length();
    if angle == 0.0 || len <= 0.001 {
        return points.to_vec();
    }
    let half = angle.to_radians() / 2.0;
    let q = axis / len * half.sin();
    let w = half.cos();
    points
        .iter()
        .map(|p| {
            let vv = *p - centre;
            let t = q.cross(vv) * 2.0;
            vv + t * w + q.cross(t) + centre
        })
        .collect()
}

fn oracle_bounds(centre: DVec3, half: DVec3, axis: DVec3, angle: f64) -> [f64; 6] {
    let corners = corners_of(centre, half * 2.0);
    let t = quaternion_turn(&corners, centre, axis, angle);
    let lo = t.iter().fold(DVec3::splat(f64::INFINITY), |a, b| a.min(*b));
    let hi = t.iter().fold(DVec3::splat(f64::NEG_INFINITY), |a, b| a.max(*b));
    [lo.x, lo.y, lo.z, hi.x, hi.y, hi.z]
}

fn close6(a: [f64; 6], b: [f64; 6], tol: f64) -> bool {
    (0..6).all(|i| (a[i] - b[i]).abs() <= tol)
}

// test_a_box_is_its_pos_and_size
#[test]
fn a_box_is_its_pos_and_size() {
    let b = box_brush("box", v(10.0, -20.0, 30.0), v(64.0, 32.0, 128.0));
    assert_eq!(bp::world_bounds(&b, &Solve, None), [-22.0, -36.0, -34.0, 42.0, -4.0, 94.0]);
    assert_eq!(bp::authored_bounds(&b, &Solve), bp::world_bounds(&b, &Solve, None));
}

// test_a_convex_brush_is_its_planes_not_its_stored_copy
#[test]
fn a_convex_brush_is_its_planes() {
    let mut b = angled_brush("cut", v(40.0, 30.0, -20.0), v(96.0, 80.0, 112.0), v(0.4, 1.0, -0.3));
    let (lo, hi) = convex(&b).bounds();
    let want = [lo.x, lo.y, lo.z, hi.x, hi.y, hi.z];
    assert!(close6(bp::world_bounds(&b, &Solve, None), want, 1e-7));
    b.insert("size", fl3(DVec3::ONE));
    assert!(close6(bp::world_bounds(&b, &Solve, None), want, 1e-7));
    assert!(close6(bp::authored_bounds(&b, &Solve), want, 1e-7));
    let p = pos(&b) + DVec3::splat(1000.0);
    b.insert("pos", fl3(p));
    let moved = want.map(|x| x + 1000.0);
    assert!(close6(bp::world_bounds(&b, &Solve, None), moved, 1e-7));
}

// test_an_invalid_plane_set_falls_back_to_pos_and_size_as_it_is_drawn
#[test]
fn an_invalid_plane_set_falls_back_to_pos_and_size() {
    let mut b = box_brush("bad", DVec3::ZERO, DVec3::splat(64.0));
    let mut g = Map::new();
    let mut p = Map::new();
    p.insert("n", Value::Array(vec![0.into(), 1.into(), 0.into()]));
    p.insert("d", Value::Float(1.0));
    g.insert("planes", Value::Array(vec![Value::Object(p)]));
    b.insert("geometry", Value::Object(g));
    assert!(bp::shape_convex(&b, &Solve).is_none());
    assert_eq!(bp::world_bounds(&b, &Solve, None), [-32.0, -32.0, -32.0, 32.0, 32.0, 32.0]);
}

// test_a_mesh_proxy_is_its_mesh
#[test]
fn a_mesh_proxy_is_its_mesh() {
    let mut proxy = Map::new();
    proxy.insert("pos", fl3(DVec3::ZERO));
    proxy.insert("size", Value::Array(vec![1.into(), 1.into(), 1.into()]));
    proxy.insert("_collision_mode", "mesh".into());
    proxy.insert("_mesh_bounds", Value::Array(vec![fl3(v(-700.0, 0.0, -50.0)), fl3(v(700.0, 100.0, 50.0))]));
    assert_eq!(bp::world_bounds(&proxy, &Solve, None), [-700.0, 0.0, -50.0, 700.0, 100.0, 50.0]);
}

// test_a_convex_mover_is_displaced_by_its_runtime_transform
#[test]
fn a_convex_mover_is_displaced_by_its_runtime_transform() {
    let b = angled_brush_with("lift", v(0.0, 64.0, 0.0), v(128.0, 32.0, 128.0), v(0.2, 1.0, 0.0), &[("is_mover", true.into())]);
    let rest = bp::world_bounds(&b, &Solve, None);
    let mut src = RuntimeOverrides::new();
    src.set(&b, &Solve, v(0.0, 96.0, 0.0), None, None);
    let rt = bp::runtime_of(&b, &[&src as &dyn RuntimeSource]);
    assert!(rt.is_some());
    let moved = bp::world_bounds(&b, &Solve, rt.as_ref());
    let delta: Vec<f64> = (0..6).map(|i| moved[i] - rest[i]).collect();
    assert!(close6(delta.try_into().unwrap(), [0.0, 96.0, 0.0, 0.0, 96.0, 0.0], 1e-7));
    assert!(close6(bp::authored_bounds(&b, &Solve), rest, 1e-7));
    // A brush that is not dynamic is never asked about.
    let still = default_angled("still");
    assert!(bp::runtime_of(&still, &[&src as &dyn RuntimeSource]).is_none());
}

// test_a_pos_write_carries_a_convex_brush_rigidly
#[test]
fn a_pos_write_carries_a_convex_brush_rigidly() {
    let mut b = default_angled("still");
    let before = bp::world_bounds(&b, &Solve, None);
    let p = pos(&b);
    b.insert("pos", fl3(p + v(500.0, 0.0, 0.0)));
    let after = bp::world_bounds(&b, &Solve, None);
    assert!(papprox(after[0] - before[0], 500.0) && papprox(after[3] - before[3], 500.0));
    assert_eq!((after[1], after[2], after[4], after[5]), (before[1], before[2], before[4], before[5]));
}

// test_authored_bounds_carry_no_spin
#[test]
fn authored_bounds_carry_no_spin() {
    let b = box_brush_with("bar", DVec3::ZERO, v(256.0, 8.0, 8.0), &[("is_mover", true.into())]);
    let rt = Runtime::spun([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 90.0);
    assert_eq!(bp::authored_bounds(&b, &Solve), [-128.0, -4.0, -4.0, 128.0, 4.0, 4.0]);
    let w = bp::world_bounds(&b, &Solve, Some(&rt));
    assert!(approx(w[0], -4.0, 1e-9) && approx(w[3], 4.0, 1e-9));
    assert!(approx(w[2], -128.0, 1e-9) && approx(w[5], 128.0, 1e-9));
}

// test_normalise_loaded_rederives_the_copy_and_leaves_the_planes
#[test]
fn normalise_loaded_rederives_the_copy() {
    let mut b = angled_brush("drifted", v(10.0, 0.0, 0.0), DVec3::splat(64.0), v(1.0, 1.0, 0.0));
    let ps = planes(&b);
    let s = size(&b);
    let placed = pos(&b) - v(64.0, 0.0, 0.0);
    b.insert("pos", fl3(placed));
    b.insert("size", fl3(s + v(128.0, 0.0, 0.0)));
    assert_eq!(bp::normalise_loaded(&mut b), 0.0);
    assert!(vapprox(size(&b), s, 1e-9));
    assert_eq!(pos(&b), placed);
    assert_eq!(planes(&b), ps);
    let mut bx = box_brush("box", DVec3::splat(5.0), DVec3::splat(10.0));
    assert_eq!(bp::normalise_loaded(&mut bx), 0.0);
    assert_eq!(pos(&bx), DVec3::splat(5.0));
}

/// A stored size that is the shape's but for the solver's rounding stays to
/// the bit; one that is not is mended.
#[test]
fn normalise_loaded_keeps_a_size_that_is_right() {
    let mut b = angled_brush("kept", v(10.0, 0.0, 0.0), DVec3::splat(64.0), v(1.0, 1.0, 0.0));
    let solved = size(&b);
    let stored = solved + v(3e-11, 0.0, -2e-11);
    assert_ne!(stored, solved);
    b.insert("size", fl3(stored));
    let before = b.clone();
    bp::normalise_loaded(&mut b);
    assert_eq!(b, before);
    b.insert("size", fl3(stored - v(0.7, 0.0, 0.0)));
    bp::normalise_loaded(&mut b);
    assert!(vapprox(size(&b), solved, 1e-12));
    b.remove("size");
    bp::normalise_loaded(&mut b);
    assert!(vapprox(size(&b), solved, 1e-12));
}

// test_a_turned_half_is_the_aabb_of_the_turned_corners
#[test]
fn a_turned_half_is_the_aabb_of_the_turned_corners() {
    let half = v(128.0, 4.0, 16.0);
    for (axis, angle) in ORIENTATIONS {
        let got = bp::turned_half(half.x, half.y, half.z, axis, angle);
        let o = oracle_bounds(DVec3::ZERO, half, DVec3::from_array(axis), angle);
        for i in 0..3 {
            assert!((got[i] - o[3 + i]).abs() <= 1e-9, "{axis:?}@{angle}");
            assert!((-got[i] - o[i]).abs() <= 1e-9, "{axis:?}@{angle}");
        }
        // turned_half_now is the same to the bit.
        let now = bp::turned_half_now(half.x, half.y, half.z, axis[0], axis[1], axis[2], angle);
        if axis[0] == 0.0 && axis[2] == 0.0 {
            for i in 0..3 {
                assert!((now[i] - got[i]).abs() <= 1e-9, "{axis:?}@{angle}");
            }
        } else {
            assert_eq!(now, got, "{axis:?}@{angle}");
        }
    }
}

// test_the_row_rotations_are_the_scalar_rotation
#[test]
fn the_row_rotations_are_the_scalar_rotation() {
    for (axis, angle) in ORIENTATIONS {
        let (rows, r) = bp::rotation_matrices(&[[axis[0], axis[1], axis[2], angle]]);
        match bp::rotation_matrix(axis, angle) {
            None => assert!(rows.is_empty()),
            Some(s) => {
                assert_eq!(rows, vec![0]);
                for i in 0..3 {
                    for j in 0..3 {
                        assert!((r[0][i][j] - s[i][j]).abs() <= 1e-12);
                    }
                }
            }
        }
    }
}

// test_a_spinning_row_is_drawn_inside_its_derived_bounds (bounds vs oracle)
#[test]
fn a_spinning_brush_bound_is_the_oracle() {
    for kind in ["box", "convex"] {
        for (axis, angle) in ORIENTATIONS {
            let base = if kind == "box" {
                box_brush_with("bar", v(300.0, -40.0, 1200.0), v(256.0, 8.0, 32.0), &[("is_mover", true.into())])
            } else {
                angled_brush_with("bar", v(300.0, -40.0, 1200.0), v(256.0, 8.0, 32.0), v(0.3, 1.0, 0.2), &[("is_mover", true.into())])
            };
            let pb = bp::placed_box(&base, &Solve, None);
            let rt = Runtime::spun([pb[0], pb[1], pb[2]], axis, angle);
            let bounds = bp::world_bounds(&base, &Solve, Some(&rt));
            let o = oracle_bounds(v(pb[0], pb[1], pb[2]), v(pb[3], pb[4], pb[5]), DVec3::from_array(axis), angle);
            assert!(close6(bounds, o, 1e-6), "{kind} {axis:?}@{angle}");
            // A convex brush's every turned corner lies inside its bound.
            if kind == "convex" {
                let c = convex(&base);
                let centre = v(pb[0], pb[1], pb[2]);
                let turned = quaternion_turn(c.verts(), centre, DVec3::from_array(axis), angle);
                for q in turned {
                    for i in 0..3 {
                        assert!(q[i] >= bounds[i] - 1e-6 && q[i] <= bounds[3 + i] + 1e-6);
                    }
                }
            }
            // The cull's turned_bounds is the same bound.
            let rows = [[pb[0], pb[1], pb[2], pb[3], pb[4], pb[5]]];
            let tb = bp::turned_bounds(&rows, &[[axis[0], axis[1], axis[2], angle]]);
            let c = tb[0];
            for i in 0..3 {
                assert!((c[i] - c[3 + i] - bounds[i]).abs() <= 1e-9 && (c[i] + c[3 + i] - bounds[3 + i]).abs() <= 1e-9);
            }
        }
    }
}

// test_turned_bounds_leaves_an_unturned_table_alone
#[test]
fn turned_bounds_leaves_an_unturned_table_alone() {
    let rows = [[0.0, 0.0, 0.0, 4.0, 4.0, 4.0]];
    assert!(matches!(bp::turned_bounds(&rows, &[[0.0, 1.0, 0.0, 0.0]]), std::borrow::Cow::Borrowed(_)));
}

// test_a_ray_hits_a_spinning_box_where_it_is_drawn
#[test]
fn a_ray_hits_a_spinning_box_where_it_is_drawn() {
    for (axis, angle) in ORIENTATIONS {
        let b = box_brush_with("bar", v(40.0, 10.0, -30.0), v(256.0, 8.0, 32.0), &[("is_mover", true.into())]);
        let rt = Runtime::spun([40.0, 10.0, -30.0], axis, angle);
        // Aim at a point on the bar's +x end, turned where it is drawn.
        let local_end = v(40.0 + 120.0, 10.0, -30.0);
        let drawn = quaternion_turn(&[local_end], v(40.0, 10.0, -30.0), DVec3::from_array(axis), angle)[0];
        let origin = drawn + v(0.0, 500.0, 0.0);
        let dir = v(0.0, -1.0, 0.0);
        let (o, d) = bp::ray_to_shape(&b, &Solve, Some(&rt), origin, dir);
        let boxed = bp::authored_box(&b, &Solve);
        let t = bp::ray_box(&boxed, o, d, 1e-6).expect("hit");
        assert!(t > 0.0 && t <= 500.0 + 1e-6, "{axis:?}@{angle}: {t}");
    }
}

// test_a_ray_hits_a_displaced_convex_mover_where_it_is_drawn
#[test]
fn a_ray_hits_a_displaced_convex_mover() {
    let b = angled_brush_with("lift", DVec3::ZERO, DVec3::splat(64.0), v(1.0, 1.0, 0.0), &[("is_mover", true.into())]);
    let rt = Runtime::moved([0.0, 500.0, 0.0]);
    let (o, d, shape, _) = bp::ray_to_shape_parts(&b, &Solve, Some(&rt), v(-20.0, 500.0, 200.0), v(0.0, 0.0, -1.0));
    let hit = ray_convex_face(&shape.unwrap(), o, d, 1e-9, false).expect("hit");
    assert!(approx(hit.0, 200.0 - 32.0, 1e-9));
    // At rest it would miss.
    let (o, d, shape, _) = bp::ray_to_shape_parts(&b, &Solve, None, v(-20.0, 500.0, 200.0), v(0.0, 0.0, -1.0));
    assert!(ray_convex_face(&shape.unwrap(), o, d, 1e-9, false).is_none());
}

// test_a_ray_starting_inside_a_box_enters_none_of_its_faces
#[test]
fn a_ray_starting_inside_a_box_enters_none_of_its_faces() {
    let b = [0.0, 0.0, 0.0, 10.0, 10.0, 10.0];
    assert_eq!(bp::ray_box(&b, DVec3::ZERO, v(1.0, 0.0, 0.0), 1e-6), Some(0.0));
    assert_eq!(bp::ray_box_entry(&b, DVec3::ZERO, v(1.0, 0.0, 0.0), 1e-6), None);
    assert_eq!(bp::ray_box_entry(&b, v(-20.0, 0.0, 0.0), v(1.0, 0.0, 0.0), 1e-6), Some(10.0));
    assert_eq!(bp::ray_box(&b, v(-20.0, 50.0, 0.0), v(1.0, 0.0, 0.0), 1e-6), None);
    let c = ConvexGeometry::new(bp_planes());
    assert!(ray_convex_face(&c, DVec3::ZERO, v(1.0, 0.0, 0.0), 1e-9, true).is_none());
    assert!(ray_convex_face(&c, DVec3::ZERO, v(1.0, 0.0, 0.0), 1e-9, false).is_some());
}

fn bp_planes() -> Vec<Map> {
    common::bp(DVec3::ZERO, DVec3::splat(20.0))
}

#[test]
fn frames_round_trip() {
    let r = bp::rotation_matrix([0.3, 1.0, -0.2], 40.0);
    let f = bp::Frame::new([1.0, 2.0, 3.0], [10.0, 20.0, 30.0], r);
    let s = f.to_shape(15.0, 18.0, 31.0);
    // back to world: P + R (s - A)
    let d = f.to_world_dir(s[0] - 1.0, s[1] - 2.0, s[2] - 3.0);
    assert!(approx(d[0] + 10.0, 15.0, 1e-12) && approx(d[1] + 20.0, 18.0, 1e-12) && approx(d[2] + 30.0, 31.0, 1e-12));
    let t = bp::Frame::new([1.0, 2.0, 3.0], [10.0, 20.0, 30.0], None);
    assert_eq!(t.o, [-9.0, -18.0, -27.0]);
    assert_eq!(t.dir_to_shape(1.0, 2.0, 3.0), [1.0, 2.0, 3.0]);
}

#[test]
fn collision_shapes() {
    // A static box takes the AABB fast path; a spinning one its six planes.
    let bx = box_brush_with("b", DVec3::ZERO, DVec3::splat(32.0), &[("is_mover", true.into())]);
    assert!(bp::collision_shape_at(&bx, &Solve, None).is_none());
    assert!(bp::collision_shape_at(&bx, &Solve, Some(&Runtime::moved([5.0, 0.0, 0.0]))).is_none());
    let spun = bp::collision_shape_at(&bx, &Solve, Some(&Runtime::spun([5.0, 0.0, 0.0], [0.0, 1.0, 0.0], 30.0))).unwrap();
    assert!(matches!(spun, bp::BrushCollision::TurnedBox { .. }));
    // A convex brush: its local collision data and a frame to its placement.
    let a = angled_brush("a", v(100.0, 0.0, 0.0), DVec3::splat(64.0), v(1.0, 1.0, 0.0));
    let c = bp::collision_shape_at(&a, &Solve, None).unwrap();
    let f = *c.frame();
    let s = f.to_shape(100.0, 0.0, 0.0);
    let ab = bp::authored_box(&a, &Solve);
    let sb = local_convex(&a, &Solve).unwrap().shape_box();
    // s = A + (w - P): the shape origin plus the offset from the placed centre.
    assert!(approx(s[0], sb[0] + (100.0 - ab[0]), 1e-12));
    assert!(approx(ab[0], pos(&a).x + sb[0], 1e-12));
    let shape = c.convex_shape().unwrap();
    assert_eq!(shape.triangles.len(), convex(&a).collision_triangles().len());
}

// --- tests/brush_model/test_local_frame.py (geometry-level) ----------------

fn level_of(brushes: Vec<Map>, version: i64) -> Map {
    let mut l = Map::new();
    l.insert("version", Value::Int(version));
    l.insert("brushes", Value::Array(brushes.into_iter().map(Value::Object).collect()));
    l
}

fn editor_world() -> Vec<Map> {
    let cut = angled_brush("cut", v(120.0, 40.0, -60.0), v(128.0, 80.0, 96.0), v(0.3, 1.0, 0.2));
    let mut turned = angled_brush("turned", v(-300.0, 64.0, 200.0), v(96.0, 128.0, 64.0), v(1.0, 1.0, 0.0));
    rotate_brush(&mut turned, 30.0, v(0.0, 1.0, 0.0), None);
    let far = angled_brush("far", v(250000.0, 16.0, -250000.0), v(64.0, 32.0, 64.0), v(0.0, 1.0, 0.4));
    vec![box_brush("floor", v(0.0, -16.0, 0.0), v(2048.0, 32.0, 2048.0)), cut, turned, far]
}

fn same_solid(a: &ConvexGeometry, b: &ConvexGeometry, rel: f64) -> bool {
    assert!(a.is_valid() && b.is_valid());
    assert_eq!(a.face_count(), b.face_count());
    let scale = a.verts().iter().map(|p| p.abs().max_element()).fold(1.0, f64::max);
    let tol = rel * scale * 100.0;
    let near = |p: &DVec3, set: &[DVec3]| set.iter().map(|q| (*p - *q).abs().max_element()).fold(f64::INFINITY, f64::min);
    a.verts().iter().all(|p| near(p, b.verts()) <= tol) && b.verts().iter().all(|p| near(p, a.verts()) <= tol)
}

// test_a_saved_angled_brush_is_its_local_planes_and_its_pos
#[test]
fn a_saved_angled_brush_is_its_local_planes_and_its_pos() {
    for live in editor_world().iter().filter(|b| brush_has_geometry(b)) {
        let local = ConvexGeometry::from_planes(&planes(live));
        let (lo, hi) = local.bounds();
        assert!(((lo + hi) * 0.5).abs().max_element() < 1e-9);
        assert!(same_solid(&local.translated(pos(live)), &convex(live), 1e-12));
    }
}

// test_far_from_the_origin_an_angled_brush_still_solves
#[test]
fn far_from_the_origin_an_angled_brush_still_solves() {
    let b = angled_brush("far", v(900000.0, 0.0, -900000.0), DVec3::splat(64.0), v(0.2, 1.0, 0.0));
    assert!(local_convex(&b, &Solve).unwrap().is_valid());
    let (lo, hi) = convex(&b).bounds();
    assert!(lo.x > 899000.0 && hi.z < -899000.0);
}

// test_a_clip_after_a_move_cuts_where_the_world_plane_is
#[test]
fn a_clip_after_a_move_cuts_where_the_world_plane_is() {
    let mut b = angled_brush("block", DVec3::ZERO, DVec3::splat(128.0), v(1.0, 1.0, 0.0));
    translate_brush(&mut b, v(1000.0, 200.0, -500.0));
    let world_before = convex(&b);
    let n = v(0.4, 1.0, -0.2);
    let u = unit(n);
    let d = kernel::dot(u, v(1000.0, 210.0, -500.0));
    assert!(clip_brush(&mut b, n, d, false, None, None));
    let mut ps = world_before.planes.clone();
    let mut cut = Map::new();
    cut.insert("n", fl3(u));
    cut.insert("d", Value::Float(d));
    ps.push(cut);
    assert!(same_solid(&convex(&b), &ConvexGeometry::new(ps), 1e-11));
    let (lo, hi) = local_convex(&b, &Solve).unwrap().bounds();
    assert!(((lo + hi) * 0.5).abs().max_element() < 1e-9);
}

// test_a_rotation_turns_the_world_solid_about_its_pivot
#[test]
fn a_rotation_turns_the_world_solid_about_its_pivot() {
    let mut b = angled_brush("bar", v(400.0, 50.0, 0.0), v(256.0, 32.0, 32.0), v(1.0, 1.0, 0.0));
    let before = convex(&b);
    let pivot = pos(&b);
    rotate_brush(&mut b, 90.0, v(0.0, 1.0, 0.0), None);
    let after = convex(&b);
    for q in before.verts() {
        let t = *q - pivot;
        let want = v(t.z, t.y, -t.x) + pivot;
        assert!(after.verts().iter().any(|p| (*p - want).abs().max_element() < 1e-9));
    }
}

// test_loading_localises... / migration: a world-plane record localises to
// the solid its file describes, pos at its centre, size its extent.
#[test]
fn localise_legacy_keeps_the_solid_and_centres_pos() {
    for live in editor_world().iter().filter(|b| brush_has_geometry(b)) {
        let world = bp::world_layout(live);
        let w = ConvexGeometry::from_planes(&planes(&world));
        assert!(same_solid(&w, &convex(live), 1e-11));
        let mut raw = world.clone();
        // A stale copy 128 units off.
        raw.insert("pos", fl3(pos(&world) + v(128.0, 0.0, 0.0)));
        let moved = bp::localise_legacy(&mut raw);
        assert!(approx(moved, 128.0, 1e-6));
        assert!(same_solid(&convex(&raw), &w, 1e-11));
        let (lo, hi) = w.bounds();
        assert!(vapprox(pos(&raw), (lo + hi) * 0.5, 1e-12 * 1e6));
        assert!(vapprox(size(&raw), hi - lo, 1e-9));
    }
}

// test_the_version_4_export_is_world_planes_and_loads_back_the_same
#[test]
fn the_version_4_export_round_trips() {
    let world = editor_world();
    let level = level_of(world.clone(), 5);
    let exported = bp::export_world_level(&level);
    assert_eq!(exported.get("version"), Some(&Value::Int(4)));
    let recs = brushes_of(&exported);
    for (live, rec) in world.iter().zip(&recs) {
        if !brush_has_geometry(live) {
            assert_eq!(rec, live);
            continue;
        }
        let w = ConvexGeometry::from_planes(&planes(rec));
        assert!(same_solid(&w, &convex(live), 1e-11));
        let (lo, hi) = w.bounds();
        assert!(vapprox(size(rec), hi - lo, 1e-9));
        // Loaded back (version 4: localised).
        let mut back = rec.clone();
        load::migrate_loaded_brush(&mut back, load::Layout { legacy_faces: false, world_planes: true }, &mut || "x".into());
        assert!(same_solid(&convex(&back), &convex(live), 1e-11));
    }
}

#[test]
fn drop_play_state_restores_a_box_mid_motion() {
    let mut b = box_brush("b", v(0.0, 100.0, 0.0), DVec3::splat(8.0));
    b.insert("original_pos", Value::Array(vec![1.into(), 2.into(), 3.into()]));
    b.insert("rotation_yaw", Value::Float(4.0));
    assert_eq!(bp::drop_play_state(&mut b), vec!["original_pos", "rotation_yaw"]);
    assert_eq!(pos(&b), v(1.0, 2.0, 3.0));
    assert!(bp::drop_play_state(&mut b).is_empty());
}

#[test]
fn placement_summary() {
    let b = box_brush_with("m", v(1.0, 2.0, 3.0), DVec3::splat(2.0), &[("is_door", true.into())]);
    let rt = Runtime::spun([5.0, 2.0, 3.0], [0.0, 1.0, 0.0], 90.0);
    let p = bp::placement(&b, &Solve, Some(&rt));
    assert_eq!(p.authored, [1.0, 2.0, 3.0]);
    assert_eq!(p.centre, [5.0, 2.0, 3.0]);
    assert_eq!(p.spin, Some(([0.0, 1.0, 0.0], 90.0)));
    assert_eq!(p.half, [1.0, 1.0, 1.0]);
}

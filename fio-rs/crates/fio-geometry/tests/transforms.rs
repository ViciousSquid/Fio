//! Port of tests/geometry/test_transforms.py.

mod common;
use common::*;

use fio_geometry::*;
use fio_math::DVec3;

// test_translate_brush_moves_planes_and_pos_together
#[test]
fn translate_brush_moves_planes_and_pos_together() {
    let mut b = default_angled("ramp");
    let before = convex(&b).center();
    let delta = v(128.0, -64.0, 32.0);
    assert!(translate_brush(&mut b, delta));
    let after = convex(&b).center();
    assert!(vapprox(after, before + delta, 1e-9));
    assert!(vapprox(pos(&b), after, 1e-3));
}

// test_translate_brush_is_a_no_op_for_a_plain_box
#[test]
fn translate_brush_is_a_no_op_for_a_plain_box() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    assert!(!translate_brush(&mut b, v(10.0, 0.0, 0.0)));
    assert_eq!(pos(&b), DVec3::ZERO);
}

// test_rotating_a_box_by_ninety_degrees_swaps_its_extents
#[test]
fn rotating_a_box_by_ninety_degrees_swaps_its_extents() {
    let mut b = box_brush("b", DVec3::ZERO, v(128.0, 32.0, 64.0));
    assert!(rotate_brush(&mut b, 90.0, v(0.0, 1.0, 0.0), None));
    assert!(vapprox(convex(&b).extents(), v(64.0, 32.0, 128.0), 1e-6));
}

// test_four_ninety_degree_rotations_return_the_original_solid
#[test]
fn four_quarter_turns_return_the_original_solid() {
    let mut b = box_brush("b", DVec3::ZERO, v(128.0, 32.0, 64.0));
    box_to_geometry(&mut b);
    let before = sorted_rounded(convex(&b).verts(), 6);
    for _ in 0..4 {
        rotate_brush(&mut b, 90.0, v(0.0, 1.0, 0.0), None);
    }
    let after = sorted_rounded(convex(&b).verts(), 6);
    for (x, y) in before.iter().zip(&after) {
        for k in 0..3 {
            assert!((x[k] - y[k]).abs() <= 1e-6);
        }
    }
}

fn pair_distances(vs: &[DVec3]) -> Vec<f64> {
    let mut d: Vec<f64> = vs.iter().flat_map(|a| vs.iter().map(move |b| a.distance(*b))).collect();
    d.sort_by(|a, b| a.partial_cmp(b).unwrap());
    d
}

// test_rotation_preserves_volume_measured_by_the_corner_cloud
#[test]
fn rotation_preserves_corner_distances() {
    let mut b = box_brush("b", DVec3::ZERO, v(128.0, 32.0, 64.0));
    box_to_geometry(&mut b);
    let before = pair_distances(convex(&b).verts());
    rotate_brush(&mut b, 37.0, v(0.3, 1.0, -0.6), None);
    let after = pair_distances(convex(&b).verts());
    assert_eq!(before.len(), after.len());
    for (x, y) in before.iter().zip(&after) {
        assert!((x - y).abs() <= 1e-6);
    }
}

// test_rotating_a_box_brush_promotes_it_to_geometry
#[test]
fn rotating_a_box_brush_promotes_it_to_geometry() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    rotate_brush(&mut b, 15.0, v(0.0, 1.0, 0.0), None);
    assert!(brush_has_geometry(&b));
}

// test_rotation_carries_the_texture_basis_with_the_face
#[test]
fn rotation_carries_the_texture_basis_with_the_face() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    rotate_brush(&mut b, 45.0, v(0.0, 1.0, 0.0), None);
    for p in planes(&b) {
        let u = py::vec3(p.get("uv_u").unwrap()).unwrap();
        let w = py::vec3(p.get("uv_v").unwrap()).unwrap();
        let n = kernel::plane_nd(&p).0;
        assert!(kernel::dot(u, n).abs() < 1e-6 && kernel::dot(w, n).abs() < 1e-6);
    }
}

// test_fit_to_bounds_makes_the_aabb_exactly_the_requested_box
#[test]
fn fit_to_bounds_makes_the_aabb_exactly_the_requested_box() {
    let mut b = default_angled("ramp");
    assert!(fit_brush_to_bounds(&mut b, v(-100.0, 0.0, -50.0), v(100.0, 40.0, 50.0)));
    let (lo, hi) = convex(&b).bounds();
    assert!(vapprox(lo, v(-100.0, 0.0, -50.0), 1e-4));
    assert!(vapprox(hi, v(100.0, 40.0, 50.0), 1e-4));
}

// test_fit_to_bounds_keeps_the_shape_convex_and_closed
#[test]
fn fit_to_bounds_keeps_the_shape_convex_and_closed() {
    let mut b = default_angled("ramp");
    let faces = convex(&b).face_count();
    fit_brush_to_bounds(&mut b, v(-200.0, -10.0, -200.0), v(200.0, 10.0, 200.0));
    let c = convex(&b);
    assert_eq!(c.face_count(), faces);
    assert_eq!(euler(&c), 2);
}

// test_fit_to_bounds_is_a_no_op_for_a_box_brush
#[test]
fn fit_to_bounds_is_a_no_op_for_a_box_brush() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    assert!(!fit_brush_to_bounds(&mut b, DVec3::splat(-1.0), DVec3::splat(1.0)));
    assert_eq!(size(&b), DVec3::splat(64.0));
}

// test_moving_one_corner_rebuilds_the_hull_through_it
#[test]
fn moving_one_corner_rebuilds_the_hull_through_it() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    let mut pts = brush_points(&b, &Solve);
    let target = DVec3::splat(64.0);
    let idx = argmax(&pts.iter().map(|p| p.x + p.y + p.z).collect::<Vec<_>>());
    pts[idx] = target;
    assert!(rebuild_brush_from_points(&mut b, &pts));
    let rebuilt = brush_points(&b, &Solve);
    assert!(rebuilt.iter().map(|p| p.distance(target)).fold(f64::INFINITY, f64::min) < 1e-6);
    assert!(convex(&b).is_valid());
}

// test_a_corner_move_that_would_flatten_the_brush_is_rejected
#[test]
fn a_flattening_corner_move_is_rejected() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let before = planes(&b);
    let flat: Vec<DVec3> = brush_points(&b, &Solve).into_iter().map(|p| v(p.x, 0.0, p.z)).collect();
    assert!(!rebuild_brush_from_points(&mut b, &flat));
    assert_eq!(planes(&b), before);
}

// test_a_rebuild_carries_face_textures_across
#[test]
fn a_rebuild_carries_face_textures_across() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    b.get_mut("textures").unwrap().as_object_mut().unwrap().insert("top", "Dev/ceiling.png".into());
    let pts: Vec<DVec3> = brush_points(&b, &Solve).into_iter().map(|p| v(p.x, p.y * 1.5, p.z)).collect();
    assert!(rebuild_brush_from_points(&mut b, &pts));
    let c = convex(&b);
    let top: Vec<_> = c.faces().filter(|f| f.normal.y > 0.99).collect();
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].texture_str(), Some("Dev/ceiling.png"));
}

// test_too_many_corners_is_refused_rather_than_stalling_the_editor
#[test]
fn too_many_corners_is_refused() {
    let mut rng = Rng::new(7);
    let pts: Vec<DVec3> = (0..MAX_HULL_POINTS + 10).map(|_| rng.normal3() * 50.0).collect();
    assert!(convex_hull_planes(&pts, EPS).is_empty());
}

fn top_index(b: &fio_json::Map) -> usize {
    convex(b).planes.iter().position(|p| kernel::plane_nd(p).0.y > 0.99).unwrap()
}

// test_offsetting_a_face_plane_moves_only_that_face
#[test]
fn offsetting_a_face_plane_moves_only_that_face() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let t = top_index(&b);
    assert!(offset_brush_planes(&mut b, &[(t, 100.0)]));
    let (lo, hi) = convex(&b).bounds();
    assert!(papprox(hi.y, 100.0) && papprox(lo.y, -32.0));
    assert!(papprox(hi.x, 32.0) && papprox(lo.x, -32.0));
}

// test_an_offset_that_would_invert_the_brush_is_rejected
#[test]
fn an_inverting_offset_is_rejected() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let t = top_index(&b);
    let before = planes(&b);
    assert!(!offset_brush_planes(&mut b, &[(t, -100.0)]));
    assert_eq!(planes(&b), before);
}

// test_an_offset_of_zero_reports_no_change
#[test]
fn an_offset_of_zero_reports_no_change() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let d = planes::plane_d(&planes(&b)[0]);
    assert!(!offset_brush_planes(&mut b, &[(0, d)]));
}

// test_plane_face_vertex_indices_names_the_corners_on_that_face
#[test]
fn plane_face_vertex_indices_names_the_corners_on_that_face() {
    let b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    let shape = get_shape(&b, &Solve).unwrap();
    let pts = brush_points(&b, &Solve);
    for (i, p) in shape.planes.iter().enumerate() {
        let idx = plane_face_vertex_indices(&b, i, &Solve);
        assert_eq!(idx.len(), 4);
        let (n, d) = kernel::plane_nd(p);
        for k in idx {
            assert!(approx(kernel::dot(pts[k as usize], n), d, 1e-6));
        }
    }
}

// test_the_hull_of_a_box_is_its_six_faces_at_the_right_offsets
#[test]
fn the_hull_of_a_box_is_its_six_faces_at_the_right_offsets() {
    let ps = convex_hull_planes(&corners_of(v(10.0, 20.0, 30.0), v(64.0, 32.0, 16.0)), EPS);
    assert_eq!(ps.len(), 6);
    let find = |n: DVec3| ps.iter().find(|p| kernel::plane_nd(p).0 == n).map(planes::plane_d).unwrap();
    assert!(papprox(find(v(1.0, 0.0, 0.0)), 42.0));
    assert!(papprox(find(v(-1.0, 0.0, 0.0)), 22.0));
    assert!(papprox(find(v(0.0, 1.0, 0.0)), 36.0));
    assert!(papprox(find(v(0.0, 0.0, 1.0)), 38.0));
}

// test_interior_points_do_not_affect_the_hull
#[test]
fn interior_points_do_not_affect_the_hull() {
    let mut rng = Rng::new(11);
    let mut pts = corners_of(DVec3::ZERO, DVec3::splat(64.0));
    for _ in 0..12 {
        pts.push(v(rng.uniform(-20.0, 20.0), rng.uniform(-20.0, 20.0), rng.uniform(-20.0, 20.0)));
    }
    assert_eq!(convex_hull_planes(&pts, EPS).len(), 6);
}

// test_hull_normals_point_away_from_the_interior
#[test]
fn hull_normals_point_away_from_the_interior() {
    let pts = corners_of(v(5.0, -5.0, 5.0), v(40.0, 90.0, 20.0));
    let c = pts.iter().fold(DVec3::ZERO, |a, b| a + *b) / pts.len() as f64;
    for p in convex_hull_planes(&pts, EPS) {
        let (n, d) = kernel::plane_nd(&p);
        assert!(kernel::dot(n, c) < d);
    }
}

// test_a_degenerate_point_set_yields_no_hull
#[test]
fn a_degenerate_point_set_yields_no_hull() {
    assert!(convex_hull_planes(&[DVec3::ZERO; 3], EPS).is_empty());
    assert!(convex_hull_planes(&[], EPS).is_empty());
    let line: Vec<DVec3> = (0..10).map(|i| v(i as f64, 0.0, 0.0)).collect();
    assert!(convex_hull_planes(&line, EPS).is_empty());
}

// test_the_hull_of_a_rotated_box_still_has_six_faces
#[test]
fn the_hull_of_a_rotated_box_still_has_six_faces() {
    let t = 37.0f64.to_radians();
    let (c, s) = (t.cos(), t.sin());
    let pts: Vec<DVec3> =
        corners_of(DVec3::ZERO, DVec3::splat(64.0)).into_iter().map(|p| v(c * p.x + s * p.z, p.y, -s * p.x + c * p.z)).collect();
    assert_eq!(convex_hull_planes(&pts, EPS).len(), 6);
}

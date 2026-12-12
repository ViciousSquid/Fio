//! Port of tests/geometry/test_clipping.py.

mod common;
use common::*;

use fio_geometry::*;
use fio_json::Value;
use fio_math::DVec3;

fn diag() -> DVec3 {
    unit(v(1.0, 1.0, 0.0))
}

fn outside_distance(c: &ConvexGeometry, n: DVec3, d: f64) -> f64 {
    let n = unit(n);
    c.verts().iter().map(|p| kernel::dot(*p, n) - d).fold(f64::NEG_INFINITY, f64::max)
}

// test_clipping_a_box_appends_exactly_one_plane
#[test]
fn clipping_a_box_appends_exactly_one_plane() {
    let planes = bp(DVec3::ZERO, DVec3::splat(64.0));
    let clipped = clip_planes(&planes, diag(), 20.0, false, None, None, None);
    assert_eq!(clipped.len(), planes.len() + 1);
    for (a, b) in clipped.iter().zip(&planes) {
        assert_eq!(a.get("n"), b.get("n"));
    }
}

// test_no_geometry_survives_outside_the_cut_plane
#[test]
fn no_geometry_survives_outside_the_cut_plane() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    clip_brush(&mut b, diag(), 20.0, false, None, None);
    assert!(outside_distance(&convex(&b), diag(), 20.0) <= EPS);
}

// test_keep_positive_keeps_the_other_half
#[test]
fn keep_positive_keeps_the_other_half() {
    let lower = ConvexGeometry::new(clip_planes(&bp(DVec3::ZERO, DVec3::splat(64.0)), v(0.0, 1.0, 0.0), 0.0, false, None, None, None));
    let upper = ConvexGeometry::new(clip_planes(&bp(DVec3::ZERO, DVec3::splat(64.0)), v(0.0, 1.0, 0.0), 0.0, true, None, None, None));
    assert!(papprox(lower.bounds().1.y, 0.0) && lower.bounds().1.y.abs() < 1e-12);
    assert!(upper.bounds().0.y.abs() < 1e-12);
    assert!(papprox(lower.bounds().0.y, -32.0));
    assert!(papprox(upper.bounds().1.y, 32.0));
}

// test_the_cut_face_is_a_real_face_of_the_result
#[test]
fn the_cut_face_is_a_real_face_of_the_result() {
    let planes = clip_planes(&bp(DVec3::ZERO, DVec3::splat(64.0)), diag(), 20.0, false, None, None, None);
    let c = ConvexGeometry::new(planes.clone());
    let cut: Vec<_> = c.faces().filter(|f| f.plane == planes.len() - 1).collect();
    assert_eq!(cut.len(), 1);
    assert!(cut[0].indices.len() >= 3);
}

// test_the_cut_face_inherits_a_texture_from_the_brush
#[test]
fn the_cut_face_inherits_a_texture_from_the_brush() {
    let mut tex = fio_json::Map::new();
    for t in FACE_TAGS {
        tex.insert(t, Value::Str("Dev/grid.png".into()));
    }
    let planes = box_planes(DVec3::ZERO, DVec3::splat(64.0), Some(&tex), None);
    let clipped = clip_planes(&planes, diag(), 20.0, false, None, None, None);
    assert_eq!(clipped.last().unwrap().get("texture"), Some(&Value::Str("Dev/grid.png".into())));
}

// test_a_clip_that_misses_the_brush_changes_nothing
#[test]
fn a_clip_that_misses_the_brush_changes_nothing() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let before = convex(&b);
    let count = planes(&b).len();
    assert!(!clip_brush(&mut b, v(1.0, 0.0, 0.0), 1000.0, false, None, None));
    assert_eq!(planes(&b).len(), count);
    assert_eq!(before.verts(), convex(&b).verts());
}

// test_a_clip_that_would_empty_the_brush_is_refused
#[test]
fn a_clip_that_would_empty_the_brush_is_refused() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let before = planes(&b);
    assert!(!clip_brush(&mut b, v(1.0, 0.0, 0.0), -1000.0, false, None, None));
    assert_eq!(planes(&b), before);
    assert!(convex(&b).is_valid());
}

// test_repeating_the_same_clip_does_not_duplicate_the_plane
#[test]
fn repeating_the_same_clip_does_not_duplicate_the_plane() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    assert!(clip_brush(&mut b, diag(), 20.0, false, None, None));
    let n = planes(&b).len();
    assert!(!clip_brush(&mut b, diag(), 20.0, false, None, None));
    assert_eq!(planes(&b).len(), n);
    let c = convex(&b);
    let mut normals: Vec<[i64; 3]> = c
        .planes
        .iter()
        .map(|p| {
            let n = fio_geometry::kernel::plane_nd(p).0;
            [(n.x * 1e6).round() as i64, (n.y * 1e6).round() as i64, (n.z * 1e6).round() as i64]
        })
        .collect();
    let total = normals.len();
    normals.sort();
    normals.dedup();
    assert_eq!(normals.len(), total);
}

// test_a_clip_coincident_with_an_existing_box_face_is_refused
#[test]
fn a_clip_coincident_with_an_existing_box_face_is_refused() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    assert!(!clip_brush(&mut b, v(1.0, 0.0, 0.0), 32.0, false, None, None));
    assert_eq!(planes(&b).len(), 6);
}

const REPEATED_CUTS: [([f64; 3], f64); 6] = [
    ([1.0, 1.0, 0.0], 22.0),
    ([0.0, 1.0, 1.0], 20.0),
    ([-1.0, 1.0, 0.0], 21.0),
    ([1.0, 0.0, 1.0], 19.0),
    ([-1.0, -1.0, -1.0], 14.0),
    ([0.5, 1.0, -0.25], 17.0),
];

// test_repeated_clipping_keeps_the_brush_valid_and_inside_every_cut
#[test]
fn repeated_clipping_keeps_the_brush_valid_and_inside_every_cut() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(128.0));
    let mut applied = Vec::new();
    for (n, d) in REPEATED_CUTS {
        let n = unit(DVec3::from_array(n));
        if !clip_brush(&mut b, n, d, false, None, None) {
            continue;
        }
        applied.push((n, d));
        let c = convex(&b);
        assert!(c.is_valid());
        for (pn, pd) in &applied {
            assert!(outside_distance(&c, *pn, *pd) <= EPS * 10.0);
        }
    }
    assert!(applied.len() >= 4);
}

// test_every_accepted_clip_contributes_a_face_at_the_moment_it_lands
#[test]
fn every_accepted_clip_contributes_a_face() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(128.0));
    for (n, d) in REPEATED_CUTS {
        if !clip_brush(&mut b, unit(DVec3::from_array(n)), d, false, None, None) {
            continue;
        }
        let c = convex(&b);
        let newest = c.planes.len() - 1;
        assert!(c.faces().any(|f| f.plane == newest));
    }
}

// test_the_plane_set_grows_only_by_accepted_cuts
#[test]
fn the_plane_set_grows_only_by_accepted_cuts() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(128.0));
    let mut accepted = 0;
    for (n, d) in REPEATED_CUTS {
        if clip_brush(&mut b, unit(DVec3::from_array(n)), d, false, None, None) {
            accepted += 1;
        }
    }
    assert_eq!(planes(&b).len(), 6 + accepted);
}

// test_clip_brush_syncs_pos_and_size_to_the_new_bounds
#[test]
fn clip_brush_syncs_pos_and_size_to_the_new_bounds() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    clip_brush(&mut b, v(0.0, 1.0, 0.0), 0.0, false, None, None);
    let (lo, hi) = convex(&b).bounds();
    assert!(vapprox(pos(&b), (lo + hi) * 0.5, 1e-9));
    assert!(vapprox(size(&b), hi - lo, 1e-9));
}

// test_two_nearly_parallel_planes_still_make_a_solid
#[test]
fn two_nearly_parallel_planes_still_make_a_solid() {
    let n = unit(v(0.0, 1.0, 1e-3));
    let p = clip_planes(&bp(DVec3::ZERO, DVec3::splat(256.0)), n, 10.0, false, None, None, None);
    let p = clip_planes(&p, -n, 9.0, false, None, None, None);
    let c = ConvexGeometry::new(p);
    assert!(c.is_valid());
    let h: Vec<f64> = c.verts().iter().map(|q| kernel::dot(*q, n)).collect();
    let t = h.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - h.iter().cloned().fold(f64::INFINITY, f64::min);
    assert!(approx(t, 19.0, 1e-3), "{t}");
}

// test_coincident_opposed_planes_produce_no_solid
#[test]
fn coincident_opposed_planes_produce_no_solid() {
    let p = clip_planes(&bp(DVec3::ZERO, DVec3::splat(64.0)), v(0.0, 1.0, 0.0), 0.0, false, None, None, None);
    let p = clip_planes(&p, v(0.0, -1.0, 0.0), 0.0, false, None, None, None);
    assert!(!ConvexGeometry::new(p).is_valid());
}

// test_an_empty_plane_set_is_not_a_solid
#[test]
fn an_empty_plane_set_is_not_a_solid() {
    let c = ConvexGeometry::new(vec![]);
    assert!(!c.is_valid());
    assert!(c.verts().is_empty());
    assert!(c.collision_triangles().is_empty());
    assert!(c.silhouette(0, 2).is_empty());
    assert_eq!(c.bounds().0, DVec3::ZERO);
}

// test_a_single_plane_is_not_a_solid
#[test]
fn a_single_plane_is_not_a_solid() {
    let c = ConvexGeometry::new(vec![make_plane(v(0.0, 1.0, 0.0), DVec3::ZERO, None, None, None)]);
    assert!(!c.is_valid());
}

// test_extremely_acute_wedge_keeps_consistent_windings
#[test]
fn extremely_acute_wedge_keeps_consistent_windings() {
    let n = unit(v(0.0, 1.0, 3.0f64.to_radians().tan()));
    let p = clip_planes(&bp(DVec3::ZERO, v(1024.0, 64.0, 1024.0)), n, -20.0, false, None, None, None);
    let c = ConvexGeometry::new(p);
    assert!(c.is_valid());
    assert_eq!(euler(&c), 2);
}

// test_clip_by_points_matches_a_clip_by_the_same_plane
#[test]
fn clip_by_points_matches_a_clip_by_the_same_plane() {
    let (p1, p2, p3) = (v(0.0, 0.0, 0.0), v(0.0, 0.0, 10.0), v(10.0, 10.0, 0.0));
    let plane = plane_from_points(p1, p2, p3);
    let (n, d) = kernel::plane_nd(&plane);
    let a = ConvexGeometry::new(clip_by_points(&bp(DVec3::ZERO, DVec3::splat(64.0)), p1, p2, p3, false));
    let b = ConvexGeometry::new(clip_planes(&bp(DVec3::ZERO, DVec3::splat(64.0)), n, d, false, None, None, None));
    assert_eq!(a.verts().len(), b.verts().len());
    for (x, y) in a.verts().iter().zip(b.verts()) {
        assert!(vapprox(*x, *y, 1e-8));
    }
}

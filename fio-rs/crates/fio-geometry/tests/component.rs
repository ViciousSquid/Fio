//! Port of tests/geometry/test_component_geometry.py.

mod common;
use common::*;

use fio_geometry::planes::FACE_TAGS;
use fio_geometry::*;
use fio_json::{Map, Value};
use fio_math::DVec3;

fn make_box(p: DVec3, s: DVec3) -> Map {
    let mut b = Map::new();
    b.insert("pos", fl3(p));
    b.insert("size", fl3(s));
    let mut t = Map::new();
    for tag in FACE_TAGS {
        t.insert(tag, Value::Str(format!("tex_{tag}.png")));
    }
    b.insert("textures", Value::Object(t));
    b
}

fn default_box() -> Map {
    make_box(DVec3::ZERO, DVec3::splat(64.0))
}

fn nearest(points: &[DVec3], target: DVec3) -> usize {
    let mut best = 0;
    for (i, p) in points.iter().enumerate() {
        if p.distance(target) < points[best].distance(target) {
            best = i;
        }
    }
    best
}

// test_hull_of_a_box_is_six_axis_planes
#[test]
fn hull_of_a_box_is_six_axis_planes() {
    let planes = convex_hull_planes(&corners_of(DVec3::ZERO, DVec3::splat(64.0)), EPS);
    assert_eq!(planes.len(), 6);
    let mut normals: Vec<[f64; 3]> = planes.iter().map(|p| kernel::plane_nd(p).0.to_array()).collect();
    normals.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut want = vec![
        [-1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, -1.0],
        [0.0, 0.0, 1.0],
    ];
    want.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(normals, want);
    for p in &planes {
        assert!(papprox(planes::plane_d(p).abs(), 32.0));
    }
}

// test_hull_normals_point_outward
#[test]
fn hull_normals_point_outward() {
    for p in convex_hull_planes(&corners_of(DVec3::ZERO, DVec3::splat(64.0)), EPS) {
        assert!(0.0 < planes::plane_d(&p));
    }
}

// test_hull_ignores_interior_points
#[test]
fn hull_ignores_interior_points() {
    let mut pts = corners_of(DVec3::ZERO, DVec3::splat(64.0));
    pts.push(DVec3::ZERO);
    pts.push(v(5.0, 5.0, 5.0));
    assert_eq!(convex_hull_planes(&pts, EPS).len(), 6);
}

// test_hull_rejects_degenerate_point_sets
#[test]
fn hull_rejects_degenerate_point_sets() {
    assert!(convex_hull_planes(&[DVec3::ZERO; 3], EPS).is_empty());
    let flat: Vec<DVec3> = corners_of(DVec3::ZERO, DVec3::splat(64.0)).into_iter().map(|p| v(p.x, 0.0, p.z)).collect();
    assert!(convex_hull_planes(&flat, EPS).is_empty());
}

// test_hull_refuses_absurd_point_counts
#[test]
fn hull_refuses_absurd_point_counts() {
    let mut rng = Rng::new(0);
    let pts: Vec<DVec3> = (0..MAX_HULL_POINTS + 1).map(|_| rng.normal3() * 100.0).collect();
    assert!(convex_hull_planes(&pts, EPS).is_empty());
}

// test_rebuild_from_moved_corner_adds_a_cut_face
#[test]
fn rebuild_from_moved_corner_adds_a_cut_face() {
    let mut b = default_box();
    let mut pts = brush_points(&b, &Solve);
    let i = nearest(&pts, v(32.0, 32.0, 32.0));
    pts[i] = pts[i] + v(0.0, -32.0, 0.0);
    assert!(rebuild_brush_from_points(&mut b, &pts));
    let c = convex(&b);
    assert!(c.is_valid());
    assert_eq!(c.face_count(), 7);
}

// test_rebuild_keeps_face_textures
#[test]
fn rebuild_keeps_face_textures() {
    let mut b = default_box();
    let mut pts = brush_points(&b, &Solve);
    let i = nearest(&pts, v(32.0, 32.0, 32.0));
    pts[i] = pts[i] + v(0.0, -16.0, 0.0);
    assert!(rebuild_brush_from_points(&mut b, &pts));
    let c = convex(&b);
    for tag in ["east", "west", "top", "down", "north", "south"] {
        let f = c.faces().find(|f| f.tag_str() == Some(tag)).expect(tag);
        assert_eq!(f.texture_str(), Some(format!("tex_{tag}.png").as_str()));
    }
    let cut: Vec<_> = c.faces().filter(|f| f.tag().is_none()).collect();
    assert_eq!(cut.len(), 1);
    assert!(cut[0].texture().is_some_and(Value::truthy));
}

// test_rebuild_drops_a_face_the_drag_really_removed
#[test]
fn rebuild_drops_a_face_the_drag_really_removed() {
    let mut b = default_box();
    let mut pts = brush_points(&b, &Solve);
    let i = nearest(&pts, v(32.0, -32.0, 32.0));
    pts[i] = pts[i] + v(0.0, -24.0, 0.0);
    assert!(rebuild_brush_from_points(&mut b, &pts));
    let c = convex(&b);
    let tags: Vec<_> = c.faces().filter_map(|f| f.tag_str()).collect();
    assert!(!tags.contains(&"down"));
    assert!(tags.contains(&"top"));
    assert!(papprox(size(&b).y, 88.0));
}

// test_rebuild_hands_each_box_tag_out_once
#[test]
fn rebuild_hands_each_box_tag_out_once() {
    let mut b = default_box();
    let mut pts = brush_points(&b, &Solve);
    pts[0] = pts[0] + v(0.0, -16.0, 0.0);
    assert!(rebuild_brush_from_points(&mut b, &pts));
    let mut tags: Vec<_> = convex(&b).faces().filter_map(|f| f.tag_str().map(String::from)).collect();
    let n = tags.len();
    tags.sort();
    tags.dedup();
    assert_eq!(tags.len(), n);
}

// test_rebuild_rejects_a_collapse_and_leaves_the_brush_alone
#[test]
fn rebuild_rejects_a_collapse() {
    let mut b = default_box();
    let flat: Vec<DVec3> = brush_points(&b, &Solve).into_iter().map(|p| v(p.x, 0.0, p.z)).collect();
    assert!(!rebuild_brush_from_points(&mut b, &flat));
    assert!(!b.contains_key("geometry"));
    assert_eq!(size(&b), DVec3::splat(64.0));
}

// test_rebuild_result_is_always_convex
#[test]
fn rebuild_result_is_always_convex() {
    let mut b = default_box();
    let mut pts = brush_points(&b, &Solve);
    pts[0] = pts[0] + v(200.0, 150.0, -120.0);
    assert!(rebuild_brush_from_points(&mut b, &pts));
    assert!(worst_outside(&convex(&b)) <= 1e-3);
}

// test_offset_plane_moves_one_side_only
#[test]
fn offset_plane_moves_one_side_only() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    let ps = planes(&b);
    let east = ps.iter().position(|p| kernel::plane_nd(p).0 == v(1.0, 0.0, 0.0)).unwrap();
    assert!(offset_brush_planes(&mut b, &[(east, planes::plane_d(&ps[east]) + 32.0)]));
    assert!(papprox(size(&b).x, 96.0) && papprox(size(&b).y, 64.0) && papprox(size(&b).z, 64.0));
    assert!(papprox(pos(&b).x, 16.0));
}

// test_offset_plane_rejects_a_collapse
#[test]
fn offset_plane_rejects_a_collapse() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    let east = planes(&b).iter().position(|p| kernel::plane_nd(p).0 == v(1.0, 0.0, 0.0)).unwrap();
    assert!(!offset_brush_planes(&mut b, &[(east, -1000.0)]));
    assert_eq!(size(&b), DVec3::splat(64.0));
}

// test_offset_plane_is_a_no_op_without_movement
#[test]
fn offset_plane_is_a_no_op_without_movement() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    let d = planes::plane_d(&planes(&b)[0]);
    assert!(!offset_brush_planes(&mut b, &[(0, d)]));
}

// test_offset_plane_works_on_an_angled_brush
#[test]
fn offset_plane_works_on_an_angled_brush() {
    let mut b = default_box();
    assert!(clip_brush(&mut b, v(1.0, 1.0, 0.0), 0.0, false, None, None));
    let index = planes(&b).len() - 1;
    let before = sorted_rounded(convex(&b).verts(), 9);
    let d = planes::plane_d(&planes(&b)[index]);
    assert!(offset_brush_planes(&mut b, &[(index, d + 16.0)]));
    let c = convex(&b);
    assert!(c.is_valid());
    assert_ne!(sorted_rounded(c.verts(), 9), before);
    assert!(papprox(planes::plane_d(&planes(&b)[index]), 16.0));
}

// test_shape_of_a_box_brush_does_not_promote_it_to_geometry
#[test]
fn shape_of_a_box_brush_does_not_promote_it() {
    let b = default_box();
    let s = get_shape(&b, &Solve).unwrap();
    assert!(s.is_valid());
    assert_eq!(s.verts().len(), 8);
    assert_eq!(s.face_count(), 6);
    assert!(!b.contains_key("geometry"));
}

// test_shape_cache_is_reused_and_follows_resizes (cache = GeoCache)
#[test]
fn shape_cache_is_reused_and_follows_resizes() {
    let cache = GeoCache::new();
    let mut b = default_box();
    let first = get_shape(&b, &cache).unwrap();
    assert!(std::sync::Arc::ptr_eq(&get_shape(&b, &cache).unwrap(), &first));
    b.insert("size", fl3(v(128.0, 64.0, 64.0)));
    let second = get_shape(&b, &cache).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&second, &first));
    assert!(papprox(second.extents().x, 128.0));
}

// test_shape_cache_keys_are_runtime_only
#[test]
fn shape_cache_keys_are_runtime_only() {
    assert!(GEO_RUNTIME_KEYS.contains(&"_box_shape"));
    assert!(GEO_RUNTIME_KEYS.contains(&"_box_shape_sig"));
}

// test_box_has_twelve_edges / test_edges_are_cached_per_geometry
#[test]
fn box_has_twelve_edges() {
    let s = get_shape(&default_box(), &Solve).unwrap();
    let e = s.edges();
    assert_eq!(e.len(), 12);
    assert!(e.iter().all(|(a, b)| a < b));
    assert!(std::ptr::eq(s.edges().as_ptr(), s.edges().as_ptr()));
}

// test_plane_face_vertex_indices_returns_a_ring
#[test]
fn plane_face_vertex_indices_returns_a_ring() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    let mut ring = plane_face_vertex_indices(&b, 0, &Solve);
    assert_eq!(ring.len(), 4);
    ring.sort();
    ring.dedup();
    assert_eq!(ring.len(), 4);
}

// test_rotate_point_turns_about_the_pivot
#[test]
fn rotate_point_turns_about_the_pivot() {
    let out = rotate_point(v(64.0, 0.0, 0.0), 90.0, v(0.0, 1.0, 0.0), DVec3::ZERO);
    assert!(out.x.abs() < 1e-9 && out.y.abs() < 1e-9 && papprox(out.z.abs(), 64.0));
}

// test_rotate_point_leaves_the_pivot_itself_alone
#[test]
fn rotate_point_leaves_the_pivot_alone() {
    let pivot = v(17.0, -3.0, 42.0);
    assert!(vapprox(rotate_point(pivot, 37.0, v(0.0, 1.0, 0.0), pivot), pivot, 1e-9));
}

// test_rotate_point_matches_how_a_brush_rotates
#[test]
fn rotate_point_matches_how_a_brush_rotates() {
    let axis = v(0.0, 1.0, 0.0);
    let mut b = make_box(v(128.0, 0.0, 0.0), DVec3::splat(64.0));
    let corner = brush_points(&b, &Solve)[0];
    assert!(rotate_brush(&mut b, 33.0, axis, Some(DVec3::ZERO)));
    let moved = rotate_point(corner, 33.0, axis, DVec3::ZERO);
    assert!(brush_points(&b, &Solve).iter().any(|p| vapprox(*p, moved, 1e-6)));
}

// test_rotate_point_is_reversible
#[test]
fn rotate_point_is_reversible() {
    let start = v(12.0, 5.0, -30.0);
    let pivot = v(1.0, 2.0, 3.0);
    let axis = v(0.2, 1.0, -0.4);
    let back = rotate_point(rotate_point(start, 41.0, axis, pivot), -41.0, axis, pivot);
    assert!(vapprox(back, start, 1e-9));
}

/// Normalised UVs per face, the way the renderer bakes them, sorted.
fn face_uvs(b: &Map) -> std::collections::BTreeMap<String, Vec<[f64; 2]>> {
    let c = convex(b);
    let mut out = std::collections::BTreeMap::new();
    for f in c.faces() {
        let pr = face_uv_projection_of(&c, f.index);
        let mut uv: Vec<[f64; 2]> =
            pr.us.iter().zip(&pr.vs).map(|(u, w)| [(u - pr.u0) / pr.eu, (w - pr.v0) / pr.ev]).collect();
        // np.sort(axis=0): each column sorted independently.
        let mut us: Vec<f64> = uv.iter().map(|x| x[0]).collect();
        let mut vs: Vec<f64> = uv.iter().map(|x| x[1]).collect();
        us.sort_by(|a, b| a.partial_cmp(b).unwrap());
        vs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        for (k, x) in uv.iter_mut().enumerate() {
            *x = [us[k], vs[k]];
        }
        out.insert(f.key(), uv);
    }
    out
}

fn uvs_close(a: &std::collections::BTreeMap<String, Vec<[f64; 2]>>, b: &std::collections::BTreeMap<String, Vec<[f64; 2]>>, tol: f64) {
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (k, x) in a {
        let y = &b[k];
        assert_eq!(x.len(), y.len(), "{k}");
        for (p, q) in x.iter().zip(y) {
            assert!((p[0] - q[0]).abs() <= tol && (p[1] - q[1]).abs() <= tol, "{k}: {p:?} vs {q:?}");
        }
    }
}

// test_an_untouched_angled_brush_keeps_the_world_axis_projection
#[test]
fn untouched_angled_brush_keeps_the_world_axis_projection() {
    let mut b = default_box();
    let ps: Vec<Value> = bp(DVec3::ZERO, DVec3::splat(64.0)).iter().map(|p| Value::Object(plane_to_json(p))).collect();
    let mut g = Map::new();
    g.insert("planes", Value::Array(ps));
    b.insert("geometry", Value::Object(g));
    invalidate_geometry_cache(&mut b);
    let c = convex(&b);
    for f in c.faces() {
        assert!(f.uv_axes.is_none());
        let (u, _) = render_uv_axes(f.normal);
        let pr = face_uv_projection_of(&c, f.index);
        for (k, &i) in f.indices.iter().enumerate() {
            assert!(approx(pr.us[k], kernel::dot(c.verts()[i as usize], u), 1e-9));
        }
    }
}

// test_a_converted_box_keeps_the_box_projection
#[test]
fn a_converted_box_keeps_the_box_projection() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    let c = convex(&b);
    let p = pos(&b);
    let s = size(&b);
    for f in c.faces() {
        let pr = face_uv_projection_of(&c, f.index);
        if matches!(f.tag_str(), Some("west") | Some("east")) {
            assert_eq!(f.uv_axes, Some((v(0.0, 1.0, 0.0), v(0.0, 0.0, -1.0))));
            for (k, &i) in f.indices.iter().enumerate() {
                let q = c.verts()[i as usize];
                let local = v((q.x - p.x) / s.x, (q.y - p.y) / s.y, (q.z - p.z) / s.z);
                assert!(approx((pr.us[k] - pr.u0) / pr.eu, local.y + 0.5, 1e-9));
                assert!(approx((pr.vs[k] - pr.v0) / pr.ev, 0.5 - local.z, 1e-9));
            }
        } else {
            assert!(f.uv_axes.is_none());
        }
    }
}

// test_rotation_leaves_every_face_uv_untouched
#[test]
fn rotation_leaves_every_face_uv_untouched() {
    let mut b = make_box(v(512.0, 0.0, 256.0), v(128.0, 64.0, 96.0));
    box_to_geometry(&mut b);
    let before = face_uvs(&b);
    assert!(rotate_brush(&mut b, 37.0, v(0.0, 1.0, 0.0), Some(DVec3::ZERO)));
    uvs_close(&before, &face_uvs(&b), 1e-9);
}

// test_texture_lock_survives_compound_rotations
#[test]
fn texture_lock_survives_compound_rotations() {
    let mut b = make_box(v(512.0, 0.0, 256.0), v(128.0, 64.0, 96.0));
    box_to_geometry(&mut b);
    let before = face_uvs(&b);
    rotate_brush(&mut b, 37.0, v(0.0, 1.0, 0.0), Some(DVec3::ZERO));
    rotate_brush(&mut b, -14.0, v(0.0, 0.0, 1.0), Some(v(100.0, 20.0, -5.0)));
    rotate_brush(&mut b, 61.0, v(1.0, 0.0, 0.0), Some(v(-40.0, 8.0, 900.0)));
    uvs_close(&before, &face_uvs(&b), 1e-8);
}

// test_rotation_does_not_flip_a_face_across_the_dominant_axis
#[test]
fn rotation_does_not_flip_a_face() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    let before = face_uvs(&b);
    rotate_brush(&mut b, 90.0, v(0.0, 1.0, 0.0), Some(DVec3::ZERO));
    uvs_close(&before, &face_uvs(&b), 1e-8);
}

// test_rotation_records_an_orthonormal_basis_on_every_plane
#[test]
fn rotation_records_an_orthonormal_basis() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    assert!(rotate_brush(&mut b, 23.0, v(0.0, 1.0, 0.0), None));
    for p in planes(&b) {
        let u = py::vec3(p.get("uv_u").unwrap()).unwrap();
        let w = py::vec3(p.get("uv_v").unwrap()).unwrap();
        assert!(papprox(u.length(), 1.0) && papprox(w.length(), 1.0));
        assert!(kernel::dot(u, w).abs() < 1e-9);
    }
}

// test_face_scale_survives_a_rotation
#[test]
fn face_scale_survives_a_rotation() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    for p in brush::planes_mut(&mut b).unwrap() {
        p.as_object_mut().unwrap().insert("uv_scale", py::pval(2.5, 0.75));
    }
    assert!(rotate_brush(&mut b, 31.0, v(0.0, 1.0, 0.0), None));
    for p in planes(&b) {
        assert_eq!(p.get("uv_scale"), Some(&py::pval(2.5, 0.75)));
    }
}

// test_the_texture_basis_is_saved_and_reloaded
#[test]
fn the_texture_basis_is_saved_and_reloaded() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    rotate_brush(&mut b, 19.0, v(0.0, 1.0, 0.0), None);
    let saved: Vec<Map> = planes(&b).iter().map(plane_to_json).collect();
    assert!(saved.iter().all(|p| p.contains_key("uv_u") && p.contains_key("uv_v")));
    let mut re = Map::new();
    re.insert("pos", b.get("pos").unwrap().clone());
    re.insert("size", b.get("size").unwrap().clone());
    let mut g = Map::new();
    g.insert("planes", Value::Array(saved.into_iter().map(Value::Object).collect()));
    re.insert("geometry", Value::Object(g));
    uvs_close(&face_uvs(&b), &face_uvs(&re), 1e-12);
}

// test_a_component_drag_keeps_a_rotated_face_locked
#[test]
fn a_component_drag_keeps_a_rotated_face_locked() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    rotate_brush(&mut b, 25.0, v(0.0, 1.0, 0.0), None);
    let mut pts = brush_points(&b, &Solve);
    pts[0] = pts[0] + v(0.0, 8.0, 0.0);
    assert!(rebuild_brush_from_points(&mut b, &pts));
    assert!(planes(&b).iter().filter(|p| p.contains_key("uv_u")).count() >= 5);
}

// test_clipping_a_rotated_brush_keeps_the_basis_on_the_old_faces
#[test]
fn clipping_a_rotated_brush_keeps_the_basis() {
    let mut b = default_box();
    box_to_geometry(&mut b);
    rotate_brush(&mut b, 25.0, v(0.0, 1.0, 0.0), None);
    let before = planes(&b).len();
    assert!(clip_brush(&mut b, v(0.0, 1.0, 0.0), 0.0, false, None, None));
    assert_eq!(planes(&b).iter().filter(|p| p.get("uv_u").is_some_and(Value::truthy)).count(), before);
}

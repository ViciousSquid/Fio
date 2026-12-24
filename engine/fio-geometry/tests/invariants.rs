//! Port of tests/geometry/test_convex_invariants.py: every invariant over
//! the same shape catalogue.

mod common;
use common::*;

use fio_geometry::*;
use fio_json::Map;
use fio_math::DVec3;

fn clipped_box(scale: f64) -> Vec<Map> {
    clip_planes(&bp(DVec3::ZERO, DVec3::splat(64.0 * scale)), unit(v(1.0, 1.0, 0.0)), 20.0 * scale, false, None, None, None)
}

fn shapes() -> Vec<(&'static str, Vec<Map>)> {
    let wedge_n = unit(v(0.0, 1.0, 0.06));
    vec![
        ("box", bp(DVec3::ZERO, DVec3::splat(64.0))),
        ("box_offcentre", bp(v(300.0, -120.0, 75.0), v(128.0, 16.0, 48.0))),
        ("tetrahedron", tetrahedron_planes(64.0)),
        ("clipped_once", clipped_box(1.0)),
        ("clipped_twice", clip_planes(&clipped_box(1.0), unit(v(0.0, 1.0, 1.0)), 18.0, false, None, None, None)),
        ("acute_wedge", clip_planes(&bp(DVec3::ZERO, v(512.0, 64.0, 512.0)), wedge_n, 2.0, false, None, None, None)),
        ("tiny", bp(DVec3::ZERO, DVec3::splat(0.05))),
        ("huge", bp(DVec3::ZERO, DVec3::splat(16384.0))),
        ("thin_slab", bp(DVec3::ZERO, v(2048.0, 1.0, 2048.0))),
        ("rotated", rotate_planes(&bp(DVec3::ZERO, DVec3::splat(64.0)), 37.0, v(0.0, 1.0, 0.0), DVec3::ZERO)),
        ("rotated_offaxis", rotate_planes(&bp(DVec3::ZERO, v(96.0, 32.0, 64.0)), 23.0, v(0.3, 1.0, -0.6), v(12.0, 0.0, 5.0))),
        ("scaled", scale_planes(&bp(DVec3::ZERO, DVec3::splat(64.0)), v(3.0, 0.5, 1.25), v(10.0, 0.0, -4.0))),
    ]
}

fn span(c: &ConvexGeometry) -> f64 {
    c.extents().max_element().max(1.0)
}

#[test]
fn every_vertex_satisfies_every_half_space() {
    for (name, p) in shapes() {
        let c = ConvexGeometry::new(p);
        assert!(c.is_valid(), "{name}");
        assert!(worst_outside(&c) <= EPS * span(&c), "{name}");
    }
}

#[test]
fn the_vertex_centroid_is_inside_and_far_points_are_not() {
    for (name, p) in shapes() {
        let c = ConvexGeometry::new(p);
        let centroid = c.verts().iter().fold(DVec3::ZERO, |a, b| a + *b) / c.verts().len() as f64;
        assert!(c.contains_point(centroid, EPS), "{name}");
        let (lo, hi) = c.bounds();
        assert!(!c.contains_point(hi + (hi - lo) + DVec3::splat(10.0), EPS), "{name}");
        assert_eq!(c.center(), (lo + hi) * 0.5);
    }
}

#[test]
fn faces_lie_on_their_planes_wound_outward_without_repeats() {
    for (name, p) in shapes() {
        let c = ConvexGeometry::new(p);
        let tol = EPS * span(&c);
        for f in c.faces() {
            let (n, d) = kernel::plane_nd(f.record);
            let n = unit(n);
            let ring = c.mesh.ring_points(f.index);
            assert!(ring.len() >= 3, "{name}");
            for q in &ring {
                assert!((kernel::dot(*q, n) - d).abs() <= tol, "{name} plane {}", f.plane);
            }
            assert!(kernel::dot(kernel::poly_normal(&ring), f.normal) > 0.9, "{name}");
            let mut idx = f.indices.to_vec();
            idx.sort();
            idx.dedup();
            assert_eq!(idx.len(), f.indices.len(), "{name}");
        }
    }
}

#[test]
fn every_edge_is_shared_by_exactly_two_faces_and_euler_holds() {
    for (name, p) in shapes() {
        let c = ConvexGeometry::new(p);
        let mut counts = std::collections::HashMap::new();
        for f in c.faces() {
            let r = f.indices;
            for k in 0..r.len() {
                let (a, b) = (r[k], r[(k + 1) % r.len()]);
                *counts.entry(if a < b { (a, b) } else { (b, a) }).or_insert(0) += 1;
            }
        }
        assert!(counts.values().all(|&n| n == 2), "{name}");
        assert_eq!(euler(&c), 2, "{name}");
        let e = c.edges();
        let mut s = e.to_vec();
        s.sort();
        s.dedup();
        assert_eq!(s, e, "{name}");
        assert!(e.iter().all(|(a, b)| a < b && (*b as usize) < c.verts().len()));
    }
}

#[test]
fn bounds_contain_and_are_tight() {
    for (name, p) in shapes() {
        let c = ConvexGeometry::new(p);
        let (lo, hi) = c.bounds();
        for a in 0..3 {
            let mn = c.verts().iter().map(|q| q[a]).fold(f64::INFINITY, f64::min);
            let mx = c.verts().iter().map(|q| q[a]).fold(f64::NEG_INFINITY, f64::max);
            assert_eq!((mn, mx), (lo[a], hi[a]), "{name}");
        }
    }
}

#[test]
fn recomputation_is_bit_identical() {
    for (name, p) in shapes() {
        let a = ConvexGeometry::new(p.clone());
        let b = ConvexGeometry::new(p);
        assert_eq!(a.mesh, b.mesh, "{name}");
    }
}

#[test]
fn plane_order_does_not_change_the_solid() {
    for (name, p) in shapes() {
        let a = ConvexGeometry::new(p.clone());
        let mut r = p;
        r.reverse();
        let b = ConvexGeometry::new(r);
        let (x, y) = (sorted_rounded(a.verts(), 6), sorted_rounded(b.verts(), 6));
        assert_eq!(x.len(), y.len(), "{name}");
        for (p, q) in x.iter().zip(&y) {
            for k in 0..3 {
                assert!((p[k] - q[k]).abs() <= 1e-5, "{name}");
            }
        }
    }
}

#[test]
fn translation_preserves_topology_and_round_trips() {
    let delta = v(137.5, -42.25, 918.0);
    for (name, p) in shapes() {
        let c = ConvexGeometry::new(p.clone());
        let moved = ConvexGeometry::new(translate_planes(&p, delta));
        assert_eq!(moved.verts().len(), c.verts().len(), "{name}");
        assert_eq!(moved.mesh.indices, c.mesh.indices, "{name}");
        let shifted: Vec<DVec3> = c.verts().iter().map(|q| *q + delta).collect();
        let (x, y) = (sorted_rounded(&shifted, 4), sorted_rounded(moved.verts(), 4));
        for (p, q) in x.iter().zip(&y) {
            for k in 0..3 {
                assert!((p[k] - q[k]).abs() <= 1e-3, "{name}");
            }
        }
        let d2 = v(1000.0, -250.0, 37.5);
        let back = ConvexGeometry::new(translate_planes(&translate_planes(&p, d2), -d2));
        for (a, b) in back.verts().iter().zip(c.verts()) {
            assert!(vapprox(*a, *b, 1e-6), "{name}");
        }
    }
}

#[test]
fn triangulation_and_collision_cover_every_face() {
    for (name, p) in shapes() {
        let c = ConvexGeometry::new(p);
        let t = c.triangulate();
        let tris: usize = c.faces().map(|f| f.indices.len() - 2).sum();
        assert_eq!(t.positions.len(), tris * 3, "{name}");
        assert_eq!(t.normals.len(), t.positions.len());
        assert_eq!(t.uvs.len(), t.positions.len());
        let tol = EPS.max(f32::EPSILON as f64 * 8.0) * span(&c);
        for q in &t.positions {
            let q = v(q[0] as f64, q[1] as f64, q[2] as f64);
            assert!(c.contains_point(q, tol), "{name}");
        }
        assert_eq!(c.collision_triangles().len(), tris, "{name}");
    }
}

fn point_in_convex_polygon(p: (f64, f64), poly: &[(f64, f64)], eps: f64) -> bool {
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let len = ex.hypot(ey);
        if len < 1e-12 {
            continue;
        }
        if (ex * (p.1 - a.1) - ey * (p.0 - a.0)) / len < -eps {
            return false;
        }
    }
    true
}

#[test]
fn silhouette_is_a_closed_hull_containing_the_projection() {
    for (name, p) in shapes() {
        let c = ConvexGeometry::new(p);
        for (a1, a2) in [(0, 2), (0, 1), (1, 2)] {
            let hull = c.silhouette(a1, a2);
            assert!(hull.len() >= 3, "{name}");
            for q in c.verts() {
                assert!(point_in_convex_polygon((q[a1], q[a2]), &hull, 1e-4), "{name}");
            }
        }
    }
}

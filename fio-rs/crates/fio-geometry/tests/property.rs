//! Port of tests/geometry/test_property_based.py with a deterministic
//! SplitMix64 generator (not NumPy's PCG64, so the generated cases differ
//! from Python's; the invariants are the same).

mod common;
use common::*;

use fio_geometry::planes::FACE_TAGS;
use fio_geometry::*;
use fio_json::{Map, Value};
use fio_math::DVec3;

const SEEDS: [u64; 16] = [1, 2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47];

fn random_convex_planes(rng: &mut Rng) -> Vec<Map> {
    let count = rng.int(3, 10);
    let radius = rng.uniform(8.0, 400.0);
    let mut p = bp(DVec3::ZERO, DVec3::splat(radius * 4.0));
    for _ in 0..count {
        let n = rng.normal3();
        if n.length() < 1e-9 {
            continue;
        }
        let n = n / n.length();
        p.push(make_plane(n, n * radius, None, None, None));
    }
    p
}

fn random_cloud(rng: &mut Rng) -> Vec<DVec3> {
    let count = rng.int(5, 25);
    let scale = rng.uniform(4.0, 900.0);
    (0..count).map(|_| rng.normal3() * scale).collect()
}

#[test]
fn generated_plane_sets_are_valid_closed_tight_and_stable() {
    for seed in SEEDS {
        let mut rng = Rng::new(seed);
        let p = random_convex_planes(&mut rng);
        let c = ConvexGeometry::new(p.clone());
        assert!(c.is_valid(), "seed {seed}");
        assert!(worst_outside(&c) <= EPS * c.extents().max_element().max(1.0), "seed {seed}");
        assert_eq!(euler(&c), 2, "seed {seed}");
        assert_eq!(ConvexGeometry::new(p.clone()).mesh, c.mesh, "seed {seed}");
        // Translation keeps the topology.
        let delta = v(rng.uniform(-5000.0, 5000.0), rng.uniform(-5000.0, 5000.0), rng.uniform(-5000.0, 5000.0));
        let moved = ConvexGeometry::new(translate_planes(&p, delta));
        assert_eq!(moved.verts().len(), c.verts().len(), "seed {seed}");
        assert_eq!(moved.mesh.indices, c.mesh.indices, "seed {seed}");
        // Scaling scales the extents.
        let f = v(2.0, 0.5, 3.0);
        let s = ConvexGeometry::new(scale_planes(&p, f, DVec3::ZERO));
        let want = c.extents().mul_elem(f);
        for k in 0..3 {
            assert!((s.extents()[k] - want[k]).abs() <= 1e-6 * want[k].abs(), "seed {seed}");
        }
        // contains_point agrees with the half-space arithmetic.
        let (lo, hi) = c.bounds();
        let sp = hi - lo;
        for _ in 0..64 {
            let q = v(
                rng.uniform(lo.x - sp.x * 0.5, hi.x + sp.x * 0.5),
                rng.uniform(lo.y - sp.y * 0.5, hi.y + sp.y * 0.5),
                rng.uniform(lo.z - sp.z * 0.5, hi.z + sp.z * 0.5),
            );
            let want = c.normals.iter().zip(&c.offsets).all(|(n, d)| kernel::dot(*n, q) - d <= EPS);
            assert_eq!(c.contains_point(q, EPS), want);
        }
    }
}

fn fuzz_brush() -> Map {
    let mut b = Map::new();
    b.insert("pos", fl3(DVec3::ZERO));
    b.insert("size", fl3(DVec3::splat(256.0)));
    b.insert("name", "fuzz".into());
    let mut t = Map::new();
    for tag in FACE_TAGS {
        t.insert(tag, Value::Str("t.png".into()));
    }
    b.insert("textures", Value::Object(t));
    b
}

#[test]
fn a_random_clip_sequence_never_leaks_geometry() {
    for seed in SEEDS {
        let mut rng = Rng::new(seed);
        let mut b = fuzz_brush();
        let mut applied: Vec<(DVec3, f64)> = Vec::new();
        for _ in 0..6 {
            let n = rng.normal3();
            if n.length() < 1e-9 {
                continue;
            }
            let n = n / n.length();
            let d = rng.uniform(-40.0, 120.0);
            if !clip_brush(&mut b, n, d, false, None, None) {
                continue;
            }
            applied.push((n, d));
            let c = convex(&b);
            assert!(c.is_valid(), "seed {seed}");
            for (pn, pd) in &applied {
                let over = c.verts().iter().map(|q| kernel::dot(*q, *pn) - pd).fold(f64::NEG_INFINITY, f64::max);
                assert!(over <= EPS * 100.0, "seed {seed}: {over}");
            }
        }
    }
}

#[test]
fn a_random_clip_sequence_keeps_pos_in_step() {
    for seed in SEEDS {
        let mut rng = Rng::new(seed + 1000);
        let mut b = fuzz_brush();
        for _ in 0..5 {
            let n = rng.normal3();
            let n = n / n.length().max(1e-9);
            clip_brush(&mut b, n, rng.uniform(0.0, 100.0), false, None, None);
        }
        let (lo, hi) = convex(&b).bounds();
        assert!(vapprox(pos(&b), (lo + hi) * 0.5, 1e-3), "seed {seed}");
    }
}

#[test]
fn hulls_of_point_clouds_contain_them_and_are_closed() {
    let mut nonempty = 0;
    for seed in SEEDS {
        let mut rng = Rng::new(seed + 2000);
        let pts = random_cloud(&mut rng);
        let ps = convex_hull_planes(&pts, EPS);
        if ps.is_empty() {
            continue;
        }
        nonempty += 1;
        let scale = pts.iter().map(|p| p.abs().max_element()).fold(0.0, f64::max);
        let tol = EPS * scale.max(1.0);
        for p in &ps {
            let (n, d) = kernel::plane_nd(p);
            for q in &pts {
                assert!(kernel::dot(*q, n) - d <= tol, "seed {seed}");
            }
        }
        assert_eq!(euler(&ConvexGeometry::new(ps)), 2, "seed {seed}");
    }
    assert!(nonempty >= 12);
}

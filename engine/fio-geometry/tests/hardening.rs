//! Port of tests/geometry/test_convex_hardening.py and
//! tests/geometry/test_geometry_cache.py.

mod common;
use common::*;

use std::sync::Arc;

use fio_geometry::*;
use fio_json::{Map, Value};
use fio_math::DVec3;

fn make_box(size: f64) -> Map {
    let mut b = Map::new();
    b.insert("id", "test-brush".into());
    b.insert("pos", fl3(DVec3::ZERO));
    b.insert("size", fl3(DVec3::splat(size)));
    b
}

// test_a_clip_that_misses_the_brush_changes_nothing / repeated misses
#[test]
fn missed_clips_never_grow_the_plane_set() {
    let mut b = make_box(256.0);
    box_to_geometry(&mut b);
    let before = planes(&b);
    for _ in 0..20 {
        assert!(!clip_brush(
            &mut b,
            v(1.0, 0.0, 0.0),
            10_000.0,
            false,
            None,
            None
        ));
    }
    assert_eq!(planes(&b), before);
}

// test_a_clip_on_a_plane_the_brush_already_has_is_refused
#[test]
fn a_clip_on_an_existing_plane_is_refused() {
    let mut b = make_box(256.0);
    box_to_geometry(&mut b);
    let tris = convex(&b).collision_triangles().len();
    assert!(!clip_brush(
        &mut b,
        v(1.0, 0.0, 0.0),
        128.0,
        false,
        None,
        None
    ));
    assert_eq!(planes(&b).len(), 6);
    assert_eq!(convex(&b).collision_triangles().len(), tris);
}

// test_a_clip_that_really_cuts_is_still_accepted
#[test]
fn a_real_clip_is_accepted() {
    let mut b = make_box(256.0);
    assert!(clip_brush(&mut b, v(1.0, 1.0, 0.0), 0.0, false, None, None));
    assert_eq!(planes(&b).len(), 7);
    let c = convex(&b);
    assert!(c.is_valid() && c.faces().any(|f| f.plane == 6));
}

// test_two_brushes_with_identical_geometry_have_distinct_signatures (+ epoch tests)
#[test]
fn signatures_and_epochs() {
    let mut a = make_box(256.0);
    let mut b = make_box(256.0);
    box_to_geometry(&mut a);
    box_to_geometry(&mut b);
    let sa = geometry_signature(&mut a).unwrap();
    let sb = geometry_signature(&mut b).unwrap();
    assert_ne!(sa, sb);
    assert_ne!(sa.epoch, sb.epoch);
    assert_eq!(sa.planes, sb.planes);
    // Invalidation moves the epoch strictly forward.
    let mut seen = vec![sa.epoch];
    for _ in 0..5 {
        invalidate_geometry_cache(&mut a);
        seen.push(geometry_signature(&mut a).unwrap().epoch);
    }
    assert!(seen.windows(2).all(|w| w[0] < w[1]));
    // A box has none.
    assert!(geometry_signature(&mut make_box(64.0)).is_none());
    assert!(GEO_RUNTIME_KEYS.contains(&"_geo_epoch"));
}

// test_an_identical_copy_of_a_brush_gets_a_fresh_epoch
#[test]
fn an_identical_copy_gets_a_fresh_epoch() {
    let mut original = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut original);
    let s0 = geometry_signature(&mut original).unwrap();
    let mut restored = original.clone();
    restored.retain(|k, _| !GEO_RUNTIME_KEYS.contains(&k));
    let s1 = geometry_signature(&mut restored).unwrap();
    assert_eq!(s0.planes, s1.planes);
    assert_ne!(s0.epoch, s1.epoch);
}

// test_a_sub_thousandth_plane_nudge_is_covered_by_the_epoch
#[test]
fn sub_thousandth_nudge_is_covered_by_the_epoch() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let before = geometry_signature(&mut b).unwrap();
    let p0 = brush::planes_mut(&mut b).unwrap()[0]
        .as_object_mut()
        .unwrap();
    let d = planes::plane_d(p0);
    p0.insert("d", Value::Float(d + 1e-6));
    assert_eq!(geometry_signature(&mut b).unwrap().planes, before.planes);
    invalidate_geometry_cache(&mut b);
    assert_ne!(geometry_signature(&mut b).unwrap(), before);
}

#[test]
fn nearly_parallel_cuts_stay_valid() {
    for angle in [89.9f64, 89.99, 89.999, 89.9999, 0.001] {
        let mut b = make_box(512.0);
        let n = v(angle.to_radians().cos(), angle.to_radians().sin(), 0.0);
        assert!(clip_brush(&mut b, n, 0.0, false, None, None), "{angle}");
        let c = convex(&b);
        assert!(
            c.is_valid() && c.verts().iter().all(|p| p.is_finite()),
            "{angle}"
        );
    }
}

#[test]
fn small_brushes_keep_their_corners() {
    for s in [512.0, 64.0, 8.0, 1.0, 0.1, 0.01] {
        let sh = get_shape(&make_box(s), &Solve).unwrap();
        assert!(sh.is_valid());
        assert_eq!((sh.verts().len(), sh.face_count()), (8, 6), "{s}");
    }
}

#[test]
fn an_acute_wedge_survives_a_second_cut() {
    let mut b = make_box(512.0);
    assert!(clip_brush(
        &mut b,
        v(1.0, 0.05, 0.0),
        0.0,
        false,
        None,
        None
    ));
    assert!(clip_brush(
        &mut b,
        v(-1.0, 0.05, 0.0),
        0.0,
        false,
        None,
        None
    ));
    assert!(convex(&b).is_valid());
}

#[test]
fn squashing_a_brush_flat_is_rejected() {
    let mut b = make_box(256.0);
    box_to_geometry(&mut b);
    let top = planes(&b)
        .iter()
        .position(|p| kernel::plane_nd(p).0.y > 0.9)
        .unwrap();
    let before = planes(&b);
    assert!(!offset_brush_planes(&mut b, &[(top, -128.0 + 1e-5)]));
    assert_eq!(planes(&b), before);
}

#[test]
fn a_corner_flung_across_the_map_is_rejected() {
    let mut b = make_box(64.0);
    let mut pts = brush_points(&b, &Solve);
    pts[0] = pts[0] + v(MAX_BRUSH_EXTENT * 2.0, 0.0, 0.0);
    assert!(!rebuild_brush_from_points(&mut b, &pts));
}

// test_repeated_component_edits_do_not_drift_or_accumulate_planes
#[test]
fn repeated_component_edits_do_not_drift() {
    let mut b = make_box(64.0);
    let start = sorted_rounded(&brush_points(&b, &Solve), 12);
    for _ in 0..200 {
        let mut pts = brush_points(&b, &Solve);
        pts[0] = pts[0] + v(1.0, 0.0, 0.0);
        assert!(rebuild_brush_from_points(&mut b, &pts));
        let mut pts = brush_points(&b, &Solve);
        let moved = argmax(&pts.iter().map(|p| p.x - p.y + p.z).collect::<Vec<_>>());
        pts[moved] = pts[moved] - v(1.0, 0.0, 0.0);
        assert!(rebuild_brush_from_points(&mut b, &pts));
    }
    let end = column_sorted(&brush_points(&b, &Solve));
    let start = column_sorted(
        &start
            .iter()
            .map(|p| DVec3::from_array(*p))
            .collect::<Vec<_>>(),
    );
    assert_eq!(end.len(), start.len());
    for (p, q) in end.iter().zip(&start) {
        for k in 0..3 {
            assert!((p[k] - q[k]).abs() <= 1e-6);
        }
    }
    assert_eq!(planes(&b).len(), 6);
}

#[test]
fn a_heavily_clipped_brush_grows_only_by_cuts_that_bound_it() {
    let mut b = make_box(512.0);
    let cuts = [
        v(1.0, 1.0, 0.0),
        v(0.0, 1.0, 1.0),
        v(1.0, 0.0, 1.0),
        v(-1.0, 1.0, 0.0),
        v(1.0, 1.0, 1.0),
    ];
    let landed = cuts
        .iter()
        .filter(|n| clip_brush(&mut b, **n, 180.0, false, None, None))
        .count();
    assert_eq!(planes(&b).len(), 6 + landed);
    let c = convex(&b);
    let mut ps: Vec<usize> = c.faces().map(|f| f.plane).collect();
    let n = ps.len();
    ps.sort();
    ps.dedup();
    assert_eq!(ps.len(), n);
}

// test_a_cut_face_keeps_its_key_when_a_later_cut_removes_another_plane
#[test]
fn a_cut_face_keeps_its_key() {
    let mut b = make_box(512.0);
    assert!(clip_brush(&mut b, v(1.0, 1.0, 0.0), 0.0, false, None, None));
    let key = faces::face_keys(&b)
        .into_iter()
        .find(|k| k.starts_with('#'))
        .unwrap();
    assert!(faces::set_face_material(
        &mut b,
        &key,
        &faces::MaterialEdit::default().texture("CUT.png")
    ));
    assert!(clip_brush(
        &mut b,
        v(0.0, 1.0, 0.0),
        -100.0,
        false,
        None,
        None
    ));
    assert!(faces::face_keys(&b).contains(&key));
    assert_eq!(
        faces::face_record(&b, &key).texture.as_deref(),
        Some("CUT.png")
    );
}

#[test]
fn bounds_stay_in_sync_through_clips() {
    let mut b = make_box(256.0);
    assert!(clip_brush(&mut b, v(0.0, 1.0, 0.0), 0.0, false, None, None));
    let (lo, hi) = convex(&b).bounds();
    assert!(vapprox(pos(&b), (lo + hi) * 0.5, 1e-6));
    assert!(vapprox(size(&b), hi - lo, 1e-6));
}

// --- tests/geometry/test_geometry_cache.py, against GeoCache -------------

#[test]
fn an_unchanged_brush_reuses_its_solved_shape() {
    let cache = GeoCache::new();
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let first = local_convex(&b, &cache).unwrap();
    assert!(Arc::ptr_eq(&local_convex(&b, &cache).unwrap(), &first));
    // A clip replaces it.
    clip_brush(&mut b, v(0.0, 1.0, 0.0), 0.0, false, None, None);
    let after = get_convex(&b, &cache).unwrap();
    assert!(!Arc::ptr_eq(&after, &first));
    assert!(after.bounds().1.y.abs() < 1e-9);
}

#[test]
fn a_shape_is_found_by_its_planes_where_they_lie() {
    // What a brush's stored planes are solved to is what copies of them are,
    // and a cache knows one for the other.
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let planes = brush::planes_of(&b);
    let cache = GeoCache::new();
    let stored = local_convex(&b, &cache).unwrap();
    assert!(Arc::ptr_eq(&cache.solve(&planes), &stored));
    assert_eq!(cache.stats(), (1, 1));
    assert_eq!(stored.planes, planes);
    assert_eq!(*local_convex(&b, &Solve).unwrap(), *Solve.solve(&planes));
    // An entry that is no record reads as an empty one, either way.
    let odd = [Value::Null, Value::Object(planes[0].clone())];
    let read = [Map::new(), planes[0].clone()];
    assert_eq!(*cache.solve_stored(&odd), *cache.solve(&read));
    assert!(Arc::ptr_eq(&cache.solve_stored(&odd), &cache.solve(&read)));
}

#[test]
fn the_brush_solved_last_is_not_solved_again() {
    // Without a cache, what is made of one brush in a row has one shape...
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let first = local_convex(&b, &Solve).unwrap();
    assert!(Arc::ptr_eq(&local_convex(&b, &Solve).unwrap(), &first));
    assert!(Arc::ptr_eq(&Solve.solve(&brush::planes_of(&b)), &first));
    // ... and another brush has its own, the same as it ever was.
    let mut other = b.clone();
    clip_brush(&mut other, v(0.0, 1.0, 0.0), 0.0, false, None, None);
    let cut = local_convex(&other, &Solve).unwrap();
    assert!(!Arc::ptr_eq(&cut, &first));
    assert_eq!(*local_convex(&b, &Solve).unwrap(), *first);
    assert_eq!(*local_convex(&other, &GeoCache::new()).unwrap(), *cut);
}

#[test]
fn a_box_shape_is_cached_and_follows_moves() {
    let cache = GeoCache::new();
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    let s = get_shape(&b, &cache).unwrap();
    assert!(Arc::ptr_eq(&get_shape(&b, &cache).unwrap(), &s));
    assert!(!b.contains_key("geometry"));
    b.insert("pos", fl3(v(100.0, 0.0, 0.0)));
    let t = get_shape(&b, &cache).unwrap();
    assert!(!Arc::ptr_eq(&t, &s));
    assert!(papprox(t.center().x, 100.0));
}

#[test]
fn translating_moves_the_world_shape() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    translate_brush(&mut b, v(250.0, 0.0, 0.0));
    assert!(papprox(convex(&b).center().x, 250.0));
}

// test_a_texture_change_invalidates_the_cache_even_though_the_planes_match
#[test]
fn a_texture_change_is_seen_by_the_cache() {
    let cache = GeoCache::new();
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let before = local_convex(&b, &cache).unwrap();
    assert_eq!(before.face(0).texture_str(), Some("Dev/512.jpg"));
    brush::planes_mut(&mut b).unwrap()[0]
        .as_object_mut()
        .unwrap()
        .insert("texture", "Dev/other.png".into());
    let after = local_convex(&b, &cache).unwrap();
    assert!(!Arc::ptr_eq(&after, &before));
    assert_eq!(after.face(0).texture_str(), Some("Dev/other.png"));
}

// test_invalidation_also_drops_the_box_shape_cache
#[test]
fn invalidation_drops_runtime_keys() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    b.insert("_box_shape", Value::Int(1));
    invalidate_geometry_cache(&mut b);
    assert!(!b.contains_key("_box_shape"));
}

// test_every_runtime_key_the_module_writes_is_declared
#[test]
fn every_runtime_key_written_is_declared() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    get_convex(&b, &Solve);
    get_shape(&b, &Solve);
    build_collision_mesh(&mut b, &Solve).unwrap();
    geometry_signature(&mut b);
    for k in b.keys().filter(|k| k.starts_with('_')) {
        assert!(GEO_RUNTIME_KEYS.contains(&k.as_str()), "{k}");
    }
}

// test_the_cached_geometry_owns_its_planes
#[test]
fn the_solved_shape_owns_its_planes() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    box_to_geometry(&mut b);
    let c = local_convex(&b, &Solve).unwrap();
    let d0 = planes::plane_d(&c.planes[0]);
    brush::planes_mut(&mut b).unwrap()[0]
        .as_object_mut()
        .unwrap()
        .insert("d", Value::Float(9999.0));
    assert_eq!(planes::plane_d(&c.planes[0]), d0);
}

#[test]
fn cache_is_shareable_across_threads() {
    let cache = GeoCache::new();
    let b = default_angled("t");
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for _ in 0..10 {
                    assert!(local_convex(&b, &cache).unwrap().is_valid());
                }
            });
        }
    });
    let (hits, misses) = cache.stats();
    assert_eq!(hits + misses, 40);
    assert!(misses >= 1 && misses <= 4);
}

/// Curved glass (Rust only): of the shaders a curve may be Glass, and a map
/// that says so keeps it; any other is taken off it as before.
#[test]
fn a_curve_may_be_glass_and_nothing_else() {
    use fio_geometry::kinds::{self, Kind};
    let curve = |shader: &str| {
        let text = format!(
            r#"{{"name": "c", "shader": "{shader}", "glass_opacity": 0.2, "is_trigger": false,
                "patch": {{"width": 3, "height": 3, "points": []}}}}"#
        );
        match fio_json::parse_bytes(text.as_bytes()).unwrap() {
            fio_json::Value::Object(m) => m,
            _ => unreachable!(),
        }
    };
    let mut glass = curve("Glass");
    assert_eq!(kinds::refusal(&glass, Kind::Shader(Some("Glass"))), None);
    assert_eq!(
        kinds::refusal(&glass, Kind::Shader(Some("Water"))),
        Some(kinds::NOT_CURVE)
    );
    assert!(kinds::conflicts(&glass).is_empty());
    assert!(kinds::strip_from_curve(&mut glass).is_empty());
    assert_eq!(glass.get("shader").and_then(|v| v.as_str()), Some("Glass"));
    assert!(glass.get("glass_opacity").is_some());
    for other in ["Water", "Fog", "Glow"] {
        let mut c = curve(other);
        assert!(!kinds::conflicts(&c).is_empty(), "{other}");
        assert!(!kinds::strip_from_curve(&mut c).is_empty(), "{other}");
        assert!(c.get("shader").is_none(), "{other}");
    }
}

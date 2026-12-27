//! Every brush of every shipped map (`maps`):
//!
//! * angled brushes: the stored planes solve to a convex solid whose every
//!   corner is on/behind every plane (within EPS, scaled by size), every
//!   face ring lies on its plane and is wound outward, and the surface is a
//!   closed 2-manifold (each edge shared by exactly two faces, V - E + F =
//!   2), but for a slit of less than `SLIT` where more than three planes were
//!   meant to meet in a corner and their stored numbers miss it by a hair;
//! * box brushes: `box_planes(pos, size)` is that box exactly;
//! * the load pipeline (legacy faces, localisation, tool textures, kinds)
//!   keeps every angled solid where its file put it, and a version-4 export
//!   of the loaded record describes the same solid.

mod common;
use common::*;

use fio_geometry::*;
use fio_json::Value;
use fio_math::DVec3;

/// As far apart as two corners may be and be one: nobody sees or passes it.
/// (A rock's worst, with its planes measured from 2700 units away.)
const SLIT: f64 = 4e-3;

fn check_solid(name: &str, id: &str, c: &ConvexGeometry) {
    assert!(c.is_valid(), "{name} {id}: invalid solid");
    let span = c.extents().max_element().max(1.0);
    let tol = EPS * span;
    assert!(worst_outside(c) <= tol, "{name} {id}: corner outside a plane");
    let mut edges = std::collections::HashMap::new();
    let verts = c.verts();
    let one = |i: u32| (0..=i).find(|&k| (verts[k as usize] - verts[i as usize]).length() < SLIT).unwrap();
    let mut faces = 0;
    for f in c.faces() {
        let (n, d) = kernel::plane_nd(f.record);
        let len = n.length();
        let ring = c.mesh.ring_points(f.index);
        for q in &ring {
            assert!((kernel::dot(*q, n) / len - d / len).abs() <= tol, "{name} {id}: face {} not planar", f.plane);
        }
        assert!(kernel::dot(kernel::poly_normal(&ring), f.normal) > 0.9, "{name} {id}: face wound inward");
        let mut r: Vec<u32> = f.indices.iter().map(|&i| one(i)).collect();
        r.dedup();
        if r.len() > 1 && r[0] == r[r.len() - 1] {
            r.pop();
        }
        if r.len() < 3 {
            continue;
        }
        faces += 1;
        for k in 0..r.len() {
            let (a, b) = (r[k], r[(k + 1) % r.len()]);
            *edges.entry(if a < b { (a, b) } else { (b, a) }).or_insert(0) += 1;
        }
    }
    assert!(edges.values().all(|&n| n == 2), "{name} {id}: open or non-manifold edge");
    let corners = (0..verts.len() as u32).filter(|&i| one(i) == i).count();
    assert_eq!(corners as i64 - edges.len() as i64 + faces, 2, "{name} {id}");
}

fn same_solid(a: &ConvexGeometry, b: &ConvexGeometry) -> bool {
    let within = |a: &ConvexGeometry, b: &ConvexGeometry, tol: f64| {
        a.verts().iter().all(|p| b.verts().iter().any(|q| (*p - *q).abs().max_element() <= tol))
    };
    let alike = a.verts().len() == b.verts().len() && a.face_count() == b.face_count();
    // (Normals stored in few digits are made one long, which far from the
    // origin moves a corner a hundred thousandth. A corner with a slit may be
    // one here and two there.)
    alike && within(a, b, 1e-4) || within(a, b, SLIT) && within(b, a, SLIT) && has_slit(a, b)
}

fn has_slit(a: &ConvexGeometry, b: &ConvexGeometry) -> bool {
    [a, b].iter().any(|c| {
        let v = c.verts();
        (1..v.len()).any(|i| v[..i].iter().any(|p| (*p - v[i]).length() < SLIT))
    })
}

#[test]
fn every_shipped_brush_is_a_sound_solid() {
    let maps = shipped_maps();
    if maps.is_empty() {
        eprintln!("no maps directory; skipping");
        return;
    }
    let (mut angled, mut boxes) = (0, 0);
    for (name, level) in &maps {
        let layout = load::Layout::of_level(level);
        for raw in brushes_of(level) {
            let id = py::py_str(raw.get("id").unwrap_or(&Value::Null));
            if brush_has_geometry(&raw) {
                angled += 1;
                let stored = ConvexGeometry::from_planes(&planes(&raw));
                check_solid(name, &id, &stored);
                // As the file places it: world planes (< v5), or local planes at pos.
                let world = if layout.world_planes && !raw.contains_key("patch") {
                    stored.clone()
                } else {
                    stored.translated(pos(&raw))
                };
                let mut live = raw.clone();
                let warnings = load::migrate_loaded_brush(&mut live, layout, &mut || "generated-id".into());
                let _ = warnings;
                let loaded = convex(&live);
                check_solid(name, &id, &loaded);
                assert!(same_solid(&loaded, &world), "{name} {id}: load moved the solid");
                let (lo, hi) = world.bounds();
                assert!(vapprox(size(&live), hi - lo, 1e-9), "{name} {id}: size copy");
                // Exported for version-4 builds: world planes, the same solid.
                let exported = placement::world_layout(&live);
                assert!(same_solid(&ConvexGeometry::from_planes(&planes(&exported)), &world), "{name} {id}: v4 export");
            } else if raw.get("pos").is_some() && raw.get("size").is_some() {
                boxes += 1;
                let (p, s) = (pos(&raw), size(&raw));
                let shape = get_shape(&raw, &Solve).unwrap();
                if s.min_element() <= 0.0 {
                    continue; // degenerate authored box: no volume to check
                }
                check_solid(name, &id, &shape);
                assert_eq!((shape.verts().len(), shape.face_count()), (8, 6), "{name} {id}");
                let (lo, hi) = shape.bounds();
                assert!(vapprox(lo, p - s * 0.5, 1e-9 * p.abs().max_element().max(1.0)), "{name} {id}");
                assert!(vapprox(hi, p + s * 0.5, 1e-9 * p.abs().max_element().max(1.0)), "{name} {id}");
                let b = placement::world_bounds(&raw, &Solve, None);
                assert_eq!([b[0], b[1], b[2]], (p - s * 0.5).to_array(), "{name} {id}");
            }
        }
    }
    eprintln!("corpus: {} maps, {angled} angled brushes, {boxes} boxes", maps.len());
    assert!(angled > 0 && boxes > 0);
}

#[test]
fn every_shipped_map_loads_and_exports_legacy() {
    for (name, level) in shipped_maps() {
        let (out, _lossy) = faces::export_legacy_level(&level);
        assert_eq!(out.get("version"), Some(&Value::Int(3)), "{name}");
        assert_eq!(brushes_of(&out).len(), brushes_of(&level).len(), "{name}");
        // Kinds and tool-texture migration never fail on a shipped record.
        let layout = load::Layout::of_level(&level);
        for mut b in brushes_of(&level) {
            load::migrate_loaded_brush(&mut b, layout, &mut || "id".into());
            assert!(kinds::conflicts(&b).is_empty(), "{name}");
            assert!(!tool_textures::needs_migration(&b) || b.get("is_gravity_volume").is_some_and(Value::truthy), "{name}");
        }
    }
}

#[test]
fn shipped_curves_and_boxes_round_trip_signature() {
    // A loaded angled brush's plane JSON is canonical: re-serialising it is a no-op.
    for (_, level) in shipped_maps() {
        let layout = load::Layout::of_level(&level);
        for mut b in brushes_of(&level) {
            load::migrate_loaded_brush(&mut b, layout, &mut || "id".into());
            if !brush_has_geometry(&b) || layout.world_planes {
                continue;
            }
            for p in planes(&b) {
                let canon = plane_to_json(&p);
                let n = py::vec3(p.get("n").unwrap()).unwrap();
                assert_eq!(py::vec3(canon.get("n").unwrap()).unwrap(), n);
                let _ = DVec3::ZERO;
            }
        }
    }
}

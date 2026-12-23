//! Curves (engine/patch_geometry.py): the authored block, the derived plane
//! set, point edits and load-time sanitising. Mirrors the behaviour the
//! Python tests in tests/curves/ rely on at the geometry level.

mod common;
use common::*;

use fio_geometry::patch::{self, Grid};
use fio_geometry::*;
use fio_json::{Map, Value};
use fio_math::DVec3;

/// A 3x3 flat-ish patch with a raised centre, about the origin.
fn bump(h: f64) -> Grid {
    let mut points = Vec::new();
    for r in 0..3 {
        for c in 0..3 {
            let y = if r == 1 && c == 1 { h } else { 0.0 };
            points.push(v(c as f64 * 32.0 - 32.0, y, r as f64 * 32.0 - 32.0));
        }
    }
    Grid { width: 3, height: 3, points }
}

fn curve(g: &Grid, at: DVec3) -> Map {
    let mut b = Map::new();
    b.insert("id", "123e4567-e89b-12d3-a456-426614174000".into());
    b.insert("pos", fl3(at));
    b.insert("patch", Value::Object(patch::make_patch(g, "test", true, None, false, false).unwrap()));
    assert!(patch::commit(&mut b, None, Some("rock.png".into())));
    b
}

#[test]
fn make_and_sanitise_the_block() {
    let g = bump(16.0);
    let p = patch::make_patch(&g, "x", true, Some(&Value::Array(vec![Value::Int(99), Value::Str("2".into())])), false, false).unwrap();
    assert_eq!(p.get("subdivisions"), Some(&Value::Array(vec![Value::Int(32), Value::Int(2)])));
    assert_eq!(p.keys().cloned().collect::<Vec<_>>(), vec!["width", "height", "points", "subdivisions", "solid", "inverted", "preset", "cap_texture"]);
    assert!(patch::make_patch(&Grid { width: 2, height: 3, points: vec![DVec3::ZERO; 6] }, "", false, None, false, false).is_none());
    // A sanitised block is the same block normalised.
    assert_eq!(patch::sanitise_patch(&Value::Object(p.clone())), Some(p.clone()));
    let mut bad = p.clone();
    bad.insert("width", Value::Int(5));
    assert!(patch::sanitise_patch(&Value::Object(bad)).is_none());
    let mut nan = p.clone();
    nan.insert("points", Value::Array(vec![fl3(v(f64::NAN, 0.0, 0.0)); 9]));
    assert!(patch::sanitise_patch(&Value::Object(nan)).is_none());
    let mut no_preset = p;
    no_preset.insert("preset", Value::Null);
    assert_eq!(patch::sanitise_patch(&Value::Object(no_preset)).unwrap().get("preset"), Some(&Value::Str("None".into())));
}

#[test]
fn commit_derives_box_planes_carrying_the_material_and_recentres() {
    let b = curve(&bump(16.0), v(100.0, 0.0, 0.0));
    let ps = planes(&b);
    assert_eq!(ps.len(), 6);
    assert!(ps.iter().all(|p| p.get("texture") == Some(&Value::Str("rock.png".into())) && !p.contains_key("face")));
    // Control points' box is x -32..32, y 0..16, z -32..32: centred on y=8.
    assert!(vapprox(pos(&b), v(100.0, 8.0, 0.0), 1e-12));
    assert!(vapprox(size(&b), v(64.0, 16.0, 64.0), 1e-12));
    let world = patch::world_points(&b).unwrap();
    assert!(vapprox(world[4], v(100.0, 16.0, 0.0), 1e-12));
    // A curve is one face, keyed "curve", and is never clipped.
    let (_, keys) = surface_faces(&b, &Solve).unwrap();
    assert_eq!(keys, vec![("curve".to_string(), 0)]);
    let mut c = b.clone();
    assert!(!clip_brush(&mut c, v(0.0, 1.0, 0.0), 0.0, false, None, None));
}

#[test]
fn a_flat_curve_gets_a_thickness_and_a_collapsed_one_is_refused() {
    let b = curve(&bump(0.0), DVec3::ZERO);
    assert!(vapprox(size(&b), v(64.0, 2.0, 64.0), 1e-12));
    let mut c = b.clone();
    let before = c.clone();
    assert!(!patch::set_world_points(&mut c, &[DVec3::ZERO; 9]));
    assert_eq!(c.get("patch"), before.get("patch"));
}

#[test]
fn point_edits_rotate_and_fit() {
    let mut b = curve(&bump(16.0), DVec3::ZERO);
    assert!(patch::set_point(&mut b, 4, v(0.0, 40.0, 0.0)));
    assert!(papprox(size(&b).y, 40.0));
    assert!(rotate_brush(&mut b, 90.0, v(0.0, 0.0, 1.0), None));
    let s = size(&b);
    assert!(papprox(s.x, 40.0) && papprox(s.y, 64.0));
    assert!(fit_brush_to_bounds(&mut b, v(-10.0, -10.0, -10.0), v(10.0, 30.0, 50.0)));
    let (lo, hi) = convex(&b).bounds();
    assert!(vapprox(lo, v(-10.0, -10.0, -10.0), 1e-9) && vapprox(hi, v(10.0, 30.0, 50.0), 1e-9));
    // Rebuilding a curve from points sets its control points.
    let pts = patch::world_points(&b).unwrap();
    assert!(!rebuild_brush_from_points(&mut b, &pts[..8]));
    assert!(rebuild_brush_from_points(&mut b, &pts));
}

#[test]
fn surface_evaluation() {
    let g = bump(16.0);
    let rows = [[g.at(0, 0), g.at(0, 1), g.at(0, 2)], [g.at(1, 0), g.at(1, 1), g.at(1, 2)], [g.at(2, 0), g.at(2, 1), g.at(2, 2)]];
    // The centre of a 3x3 section: weights 1/4 1/2 1/4 each way -> 16/4.
    assert!(vapprox(patch::evaluate(&rows, 0.5, 0.5), v(0.0, 4.0, 0.0), 1e-12));
    let (r, c, pos) = patch::surface(&g, 4, 2);
    assert_eq!((r, c), (3, 5));
    assert!(vapprox(pos[0], g.at(0, 0), 1e-12) && vapprox(pos[r * c - 1], g.at(2, 2), 1e-12));
    assert!(vapprox(pos[c + 2], v(0.0, 4.0, 0.0), 1e-12));
    // Collision: curved both ways -> 4 x 4 panels; a wall straight down
    // its rows gets one panel that way.
    let b = curve(&g, DVec3::ZERO);
    let tris = patch::collision_triangles(&b);
    assert_eq!(tris.len(), 2 * 4 * 4);
    assert!(tris.iter().all(|(_, n)| papprox(n.length(), 1.0)));
    let mut wall = Vec::new();
    for r in 0..3 {
        for c in 0..3 {
            let x = c as f64 * 32.0 - 32.0;
            wall.push(v(x, r as f64 * 32.0, if c == 1 { 20.0 } else { 0.0 }));
        }
    }
    let w = curve(&Grid { width: 3, height: 3, points: wall }, DVec3::ZERO);
    assert_eq!(patch::collision_triangles(&w).len(), 2 * 4);
}

#[test]
fn flags_and_sanitise() {
    let mut b = curve(&bump(16.0), DVec3::ZERO);
    assert!(patch::collides(&b) && !patch::is_nonsolid_curve(&b));
    assert!(patch::set_solid(&mut b, false));
    assert!(!patch::set_solid(&mut b, false));
    assert!(patch::is_nonsolid_curve(&b));
    assert!(patch::set_subdivisions(&mut b, &[Value::Int(4), Value::Int(4)]));
    assert!(!patch::set_subdivisions(&mut b, &[Value::Int(4), Value::Int(4)]));
    assert!(patch::invert(&mut b));
    // A record without planes gets them; a bad id is replaced.
    let mut r = b.clone();
    r.remove("geometry");
    r.insert("id", "not-a-uuid".into());
    let mut n = 0;
    let problems = patch::sanitise(&mut r, &mut || {
        n += 1;
        "00000000-0000-4000-8000-000000000001".into()
    });
    assert_eq!(problems, vec!["curve id 'not-a-uuid' (not a UUID; a new one given)".to_string()]);
    assert!(brush_has_geometry(&r));
    assert!(patch::has_valid_id(&r));
    // Malformed: dropped, the brush kept.
    let mut m = b.clone();
    m.insert("patch", Value::Object(Map::new()));
    assert_eq!(patch::sanitise(&mut m, &mut || unreachable!()), vec!["malformed curve dropped (the brush is kept)".to_string()]);
    assert!(!m.contains_key("patch"));
    assert!(patch::is_uuid_text("{123E4567-E89B-12D3-A456-426614174000}"));
    assert!(!patch::is_uuid_text("123"));
}

/// A damaged block (sizes whose product runs over, or that are no curve's)
/// describes no surface, whoever asks.
#[test]
fn a_block_of_wild_sizes_is_no_curve() {
    for (w, h, n) in [(1 << 32, 1 << 32, 0), (i64::MAX, i64::MAX, 1), (1, 9, 9), (9, 1, 9), (1, 1, 1)] {
        let mut b = curve(&bump(16.0), DVec3::ZERO);
        let mut p = b.get("patch").unwrap().as_object().unwrap().clone();
        p.insert("width", Value::Int(w));
        p.insert("height", Value::Int(h));
        p.insert("points", Value::Array(vec![fl3(v(1.0, 2.0, 3.0)); n]));
        assert!(patch::surface_points(&p).is_none(), "{w} by {h}");
        b.insert("patch", Value::Object(p));
        assert!(patch::collision_triangles(&b).is_empty(), "{w} by {h}");
    }
}

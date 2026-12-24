//! Port of tests/brush_model/test_face_precedence.py and the geometry-level
//! parts of tests/brush_model/test_known_inconsistencies.py and
//! test_map_compatibility.py.

mod common;
use common::*;

use fio_geometry::faces::{self, FieldValue, Material, MaterialEdit, FIELDS};
use fio_geometry::*;
use fio_json::{Map, Value};
use fio_math::DVec3;

fn top_plane(b: &Map) -> Map {
    planes(b).into_iter().find(|p| p.get("face").and_then(Value::as_str) == Some("top")).unwrap()
}

fn values(field: &str) -> (Value, Value) {
    match field {
        "texture" => ("Dev/128.jpg".into(), "Dev/256.jpg".into()),
        "uv_scale" => (py::pval(0.25, 0.25), py::pval(2.0, 4.0)),
        "uv_shift" => (py::pval(0.5, 0.0), py::pval(0.1, 0.9)),
        "uv_angle" => (Value::Float(30.0), Value::Float(90.0)),
        _ => (Value::Bool(true), Value::Bool(true)),
    }
}

/// `_legacy(field, case)`: an angled brush whose 'top' face holds the field
/// as the case describes. Returns the brush and (tag value, plane value).
fn legacy(field: &str, case: &str) -> (Map, (Value, Value)) {
    let mut b = angled_brush("legacy", DVec3::ZERO, DVec3::splat(96.0), v(1.0, 1.0, 0.0));
    let (tag_v, mut plane_v) = values(field);
    if case == "equal" {
        plane_v = tag_v.clone();
    }
    {
        let ps = brush::planes_mut(&mut b).unwrap();
        let p = ps.iter_mut().find(|p| p.get("face").and_then(Value::as_str) == Some("top")).unwrap().as_object_mut().unwrap();
        for k in FIELDS {
            p.remove(k);
        }
        if matches!(case, "plane only" | "equal" | "differ") {
            p.insert(field, plane_v.clone());
        }
    }
    if matches!(case, "tag only" | "equal" | "differ") {
        let mut m = Map::new();
        m.insert("top", tag_v.clone());
        b.insert(faces::tag_dict(field), Value::Object(m));
    }
    invalidate_geometry_cache(&mut b);
    (b, (tag_v, plane_v))
}

/// EXPECTED: index of the kept value (0 per-tag, 1 plane), None for none.
fn expected(field: &str, case: &str) -> Option<usize> {
    match (field, case) {
        ("texture", "tag only") => None,
        (_, "plane only") => Some(1),
        ("texture", "differ") => Some(1),
        _ => Some(0),
    }
}

// test_the_rule_for_each_field_and_case
#[test]
fn the_rule_for_each_field_and_case() {
    for field in FIELDS {
        for case in ["tag only", "plane only", "equal", "differ"] {
            let (mut b, vals) = legacy(field, case);
            let want = expected(field, case).map(|i| if i == 0 { &vals.0 } else { &vals.1 });
            let want = want.and_then(|w| faces::field_value(field, Some(w)));
            let plane = top_plane(&b);
            assert_eq!(faces::legacy_record(&b, &plane).get(field), want, "{field} {case}");
            assert_eq!(faces::face_record(&b, "top").get(field), faces::plane_value(&plane, field));
            let res = faces::migrate_legacy(&mut b);
            assert_eq!(faces::face_record(&b, "top").get(field), want, "{field} {case}");
            let dict = b.get(faces::tag_dict(field)).and_then(Value::as_object);
            assert!(dict.map_or(true, |d| !d.contains_key("top")));
            assert_eq!(faces::plane_value(&top_plane(&b), field), want);
            if case == "differ" && field != "uv_natural" {
                let r = res.iter().find(|r| r.field == field).unwrap();
                assert_eq!(r.kept, if field == "texture" { "plane" } else { "tag" });
            }
            let c = local_convex(&b, &Solve).unwrap();
            let mats = faces::convex_materials(&c, false);
            let f = c.faces().find(|f| f.tag_str() == Some("top")).unwrap();
            assert_eq!(mats[f.index], faces::resolve(&faces::face_record(&b, "top"), false));
        }
    }
}

// test_a_stray_per_tag_value_is_never_read_at_run_time
#[test]
fn a_stray_per_tag_value_is_never_read() {
    let mut b = angled_brush("canonical", DVec3::ZERO, DVec3::splat(96.0), v(1.0, 1.0, 0.0));
    faces::set_face_material(&mut b, "top", &MaterialEdit::default().uv_scale(py::pval(2.0, 2.0)));
    let mut stray = Map::new();
    stray.insert("top", py::pval(9.0, 9.0));
    b.insert("uv_scale", Value::Object(stray));
    assert_eq!(faces::face_material(&b, "top").uv_scale, Some((2.0, 2.0)));
    assert_eq!(faces::drop_tag_copies(&mut b), 1);
    assert!(!b.contains_key("uv_scale"));
    assert_eq!(faces::face_material(&b, "top").uv_scale, Some((2.0, 2.0)));
}

// test_a_neither_home_face_takes_the_defaults
#[test]
fn a_neither_home_face_takes_the_defaults() {
    let (mut b, _) = legacy("uv_shift", "tag only");
    b.remove("uv_shift");
    assert_eq!(
        faces::face_material(&b, "top"),
        Material { texture: "default.png".into(), uv_scale: None, uv_shift: (0.0, 0.0), uv_angle: 0.0, natural: false }
    );
}

// test_the_showcase_case_honours_the_authored_scale
#[test]
fn the_showcase_case_honours_the_authored_scale() {
    let mut b = angled_brush("showcase", DVec3::ZERO, DVec3::splat(96.0), v(1.0, 1.0, 0.0));
    for p in brush::planes_mut(&mut b).unwrap() {
        p.as_object_mut().unwrap().remove("uv_scale");
    }
    let mut m = Map::new();
    m.insert("north", py::pval(0.25, 0.25));
    m.insert("east", Value::Array(vec![Value::Int(10), Value::Int(8)]));
    b.insert("uv_scale", Value::Object(m));
    faces::migrate_legacy(&mut b);
    assert_eq!(faces::face_material(&b, "north").uv_scale, Some((0.25, 0.25)));
    assert_eq!(faces::face_material(&b, "east").uv_scale, Some((10.0, 8.0)));
}

// test_an_autocaulk_texture_on_a_convex_face_is_not_drawn
#[test]
fn an_autocaulk_texture_is_not_drawn() {
    let (mut b, _) = legacy("texture", "differ");
    let mut m = Map::new();
    m.insert("top", "nodraw.jpg".into());
    b.insert("textures", Value::Object(m));
    faces::migrate_legacy(&mut b);
    assert_eq!(faces::face_material(&b, "top").texture, "Dev/256.jpg");
}

// test_a_cut_face_has_only_its_plane
#[test]
fn a_cut_face_has_only_its_plane() {
    let mut b = angled_brush("cut", DVec3::ZERO, DVec3::splat(96.0), v(0.3, 1.0, 0.2));
    let index = planes(&b).iter().position(|p| !p.contains_key("face")).unwrap();
    brush::planes_mut(&mut b).unwrap()[index].as_object_mut().unwrap().insert("uv_angle", Value::Float(20.0));
    let mut m = Map::new();
    m.insert(format!("#{index}"), Value::Float(75.0));
    b.insert("uv_angle", Value::Object(m));
    faces::migrate_legacy(&mut b);
    assert_eq!(faces::face_material(&b, &format!("#{index}")).uv_angle, 20.0);
}

// test_normalising_leaves_the_source_document_untouched / idempotent
#[test]
fn normalising_is_idempotent_and_skips_boxes() {
    let (mut b, _) = legacy("uv_shift", "differ");
    let document = b.clone();
    let mut loaded = document.clone();
    faces::migrate_legacy(&mut loaded);
    assert_ne!(loaded, document);
    faces::migrate_legacy(&mut b);
    let mut again = b.clone();
    assert!(faces::migrate_legacy(&mut again).is_empty());
    assert_eq!(again.get("geometry"), b.get("geometry"));
    let mut bx = box_brush("box", DVec3::ZERO, DVec3::splat(64.0));
    let before = bx.clone();
    assert!(faces::migrate_legacy(&mut bx).is_empty());
    assert_eq!(bx, before);
}

// test_orphan_per_tag_entries_are_kept
#[test]
fn orphan_per_tag_entries_are_kept() {
    let mut b = angled_brush("orphan", DVec3::ZERO, DVec3::splat(96.0), v(1.0, 1.0, 0.0));
    let mut m = Map::new();
    m.insert("top", py::pval(0.5, 0.5));
    m.insert("nowhere", py::pval(0.1, 0.1));
    b.insert("uv_shift", Value::Object(m));
    faces::migrate_legacy(&mut b);
    let d = b.get("uv_shift").unwrap().as_object().unwrap();
    assert!(!d.contains_key("top"));
    assert_eq!(d.get("nowhere"), Some(&py::pval(0.1, 0.1)));
}

// test_a_vertex_drag_keeps_every_field_of_every_face
#[test]
fn a_vertex_drag_keeps_every_field_of_every_face() {
    let mut b = angled_brush("drag", DVec3::ZERO, DVec3::splat(128.0), v(0.3, 1.0, 0.2));
    let cut = planes(&b).iter().position(|p| !p.contains_key("face")).unwrap();
    faces::set_face_material(&mut b, "top", &MaterialEdit::default().uv_shift(py::pval(0.25, 0.5)).uv_angle(30.0));
    faces::set_face_material(
        &mut b,
        &format!("#{cut}"),
        &MaterialEdit::default().uv_shift(py::pval(0.75, 0.0)).uv_angle(60.0).uv_natural(true),
    );
    let before: Vec<(String, Material)> = faces::face_keys(&b).into_iter().map(|k| (k.clone(), faces::face_material(&b, &k))).collect();
    let pts: Vec<DVec3> = brush_points(&b, &Solve).into_iter().map(|p| if p.y > 0.0 { p + v(0.0, 8.0, 0.0) } else { p }).collect();
    assert!(rebuild_brush_from_points(&mut b, &pts));
    let after: Vec<(String, Material)> = faces::face_keys(&b).into_iter().map(|k| (k.clone(), faces::face_material(&b, &k))).collect();
    let get = |l: &[(String, Material)], k: &str| l.iter().find(|(x, _)| x == k).unwrap().1.clone();
    assert_eq!(get(&after, "top"), get(&before, "top"));
    let cut_before = get(&before, &format!("#{cut}"));
    assert!(after.iter().any(|(k, m)| k.starts_with('#') && *m == cut_before));
}

fn legacy_natural() -> Map {
    let mut b = angled_brush("natural", DVec3::ZERO, DVec3::splat(96.0), v(1.0, 1.0, 0.0));
    let ps = brush::planes_mut(&mut b).unwrap();
    ps.iter_mut().find(|p| p.get("face").and_then(Value::as_str) == Some("top")).unwrap().as_object_mut().unwrap().insert("uv_natural", true.into());
    let mut m = Map::new();
    m.insert("top", true.into());
    b.insert("uv_natural", Value::Object(m));
    faces::migrate_legacy(&mut b);
    b
}

// test_natural_is_disabled_and_enabled_on_its_own
#[test]
fn natural_is_disabled_and_enabled_on_its_own() {
    let mut b = legacy_natural();
    let nat = |b: &Map, k: &str| faces::face_material(b, k).natural;
    assert!(nat(&b, "top") && !b.contains_key("uv_natural"));
    faces::set_face_material(&mut b, "top", &MaterialEdit::default().uv_natural(false));
    assert!(!nat(&b, "top"));
    faces::set_face_material(&mut b, "north", &MaterialEdit::default().uv_natural(true));
    assert!(nat(&b, "north") && !nat(&b, "top"));
    faces::set_face_material(&mut b, "top", &MaterialEdit::default().uv_natural(true));
    assert!(nat(&b, "top"));
    faces::set_face_material(&mut b, "top", &MaterialEdit::default().uv_scale(py::pval(2.0, 2.0)));
    assert!(nat(&b, "top"));
}

// test_a_disabled_natural_flag_stays_disabled
#[test]
fn a_disabled_natural_flag_stays_disabled() {
    let mut b = legacy_natural();
    let nat = |b: &Map| faces::face_material(b, "top").natural;
    faces::set_face_material(&mut b, "top", &MaterialEdit::default().uv_natural(false));
    let mut m = Map::new();
    m.insert("top", true.into());
    b.insert("uv_natural", Value::Object(m));
    assert!(!nat(&b));
    let pts: Vec<DVec3> = brush_points(&b, &Solve).into_iter().map(|p| v(p.x, p.y * 1.05, p.z)).collect();
    assert!(rebuild_brush_from_points(&mut b, &pts));
    assert!(!nat(&b));
    faces::drop_tag_copies(&mut b);
    drop_geometry(&mut b);
    assert!(!faces::box_material(&b, "top").natural);
    box_to_geometry(&mut b);
    assert!(!nat(&b));
    let mut saved = fio_json::parse(&fio_json::dumps_compact(&Value::Object(b.clone()))).unwrap().as_object().unwrap().clone();
    saved.retain(|k, _| !GEO_RUNTIME_KEYS.contains(&k));
    faces::drop_tag_copies(&mut saved);
    assert!(!nat(&saved));
}

// test_converting_a_box_to_convex_keeps_its_mapping /
// test_returning_a_convex_brush_to_a_box_keeps_its_mapping
#[test]
fn box_convex_round_trip_keeps_the_mapping() {
    let mut b = box_brush("b", DVec3::ZERO, DVec3::splat(64.0));
    faces::set_face_material(&mut b, "top", &MaterialEdit::default().uv_scale(py::pval(2.0, 3.0)).uv_angle(45.0).uv_shift(py::pval(0.1, 0.2)));
    faces::set_face_material(&mut b, "north", &MaterialEdit::default().uv_natural(true));
    let before: Vec<Material> = faces::FACE_TAGS.iter().map(|t| faces::face_material(&b, t)).collect();
    box_to_geometry(&mut b);
    for (t, m) in faces::FACE_TAGS.iter().zip(&before) {
        assert_eq!(&faces::face_material(&b, t), m, "{t}");
    }
    for k in faces::FIELDS {
        assert!(!b.contains_key(faces::tag_dict(k)), "{k} copies dropped");
    }
    drop_geometry(&mut b);
    for (t, m) in faces::FACE_TAGS.iter().zip(&before) {
        assert_eq!(&faces::face_material(&b, t), m, "{t}");
    }
}

// test_texture_tiling_applies_to_convex_faces_as_to_boxes
#[test]
fn texture_tiling_applies_to_convex_faces() {
    let mut b = default_angled("t");
    b.insert("texture_tiling", true.into());
    assert!(faces::face_material(&b, "top").natural);
    faces::set_face_material(&mut b, "top", &MaterialEdit::default().uv_scale(py::pval(2.0, 2.0)));
    assert!(!faces::face_material(&b, "top").natural);
}

#[test]
fn tool_textures_are_always_natural_and_kinds_read_every_face() {
    let mut b = box_brush("c", DVec3::ZERO, DVec3::splat(64.0));
    for t in faces::FACE_TAGS {
        faces::set_face_material(&mut b, t, &MaterialEdit::default().texture("tools/clip.jpg").uv_scale(py::pval(4.0, 4.0)));
    }
    let m = faces::face_material(&b, "top");
    assert!(m.natural && m.uv_scale.is_none());
    assert!(faces::is_clip(&b));
    assert_eq!(faces::solid_tool_kind(&b), Some("clip"));
    assert!(faces::is_tool_texture("Assets\\TOOLS\\Nodraw.PNG"));
    assert!(!faces::is_tool_texture("clipper.jpg"));
    box_to_geometry(&mut b);
    assert!(faces::is_clip(&b));
    assert!(faces::is_textured(&b));
    assert!(!faces::is_textured(&box_brush_with("u", DVec3::ZERO, DVec3::splat(8.0), &[("textures", Value::Object(Map::new()))])));
}

#[test]
fn field_values_follow_python_conversions() {
    assert_eq!(faces::field_value("uv_scale", Some(&Value::Str("12".into()))), Some(FieldValue::Pair(1.0, 2.0)));
    assert_eq!(faces::field_value("uv_scale", Some(&Value::Int(3))), None);
    assert_eq!(faces::field_value("uv_angle", Some(&Value::Str(" 15 ".into()))), Some(FieldValue::Angle(15.0)));
    assert_eq!(faces::field_value("uv_angle", Some(&Value::Float(f64::INFINITY))), None);
    assert_eq!(faces::field_value("texture", Some(&Value::Str(String::new()))), None);
    assert_eq!(faces::field_value("uv_natural", Some(&Value::Int(0))), None);
    assert_eq!(faces::field_value("uv_natural", Some(&Value::Str("x".into()))), Some(FieldValue::Natural));
}

// test_the_legacy_export_names_what_the_old_layout_cannot_express
#[test]
fn the_legacy_export_lays_out_tags_and_names_losses() {
    let mut b = default_angled("x");
    let cut = planes(&b).iter().position(|p| !p.contains_key("face")).unwrap();
    faces::set_face_material(&mut b, &format!("#{cut}"), &MaterialEdit::default().uv_natural(true));
    faces::set_face_material(&mut b, "top", &MaterialEdit::default().uv_scale(py::pval(2.0, 2.0)));
    let mut level = Map::new();
    level.insert("version", Value::Int(5));
    level.insert("brushes", Value::Array(vec![Value::Object(b.clone())]));
    level.insert("things", Value::Array(vec![]));
    let (out, lossy) = faces::export_legacy_level(&level);
    assert_eq!(out.get("version"), Some(&Value::Int(3)));
    assert_eq!(out.keys().cloned().collect::<Vec<_>>(), vec!["version", "things", "brushes"]);
    let rec = out.get("brushes").unwrap().as_array().unwrap()[0].as_object().unwrap();
    assert_eq!(rec.get("uv_scale").unwrap().get("top"), Some(&py::pval(2.0, 2.0)));
    assert_eq!(lossy.get("id-x"), Some(&Value::Array(vec![Value::Str(format!("#{cut}.uv_natural"))])));
    // World planes: the exported solid is the live world solid.
    let world = ConvexGeometry::from_planes(&planes(rec));
    let live = convex(&b);
    for (p, q) in sorted_rounded(world.verts(), 9).iter().zip(sorted_rounded(live.verts(), 9).iter()) {
        for k in 0..3 {
            assert!((p[k] - q[k]).abs() < 1e-9);
        }
    }
}

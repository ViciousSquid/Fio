//! The mover and door previews against Python's
//! (`diff/python/emit_preview_fixtures.py` -> `tests/diff/fixtures/previews`),
//! and the Rotate preview's course.

use fio_app::mapview::load_doc;
use fio_app::preview::{BrushPreview, ModelPreview};

#[test]
fn movers_and_doors_go_where_pythons_go() {
    let p = fio_diff::workspace_root().join("tests/diff/fixtures/previews/cases.json");
    let fx = fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap();
    for (name, case) in fx.as_object().unwrap().iter() {
        let w = load_doc(case.get("level").unwrap()).unwrap();
        let mut p = BrushPreview::start(&w, w.brushes.handle(0)).unwrap();
        let ended = case.get("ended").unwrap().as_i64();
        let mut want = case.get("steps").unwrap().as_array().unwrap().iter();
        for step in 1..=400 {
            if !p.step() {
                assert_eq!(ended, Some(step), "{name}");
                break;
            }
            if step % 7 == 0 {
                let want: Vec<f64> = want.next().unwrap().as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
                let r = p.place().unwrap();
                let ([x, y, z], [i, j, k]) = (r.centre, r.axis);
                let got = [step as f64, x, y, z, i, j, k, r.angle];
                for (g, w) in got.iter().zip(&want) {
                    assert!((g - w).abs() < 1e-9, "{name}, step {step}:\n{got:?}\n{want:?}");
                }
            }
            assert!(step < 400 || ended.is_none(), "{name}: Python's ended");
        }
    }
}

#[test]
fn a_turn_goes_there_holds_and_comes_back() {
    let doc = r#"{"model_path":"m.obj","rotate_enabled":true,"rotate_mode":"turn","rotate_axis":"y","rotate_speed":90.0,"rotate_angle":45.0}"#;
    let v = fio_json::parse(doc).unwrap();
    let props = v.as_object().unwrap();
    let world = load_doc(&fio_json::parse(r#"{"version":5,"brushes":[],"things":[{"type":"prop","pos":[0,0,0],"properties":{}}]}"#).unwrap()).unwrap();
    let h = world.things.handle(0);
    let mut p = ModelPreview::start(props, h, || panic!("a named axis needs no model")).unwrap();
    let mut course = Vec::new();
    for _ in 0..200 {
        p.advance(props, 0.016);
        course.push(p.turn().angle);
    }
    let most = course.iter().copied().fold(0.0, f64::max);
    assert!((most - 45.0).abs() < 1e-6, "{most}");
    // Held there, then back at rest where it was placed.
    assert!(course.iter().filter(|a| (**a - 45.0).abs() < 1e-9).count() >= 30);
    assert!(course[60..].iter().any(|a| a.abs() < 1e-6));
    // The mode edited: another motion.
    let mut other = props.clone();
    other.insert("rotate_mode", "swing".into());
    assert!(p.outdated(&other) && !p.outdated(props));
    // Physics turns it, not Rotate.
    other.insert("physics_enabled", true.into());
    assert!(ModelPreview::start(&other, h, || None).is_none());
}

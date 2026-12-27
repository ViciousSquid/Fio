//! The mover and door previews, and the Rotate preview's course.

use fio_app::mapview::load_doc;
use fio_app::preview::{BrushPreview, ModelPreview};
use fio_geometry::placement::Runtime;

/// A brush at 10, 20, 30 of 96 x 128 x 16, previewed for 400 steps; where it
/// was after each.
fn course(what: &str, things: &str) -> Vec<Runtime> {
    let doc = format!(r#"{{"version":5,"brushes":[{{"id":"b","name":"B","pos":[10,20,30],"size":[96,128,16],{what}}}],"things":[{things}]}}"#);
    let w = load_doc(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut p = BrushPreview::start(&w, w.brushes.handle(0)).unwrap();
    (0..400).map_while(|_| p.step().then(|| p.place().unwrap())).collect()
}

fn most(c: &[Runtime], of: impl Fn(&Runtime) -> f64) -> f64 {
    c.iter().map(of).fold(f64::NEG_INFINITY, f64::max)
}

#[test]
fn movers_and_doors_go_where_they_say() {
    // Turning: 130 degrees a second, in steps of 16 ms, where it is.
    let c = course(r#""is_mover":true,"rotate":true,"speed":130.0,"rot_axis":[1.0,1.0,0.0]"#, "");
    assert!((c[6].angle - 14.56).abs() < 1e-9 && c.iter().all(|r| r.centre == [10.0, 20.0, 30.0]));

    // Sliding: 50 units along its direction and back, again and again.
    let c = course(r#""is_mover":true,"speed":80.0,"distance":50.0,"direction":[1.0,0.0,2.0]"#, "");
    let far = |r: &Runtime| ((r.centre[0] - 10.0).powi(2) + (r.centre[2] - 30.0).powi(2)).sqrt();
    assert!(c.len() == 400 && c.iter().all(|r| (r.centre[2] - 30.0 - 2.0 * (r.centre[0] - 10.0)).abs() < 1e-9));
    assert!((most(&c, far) - 50.0).abs() < 0.1 && c[300..].iter().any(|r| far(r) < 1.0));

    // Along path nodes, and over at the last.
    let node = |name: &str, next: &str, x: f64, y: f64| {
        format!(r#"{{"type":"path_node","pos":[{x},{y},90],"properties":{{"name":"{name}","next_node":"{next}","speed":2.0}}}}"#)
    };
    let nodes = [node("n1", "n2", 10.0, 20.0), node("n2", "n3", 74.0, 20.0), node("n3", "", 74.0, 60.0)].join(",");
    let c = course(r#""is_mover":true,"speed":96.0,"path_target":"n1""#, &nodes);
    assert!(c.len() < 100, "{}", c.len());
    for at in [[10.0, 20.0, 90.0], [74.0, 20.0, 90.0], [74.0, 60.0, 90.0]] {
        // (A step is 3 units at most.)
        assert!(c.iter().any(|r| (0..3).all(|k| (r.centre[k] - at[k]).abs() < 3.1)), "{at:?}");
    }

    // A door slides its distance less its lip, west.
    let c = course(r#""is_door":true,"door_speed":100.0,"door_distance":96.0,"door_lip":8.0,"door_direction":"west""#, "");
    assert!((most(&c, |r| 10.0 - r.centre[0]) - 88.0).abs() < 1e-6);
    // A swinging one turns its angle about its edge, which stays.
    let c = course(r#""is_door":true,"door_mode":"swing","door_speed":100.0,"door_hinge":"max","door_swing_angle":75.0"#, "");
    assert!((most(&c, |r| r.angle.abs()) - 75.0).abs() < 0.1);
    let hinge = |r: &Runtime| (r.centre[0] - 58.0).hypot(r.centre[2] - c[0].centre[2]);
    assert!(c.iter().all(|r| hinge(r) < 97.0 && r.centre[1] == 20.0));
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

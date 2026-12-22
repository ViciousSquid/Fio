//! The handles, component modes and the 3D gizmo as gestures: what each
//! drag does, that it is one undo step, and that Esc puts all back.
//! The gizmo's numbers are Python's (`editor/transform_gizmo.py`).

use fio_editor::gizmo::{self, Camera, GizmoHandle, GizmoMode};
use fio_editor::{default_registry, Command, ComponentMode, Editor, Mods, Outcome, Tool, ViewKind};
use fio_entities::EntityContext;
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::ObjectRef;

fn editor(level: &str) -> Editor {
    let doc = fio_json::parse(level).unwrap();
    Editor::load_doc(&doc, default_registry(None), EntityContext::deterministic(), || "x".into()).unwrap()
}

fn boxes(at: &[[f64; 3]]) -> Editor {
    let b: Vec<String> = at
        .iter()
        .enumerate()
        .map(|(i, p)| format!(r#"{{"pos":[{},{},{}],"size":[128,128,128],"id":"b{i}"}}"#, p[0], p[1], p[2]))
        .collect();
    let mut ed = editor(&format!(r#"{{"brushes":[{}],"things":[]}}"#, b.join(",")));
    select_all(&mut ed);
    ed
}

fn select_all(ed: &mut Editor) {
    let all: Vec<_> = (0..ed.world.brushes.len())
        .map(|r| ObjectRef::Brush(ed.world.brushes.handle(r)))
        .chain((0..ed.world.things.len()).map(|r| ObjectRef::Thing(ed.world.things.handle(r))))
        .collect();
    ed.apply(&Command::Select(all));
}

fn v3(m: &Map, k: &str) -> [f64; 3] {
    let a = m.get(k).and_then(Value::as_array).unwrap();
    std::array::from_fn(|i| a[i].as_f64().unwrap())
}

fn near(a: [f64; 3], b: [f64; 3]) {
    assert!((0..3).all(|k| (a[k] - b[k]).abs() < 1e-5), "{a:?} vs {b:?}");
}

fn drag2(ed: &mut Editor, from: [f64; 2], to: [f64; 2]) -> Outcome {
    let mods = Mods::default();
    ed.apply(&Command::Press2d { view: ViewKind::Top, tool: Tool::Select, at: from, mods, zoom: 1.0 });
    ed.apply(&Command::Move2d { at: to });
    ed.apply(&Command::Release2d { mods, zoom: 1.0 })
}

/// A camera at (300, 260, 420) looking at the origin.
fn camera() -> Camera {
    let pos = DVec3::new(300.0, 260.0, 420.0);
    let forward = (-pos).normalize_or_zero();
    let right = forward.cross(DVec3::new(0.0, 1.0, 0.0)).normalize_or_zero();
    Camera { pos, right, up: right.cross(forward), forward, tan: (45f64).to_radians().tan(), size: [800.0, 600.0] }
}

fn gizmo_drag(ed: &mut Editor, from: [f64; 2], by: [f64; 2], ctrl: bool) {
    let camera = camera();
    ed.apply(&Command::Press3d { camera, at: from, mods: Mods::default() });
    assert!(ed.gizmo_drag().is_some(), "nothing taken at {from:?}");
    for i in 1..=5 {
        let at = [from[0] + by[0] * i as f64 / 5.0, from[1] + by[1] * i as f64 / 5.0];
        ed.apply(&Command::Drag3d { camera, at, ctrl });
    }
}

fn lay(ed: &Editor) -> gizmo::Layout {
    gizmo::layout(ed.gizmo_mode(), ed.gizmo_centre().unwrap(), &camera()).unwrap()
}

#[test]
fn the_gizmos_numbers_are_pythons() {
    let x = DVec3::new(1.0, 0.0, 0.0);
    near(gizmo::turn_model([0.0; 3], DVec3::new(0.0, 1.0, 0.0), 30.0), [0.0, 30.0, 0.0]);
    near(gizmo::turn_model([10.0, 20.0, 30.0], x, 45.0), [51.000927, 32.359475, 52.600465]);
    near(gizmo::turn_model([350.0, 95.0, -20.0], DVec3::new(0.0, 0.0, 1.0), -60.0), [49.711579, 97.627708, -13.296821]);
    near(gizmo::turn_model([0.0, 90.0, 0.0], x, 90.0), [0.0, 90.0, 90.0]);
    near(gizmo::local_scale_factors([0.0, 90.0, 0.0], [2.0, 1.0, 1.0]), [1.0, 1.0, 2.0]);
    near(gizmo::local_scale_factors([0.0, 45.0, 0.0], [2.0, 1.0, 1.0]), [2.0, 1.0, 1.0]);
    assert_eq!([190.0, -190.0, 180.0, -180.0, 540.0].map(gizmo::wrap_degrees), [-170.0, 170.0, 180.0, 180.0, 180.0]);
    assert_eq!([8.0, 24.0, -8.0, 7.9].map(|v| gizmo::snap(v, 16.0)), [0.0, 32.0, 0.0, 0.0]);
}

#[test]
fn an_arrow_moves_along_its_axis_on_the_grid_in_one_step() {
    let mut ed = boxes(&[[0.0, 0.0, 0.0]]);
    let tip = lay(&ed).axes[1].unwrap().tip;
    gizmo_drag(&mut ed, tip, [0.0, -60.0], false);
    ed.apply(&Command::Release3d);
    let p = v3(&ed.world.brushes.records[0], "pos");
    assert!(p[0] == 0.0 && p[2] == 0.0 && p[1] > 0.0 && p[1] % 16.0 == 0.0, "{p:?}");
    ed.apply(&Command::Undo);
    assert_eq!(v3(&ed.world.brushes.records[0], "pos"), [0.0; 3]);
    ed.apply(&Command::Redo);
    assert_eq!(v3(&ed.world.brushes.records[0], "pos"), p);
}

#[test]
fn esc_and_undo_put_a_turned_brush_back_exactly() {
    for back in [Command::CancelHeld, Command::Undo] {
        let mut ed = boxes(&[[0.0, 0.0, 0.0]]);
        let before = ed.world.brushes.records[0].clone();
        ed.apply(&Command::SetGizmoMode(GizmoMode::Rotate));
        let c = lay(&ed).centre_px;
        // The view ring is outside the others.
        gizmo_drag(&mut ed, [c[0] + 90.0, c[1]], [-20.0, 80.0], false);
        assert!(ed.gizmo_drag().unwrap().turned.abs() > 0.0);
        assert!(ed.world.brushes.records[0].contains_key("geometry"));
        ed.apply(&back);
        assert!(ed.held().is_none());
        let mut now = ed.world.brushes.records[0].clone();
        now.remove("_geo_epoch");
        assert_eq!(now, before);
        assert!(!ed.undo(), "a cancelled drag leaves no step");
    }
}

#[test]
fn scaling_a_box_keeps_it_a_box_on_the_grid() {
    let mut ed = boxes(&[[32.0, 0.0, 0.0]]);
    ed.apply(&Command::SetGizmoMode(GizmoMode::Scale));
    let l = lay(&ed);
    let tip = l.axes[0].unwrap().tip;
    let d = [tip[0] - l.centre_px[0], tip[1] - l.centre_px[1]];
    assert_eq!(gizmo::hit_test(&l, tip), Some(GizmoHandle::ScaleAxis(0)));
    gizmo_drag(&mut ed, tip, [d[0] * 0.8, d[1] * 0.8], false);
    ed.apply(&Command::Release3d);
    let r = &ed.world.brushes.records[0];
    let s = v3(r, "size");
    assert!(s[0] > 128.0 && s[0] % 16.0 == 0.0 && s[1] == 128.0 && s[2] == 128.0, "{s:?}");
    near(v3(r, "pos"), [32.0, 0.0, 0.0]);
    assert!(!r.contains_key("geometry"));
}

#[test]
fn a_press_away_from_the_gizmo_is_left_to_the_view_and_a_locked_object_stays() {
    let mut ed = boxes(&[[0.0, 0.0, 0.0]]);
    let c = lay(&ed).centre_px;
    assert!(!ed.takes_press_3d(&camera(), [c[0] + 250.0, c[1] + 200.0], false));
    assert!(ed.takes_press_3d(&camera(), c, false));
    let mut ed = editor(r#"{"brushes":[{"pos":[0,0,0],"size":[128,128,128],"id":"b","lock":true}],"things":[]}"#);
    select_all(&mut ed);
    assert!(!ed.press_gizmo(&camera(), c));
}

#[test]
fn a_group_resizes_by_its_handles_and_spins_after_a_second_click() {
    let mut ed = boxes(&[[0.0, 0.0, 0.0], [256.0, 0.0, 0.0]]);
    // Box -64..320 by -64..64: the right handle out by 384 doubles it.
    drag2(&mut ed, [320.0, 0.0], [704.0, 0.0]);
    let r = &ed.world.brushes.records;
    near(v3(&r[0], "pos"), [64.0, 0.0, 0.0]);
    near(v3(&r[1], "pos"), [576.0, 0.0, 0.0]);
    near(v3(&r[1], "size"), [256.0, 128.0, 128.0]);
    ed.apply(&Command::Undo);
    near(v3(&ed.world.brushes.records[1], "pos"), [256.0, 0.0, 0.0]);

    // A click on the group turns its handles to rotation.
    let said = drag2(&mut ed, [0.0, 0.0], [0.0, 0.0]);
    assert!(matches!(said, Outcome::Toast(Ok(s)) if s.contains("ROTATE")));
    drag2(&mut ed, [320.0, 64.0], [64.0, 192.0]);
    assert!(ed.world.brushes.records[0].contains_key("geometry"));
    ed.apply(&Command::Undo);
    assert!(!ed.world.brushes.records[0].contains_key("geometry"));
    let said = drag2(&mut ed, [0.0, 0.0], [0.0, 0.0]);
    assert!(matches!(said, Outcome::Toast(Ok(s)) if s.contains("SCALE")));
}

#[test]
fn carried_clones_follow_the_cursor_until_a_click_or_esc() {
    let mut ed = boxes(&[[0.0, 0.0, 0.0]]);
    let was = ed.selection.clone();
    ed.apply(&Command::CloneCarry { view: Some(ViewKind::Top) });
    assert_eq!(ed.world.brushes.len(), 2);
    ed.apply(&Command::CancelHeld);
    assert_eq!((ed.world.brushes.len(), ed.undo()), (1, false));
    assert!(ed.selection.iter().eq(was.iter()));

    ed.apply(&Command::CloneCarry { view: Some(ViewKind::Top) });
    ed.apply(&Command::Hover2d { view: ViewKind::Top, at: [0.0, 0.0], zoom: 1.0 });
    ed.apply(&Command::Hover2d { view: ViewKind::Top, at: [320.0, 160.0], zoom: 1.0 });
    drag2(&mut ed, [320.0, 160.0], [320.0, 160.0]);
    assert!(ed.held().is_none());
    let p = v3(&ed.world.brushes.records[1], "pos");
    assert!(p[0] >= 256.0 && p[2] >= 128.0, "{p:?}");
    ed.apply(&Command::Undo);
    assert_eq!(ed.world.brushes.len(), 1, "one step");
}

#[test]
fn components_drag_in_the_3d_view_and_a_command_settles_the_drag() {
    let mut ed = boxes(&[[0.0, 0.0, 0.0]]);
    ed.apply(&Command::SetComponentMode(ComponentMode::Vertex));
    let camera = camera();
    let corner = camera.project(DVec3::new(64.0, 64.0, 64.0)).unwrap();
    ed.apply(&Command::Press3d { camera, at: corner, mods: Mods::default() });
    assert!(ed.held().is_some());
    ed.apply(&Command::Drag3d { camera, at: [corner[0], corner[1] - 40.0], ctrl: false });
    // Another edit while the button is down ends the drag as its own step.
    ed.apply(&Command::Delete);
    assert!(ed.held().is_none());
    ed.apply(&Command::Undo);
    let up = v3(&ed.world.brushes.records[0], "size");
    assert!(up[1] > 128.0, "{up:?}");
    ed.apply(&Command::Undo);
    assert_eq!(v3(&ed.world.brushes.records[0], "size"), [128.0; 3]);
}

#[test]
fn the_wheel_over_a_light_is_one_step_a_run() {
    let mut ed = editor(r#"{"brushes":[],"things":[]}"#);
    ed.place_entity("Light", ViewKind::Top, [0.0, 0.0]).unwrap();
    let get = |ed: &Editor, k: &str| ed.world.things.props[0].get(k).and_then(Value::as_f64).unwrap();
    let (r, i) = (get(&ed, "radius"), get(&ed, "intensity"));
    for _ in 0..3 {
        ed.apply(&Command::LightWheel { up: true, intensity: false });
    }
    assert_eq!(get(&ed, "radius"), r + 96.0);
    ed.apply(&Command::LightWheel { up: false, intensity: true });
    assert!((get(&ed, "intensity") - (i - 0.1).max(0.1)).abs() < 1e-9);
    ed.apply(&Command::Undo);
    assert_eq!((get(&ed, "radius"), get(&ed, "intensity")), (r + 96.0, i));
    ed.apply(&Command::Undo);
    assert_eq!(get(&ed, "radius"), r);
}

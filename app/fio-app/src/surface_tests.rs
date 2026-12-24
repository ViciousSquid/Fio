//! The Surface Inspector and the Decal tool on a window-less app: what they
//! change, and that each run of changes is one undo step.

use super::surface_inspector_ui::{Do, Run, Target};
use super::*;
use fio_editor::decal_edit as de;
use fio_editor::face_texture::{get_transform, Set};
use fio_math::DVec3;
use fio_world::Handle;

const MAP: &str = r#"{
  "brushes": [
    {"id": "b-floor", "name": "floor", "pos": [0, -16, 0], "size": [512, 32, 512], "color": [0.2, 0.4, 0.6]},
    {"id": "b-door", "name": "door", "pos": [0, 64, -200], "size": [256, 128, 16], "is_door": true, "color": [0.1, 0.2, 0.3]}
  ],
  "things": [
    {"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "t-lamp"}}
  ]
}"#;

fn app() -> App {
    let root = fio_sim::assets::default_project_root();
    let ed = Editor::load_doc(
        &fio_json::parse(MAP).unwrap(),
        fio_editor::default_registry(Some(&root)),
        fio_entities::EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("fio-surface-{n}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    crate::headless_app(ed, dir)
}

fn level(a: &App) -> String {
    fio_json::dumps_compact(&a.ed.level_data())
}

fn brush(a: &App, id: &str) -> Handle {
    match a.ed.world.lookup_id(id) {
        Some(ObjectRef::Brush(h)) => h,
        _ => panic!("no brush {id}"),
    }
}

fn face(a: &App, t: &Target) -> fio_editor::face_texture::Transform {
    get_transform(a.face_record_of(t).unwrap(), &t.face, None)
}

fn shift(v: (f64, f64)) -> Do {
    Do::Set(
        Set {
            shift: Some(v),
            ..Default::default()
        },
        "Texture shift",
    )
}

fn undo(a: &mut App) {
    a.edit_now(Command::Undo);
}

#[test]
fn the_inspector_takes_the_selected_brush_and_a_run_of_edits_is_one_step() {
    let mut a = app();
    a.toggle_surface_inspector();
    assert!(
        a.ui.surface.open && a.selected_face().is_none(),
        "opens on nothing"
    );
    a.toggle_surface_inspector();
    let floor = brush(&a, "b-floor");
    a.edit_now(Command::Select(vec![ObjectRef::Brush(floor)]));
    a.toggle_surface_inspector();
    let t = a.selected_face().expect("the first face");
    assert_eq!(t.brush, floor);
    let before = level(&a);
    for k in 1..=5 {
        a.surface_do(shift((k as f64 * 0.125, 0.0)));
    }
    assert_eq!(face(&a, &t).shift, (0.625, 0.0));
    // The other faces are as they were.
    let keys = fio_geometry::faces::face_keys(a.face_record_of(&t).unwrap());
    for key in keys.iter().filter(|k| **k != t.face) {
        let other = Target {
            face: key.clone(),
            ..t.clone()
        };
        assert_eq!(face(&a, &other).shift, (0.0, 0.0), "{key}");
    }
    undo(&mut a);
    assert_eq!(level(&a), before, "five edits, one step");
    assert_eq!(a.selected_face(), Some(t), "still on its face");
}

#[test]
fn whole_brush_fit_turns_and_paste() {
    let mut a = app();
    let (floor, door) = (brush(&a, "b-floor"), brush(&a, "b-door"));
    a.show_surface_inspector(floor, "top");
    a.ui.surface.whole = true;
    a.ui.surface.fit = (4.0, 2.0);
    a.fit_textures();
    assert_eq!(a.ui.status, "Fit: 6 faces");
    a.ui.surface.whole = false;
    a.rotate_textures(1.0);
    assert_eq!(a.ui.status, "top: texture 90°");
    let top = a.selected_face().unwrap();
    let t = face(&a, &top);
    assert_eq!((t.scale, t.angle), ((4.0, 2.0), 90.0));
    a.surface_do(Do::Copy);
    // Another brush's face takes it.
    a.show_surface_inspector(door, "north");
    a.surface_do(Do::Paste);
    let on = face(&a, &a.selected_face().unwrap());
    assert_eq!((on.scale, on.angle), ((4.0, 2.0), 90.0));
    // No face: every face of the selected brushes.
    a.toggle_surface_inspector();
    a.edit_now(Command::Select(Vec::new()));
    a.fit_textures();
    assert_eq!(a.ui.status, "Fit: select a brush or pick a face first");
    a.edit_now(Command::Select(vec![
        ObjectRef::Brush(floor),
        ObjectRef::Brush(door),
    ]));
    a.fit_textures();
    assert_eq!(a.ui.status, "Fit: all faces of 2 brushes");
    assert_eq!(face(&a, &top).angle, 0.0);
}

#[test]
fn a_texture_on_one_face_leaves_the_brush_what_it_is() {
    let mut a = app();
    let door = brush(&a, "b-door");
    a.apply_texture_to_face(door, "north", Some("assets/textures/concrete01.png".into()));
    a.sim_home();
    assert_eq!(a.ui.status, "Applied to north");
    let r = a.ed.world.brushes.row(door).unwrap();
    let rec = &a.ed.world.brushes.records[r];
    assert_eq!(rec.get("is_door"), Some(&Value::Bool(true)));
    assert!(rec.get("color").is_some());
}

/// Straight down onto the floor at (x, z).
fn down(x: f64, z: f64) -> (DVec3, DVec3) {
    (DVec3::new(x, 50.0, z), DVec3::new(0.0, -1.0, 0.0))
}

fn decals(a: &App) -> Vec<(DVec3, fio_json::Map)> {
    let t = &a.ed.world.things;
    let rows = (0..t.len()).filter(|&r| &*t.kind[r] == de::KIND);
    rows.map(|r| (t.pos[r], t.props[r].clone())).collect()
}

#[test]
fn a_decal_is_placed_dragged_nudged_and_sized() {
    let mut a = app();
    a.ui.decal.active = true;
    let (o, d) = down(10.0, 20.0);
    a.press_decal(o, d, false);
    assert_eq!(
        a.ui.status,
        "Select an image from textures/decals in the Asset Browser first"
    );
    let up = DVec3::new(0.0, 1.0, 0.0);
    a.place_decal(DVec3::new(10.0, 0.0, 20.0), up, "scorch_01.png");
    assert_eq!(a.ui.status, "Placed scorch_01.png");
    let placed = level(&a);
    let one = decals(&a);
    assert_eq!(one.len(), 1);
    assert_eq!(
        (one[0].0, de::number(&one[0].1, "pitch", 0.0)),
        (DVec3::new(10.0, 0.0, 20.0), -90.0)
    );
    // Pressed while selected, dragged across the floor and up the door: it
    // turns to face it. One step.
    a.press_decal(o, d, false);
    for x in [12.0, 40.0, 80.0] {
        let (o, d) = down(x, 20.0);
        a.drag_decals(o, d);
    }
    assert_eq!(decals(&a)[0].0, DVec3::new(80.0, 0.0, 20.0));
    a.drag_decals(DVec3::new(30.0, 60.0, 0.0), DVec3::new(0.0, 0.0, -1.0));
    a.release_decals();
    let (at, props) = decals(&a).remove(0);
    assert!(
        (at - DVec3::new(30.0, 60.0, -192.0)).length() < 1e-9,
        "{at:?}"
    );
    assert_eq!(de::number(&props, "yaw", 0.0), 90.0);
    undo(&mut a);
    assert_eq!(level(&a), placed, "the drag was one step");
    // Shift-click: out of the selection, then in again.
    a.edit_now(Command::Select(vec![last(&a)]));
    a.press_decal(o, d, true);
    a.release_decals();
    assert!(a.ed.selection.is_empty());
    a.press_decal(o, d, true);
    a.release_decals();
    assert_eq!(a.ed.selection.len(), 1);
    // The panel: the shape kept, one step.
    a.set_decal(0, 256.0);
    a.set_decal(0, 64.0);
    let props = decals(&a).remove(0).1;
    assert_eq!(
        ["width", "height"].map(|k| de::number(&props, k, 0.0)),
        [64.0, 64.0]
    );
    undo(&mut a);
    assert_eq!(level(&a), placed);
    // An edge dragged in the Top view, snapped to the grid.
    a.edit_now(Command::Select(vec![last(&a)]));
    let grid = a.ed.grid.size as f64;
    assert!(
        !a.begin_decal_resize(0, [10.0, 20.0], 1.0),
        "the middle is no handle"
    );
    let edge = [10.0 + 64.0, 20.0];
    assert!(a.begin_decal_resize(0, edge, 1.0));
    for x in [80.0, 90.0, 140.0] {
        assert!(a.decal_resize(0, Some([x, 20.0]), true));
    }
    assert!(a.decal_resize(0, None, false));
    assert!(!a.decal_resize(0, None, false), "let go");
    let (at, props) = decals(&a).remove(0);
    let (w, h) = (
        de::number(&props, "width", 0.0),
        de::number(&props, "height", 0.0),
    );
    let right = at.x + w / 2.0;
    assert_eq!((right / grid).fract(), 0.0, "{right} on the grid");
    assert_eq!(at.x - w / 2.0, 10.0 - 64.0, "the other edge stays");
    assert_eq!(w, h);
    undo(&mut a);
    assert_eq!(level(&a), placed);
}

fn last(a: &App) -> ObjectRef {
    let t = &a.ed.world.things;
    ObjectRef::Thing(t.handle(t.len() - 1))
}

#[test]
fn runs_end_when_idle() {
    let mut r = Run::default();
    let idle = std::time::Duration::from_secs(60);
    let first = r.now(idle);
    assert_eq!(r.now(idle), first);
    r.close();
    assert_ne!(r.now(idle), first);
}

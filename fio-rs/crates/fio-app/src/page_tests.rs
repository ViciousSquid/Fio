//! What the property page and the settings do to the map, in a window-less
//! app: a preview changes nothing, "Light volume" is one undo step, a click
//! in the 3D view follows its settings.

use crate::console_tests::{app, level, props, run, thing, undo};
use fio_app::forms::Preview;
use fio_editor::Command;
use fio_json::Value;
use fio_math::DVec3;
use fio_world::ObjectRef;

fn brush(o: ObjectRef) -> fio_world::Handle {
    match o {
        ObjectRef::Brush(h) => h,
        ObjectRef::Thing(_) => panic!("a brush"),
    }
}

#[test]
fn a_preview_changes_neither_the_map_nor_the_undo_history() {
    let mut a = app("preview");
    let door = thing(&a, "door1");
    a.edit_now(Command::Select(vec![door]));
    let (before, undo_was) = (level(&a), a.ed.history.top_serial());
    a.toggle_preview(door, Preview::Door);
    assert!(a.ui.previews.of(door));
    for _ in 0..20 {
        a.preview_frame();
    }
    assert!(a.ui.previews.brush().is_some(), "it is drawn moved");
    assert_eq!((level(&a), a.ed.history.top_serial(), a.ed.is_modified()), (before.clone(), undo_was, false));
    // The selection gone, it stops, back where it is authored.
    a.edit_now(Command::Select(Vec::new()));
    a.preview_frame();
    assert!(!a.ui.previews.of(door) && a.ui.previews.brush().is_none());
    assert_eq!(level(&a), before);
}

#[test]
fn a_brush_becomes_a_light_volume_in_one_step() {
    let mut a = app("lightvolume");
    let before = level(&a);
    let wall = brush(thing(&a, "wall"));
    a.edit_now(Command::SetBrushField { brush: wall, key: "lock".into(), value: Value::Bool(true) });
    let locked = level(&a);
    a.light_volume_from_brush(wall);
    assert_eq!(level(&a), locked, "a locked brush is left alone");
    undo(&mut a);
    a.light_volume_from_brush(wall);
    let o = *a.ed.selection.iter().next().expect("it is selected");
    let ObjectRef::Thing(h) = o else { panic!("an entity") };
    let r = a.ed.world.things.row(h).unwrap();
    assert_eq!(&*a.ed.world.things.kind[r], "lightvolume");
    assert_eq!(a.ed.world.things.pos[r], DVec3::ZERO);
    assert_eq!(a.ed.world.things.props[r].get("volume_size"), Some(&fio_app::forms::floats([64.0; 3])));
    assert!(a.ed.world.brushes.row(wall).is_none());
    undo(&mut a);
    assert_eq!(level(&a), before);
}

#[test]
fn shift_alt_click_steps_through_what_is_behind() {
    let mut a = app("cycle");
    // Along x at y 0: the wall, the door, the trigger, whose box the ray
    // enters; from inside the wall, it comes last.
    let names = |a: &crate::App| {
        a.ed.selection.iter().map(|o| a.record_of(*o).unwrap().get("name").and_then(Value::as_str).unwrap().to_string()).collect::<Vec<_>>()
    };
    let mut step = |origin: [f64; 3]| {
        let camera = fio_editor::gizmo::Camera { pos: DVec3::from_array(origin), right: DVec3::Z, up: DVec3::Y, forward: DVec3::X, tan: 0.7, size: [800.0, 600.0] };
        a.edit_now(Command::Pick3d { camera, at: [400.0, 300.0], cycle: true });
        names(&a).join(" ")
    };
    let far = [-500.0, 0.0, 0.0];
    assert_eq!([step(far), step(far), step(far), step(far)], ["wall", "door1", "pad", "wall"]);
    let within = [0.0, 0.0, 0.0];
    assert_eq!([step(within), step(within), step(within)], ["door1", "pad", "wall"]);
}

#[test]
fn phys_mode_saves_the_setting_for_the_next_play() {
    let mut a = app("physmode");
    assert_eq!(run(&mut a, "phys_mode"), ["[Info] Physics: Soma (phys_mode off | soma)"]);
    assert_eq!(run(&mut a, "phys_mode Off"), ["[Info] Physics: Off (from the next Play)"]);
    let text = a.ui.settings.read_text();
    let ini = |k: &str| fio_app::settings::get_ini(&text, "Settings", k);
    assert_eq!((ini("physics_mode").as_deref(), ini("physics").as_deref()), (Some("off"), Some("False")));
    a.toggle_play();
    assert!(a.playing() && a.ed.world.physics_off);
    a.toggle_play();
    assert_eq!(run(&mut a, "phys_mode bogus"), ["[Warning] No physics setting 'bogus': off or soma"]);
    assert_eq!(run(&mut a, "phys_mode soma"), ["[Info] Physics: Soma (from the next Play)"]);
}

#[test]
fn what_play_changed_stays_when_the_world_is_not_restored() {
    for restore in [true, false] {
        let mut a = app(if restore { "restore" } else { "keep" });
        a.ui.settings.prefs.restore_world = restore;
        a.toggle_play();
        run(&mut a, "set lamp intensity 9");
        let now = |a: &crate::App| fio_entities::pyval::py_str(props(a, "lamp").get("intensity").unwrap());
        assert_eq!(now(&a), "9.0", "a number stays one");
        a.toggle_play();
        assert_eq!(now(&a), if restore { "1.0" } else { "9.0" });
    }
}

#[test]
fn a_moved_play_key_leaves_play() {
    use winit::keyboard::KeyCode;
    let mut a = app("playkey");
    a.ui.settings.prefs.keys.play_mode = "F8".into();
    a.toggle_play();
    assert!(!a.play_setting_key(KeyCode::F5) && a.playing());
    assert!(a.play_setting_key(KeyCode::F8) && !a.playing());
}

#[test]
fn a_map_kept_minified_is_saved_minified() {
    let mut a = app("minified");
    let path = a.root.join("m.json");
    let lines = |p: &std::path::Path| std::fs::read_to_string(p).unwrap().trim().lines().count();
    a.edit_now(Command::SaveAs(path.clone()));
    assert!(lines(&path) > 1);
    a.ed.minified = true;
    a.edit_now(Command::SaveAs(path.clone()));
    assert_eq!(lines(&path), 1);
    let ed = fio_editor::Editor::open(&path, fio_editor::default_registry(None), fio_entities::EntityContext::deterministic()).unwrap();
    assert!(ed.minified, "and opened as such");
}

#[test]
fn settings_are_in_force_as_soon_as_ok_is_pressed() {
    let mut a = app("settings-ok");
    let mut form = fio_app::settings::Form::load(&a.ui.settings.read_text());
    form.set("Display", "font_size", "16".into());
    form.set("Display", "always_show_sysmon", "True".into());
    form.set("Controls", "invert_mouse", "True".into());
    form.set("Controls", "p2_turn_sensitivity", "90".into());
    assert!(!a.sysmon.on);
    a.accept_settings(&form);
    let body = |a: &crate::App| a.egui_ctx.global_style().text_styles[&egui::TextStyle::Body].size;
    assert_eq!(body(&a), 16.0 * 96.0 / 72.0);
    assert!(a.sysmon.on && a.ui.settings.invert_mouse);
    assert_eq!(a.split.turn, std::f64::consts::FRAC_PI_2);
    // Closed with F3, it stays closed: that setting did not change.
    a.toggle_sysmon();
    form.set("Display", "font_size", "9".into());
    a.accept_settings(&form);
    assert_eq!(body(&a), 12.0);
    assert!(!a.sysmon.on);
}

#[test]
fn every_2d_view_has_a_grid_however_far_out() {
    use fio_editor::ViewKind;
    let a = app("grid2d");
    let mut v = fio_app::view2d::View2D::new(ViewKind::Top);
    let grid = |zoom: f64, v: &mut fio_app::view2d::View2D| {
        v.zoom = zoom;
        a.view2d_uniform(ViewKind::Top, v, 1.0).grid as f64
    };
    let size = a.ed.grid.size as f64;
    assert_eq!(grid(4.0 / size, &mut v), size);
    assert_eq!(grid(3.9 / size, &mut v), size * 2.0);
    assert_eq!(grid(0.6 / size, &mut v), size * 8.0);
}

#[test]
fn the_magnet_and_ctrl_g_snap_what_is_selected() {
    let mut a = app("magnet");
    let size = a.ed.grid.size as f64;
    let all: Vec<ObjectRef> = (0..a.ed.world.brushes.len()).map(|r| ObjectRef::Brush(a.ed.world.brushes.handle(r))).collect();
    let things: Vec<ObjectRef> = (0..a.ed.world.things.len()).map(|r| ObjectRef::Thing(a.ed.world.things.handle(r))).collect();
    a.edit_now(Command::Select([all, things.clone()].concat()));
    assert!(!a.ed.off_grid().is_empty());
    a.magnet();
    a.sim_home();
    assert!(a.ed.grid.snap && a.ed.off_grid().is_empty());
    assert!(!things.is_empty() && a.ed.world.things.pos.iter().all(|p| p.to_array().iter().all(|v| v % size == 0.0)));
    // On the grid already: Ctrl+G leaves it so, the magnet is a switch.
    a.snap_to_grid();
    a.sim_home();
    assert!(a.ed.grid.snap);
    a.magnet();
    a.sim_home();
    assert!(!a.ed.grid.snap);
    a.edit_now(Command::Select(Vec::new()));
    a.snap_to_grid();
    a.sim_home();
    assert!(!a.ed.grid.snap, "nothing to snap");
    a.magnet();
    a.sim_home();
    assert!(a.ed.grid.snap);
}

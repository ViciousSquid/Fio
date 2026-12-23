//! The whole window, drawn on a window-less app: its keys, what the views
//! pick and show, and its title.

use crate::{headless_app, App};
use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Rect};
use fio_app::view_aids::FACE_LIFT;
use fio_editor::{Command, Editor};
use fio_world::ObjectRef;

const MAP: &str = r#"{"version": 5, "brushes": [
  {"id": "near", "name": "near", "pos": [0, 0, 200], "size": [64, 64, 64]},
  {"id": "far", "name": "far", "pos": [0, 0, 600], "size": [64, 64, 64]}], "things": []}"#;

struct Window {
    app: App,
    ctx: egui::Context,
    time: f64,
}

impl Window {
    fn new(tag: &str) -> Window {
        let dir = std::env::temp_dir().join(format!("fio-main-window-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        std::fs::write(dir.join("maps/two.json"), MAP).unwrap();
        std::fs::write(dir.join("settings.ini"), "[Controls]\nrestore_layout = Ctrl+Alt+L\n").unwrap();
        let root = fio_sim::assets::default_project_root();
        let ed = Editor::open(&dir.join("maps/two.json"), fio_editor::default_registry(Some(&root)), fio_entities::EntityContext::deterministic()).unwrap();
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &root, 9.0);
        let mut w = Window { app: headless_app(ed, dir), ctx, time: 0.0 };
        w.frame(vec![]);
        w.frame(vec![]);
        w
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.02;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0));
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
        self.app.sync_scene();
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw_ui(ui)).textures_delta.clear();
        self.app.sim_home();
    }

    fn key(&mut self, key: Key, modifiers: Modifiers, repeat: bool) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat, modifiers }]);
        if !repeat {
            self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat, modifiers }]);
        }
    }

    fn brush(&self, i: usize) -> fio_world::Handle {
        self.app.ed.world.brushes.handle(i)
    }

    fn x(&self) -> f64 {
        self.app.ed.world.brushes.records[0].get("pos").unwrap().as_array().unwrap()[0].as_f64().unwrap()
    }
}

/// `_begin_nudge_burst`: a held arrow is one undo step; it works in the 2D
/// view in front, wherever the pointer is.
#[test]
fn a_held_arrow_is_one_undo_step_with_the_pointer_anywhere() {
    let mut w = Window::new("nudge");
    w.app.edit(Command::Select(vec![ObjectRef::Brush(w.brush(0))]));
    w.frame(vec![]);
    assert!(w.app.ui.title.is_empty() && w.app.window_title() == "Fio - two.json", "{}", w.app.window_title());
    for i in 0..5 {
        w.key(Key::ArrowRight, Modifiers::NONE, i > 0);
    }
    let there = w.x();
    assert!(there > 0.0, "nudged");
    assert_eq!(w.app.window_title(), "Fio - two.json *");
    w.app.edit(Command::Undo);
    w.frame(vec![]);
    assert_eq!(w.x(), 0.0, "all five at once");
}

/// `_has_user_binding`: F is Face Mode's, until the user binds it.
#[test]
fn a_users_key_wins_over_the_editors_own() {
    let mut w = Window::new("bound");
    w.key(Key::F, Modifiers::NONE, false);
    assert!(w.app.ui.assets.face_mode);
    w.key(Key::F, Modifiers::NONE, false);
    assert!(!w.app.ui.assets.face_mode);
    w.app.set_binding("F".into(), "r_waterquality cheap".into());
    w.key(Key::F, Modifiers::NONE, false);
    assert!(!w.app.ui.assets.face_mode, "the editor's own");
    assert!(w.app.scene.water_cheap, "the user's");
}

/// A face is looked for only among what the filters show, and the one held
/// up is the scene's, whose depth hides it.
#[test]
fn a_filtered_brush_gives_no_face_and_the_scene_draws_the_one_shown() {
    let mut w = Window::new("faces");
    w.app.cam.pos = [0.0, 0.0, -100.0];
    (w.app.cam.yaw, w.app.cam.pitch) = (0.0, 0.0);
    let (o, d) = (fio_math::DVec3::new(0.0, 0.0, -100.0), fio_math::DVec3::new(0.0, 0.0, 1.0));
    let hit = w.app.face_along(o, d).unwrap();
    assert_eq!(hit, (w.brush(0), "south".into()));
    w.app.show_surface_inspector(hit.0, &hit.1);
    w.frame(vec![]);
    w.frame(vec![]);
    let aids = &w.app.scene.aids;
    assert_eq!((aids.faces.len(), aids.faces[0].corners.len(), aids.faces[0].edge.len()), (1, 6, 4));
    assert!(aids.faces[0].corners.iter().all(|p| p[2] == 168.0));
    assert_eq!(aids.hidden.iter().filter(|l| l.lift == FACE_LIFT).count(), 4, "its outline, hidden like the rest");
    w.app.ed.view_hidden.insert(ObjectRef::Brush(w.brush(0)));
    assert_eq!(w.app.face_along(o, d), Some((w.brush(1), "south".into())), "what is behind the hidden one");
}

/// `_focus_properties_tab`: a new selection in a 2D view shows its page.
#[test]
fn selecting_in_a_2d_view_brings_the_properties_up() {
    let mut w = Window::new("tab");
    assert!(w.app.ui.console_tab, "the console at first");
    let button = |at, pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    // Where the near brush is in the view in front (Top).
    let inside = (0..100).map(|i| pos2(1590.0 - 40.0 * (i % 10) as f32, 990.0 - 90.0 * (i / 10) as f32)).find(|&p| {
        w.app.ui.pointer_world = None;
        w.frame(vec![Event::PointerMoved(p)]);
        w.app.ui.pointer_world.is_some()
    });
    let (p, (kind, world)) = (inside.expect("a 2D view"), w.app.ui.pointer_world.unwrap());
    assert_eq!(kind, fio_editor::grid::ViewKind::Top);
    let v = w.app.ui.views[0];
    let (a, b) = (v.to_screen([0.0; 2], world), v.to_screen([0.0; 2], [0.0, 200.0]));
    let at = p + vec2((b[0] - a[0]) as f32, (b[1] - a[1]) as f32);
    w.frame(vec![Event::PointerMoved(at)]);
    w.frame(vec![button(at, true)]);
    w.frame(vec![button(at, false)]);
    w.frame(vec![]);
    assert_eq!(w.app.ed.selection, [ObjectRef::Brush(w.brush(0))]);
    assert!(!w.app.ui.console_tab);
    // Another press on it leaves the tab the user chose.
    w.app.ui.console_tab = true;
    w.frame(vec![button(at, true)]);
    w.frame(vec![button(at, false)]);
    w.frame(vec![]);
    w.frame(vec![]);
    assert!(w.app.ui.console_tab);
}

/// `update_shortcuts`, and Help > Keys shows the key as moved.
#[test]
fn the_layout_keys_are_the_settings_own() {
    let w = Window::new("keys");
    let rows = crate::ui::menus::key_rows(&w.app.ui.settings.prefs);
    let key = |what: &str| rows.iter().find(|r| r.2 == what).map(|r| r.1.as_str());
    assert_eq!((key("Restore Layout"), key("Save Layout")), (Some("Ctrl+Alt+L"), Some("Ctrl+Shift+S")));
}

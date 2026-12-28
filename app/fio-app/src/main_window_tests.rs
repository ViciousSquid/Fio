//! The whole window, drawn on a window-less app: its keys, what the views
//! pick and show, and its title.

use crate::{headless_app, App};
use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Rect};
use fio_app::view_aids::FACE_LIFT;
use fio_editor::{Command, Editor};
use fio_world::ObjectRef;

const MAP: &str = r#"{"version": 5, "brushes": [
  {"id": "near", "name": "near", "pos": [0, 0, 200], "size": [64, 64, 64]},
  {"id": "far", "name": "far", "pos": [0, 0, 600], "size": [64, 64, 64]}], "things": [
  {"type": "playerstart", "pos": [900, 0, 900], "properties": {"type": "playerstart", "name": "start", "primary": true}}]}"#;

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
        w.app.egui_ctx = w.ctx.clone();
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
    let rows = crate::ui::menus::key_rows(&w.app.ui.settings.prefs, &[]);
    let key = |what: &str| rows.iter().find(|r| r.2 == what).map(|r| r.1.as_str());
    assert_eq!((key("Restore Layout"), key("Save Layout")), (Some("Ctrl+Alt+L"), Some("Ctrl+Shift+S")));
    // A key bound to use is named with the mouse button it stands beside.
    let bound = |binds: &[(&str, &str)]| {
        let binds: Vec<_> = binds.iter().map(|(k, c)| (k.to_string(), c.to_string())).collect();
        let rows = crate::ui::menus::key_rows(&w.app.ui.settings.prefs, &binds);
        let of = |what: &str| rows.iter().filter(|r| r.2.starts_with(what)).map(|r| r.1.clone()).collect::<Vec<_>>();
        (of("Use, open"), of("Console command"))
    };
    assert_eq!(bound(&[]), (vec!["Right click, in Play".into()], vec![]));
    let some = bound(&[("E", "use"), ("F6", "saves")]);
    assert_eq!(some, (vec!["E / Right click, in Play".into()], vec!["F6".into()]));
}

/// The console pinned: under the game in Play, which has less room; it is
/// typed in once it is asked for, and the game goes on after.
#[test]
fn a_pinned_console_stays_in_view_in_play() {
    let mut w = Window::new("pin");
    let click = |w: &mut Window, p: egui::Pos2| {
        w.frame(vec![Event::PointerMoved(p)]);
        for pressed in [true, false] {
            w.frame(vec![Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
    };
    w.app.ui.console_tab = true;
    w.frame(vec![]);
    let place = |w: &Window, what: &str| w.app.console_log.places[what];
    let docked = place(&w, "pin");
    let docked_line = place(&w, "line");
    click(&mut w, docked.center());
    assert!(w.app.ui.docks.console_pinned);

    w.app.toggle_play();
    assert!(w.app.playing(), "{:?}", w.app.ui.console.entries().back().map(|e| e.plain()));
    w.frame(vec![]);
    let (pin, line) = (place(&w, "pin"), place(&w, "line"));
    assert!(pin != docked && line.min.y > 700.0 && line.width() > 1200.0, "{pin:?} {line:?}");
    assert!(!w.app.ui.console_overlay, "the game has the keys");
    // The console key: it is typed in, line after line.
    w.app.toggle_console();
    w.frame(vec![]);
    for (text, cheap) in [("r_waterquality cheap", true), ("r_waterquality expensive", false)] {
        w.frame(vec![Event::Text(text.into())]);
        w.key(Key::Enter, Modifiers::NONE, false);
        assert_eq!((w.app.scene.water_cheap, w.app.ui.console_overlay), (cheap, true), "{text}");
    }
    // A click in the game gives it back; one in the line asks for it.
    click(&mut w, pos2(600.0, 300.0));
    assert!(!w.app.ui.console_overlay);
    click(&mut w, line.center());
    assert!(w.app.ui.console_overlay);
    w.app.close_console_overlay();
    w.frame(vec![]);
    assert!(!w.app.ui.console_overlay, "let go of");
    // Paused, its tabs are there to choose from, and the console to type in.
    w.app.open_pause();
    w.frame(vec![]);
    let tab = |y: f32| pos2(16.0, y);
    click(&mut w, tab(pin.min.y + 20.0));
    assert!(!w.app.ui.console_tab && w.app.pause.is_some(), "Properties");
    w.app.toggle_console();
    w.frame(vec![]);
    assert!(w.app.ui.console_tab && w.app.ui.console_overlay, "the key brings the console");
    w.app.close_pause();
    w.frame(vec![]);
    assert!(!w.app.ui.console_overlay);
    // The edge between is dragged.
    let was = w.app.ui.docks.console_frac;
    let sep = pos2(600.0, pin.min.y - 32.0);
    w.frame(vec![Event::PointerMoved(sep)]);
    w.frame(vec![Event::PointerButton { pos: sep, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
    for y in [sep.y - 50.0, sep.y - 100.0] {
        w.frame(vec![Event::PointerMoved(pos2(600.0, y))]);
    }
    w.frame(vec![Event::PointerButton { pos: pos2(600.0, sep.y - 100.0), button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
    assert!(w.app.ui.docks.console_frac > was + 0.08);
    // Kiosk mode has the whole window for the game.
    w.app.kiosk.on = true;
    assert!(!w.app.console_held());
    w.app.kiosk.on = false;
    // Play over, the console is back in its dock, its own size again; and
    // Play once more has it long.
    w.app.toggle_play();
    w.frame(vec![]);
    w.frame(vec![]);
    assert!(!w.app.playing() && w.app.ui.docks.console_pinned);
    assert_eq!((place(&w, "pin"), place(&w, "line")), (docked, docked_line));
    w.app.toggle_play();
    w.frame(vec![]);
    assert!(place(&w, "line").width() > 1200.0);
    // Unpinned, Play is as it was.
    let pin = {
        w.frame(vec![]);
        place(&w, "pin")
    };
    click(&mut w, pin.center());
    assert!(!w.app.ui.docks.console_pinned);
}

/// What the page says of a LogicState in Play is what it holds now, and
/// nothing on it can be changed.
#[test]
fn the_pinned_panel_shows_a_logicstates_live_values() {
    let mut w = Window::new("pin-live");
    let state = r#"{"type":"logic_state","pos":[0,40,0],"properties":{"type":"logic_state","name":"store","initial_data":{"score":0}}}"#;
    let map = MAP.replace("\"things\": [", &format!("\"things\": [{state}, "));
    let path = w.app.root.join("maps/live.json");
    std::fs::write(&path, map).unwrap();
    let project = fio_sim::assets::default_project_root();
    w.app.ed = Editor::open(&path, fio_editor::default_registry(Some(&project)), fio_entities::EntityContext::deterministic()).unwrap();
    let store = ObjectRef::Thing(w.app.ed.world.things.handle(0));
    w.app.ed.selection = vec![store];
    w.app.ui.docks.console_pinned = true;
    w.app.toggle_play();
    w.app.ui.console_tab = false;
    w.frame(vec![]);
    let score = |w: &Window| w.app.page.form.live.as_ref().and_then(|l| l.iter().find(|(k, _)| *k == "score").map(|(_, v)| fio_logic::values::format_value(v)));
    assert_eq!(score(&w).as_deref(), Some("0"));
    w.app.session.as_mut().unwrap().fire_input(&mut w.app.ed.world, "store", "SetValue", "score=5");
    w.frame(vec![]);
    assert_eq!(score(&w).as_deref(), Some("5"));
    let before = w.app.ed.world.to_level();
    for y in (700..990).step_by(24) {
        for pressed in [true, false] {
            w.frame(vec![Event::PointerMoved(pos2(400.0, y as f32)), Event::PointerButton { pos: pos2(400.0, y as f32), button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
    }
    w.app.sim_home();
    assert_eq!(w.app.ed.world.to_level(), before);
}

/// Visibility > Sections: made from the selected brush, hidden with
/// its tick, ticked and made plain again.
#[test]
fn the_sections_tab_lists_hides_and_makes_them() {
    let mut w = Window::new("sections");
    let click = |w: &mut Window, p: egui::Pos2| {
        w.frame(vec![Event::PointerMoved(p)]);
        for pressed in [true, false] {
            w.frame(vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        w.frame(vec![]);
    };
    // Where the widget with this salt was last drawn.
    fn at(w: &Window, salt: impl std::hash::Hash + std::fmt::Debug) -> egui::Pos2 {
        let id = egui::Id::NULL.with(egui::IdSalt::new(salt));
        let r = w.ctx.read_response(id).expect("drawn").rect;
        pos2(r.min.x + 10.0, r.center().y)
    }
    let near = w.brush(0);
    w.app.show_sections();
    w.frame(vec![]);
    w.frame(vec![]);
    assert!(w.app.ui.sections.rows().is_empty());
    w.app.edit(Command::Select(vec![ObjectRef::Brush(near)]));
    w.app.edit(Command::SetBrushField { brush: near, key: "size".into(), value: fio_json::parse("[256, 256, 2000]").unwrap() });
    w.frame(vec![]);
    let p = at(&w, ("visgroups_button", "New from Selection"));
    click(&mut w, p);
    let rows = w.app.ui.sections.rows().to_vec();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].brush, rows[0].brushes, rows[0].things), (near, 1, 0));
    // Its tick hides what belongs to it; the box itself stays.
    let text = w.app.ed.map_text(false).unwrap().0;
    let p = at(&w, ("section_shown", near));
    click(&mut w, p);
    assert_eq!(w.app.ed.view_hidden, [ObjectRef::Brush(w.brush(1))].into());
    assert_eq!(w.app.ed.map_text(false).unwrap().0, text, "nothing written");
    let p = at(&w, ("visgroups_button", "Show All"));
    click(&mut w, p);
    assert!(w.app.ed.view_hidden.is_empty());
    // What it is in Play goes into its record.
    let p = at(&w, ("section_tick", "section_auto"));
    click(&mut w, p);
    let auto = |w: &Window| fio_geometry::kinds::section_auto(w.app.ed.world.brushes.record(near).unwrap());
    assert!(auto(&w));
    let p = at(&w, ("visgroups_button", "Select Members"));
    click(&mut w, p);
    assert_eq!(w.app.ed.selection, [ObjectRef::Brush(w.brush(1))]);
    let p = at(&w, ("visgroups_button", "Make Plain Brush"));
    click(&mut w, p);
    assert!(w.app.ui.sections.rows().is_empty() && w.app.ed.world.brushes.sections() == 0);
}

/// Hidden in the editor, a section is as its brush says in Play, hidden
/// again after it, and the map is as it was.
#[test]
fn a_section_hidden_in_the_editor_is_there_in_play() {
    let mut w = Window::new("sections-play");
    let near = w.brush(0);
    w.app.edit(Command::SetBrushField { brush: near, key: "size".into(), value: fio_json::parse("[256, 256, 2000]").unwrap() });
    w.app.edit(Command::ToggleSections(vec![near]));
    w.frame(vec![]);
    let text = w.app.ed.map_text(false).unwrap().0;
    w.app.ui.sections.show(near, false);
    w.frame(vec![]);
    let off = |w: &Window| w.app.ed.world.brushes.section_off();
    assert_eq!(off(&w), 1);
    w.app.toggle_play();
    assert!(w.app.playing(), "{}", w.app.ui.status);
    assert_eq!(off(&w), 0, "on at start");
    w.app.toggle_play();
    w.frame(vec![]);
    assert_eq!(off(&w), 1);
    assert_eq!(w.app.ed.map_text(false).unwrap().0, text);
}

/// A LogicCamera between the two brushes, 100 in front of the 3D view's eye,
/// which looks to +Z.
fn with_a_camera(tag: &str) -> (Window, fio_world::Handle) {
    let mut w = Window::new(tag);
    let add = Command::PlaceEntity { class: "LogicCamera".into(), view: fio_editor::ViewKind::Top, at: [0.0, 400.0] };
    w.app.edit(add);
    w.frame(vec![]);
    let t = &w.app.ed.world.things;
    let r = (0..t.len()).find(|&r| t.kinds[r] == fio_world::kind::Kind::LogicCamera).unwrap();
    let h = t.handle(r);
    let y = t.pos[r].y as f32;
    w.app.cam.pos = [0.0, y, 300.0];
    (w.app.cam.yaw, w.app.cam.pitch) = (std::f32::consts::FRAC_PI_2, 0.0);
    for (key, v) in [("rotation", "[-20.0, 0.0, 5.0]"), ("fov_override", "40.0")] {
        w.app.edit(Command::SetThingProperty { thing: h, key: key.into(), value: fio_json::parse(v).unwrap() });
    }
    w.app.edit(Command::Select(vec![]));
    w.frame(vec![]);
    (w, h)
}

fn aimed(w: &Window, h: fio_world::Handle) -> [f64; 3] {
    let t = &w.app.ed.world.things;
    fio_sim::views::rotation(&t.props[t.row(h).unwrap()])
}

fn shift_button(at: egui::Pos2, pressed: bool) -> Vec<Event> {
    let shift = Modifiers::SHIFT;
    vec![Event::ModifiersChanged(shift), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: shift }]
}

/// Drag with Shift from `from` by `by`, `end` before the button is let go.
fn shift_drag(w: &mut Window, from: egui::Pos2, by: egui::Vec2, end: impl Fn(&mut Window)) {
    w.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT), Event::PointerMoved(from)]);
    w.frame(shift_button(from, true));
    for k in [0.3, 0.6, 1.0] {
        w.frame(vec![Event::PointerMoved(from + by * k)]);
    }
    end(w);
    w.frame(shift_button(from + by, false));
    w.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
}

/// Shift and a drag from a camera turn it along the arrow, in one undo step;
/// Escape leaves it, and a mere Shift+click selects as ever.
#[test]
fn shift_and_a_drag_from_a_camera_aim_it_in_both_views() {
    let (mut w, h) = with_a_camera("aim");
    let of_2d = (0..100).map(|i| pos2(1590.0 - 40.0 * (i % 10) as f32, 990.0 - 90.0 * (i / 10) as f32)).find(|&p| {
        w.app.ui.pointer_world = None;
        w.frame(vec![Event::PointerMoved(p)]);
        w.app.ui.pointer_world.is_some()
    });
    let (p, (_, world)) = (of_2d.expect("a 2D view"), w.app.ui.pointer_world.unwrap());
    let v = w.app.ui.views[0];
    let (a, b) = (v.to_screen([0.0; 2], world), v.to_screen([0.0; 2], [0.0, 400.0]));
    let top = p + vec2((b[0] - a[0]) as f32, (b[1] - a[1]) as f32);
    let space = w.app.ui.view3d.unwrap().center();
    // Down the page from above is +Z or -Z, by the view's own way.
    let down = v.to_screen([0.0; 2], [0.0, 1.0])[1] - v.to_screen([0.0; 2], [0.0; 2])[1];
    let z = 90.0 * down.signum();
    for (from, by, want) in [
        (top, vec2(0.0, 60.0), [-20.0, z, 5.0]),
        (space, vec2(0.0, -80.0), [90.0, 0.0, 5.0]),
        (space, vec2(-80.0, 0.0), [0.0, 0.0, 5.0]),
    ] {
        let was = aimed(&w, h);
        let kept = |w: &mut Window| {
            let [a, b] = w.app.aim_arrow().expect("the arrow is seen");
            assert!(a.distance(b) > 1.0);
        };
        shift_drag(&mut w, from, by, kept);
        let now = aimed(&w, h);
        assert!((0..3).all(|i| (now[i] - want[i]).abs() < 0.6), "{by:?}: {now:?}, not {want:?}");
        assert_eq!(w.app.ed.selection, [ObjectRef::Thing(h)], "its numbers are shown");
        w.app.edit(Command::Undo);
        w.frame(vec![]);
        assert_eq!(aimed(&w, h), was, "one step");
        shift_drag(&mut w, from, by, |w| {
            w.key(Key::Escape, Modifiers::SHIFT, false);
            assert!(w.app.aim_arrow().is_none());
        });
        assert_eq!(aimed(&w, h), was, "Escape leaves it");
        // A click is a click.
        w.app.edit(Command::Select(vec![]));
        shift_drag(&mut w, from, vec2(0.0, 0.0), |_| ());
        w.frame(vec![]);
        assert_eq!((aimed(&w, h), &w.app.ed.selection[..]), (was, &[ObjectRef::Thing(h)][..]));
    }
}

/// The eye: the 3D view is the camera's, follows its numbers, and is the
/// editor's again, untouched, after five seconds or by Escape.
#[test]
fn a_camera_is_seen_through_for_five_seconds_or_until_escape() {
    let (mut w, h) = with_a_camera("through");
    w.app.opts.max_frames = Some(9999);
    let view = |w: &Window| (w.app.cam.pos, w.app.cam.yaw, w.app.cam.pitch, w.app.cam.fov_y);
    let own = view(&w);
    let text = w.app.ed.map_text(false).unwrap().0;
    w.app.look_through(h);
    w.frame(vec![]);
    let seen = view(&w);
    assert!(w.app.seen_through() == Some(h) && seen.3 == 40.0 && seen.0[2] == 400.0, "{seen:?}");
    let turned = fio_json::parse("[10.0, 90.0, 0.0]").unwrap();
    w.app.edit(Command::SetThingProperty { thing: h, key: "rotation".into(), value: turned });
    w.frame(vec![]);
    w.frame(vec![]);
    assert_ne!((view(&w).1, view(&w).2), (seen.1, seen.2), "as it is turned");
    w.app.edit(Command::Undo);
    let frames = (0..999).take_while(|_| {
        w.frame(vec![]);
        w.app.seen_through().is_some()
    });
    let frames = frames.count() as f64 * crate::TICK_DT;
    assert!((4.8..=5.0).contains(&frames), "{frames}");
    assert_eq!((view(&w), w.app.ed.map_text(false).unwrap().0), (own, text));
    w.app.look_through(h);
    w.frame(vec![]);
    w.key(Key::Escape, Modifiers::NONE, false);
    assert_eq!((view(&w), w.app.seen_through()), (own, None));
    // The camera taken away takes its view along.
    w.app.look_through(h);
    w.app.edit(Command::Select(vec![ObjectRef::Thing(h)]));
    w.app.edit(Command::Delete);
    w.frame(vec![]);
    w.frame(vec![]);
    assert_eq!((view(&w), w.app.seen_through()), (own, None));
}

/// The start's page has the Picture rows open, each once, on a map without
/// any sky.
#[test]
fn the_player_starts_page_has_its_picture() {
    let mut w = Window::new("picture");
    w.app.edit(Command::Select(vec![ObjectRef::Thing(w.app.ed.world.things.handle(0))]));
    w.app.ui.console_tab = false;
    w.frame(vec![]);
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 4000.0));
    let mut said = Vec::new();
    for i in 0..3 {
        w.app.sync_scene();
        let app = &mut w.app;
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(1.0 + f64::from(i)), ..Default::default() };
        let mut out = w.ctx.run_ui(input, |ui| app.draw_ui(ui));
        out.textures_delta.clear();
        said = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        }).collect();
    }
    for label in ["Brightness:", "Exposure:", "Contrast:", "Ambient light:", "Ambient strength:"] {
        assert_eq!(said.iter().filter(|t| *t == label).count(), 1, "{label} {said:?}");
    }
}

//! The Navigation tab as drawn: frames of the docks run on a window-less
//! app with a pointer, for its guide, its size, editing, undo and its file.

use crate::nav_ui::{On, Tool};
use crate::{headless_app, App};
use egui::{pos2, vec2, Event, Modifiers, PointerButton, Pos2, Rect};
use fio_app::docks::{Area, DockId};
use fio_editor::{Command, Editor};
use std::path::{Path, PathBuf};

const MAP: &str = r#"{"version": 5, "brushes": [{"id": "floor", "name": "floor", "pos": [0, -16, 0], "size": [2048, 32, 2048]}],
  "things": [{"type": "playerstart", "pos": [0, 40, 0], "properties": {"type": "playerstart", "name": "start", "id": "t-start", "primary": true}}]}"#;

struct Window {
    app: App,
    dir: PathBuf,
    ctx: egui::Context,
    at: Pos2,
    time: f64,
}

fn open(dir: &Path) -> App {
    let project = fio_sim::assets::default_project_root();
    let cx = fio_entities::EntityContext::deterministic();
    let ed = Editor::open(&dir.join("maps/way.json"), fio_editor::default_registry(Some(&project)), cx).unwrap();
    let mut app = headless_app(ed, dir.into());
    app.ui.docks.load_ini(&app.ui.settings.read_text());
    app.nav_map_changed();
    app
}

impl Window {
    fn new(tag: &str) -> Window {
        let dir = std::env::temp_dir().join(format!("fio-nav-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        std::fs::write(dir.join("maps/way.json"), MAP).unwrap();
        std::fs::write(dir.join("settings.ini"), "[Editor]\ntoolbar_tooltips = True\n").unwrap();
        Window::on(dir)
    }

    /// Fio started anew on what is on disk.
    fn on(dir: PathBuf) -> Window {
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &fio_sim::assets::default_project_root(), 9.0);
        Window { app: open(&dir), dir, ctx, at: pos2(-10.0, -10.0), time: 0.0 }
    }

    fn restart(self) -> Window {
        Window::on(self.dir)
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.02;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0));
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
        self.app.ui.nav.places.clear();
        let app = &mut self.app;
        let page = Rect::from_min_size(pos2(20.0, 700.0), vec2(700.0, 270.0));
        let mut out = self.ctx.run_ui(input, |ui| {
            app.nav_size(false);
            app.nav_page(ui, page);
            app.nav_help_button(ui, pos2(720.0, 680.0));
            if let Some(word) = app.nav_expand_word() {
                if app.nav_expand_button(ui, pos2(600.0, 680.0), word).0 {
                    app.nav_expand();
                }
            }
        });
        out.textures_delta.clear();
    }

    fn click(&mut self, what: &str) {
        self.settle();
        self.at = self.place(what).unwrap_or_else(|| panic!("{what} is not there")).center();
        self.settle();
        for pressed in [true, false] {
            let button = Event::PointerButton { pos: self.at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![button]);
        }
        self.settle();
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![Event::PointerMoved(self.at)]);
        }
    }

    fn place(&self, what: &str) -> Option<Rect> {
        self.app.ui.nav.places.get(what).copied()
    }

    fn ini(&self) -> String {
        std::fs::read_to_string(self.dir.join("settings.ini")).unwrap()
    }
}

#[test]
fn either_x_leaves_navigation_at_once() {
    use fio_app::docks::DockId;
    let mut w = Window::new("close");
    let shown = |w: &Window| w.app.ui.docks.get(DockId::Properties).is_some_and(|d| d.visible);
    // The panel's: it is Properties again, and its X then closes that.
    w.app.open_navigation(true);
    w.app.close_dock(DockId::Properties);
    assert!(!w.app.ui.nav.open && !w.app.ui.nav.tab && shown(&w));
    w.app.close_dock(DockId::Properties);
    assert!(!shown(&w));
    // With another tab in front the panel closes, and Navigation with it.
    w.app.open_navigation(true);
    w.app.nav_put_by(true);
    assert!(w.app.ui.nav.open && shown(&w));
    w.app.close_dock(DockId::Properties);
    assert!(!w.app.ui.nav.open && !shown(&w));
    // Another panel's is its own.
    w.app.open_navigation(true);
    w.app.close_dock(DockId::Assets);
    assert!(w.app.ui.nav.open && w.app.ui.nav.tab);
}

#[test]
fn the_guide_is_not_shown_again_once_that_is_ticked() {
    let mut w = Window::new("guide");
    w.app.open_navigation(true);
    w.settle();
    assert!(w.app.nav_guiding() && w.place("step Record").is_some());
    w.click("never");
    assert!(!w.app.nav_guiding(), "gone at once");
    assert!(w.ini().contains("navigation_guide = False"));

    let mut w = w.restart();
    w.app.open_navigation(true);
    w.settle();
    assert!(!w.app.nav_guiding(), "an empty map opens on Suggestions");
    // "?" opens it all the same; unticked, it opens by itself again.
    help(&mut w);
    assert!(w.app.nav_guiding() && w.place("never").is_some());
    w.click("never");
    assert!(w.app.nav_guiding());
    let mut w = w.restart();
    w.app.open_navigation(true);
    assert!(w.app.nav_guiding());
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// (The title bar's click is the docks' to carry out.)
fn help(w: &mut Window) {
    w.settle();
    assert!(w.place("help").is_some());
    w.app.ui.nav.guide = !w.app.ui.nav.guide;
    w.settle();
}

#[test]
fn it_opens_expanded_and_remembers_being_shrunk() {
    let mut w = Window::new("size");
    let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 900.0));
    let assets = |w: &mut Window| {
        w.app.nav_size(false);
        w.app.ui.docks.arrange(full).areas[Area::Bottom as usize].is_some()
    };
    assert!(assets(&mut w));
    w.app.open_navigation(true);
    assert!(!assets(&mut w), "over the Asset Browser");
    w.app.ui.nav.tab = false;
    assert!(assets(&mut w), "another tab gives it back");
    w.app.ui.nav.tab = true;
    // Behind another dock of its area, too.
    w.app.ui.docks.set_visible(DockId::Properties, false);
    assert!(assets(&mut w));
    w.app.ui.docks.set_visible(DockId::Properties, true);
    assert!(!assets(&mut w));
    assert_eq!(w.app.nav_expand_word(), Some("Shrink"));
    w.click("expand");
    assert!(assets(&mut w));
    let mut w = w.restart();
    w.app.open_navigation(true);
    assert!(assets(&mut w), "shrunk still, after a restart");
    assert_eq!(w.app.nav_expand_word(), Some("Expand"));
    let _ = std::fs::remove_dir_all(&w.dir);
}

#[test]
fn the_steps_go_on_as_the_mesh_does_and_it_is_saved_with_the_map() {
    let mut w = Window::new("edit");
    w.app.open_navigation(true);
    w.settle();
    let id = w.app.nav_doc().meshes[0].id.clone();
    w.app.nav_edit_on(On::Mesh(id));
    w.app.ui.nav.tool = Tool::AddNode;
    let ids = &mut fio_format::ids::OsUuids;
    assert!(w.app.nav_edit("Add nodes", 0, |n| {
        let m = &mut n.meshes[0];
        let (a, b) = (m.add_node([0.0; 3], ids), m.add_node([300.0, 0.0, 0.0], ids));
        m.add_link(&a, &b, ids).is_some()
    }));
    w.settle();
    assert_eq!(w.app.nav_has().links, 1);
    assert!(!w.app.nav_guiding(), "with a link it is Suggestions");
    // Undone and redone with everything else.
    w.app.edit_now(Command::Undo);
    w.settle();
    assert!(w.app.nav_has().links == 0 && w.app.nav_guiding());
    w.app.edit_now(Command::Redo);
    w.settle();
    let doc = w.app.nav_doc();
    // Saved, and saved as another map; both read back.
    let maps = w.dir.join("maps");
    w.app.edit_now(Command::Save);
    w.app.edit_now(Command::SaveAs(maps.join("other.json")));
    for map in ["way.json", "other.json"] {
        assert_eq!(fio_nav::load(&w.dir, &maps.join(map)).unwrap().as_ref(), Some(&*doc), "{map}");
    }
    let mut w = w.restart();
    w.settle();
    assert_eq!(w.app.nav_doc(), doc);
    // One that cannot be read is said once, and not written over.
    let file = w.dir.join("navigation/way.json");
    std::fs::write(&file, "{ not json").unwrap();
    let mut w = w.restart();
    w.settle();
    assert!(w.app.ui.nav.broken.is_some());
    assert!(!w.app.nav_edit("Add a node", 0, |_| true));
    assert_eq!(w.app.nav_save(&w.dir.join("maps/way.json"), false), None);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not json");
    let _ = std::fs::remove_dir_all(&w.dir);
}

#[test]
fn in_play_n_and_the_brackets_show_navigation_and_leave_the_grid_alone() {
    use winit::keyboard::KeyCode::{BracketLeft, BracketRight, KeyN, F9};
    let mut w = Window::new("show");
    let ids = &mut fio_format::ids::OsUuids;
    assert!(w.app.nav_edit("Add nodes", 0, |n| {
        // (A map where nobody flies has none for those who do.)
        n.meshes.push(fio_nav::Mesh::for_kind(true));
        for m in &mut n.meshes {
            m.add_node([0.0; 3], ids);
        }
        true
    }));
    let a = &mut w.app;
    let shown = |a: &App| (a.ui.nav.show.on, a.ui.nav.show.choice.clone());
    let grid = a.ed.grid.size;
    assert!(!a.app_key(KeyN, false), "the editor's own, while editing");
    a.toggle_play();
    assert!(a.playing());
    // (No key is left for the grid's shortcuts to see.)
    assert!(!shown(a).0 && a.app_key(BracketRight, false));
    let first = shown(a);
    assert!(first.0);
    assert!(a.app_key(BracketRight, false) && shown(a).1 != first.1);
    assert!(a.app_key(BracketRight, true), "held, it does not run on");
    assert!(a.app_key(BracketLeft, false) && shown(a) == first);
    assert!(a.app_key(KeyN, false) && !shown(a).0);
    a.app_key(KeyN, false);
    assert_eq!(a.ed.grid.size, grid);
    // The user's own `bind` of one keeps it.
    a.tools.binds.push(("N".into(), "help".into()));
    a.app_key(KeyN, false);
    assert!(shown(a).0);
    // Stop and Play keep what was chosen.
    a.toggle_play();
    a.toggle_play();
    assert_eq!(shown(a), first);
    // A word is as good as a key; one that is not there changes nothing.
    a.cmd_nav_show("flyers");
    assert!(shown(a).0 && shown(a).1 != first.1);
    let was = shown(a);
    a.cmd_nav_show("patrols");
    assert_eq!(shown(a), was, "this map has none");

    // F9 pauses the recorder, and only then is not split screen.
    a.nav_record(crate::nav_ui::Record::Patrol);
    let state = |a: &App| {
        let s = a.session.as_ref().unwrap();
        (s.nav_recorder().is_some_and(|r| r.paused), s.players.len())
    };
    assert_eq!(state(a), (false, 1));
    assert!(a.app_key(F9, false));
    assert_eq!(state(a), (true, 1));
    a.session.as_mut().unwrap().nav_finish();
    a.nav_see();
    assert!(a.ui.nav.play.is_none());
    assert!(a.app_key(F9, false));
    assert_eq!(state(a).1, 2);
    let _ = std::fs::remove_dir_all(&w.dir);
}

#[test]
fn an_autosave_brings_the_navigation_back_and_leaves_the_users_own() {
    let mut w = Window::new("autosave");
    let ids = &mut fio_format::ids::OsUuids;
    let mut add = |a: &mut App| assert!(a.nav_edit("Add a node", 0, |n| !n.meshes[0].add_node([7.0, 0.0, 9.0], ids).is_empty()));
    add(&mut w.app);
    w.app.edit_now(Command::Save);
    assert!(!w.app.ed.is_modified() && !w.app.nav_unsaved());
    let own = [w.dir.join("maps/way.json"), w.dir.join("navigation/way.json")];
    let was = own.each_ref().map(|f| std::fs::read(f).unwrap());

    // Only the navigation is changed: that is unsaved work. The timed one,
    // on its thread; then the one written at once, over it.
    add(&mut w.app);
    assert!(w.app.ed.is_modified() && w.app.nav_unsaved());
    w.app.autosave.every = Some(std::time::Duration::ZERO);
    let ctx = w.ctx.clone();
    w.app.autosave_frame(&ctx);
    w.app.wait_for_autosave();
    let kept = w.app.autosave.path(&w.app.root, w.app.ed.path.as_deref());
    let doc = w.app.nav_doc();
    assert_eq!(fio_nav::load(&w.dir, &kept).unwrap().as_ref(), Some(&*doc));
    add(&mut w.app);
    assert_eq!(w.app.autosave_now(), Some(kept.clone()));
    let doc = w.app.nav_doc();
    assert_eq!(doc.meshes[0].nodes.len(), 3);
    assert_eq!(std::fs::read_dir(w.dir.join("navigation")).unwrap().count(), 2, "one autosave a map, and the user's own");
    assert_eq!(own.each_ref().map(|f| std::fs::read(f).unwrap()), was);

    // Fio anew: the autosave is a map to open like any other.
    let mut w = w.restart();
    assert_eq!(w.app.nav_doc().meshes[0].nodes.len(), 1);
    w.app.load(crate::loading::Source::File(kept.clone()), crate::loading::Then::Open);
    assert_eq!(w.app.ed.path.as_ref(), Some(&kept));
    assert_eq!(w.app.nav_doc(), doc);
    // One from before autosaves had navigation still opens.
    std::fs::remove_file(w.dir.join(fio_nav::path_for(&kept).unwrap())).unwrap();
    let mut w = w.restart();
    w.app.load(crate::loading::Source::File(kept.clone()), crate::loading::Then::Open);
    assert!(w.app.ed.path.as_ref() == Some(&kept) && w.app.ed.navigation.is_none() && w.app.ui.nav.broken.is_none());

    // A folder where its file should be: said, once.
    let mut w = w.restart();
    add(&mut w.app);
    std::fs::create_dir_all(w.dir.join(fio_nav::path_for(&kept).unwrap())).unwrap();
    assert_eq!(w.app.autosave_now(), None);
    let said = |a: &App| a.ui.console.entries().iter().filter(|e| e.plain().contains("Autosave failed")).count();
    assert_eq!(said(&w.app), 1);
    let _ = std::fs::remove_dir_all(&w.dir);
}

#[test]
fn a_packages_player_never_sees_it_and_the_games_own_n_wins() {
    use crate::game_input::Press;
    use winit::keyboard::KeyCode::{BracketLeft, BracketRight, KeyN};
    // As the window has them: the game first, then Fio.
    let press = |a: &mut App, k| (a.game_press(Press::Key(k), false), a.app_key(k, false));
    let mut w = Window::new("package");
    let ids = &mut fio_format::ids::OsUuids;
    assert!(w.app.nav_edit("Add a node", 0, |n| !n.meshes[0].add_node([0.0; 3], ids).is_empty()));
    w.app.edit_now(Command::Save);
    let file = w.dir.join("way.fiopak");
    w.app.export_package(file.clone());
    let since = std::time::Instant::now();
    while w.app.ui.export.exporting() {
        assert!(since.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(5));
        w.app.poll_export(&w.ctx);
    }
    w.app.play_package(&file);
    assert!(w.app.package.is_some() && w.app.ed.navigation.is_some(), "{}", w.app.ui.status);
    if !w.app.playing() {
        w.app.toggle_play();
    }
    w.app.grabbed = true;
    for k in [KeyN, BracketLeft, BracketRight] {
        assert_eq!(press(&mut w.app, k), (false, false), "{k:?}");
    }
    w.app.cmd_nav_show("on");
    w.app.nav_show_see();
    assert!(!w.app.ui.nav.show.on);

    // From the editor: N is the navigation's, unless the game lists it.
    let mut w = w.restart();
    w.app.toggle_play();
    w.app.grabbed = true;
    assert_eq!(press(&mut w.app, KeyN), (false, true));
    assert!(w.app.ui.nav.show.on);
    let map = MAP.replace("\"primary\": true", "\"primary\": true, \"game_keys\": \"N\"");
    std::fs::write(w.dir.join("maps/way.json"), map).unwrap();
    let mut w = w.restart();
    w.app.toggle_play();
    w.app.grabbed = true;
    let mut s = w.app.session.take().unwrap();
    w.app.feed_game_keys(&mut s, true);
    w.app.session = Some(s);
    assert!(w.app.game_press(Press::Key(KeyN), false), "the game's alone: Fio is not asked");
    assert!(!w.app.ui.nav.show.on);
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// What was walked in Play is the map's heat after it, until it is forgotten;
/// it is no undo step, and the map is to be saved for it.
#[test]
fn play_leaves_its_heat_in_a_mesh_that_learns() {
    let mut w = Window::new("heat");
    let mut nav = fio_nav::Navigation::default();
    let ids = &mut fio_format::ids::OsUuids;
    let m = &mut nav.meshes[0];
    let n: Vec<String> = [0.0, -200.0, -400.0].map(|x| m.add_node([x, 0.0, 0.0], ids)).into();
    let one = m.add_link(&n[0], &n[1], ids).unwrap();
    m.add_link(&n[1], &n[2], ids).unwrap();
    m.learns = true;
    let id = m.id.clone();
    let mut played = nav.clone();
    played.meshes[0].link_mut(&one).unwrap().heat = 20;
    w.app.ed.navigation = Some(nav.clone().into());
    w.app.nav_from_play(fio_sim::nav::NavResult { heat: Some(played.clone().into()), ..Default::default() });
    assert_eq!(*w.app.nav_doc(), played);
    assert!(w.app.nav_unsaved() && !w.app.ed.history.can_undo());
    let net = crate::nav_ui::mesh_net(&w.app.nav_doc().meshes[0]);
    assert_eq!(net.lines.iter().map(|l| l.heat).collect::<Vec<_>>(), [Some(1.0), Some(0.0)]);
    // Without the row it has none, and is drawn as ever.
    nav.meshes[0].learns = false;
    assert_eq!(crate::nav_ui::mesh_net(&nav.meshes[0]).lines[0].heat, None);
    w.app.ed.navigation = Some(nav.clone().into());
    w.app.nav_from_play(fio_sim::nav::NavResult { heat: Some(played.into()), ..Default::default() });
    assert_eq!(w.app.nav_doc().mesh(&id).unwrap().links[0].heat, 0);
    std::fs::remove_dir_all(w.dir).unwrap();
}

/// The Scene Hierarchy lists the map's meshes; a double click on one opens
/// the Navigation tab with it.
#[test]
fn the_scene_hierarchy_has_the_meshes_and_opens_them() {
    let mut w = Window::new("hierarchy");
    let mut nav = fio_nav::Navigation::default();
    let ids = &mut fio_format::ids::OsUuids;
    nav.meshes[1].name = "Rats".into();
    nav.meshes[1].add_node([700.0, 0.0, 300.0], ids);
    let rats = nav.meshes[1].id.clone();
    w.app.ed.navigation = Some(nav.into());
    let frame = |w: &mut Window, events: Vec<Event>| -> Vec<(String, Rect)> {
        w.time += 0.02;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 900.0));
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(w.time), events, ..Default::default() };
        let app = &mut w.app;
        let mut out = w.ctx.run_ui(input, |ui| app.outliner(ui));
        out.textures_delta.clear();
        let text = |s: &egui::epaint::ClippedShape| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.visual_bounding_rect())),
            _ => None,
        };
        out.shapes.iter().filter_map(text).collect()
    };
    frame(&mut w, vec![]);
    let rows = frame(&mut w, vec![]);
    let names: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    let at = names.iter().position(|n| *n == "NavMesh").unwrap_or_else(|| panic!("{names:?}"));
    // (A heading's number is drawn before its name.)
    assert_eq!(names[at - 1..], ["2", "NavMesh", "Walkers", "Rats"]);
    let pos = rows[at + 2].1.center();
    let press = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    // A click chooses it, and nothing else then is.
    let floor = fio_world::ObjectRef::Brush(w.app.ed.world.brushes.handle(0));
    w.app.edit(Command::Select(vec![floor]));
    frame(&mut w, vec![Event::PointerMoved(pos)]);
    frame(&mut w, vec![press(true)]);
    frame(&mut w, vec![press(false)]);
    assert!(w.app.ed.selection.is_empty() && !w.app.ui.nav.open);
    assert_eq!(w.app.ui.outline.mesh, Some(rats.clone()));
    frame(&mut w, vec![press(true)]);
    frame(&mut w, vec![press(false)]);
    assert!(w.app.ui.nav.open && w.app.ui.nav.tab);
    assert_eq!(w.app.ui.nav.on, Some(On::Mesh(rats.clone())));
    // All of it is in the middle of the views.
    assert_eq!(w.app.ui.views[0].center, [700.0, 300.0]);
    w.settle();
    assert_eq!(w.app.ui.nav.on, Some(On::Mesh(rats)), "the tab keeps it");
    // A search is for them too.
    w.app.ui.filter = "RAT".into();
    let rows = frame(&mut w, vec![]);
    assert!(rows.iter().any(|r| r.0 == "Rats") && !rows.iter().any(|r| r.0 == "Walkers"), "{rows:?}");
    let _ = std::fs::remove_dir_all(&w.dir);
}

const VOLUME: &str = "0a1b2c3d-0000-4000-8000-00000000000a";

/// A hall whose gravity a button turns over.
fn hall(tag: &str) -> Window {
    let map = format!(
        r#"{{"version": 5, "brushes": [
        {{"id": "floor", "name": "floor", "pos": [0, -16, 0], "size": [1600, 32, 800]}},
        {{"id": "roof", "name": "roof", "pos": [400, 528, 0], "size": [800, 32, 800],
          "io_connections": [{{"output": "OnUse", "target": "Hall", "target_id": "{VOLUME}", "input": "FlipGravity"}}]}},
        {{"id": "{VOLUME}", "name": "Hall", "pos": [400, 256, 0], "size": [800, 512, 800], "is_gravity_volume": true, "gravity_direction": "down"}}],
        "things": [{{"type": "playerstart", "pos": [-500, 40, 0], "properties": {{"type": "playerstart", "name": "start", "id": "t-start", "primary": true}}}}]}}"#
    );
    let w = Window::new(tag);
    std::fs::write(w.dir.join("maps/way.json"), map).unwrap();
    let mut w = w.restart();
    w.app.open_navigation(true);
    w.settle();
    w
}

/// Frames until the scout has made what it found.
fn scouted(w: &mut Window) {
    assert!(w.app.ui.nav.scout.is_some());
    let begun = std::time::Instant::now();
    while w.app.ui.nav.scout.is_some() {
        assert!(begun.elapsed().as_secs() < 60, "{}", w.app.ui.status);
        w.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn a_scout_makes_a_mesh_that_one_undo_takes_away() {
    let mut w = hall("scout");
    w.app.nav_scout(false);
    scouted(&mut w);
    let doc = w.app.nav_doc();
    let m = &doc.meshes[0];
    assert!(m.nodes.len() > 2 && !m.links.is_empty(), "{}", w.app.ui.status);
    assert!(w.app.ui.status.starts_with("Scout: "), "{}", w.app.ui.status);
    // Each node says which volume it is in, and which way gravity has it.
    let inside = |up| m.nodes.iter().filter(move |n| n.volume == VOLUME && n.up == up).count();
    assert!(inside(0) > 0 && inside(1) > 0, "{:?}", m.nodes);
    // It is saved so.
    w.app.edit_now(Command::Save);
    let text = std::fs::read_to_string(w.dir.join("navigation/way.json")).unwrap();
    assert!(text.contains(VOLUME) && text.contains(r#""gravity": "up""#), "{text}");
    assert_eq!(fio_nav::load(&w.dir, &w.dir.join("maps/way.json")).unwrap().as_ref(), Some(&*doc));
    w.app.edit_now(Command::Undo);
    w.settle();
    assert!(w.app.nav_doc().is_empty(), "one step");
    // One for the flyers; and one that is told to stop keeps what it has.
    w.app.nav_scout(true);
    w.app.nav_scout_stop();
    scouted(&mut w);
    assert!(w.app.nav_doc().meshes[0].nodes.is_empty(), "nothing for the walkers");
    // Navigation shut meanwhile: it is given up.
    w.app.nav_scout(false);
    w.app.nav_map_changed();
    assert!(w.app.ui.nav.scout.is_none());
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// A floor that the scout does not get to is told of, until it is.
#[test]
fn a_scout_tells_what_it_did_not_reach() {
    let brush = |name: &str, pos: [f64; 3], size: [f64; 3]| format!(r#"{{"id": "{name}", "name": "{name}", "pos": {pos:?}, "size": {size:?}}}"#);
    let brushes = [
        brush("floor", [0.0, -16.0, 0.0], [1600.0, 32.0, 800.0]),
        brush("upper", [400.0, 240.0, 0.0], [800.0, 32.0, 800.0]),
        brush("roof", [400.0, 528.0, 0.0], [800.0, 32.0, 800.0]),
    ];
    let start = r#"{"type": "playerstart", "pos": [-500, 40, 0], "properties": {"type": "playerstart", "name": "start", "id": "t-start", "primary": true}}"#;
    let mut w = Window::new("missed");
    std::fs::write(w.dir.join("maps/way.json"), format!(r#"{{"version": 5, "brushes": [{}], "things": [{start}]}}"#, brushes.join(","))).unwrap();
    w = w.restart();
    w.app.open_navigation(true);
    w.settle();
    w.app.nav_scout(false);
    scouted(&mut w);
    assert!(w.app.ui.status.ends_with("1 floor was not reached: see Suggestions"), "{}", w.app.ui.status);
    let told = |w: &mut Window| {
        let begun = std::time::Instant::now();
        while w.app.ui.nav.advice.is_empty() && begun.elapsed().as_secs() < 20 {
            w.time += 1.0;
            w.settle();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        w.app.ui.nav.advice.iter().filter(|a| a.kind == fio_nav::Kind::Missed && a.tone == fio_nav::Tone::Trouble).cloned().collect::<Vec<_>>()
    };
    let all = told(&mut w);
    assert_eq!(all.len(), 1, "{:?}", w.app.ui.nav.advice);
    assert_eq!(all[0].title, "Floor 2: no way up found (it is 256 higher).");
    let has = w.app.nav_has();
    assert!(has.missed == 1 && !has.advice().starts_with("Nothing to mend"), "{}", has.advice());
    // It is of this map alone.
    w.app.nav_map_changed();
    assert!(w.app.ui.nav.missed.is_empty());
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// Where monsters got stuck is told of when that map is open again.
#[test]
fn where_they_got_stuck_is_kept_for_each_map() {
    let mut w = hall("stuck");
    let spot = fio_nav::StuckSpot { mesh: String::new(), pos: [0.0; 3], times: 3 };
    w.app.nav_from_play(fio_sim::nav::NavResult { stuck: vec![spot.clone()], ..Default::default() });
    w.app.nav_map_changed();
    assert_eq!(w.app.ui.nav.stuck, [spot]);
    w.app.nav_from_play(Default::default());
    w.app.nav_map_changed();
    assert!(w.app.ui.nav.stuck.is_empty());
    let _ = std::fs::remove_dir_all(&w.dir);
}

#[test]
fn the_views_show_gravity_as_it_is_once_turned() {
    let mut w = hall("gravity");
    assert!(w.app.ui.nav.volumes);
    let ids = &mut fio_format::ids::OsUuids;
    let at = fio_nav::Foot { at: [400.0, 512.0, 0.0], up: 1 };
    w.app.mesh_edit("Add node", 0, |m| Some(m.add_node(at, ids))).unwrap();
    w.app.mesh_edit("Add node", 0, |m| Some(m.add_node([400.0, 0.0, 0.0], ids))).unwrap();
    w.app.read_nets();
    let held = |w: &Window| w.app.ui.nav.net().unwrap().dots.iter().map(|d| d.held).collect::<Vec<_>>();
    assert_eq!(held(&w), [false, true]);
    w.app.nav_gravity(VOLUME, 1);
    assert_eq!(held(&w), [true, false]);
    // Test route goes by it.
    let up = |x: f64| fio_nav::Foot { at: [x, 512.0, 0.0], up: 1 };
    w.app.ui.nav.ends = vec![up(100.0), up(700.0)];
    w.app.nav_test();
    assert!(matches!(w.app.ui.nav.route, Some(Some(_))), "{}", w.app.ui.status);
    w.app.nav_gravity(VOLUME, 0);
    assert!(w.app.ui.nav.gravity.is_empty());
    // One gravity in front at a time: that shown, or a chosen node's.
    use crate::nav_ui::{Facing, Pick};
    assert_eq!(w.app.ui.nav.facing, Facing::One(0));
    let over = w.app.nav_doc().meshes[0].nodes[0].id.clone();
    w.app.ui.nav.picked = vec![Pick::Dot(over)];
    w.settle();
    assert_eq!(w.app.ui.nav.facing, Facing::One(1));
    assert!(!w.app.ui.nav.facing.has(0) && Facing::All.has(0));
    // (Chosen by hand it stays, though the node is chosen still.)
    w.app.ui.nav.facing = Facing::All;
    w.settle();
    assert_eq!(w.app.ui.nav.facing, Facing::All);
    // It is no longer wired: it cannot be shown turned.
    w.app.nav_gravity(VOLUME, 1);
    let has = w.app.nav_has();
    assert_eq!((has.volumes, has.turning), (1, 1));
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// A map with a monster in it and no navigation.
fn unscouted(tag: &str) -> Window {
    let w = Window::new(tag);
    let brush = |name: &str, pos: [f64; 3], size: [f64; 3]| format!(r#"{{"id": "{name}", "name": "{name}", "pos": {pos:?}, "size": {size:?}}}"#);
    let brushes = [brush("floor", [0.0, -16.0, 0.0], [1600.0, 32.0, 800.0]), brush("wall", [0.0, 128.0, -100.0], [32.0, 256.0, 600.0])];
    let things = [
        r#"{"type": "playerstart", "pos": [-500, 40, 0], "properties": {"type": "playerstart", "name": "start", "id": "t-start", "primary": true}}"#,
        r#"{"type": "monster", "pos": [500, 48, 0], "properties": {"type": "monster", "name": "m", "id": "m", "monster_type": "human", "non_hostile": true}}"#,
    ];
    std::fs::write(w.dir.join("maps/way.json"), format!(r#"{{"version": 5, "brushes": [{}], "things": [{}]}}"#, brushes.join(","), things.join(","))).unwrap();
    w.restart()
}

/// The meshes of the map once the scout that nobody sent is back.
fn came(a: &mut App) -> Vec<fio_nav::Mesh> {
    let begun = std::time::Instant::now();
    while a.ui.nav.itself.is_out() && begun.elapsed().as_secs() < 60 {
        a.nav_itself_see();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    a.ed.navigation.as_ref().map(|n| n.meshes.clone()).unwrap_or_default()
}

/// Play begins at once on a map without navigation, and the mesh is used and
/// kept when it is there: scouted, no undo step, and nothing to save.
#[test]
fn play_scouts_a_map_that_has_no_mesh() {
    use crate::nav_itself::When;
    let mut w = unscouted("itself");
    let a = &mut w.app;
    // Not where a play is measured, nor when it is switched off.
    a.toggle_play();
    assert!(came(a).is_empty());
    a.toggle_play();
    a.ui.nav.itself.when = When::Beside;
    a.ui.settings.save_scout_in_play(false).unwrap();
    a.toggle_play();
    assert!(came(a).is_empty());
    a.toggle_play();
    a.ui.settings.save_scout_in_play(true).unwrap();

    let steps = a.ed.history.undo_len();
    a.toggle_play();
    assert!(a.playing() && a.ui.nav.itself.is_out());
    a.cmd_nav_show("walkers");
    assert!(!a.ui.nav.show.on, "it is not there yet");
    let meshes = came(a);
    assert_eq!(meshes.len(), 1, "one for walkers: nobody flies");
    assert!(meshes[0].scouted && !meshes[0].nodes.is_empty());
    let kept = a.session.as_mut().unwrap().capture_save(&a.ed.world, "maps/way.json", "now");
    assert!(fio_json::dumps_compact(&fio_json::Value::from(kept)).contains(&meshes[0].nodes[0].id), "a save has it");
    assert!(!a.nav_unsaved() && a.ed.history.undo_len() == steps);
    a.cmd_nav_show("walkers");
    assert!(a.ui.nav.show.on, "it can be shown in this very play");
    a.toggle_play();
    assert_eq!(a.nav_doc().meshes, meshes, "it stays with the map");
    // The next play has it from the start; and it is saved with the map.
    a.toggle_play();
    assert!(came(a) == meshes);
    a.toggle_play();
    a.edit_now(Command::Save);
    let path = a.ed.path.clone().unwrap();
    assert_eq!(fio_nav::load(&w.dir, &path).unwrap().unwrap().meshes, meshes);

    // The map is another: it is made anew. Until it is changed by hand.
    let a = &mut w.app;
    let wall = a.ed.world.lookup_id("wall").unwrap();
    a.edit_now(Command::RemoveObjects { label: "Delete".into(), objects: vec![wall] });
    a.toggle_play();
    let anew = came(a);
    assert!(anew.len() == 1 && anew[0].id == meshes[0].id && anew[0].stamp != meshes[0].stamp);
    a.toggle_play();
    assert!(a.nav_edit("Move node", 0, |nav| {
        nav.meshes[0].nodes[0].pos[0] += 1.0;
        true
    }));
    assert!(!a.nav_doc().meshes[0].scouted && a.ui.status.contains("ordinary mesh"), "{}", a.ui.status);
    let own = a.nav_doc();
    a.ed.apply(&Command::Undo);
    assert!(a.nav_doc().meshes[0].scouted, "one step takes both back");
    a.ed.apply(&Command::Redo);
    a.toggle_play();
    came(a);
    a.toggle_play();
    assert_eq!(a.nav_doc(), own);
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// Where the same play is wanted each time, it is there before the first tick.
#[test]
fn it_can_be_there_before_the_first_tick() {
    let mut w = unscouted("first");
    w.app.ui.nav.itself.when = crate::nav_itself::When::First;
    w.app.toggle_play();
    assert_eq!(w.app.session.as_ref().unwrap().ticks, 0);
    assert!(!w.app.ui.nav.itself.is_out() && w.app.nav_doc().meshes[0].scouted);
    w.app.toggle_play();
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// Promote takes the mark off, in one step; when the map changes after that
/// it is said, and a second mesh can be scouted beside it.
#[test]
fn a_scouted_mesh_is_promoted() {
    let mut w = unscouted("promote");
    w.app.open_navigation(true);
    w.settle();
    w.app.nav_scout(false);
    scouted(&mut w);
    let made = w.app.nav_doc().meshes[0].clone();
    assert!(made.scouted && !made.stamp.is_empty());
    // Sent again over the same map: it is the same.
    w.app.nav_scout(false);
    scouted(&mut w);
    assert_eq!(w.app.nav_doc().meshes, [made.clone()]);
    w.click("promote");
    let own = w.app.nav_doc().meshes[0].clone();
    assert_eq!(own, fio_nav::Mesh { scouted: false, ..made.clone() });
    w.settle();
    assert!(w.place("promote").is_none() && w.place("scout again").is_none(), "the map is as it was");
    w.app.ed.apply(&Command::Undo);
    assert!(w.app.nav_doc().meshes[0].scouted);
    w.app.ed.apply(&Command::Redo);

    let wall = w.app.ed.world.lookup_id("wall").unwrap();
    w.app.edit_now(Command::RemoveObjects { label: "Delete".into(), objects: vec![wall] });
    w.click("scout again");
    scouted(&mut w);
    let doc = w.app.nav_doc();
    assert_eq!((doc.meshes.len(), &doc.meshes[0]), (2, &own));
    assert!(doc.meshes[1].scouted && doc.meshes[1].name == "Walkers (scouted)" && !doc.meshes[1].nodes.is_empty());
    let _ = std::fs::remove_dir_all(&w.dir);
}

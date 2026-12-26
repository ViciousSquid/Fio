//! Save games as the console and the pause menu run them, in a window-less
//! app: what they say (Python's text), what they write and what they bring
//! back. The state itself is `fio-diff`'s `savegame` tests' business.

use crate::ui::Dialog;
use crate::{headless_app, App};
use fio_app::console::Entry;
use fio_app::pause_menu::{Act, PageKind};
use fio_editor::Editor;
use fio_json::Value;
use std::path::PathBuf;

const MAP: &str = r#"{
  "brushes": [
    {"id": "b-floor", "name": "floor", "pos": [0, -32, 0], "size": [2048, 64, 2048]},
    {"id": "b-wall", "name": "wall", "pos": [300, 64, 0], "size": [64, 128, 64]}
  ],
  "things": [
    {"type": "playerstart", "pos": [0, 40, 300], "properties": {"name": "start", "id": "t-start"}},
    {"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "t-lamp", "intensity": 1.0}}
  ]
}"#;

/// A project of its own with `maps/one.json`, open in the editor.
fn app(tag: &str) -> App {
    let root = std::env::temp_dir().join(format!("fio-saves-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("maps")).unwrap();
    std::fs::write(root.join("maps/one.json"), MAP).unwrap();
    std::fs::write(root.join("maps/two.json"), MAP.replace("b-", "c-").replace("t-", "u-")).unwrap();
    headless_app(open(&root.join("maps/one.json")), root)
}

fn open(path: &std::path::Path) -> Editor {
    let project = fio_sim::assets::default_project_root();
    let cx = fio_entities::EntityContext::deterministic();
    Editor::open(path, fio_editor::default_registry(Some(&project)), cx).unwrap()
}

/// Run `line` and every job it starts; what was said.
fn run(a: &mut App, line: &str) -> Vec<String> {
    said(a, |a| a.console_submit(line))
}

fn said(a: &mut App, f: impl FnOnce(&mut App)) -> Vec<String> {
    let before = a.ui.console.entries().len();
    f(a);
    a.poll_saves(true);
    a.ui.console.entries().iter().skip(before).filter(|e| !matches!(e, Entry::Echo(_))).map(Entry::plain).collect()
}

/// Lines without the toasts.
fn has(lines: &[String], want: &str) {
    assert!(lines.iter().any(|l| l == want), "no {want:?} in {lines:#?}");
}

fn file(a: &App, name: &str) -> PathBuf {
    a.root.join("saves").join(name)
}

fn saved(a: &App, name: &str) -> fio_json::Map {
    fio_format::savegame::read(file(a, name)).unwrap()
}

fn intensity(a: &mut App) -> String {
    run(a, "get lamp intensity").pop().unwrap()
}

fn mode(a: &mut App, mode: &str) {
    a.ui.settings.save_key("Settings", "save_mode", mode).unwrap();
}

/// What the map's logic runs.
fn from_map(a: &mut App, lines: &[&str]) -> Vec<String> {
    let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    said(a, |a| {
        a.session.as_mut().unwrap().gameplay.state.console_commands.extend(lines);
        a.run_map_commands();
        // (On a slow disk a frame's time is over before all of them.)
        for _ in 0..200 {
            if a.session.as_ref().is_none_or(|s| s.gameplay.state.console_commands.is_empty()) {
                break;
            }
            a.poll_saves(true);
            a.run_map_commands();
        }
    })
}

#[test]
fn a_quicksave_comes_back_and_stop_gives_the_map_back() {
    let mut a = app("quick");
    let authored = fio_json::dumps_compact(&a.ed.level_data());
    assert_eq!(run(&mut a, "save"), ["[Error] save: enter Play Mode first (nothing to save in the editor)."]);
    assert_eq!(run(&mut a, "load"), ["[Error] load: save not found: quicksave.fiosave"]);
    a.toggle_play();
    let was = intensity(&mut a);
    has(&run(&mut a, "qs"), "[Info] Saved play session to 'quicksave.fiosave' (full)");
    assert_eq!(saved(&a, "quicksave.fiosave").get("map").and_then(Value::as_str), Some("one.json"));
    run(&mut a, "set lamp intensity 7");
    assert_ne!(intensity(&mut a), was);
    has(&run(&mut a, "ql"), "[Info] Loaded play session from 'quicksave.fiosave'");
    assert_eq!(intensity(&mut a), was);
    a.toggle_play();
    assert_eq!(fio_json::dumps_compact(&a.ed.level_data()), authored);
}

/// Only the last part of a name counts, and the extension is added once.
#[test]
fn a_name_stays_in_the_saves_folder() {
    let mut a = app("names");
    a.toggle_play();
    has(&run(&mut a, "save ../../evil"), "[Info] Saved play session to 'evil.fiosave' (full)");
    has(&run(&mut a, "savegame b.FIOSAVE"), "[Info] Saved play session to 'b.FIOSAVE' (full)");
    assert!(file(&a, "evil.fiosave").is_file() && file(&a, "b.FIOSAVE").is_file());
}

/// A file that cannot be written or read: said, the session as it was.
#[test]
fn what_goes_wrong_is_said() {
    let mut a = app("wrong");
    a.toggle_play();
    std::fs::create_dir_all(file(&a, "dir.fiosave")).unwrap();
    let lines = run(&mut a, "save dir");
    assert!(lines.len() == 1 && lines[0].starts_with("[Error] Save failed: "), "{lines:?}");
    std::fs::write(file(&a, "bad.fiosave"), "{\"fio_savegame\": tru").unwrap();
    std::fs::write(file(&a, "new.fiosave"), r#"{"fio_savegame": true, "save_version": 99}"#).unwrap();
    run(&mut a, "set lamp intensity 7");
    let before = intensity(&mut a);
    for name in ["bad", "new"] {
        let lines = run(&mut a, &format!("load {name}"));
        assert!(lines.len() == 1 && lines[0].starts_with("[Error] Load failed: "), "{lines:?}");
    }
    assert_eq!(intensity(&mut a), before);
    a.toggle_play();
    let lines = run(&mut a, "load bad");
    assert!(lines.len() == 1 && lines[0].starts_with("[Error] load failed: "), "{lines:?}");
    assert!(!a.playing());
}

/// A map's saves are its own, and no more than sixteen.
#[test]
fn map_logic_keeps_to_its_own_slots() {
    let mut a = app("maplogic");
    a.toggle_play();
    let own = a.map_prefix();
    let hash = own.strip_prefix("loose-one-").and_then(|h| h.strip_suffix('-')).unwrap();
    assert!(hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()), "{own}");
    run(&mut a, "qs");
    let mine = std::fs::read(file(&a, "quicksave.fiosave")).unwrap();
    has(&from_map(&mut a, &["quicksave"]), &format!("[Info] Saved play session to '{own}quicksave.fiosave' (full)"));
    assert_eq!(std::fs::read(file(&a, "quicksave.fiosave")).unwrap(), mine);
    assert_eq!(from_map(&mut a, &["load mine"]), [format!("[Error] load: save not found: {own}mine.fiosave")]);
    // All asked at once: those still being written count.
    let names: Vec<String> = (0..16).map(|i| format!("save s{i}")).collect();
    let lines = from_map(&mut a, &names.iter().map(String::as_str).collect::<Vec<_>>());
    has(&lines, "[Error] save: this map already keeps 16 saves; 's15' was not written.");
    has(&from_map(&mut a, &["save s3.fiosave"]), &format!("[Info] Saved play session to '{own}s3.fiosave' (full)"));
    assert!(!file(&a, &format!("{own}s15.fiosave")).exists());
}

/// Commands queued together run in order: the load waits for the save, and
/// what follows the load acts on the session it brought back.
#[test]
fn commands_after_a_load_wait_for_it() {
    let mut a = app("order");
    a.toggle_play();
    let was = intensity(&mut a);
    from_map(&mut a, &["save here", "set lamp intensity 7", "load here"]);
    assert_eq!(intensity(&mut a), was);
    from_map(&mut a, &["load here", "set lamp intensity 9"]);
    assert_ne!(intensity(&mut a), was);
    // Stopping first drops the load.
    let here = format!("load {}here", a.map_prefix());
    a.console_submit(&here);
    a.toggle_play();
    a.poll_saves(true);
    assert!(!a.playing() && !a.load_pending());
}

/// The same when a frame's time is over between the two, as on a slow disk:
/// what follows the load is still there, and acts on what it brought back.
#[test]
fn commands_left_for_the_next_frame_outlive_a_load() {
    let mut a = app("order_slow");
    a.toggle_play();
    let was = intensity(&mut a);
    from_map(&mut a, &["save here"]);
    let state = &mut a.session.as_mut().unwrap().gameplay.state;
    state.console_commands.push("load here".into());
    a.run_map_commands();
    // (As `run_map_commands` leaves them when its time is over.)
    let s = a.session.as_mut().unwrap();
    s.gameplay.state.console_commands.push("set lamp intensity 9".into());
    s.gameplay.state.commands_due = 1;
    s.gameplay.state.commands_held = (s.ticks, 0);
    a.poll_saves(true);
    a.run_map_commands();
    a.poll_saves(true);
    assert_ne!(intensity(&mut a), was);
}

/// A flood of a map's commands that a frame has no time for: no tick goes
/// before those still to be run.
#[test]
fn no_tick_goes_before_commands_still_to_be_run() {
    let mut a = app("flood");
    a.toggle_play();
    for many in [5_000, 50_000, 500_000] {
        let s = a.session.as_mut().unwrap();
        s.gameplay.state.console_commands = vec!["help".into(); many];
        s.advance_to_commands(&mut a.ed.world, 3.0 / 60.0 + 1e-6, Default::default());
        assert!(s.unfinished(), "it stopped for the commands");
        let was = s.ticks;
        a.finish_ticks();
        let s = a.session.as_ref().unwrap();
        if s.gameplay.state.commands_due > 0 {
            assert_eq!(s.ticks, was);
            return;
        }
    }
    panic!("no flood was enough");
}

/// From the editor: the save's map is opened (after the unsaved changes are
/// asked about), Play starts and the save goes in.
#[test]
fn a_load_from_the_editor_opens_the_map() {
    let mut a = app("editor");
    a.toggle_play();
    run(&mut a, "set lamp intensity 7");
    let was = intensity(&mut a);
    run(&mut a, "save x");
    a.toggle_play();
    let two = a.root.join("maps/two.json");
    a.ed = open(&two);
    has(&run(&mut a, "load x"), "[Info] Loaded play session from 'x.fiosave'");
    assert!(a.playing() && a.ed.path.as_ref().unwrap().ends_with("one.json"));
    assert_eq!(intensity(&mut a), was);
    a.toggle_play();
    // Unsaved changes ask; the answer goes on with the load.
    run(&mut a, "set lamp intensity 3");
    assert!(a.ed.is_modified());
    run(&mut a, "load x");
    let Dialog::Unsaved(then) = std::mem::replace(&mut a.ui.dialog, Dialog::None) else { panic!("not asked") };
    assert!(!a.playing());
    a.proceed(then);
    a.poll_saves(true);
    assert!(a.playing());
    assert_eq!(intensity(&mut a), was);
    // A save of a map that is not there goes onto the open one, said so.
    a.toggle_play();
    let mut lost = saved(&a, "x.fiosave");
    lost.insert("map", Value::Str("../gone.json".into()));
    fio_format::savegame::write(file(&a, "lost.fiosave"), &lost).unwrap();
    has(
        &run(&mut a, "load lost"),
        "[Warning] load: map '../gone.json' not found; applying to the currently loaded world instead.",
    );
    assert!(a.playing());
}

/// `[Settings] save_mode`, and a delta of another map: refused in Play,
/// asked about from the editor.
#[test]
fn a_delta_of_another_map_asks_before_it_is_forced() {
    let mut a = app("delta");
    mode(&mut a, "both");
    a.toggle_play();
    has(&run(&mut a, "save b"), "[Info] Saved play session to 'b.fiosave' (both)");
    mode(&mut a, "delta");
    run(&mut a, "set lamp intensity 7");
    let was = intensity(&mut a);
    has(&run(&mut a, "save d"), "[Info] Saved play session to 'd.fiosave' (delta)");
    assert!(saved(&a, "d.fiosave").get("level").is_none());
    has(&run(&mut a, "load d"), "[Info] Loaded play session from 'd.fiosave'");
    assert_eq!(intensity(&mut a), was);
    a.toggle_play();
    let refusal = "[Error] Load failed: this delta save was made on a different base map ('one.json'); \
                   load that map first, or use a full/both save";
    // On another map, in Play.
    a.ed = open(&a.root.join("maps/two.json"));
    a.toggle_play();
    has(&run(&mut a, "load d"), refusal);
    a.toggle_play();
    // From the editor, its own map gone.
    std::fs::remove_file(a.root.join("maps/one.json")).unwrap();
    for yes in [false, true] {
        run(&mut a, "load d");
        let Dialog::ForceDelta(save, why) = std::mem::replace(&mut a.ui.dialog, Dialog::None) else {
            panic!("not asked")
        };
        let lines = said(&mut a, |a| a.force_delta(save, why, yes));
        has(
            &lines,
            if yes {
                "[Info] Loaded play session from 'd.fiosave' — forced delta onto the current map (missing entities skipped)"
            } else {
                refusal
            },
        );
        assert!(a.playing());
        a.toggle_play();
    }
}

/// The pause menu's slots: their labels, what they write, and that a load
/// closes the menu.
#[test]
fn the_pause_menus_slots() {
    let mut a = app("slots");
    a.toggle_play();
    let was = intensity(&mut a);
    a.pause = Some(fio_app::pause_menu::PauseMenu::new(a.slots_page(true)));
    let page = a.slots_page(false);
    a.pause.as_mut().unwrap().push(page);
    let rows = |a: &App| -> Vec<(String, bool)> {
        a.pause.as_ref().unwrap().page().items.iter().map(|i| (i.label.clone(), i.enabled)).collect()
    };
    assert_eq!(rows(&a)[1], ("Slot 2    Empty".to_string(), false));
    // (Three and Back: Multiplayer's own is only there while that is played.)
    assert_eq!(rows(&a).len(), 4);
    a.pause.as_mut().unwrap().back();
    a.pause_act(Act::Open(PageKind::Save));
    a.pause.as_mut().unwrap().select(1);
    said(&mut a, |a| a.pause_act(Act::SaveSlot(2)));
    let m = a.pause.as_ref().unwrap();
    assert_eq!((m.notice.as_str(), m.selected()), ("Saved to Slot 2", 1));
    let row = rows(&a)[1].0.clone();
    assert!(row.starts_with("Slot 2    ") && row.contains(':') && !row.contains("Empty"), "{row}");
    run(&mut a, "set lamp intensity 7");
    a.pause.as_mut().unwrap().back();
    a.pause_act(Act::Open(PageKind::Load));
    assert!(rows(&a)[1].1 && !rows(&a)[0].1);
    said(&mut a, |a| a.pause_act(Act::LoadSlot(2)));
    assert!(a.pause.is_none());
    assert_eq!(intensity(&mut a), was);
    // A slot that cannot be read: the menu stays, and says so.
    std::fs::write(file(&a, "slot2.fiosave"), "no").unwrap();
    a.pause = Some(fio_app::pause_menu::PauseMenu::new(a.slots_page(false)));
    a.pause_act(Act::Open(PageKind::Load));
    said(&mut a, |a| a.pause_act(Act::LoadSlot(2)));
    assert_eq!(a.pause.as_ref().unwrap().notice, "Load failed (see the console)");
}

/// Closing Fio right after a save still writes it.
#[test]
fn a_save_under_way_is_written_before_fio_closes() {
    let mut a = app("close");
    a.toggle_play();
    a.console_submit("save last");
    let path = file(&a, "last.fiosave");
    drop(a);
    assert!(fio_format::savegame::read(path).is_ok());
}

/// A brush of a visgroup is hollowed: its walls are in the group, what is
/// wired to the group reaches them all, and saving (or undo) keeps it so.
#[test]
fn the_pieces_of_a_cut_brush_stay_in_its_visgroup() {
    let mut a = app("pieces");
    let wall = a.ed.world.brushes.handle(1);
    let id = a.ed.world.brushes.ids[1].to_string();
    a.ui.view_filters.add_visgroup("Room", vec![id]);
    a.write_view_filters();
    let members = |a: &App| {
        let groups = a.ed.world.level_value("visgroups").and_then(Value::as_array).unwrap();
        let n = groups[0].as_object().unwrap().get("ids").and_then(Value::as_array).unwrap().len();
        assert_eq!(a.ui.view_filters.visgroups[0].ids.len(), n, "the editor's own");
        n
    };
    assert_eq!(members(&a), 1);
    let walls = a.ed.hollow(wall, 8.0).unwrap();
    a.write_view_filters();
    assert!(walls > 1);
    assert_eq!(members(&a), walls);
    a.ed.undo();
    a.write_view_filters();
    assert_eq!(members(&a), 1);
}

#[test]
fn the_speeds_are_saved() {
    let mut a = app("speeds");
    a.toggle_play();
    let speeds = |a: &App| {
        let s = a.session.as_ref().unwrap();
        (s.world_speed, s.players.body.speed_scale)
    };
    run(&mut a, "speed world 2");
    run(&mut a, "speed !player 0.5");
    run(&mut a, "qs");
    run(&mut a, "speed world 1");
    run(&mut a, "speed !player 1");
    run(&mut a, "ql");
    assert_eq!(speeds(&a), (2.0, 0.5));
}

/// Two maps of one name, in two folders, have each their own slots; what was
/// saved when they shared them is still found, and stays as it was.
#[test]
fn maps_of_one_name_do_not_share_their_slots() {
    let mut a = app("samename");
    let other = a.root.join("maps/far/one.json");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&other, MAP).unwrap();
    let to = |a: &mut App, path: &std::path::Path| {
        if a.playing() {
            a.toggle_play();
        }
        a.ed = open(path);
        a.after_load();
        a.toggle_play();
    };
    let here = a.root.join("maps/one.json");
    to(&mut a, &here);
    let was = intensity(&mut a);
    // From before: both read it.
    run(&mut a, "set lamp intensity 7");
    let seven = intensity(&mut a);
    run(&mut a, "save map-one-x");
    let old = std::fs::read(file(&a, "map-one-x.fiosave")).unwrap();
    for path in [&other, &here] {
        to(&mut a, path);
        assert_eq!(intensity(&mut a), was);
        has(&from_map(&mut a, &["load x"]), "[Info] Loaded play session from 'map-one-x.fiosave'");
        assert_eq!(intensity(&mut a), seven);
    }
    // Each saves its own, and the old one stays.
    from_map(&mut a, &["set lamp intensity 3", "save x"]);
    let three = intensity(&mut a);
    to(&mut a, &other);
    has(&from_map(&mut a, &["load x"]), "[Info] Loaded play session from 'map-one-x.fiosave'");
    from_map(&mut a, &["set lamp intensity 5", "save x"]);
    let five = intensity(&mut a);
    for (path, its) in [(&here, &three), (&other, &five)] {
        to(&mut a, path);
        from_map(&mut a, &["load x"]);
        assert_eq!(&intensity(&mut a), its);
    }
    assert_eq!(std::fs::read(file(&a, "map-one-x.fiosave")).unwrap(), old);
    assert_eq!(std::fs::read_dir(a.root.join("saves")).unwrap().count(), 3);
    // The project's folder may move.
    let moved = a.root.with_extension("moved");
    let _ = std::fs::remove_dir_all(&moved);
    a.toggle_play();
    std::fs::rename(&a.root, &moved).unwrap();
    let mut a = headless_app(open(&moved.join("maps/one.json")), moved);
    a.toggle_play();
    from_map(&mut a, &["load x"]);
    assert_eq!(intensity(&mut a), three);
}

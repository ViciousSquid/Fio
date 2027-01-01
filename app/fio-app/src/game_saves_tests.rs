//! A game's own saves reach across its worlds, and its Quit asks first.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::play_ui::ASK_AGAIN;
use crate::{headless_app, App};
use fio_app::pause_menu::Act;
use fio_editor::Editor;
use fio_format::package_export::Progress;
use fio_json::Value;
use fio_sim::io_host::LevelChange;
use winit::keyboard::KeyCode;

/// A world of two lamps' width; `n` tells its ids from another's.
fn map(n: u32, to: &str) -> String {
    format!(
        r#"{{"brushes": [{{"id": "0000000{n}-0000-4000-8000-000000000001", "name": "floor", "pos": [0, -32, 0], "size": [2048, 64, 2048]}}], "things": [
        {{"type": "playerstart", "pos": [0, 40, 0], "properties": {{"type": "playerstart", "name": "start", "id": "0000000{n}-0000-4000-8000-000000000002"}}}},
        {{"type": "light", "pos": [0, 100, 0], "properties": {{"type": "light", "name": "lamp{n}", "id": "0000000{n}-0000-4000-8000-000000000003", "intensity": 1.0}}}},
        {{"type": "level_changer", "pos": [500, 40, 0], "properties": {{"type": "level_changer", "name": "on", "id": "0000000{n}-0000-4000-8000-000000000004", "target_map": "{to}"}}}}]}}"#
    )
}

fn open(path: &Path) -> Editor {
    Editor::open(path, fio_editor::default_registry(None), crate::new_context()).unwrap()
}

/// A project of two worlds, one in a folder below `maps`; with code of its
/// own it is a game.
fn project(tag: &str, code: bool) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-game-saves-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps/far")).unwrap();
    std::fs::write(dir.join("maps/one.json"), map(1, "maps/far/two.json")).unwrap();
    std::fs::write(dir.join("maps/far/two.json"), map(2, "maps/one.json")).unwrap();
    if code {
        std::fs::create_dir_all(dir.join("game")).unwrap();
        std::fs::write(dir.join(fio_game::CODE_PATH), b"\0asm\x01\0\0\0").unwrap();
    }
    dir
}

fn app(tag: &str, code: bool) -> App {
    let dir = project(tag, code);
    let mut a = headless_app(open(&dir.join("maps/one.json")), dir);
    a.toggle_play();
    a
}

/// What map logic or a game's code runs; what was said.
fn from_map(a: &mut App, lines: &[&str]) -> Vec<String> {
    let before = a.ui.console.entries().len();
    a.session.as_mut().unwrap().gameplay.state.console_commands.extend(lines.iter().map(|l| l.to_string()));
    a.run_map_commands();
    a.poll_saves(true);
    // (On a slow disk a frame's time is over before all of them.)
    for _ in 0..200 {
        if a.session.as_ref().is_none_or(|s| s.gameplay.state.console_commands.is_empty()) {
            break;
        }
        a.run_map_commands();
        a.poll_saves(true);
    }
    a.ui.console.entries().iter().skip(before).map(|e| e.plain()).collect()
}

fn go(a: &mut App, map: &str) {
    let change = LevelChange { target_map: Some(map.into()), destination_spawn: String::new(), generate: false, generator_params: None };
    a.follow_level_change(change);
    assert!(a.playing(), "{}", a.ui.status);
}

fn prop(a: &App, name: &str, key: &str) -> Option<f64> {
    let row = (0..a.ed.world.things.len()).find(|r| a.ed.world.things.props[*r].get("name").and_then(Value::as_str) == Some(name))?;
    a.ed.world.things.props[row].get(key)?.as_f64()
}

fn files(a: &App) -> Vec<String> {
    let mut all: Vec<String> =
        std::fs::read_dir(a.root.join("saves")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    all.sort();
    all
}

fn has(lines: &[String], want: &str) {
    assert!(lines.iter().any(|l| l.contains(want)), "no {want:?} in {lines:#?}");
}

/// Saved in one world, loaded in the other, both ways; the commands after
/// the load act on the world gone to.
fn there_and_back(a: &mut App) {
    from_map(a, &["set lamp1 intensity 7", "save trip"]);
    go(a, "maps/far/two.json");
    assert_eq!(prop(a, "lamp1", "intensity"), None);
    from_map(a, &["set lamp2 intensity 5", "quicksave"]);
    let lines = from_map(a, &["load trip", "set lamp1 name lampion"]);
    has(&lines, "Loaded play session from 'game-");
    assert!(a.playing());
    assert_eq!((prop(a, "lampion", "intensity"), a.world_name().as_str()), (Some(7.0), "one.json"));
    // In its own world it is as it always was.
    from_map(a, &["set lampion intensity 9", "load trip"]);
    assert_eq!(prop(a, "lamp1", "intensity"), Some(7.0));
    from_map(a, &["quickload"]);
    assert_eq!((prop(a, "lamp2", "intensity"), a.world_name().as_str()), (Some(5.0), "far/two.json"));
}

#[test]
fn a_projects_game_saves_across_its_worlds() {
    for mode in ["full", "delta", "both"] {
        let mut a = app(mode, true);
        a.ui.settings.save_key("Settings", "save_mode", mode).unwrap();
        there_and_back(&mut a);
        // Stop gives the world open now, as authored.
        a.toggle_play();
        assert_eq!(prop(&a, "lamp2", "intensity"), Some(1.0));
        assert!(!a.ed.is_modified());
    }
}

/// Unsaved work is not lost to a game that goes to another world, and a
/// second player goes along.
#[test]
fn going_to_a_save_keeps_the_edits_and_the_second_player() {
    let mut a = app("edits", true);
    from_map(&mut a, &["save x"]);
    a.toggle_play();
    a.ed = open(&a.root.join("maps/far/two.json"));
    a.console_submit("spawn light");
    assert!(a.ed.is_modified());
    a.toggle_play();
    // (Kept as the code began too: here it is about the load.)
    std::fs::remove_file(a.autosave.path(&a.root, a.ed.path.as_deref())).unwrap();
    a.toggle_split_screen();
    let count = |a: &App| std::fs::read_dir(a.root.join("maps")).unwrap().count();
    let before = count(&a);
    has(&from_map(&mut a, &["load x"]), "Loaded play session");
    assert_eq!((count(&a), a.world_name().as_str()), (before + 1, "one.json"));
    assert_eq!(a.session.as_ref().unwrap().players.len(), 2);
}

#[test]
fn a_package_saves_across_its_worlds_and_after_an_update() {
    let dir = project("package", false);
    let pack = |file: &str, title: &str, version: &str| {
        let mut meta = fio_json::Map::new();
        for (k, v) in [("title", title), ("author", "Ann"), ("version", version)] {
            meta.insert(k, Value::Str(v.into()));
        }
        let file = dir.join(file);
        crate::packages_ui::export(&dir, &file, &meta, &dir.join("maps/one.json"), &[], &Progress::default(), None).unwrap();
        file
    };
    let (first, second, other) = (pack("a.fiopak", "Lost Hills", "1.0"), pack("b.fiopak", "Lost Hills", "2.0"), pack("c.fiopak", "Found Hills", "1.0"));
    let away = dir.join("away");
    std::fs::create_dir_all(away.join("maps")).unwrap();
    let player = || {
        let ed = Editor::new_map(fio_editor::default_registry(None), crate::new_context()).unwrap();
        headless_app(ed, away.clone())
    };
    let play = |file: &Path| {
        let mut a = player();
        a.play_package(file);
        a.toggle_play();
        assert!(a.package.is_some() && a.playing(), "{}", a.ui.status);
        a
    };
    let mut a = play(&first);
    there_and_back(&mut a);
    let kept = files(&a);
    assert!(kept.len() == 2 && kept.iter().all(|f| f.starts_with("game-Lost_Hills-")), "{kept:?}");
    let mut b = play(&second);
    has(&from_map(&mut b, &["quickload"]), "Loaded play session");
    assert_eq!(b.world_name(), "far/two.json");
    assert!(b.package.is_some());
    // Another game has none of them.
    let mut c = play(&other);
    has(&from_map(&mut c, &["load trip"]), "load: save not found: game-Found_Hills-");
    // The person's own Load goes to the world too, and from the editor.
    b.console_submit("save mine");
    b.poll_saves(true);
    go(&mut b, "maps/one.json");
    b.console_submit("load mine");
    b.poll_saves(true);
    assert_eq!(b.world_name(), "far/two.json");
    go(&mut b, "maps/one.json");
    b.toggle_play();
    b.console_submit("load mine");
    b.poll_saves(true);
    assert!(b.playing() && b.world_name() == "far/two.json" && b.package.is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_game_reaches_its_own_saves_alone() {
    let mut a = app("own", true);
    a.console_submit("save mine");
    a.poll_saves(true);
    has(&from_map(&mut a, &["load mine"]), "load: save not found: game-");
    // Names are made safe.
    from_map(&mut a, &["save ../../a:b*"]);
    let slot = files(&a).into_iter().find(|f| f.starts_with("game-")).unwrap();
    assert!(slot.ends_with("-a_b_.fiosave"), "{slot}");
    // One whose world is none of this game's.
    let path = a.root.join("saves").join(&slot);
    let mut save = fio_format::savegame::read(&path).unwrap();
    for map in ["elsewhere.json", "../maps/one.json", ""] {
        save.insert("map", Value::Str(map.into()));
        fio_format::savegame::write(&path, &save).unwrap();
        has(&from_map(&mut a, &["set lamp1 intensity 3", "load ../../a:b*"]), "was not made in a world of this game");
        assert_eq!(prop(&a, "lamp1", "intensity"), Some(3.0));
    }
    // A world that is no map leaves Play where it is.
    std::fs::write(a.root.join("maps/bad.json"), "{").unwrap();
    save.insert("map", Value::Str("bad.json".into()));
    fio_format::savegame::write(&path, &save).unwrap();
    has(&from_map(&mut a, &["load a:b*"]), "Failed to load world");
    assert!(a.playing() && a.world_name() == "one.json");
}

#[test]
fn a_game_keeps_thirty_two_saves() {
    let mut a = app("many", true);
    let names: Vec<String> = (0..33).map(|i| format!("save s{i}")).collect();
    let lines = from_map(&mut a, &names.iter().map(String::as_str).collect::<Vec<_>>());
    has(&lines, "save: this game already keeps 32 saves; 's32' was not written.");
    // In whichever world; one it has may be written again.
    go(&mut a, "maps/far/two.json");
    has(&from_map(&mut a, &["save new"]), "already keeps 32 saves");
    has(&from_map(&mut a, &["save s3"]), "Saved play session");
    assert_eq!(files(&a).len(), 32);
}

/// Slots from before the game had its own are found, if they are this
/// world's; a map that is no game goes on as it did.
#[test]
fn a_maps_old_slots_are_still_found() {
    let mut a = app("old", false);
    from_map(&mut a, &["set lamp1 intensity 7", "save x"]);
    let slot = format!("{}x.fiosave", a.map_prefix());
    assert_eq!(files(&a), [slot.clone()]);
    std::fs::create_dir_all(a.root.join("game")).unwrap();
    std::fs::write(a.root.join(fio_game::CODE_PATH), b"\0asm\x01\0\0\0").unwrap();
    from_map(&mut a, &["set lamp1 intensity 2"]);
    has(&from_map(&mut a, &["load x"]), &format!("Loaded play session from '{slot}'"));
    assert_eq!(prop(&a, "lamp1", "intensity"), Some(7.0));
    // By the name they had before that.
    std::fs::rename(a.root.join("saves").join(&slot), a.root.join("saves/map-one-x.fiosave")).unwrap();
    from_map(&mut a, &["set lamp1 intensity 2"]);
    has(&from_map(&mut a, &["load x"]), "Loaded play session from 'map-one-x.fiosave'");
    assert_eq!(prop(&a, "lamp1", "intensity"), Some(7.0));
    // Another game's map of the same name.
    let old = a.root.join("saves/map-one-x.fiosave");
    let mine = std::fs::read_to_string(&old).unwrap();
    std::fs::write(&old, mine.replace("00000001-0000", "00000009-0000")).unwrap();
    has(&from_map(&mut a, &["load x"]), "was made in another game's world");
    // Its own comes first once there is one.
    from_map(&mut a, &["save x"]);
    has(&from_map(&mut a, &["load x"]), "Loaded play session from 'game-");
}

const QUESTION: &str = "Quit game and return to editor?";

fn asked(a: &App) -> bool {
    a.pause.as_ref().is_some_and(|m| m.page().title == QUESTION)
}

#[test]
fn quitgame_asks_and_yes_stops_play() {
    for kiosk in [false, true] {
        let mut a = app(if kiosk { "quit-kiosk" } else { "quit" }, true);
        if kiosk {
            a.enter_kiosk();
        }
        from_map(&mut a, &["quitgame", "quitgame"]);
        assert!(asked(&a) && a.playing() && a.world_paused());
        assert_eq!(a.pause.as_ref().unwrap().depth(), 2, "one question");
        // A key held as it came up quits nothing: it begins on Back.
        assert_eq!(a.pause.as_ref().unwrap().item().act, Some(Act::Back));
        a.pause_key(KeyCode::ArrowUp, false);
        a.pause_key(KeyCode::Enter, false);
        assert!(!a.playing() && !a.kiosk.on && a.pause.is_none() && !a.ui.quit);
    }
}

/// Started for the game alone, Fio ends with it; not once F1 went to the
/// editor.
#[test]
fn a_game_alone_takes_fio_with_it() {
    for editor in [false, true] {
        let mut a = app(if editor { "alone-f1" } else { "alone" }, true);
        a.enter_kiosk();
        a.kiosk.alone = true;
        a.settle_kiosk();
        assert!(a.kiosk.alone && a.playing());
        if editor {
            a.exit_kiosk();
            a.settle_kiosk();
        }
        a.ask_quit_game();
        let asks = a.pause.as_ref().unwrap().page().title.clone();
        assert_eq!(asks == QUESTION, editor, "{asks}");
        assert_eq!(a.pause.as_ref().unwrap().item().act, Some(Act::QuitGame));
        a.pause_key(KeyCode::Enter, false);
        a.settle_kiosk();
        assert!(!a.playing() && a.ui.quit != editor);
        assert!(matches!(a.ui.dialog, crate::ui::Dialog::None), "nothing to save");
    }
}

#[test]
fn a_game_cannot_nag_to_quit_or_quit_by_itself() {
    let mut a = app("nag", true);
    has(&from_map(&mut a, &["quit"]), "'quit' cannot be run by map logic");
    assert!(!a.ui.quit && a.playing());
    from_map(&mut a, &["quitgame"]);
    a.pause_key(KeyCode::Escape, false);
    a.pause_key(KeyCode::Escape, false);
    assert!(a.pause.is_none() && a.playing());
    has(&from_map(&mut a, &["quitgame"]), "the player said No");
    assert!(from_map(&mut a, &["quitgame"]).is_empty() && a.pause.is_none());
    // Nor by going to another world first.
    go(&mut a, "maps/far/two.json");
    from_map(&mut a, &["quitgame"]);
    assert!(a.pause.is_none());
    // The person may, whenever.
    a.console_submit("quitgame");
    assert!(asked(&a));
    a.close_pause();
    // And the game again, after a while.
    a.pause_fx.no = Instant::now().checked_sub(ASK_AGAIN + Duration::from_secs(1)).map(|at| (at, false));
    a.ui.console_overlay = true;
    from_map(&mut a, &["quitgame"]);
    assert!(a.pause.is_none(), "not over what is being typed");
    a.ui.console_overlay = false;
    from_map(&mut a, &["quitgame"]);
    assert!(asked(&a));
    a.close_pause();
    a.toggle_play();
    a.console_submit("quitgame");
    assert!(a.pause.is_none() && !a.ui.quit);
}

/// A game that keeps some bytes, and tells those it is given back.
struct Keeps(Vec<u8>);

impl fio_game::Game for Keeps {
    fn start(&mut self, _: &mut dyn fio_game::Host) {}
    fn tick(&mut self, _: &mut dyn fio_game::Host, _: f64) {}
    fn event(&mut self, _: &mut dyn fio_game::Host, _: &fio_game::Event) {}
    fn before_hit(&mut self, hit: &fio_game::Hit) -> f64 {
        hit.damage
    }
    fn minds_hits(&self) -> bool {
        false
    }
    fn save(&mut self) -> Vec<u8> {
        self.0.clone()
    }
    fn load(&mut self, _: &mut dyn fio_game::Host, state: &[u8]) {
        self.0 = state.to_vec();
    }
    fn take_fault(&mut self) -> Option<String> {
        None
    }
    fn running(&self) -> bool {
        true
    }
}

/// What the game's code keeps is in the file, however it is saved.
#[test]
fn a_save_has_what_the_games_code_keeps() {
    for mode in ["full", "delta", "both"] {
        let mut a = app(&format!("keeps-{mode}"), true);
        a.ui.settings.save_key("Settings", "save_mode", mode).unwrap();
        let game = |a: &mut App, state: &[u8]| {
            let s = a.session.as_mut().unwrap();
            s.game = Some(Box::new(Keeps(state.to_vec())));
            s.tick_on(&mut a.ed.world);
        };
        game(&mut a, b"as it was");
        from_map(&mut a, &["save x"]);
        game(&mut a, b"later");
        has(&from_map(&mut a, &["load x"]), "Loaded play session");
        let s = a.session.as_mut().unwrap();
        s.tick_on(&mut a.ed.world);
        assert_eq!(s.game.as_mut().unwrap().save(), b"as it was", "{mode}");
    }
}

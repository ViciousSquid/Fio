//! What outlasts a session (`persistence.rs`): each App here is a Fio that
//! was started anew.

use std::path::{Path, PathBuf};

use fio_editor::Editor;
use fio_format::package_export::Progress;
use fio_json::{Map, Value};
use fio_logic::values::format_value;
use fio_sim::io_host::LevelChange;

use crate::persistence::{said_in, REMEMBERED};
use crate::{headless_app, App};

/// `n` as a UUID.
fn id(n: u32) -> String {
    format!("{n:08x}-0000-4000-8000-000000000000")
}

/// A LogicState: its UUID, name, store, and what else it says.
fn state(n: u32, name: &str, store: &str, more: &str) -> String {
    format!(
        r#", {{"type": "logic_state", "pos": [0, 0, 0], "properties": {{"type": "logic_state", "name": "{name}",
        "id": "{}", "store_name": "{store}", "initial_data": {{"n": 1}}{more}}}}}"#,
        id(n)
    )
}

const ON: &str = r#", "persistent": true"#;
const OFF: &str = r#", "persistent": false"#;

fn world(dir: &Path, map: &str, start: u32, states: &[String]) {
    let text = format!(
        r#"{{"brushes": [], "things": [{{"type": "playerstart", "pos": [0, 40, 0], "properties":
        {{"type": "playerstart", "name": "start", "id": "{}"}}}}{}]}}"#,
        id(start),
        states.concat()
    );
    std::fs::write(dir.join(format!("maps/{map}.json")), text).unwrap();
}

/// Two worlds. In `one` a store is ticked by one of two LogicStates, and so
/// is one of no name; `two` has the first store and says nothing of it, and
/// `off` has cleared the box.
fn project(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-persistence-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    let one = [
        state(1, "score", "Score", ON),
        state(2, "twin", "Score", ""),
        state(3, "own", "", ON),
        state(4, "passing", "Passing", ""),
    ];
    world(&dir, "one", 10, &one);
    world(&dir, "two", 20, &[state(21, "tally", "Score", "")]);
    world(&dir, "off", 30, &[state(31, "tally", "Score", OFF)]);
    dir
}

fn fio(dir: &Path, map: &str, restore: bool) -> App {
    let map = dir.join(format!("maps/{map}.json"));
    let ed = Editor::open(
        map,
        fio_editor::default_registry(None),
        crate::new_context(),
    );
    let mut a = headless_app(ed.unwrap(), dir.to_path_buf());
    a.ui.settings.prefs.restore_world = restore;
    a.toggle_play();
    assert!(a.playing(), "{}", a.ui.status);
    a
}

fn n(a: &App, name: &str) -> i64 {
    let things = &a.ed.world.things;
    let row = (0..things.len()).find(|&r| &*things.names[r] == name);
    let s = a.session.as_ref().expect("in Play");
    let held = s.logic_state(fio_world::ObjectRef::Thing(things.handle(row.unwrap())));
    format_value(held.unwrap().get("n").unwrap())
        .parse()
        .unwrap()
}

fn set(a: &mut App, name: &str, to: i64) {
    let s = a.session.as_mut().expect("in Play");
    s.fire_input(&mut a.ed.world, name, "SetValue", &format!("n={to}"));
    assert_eq!(n(a, name), to);
}

fn go(a: &mut App, map: &str) {
    a.follow_level_change(LevelChange {
        target_map: Some(format!("maps/{map}.json")),
        destination_spawn: String::new(),
        generate: false,
        generator_params: None,
    });
    assert!(a.playing(), "{}", a.ui.status);
}

/// The files kept, below `persistence`.
fn files(dir: &Path) -> Vec<String> {
    let all = std::fs::read_dir(dir.join("persistence"));
    let all = all.into_iter().flatten().flatten();
    let mut all: Vec<String> = all
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .collect();
    all.sort();
    all
}

fn file_of(n: u32) -> String {
    format!("{}.json", id(n))
}

#[test]
fn what_is_ticked_outlasts_fio_and_nothing_else_does() {
    let dir = project("ticked");
    let mut a = fio(&dir, "one", false);
    set(&mut a, "twin", 5);
    set(&mut a, "own", 6);
    set(&mut a, "passing", 7);
    assert_eq!(n(&a, "score"), 5, "in step");
    a.toggle_play();
    // Named by the LogicState that is ticked.
    assert_eq!(files(&dir), [file_of(1), file_of(3)]);
    let mut a = fio(&dir, "one", false);
    let all = ["score", "twin", "own", "passing"].map(|s| n(&a, s));
    assert_eq!(all, [5, 5, 6, 1]);
    set(&mut a, "score", 8);
    // Fio closes in the middle of it.
    a.persistence_at_close();
    drop(a);
    // Another world has the store by its name, and writes to the same file.
    let mut a = fio(&dir, "two", false);
    assert_eq!(n(&a, "tally"), 8);
    set(&mut a, "tally", 9);
    go(&mut a, "one");
    assert_eq!((n(&a, "score"), n(&a, "own")), (9, 6));
    set(&mut a, "score", 10);
    go(&mut a, "two");
    a.toggle_play();
    assert_eq!(files(&dir), [file_of(1), file_of(3)]);
    // One that cleared the box has no part in it.
    let mut a = fio(&dir, "off", false);
    assert_eq!(n(&a, "tally"), 1);
    set(&mut a, "tally", 50);
    a.toggle_play();
    assert_eq!(n(&fio(&dir, "one", false), "score"), 10);
    // Its file deleted, a store begins again; so it does if that is nonsense.
    std::fs::remove_file(dir.join("persistence").join(file_of(1))).unwrap();
    std::fs::write(dir.join("persistence").join(file_of(3)), "{\"state\"").unwrap();
    let a = fio(&dir, "one", false);
    assert_eq!((n(&a, "score"), n(&a, "own")), (1, 1));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_editor_begins_as_authored_while_it_restores_the_world() {
    let dir = project("authored");
    let mut a = fio(&dir, "one", true);
    set(&mut a, "score", 5);
    a.toggle_play();
    assert!(!dir.join("persistence").exists());
    let mut a = fio(&dir, "one", false);
    set(&mut a, "score", 6);
    a.toggle_play();
    let mut a = fio(&dir, "one", true);
    assert_eq!(n(&a, "score"), 1);
    set(&mut a, "score", 7);
    a.toggle_play();
    assert_eq!(n(&fio(&dir, "one", false), "score"), 6);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_logic_state_that_changed_stores_leaves_the_old_one_its_file() {
    let dir = project("renamed");
    let mut a = fio(&dir, "one", false);
    set(&mut a, "score", 5);
    a.toggle_play();
    world(&dir, "one", 10, &[state(1, "score", "Other", ON)]);
    let mut a = fio(&dir, "one", false);
    assert_eq!(n(&a, "score"), 1);
    set(&mut a, "score", 6);
    a.toggle_play();
    assert_eq!(files(&dir).len(), 3);
    let there = |map, name| n(&fio(&dir, map, false), name);
    assert_eq!((there("one", "score"), there("two", "tally")), (6, 5));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_saved_game_takes_the_files_along_and_puts_them_back() {
    let dir = project("saved");
    let run = |a: &mut App, line: &str| {
        a.console_submit(line);
        a.poll_saves(true);
    };
    let mut a = fio(&dir, "one", false);
    set(&mut a, "score", 5);
    set(&mut a, "own", 6);
    go(&mut a, "two");
    set(&mut a, "tally", 7);
    run(&mut a, "save trip");
    let save = fio_format::savegame::read(dir.join("saves/trip.fiosave")).unwrap();
    let kept = crate::persistence::in_save(save.get("runtime").unwrap().as_object().unwrap());
    let kept = kept.expect("the files are in it");
    let of = |n| kept.get(&id(n))?.get("values")?.get("n")?.as_i64();
    assert_eq!((of(1), of(3)), (Some(7), Some(6)));
    set(&mut a, "tally", 8);
    go(&mut a, "one");
    set(&mut a, "own", 9);
    a.toggle_play();
    // Loaded in a Fio whose files are gone or have gone on.
    for gone in [false, true] {
        if gone {
            std::fs::remove_dir_all(dir.join("persistence")).unwrap();
        }
        let mut a = fio(&dir, "two", false);
        run(&mut a, "load trip");
        assert_eq!(n(&a, "tally"), 7);
        go(&mut a, "one");
        assert_eq!((n(&a, "score"), n(&a, "own")), (7, 6));
        set(&mut a, "own", 10);
        a.toggle_play();
        assert_eq!(files(&dir), [file_of(1), file_of(3)]);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// A played package keeps its stores whatever the editor's setting is, in a
/// folder of its own, where the memory it had in the saves goes too.
#[test]
fn a_package_keeps_its_own() {
    let dir = project("package");
    let mut meta = Map::new();
    for (k, v) in [("title", "Hills"), ("author", "Ann"), ("version", "1")] {
        meta.insert(k, Value::Str(v.into()));
    }
    let (file, main) = (dir.join("a.fiopak"), dir.join("maps/one.json"));
    let made = Progress::default();
    crate::packages_ui::export(&dir, &file, &meta, &main, &[], &made, None).unwrap();
    let away = dir.join("away");
    std::fs::create_dir_all(away.join("maps")).unwrap();
    let play = || {
        let ed = Editor::new_map(fio_editor::default_registry(None), crate::new_context());
        let mut a = headless_app(ed.unwrap(), away.clone());
        a.play_package(&file);
        assert!(a.ui.settings.prefs.restore_world);
        a
    };
    let mut a = play();
    // As an earlier Fio left it.
    let old = a.game().unwrap().prefix() + "memory.json";
    let old = away.join("saves").join(old);
    std::fs::create_dir_all(away.join("saves")).unwrap();
    let said = r#"{"minds":{"Ann":{"experience":3}}}"#;
    let all = format!(r#"{{"version": 1, "remembered": {said}, "heat": {{"m": {{"x": 4}}}}}}"#);
    std::fs::write(&old, all).unwrap();
    a.toggle_play();
    set(&mut a, "score", 5);
    a.toggle_play();
    let game = files(&away);
    assert!(
        game.len() == 1 && game[0].starts_with("game-Hills-"),
        "{game:?}"
    );
    let memory = a.memory_file().unwrap();
    let there = away.join("persistence").join(&game[0]);
    assert_eq!(memory, there.join(format!("{REMEMBERED}.json")));
    assert_eq!(
        fio_json::dumps_compact(&said_in(&memory).unwrap()),
        said,
        "nothing is forgotten"
    );
    assert!(there.join(file_of(1)).is_file() && !old.exists());
    let mut a = play();
    a.toggle_play();
    assert_eq!(n(&a, "score"), 5);
    assert_eq!(&**a.session.as_ref().unwrap().game_memory(), said);
    std::fs::remove_dir_all(dir).unwrap();
}

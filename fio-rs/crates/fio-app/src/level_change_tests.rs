//! From level to level in Play (`level_change.rs`).

use crate::level_change::To;
use crate::{headless_app, App};
use fio_app::procedural::Params;
use fio_editor::Editor;
use fio_sim::io_host::LevelChange;
use std::path::PathBuf;

const FIRST: &str = r#"{"brushes": [{"id": "floor", "name": "floor", "pos": [0, -32, 0], "size": [2048, 64, 2048]}],
  "things": [{"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start", "id": "s"}}]}"#;
const NEXT: &str = r#"{"brushes": [{"id": "floor", "name": "floor", "pos": [0, -32, 0], "size": [2048, 64, 2048]}],
  "things": [{"type": "playerstart", "pos": [100, 40, 0], "properties": {"name": "front", "id": "s1", "primary": true}},
             {"type": "playerstart", "pos": [-300, 40, 50], "properties": {"name": "back", "id": "s2"}}]}"#;

fn app(tag: &str) -> (App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fio-level-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    std::fs::write(dir.join("maps/first.json"), FIRST).unwrap();
    std::fs::write(dir.join("maps/next.json"), NEXT).unwrap();
    std::fs::write(dir.join("maps/bare.json"), r#"{"brushes": [], "things": []}"#).unwrap();
    let ed = Editor::open(dir.join("maps/first.json"), fio_editor::default_registry(None), crate::new_context()).unwrap();
    (headless_app(ed, dir.clone()), dir)
}

fn to(map: &str, spawn: &str) -> LevelChange {
    LevelChange {
        target_map: Some(format!("maps/{map}.json")),
        destination_spawn: spawn.into(),
        generate: false,
        generator_params: None,
    }
}

fn at(a: &App) -> [f64; 3] {
    let p = &a.session.as_ref().expect("in Play").players.body.pos;
    [p[0], p[1], p[2]].map(Into::into)
}

#[test]
fn play_goes_on_in_the_next_level_with_the_players_weapons() {
    let (mut a, dir) = app("on");
    a.toggle_play();
    let s = a.session.as_mut().unwrap();
    s.players.arms.weapons = [true, false, true, false, false];
    s.players.arms.active = Some(2);
    s.players.arms.ammo = 17;
    a.follow_level_change(to("next", "back"));
    assert!(a.ed.path.as_ref().unwrap().ends_with("maps/next.json"));
    let p = at(&a);
    assert_eq!((p[0], p[2]), (-300.0, 50.0));
    let arms = &a.session.as_ref().unwrap().players.arms;
    assert_eq!((arms.weapons, arms.active, arms.ammo), ([true, false, true, false, false], Some(2), 17));
    // The start named is for that change alone.
    a.toggle_play();
    a.toggle_play();
    assert_eq!(at(&a)[0], 100.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_level_that_cannot_be_gone_to_leaves_play_running() {
    let (mut a, dir) = app("no");
    a.toggle_play();
    for (map, spawn, why) in [
        ("next", "attic", "WorldChanger: destination spawn 'attic' was not found in 'next.json'"),
        ("bare", "", "World change: 'bare.json' has no Player Start"),
        ("nowhere", "", "Failed to load world: "),
    ] {
        a.follow_level_change(to(map, spawn));
        assert!(a.session.is_some(), "{map}");
        assert!(a.ed.path.as_ref().unwrap().ends_with("maps/first.json"));
        assert!(a.ui.status.starts_with(why), "{}", a.ui.status);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unsaved_edits_are_kept_and_generated_levels_follow_each_other() {
    let (mut a, dir) = app("made");
    a.console_submit("spawn light");
    assert!(a.ed.is_modified());
    a.toggle_play();
    let files = || std::fs::read_dir(dir.join("maps")).unwrap().count();
    let before = files();
    let small = Params { world_width: 1024, world_height: 1024, room_count: 8, ..Params::default() };
    assert!(a.change_level(To::Generated(small.clone()), "", true));
    assert_eq!(files(), before + 1, "the edits, in an autosave file");
    assert!(a.session.is_some() && a.ed.path.is_none() && a.untouched_generated());
    // Nobody edited it: nothing to keep.
    assert!(a.change_level(To::Generated(small), "", true));
    assert_eq!(files(), before + 1);
    a.toggle_play();
    assert!(a.ed.is_modified(), "not saved yet");
    a.console_submit("spawn light");
    assert!(!a.untouched_generated());
    std::fs::remove_dir_all(&dir).unwrap();
}

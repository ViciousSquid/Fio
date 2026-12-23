//! Faults found by the 4.0 review (REVIEW.md), each shown by a test that
//! failed before it was mended.

use crate::console_tests::thing;
use super::menus::{Pending, A};
use super::Dialog;
use crate::{headless_app, App};
use fio_editor::{Command, Editor};
use std::path::PathBuf;

const MAP: &str = r#"{"brushes": [{"id": "floor", "name": "floor", "pos": [0, -32, 0], "size": [4096, 64, 4096]}],
  "things": [{"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start", "id": "s"}},
             {"type": "light", "pos": [0, 200, 0], "properties": {"name": "lamp", "id": "l"}},
             {"type": "monster", "pos": [600, 64, 0], "properties": {"name": "imp", "id": "m", "triggered": true}}]}"#;

fn app(tag: &str) -> (App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fio-review-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    std::fs::write(dir.join("maps/one.json"), MAP).unwrap();
    let ed = Editor::open(dir.join("maps/one.json"), fio_editor::default_registry(None), crate::new_context()).unwrap();
    (headless_app(ed, dir.clone()), dir)
}

/// File > Exit (Cmd+Q on a Mac) is offered while Play runs. With changes not
/// yet saved it asks; "Save" must write the map as it was made, never the
/// game in progress: here the monster the game has done away with.
#[test]
fn save_asked_for_while_playing_writes_the_map_not_the_game() {
    let (mut a, dir) = app("quit-in-play");
    let lamp = thing(&a, "lamp");
    a.edit_now(Command::Lower(vec![(lamp, 8.0)]));
    assert!(a.ed.is_modified());
    a.toggle_play();
    assert!(a.playing());
    a.console_submit("delete imp");
    assert!(fio_app::console::find_by_name(&a.ed.world, "imp").is_none(), "gone from the game");
    a.run(A::Exit);
    assert!(matches!(a.ui.dialog, Dialog::Unsaved(Pending::Exit)), "it asks before it goes");
    // The dialog's Save button.
    a.save_then(Some(Pending::Exit));
    let on_disk = Editor::open(dir.join("maps/one.json"), fio_editor::default_registry(None), crate::new_context()).unwrap();
    assert!(fio_app::console::find_by_name(&on_disk.world, "imp").is_some(), "the file still has the mapper's monster");
    assert!(fio_app::console::find_by_name(&on_disk.world, "lamp").is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

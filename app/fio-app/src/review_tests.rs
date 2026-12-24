//! Faults found by the 4.0 review (REVIEW.md), each shown by a test that
//! failed before it was mended.

use super::menus::{Pending, A};
use super::Dialog;
use crate::console_tests::thing;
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
    let ed = Editor::open(
        dir.join("maps/one.json"),
        fio_editor::default_registry(None),
        crate::new_context(),
    )
    .unwrap();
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
    assert!(
        fio_app::console::find_by_name(&a.ed.world, "imp").is_none(),
        "gone from the game"
    );
    a.run(A::Exit);
    assert!(
        matches!(a.ui.dialog, Dialog::Unsaved(Pending::Exit)),
        "it asks before it goes"
    );
    // The dialog's Save button.
    a.save_then(Some(Pending::Exit));
    let on_disk = Editor::open(
        dir.join("maps/one.json"),
        fio_editor::default_registry(None),
        crate::new_context(),
    )
    .unwrap();
    assert!(
        fio_app::console::find_by_name(&on_disk.world, "imp").is_some(),
        "the file still has the mapper's monster"
    );
    assert!(fio_app::console::find_by_name(&on_disk.world, "lamp").is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The map was written and the navigation beside it could not be: the
/// title keeps its star, and Exit asks as for any other unsaved work.
#[test]
fn navigation_that_could_not_be_written_is_asked_about_on_exit() {
    let (mut a, dir) = app("nav-unwritten");
    a.nav_map_changed();
    let ids = &mut fio_format::ids::OsUuids;
    assert!(a.nav_edit("Add a node", 0, |n| !n.meshes[0]
        .add_node([7.0, 0.0, 9.0], ids)
        .is_empty()));
    // Where its folder would be there is a file: it cannot be written.
    std::fs::write(dir.join("navigation"), b"").unwrap();
    a.edit_now(Command::Save);
    assert!(
        !a.ed.is_modified() && a.nav_unsaved(),
        "the map is written, its navigation is not"
    );
    assert!(a.window_title().ends_with('*'));
    a.run(A::Exit);
    assert!(
        matches!(a.ui.dialog, Dialog::Unsaved(Pending::Exit)),
        "it asks before it goes"
    );
    // "Save" there cannot write it either: Fio stays open.
    a.save_then(Some(Pending::Exit));
    assert!(a.nav_unsaved());
    assert!(!a.ui.quit, "it does not go with the navigation unwritten");
    std::fs::remove_dir_all(&dir).unwrap();
}

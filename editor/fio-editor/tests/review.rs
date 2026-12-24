//! Faults found by the 4.0 review (REVIEW.md), each shown by a test that
//! failed before it was mended.

use fio_editor::{Command, Editor, Outcome};

/// While a map is played the World holds the game in progress. Whatever asks
/// for a save then is refused, and the file is as it was.
#[test]
fn a_world_in_play_is_not_saved_over_its_map() {
    let dir = std::env::temp_dir().join(format!("fio-editor-review-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("one.json");
    let text = r#"{"brushes": [{"id": "floor", "name": "floor", "pos": [0, -32, 0], "size": [512, 64, 512]}], "things": []}"#;
    std::fs::write(&path, text).unwrap();
    let mut ed = Editor::open(
        &path,
        fio_editor::default_registry(None),
        fio_entities::EntityContext::deterministic(),
    )
    .unwrap();
    ed.mark_unsaved();
    ed.world.mode = fio_world::Mode::Play;
    for c in [Command::Save, Command::SaveAs(path.clone())] {
        let Outcome::Saved(Err(why)) = ed.apply(&c) else {
            panic!("saved while played")
        };
        assert_eq!(why, fio_editor::command::SAVED_IN_PLAY);
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert!(ed.is_modified(), "still to be saved");
    ed.world.mode = fio_world::Mode::Edit;
    assert!(matches!(ed.apply(&Command::Save), Outcome::Saved(Ok(_))));
    std::fs::remove_dir_all(&dir).unwrap();
}

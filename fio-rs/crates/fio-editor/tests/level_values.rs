//! Undo of top-level map values (the terrains').

use fio_editor::{default_registry, Command, Editor};
use fio_entities::EntityContext;
use fio_json::Value;

fn set(ed: &mut Editor, n: i64, run: u64) {
    ed.apply(&Command::SetLevel {
        label: "Edit Terrain".into(),
        values: vec![(
            "terrain_data".into(),
            Some(fio_json::parse(&format!(r#"{{"seed":{n},"tiles":[1,2,{n}]}}"#)).unwrap()),
        )],
        run,
    });
}

fn seed(ed: &Editor) -> Option<i64> {
    ed.world.level_value("terrain_data")?.get("seed")?.as_i64()
}

#[test]
fn a_run_of_edits_is_one_step() {
    let mut ed = Editor::new_map(default_registry(None), EntityContext::deterministic()).unwrap();
    let start = ed.history.undo_len();
    set(&mut ed, 1, 0);
    let stamp = ed.world.terrain_stamp();
    for n in 2..9 {
        set(&mut ed, n, 7);
    }
    assert!(ed.world.terrain_stamp() != stamp);
    assert_eq!(ed.history.undo_len(), start + 2);
    // Nothing changed: no step, and the run goes on.
    set(&mut ed, 8, 7);
    assert_eq!(ed.history.undo_len(), start + 2);
    set(&mut ed, 9, 8);
    assert_eq!(ed.history.undo_len(), start + 3);
    ed.undo();
    assert_eq!(seed(&ed), Some(8));
    ed.undo();
    assert_eq!(seed(&ed), Some(1));
    ed.redo();
    assert_eq!(seed(&ed), Some(8));
    // A run that was undone past is not joined.
    ed.undo();
    set(&mut ed, 3, 7);
    assert_eq!(ed.history.undo_len(), start + 2);
    ed.undo();
    ed.undo();
    assert_eq!(ed.world.level_value("terrain_data"), None);
    ed.redo();
    assert_eq!(seed(&ed), Some(1));
    assert_eq!(
        ed.world
            .level_value("terrain_data")
            .and_then(Value::as_object)
            .unwrap()
            .len(),
        2
    );
}

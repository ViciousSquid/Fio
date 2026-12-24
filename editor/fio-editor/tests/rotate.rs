//! The free-rotate tool on a grouped selection against the Python editor
//! (`diff/python/emit_rotate_fixture.py` -> `tests/diff/fixtures/editor_rotate`):
//! the selected brush's group mates turn with it about the centre of the
//! lot, snapped to the grid's angle step, locked and ungrouped brushes stay;
//! every record matches after each cursor move. Then: one undo step, and
//! Esc puts everything back exactly.

use fio_editor::{default_registry, Editor, ViewKind};
use fio_entities::EntityContext;
use fio_json::Value;
use fio_world::ObjectRef;

fn fixture() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/diff/fixtures/editor_rotate/rotate.json");
    fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn editor(level: &Value) -> Editor {
    Editor::load_doc(
        level,
        default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap()
}

fn pair(v: &Value) -> [f64; 2] {
    let a = v.as_array().unwrap();
    [a[0].as_f64().unwrap(), a[1].as_f64().unwrap()]
}

#[test]
fn rotating_a_grouped_brush_turns_its_mates_as_python() {
    let fx = fixture();
    let level = fx.get("level").unwrap();
    let mut ed = editor(level);
    let before = fio_json::dumps_compact(&ed.level_data());
    let a = ObjectRef::Brush(ed.world.brushes.handle(0));
    ed.set_selection([a]);
    let centre = ed.selection_centre().unwrap();
    let want_c: Vec<f64> = fx
        .get("centre")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(centre.to_vec(), want_c);
    assert!(ed.begin_rotate(ViewKind::Top, pair(fx.get("start").unwrap())));
    for (k, frame) in fx
        .get("frames")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        ed.update_rotate(pair(frame.get("world").unwrap()));
        assert_eq!(
            ed.rotating().unwrap().applied,
            frame.get("applied").unwrap().as_f64().unwrap()
        );
        let data = ed.level_data();
        let got = data.get("brushes").unwrap().as_array().unwrap();
        for (i, want) in frame
            .get("brushes")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let want = want.as_object().unwrap();
            let g = got[i].as_object().unwrap();
            for (key, w) in want.iter() {
                assert_eq!(g.get(key), Some(w), "frame {k} brush {i} key {key}");
            }
            for key in g.keys() {
                let private = fio_format::level::RENDERER_PRIVATE_KEYS.contains(&key.as_str());
                assert!(
                    private || want.get(key).is_some(),
                    "frame {k} brush {i}: extra key {key}"
                );
            }
        }
        let things = data.get("things").unwrap().as_array().unwrap();
        for (i, want) in frame
            .get("things")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            assert_eq!(things[i].get("pos"), Some(want), "frame {k} thing {i}");
        }
    }
    let after = fio_json::dumps_compact(&ed.level_data());
    assert_eq!(ed.commit_rotate(), Some(90.0));
    assert_eq!(ed.history.undo_len(), 1, "the whole drag is one step");
    ed.undo();
    assert_eq!(fio_json::dumps_compact(&ed.level_data()), before);
    ed.redo();
    assert_eq!(fio_json::dumps_compact(&ed.level_data()), after);

    // Esc mid-drag: everything back exactly, no step.
    ed.undo();
    ed.set_selection([a]);
    let undo_len = ed.history.undo_len();
    assert!(ed.begin_rotate(ViewKind::Top, pair(fx.get("start").unwrap())));
    let last = fx
        .get("frames")
        .unwrap()
        .as_array()
        .unwrap()
        .last()
        .unwrap();
    assert!(ed.update_rotate(pair(last.get("world").unwrap())));
    ed.cancel_rotate();
    assert_eq!(fio_json::dumps_compact(&ed.level_data()), before);
    assert_eq!(ed.history.undo_len(), undo_len);
    assert!(ed.rotating().is_none());
}

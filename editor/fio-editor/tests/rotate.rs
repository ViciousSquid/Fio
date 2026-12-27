//! The free-rotate tool on a grouped selection: the selected brush's group
//! mates turn with it about the centre of the lot, on the grid's angle step;
//! locked and ungrouped brushes stay. One undo step, and Esc puts everything
//! back exactly.

use fio_editor::{default_registry, Editor, ViewKind};
use fio_entities::EntityContext;
use fio_json::Value;
use fio_world::ObjectRef;

const LEVEL: &str = r#"{"brushes": [
    {"id": "a", "name": "a", "pos": [0.0, 0.0, 0.0], "size": [64.0, 32.0, 128.0], "brush_group": "G"},
    {"id": "b", "name": "b", "pos": [96.0, 0.0, 16.0], "size": [32.0, 32.0, 32.0], "brush_group": "G"},
    {"id": "c", "name": "c", "pos": [-96.0, 0.0, 0.0], "size": [32.0, 32.0, 32.0], "brush_group": "G", "lock": true},
    {"id": "d", "name": "d", "pos": [0.0, 0.0, 300.0], "size": [32.0, 32.0, 32.0]}],
  "things": [{"type": "light", "pos": [40.0, 64.0, -24.0], "properties": {"name": "lamp", "brush_group": "G"}}]}"#;

fn editor() -> Editor {
    let level = fio_json::parse(LEVEL).unwrap();
    Editor::load_doc(
        &level,
        default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap()
}

fn text(ed: &Editor) -> String {
    fio_json::dumps_compact(&ed.level_data())
}

/// Where every object is, brushes first.
fn places(ed: &Editor) -> Vec<[f64; 3]> {
    let data = ed.level_data();
    let of = |k: &str| data.get(k).unwrap().as_array().unwrap().clone();
    of("brushes")
        .iter()
        .chain(&of("things"))
        .map(|o| o.get("pos").unwrap().as_vec3().unwrap())
        .collect()
}

/// The cursor, `degrees` round the centre.
fn at(degrees: f64) -> [f64; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    [100.0 * c, 100.0 * s]
}

#[test]
fn rotating_a_grouped_brush_turns_its_mates() {
    let mut ed = editor();
    let before = text(&ed);
    let was = places(&ed);
    let a = ObjectRef::Brush(ed.world.brushes.handle(0));
    ed.set_selection([a]);
    let [cx, _, cz] = ed.selection_centre().unwrap();
    assert_eq!([cx, cz], [0.0, 0.0]);
    assert!(ed.begin_rotate(ViewKind::Top, at(0.0)));
    for (cursor, applied) in [(20.0, 15.0), (50.0, 45.0), (95.0, 90.0)] {
        ed.update_rotate(at(cursor));
        assert_eq!(ed.rotating().unwrap().applied, applied);
        let (s, c) = f64::to_radians(applied).sin_cos();
        for (i, (now, was)) in places(&ed).iter().zip(&was).enumerate() {
            // The locked brush and the one of no group stay.
            let turns = i != 2 && i != 3;
            let want = if turns {
                [was[0] * c - was[2] * s, was[1], was[0] * s + was[2] * c]
            } else {
                *was
            };
            assert!(
                (0..3).all(|k| (now[k] - want[k]).abs() < 1e-6),
                "{applied} degrees, object {i}: {now:?}, not {want:?}"
            );
        }
    }
    let after = text(&ed);
    assert_eq!(ed.commit_rotate(), Some(90.0));
    assert_eq!(ed.history.undo_len(), 1, "the whole drag is one step");
    ed.undo();
    assert_eq!(text(&ed), before);
    ed.redo();
    assert_eq!(text(&ed), after);

    // Esc mid-drag: everything back exactly, no step.
    ed.undo();
    ed.set_selection([a]);
    let undo_len = ed.history.undo_len();
    assert!(ed.begin_rotate(ViewKind::Top, at(0.0)));
    assert!(ed.update_rotate(at(95.0)));
    ed.cancel_rotate();
    assert_eq!(text(&ed), before);
    assert_eq!(ed.history.undo_len(), undo_len);
    assert!(ed.rotating().is_none());
}

#[test]
fn a_locked_brush_is_passed_over_in_the_2d_views_when_asked() {
    use fio_editor::{Mods, Tool};
    let mut ed = editor();
    let click = |ed: &mut Editor| {
        ed.set_selection([]);
        ed.press_2d(
            ViewKind::Top,
            Tool::Select,
            [-96.0, 0.0],
            Mods::default(),
            1.0,
        );
        ed.release_2d(Mods::default(), 1.0);
        ed.selection.len()
    };
    assert_ne!(click(&mut ed), 0);
    ed.locked_not_selectable_2d = true;
    assert_eq!(click(&mut ed), 0);
    let _: &Value = ed.world.brushes.records[2].get("lock").unwrap();
}

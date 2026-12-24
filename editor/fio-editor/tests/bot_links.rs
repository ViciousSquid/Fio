//! A Bot Navigation Node joins its neighbours when it is placed, as
//! Python's does (`diff/python/emit_bot_link_fixtures.py`), and a map has
//! one Match Settings at most.

use fio_editor::bot_links::links_of_new_node;
use fio_editor::{default_registry, Command, Editor, Outcome};
use fio_entities::EntityContext;
use fio_json::Value;
use fio_world::ObjectRef;

fn editor(doc: &Value) -> Editor {
    Editor::load_doc(doc, default_registry(None), EntityContext::deterministic(), || "2026-01-01T00:00:00".into()).unwrap()
}

#[test]
fn a_placed_node_has_pythons_links() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/diff/fixtures/bot_links.json");
    let cases = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let mut linked = 0;
    for (i, case) in cases.as_array().unwrap().iter().enumerate() {
        let ed = editor(case.get("level").unwrap());
        let row = ed.world.things.len() - 1;
        let had = ed.world.things.props[row].get("links").and_then(Value::as_str).unwrap().to_string();
        let got = links_of_new_node(&ed.world, row).unwrap_or(had);
        assert_eq!(Some(got.as_str()), case.get("links").and_then(Value::as_str), "case {i}");
        linked += usize::from(!got.is_empty());
    }
    assert!(linked > 100, "{linked}");
}

#[test]
fn placing_a_node_is_one_step_and_a_second_settings_is_refused() {
    let floor = r#"{"brushes": [{"id": "f", "pos": [0, -8, 0], "size": [900, 16, 900]}], "things": []}"#;
    let mut ed = editor(&fio_json::parse(floor).unwrap());
    let view = fio_editor::ViewKind::Top;
    let place = |ed: &mut Editor, class: &str, x: f64| ed.apply(&Command::PlaceEntity { class: class.into(), view, at: [x, 0.0] });
    place(&mut ed, "DeathmatchNode", 0.0);
    place(&mut ed, "DeathmatchNode", 200.0);
    let first = ed.world.things.names[0].to_string();
    assert_eq!(ed.world.things.props[1].get("links").and_then(Value::as_str), Some(first.as_str()));
    ed.apply(&Command::Undo);
    assert_eq!(ed.world.things.len(), 1);

    for class in ["DeathmatchSettings", "BigWorld"] {
        let n = ed.world.things.len();
        let Outcome::Placed(Ok(h)) = place(&mut ed, class, 64.0) else { panic!("{class}") };
        ed.apply(&Command::Select(vec![]));
        assert!(matches!(place(&mut ed, class, 0.0), Outcome::Placed(Err(_))));
        assert_eq!((ed.world.things.len(), ed.selection.clone()), (n + 1, vec![ObjectRef::Thing(h)]));
        ed.apply(&Command::Copy);
        ed.apply(&Command::Paste);
        assert_eq!((ed.world.things.len(), ed.copies_refused), (n + 1, 1));
    }
}

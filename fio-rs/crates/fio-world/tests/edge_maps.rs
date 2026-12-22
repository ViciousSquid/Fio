//! Edge cases of what a map file keeps when it is opened and saved. Each
//! fails until its fault is mended, so all are ignored.

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::SeqUuids;
use fio_json::Value;

/// `doc` opened and saved.
fn round(doc: &str) -> Value {
    let classes = Registry::core(EntityEnv::default());
    let (cx, ids) = (
        &mut EntityContext::deterministic(),
        &mut SeqUuids { next: 1 },
    );
    let doc = fio_json::parse(doc).unwrap();
    fio_world::load::load_map(&doc, &classes, cx, ids, || "now".into())
        .unwrap()
        .0
        .to_level()
}

fn things(level: &Value) -> usize {
    level.get("things").and_then(Value::as_array).unwrap().len()
}

#[test]
#[ignore = "edge case: a map's top-level keys Fio does not know are dropped when it is saved"]
fn unknown_top_level_keys_survive_a_save() {
    let level = round(r#"{"brushes": [], "things": [], "plugin_weather": {"rain": 3}}"#);
    assert!(level.get("plugin_weather").is_some());
}

#[test]
#[ignore = "edge case: an entity with no type is dropped when the map is saved"]
fn an_entity_without_a_type_survives_a_save() {
    let level = round(
        r#"{"brushes": [], "things": [{"pos": [1, 2, 3], "properties": {"name": "w", "id": "w1"}}]}"#,
    );
    assert_eq!(things(&level), 1);
}

//! Edge cases of what a map file keeps when it is opened and saved.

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

#[test]
fn unknown_top_level_keys_survive_a_save() {
    let level = round(r#"{"brushes": [], "things": [], "plugin_weather": {"rain": 3}}"#);
    assert!(level.get("plugin_weather").is_some());
    assert_eq!(round(&fio_json::dumps_compact(&level)), level);
}

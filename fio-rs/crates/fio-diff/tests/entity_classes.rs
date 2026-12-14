//! The entity table classifies each thing by the Python class the editor
//! instantiates for it (`type(thing).__name__` reaches the published
//! sprite recipes). Every trace fixture lists that class per thing; this
//! checks `fio_sim::entity_rows::class_of` against it.

use fio_entities::class::Registry;
use fio_entities::EntityEnv;
use fio_json::Value;
use fio_sim::entity_rows::class_of;

#[test]
fn classes_match_the_oracle_for_every_trace_map() {
    let mut registry = Registry::core(EntityEnv::default());
    fio_entities::plugins::register_shipped_plugins(&mut registry).unwrap();
    let mut checked = 0;
    for path in fio_diff::fixtures() {
        let fixture = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
        let map = fixture.get("map").and_then(Value::as_str).unwrap();
        let world = fio_diff::load_world(&fio_diff::workspace_root().join("..").join(map)).unwrap();
        let things = fixture.get("things").and_then(Value::as_array).unwrap();
        // A streamed map: the editor holds only the things resident around
        // the PlayerStart at the first frame.
        let world = fio_sim::streaming::edit_view(&world).unwrap_or(world);
        assert_eq!(
            things.len(),
            world.things.len(),
            "{map}: things at the first frame"
        );
        for (row, thing) in things.iter().enumerate() {
            let want = thing.get("cls").and_then(Value::as_str).unwrap();
            // The one deliberate type-name deviation: Python's plugin class
            // `BigWorldSettings` is this engine's core `BigWorld`
            // (`fio_entities::core_types::streaming_switch_class`).
            let want = if want == "BigWorldSettings" {
                "BigWorld"
            } else {
                want
            };
            let got = class_of(&registry, &world.things.kind[row], &world.things.props[row]);
            assert_eq!(&*got.name, want, "{map} thing {row}");
            checked += 1;
        }
    }
    if !fio_diff::fixtures().is_empty() {
        assert!(checked > 0);
    }
}

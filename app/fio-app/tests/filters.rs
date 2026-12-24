//! The Filter menu's groups against the Python oracle
//! (`diff/python/test_emit_filter_fixtures.py`): every brush and thing of
//! every map lands in the same `engine.view_filters` group.

use fio_app::filters::{brush_group, entity_group, FILTERS};
use fio_json::Value;
use fio_sim::entity_rows::{class_bits, class_of};

#[test]
fn groups_match_the_oracle_for_every_map() {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read(format!("{root}/tests/diff/fixtures/filters/groups.json")).unwrap();
    let fixture = fio_json::parse_bytes(&text).unwrap();
    let keys: Vec<&str> = fixture
        .get("keys")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap())
        .collect();
    // Python's groups, and the native editor's own Tool brushes, Nodraw and
    // Sections.
    assert_eq!(
        keys,
        FILTERS
            .iter()
            .map(|f| f.0)
            .filter(|k| !["tools", "nodraw", "sections"].contains(k))
            .collect::<Vec<_>>()
    );
    let registry = fio_editor::default_registry(None);
    let mut checked = 0;
    for (name, want) in fixture.get("maps").unwrap().as_object().unwrap().iter() {
        let world = fio_app::mapview::load_world(
            fio_diff::map_file(format!("{root}/maps/{name}").as_ref())
                .to_str()
                .unwrap(),
        )
        .unwrap();
        // One letter per object: 'a' + group index; '-' = not loaded.
        let letters = |k: &str| {
            want.get(k)
                .and_then(Value::as_str)
                .unwrap()
                .bytes()
                .collect::<Vec<u8>>()
        };
        let group = |c: u8| keys[usize::from(c - b'a')];
        let brushes = letters("brushes");
        assert_eq!(brushes.len(), world.brushes.len(), "{name}: brushes");
        for (row, &g) in brushes.iter().enumerate() {
            // Tool brushes are world brushes to Python.
            let got = match FILTERS[brush_group(&world.brushes.records[row]) as usize].0 {
                "tools" => "world",
                k => k,
            };
            assert_eq!(got, group(g), "{name} brush {row}");
            checked += 1;
        }
        let things = letters("things");
        assert_eq!(things.len(), world.things.len(), "{name}: things");
        for (row, &g) in things.iter().enumerate() {
            if g == b'-' {
                continue;
            }
            let props = &world.things.props[row];
            let class = class_of(&registry, &world.things.kind[row], props);
            let got = FILTERS[entity_group(&class, class_bits(&class, props)) as usize].0;
            assert_eq!(got, group(g), "{name} thing {row} ({})", class.name);
            checked += 1;
        }
    }
    assert!(checked > 20_000, "{checked}");
}

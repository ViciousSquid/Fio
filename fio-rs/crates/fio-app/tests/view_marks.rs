//! What the views draw about the map's entities (`fio_app::view_marks`)
//! against the Python oracle (`diff/python/emit_view_icon_fixtures.py`).

use fio_app::view_marks::icon_path;
use fio_json::Value;

/// Classes Python draws no picture for: a portal, a path node, a light
/// volume and the player's model are drawn as shapes, the others as a dot.
const SHAPES: [&str; 6] = ["LightVolume", "PathNode", "PlayerStart", "Portal", "Trigger", "UnresolvedThing"];

#[test]
fn every_class_has_pythons_icon() {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read(format!("{root}/diff/fixtures/view_marks/icons.json")).unwrap();
    let fixture = fio_json::parse_bytes(&text).unwrap();
    let mut seen = 0;
    for case in fixture.as_array().unwrap() {
        let class = case.get("class").and_then(Value::as_str).unwrap();
        let props = case.get("props").unwrap().as_object().unwrap();
        let files: Vec<&str> = case.get("files").unwrap().as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
        let got = icon_path(class, props);
        if class == "DeathmatchFlag" {
            // Python refuses its own flag's path and draws nothing.
            assert!(files.is_empty());
            assert_eq!(got.as_deref(), Some("plugins/deathmatch/sprites/red_flag.png"));
        } else if files.is_empty() {
            assert!(SHAPES.contains(&class), "{class}");
            assert_eq!(got, None, "{class}");
        } else {
            let got = got.unwrap_or_else(|| panic!("{class} has no icon"));
            assert!(files.contains(&got.as_str()), "{class}: {got}, not {files:?}");
        }
        seen += 1;
    }
    assert!(seen >= 38, "{seen}");
}

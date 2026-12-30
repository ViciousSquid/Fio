//! What the arenas' maps are held to, whoever built them.

use std::collections::HashSet;
use std::path::Path;

use fio_json::{Map, Value};

fn list<'a>(o: &'a Map, key: &str) -> &'a [Value] {
    o.get(key).and_then(Value::as_array).map_or(&[], |all| all)
}

fn text<'a>(o: &'a Map, key: &str) -> &'a str {
    o.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Every wire leads to something in the map: one that led nowhere once left
/// a cave without its light and its haze.
#[test]
fn no_wire_leads_nowhere() {
    let maps = Path::new(env!("CARGO_MANIFEST_DIR")).join("maps");
    let mut seen = 0;
    for file in std::fs::read_dir(maps).unwrap().map(|f| f.unwrap().path()) {
        if file.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let map = fio_json::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let map = map.as_object().unwrap();
        let things = list(map, "things").iter().filter_map(Value::as_object);
        let brushes = list(map, "brushes").iter().filter_map(Value::as_object);
        let of = |t: &'_ Map| t.get("properties").and_then(Value::as_object).cloned();
        let groups = list(map, "visgroups").iter().filter_map(Value::as_object);
        let mut there: HashSet<String> = brushes
            .clone()
            .chain(groups)
            .map(|b| text(b, "id").into())
            .collect();
        there.extend(
            things
                .clone()
                .filter_map(of)
                .map(|p| text(&p, "id").to_string()),
        );
        for from in things.chain(brushes) {
            for wire in list(from, "io_connections")
                .iter()
                .filter_map(Value::as_object)
            {
                let (to, id) = (text(wire, "target"), text(wire, "target_id"));
                let loose = !id.is_empty() && !there.contains(id);
                assert!(
                    !loose,
                    "{}: a wire to '{to}', which is not there",
                    file.display()
                );
                seen += 1;
            }
        }
    }
    assert!(seen > 100, "{seen}");
}

/// The kit goes into anybody's map: what its screens show before the game has
/// said which arena it is, is there, or nothing.
#[test]
fn the_kits_screens_show_only_pictures_there_are() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    let kit = std::fs::read_to_string(package.join("maps/kit.json")).unwrap();
    let kit = fio_json::parse(&kit).unwrap();
    let mut screens = 0;
    for brush in list(kit.as_object().unwrap(), "brushes") {
        let faces = brush.get("gui_faces").and_then(Value::as_object);
        for (face, screen) in faces.into_iter().flat_map(|f| f.iter()) {
            let shows = text(screen.as_object().unwrap(), "background");
            screens += 1;
            let map = shows.strip_prefix("maps/");
            let there = map.is_none_or(|map| {
                let ends = ["png", "jpg", "jpeg", "webp"];
                ends.iter()
                    .any(|end| package.join(format!("maps/{map}.{end}")).exists())
            });
            assert!(there, "{face}: '{shows}' is no map's picture");
        }
    }
    assert!(screens > 2, "{screens}");
}

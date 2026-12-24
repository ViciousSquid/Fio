//! World streaming over a long walk, against the Python oracle.
//!
//! `tests/diff/fixtures/streaming/BigWorld_far_walk.json` is a 900-tick trace of
//! `tests/diff/fixtures/maps/BigWorld_streaming_test.json` in which the player walks about 2500
//! units from the start, turning on the way
//! (`diff/python/emit_portal_transit.py --ticks 900 <map> 1-900:W
//! 200-500:A:0.6`): eight changes of the parked brush set and five of the
//! parked things, on terrain all the way. What streaming and the terrain
//! decide must match on every tick: the player, the counts, the brush
//! table and the entities' places and `hidden` flags. (Monsters' AI state
//! and the player's health are other systems'.)

use fio_diff::{replay_file, workspace_root, Verdict};

#[test]
fn a_long_walk_streams_as_python_does() {
    let path = workspace_root().join("tests/diff/fixtures/streaming/BigWorld_far_walk.json");
    let report = replay_file(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    for component in [
        "player_pos",
        "player_angle",
        "thing_pos",
        "counts",
        "brush_bounds",
        "brush_rot",
        "brush_hidden",
        "pos",
        "hidden",
    ] {
        assert_eq!(report.get(component), &Verdict::Same, "{component}");
    }
}

/// The switch entity is `BigWorld` here and `BigWorldSettings` in maps
/// saved by Python (the one deliberate type-name deviation): a map
/// Python saved, which carries the old name, loads and streams; what is saved says
/// `bigworld`; and that saved map reloads to a fixed point.
#[test]
fn a_map_saved_by_python_loads_streams_and_saves_as_bigworld() {
    use fio_json::Value;
    let shipped = workspace_root().join("tests/diff/fixtures/maps/BigWorld_streaming_test.json");
    let raw = fio_json::parse_bytes(&std::fs::read(&shipped).unwrap()).unwrap();
    let type_of = |doc: &Value| -> Vec<String> {
        doc.get("things")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(|t| t.get("type").and_then(Value::as_str))
            .filter(|t| t.starts_with("bigworld"))
            .map(String::from)
            .collect()
    };
    assert_eq!(
        type_of(&raw),
        ["bigworldsettings"],
        "the map is as Python saved it"
    );

    let world = fio_diff::load_world(&shipped).unwrap();
    let view = fio_sim::streaming::edit_view(&world).expect("the old name switches streaming on");
    assert_eq!((view.brushes.len(), view.things.len()), (276, 8));

    let saved = world.to_level();
    assert_eq!(type_of(&saved), ["bigworld"]);
    let switch = saved
        .get("things")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .find(|t| t.get("type").and_then(Value::as_str) == Some("bigworld"))
        .unwrap();
    assert_eq!(
        switch
            .get("properties")
            .and_then(|p| p.get("type"))
            .and_then(Value::as_str),
        Some("bigworld")
    );

    let dir = std::env::temp_dir().join(format!("fio-streaming-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("saved.json");
    let text = fio_json::dumps_compact(&saved);
    std::fs::write(&path, &text).unwrap();
    let again = fio_diff::load_world(&path).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(
        fio_json::dumps_compact(&again.to_level()),
        text,
        "a fixed point"
    );
    let view = fio_sim::streaming::edit_view(&again).expect("the saved map streams");
    assert_eq!((view.brushes.len(), view.things.len()), (276, 8));
}

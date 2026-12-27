//! Maps of the versions before 4.0 that stream: their switch is
//! `BigWorldSettings`.

use fio_diff::workspace_root;

/// The switch is `BigWorld` now: a map with the old name loads and streams;
/// what is saved says `bigworld`; and that saved map reloads to a fixed point.
#[test]
fn an_old_map_loads_streams_and_is_saved_with_todays_name() {
    use fio_json::Value;
    let shipped = workspace_root().join("tests/diff/maps/BigWorld_streaming_test.json");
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
        "the map is as an older Fio saved it"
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

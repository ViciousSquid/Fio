//! The scan for missing files at map load and Play start against
//! `engine/missing_scan.py` (`diff/python/emit_missing_scan_fixtures.py`):
//! the same files of the same kinds, wanted by the same things.

use fio_app::asset_index::AssetIndex;
use fio_app::missing::MissingFiles;
use fio_app::missing_scan::wants;
use fio_json::Value;
use fio_world::World;

#[test]
fn the_scan_finds_what_pythons_does() {
    let root = fio_sim::assets::default_project_root();
    let read = |p: &str| fio_json::parse_bytes(&std::fs::read(root.join(p)).unwrap()).unwrap();
    let fixture = read("fio-rs/diff/fixtures/missing_scan.json");
    let index = AssetIndex::scan(&root);
    for (name, expected) in fixture
        .get("maps")
        .and_then(Value::as_object)
        .unwrap()
        .iter()
    {
        let world = match name.as_str() {
            "made" => World::from_level(fixture.get("made").unwrap()).unwrap(),
            map => fio_app::mapview::load_doc(&read(map)).unwrap(),
        };
        let mut list = MissingFiles::default();
        for (path, kind, by) in wants(&world).look(&index, None, &Default::default()) {
            list.report(&path, Some(kind), &by);
        }
        let text = |s: &str| Value::Str(s.to_string());
        let mut found: Vec<Value> = (list.list().iter())
            .map(|m| {
                Value::Array(vec![
                    text(&m.kind),
                    text(&m.path),
                    Value::Array(m.wanted_by.iter().map(|w| text(w)).collect()),
                ])
            })
            .collect();
        let mut expected = expected.as_array().unwrap().clone();
        found.sort_by_key(|v| format!("{v:?}"));
        expected.sort_by_key(|v| format!("{v:?}"));
        assert_eq!(found, expected, "{name}");
    }
}

#[test]
fn sounds_of_console_commands_are_looked_for() {
    let level = r#"{"brushes": [{"id": "b", "name": "step", "pos": [0, 0, 0], "size": [64, 64, 64],
            "io_connections": [{"output": "OnTrigger", "target_id": "k", "input": "RunCommand", "parameter": "sound no_such_step.wav"}]}],
        "things": [{"type": "logic_command", "pos": [0, 0, 0], "properties": {"id": "k", "name": "say", "command": "god; sound \"music/no such song.ogg\" !player"}}]}"#;
    let world = World::from_level(&fio_json::parse(level).unwrap()).unwrap();
    let index = AssetIndex::scan(&fio_sim::assets::default_project_root());
    let found = wants(&world).look(&index, None, &Default::default());
    let told: Vec<_> = found.iter().filter(|f| f.0.contains("no")).map(|(p, kind, by)| (p.as_str(), *kind, by[0].as_str())).collect();
    assert_eq!(told, [("assets/sounds/no_such_step.wav", "sound", "brush step"), ("assets/music/no such song.ogg", "music", "logic_command 'say'")]);
}

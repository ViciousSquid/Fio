//! `.fiosave` format and the package writer.

use fio_format::fiopak::FioPackage;
use fio_format::package::{prepare_map, write_package, MapSource, PackagedMap};
use fio_format::pycompat::PyExc;
use fio_format::savegame::{self, base_map_identity, classify_base_map, flatten_cell_deltas, migrate_masses, read_text, sha1, SaveError};
use fio_json::{parse, Map, Value};
use std::collections::BTreeMap;

fn j(s: &str) -> Value {
    parse(s).unwrap()
}
fn obj(s: &str) -> Map {
    j(s).as_object().unwrap().clone()
}

fn crate_(mass: &str, id: &str) -> String {
    format!(r#"{{"type": "prop_physics", "pos": [0.0, 0.0, 0.0], "properties": {{"name": "crate", "id": "{id}", "mass": {mass}}}}}"#)
}

fn old_save() -> Map {
    obj(&format!(
        r#"{{"fio_savegame": true, "save_version": 3, "save_mode": "both", "map": "m.json",
            "level": {{"version": 5, "brushes": [], "things": [{}]}},
            "delta": {{"level": {{"brushes": [], "things": [{}]}}}},
            "cell_deltas": {{"0_0": {{"brushes": [], "things": [{}]}}}},
            "player": null, "player2": null, "runtime": {{}}}}"#,
        crate_("2.0", "crate-1"),
        crate_("3.0", "crate-2"),
        crate_("0.5", "crate-3")
    ))
}

fn masses(d: &Map) -> Vec<Value> {
    let m = |v: &Value| v.get("things").unwrap().as_array().unwrap()[0].get("properties").unwrap().get("mass").unwrap().clone();
    vec![
        m(d.get("level").unwrap()),
        m(d.get("delta").unwrap().get("level").unwrap()),
        m(d.get("cell_deltas").unwrap().get("0_0").unwrap()),
    ]
}

// tests/persistence/test_mass_kilograms_migration.py::test_an_old_save_s_masses_become_kilograms_once
#[test]
fn old_save_masses_become_kilograms_once() {
    let mut d = old_save();
    migrate_masses(&mut d);
    assert_eq!(masses(&d), [Value::Float(40.0), Value::Float(60.0), Value::Float(10.0)]);
    assert_eq!(d.get("mass_unit"), Some(&j(r#""kg""#)));
    assert_eq!(d.get("level").unwrap().get("mass_unit"), Some(&j(r#""kg""#)));
    // The delta level has no version: not marked.
    assert!(d.get("delta").unwrap().get("level").unwrap().get("mass_unit").is_none());
    migrate_masses(&mut d);
    assert_eq!(masses(&d), [Value::Float(40.0), Value::Float(60.0), Value::Float(10.0)]);
}

// ::test_a_save_with_the_marker_is_left_as_it_is
#[test]
fn marked_save_left_alone() {
    let mut d = old_save();
    d.insert("mass_unit", j(r#""kg""#));
    migrate_masses(&mut d);
    assert_eq!(masses(&d), [Value::Float(2.0), Value::Float(3.0), Value::Float(0.5)]);
}

// ::test_reading_an_old_save_file_gives_kilograms_and_reading_twice_does_not_double
#[test]
fn read_save_file_twice() {
    let dir = std::env::temp_dir().join(format!("fio-format-save-{}", fio_format::ids::token_hex(6)));
    let path = dir.join("slots/old.fiosave");
    savegame::write(&path, &old_save()).unwrap();
    let first = savegame::read(&path).unwrap();
    let second = savegame::read(&path).unwrap();
    assert_eq!(masses(&first), [Value::Float(40.0), Value::Float(60.0), Value::Float(10.0)]);
    assert_eq!(masses(&first), masses(&second));
    // Written with indent=2; a NaN is refused before the old file is touched.
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("{\n  \"fio_savegame\": true,"));
    let mut bad = old_save();
    bad.insert("x", Value::Float(f64::NAN));
    assert!(savegame::write(&path, &bad).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn read_refusals() {
    let msg = |text: &str| match read_text("/s/x.fiosave", text) {
        Err(SaveError::Invalid { message, .. }) => message,
        other => panic!("{other:?}"),
    };
    assert_eq!(msg(r#"{"a": 1}"#), "'/s/x.fiosave' is not a Fio save file");
    assert_eq!(msg("[1]"), "'/s/x.fiosave' is not a Fio save file");
    assert_eq!(msg(r#"{"fio_savegame": true, "save_version": "3"}"#), "'/s/x.fiosave' has an invalid save_version: '3'");
    assert_eq!(msg(r#"{"fio_savegame": true, "save_version": true}"#), "'/s/x.fiosave' has an invalid save_version: True");
    assert_eq!(msg(r#"{"fio_savegame": true, "save_version": 4}"#), "save '/s/x.fiosave' is version 4, newer than this build supports (v3)");
    assert_eq!(msg(r#"{"fio_savegame": true, "save_version": 3.5}"#), "save '/s/x.fiosave' is version 3.5, newer than this build supports (v3)");
    assert_eq!(msg(r#"{"fio_savegame": true, "runtime": 5}"#), "'x.fiosave' is not a valid save: a save's 'runtime' must be an object");
    // No save_version is version 0: accepted.
    assert!(read_text("x", r#"{"fio_savegame": 1}"#).is_ok());
    // An int no float holds escapes validation as OverflowError.
    let big = format!("1{}", "0".repeat(400));
    match read_text("x", &format!(r#"{{"fio_savegame": true, "player": {{"angle": {big}}}}}"#)) {
        Err(SaveError::Invalid { kind, .. }) => assert_eq!(kind, PyExc::OverflowError),
        other => panic!("{other:?}"),
    }
}

#[test]
fn sha1_known() {
    let hex = |d: [u8; 20]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(hex(sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(hex(sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
}

#[test]
fn base_map_identity_and_classification() {
    let level = j(r#"{"things": [{"properties": {"id": "t2"}}, {"properties": {"id": "t1"}}, {"properties": {}}],
                      "brushes": [{"id": "b1"}, {"id": ""}]}"#);
    let id = base_map_identity(&level, "maps/m.json");
    assert_eq!(id.get("name"), Some(&j(r#""m.json""#)));
    assert_eq!(id.get("thing_count"), Some(&Value::Int(2)));
    assert_eq!(id.get("brush_count"), Some(&Value::Int(1)));
    let raw = "t1\nt2\0b1";
    let fp: String = sha1(raw.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(id.get("fingerprint"), Some(&Value::Str(fp[..16].to_string())));

    let mut data = Map::new();
    data.insert("base_map", Value::Object(id.clone()));
    assert_eq!(classify_base_map(&data, &level, "m.json"), "exact");
    let other = j(r#"{"things": [{"properties": {"id": "zz"}}]}"#);
    assert_eq!(classify_base_map(&data, &other, "m.json"), "related");
    assert_eq!(classify_base_map(&data, &other, "n.json"), "incompatible");
    data.insert("level", level.clone());
    assert_eq!(classify_base_map(&data, &level_with_extra(), "n.json"), "related");
    assert_eq!(classify_base_map(&Map::new(), &level, ""), "related");
}

fn level_with_extra() -> Value {
    j(r#"{"things": [{"properties": {"id": "t1"}}, {"properties": {"id": "t2"}}, {"properties": {"id": "new"}}]}"#)
}

#[test]
fn cells_flatten() {
    let cells = obj(r#"{"a": {"things": [1], "brushes": [2]}, "b": 5, "c": {"things": null, "brushes": [3]}}"#);
    assert_eq!(Value::Object(flatten_cell_deltas(&cells)), j(r#"{"things": [1], "brushes": [2, 3]}"#));
}

/// A package written in the exporter's layout reads back through FioPackage.
#[test]
fn package_writer_round_trip() {
    let raw = br#"{"version": 4, "brushes": [], "things": [], "terrain_data": {"id": "t", "paint_stamps": [{"id": "s"}]}}"#;
    let doc = parse(std::str::from_utf8(raw).unwrap()).unwrap().as_object().unwrap().clone();
    let (start, errors) = prepare_map("maps/start.json", raw, &doc, None, None, "start.paint");
    assert!(errors.is_empty());
    // Inline paint was split out: the map is re-encoded minified (one line)
    // and the paint goes beside it.
    assert!(matches!(&start.source, MapSource::Json { minified: true, .. }));
    assert!(start.paint.is_some());
    let marked = br#"{"terrain_data": {"paint_file": true}}"#;
    let mdoc = parse(std::str::from_utf8(marked).unwrap()).unwrap().as_object().unwrap().clone();
    let (next, errors) = prepare_map("maps/sub/next.json", marked, &mdoc, None, None, "next.paint");
    assert_eq!(errors, ["next.paint was not found so this map will not display paint/stamps"]);
    assert_eq!(next.source, MapSource::Raw(marked.to_vec()));

    let manifest = obj(r#"{"title": "Demo", "map_path": "maps/start.json", "plugins": ["x"]}"#);
    let mut cutscenes = BTreeMap::new();
    cutscenes.insert("cutscenes/intro.json".to_string(), br#"{"camera": []}"#.to_vec());
    let mut assets = BTreeMap::new();
    assets.insert("assets/textures/floor.png".to_string(), b"floor".to_vec());
    assets.insert("assets/sounds/beep.wav".to_string(), b"beep".to_vec());
    let maps: Vec<PackagedMap> = vec![start, next];
    let blob = write_package(Vec::new(), &manifest, &maps, &cutscenes, &assets).unwrap();

    let mut pak = FioPackage::from_bytes(blob.clone()).unwrap();
    let order: Vec<String> = fio_format::zip::ZipArchive::from_bytes(blob).unwrap().names().map(str::to_string).collect();
    assert_eq!(
        order,
        ["metadata.json", "maps/start.paint", "maps/start.json", "maps/sub/next.json", "cutscenes/intro.json",
         "assets/sounds/beep.wav", "assets/textures/floor.png"]
    );
    assert_eq!(pak.title(), "Demo");
    assert_eq!(pak.required_plugins(), ["x"]);
    assert_eq!(pak.list_maps(), ["maps/start.json", "maps/sub/next.json"]);
    let level = pak.load_start_map().unwrap();
    assert_eq!(level.get("terrain_data").unwrap(), &j(r#"{"id": "t", "paint_stamps": [{"id": "s"}]}"#));
    assert_eq!(pak.read_asset("beep.wav").unwrap(), b"beep");
    assert_eq!(pak.read_asset("assets/sound/beep.wav").unwrap(), b"beep");
    assert_eq!(pak.load_json("cutscenes/intro.json").unwrap(), j(r#"{"camera": []}"#));
    // The manifest is indent=2.
    let meta = pak.archive().read("metadata.json").unwrap();
    assert!(meta.starts_with(b"{\n  \"title\": \"Demo\""));
}

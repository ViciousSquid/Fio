//! Regression tests for plugin-entity parity with the Python reference.
//! These do not need the generated fixtures, so they always run.
//!
//! Background: `editor.things.UnresolvedThing.to_dict` (a record of a type no
//! registered class claims) writes the record back verbatim with
//! `pos = [float(v) for v in self.pos]`, while a resolved class keeps `pos`
//! exactly as authored and seeds its defaults with `setdefault` (appended
//! after the authored keys). The differential fixtures were emitted with all
//! shipped plugins loaded (root `conftest.py`), so a BigWorldSettings record
//! must resolve: int `pos`, plus `editor_streaming` / `terrain_stream`.

use fio_entities::plugins::register_shipped_plugins;
use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_json::{parse_bytes, parse, Value};
use std::path::PathBuf;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn with_plugins(env: EntityEnv) -> Registry {
    let mut r = Registry::core(env);
    register_shipped_plugins(&mut r).unwrap();
    r
}

/// `plugins/bigworld/config.py::FIELDS`, in order, with their defaults.
fn bigworld_fields() -> Vec<(&'static str, Value)> {
    vec![
        ("enabled", Value::Bool(true)),
        ("editor_streaming", Value::Bool(true)),
        ("activation_radius", Value::Float(2048.0)),
        ("deactivation_radius", Value::Float(2304.0)),
        ("sim_near_radius", Value::Float(1024.0)),
        ("show_cell_debug", Value::Bool(false)),
        ("terrain_fill", Value::Bool(false)),
        ("terrain_infinite", Value::Bool(false)),
        ("terrain_stream_radius", Value::Float(0.0)),
        ("terrain_stream", Value::Bool(false)),
        ("disk_streaming", Value::Bool(false)),
    ]
}

fn keys(v: &Value) -> Vec<String> {
    v.as_object().unwrap().iter().map(|(k, _)| k.clone()).collect()
}

/// A saved BigWorldSettings that predates `editor_streaming` and
/// `terrain_stream` (the shape shipped in `maps/BigWorld_streaming_test.json`).
const OLD_RECORD: &str = r#"{"type": "bigworldsettings", "pos": [0, 32, 0],
  "properties": {"type": "bigworldsettings", "name": "BigWorldSettings_1",
    "id": "8e4e9246-3521-46ce-9dab-c23c437c120a", "enabled": true,
    "activation_radius": 2048.0, "deactivation_radius": 2304.0,
    "show_cell_debug": true, "terrain_fill": true, "terrain_infinite": true,
    "terrain_stream_radius": 0.0, "io_enabled": true, "sim_near_radius": 1024.0,
    "disk_streaming": false, "render_mode": "billboard",
    "sprite_path": "plugins/bigworld/assets/bigworldsettings.png",
    "sprite_size": [64.0, 64.0]},
  "io_connections": []}"#;

#[test]
fn resolved_bigworld_keeps_int_pos_and_appends_missing_defaults() {
    let r = with_plugins(EntityEnv::default());
    let rec = parse(OLD_RECORD).unwrap();
    let t = r.from_dict(&rec, &mut EntityContext::deterministic()).unwrap().unwrap();
    assert_eq!(t.class_name(), "BigWorldSettings");
    let out = t.to_dict();
    // Resolved Thing: pos as authored, ints stay ints.
    assert_eq!(out.get("pos"), Some(&Value::Array(vec![Value::Int(0), Value::Int(32), Value::Int(0)])));
    let props = out.get("properties").unwrap();
    // Authored values win over defaults (setdefault, not assignment).
    assert_eq!(props.get("show_cell_debug"), Some(&Value::Bool(true)));
    assert_eq!(props.get("terrain_fill"), Some(&Value::Bool(true)));
    // The two fields the old record lacks are seeded, after every authored key.
    let k = keys(props);
    assert_eq!(&k[k.len() - 2..], ["editor_streaming", "terrain_stream"]);
    assert_eq!(props.get("editor_streaming"), Some(&Value::Bool(true)));
    assert_eq!(props.get("terrain_stream"), Some(&Value::Bool(false)));
}

#[test]
fn unregistered_bigworld_is_unresolved_verbatim_with_float_pos() {
    // The editor without the plugin: the record survives untouched except
    // that pos is written as floats, and no defaults are seeded.
    let r = Registry::core(EntityEnv::default());
    let rec = parse(OLD_RECORD).unwrap();
    let t = r.from_dict(&rec, &mut EntityContext::deterministic()).unwrap().unwrap();
    assert_eq!(t.class_name(), "UnresolvedThing");
    let out = t.to_dict();
    assert_eq!(out.get("pos"), Some(&Value::Array(vec![Value::Float(0.0), Value::Float(32.0), Value::Float(0.0)])));
    let props = out.get("properties").unwrap();
    assert_eq!(props.get("editor_streaming"), None);
    assert_eq!(props.get("terrain_stream"), None);
    assert_eq!(props, rec.get("properties").unwrap());
}

#[test]
fn shipped_bigworld_map_record_resolves_with_plugins() {
    let bytes = std::fs::read(repo().join("maps/BigWorld_streaming_test.json")).unwrap();
    let map = parse_bytes(&bytes).unwrap();
    let things = map.get("things").and_then(Value::as_array).unwrap();
    let rec = things
        .iter()
        .find(|t| t.get("type").and_then(Value::as_str) == Some("bigworldsettings"))
        .expect("map carries a BigWorldSettings");
    let r = with_plugins(EntityEnv::from_project_root(&repo()));
    let out = r.from_dict(rec, &mut EntityContext::deterministic()).unwrap().unwrap().to_dict();
    assert_eq!(out.get("pos"), rec.get("pos"), "resolved Things keep authored pos verbatim");
    let props = out.get("properties").unwrap();
    for (key, _) in bigworld_fields() {
        assert!(props.get(key).is_some(), "missing BigWorld field {key}");
    }
}

#[test]
fn fresh_bigworld_settings_seed_config_fields_in_order() {
    let r = with_plugins(EntityEnv::default());
    let t = r.construct("BigWorldSettings", None, None, &mut EntityContext::deterministic()).unwrap();
    let out = t.to_dict();
    assert_eq!(out.get("pos"), Some(&Value::Array(vec![Value::Int(0), Value::Int(0), Value::Int(0)])));
    let props = out.get("properties").unwrap();
    let k = keys(props);
    let fields = bigworld_fields();
    let start = k.iter().position(|x| x == "enabled").unwrap();
    let got: Vec<&str> = k[start..start + fields.len()].iter().map(String::as_str).collect();
    let want: Vec<&str> = fields.iter().map(|(n, _)| *n).collect();
    assert_eq!(got, want);
    for (key, v) in &fields {
        assert_eq!(props.get(key), Some(v), "{key}");
    }
    assert_eq!(&k[start + fields.len()..], ["render_mode", "sprite_path", "sprite_size"]);
}

#[test]
fn deathmatch_flag_sprite_is_absolute_under_project_root() {
    // plugins/deathmatch/entities.py: str(Path(__file__).parent / 'sprites' / f)
    let env = EntityEnv::from_project_root(&repo());
    let dir = PathBuf::from(&env.plugin_dir);
    assert!(dir.is_absolute(), "{}", env.plugin_dir);
    assert!(!env.plugin_dir.contains(".."), "{}", env.plugin_dir);
    assert_eq!(dir, std::fs::canonicalize(repo().join("plugins")).unwrap());
    let r = with_plugins(env);
    let mut cx = EntityContext::deterministic();
    let red = r.construct("DeathmatchFlag", None, None, &mut cx).unwrap();
    let want = dir.join("deathmatch").join("sprites").join("red_flag.png");
    assert_eq!(red.properties.get("sprite_path"), Some(&Value::Str(want.to_string_lossy().into_owned())));
    let blue = parse(r#"{"team": "blue"}"#).unwrap();
    let blue = r.construct("DeathmatchFlag", None, blue.as_object().cloned(), &mut cx).unwrap();
    let want = dir.join("deathmatch").join("sprites").join("blue_flag.png");
    assert_eq!(blue.properties.get("sprite_path"), Some(&Value::Str(want.to_string_lossy().into_owned())));
}

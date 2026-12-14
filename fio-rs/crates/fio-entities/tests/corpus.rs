//! Every `things` record of every shipped map through `from_dict` and
//! `to_dict`, as `EditorState.load_from_data` / `get_level_data` do it
//! (without the world-level passes: id de-duplication, portal groups,
//! PlayerStart settling, item sync).

use fio_entities::prop::is_physics_setting;
use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_json::{dumps_compact, parse_bytes, Value};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn maps() -> Vec<(String, Value)> {
    let Ok(rd) = std::fs::read_dir(root().join("maps")) else {
        return vec![];
    };
    let mut out: Vec<(String, Value)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().to_string(),
                parse_bytes(&std::fs::read(&p).unwrap()).unwrap(),
            )
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// With the shipped plugins registered, no shipped record stays unresolved,
/// and plugin records round-trip to a fixed point too.
#[test]
fn shipped_maps_with_plugins_resolve_everything() {
    let maps = maps();
    let mut registry = Registry::core(EntityEnv::from_project_root(&root()));
    fio_entities::plugins::register_shipped_plugins(&mut registry).unwrap();
    let mut plugin_things = 0;
    for (name, map) in &maps {
        let mut cx = EntityContext::deterministic();
        for (i, rec) in map
            .get("things")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let Some(t) = registry.from_dict(rec, &mut cx).unwrap() else {
                continue;
            };
            assert_ne!(t.class_name(), "UnresolvedThing", "{name}[{i}]");
            // The streaming switch: Python's plugin class `BigWorldSettings`,
            // this engine's core `BigWorld` (the one deliberate type-name
            // deviation, see `core_types::streaming_switch_class`). A record
            // saved under the old name loads, is saved as `bigworld`, and
            // that reloads to a fixed point.
            if t.class_name() == "BigWorld" {
                plugin_things += 1;
                let out = t.to_dict();
                assert_eq!(
                    out.get("type").and_then(Value::as_str),
                    Some("bigworld"),
                    "{name}[{i}]"
                );
                assert_eq!(
                    props(&out)
                        .and_then(|p| p.get("type"))
                        .and_then(Value::as_str),
                    Some("bigworld")
                );
                let again = registry
                    .from_dict(&out, &mut cx)
                    .unwrap()
                    .unwrap()
                    .to_dict();
                assert_eq!(dumps_compact(&again), dumps_compact(&out));
            }
        }
    }
    assert!(maps.is_empty() || plugin_things > 0);
}

fn props(v: &Value) -> Option<&fio_json::Map> {
    v.get("properties").and_then(Value::as_object)
}

#[test]
fn shipped_map_things_round_trip() {
    let maps = maps();
    if maps.is_empty() {
        eprintln!("no maps directory; skipping");
        return;
    }
    let registry = Registry::core(EntityEnv::from_project_root(&root()));
    let (mut total, mut unresolved, mut retyped, mut first_save_changed) = (0, 0, 0, 0);
    let mut by_class: std::collections::BTreeMap<String, usize> = Default::default();
    for (name, map) in &maps {
        let mut cx = EntityContext::deterministic();
        let records = map
            .get("things")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for (i, rec) in records.iter().enumerate() {
            let at = format!("{name} things[{i}]");
            total += 1;
            let thing = registry
                .from_dict(rec, &mut cx)
                .unwrap_or_else(|e| panic!("{at}: {e}"));
            let has_type = rec.get("type").is_some_and(Value::truthy);
            let Some(thing) = thing else {
                assert!(!has_type, "{at}: a typed record was dropped");
                continue;
            };
            *by_class.entry(thing.class_name().to_string()).or_default() += 1;
            let out = thing.to_dict();

            // Ids are preserved (and a record without one got one).
            let in_id = props(rec).and_then(|p| p.get("id"));
            let out_id = props(&out).and_then(|p| p.get("id"));
            match in_id {
                Some(id) => assert_eq!(Some(id), out_id, "{at}: id changed"),
                None => assert!(out_id.is_some(), "{at}: no id after save"),
            }

            if thing.class_name() == "UnresolvedThing" {
                unresolved += 1;
                eprintln!("{at}: unresolved type {:?}", rec.get("type"));
                let mut expect = rec.as_object().unwrap().clone();
                if let Some(Value::Array(p)) = rec.get("pos") {
                    expect.insert(
                        "pos",
                        Value::Array(
                            p.iter()
                                .map(|v| Value::Float(v.as_f64().unwrap()))
                                .collect(),
                        ),
                    );
                }
                assert_eq!(
                    dumps_compact(&out),
                    dumps_compact(&Value::Object(expect)),
                    "{at}: unresolved record not verbatim"
                );
            } else {
                // The type token is the record's unless the class rewrote it
                // (legacy model -> prop, a Prop with physics -> prop_physics,
                // a token spelled without its underscore).
                let tin = rec.get("type").and_then(Value::as_str).unwrap();
                let tout = out.get("type").and_then(Value::as_str).unwrap();
                if tin != tout {
                    retyped += 1;
                    let norm = |s: &str| s.replace('_', "").to_lowercase();
                    // `bigworldsettings` -> `bigworld`: the streaming switch's
                    // one deliberate rename.
                    let ok = norm(tin) == norm(tout)
                        || (norm(tin) == "model" && tout == "prop")
                        || (norm(tin) == "prop" && tout == "prop_physics")
                        || (norm(tin) == "bigworldsettings" && tout == "bigworld");
                    assert!(ok, "{at}: type {tin} saved as {tout}");
                }
                // A first save carries every property the class declares.
                let p = props(&out).unwrap();
                for k in thing
                    .class
                    .defaults
                    .keys()
                    .filter(|k| *k != "_io_connections")
                {
                    assert!(p.contains_key(k), "{at}: default {k} missing after save");
                }
                // And loses nothing authored, except what normalisation drops.
                if let Some(pin) = props(rec) {
                    for k in pin.keys() {
                        let dropped = k == "_io_connections"
                            || (thing.class_name() == "Decal" && k == "decal_type")
                            || (thing.class_name() == "Effect" && (k == "size" || k == "scale"))
                            || (thing.class_name() == "Prop" && is_physics_setting(k))
                            || k == "collect_weapon";
                        assert!(dropped || p.contains_key(k), "{at}: authored {k} lost");
                    }
                }
                // The I/O list survives (normalised).
                let nin = rec
                    .get("io_connections")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                assert_eq!(
                    out.get("io_connections")
                        .and_then(Value::as_array)
                        .unwrap()
                        .len(),
                    nin,
                    "{at}: connections"
                );
                if dumps_compact(&out) != dumps_compact(rec) {
                    first_save_changed += 1;
                }
            }

            // Load the saved record and save again: a fixed point.
            let again = registry
                .from_dict(&out, &mut cx)
                .unwrap()
                .unwrap()
                .to_dict();
            assert_eq!(
                dumps_compact(&again),
                dumps_compact(&out),
                "{at}: second save differs"
            );
        }
    }
    eprintln!(
        "{} maps, {total} things, {unresolved} unresolved, {retyped} retyped, {first_save_changed} changed by a first save; {by_class:?}",
        maps.len()
    );
    assert!(total > 0);
}

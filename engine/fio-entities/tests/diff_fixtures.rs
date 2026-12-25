//! Differential comparison with fixtures emitted by the Python reference
//! (`diff/python/test_emit_entity_fixtures.py`). Skips when
//! `tests/diff/fixtures/entities` does not exist.

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_json::{dumps_compact, parse_bytes, Value};
use std::path::PathBuf;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn fixtures() -> PathBuf {
    repo().join("tests/diff/fixtures/entities")
}

/// The registry with Python's shipped plugins' classes that are core ones
/// here (the fixtures were emitted with them all loaded).
fn python_registry() -> Registry {
    Registry::core(EntityEnv::from_project_root(&repo()))
}

/// The one plugin's file a record of the fixtures names has moved
/// (`fio_entities::goals::moved_file`).
fn move_files(value: &mut Value) {
    let props = value.as_object_mut().and_then(|r| r.get_mut("properties"));
    let path = props
        .and_then(Value::as_object_mut)
        .and_then(|p| p.get_mut("sprite_path"));
    if let Some(Value::Str(path)) = path {
        if path
            .replace('\\', "/")
            .ends_with("plugins/bigworld/assets/bigworldsettings.png")
        {
            *path = "assets/sprites/bigworldsettings.png".into();
        }
    }
}

/// The one deliberate difference from Python's serialised form: its plugin
/// class `BigWorldSettings` (type `bigworldsettings`) is this engine's core
/// `BigWorld` (type `bigworld`) -- see
/// `fio_entities::core_types::streaming_switch_class`. Python's expected
/// record is renamed to match: the record's and the properties' `type`,
/// and, with `fresh`, the name a new entity is given from its class name
/// (`BigWorldSettings_1` -> `BigWorld_1`). Nothing else is touched.
fn rename_streaming_switch(want: &mut Value, fresh: bool) {
    let Some(rec) = want.as_object_mut() else {
        return;
    };
    if rec.get("type").and_then(Value::as_str) != Some("bigworldsettings") {
        return;
    }
    rec.insert("type", "bigworld".into());
    if let Some(props) = rec.get_mut("properties").and_then(Value::as_object_mut) {
        if props.get("type").and_then(Value::as_str) == Some("bigworldsettings") {
            props.insert("type", "bigworld".into());
        }
        if fresh {
            if let Some(Value::Str(name)) = props.get_mut("name") {
                if let Some(n) = name.strip_prefix("BigWorldSettings_") {
                    *name = format!("BigWorld_{n}");
                }
            }
        }
    }
}

#[test]
fn map_round_trips_match_python() {
    let dir = fixtures().join("maps");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        eprintln!("no entity fixtures at {}; skipping", dir.display());
        return;
    };
    let registry = python_registry();
    let mut compared = 0;
    let mut failures = Vec::new();
    for e in rd.flatten() {
        let fixture = parse_bytes(&std::fs::read(e.path()).unwrap()).unwrap();
        let name = fixture
            .get("map")
            .and_then(Value::as_str)
            .unwrap()
            .to_string();
        // (One no longer shipped, or changed since, is kept with the recordings.)
        let kept = repo().join("tests/diff/fixtures/maps").join(&name);
        let file = if fio_format::pack_maps::is_file(&kept) {
            kept
        } else {
            repo().join("maps").join(&name)
        };
        let map = parse_bytes(&fio_format::pack_maps::read(&file).unwrap()).unwrap();
        let things = map
            .get("things")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut cx = EntityContext::deterministic();
        for rec in fixture.get("records").and_then(Value::as_array).unwrap() {
            let i = rec.get("index").and_then(Value::as_i64).unwrap() as usize;
            let mut want = rec.get("output").unwrap().clone();
            let mut got = match registry.from_dict(&things[i], &mut cx) {
                Ok(Some(t)) => t.to_dict(),
                Ok(None) => Value::Null,
                Err(err) => Value::Str(format!("error: {err}")),
            };
            // (A key of Rust's own, set on a map since it was recorded.)
            let own = got.as_object_mut().and_then(|g| g.get_mut("properties"));
            if let Some(Value::Object(p)) = own {
                p.remove("radiosity");
            }
            rename_streaming_switch(&mut want, false);
            move_files(&mut want);
            compared += 1;
            if dumps_compact(&got) != dumps_compact(&want) {
                failures.push(format!(
                    "{name}[{i}]:\n  python {}\n  rust   {}",
                    dumps_compact(&want),
                    dumps_compact(&got)
                ));
            }
        }
    }
    eprintln!("compared {compared} records");
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn fresh_defaults_match_python() {
    let path = fixtures().join("defaults.json");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("no {}; skipping", path.display());
        return;
    };
    let fixture = parse_bytes(&bytes).unwrap();
    let registry = python_registry();
    let mut failures = Vec::new();
    for (class, want) in fixture.as_object().unwrap().iter() {
        // (Deathmatch is no part of Fio 4; Tidy's two are Goal and Receptacle,
        // with more to them: `things.rs`.)
        if class.starts_with("Deathmatch") || class.starts_with("Tidy") {
            continue;
        }
        let mut cx = EntityContext::deterministic();
        let mut want = want.clone();
        rename_streaming_switch(&mut want, true);
        let class = if class == "BigWorldSettings" {
            "BigWorld"
        } else {
            class.as_str()
        };
        let got = registry
            .construct(class, None, None, &mut cx)
            .unwrap()
            .to_dict();
        move_files(&mut want);
        if dumps_compact(&got) != dumps_compact(&want) {
            failures.push(format!(
                "{class}:\n  python {}\n  rust   {}",
                dumps_compact(&want),
                dumps_compact(&got)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

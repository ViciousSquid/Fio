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

/// The registry the Python fixtures were emitted under. The repository's
/// root `conftest.py` (`_plugins_loaded_before_isolation`, session-scoped and
/// autouse) calls `plugins.manager.load_plugins()` before any test runs, so
/// every shipped plugin's entity classes are registered when
/// `test_emit_entity_fixtures.py` runs. Comparing against `Registry::core`
/// alone would make plugin records `UnresolvedThing`s — verbatim record,
/// float `pos`, no seeded defaults — which is not what Python produced.
fn python_registry() -> Registry {
    let mut r = Registry::core(EntityEnv::from_project_root(&repo()));
    fio_entities::plugins::register_shipped_plugins(&mut r).unwrap();
    r
}

/// Python's plugin classes serialize some defaults from absolute
/// `Path(__file__)` values. Those prefixes necessarily differ between the
/// developer checkout that emitted the fixture and this test checkout. Keep
/// the meaningful project-relative path exact while replacing only that
/// machine-specific prefix.
fn normalize_project_paths(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if key == "sprite_path" {
                    if let Value::Str(path) = child {
                        let normalized = path.replace('\\', "/");
                        if let Some(index) = normalized.find("/plugins/") {
                            *path = format!("$PROJECT_ROOT{}", &normalized[index..]);
                        } else if normalized.starts_with("plugins/") {
                            *path = format!("$PROJECT_ROOT/{normalized}");
                        }
                    }
                } else {
                    normalize_project_paths(child);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                normalize_project_paths(item);
            }
        }
        _ => {}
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
            normalize_project_paths(&mut want);
            normalize_project_paths(&mut got);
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
        let mut cx = EntityContext::deterministic();
        let mut want = want.clone();
        rename_streaming_switch(&mut want, true);
        let class = if class == "BigWorldSettings" {
            "BigWorld"
        } else {
            class.as_str()
        };
        let mut got = registry
            .construct(class, None, None, &mut cx)
            .unwrap()
            .to_dict();
        normalize_project_paths(&mut want);
        normalize_project_paths(&mut got);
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

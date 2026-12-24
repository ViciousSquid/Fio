//! Differential fixtures written by `diff/python/test_emit_format_fixtures.py`.
//! Each fixture carries its inputs; this replays them and compares. Skips
//! (passes) when `tests/diff/fixtures/format/` has not been generated.

use fio_format::fiopak::{normalize, FioPackage};
use fio_format::level::validate_level_data;
use fio_format::pycompat::PyExc;
use fio_format::savegame::{read_text, SaveError};
use fio_format::terrain_stamp::{apply_stamp_delta, split_level};
use fio_format::validation::{validate_level, validate_snapshot, ValidationError};
use fio_format::zip::{self, DEFLATED};
use fio_json::{Map, Value};
use std::path::PathBuf;

fn fixture(name: &str) -> Option<Value> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/diff/fixtures/format").join(name);
    let bytes = std::fs::read(&p).ok()?;
    Some(fio_json::parse_bytes(&bytes).unwrap_or_else(|e| panic!("{}: {e}", p.display())))
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn exc_name(k: PyExc) -> &'static str {
    match k {
        PyExc::ValueError => "ValueError",
        PyExc::TypeError => "TypeError",
        PyExc::OverflowError => "OverflowError",
    }
}

fn outcome(r: Result<(), ValidationError>) -> Value {
    match r {
        Ok(()) => Value::Null,
        Err(e) => {
            let mut m = Map::new();
            m.insert("type", Value::Str(exc_name(e.kind).into()));
            m.insert("message", Value::Str(e.message));
            Value::Object(m)
        }
    }
}

#[test]
fn validation_matches_python() {
    let Some(cases) = fixture("validation.json") else {
        eprintln!("no format fixtures; skipping");
        return;
    };
    let mut failures = Vec::new();
    for case in cases.as_array().unwrap() {
        let doc = case.get("doc").unwrap();
        let got = match s(case.get("kind").unwrap()) {
            "level_data" => outcome(validate_level_data(doc)),
            "level" => {
                let partial = case.get("partial").and_then(Value::as_bool).unwrap_or(false);
                let at = case.get("where").and_then(Value::as_str).unwrap_or("map");
                outcome(validate_level(doc, partial, at))
            }
            "snapshot" => outcome(validate_snapshot(doc.as_object().unwrap())),
            other => panic!("unknown kind {other}"),
        };
        if &got != case.get("error").unwrap() {
            failures.push(format!("{}: python {} / rust {}", s(case.get("name").unwrap()), case.get("error").unwrap(), got));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn savegame_read_matches_python() {
    let Some(cases) = fixture("savegame_read.json") else { return };
    let path = "/fixture/dir/slot.fiosave";
    for case in cases.as_array().unwrap() {
        let name = s(case.get("name").unwrap());
        let got = read_text(path, s(case.get("text").unwrap()));
        match (got, case.get("data"), case.get("error")) {
            (Ok(data), Some(want), _) => assert_eq!(&Value::Object(data), want, "{name}"),
            (Err(SaveError::Invalid { kind, message }), _, Some(want)) => {
                assert_eq!(exc_name(kind), s(want.get("type").unwrap()), "{name}");
                assert_eq!(message.replace(path, "<path>"), s(want.get("message").unwrap()), "{name}");
            }
            (other, _, _) => panic!("{name}: {other:?} vs {case}"),
        }
    }
}

fn result_of(r: Result<Value, String>) -> Value {
    let mut m = Map::new();
    match r {
        Ok(v) => m.insert("ok", v),
        Err(e) => m.insert("error", Value::Str(e)),
    };
    Value::Object(m)
}

fn strs(v: Vec<String>) -> Value {
    Value::Array(v.into_iter().map(Value::Str).collect())
}

#[test]
fn fiopak_matches_python() {
    let Some(cases) = fixture("fiopak.json") else { return };
    for case in cases.as_array().unwrap() {
        let name = s(case.get("name").unwrap());
        let entries: Vec<(String, Vec<u8>)> = case
            .get("entries")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let a = e.as_array().unwrap();
                (s(&a[0]).to_string(), s(&a[1]).as_bytes().to_vec())
            })
            .collect();
        let refs: Vec<(&str, &[u8], u16)> = entries.iter().map(|(n, d)| (n.as_str(), d.as_slice(), DEFLATED)).collect();
        let pak = FioPackage::from_bytes(zip::build(&refs).unwrap());
        if let Some(err) = case.get("open_error") {
            assert_eq!(pak.unwrap_err().0, s(err), "{name}");
            continue;
        }
        let mut pak = pak.unwrap_or_else(|e| panic!("{name}: {e}"));
        let check = |what: &str, got: Value| {
            assert_eq!(&got, case.get(what).unwrap(), "{name}: {what}");
        };
        check("namelist", strs(pak.namelist()));
        check("list_maps", strs(pak.list_maps()));
        check("title", Value::Str(pak.title()));
        check("metadata", Value::Object(pak.metadata().clone()));
        check("required_plugins", strs(pak.required_plugins()));
        check("start_map", result_of(pak.start_map_path().map(Value::Str).map_err(|e| e.0)));
        check("load_start_map", result_of(pak.load_start_map().map(Value::Object).map_err(|e| e.0)));
        let queries: Vec<String> = case.get("resolve").unwrap().as_object().unwrap().keys().map(|k| k.to_string()).collect();
        let mut resolve = Map::new();
        let mut has = Map::new();
        let mut read = Map::new();
        for q in &queries {
            resolve.insert(q.clone(), pak.resolve(&normalize(q)).map(Value::Str).unwrap_or(Value::Null));
            has.insert(q.clone(), Value::Bool(pak.has_asset(q)));
        }
        for q in &queries {
            let d = pak.read_asset(q).map(|d| Value::Str(d.iter().map(|&b| b as char).collect())).unwrap_or(Value::Null);
            read.insert(q.clone(), d);
        }
        check("resolve", Value::Object(resolve));
        check("has_asset", Value::Object(has));
        check("read_asset", Value::Object(read));
        let mut member = Map::new();
        for m in case.get("member").unwrap().as_object().unwrap().keys() {
            member.insert(m.clone(), pak.member(Some(m)).map(Value::Str).unwrap_or(Value::Null));
        }
        check("member", Value::Object(member));
        let mut rm = Vec::new();
        for row in case.get("resolve_map").unwrap().as_array().unwrap() {
            let a = row.as_array().unwrap();
            let r = pak.resolve_map(s(&a[0]), s(&a[1])).map(Value::Str).map_err(|e| e.0);
            rm.push(Value::Array(vec![a[0].clone(), a[1].clone(), result_of(r)]));
        }
        check("resolve_map", Value::Array(rm));
    }
}

#[test]
fn terrain_stamp_matches_python() {
    let Some(cases) = fixture("terrain_stamp.json") else { return };
    for case in cases.as_array().unwrap() {
        let level = case.get("level").unwrap().as_object().unwrap();
        match s(case.get("op").unwrap()) {
            "split" => {
                let (map, paint) = split_level(level).unwrap();
                assert_eq!(&Value::Object(map), case.get("map").unwrap(), "{case}");
                assert_eq!(&paint.map(Value::Object).unwrap_or(Value::Null), case.get("paint").unwrap(), "{case}");
            }
            _ => {
                let mut l = level.clone();
                apply_stamp_delta(&mut l, case.get("delta").unwrap());
                assert_eq!(&Value::Object(l), case.get("result").unwrap(), "{case}");
            }
        }
    }
}

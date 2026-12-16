//! Mass editing against the Python reference: `convert_prop` (Convert To >
//! Prop Physics / Prop) and `scaled_mass`, from
//! `fio-rs/diff/python/emit_mass_fixtures.py`
//! (`fio-rs/diff/fixtures/mass/mass.json`). Properties are compared as
//! saved text, key order included. Skips when the fixture is absent.

use fio_entities::prop::{convert_prop, scaled_mass};
use fio_json::{dumps_compact, parse_bytes, Value};
use std::path::PathBuf;

fn fixture() -> Option<Value> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../diff/fixtures/mass/mass.json");
    std::fs::read(p).ok().map(|b| parse_bytes(&b).unwrap())
}

#[test]
fn convert_prop_matches_python() {
    let Some(doc) = fixture() else {
        eprintln!("skipped: no mass fixtures (run diff/python/emit_mass_fixtures.py)");
        return;
    };
    let cases = doc.get("convert").and_then(Value::as_array).unwrap();
    assert!(cases.len() >= 20);
    for (k, c) in cases.iter().enumerate() {
        let mut props = c.get("before").and_then(Value::as_object).unwrap().clone();
        let physics = c.get("physics").and_then(Value::as_bool).unwrap();
        let changed = convert_prop(&mut props, physics);
        assert_eq!(Some(changed), c.get("changed").and_then(Value::as_bool), "case {k}");
        let want = dumps_compact(c.get("after").unwrap());
        let got = dumps_compact(&Value::Object(props));
        assert_eq!(got, want, "case {k} (physics {physics})");
    }
}

#[test]
fn scaled_mass_matches_python() {
    let Some(doc) = fixture() else { return };
    for c in doc.get("scaled_mass").and_then(Value::as_array).unwrap() {
        let old = c.get("old").filter(|v| !v.is_null());
        let new = c.get("new").filter(|v| !v.is_null());
        let got = scaled_mass(c.get("mass").unwrap(), old, new);
        let want = c.get("out").unwrap();
        assert_eq!(dumps_compact(&got), dumps_compact(want), "{}", dumps_compact(c));
    }
}

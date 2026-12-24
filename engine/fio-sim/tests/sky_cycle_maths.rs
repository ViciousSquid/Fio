//! The sky cycle's data and maths against Python's (`engine/sky_cycle.py`),
//! from `tests/diff/fixtures/sky_cycle/maths.json`
//! (`diff/python/emit_sky_cycle_fixtures.py`): parse, time, blends,
//! problems and `fnmatch.fnmatchcase`, exactly.

use fio_json::{Map, Value};
use fio_sim::sky_cycle as sc;

fn fixture() -> Value {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read(format!("{root}/tests/diff/fixtures/sky_cycle/maths.json")).expect("run diff/python/emit_sky_cycle_fixtures.py");
    fio_json::parse_bytes(&text).unwrap()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn list(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}

/// Numbers as numbers, the rest structurally.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|((k, v), (l, w))| k == l && same(v, w))
        }
        (Value::Bool(_), _) | (_, Value::Bool(_)) => a == b,
        _ => match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => x == y,
            _ => a == b,
        },
    }
}

fn rgb(c: Option<[f64; 3]>) -> Value {
    c.map_or(Value::Null, |c| Value::Array(c.iter().map(|&x| Value::Float(x)).collect()))
}

#[test]
fn time_and_blends_match_python() {
    let fx = fixture();
    let cycles = fx.get("cycles").unwrap().as_object().unwrap();
    assert_eq!(cycles.len(), 2);
    for (name, case) in cycles.iter() {
        let cycle = sc::parse(case.get("value")).expect("a cycle");
        assert_eq!(sc::duration(&cycle), f(case.get("duration").unwrap()), "{name}");
        assert_eq!(sc::transitions(&cycle) as f64, f(case.get("transitions").unwrap()), "{name}");
        for row in list(case.get("position").unwrap()) {
            let r = list(row);
            let (a, b, t) = sc::position(&cycle, f(&r[0]));
            assert_eq!((a as f64, b as f64), (f(&r[1]), f(&r[2])), "{name} position {:?}", r[0]);
            assert_eq!(t.to_bits(), f(&r[3]).to_bits(), "{name} position {:?}: {t}", r[0]);
        }
        for row in list(case.get("stage_of").unwrap()) {
            let r = list(row);
            assert_eq!(sc::stage_of(&cycle, f(&r[0])).to_bits(), f(&r[1]).to_bits(), "{name} stage_of {:?}", r[0]);
        }
        for row in list(case.get("clock_at_stage").unwrap()) {
            let r = list(row);
            assert_eq!(sc::clock_at_stage(&cycle, f(&r[0])).to_bits(), f(&r[1]).to_bits(), "{name} clock_at_stage {:?}", r[0]);
        }
        let skies: Vec<Value> = sc::keyframe_skies(&cycle, "map.webp").into_iter().map(Value::Str).collect();
        assert!(same(&Value::Array(skies), case.get("skies").unwrap()), "{name} skies");
        let classic: Vec<Value> = cycle.keyframes.iter().map(|k| rgb(k.classic)).collect();
        assert!(same(&Value::Array(classic), case.get("classic").unwrap()), "{name} classic");
        let mut base = Map::new();
        base.insert("hd_tint", fio_json::parse("[10, 20, 30]").unwrap());
        base.insert("hd_vignette", Value::Str("0.4".into()));
        for row in list(case.get("blend_hd").unwrap()) {
            let r = list(row);
            let got = sc::blend_hd(&cycle, f(&r[0]) as usize, f(&r[1]) as usize, f(&r[2]), &base);
            assert!(same(&Value::Object(got.clone()), &r[3]), "{name} blend_hd {r:?}: {got:?}");
        }
        for row in list(case.get("blend_classic").unwrap()) {
            let r = list(row);
            let got = sc::blend_classic(&cycle, f(&r[0]) as usize, f(&r[1]) as usize, f(&r[2]));
            assert!(same(&rgb(got), &r[3]), "{name} blend_classic {r:?}: {got:?}");
        }
    }
}

#[test]
fn problems_match_python_word_for_word() {
    let fx = fixture();
    for row in list(fx.get("problems").unwrap()) {
        let r = list(row);
        let got: Vec<Value> = sc::problems(&r[0]).into_iter().map(Value::Str).collect();
        assert_eq!(&Value::Array(got), &r[1], "problems of {:?}", r[0]);
    }
    for row in list(fx.get("problems_text").unwrap()) {
        let r = list(row);
        let got: Vec<Value> = sc::problems_text(r[0].as_str().unwrap()).into_iter().map(Value::Str).collect();
        assert_eq!(&Value::Array(got), &r[1], "problems of the text {:?}", r[0]);
    }
}

#[test]
fn what_python_cannot_run_parses_to_nothing() {
    let fx = fixture();
    for row in list(fx.get("parse_none").unwrap()) {
        let r = list(row);
        assert_eq!(sc::parse(Some(&r[0])).is_none(), r[1] == Value::Bool(true), "parse {:?}", r[0]);
    }
    assert!(sc::parse(None).is_none());
}

#[test]
fn light_patterns_match_as_fnmatchcase() {
    let fx = fixture();
    let names: Vec<String> = list(fx.get("fnmatch_names").unwrap()).iter().map(|n| n.as_str().unwrap().to_string()).collect();
    for row in list(fx.get("fnmatch").unwrap()) {
        let r = list(row);
        let p = sc::Pattern::new(r[0].as_str().unwrap());
        let got: String = names.iter().map(|n| if p.matches(n) { '1' } else { '0' }).collect();
        assert_eq!(got, r[1].as_str().unwrap(), "pattern {:?} over {names:?}", r[0]);
    }
}

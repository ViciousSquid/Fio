//! Differential replay of the fixtures written by
//! `fio-rs/diff/python/test_emit_logic_fixtures.py`:
//!
//! * `state_values.json` -- `{"cases": [{"fn", "args", "result"}]}`, a grid
//!   swept through `editor/state_values.py`, replayed through
//!   `fio_logic::values`.
//! * `state_io.json` -- `{"cases": [{"capacity", "steps", "after"}]}`, input
//!   sequences through the real LogicState handlers, replayed through
//!   `register_all_input_handlers` on the mock host.
//!
//! Python values are tagged objects (`{"t": "int", "v": "123"}`, ...; see the
//! emitter's docstring). When the fixture directory does not exist the replay
//! tests print a note and pass; the self-check tests exercise the replay
//! code on in-memory fixtures either way.

mod common;

use std::path::PathBuf;

use common::{s, send_from, MockHost};
use fio_json::Value;
use fio_logic::values::{
    arithmetic, clamp, coerce, compare, format_value, is_uuid, out_of_range, parse, split_comparison,
    split_typed_key, storable, to_number, toggled, type_of, Num, StateValue,
};
use fio_logic::{register_all_input_handlers, IoManager};

const MAX_SHOWN: usize = 50;

// ---------------------------------------------------------------------------
// Tagged Python values
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Py {
    None,
    Bool(bool),
    /// Decimal digits, any size.
    Int(String),
    Float(f64),
    Str(String),
    Tuple(Vec<Py>),
    /// Only ever shown (no function under test returns a list).
    #[allow(dead_code)]
    List(Vec<Py>),
    Error(String),
    /// Anything else, as its `repr`; only ever shown.
    #[allow(dead_code)]
    Other(String),
}

fn decode(v: &Value) -> Result<Py, String> {
    let o = v.as_object().ok_or_else(|| format!("tagged value is not an object: {:?}", v))?;
    let t = o.get("t").and_then(Value::as_str).ok_or("tagged value without \"t\"")?;
    let field = || o.get("v").ok_or_else(|| format!("tagged {} without \"v\"", t));
    let text = || -> Result<String, String> {
        field()?.as_str().map(str::to_string).ok_or_else(|| format!("tagged {} with a non-string \"v\"", t))
    };
    let seq = || -> Result<Vec<Py>, String> {
        field()?.as_array().ok_or_else(|| format!("tagged {} with a non-array \"v\"", t))?.iter().map(decode).collect()
    };
    Ok(match t {
        "none" => Py::None,
        "bool" => Py::Bool(field()?.as_bool().ok_or("tagged bool with a non-bool \"v\"")?),
        "int" => Py::Int(text()?),
        "float" => Py::Float(parse_py_float(&text()?)?),
        "str" => Py::Str(text()?),
        "tuple" => Py::Tuple(seq()?),
        "list" => Py::List(seq()?),
        "error" => Py::Error(text()?),
        "other" => Py::Other(text()?),
        other => return Err(format!("unknown tag {:?}", other)),
    })
}

/// A Python float `repr` (`nan`, `inf`, `-inf`, `-0.0`, `1e+300`, ...).
fn parse_py_float(text: &str) -> Result<f64, String> {
    text.parse::<f64>().map_err(|_| format!("bad float repr {:?}", text))
}

/// A Python value as a Rust argument; `None` when it is not representable
/// (an int beyond 64 bits, a container).
fn to_state(p: &Py) -> Option<StateValue> {
    Some(match p {
        Py::None => StateValue::Null,
        Py::Bool(b) => StateValue::Bool(*b),
        Py::Int(d) => StateValue::Int(d.parse::<i64>().ok()?),
        Py::Float(f) => StateValue::Float(*f),
        Py::Str(x) => StateValue::Str(x.clone()),
        _ => return None,
    })
}

fn float_same(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
}

/// The same value *and* the same type (floats by bits, NaN equal to NaN,
/// the sign of zero significant).
fn value_matches(expected: &Py, actual: &StateValue) -> bool {
    match (expected, actual) {
        (Py::None, StateValue::Null) => true,
        (Py::Bool(a), StateValue::Bool(b)) => a == b,
        (Py::Int(d), StateValue::Int(i)) => d.parse::<i64>().ok() == Some(*i),
        (Py::Float(a), StateValue::Float(b)) => float_same(*a, *b),
        (Py::Str(a), StateValue::Str(b)) => a == b,
        _ => false,
    }
}

/// Whether `digits` is an integer literal outside the i64 range.
fn is_big_int(digits: &str) -> bool {
    let body = digits.strip_prefix('-').unwrap_or(digits);
    !body.is_empty() && body.bytes().all(|c| c.is_ascii_digit()) && digits.parse::<i64>().is_err()
}

fn num_matches(expected: &Py, actual: Num) -> bool {
    match (expected, actual) {
        (Py::Int(d), Num::Int(i)) => d.parse::<i64>().ok() == Some(i),
        (Py::Int(d), Num::Big(neg)) => is_big_int(d) && d.starts_with('-') == neg,
        (Py::Float(a), Num::Float(b)) => float_same(*a, b),
        _ => false,
    }
}

fn py_bool(p: &Py) -> Option<bool> {
    match p {
        Py::Bool(b) => Some(*b),
        _ => None,
    }
}

fn py_str(p: &Py) -> Option<&str> {
    match p {
        Py::Str(x) => Some(x),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// state_values.json
// ---------------------------------------------------------------------------

/// The outcome of replaying one case.
enum Outcome {
    Pass,
    /// Not representable on the Rust side (e.g. a non-str where Rust takes
    /// `&str`).
    Skip,
    /// The Rust result, described.
    Mismatch(String),
}

fn check(ok: bool, actual: impl std::fmt::Debug) -> Outcome {
    if ok {
        Outcome::Pass
    } else {
        Outcome::Mismatch(format!("{:?}", actual))
    }
}

/// Replay one `state_values` case.
fn replay_value_case(func: &str, args: &[Py], expected: &Py) -> Outcome {
    if let Py::Error(name) = expected {
        return Outcome::Mismatch(format!("<Python raised {}; Rust cannot>", name));
    }
    let arg = |i: usize| args.get(i).and_then(to_state);
    let arity = |n: usize| args.len() == n;
    macro_rules! need {
        ($e:expr) => {
            match $e {
                Some(v) => v,
                None => return Outcome::Skip,
            }
        };
    }
    match func {
        "parse" if arity(1) => {
            let v = parse(&need!(arg(0)));
            check(value_matches(expected, &v), v)
        }
        "coerce" if arity(2) => {
            let raw = need!(arg(0));
            let type_name = match &args[1] {
                Py::None => String::new(),
                Py::Str(x) => x.clone(),
                _ => return Outcome::Skip,
            };
            let got = coerce(&raw, &type_name);
            let ok = match expected {
                Py::Tuple(t) if t.len() == 2 => match (py_bool(&t[1]), &got) {
                    (Some(false), None) => matches!(t[0], Py::None),
                    (Some(true), Some(v)) => value_matches(&t[0], v),
                    _ => false,
                },
                _ => false,
            };
            check(ok, got)
        }
        "format_value" if arity(1) => {
            let got = format_value(&need!(arg(0)));
            check(py_str(expected) == Some(got.as_str()), got)
        }
        "split_typed_key" if arity(1) => {
            let text = need!(py_str(&args[0]));
            let got = split_typed_key(text);
            let ok = match expected {
                Py::Tuple(t) if t.len() == 2 => {
                    py_str(&t[0]) == Some(got.0.as_str())
                        && match (&t[1], got.1) {
                            (Py::None, None) => true,
                            (Py::Str(a), Some(b)) => a == b,
                            _ => false,
                        }
                }
                _ => false,
            };
            check(ok, got)
        }
        "split_comparison" if arity(1) => {
            let text = need!(py_str(&args[0]));
            let got = split_comparison(text);
            let ok = match (expected, &got) {
                (Py::None, None) => true,
                (Py::Tuple(t), Some((k, op, v))) if t.len() == 3 => {
                    py_str(&t[0]) == Some(k.as_str()) && py_str(&t[1]) == Some(*op) && py_str(&t[2]) == Some(v.as_str())
                }
                _ => false,
            };
            check(ok, got)
        }
        "compare" if arity(3) => {
            let (a, b) = (need!(arg(0)), need!(arg(1)));
            let op = need!(py_str(&args[2]));
            let got = compare(&a, &b, op);
            check(py_bool(expected) == Some(got), got)
        }
        "to_number" if arity(2) => {
            let v = need!(arg(0));
            let default = match need!(arg(1)) {
                StateValue::Int(i) => Num::Int(i),
                StateValue::Float(f) => Num::Float(f),
                _ => return Outcome::Skip,
            };
            let got = to_number(&v, default);
            check(num_matches(expected, got), got)
        }
        "arithmetic" if arity(3) => {
            let cur = need!(arg(0));
            let op = need!(py_str(&args[1]));
            let operand = need!(arg(2));
            let got = arithmetic(&cur, op, &operand);
            let ok = match expected {
                Py::Tuple(t) if t.len() == 2 => match (py_bool(&t[1]), &got) {
                    (Some(false), Err(())) => true,
                    (Some(true), Ok(v)) => value_matches(&t[0], v),
                    _ => false,
                },
                _ => false,
            };
            check(ok, got)
        }
        "clamp" if arity(3) => {
            let got = clamp(&need!(arg(0)), &need!(arg(1)), &need!(arg(2)));
            check(value_matches(expected, &got), got)
        }
        "toggled" if arity(1) => {
            let v = need!(arg(0));
            let got = toggled(Some(&v));
            let mut ok = py_bool(expected) == Some(got);
            if v.is_null() {
                ok &= py_bool(expected) == Some(toggled(None));
            }
            check(ok, got)
        }
        "storable" if arity(1) => {
            let got = storable(&need!(arg(0)));
            check(py_bool(expected) == Some(got), got)
        }
        "out_of_range" if arity(1) => {
            let got = out_of_range(&need!(arg(0)));
            check(py_bool(expected) == Some(got), got)
        }
        "type_of" if arity(1) => {
            let got = type_of(&need!(arg(0)));
            check(py_str(expected) == Some(got), got)
        }
        "is_uuid" if arity(1) => {
            let got = is_uuid(need!(py_str(&args[0])));
            check(py_bool(expected) == Some(got), got)
        }
        other => Outcome::Mismatch(format!("<no Rust replay for {}/{}>", other, args.len())),
    }
}

#[derive(Default)]
struct Tally {
    passed: usize,
    skipped: usize,
    mismatches: Vec<String>,
}

impl Tally {
    fn report(&self, what: &str) {
        println!(
            "{}: {} passed, {} skipped, {} mismatched",
            what,
            self.passed,
            self.skipped,
            self.mismatches.len()
        );
        for m in self.mismatches.iter().take(MAX_SHOWN) {
            println!("  {}", m);
        }
        if self.mismatches.len() > MAX_SHOWN {
            println!("  ... and {} more", self.mismatches.len() - MAX_SHOWN);
        }
    }
}

fn cases_of(doc: &Value) -> Result<&Vec<Value>, String> {
    doc.get("cases").and_then(Value::as_array).ok_or_else(|| "fixture without a \"cases\" array".to_string())
}

/// Replay a whole `state_values.json` document.
fn replay_state_values(doc: &Value) -> Result<Tally, String> {
    let mut tally = Tally::default();
    for (i, case) in cases_of(doc)?.iter().enumerate() {
        let func = case.get("fn").and_then(Value::as_str).ok_or_else(|| format!("case {}: no fn", i))?;
        let args: Vec<Py> = case
            .get("args")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("case {}: no args", i))?
            .iter()
            .map(decode)
            .collect::<Result<_, _>>()?;
        let expected = decode(case.get("result").ok_or_else(|| format!("case {}: no result", i))?)?;
        match replay_value_case(func, &args, &expected) {
            Outcome::Pass => tally.passed += 1,
            Outcome::Skip => tally.skipped += 1,
            Outcome::Mismatch(actual) => tally.mismatches.push(format!(
                "#{} {}({}) expected {:?}, Rust {}",
                i,
                func,
                args.iter().map(|a| format!("{:?}", a)).collect::<Vec<_>>().join(", "),
                expected,
                actual
            )),
        }
    }
    Ok(tally)
}

// ---------------------------------------------------------------------------
// state_io.json
// ---------------------------------------------------------------------------

/// Replay a whole `state_io.json` document.
fn replay_state_io(doc: &Value) -> Result<Tally, String> {
    let mut tally = Tally::default();
    for (i, case) in cases_of(doc)?.iter().enumerate() {
        let capacity = match case.get("capacity") {
            None | Some(Value::Null) => None,
            Some(Value::Int(n)) => Some(*n),
            Some(other) => return Err(format!("case {}: bad capacity {:?}", i, other)),
        };
        let steps: Vec<(String, String)> = case
            .get("steps")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("case {}: no steps", i))?
            .iter()
            .map(|st| {
                let pair = st.as_array().filter(|a| a.len() == 2);
                match pair.map(|a| (a[0].as_str(), a[1].as_str())) {
                    Some((Some(inp), Some(p))) => Ok((inp.to_string(), p.to_string())),
                    _ => Err(format!("case {}: bad step {:?}", i, st)),
                }
            })
            .collect::<Result<_, _>>()?;
        let after = case.get("after").and_then(Value::as_array).ok_or_else(|| format!("case {}: no after", i))?;
        if after.len() != steps.len() {
            return Err(format!("case {}: {} steps but {} records", i, steps.len(), after.len()));
        }

        let mut host = MockHost::new();
        let mut io = IoManager::new();
        register_all_input_handlers(&mut io);
        let mut extra = vec![("store_name", s("world"))];
        // Python's own capacity unless the case says; ours is 100.
        extra.push(("capacity", Value::Int(capacity.unwrap_or(25))));
        let e = host.logic_state("world", &extra);

        let mut problems = Vec::new();
        for (step_no, ((input, param), record)) in steps.iter().zip(after).enumerate() {
            send_from(&mut io, &mut host, e, input, param, e);
            if let Some(err) = record.get("error").and_then(Value::as_str) {
                problems.push(format!("step {}: Python raised {}", step_no, err));
            }

            // Outputs fired by the store, in order.
            let expected_fired: Vec<(String, Option<String>)> = record
                .get("fired")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("case {} step {}: no fired", i, step_no))?
                .iter()
                .map(|f| {
                    let a = f.as_array().filter(|a| a.len() == 2);
                    match a {
                        Some(a) => match (&a[0], &a[1]) {
                            (Value::Str(n), Value::Null) => Ok((n.clone(), None)),
                            (Value::Str(n), Value::Str(p)) => Ok((n.clone(), Some(p.clone()))),
                            _ => Err(format!("case {}: bad fired entry {:?}", i, f)),
                        },
                        None => Err(format!("case {}: bad fired entry {:?}", i, f)),
                    }
                })
                .collect::<Result<_, _>>()?;
            let actual_fired: Vec<(String, Option<String>)> = host
                .fired
                .iter()
                .filter(|(n, _, _)| n == "world")
                .map(|(_, o, p)| (o.clone(), p.clone()))
                .collect();
            if expected_fired != actual_fired {
                problems.push(format!(
                    "step {} {}({:?}) fired: expected {:?}, Rust {:?}",
                    step_no, input, param, expected_fired, actual_fired
                ));
            }

            // The store's runtime data, in order.
            let expected_data: Vec<(String, Py)> = record
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("case {} step {}: no data", i, step_no))?
                .iter()
                .map(|kv| {
                    let a = kv.as_array().filter(|a| a.len() == 2);
                    match a.map(|a| (a[0].as_str(), &a[1])) {
                        Some((Some(k), v)) => Ok((k.to_string(), decode(v)?)),
                        _ => Err(format!("case {}: bad data entry {:?}", i, kv)),
                    }
                })
                .collect::<Result<_, _>>()?;
            let actual_data: Vec<(String, StateValue)> =
                host.store(e).get_all_pairs().iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
            let same = expected_data.len() == actual_data.len()
                && expected_data.iter().zip(&actual_data).all(|((ek, ev), (ak, av))| ek == ak && value_matches(ev, av));
            if !same {
                problems.push(format!(
                    "step {} {}({:?}) data: expected {:?}, Rust {:?}",
                    step_no, input, param, expected_data, actual_data
                ));
            }
        }
        if problems.is_empty() {
            tally.passed += 1;
        } else {
            tally.mismatches.push(format!(
                "#{} capacity={:?} steps={:?}: {}",
                i,
                capacity,
                steps,
                problems.join("; ")
            ));
        }
    }
    Ok(tally)
}

// ---------------------------------------------------------------------------
// The replay tests
// ---------------------------------------------------------------------------

fn fixture_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../diff/fixtures/logic"))
}

fn load(name: &str) -> Option<Value> {
    let dir = fixture_dir();
    if !dir.is_dir() {
        println!("skipping: {} does not exist (run the Python emitter first)", dir.display());
        return None;
    }
    let path = dir.join(name);
    if !path.is_file() {
        println!("skipping: {} does not exist", path.display());
        return None;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {}", path.display(), e));
    Some(fio_json::parse(&text).unwrap_or_else(|e| panic!("parsing {}: {:?}", path.display(), e)))
}

#[test]
fn replay_state_values_fixture() {
    let Some(doc) = load("state_values.json") else { return };
    let tally = replay_state_values(&doc).unwrap();
    tally.report("state_values.json");
    assert!(tally.mismatches.is_empty(), "{} state_values mismatches", tally.mismatches.len());
}

#[test]
fn replay_state_io_fixture() {
    let Some(doc) = load("state_io.json") else { return };
    let tally = replay_state_io(&doc).unwrap();
    tally.report("state_io.json");
    assert!(tally.mismatches.is_empty(), "{} state_io mismatches", tally.mismatches.len());
}

// ---------------------------------------------------------------------------
// Self-checks: the replay code on in-memory fixtures
// ---------------------------------------------------------------------------

const SELF_VALUES: &str = r#"{"cases":[
 {"fn":"parse","args":[{"t":"str","v":" 5 "}],"result":{"t":"int","v":"5"}},
 {"fn":"parse","args":[{"t":"str","v":"1e999"}],"result":{"t":"str","v":"1e999"}},
 {"fn":"parse","args":[{"t":"float","v":"nan"}],"result":{"t":"str","v":"nan"}},
 {"fn":"parse","args":[{"t":"float","v":"-0.0"}],"result":{"t":"float","v":"-0.0"}},
 {"fn":"parse","args":[{"t":"str","v":"TRUE"}],"result":{"t":"bool","v":true}},
 {"fn":"coerce","args":[{"t":"str","v":"007"},{"t":"str","v":"string"}],"result":{"t":"tuple","v":[{"t":"str","v":"007"},{"t":"bool","v":true}]}},
 {"fn":"coerce","args":[{"t":"str","v":"abc"},{"t":"str","v":"int"}],"result":{"t":"tuple","v":[{"t":"none"},{"t":"bool","v":false}]}},
 {"fn":"coerce","args":[{"t":"str","v":"5"},{"t":"none"}],"result":{"t":"tuple","v":[{"t":"int","v":"5"},{"t":"bool","v":true}]}},
 {"fn":"format_value","args":[{"t":"float","v":"1e+300"}],"result":{"t":"str","v":"1e+300"}},
 {"fn":"split_typed_key","args":[{"t":"str","v":" hp:INT "}],"result":{"t":"tuple","v":[{"t":"str","v":"hp"},{"t":"str","v":"int"}]}},
 {"fn":"split_typed_key","args":[{"t":"int","v":"5"}],"result":{"t":"tuple","v":[{"t":"str","v":"5"},{"t":"none"}]}},
 {"fn":"split_comparison","args":[{"t":"str","v":"hp >= 5"}],"result":{"t":"tuple","v":[{"t":"str","v":"hp"},{"t":"str","v":">="},{"t":"str","v":"5"}]}},
 {"fn":"split_comparison","args":[{"t":"str","v":"hp"}],"result":{"t":"none"}},
 {"fn":"compare","args":[{"t":"str","v":"10"},{"t":"int","v":"9"},{"t":"str","v":">="}],"result":{"t":"bool","v":true}},
 {"fn":"to_number","args":[{"t":"str","v":"9999999999999999999999999999999"},{"t":"int","v":"0"}],"result":{"t":"int","v":"9999999999999999999999999999999"}},
 {"fn":"to_number","args":[{"t":"str","v":"abc"},{"t":"int","v":"1"}],"result":{"t":"int","v":"1"}},
 {"fn":"to_number","args":[{"t":"str","v":"1e999"},{"t":"int","v":"0"}],"result":{"t":"float","v":"inf"}},
 {"fn":"arithmetic","args":[{"t":"int","v":"7"},{"t":"str","v":"divide"},{"t":"int","v":"2"}],"result":{"t":"tuple","v":[{"t":"float","v":"3.5"},{"t":"bool","v":true}]}},
 {"fn":"arithmetic","args":[{"t":"int","v":"9223372036854775807"},{"t":"str","v":"add"},{"t":"int","v":"1"}],"result":{"t":"tuple","v":[{"t":"int","v":"9223372036854775807"},{"t":"bool","v":false}]}},
 {"fn":"clamp","args":[{"t":"int","v":"5"},{"t":"int","v":"10"},{"t":"int","v":"0"}],"result":{"t":"int","v":"5"}},
 {"fn":"toggled","args":[{"t":"none"}],"result":{"t":"bool","v":true}},
 {"fn":"toggled","args":[{"t":"float","v":"nan"}],"result":{"t":"bool","v":false}},
 {"fn":"storable","args":[{"t":"float","v":"inf"}],"result":{"t":"bool","v":false}},
 {"fn":"out_of_range","args":[{"t":"str","v":"1e999"}],"result":{"t":"bool","v":true}},
 {"fn":"type_of","args":[{"t":"str","v":"550e8400-e29b-41d4-a716-446655440000"}],"result":{"t":"str","v":"uuid"}},
 {"fn":"is_uuid","args":[{"t":"str","v":"nope"}],"result":{"t":"bool","v":false}}
]}"#;

#[test]
fn self_check_state_values_replay() {
    let doc = fio_json::parse(SELF_VALUES).unwrap();
    let tally = replay_state_values(&doc).unwrap();
    tally.report("self-check state_values");
    assert!(tally.mismatches.is_empty());
    assert_eq!(tally.skipped, 1); // split_typed_key(5): not a &str
    assert_eq!(tally.passed, 25);
}

#[test]
fn self_check_state_values_detects_mismatches() {
    // Wrong type, wrong value, wrong sign of zero, a Python error, an
    // unknown function: all mismatches.
    let doc = fio_json::parse(
        r#"{"cases":[
 {"fn":"parse","args":[{"t":"str","v":"5"}],"result":{"t":"float","v":"5.0"}},
 {"fn":"parse","args":[{"t":"str","v":"5"}],"result":{"t":"int","v":"6"}},
 {"fn":"parse","args":[{"t":"float","v":"0.0"}],"result":{"t":"float","v":"-0.0"}},
 {"fn":"parse","args":[{"t":"str","v":"5"}],"result":{"t":"error","v":"ValueError"}},
 {"fn":"nonsense","args":[],"result":{"t":"none"}},
 {"fn":"to_number","args":[{"t":"str","v":"-99999999999999999999"},{"t":"int","v":"0"}],"result":{"t":"int","v":"99999999999999999999"}}
]}"#,
    )
    .unwrap();
    let tally = replay_state_values(&doc).unwrap();
    assert_eq!(tally.mismatches.len(), 6, "{:#?}", tally.mismatches);
}

const SELF_IO: &str = r#"{"cases":[
 {"capacity":null,
  "steps":[["SetValue","n=5"],["SetValue","n=5"],["Increment","n,2"],["Compare","n>=7"],["GetValue","missing"],["SetValue","x=1e999"]],
  "after":[
   {"fired":[["OnValueSet","n=5"],["OnValueChanged","n=5"]],"data":[["n",{"t":"int","v":"5"}]]},
   {"fired":[["OnValueSet","n=5"]],"data":[["n",{"t":"int","v":"5"}]]},
   {"fired":[["OnValueSet","n=7"],["OnValueChanged","n=7"]],"data":[["n",{"t":"int","v":"7"}]]},
   {"fired":[["OnTrue","7"],["OnCompareTrue","7"]],"data":[["n",{"t":"int","v":"7"}]]},
   {"fired":[["OnKeyNotFound","missing"]],"data":[["n",{"t":"int","v":"7"}]]},
   {"fired":[["OnStoreFull","x"]],"data":[["n",{"t":"int","v":"7"}]]}
  ]},
 {"capacity":1,
  "steps":[["SetValue","a:string=007"],["SetValue","b=2"],["GetValue",""]],
  "after":[
   {"fired":[["OnValueSet","a=007"],["OnValueChanged","a=007"]],"data":[["a",{"t":"str","v":"007"}]]},
   {"fired":[["OnStoreFull","b"]],"data":[["a",{"t":"str","v":"007"}]]},
   {"fired":[["OnKeyNotFound",null]],"data":[["a",{"t":"str","v":"007"}]]}
  ]}
]}"#;

#[test]
fn self_check_state_io_replay() {
    let doc = fio_json::parse(SELF_IO).unwrap();
    let tally = replay_state_io(&doc).unwrap();
    tally.report("self-check state_io");
    assert!(tally.mismatches.is_empty());
    assert_eq!(tally.passed, 2);
}

#[test]
fn self_check_state_io_detects_mismatches() {
    let doc = fio_json::parse(
        r#"{"cases":[
 {"capacity":null,"steps":[["SetValue","n=5"]],
  "after":[{"fired":[["OnValueSet","n=5"]],"data":[["n",{"t":"int","v":"5"}]]}]},
 {"capacity":null,"steps":[["SetValue","n=5"]],
  "after":[{"fired":[["OnValueSet","n=5"],["OnValueChanged","n=5"]],"data":[["n",{"t":"float","v":"5.0"}]]}]}
]}"#,
    )
    .unwrap();
    let tally = replay_state_io(&doc).unwrap();
    assert_eq!(tally.mismatches.len(), 2, "{:#?}", tally.mismatches);
}

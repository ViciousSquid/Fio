//! Ports of tests/logic/test_state_values.py and the headless half of
//! tests/logic/test_state_value_limits.py.

use fio_json::{dumps_compact, Map, Value};
use fio_logic::values::*;
use fio_logic::StateValue as V;

const UUID_TEXT: &str = "550e8400-e29b-41d4-a716-446655440000";

fn st(s: &str) -> V {
    V::Str(s.into())
}
fn same(a: &V, b: &V) -> bool {
    same_value(a, b)
}

// --- test_state_values.py: Typing -------------------------------------------

#[test]
fn parse_types_an_io_parameter() {
    // test_parse_types_an_io_parameter
    let cases: Vec<(&str, V)> = vec![
        ("5", V::Int(5)),
        ("-12", V::Int(-12)),
        ("+3", V::Int(3)),
        ("1.5", V::Float(1.5)),
        (".5", V::Float(0.5)),
        ("1e3", V::Float(1000.0)),
        ("true", V::Bool(true)),
        ("TRUE", V::Bool(true)),
        ("false", V::Bool(false)),
        ("yes", V::Bool(true)),
        ("off", V::Bool(false)),
        ("null", V::Null),
        ("none", V::Null),
        ("hello", st("hello")),
        (UUID_TEXT, st(UUID_TEXT)),
    ];
    for (text, expected) in cases {
        assert!(same(&parse_str(text), &expected), "parse({text:?}) = {:?}", parse_str(text));
    }
}

#[test]
fn parse_leaves_strings_and_is_idempotent() {
    // test_parse_leaves_a_genuine_string_byte_for_byte, test_parse_of_an_empty_string_is_that_string
    assert!(same(&parse_str("  spaced out  "), &st("  spaced out  ")));
    assert!(same(&parse_str(""), &st("")));
    // test_parsing_twice_is_the_same_as_parsing_once
    for t in ["5", "true", "null", "hello", "1.5"] {
        assert!(same(&parse(&parse_str(t)), &parse_str(t)));
    }
}

#[test]
fn type_of_names_the_state_type() {
    // test_type_of_names_the_state_type, test_a_bool_is_not_reported_as_an_int
    assert_eq!(type_of(&V::Null), "null");
    assert_eq!(type_of(&V::Bool(true)), "bool");
    assert_eq!(type_of(&V::Bool(false)), "bool");
    assert_eq!(type_of(&V::Int(5)), "int");
    assert_eq!(type_of(&V::Float(1.5)), "float");
    assert_eq!(type_of(&st(UUID_TEXT)), "uuid");
    assert_eq!(type_of(&st("hello")), "string");
}

// --- Explicit types ------------------------------------------------------------

#[test]
fn explicit_types() {
    // test_an_explicit_string_type_keeps_leading_zeroes
    assert!(same(&coerce(&st("007"), "string").unwrap(), &st("007")));
    // test_an_explicit_type_that_does_not_fit_is_refused
    assert_eq!(coerce(&st("banana"), "int"), None);
    assert_eq!(coerce(&st("banana"), "bool"), None);
    assert_eq!(coerce(&st("not-a-uuid"), "uuid"), None);
    // test_an_unknown_type_name_falls_back_to_inference
    assert!(same(&coerce(&st("5"), "sparkly").unwrap(), &V::Int(5)));
}

#[test]
fn split_typed_key_cases() {
    // test_split_typed_key
    assert_eq!(split_typed_key("hp:int"), ("hp".to_string(), Some("int")));
    assert_eq!(split_typed_key("flag:bool"), ("flag".to_string(), Some("bool")));
    assert_eq!(split_typed_key("hp"), ("hp".to_string(), None));
    assert_eq!(split_typed_key("a:b"), ("a:b".to_string(), None));
    assert_eq!(split_typed_key("  hp:float "), ("hp".to_string(), Some("float")));
}

// --- Formatting ----------------------------------------------------------------

#[test]
fn format_value_is_the_wire_form() {
    assert_eq!(format_value(&V::Null), "null");
    assert_eq!(format_value(&V::Bool(true)), "true");
    assert_eq!(format_value(&V::Bool(false)), "false");
    assert_eq!(format_value(&V::Int(5)), "5");
    assert_eq!(format_value(&V::Float(1.5)), "1.5");
    assert_eq!(format_value(&st("hello")), "hello");
    // test_format_then_parse_round_trips
    for v in [V::Null, V::Bool(true), V::Bool(false), V::Int(5), V::Int(-3), V::Float(1.5), st("hello"), st(UUID_TEXT)] {
        assert!(same(&parse_str(&format_value(&v)), &v), "{v:?}");
    }
}

// --- Comparison ----------------------------------------------------------------

#[test]
fn numbers_compare_as_numbers() {
    let cases = [(5, ">=", 5, true), (5, ">", 5, false), (4, "<", 5, true), (5, "!=", 4, true), (5, "==", 5, true), (5, "<=", 4, false)];
    for (a, op, b, expected) in cases {
        assert_eq!(compare(&V::Int(a), &V::Int(b), op), expected, "{a} {op} {b}");
    }
}

#[test]
fn legacy_and_mixed_comparisons() {
    // test_a_legacy_string_still_compares_numerically
    assert!(compare(&st("10"), &V::Int(9), ">="));
    assert!(compare(&st("10"), &st("9"), ">"));
    // test_a_stored_bool_equals_the_text_a_connection_sends
    assert!(compare(&V::Bool(true), &parse_str("true"), "=="));
    assert!(!compare(&V::Bool(false), &parse_str("true"), "=="));
    // test_a_legacy_true_string_equals_a_typed_true
    assert!(compare(&st("true"), &V::Bool(true), "=="));
    // test_strings_compare_as_strings
    assert!(compare(&st("apple"), &st("banana"), "<"));
    assert!(compare(&st("apple"), &st("apple"), "=="));
    // test_null_takes_part_in_equality_only
    assert!(compare(&V::Null, &V::Null, "=="));
    assert!(!compare(&V::Null, &V::Int(5), "=="));
    assert!(compare(&V::Null, &V::Int(5), "!="));
    assert!(!compare(&V::Null, &V::Int(5), "<"));
    assert!(!compare(&V::Int(5), &V::Null, ">"));
    // test_an_unknown_operator_is_false_rather_than_an_error
    assert!(!compare(&V::Int(5), &V::Int(5), "=~"));
}

#[test]
fn split_comparison_cases() {
    let sc = |t: &str| split_comparison(t).map(|(a, b, c)| (a, b.to_string(), c));
    let e = |a: &str, b: &str, c: &str| Some((a.to_string(), b.to_string(), c.to_string()));
    assert_eq!(sc("hp>=5"), e("hp", ">=", "5"));
    assert_eq!(sc("hp>5"), e("hp", ">", "5"));
    assert_eq!(sc("hp<=5"), e("hp", "<=", "5"));
    assert_eq!(sc("flag==true"), e("flag", "==", "true"));
    assert_eq!(sc("flag!=true"), e("flag", "!=", "true"));
    assert_eq!(sc("  hp  >=  5  "), e("hp", ">=", "5"));
    assert_eq!(sc("hp"), None);
}

// --- Arithmetic ----------------------------------------------------------------

#[test]
fn arithmetic_cases() {
    // test_arithmetic
    let ok = |c: V, op: &str, o: V| arithmetic(&c, op, &o).unwrap();
    assert!(same(&ok(V::Int(3), "add", V::Int(4)), &V::Int(7)));
    assert!(same(&ok(V::Int(3), "subtract", V::Int(4)), &V::Int(-1)));
    assert!(same(&ok(V::Int(3), "multiply", V::Int(4)), &V::Int(12)));
    assert!(same(&ok(V::Int(7), "divide", V::Int(2)), &V::Float(3.5)));
    assert!(same(&ok(V::Int(3), "min", V::Int(4)), &V::Int(3)));
    assert!(same(&ok(V::Int(3), "max", V::Int(4)), &V::Int(4)));
    // test_integers_stay_integers
    assert!(same(&ok(V::Int(4), "add", V::Int(1)), &V::Int(5)));
    // test_arithmetic_on_a_legacy_string_gives_a_number
    assert!(same(&ok(st("4"), "add", V::Int(1)), &V::Int(5)));
    // test_dividing_by_zero_refuses_rather_than_raising
    assert!(arithmetic(&V::Int(7), "divide", &V::Int(0)).is_err());
    // test_an_unknown_operation_refuses
    assert!(arithmetic(&V::Int(7), "exponentiate", &V::Int(2)).is_err());
    // test_non_numeric_operands_count_as_zero
    assert!(same(&ok(st("banana"), "add", V::Int(1)), &V::Int(1)));
}

#[test]
fn clamp_and_toggle() {
    // test_clamp
    assert!(same(&clamp(&V::Int(15), &V::Int(0), &V::Int(10)), &V::Int(10)));
    assert!(same(&clamp(&V::Int(-5), &V::Int(0), &V::Int(10)), &V::Int(0)));
    assert!(same(&clamp(&V::Int(5), &V::Int(0), &V::Int(10)), &V::Int(5)));
    assert!(same(&clamp(&V::Int(15), &V::Int(10), &V::Int(0)), &V::Int(10)));
    // test_toggled
    assert!(toggled(None));
    assert!(!toggled(Some(&V::Bool(true))));
    assert!(toggled(Some(&V::Bool(false))));
    assert!(toggled(Some(&V::Int(0))));
    assert!(!toggled(Some(&V::Int(1))));
    assert!(!toggled(Some(&st("true"))));
    assert!(toggled(Some(&st("false"))));
    assert!(toggled(Some(&st(""))));
}

// --- Serialisation -------------------------------------------------------------

fn sm(pairs: &[(&str, V)]) -> StateMap {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

#[test]
fn save_store_sorts_and_is_json_native() {
    // test_saving_a_store_sorts_its_keys
    let saved = save_store(&sm(&[("zeta", V::Int(1)), ("alpha", V::Int(2)), ("mid", V::Int(3))]));
    assert_eq!(saved.keys().cloned().collect::<Vec<_>>(), ["alpha", "mid", "zeta"]);
    // test_saving_is_deterministic / test_saved_values_are_json_native_with_no_tagging
    let data = sm(&[("n", V::Int(5)), ("f", V::Float(1.5)), ("b", V::Bool(true)), ("s", st("x")), ("z", V::Null)]);
    let text = dumps_compact(&Value::Object(save_store(&data)));
    assert_eq!(text, r#"{"b":true,"f":1.5,"n":5,"s":"x","z":null}"#);
    // test_a_uuid_is_saved_as_its_plain_string
    let saved = save_store(&sm(&[("who", st(UUID_TEXT))]));
    assert_eq!(saved.get("who"), Some(&Value::Str(UUID_TEXT.into())));
}

#[test]
fn load_store_leaves_legacy_strings() {
    // test_loading_leaves_legacy_strings_exactly_as_they_were
    let v = fio_json::parse(r#"{"count": "5", "flag": "true"}"#).unwrap();
    let loaded = load_store(&v);
    assert!(same(loaded.get("count").unwrap(), &st("5")));
    assert!(same(loaded.get("flag").unwrap(), &st("true")));
    assert!(compare(loaded.get("count").unwrap(), &V::Int(5), "=="));
    // test_loading_a_non_dict_gives_an_empty_store
    assert!(load_store(&Value::Null).is_empty());
    assert!(load_store(&fio_json::parse("[1, 2]").unwrap()).is_empty());
    // test_save_load_round_trips_typed_values
    let data = sm(&[("n", V::Int(5)), ("f", V::Float(1.5)), ("b", V::Bool(true)), ("s", st("x")), ("z", V::Null), ("u", st(UUID_TEXT))]);
    let back = load_store(&fio_json::parse(&dumps_compact(&Value::Object(save_store(&data)))).unwrap());
    for (k, v) in data.iter() {
        assert!(same(back.get(k).unwrap(), v), "{k}");
    }
}

// --- test_state_value_limits.py (headless half) ----------------------------------

#[test]
fn integer_range_is_signed_64_bit() {
    assert_eq!((INT_MIN, INT_MAX), (i64::MIN, i64::MAX));
}

#[test]
fn ordinary_values_are_storable() {
    for v in [V::Int(0), V::Int(-1), V::Int(INT_MAX), V::Int(INT_MIN), V::Float(1.5), V::Float(-0.0), V::Float(1.7e308), V::Bool(true), V::Null, st("text"), st("inf")] {
        assert!(storable(&v), "{v:?}");
        assert!(!out_of_range(&v), "{v:?}");
    }
    for v in [V::Float(f64::INFINITY), V::Float(f64::NEG_INFINITY), V::Float(f64::NAN)] {
        assert!(!storable(&v));
        assert!(out_of_range(&v));
    }
}

fn unstorable_text() -> Vec<String> {
    vec![
        "1e999".into(),
        "-1e999".into(),
        "9".repeat(40),
        format!("-{}", "9".repeat(40)),
        "9".repeat(5000),
        "9223372036854775808".into(),
        "-9223372036854775809".into(),
    ]
}

#[test]
fn unstorable_literals_are_out_of_range_and_stay_text() {
    // test_a_literal_denoting_an_unstorable_number_is_out_of_range
    // test_parse_never_yields_an_unstorable_number
    for t in unstorable_text() {
        assert!(out_of_range(&st(&t)), "{}", &t[..t.len().min(24)]);
        let v = parse_str(&t);
        assert!(storable(&v));
        assert!(same(&v, &st(&t)));
    }
    // test_ordinary_text_is_not_out_of_range
    let zeros = format!("{}7", "0".repeat(100));
    for t in ["5", "-5", "9223372036854775807", "-9223372036854775808", "1e308", "007", zeros.as_str(), "abc", "nan", "inf", ""] {
        assert!(!out_of_range(&st(t)), "{t}");
    }
}

#[test]
fn parse_of_typed_unstorable_is_storable() {
    // test_parse_of_an_already_typed_unstorable_number_is_storable
    assert!(same(&parse(&V::Float(f64::INFINITY)), &st("inf")));
    assert!(same(&parse(&V::Float(f64::NAN)), &st("nan")));
    // test_parse_is_unchanged_for_ordinary_literals
    assert!(same(&parse_str("5"), &V::Int(5)));
    assert!(same(&parse_str("9223372036854775807"), &V::Int(INT_MAX)));
    assert!(same(&parse_str("-1.5e3"), &V::Float(-1500.0)));
    assert!(same(&parse_str("1e308"), &V::Float(1e308)));
    assert!(same(&parse_str("0007"), &V::Int(7)));
    assert!(same(&parse_str(&format!("{}7", "0".repeat(100))), &V::Int(7)));
}

#[test]
fn coerce_refuses_unstorable_without_raising() {
    // test_coerce_refuses_an_unstorable_number_without_raising
    let cases: Vec<(V, &str)> = vec![
        (V::Float(f64::INFINITY), "int"),
        (V::Float(f64::NAN), "int"),
        (st("1e999"), "int"),
        (st(&"9".repeat(40)), "int"),
        (st(&"9".repeat(5000)), "int"),
        (V::Float(f64::INFINITY), "float"),
        (V::Float(f64::NAN), "float"),
        (st("nan"), "float"),
        (st("inf"), "float"),
        (st("-Infinity"), "float"),
        (st("1e999"), "float"),
    ];
    for (raw, t) in cases {
        assert_eq!(coerce(&raw, t), None, "{raw:?} as {t}");
    }
    // test_coerce_is_unchanged_for_ordinary_values
    assert!(same(&coerce(&st("5"), "int").unwrap(), &V::Int(5)));
    assert!(same(&coerce(&V::Float(5.9), "int").unwrap(), &V::Int(5)));
    assert!(same(&coerce(&st("-9223372036854775808"), "int").unwrap(), &V::Int(INT_MIN)));
    assert!(same(&coerce(&st("2.5"), "float").unwrap(), &V::Float(2.5)));
    assert!(same(&coerce(&st("1e999"), "string").unwrap(), &st("1e999")));
}

#[test]
fn arithmetic_refuses_unholdable_results() {
    // test_arithmetic_refuses_a_result_no_store_can_hold
    let cases: Vec<(V, &str, V)> = vec![
        (V::Int(INT_MAX), "add", V::Int(1)),
        (V::Int(INT_MIN), "subtract", V::Int(1)),
        (V::Int(1 << 62), "multiply", V::Int(2)),
        (V::Int(10), "multiply", st(&"9".repeat(40))),
        (V::Float(1e308), "multiply", V::Int(10)),
        (V::Float(1e308), "add", V::Float(1e308)),
        (V::Int(5), "add", st("1e999")),
        (V::Int(5), "subtract", st("1e999")),
        (V::Int(5), "max", st("1e999")),
        (V::Int(5), "min", st("-1e999")),
        (V::Float(1e308), "divide", V::Float(1e-308)),
        (V::Int(5), "multiply", V::Float(f64::NAN)),
        (V::Float(f64::INFINITY), "subtract", V::Int(1)),
        (V::Float(f64::NAN), "add", V::Int(1)),
        (V::Int(5), "add", st(&"9".repeat(5000))),
    ];
    for (c, op, o) in cases {
        assert!(arithmetic(&c, op, &o).is_err(), "{c:?} {op} {o:?}");
    }
    // test_arithmetic_at_the_edges_of_the_range_still_works
    assert!(same(&arithmetic(&V::Int(INT_MAX - 1), "add", &V::Int(1)).unwrap(), &V::Int(INT_MAX)));
    assert!(same(&arithmetic(&V::Int(INT_MIN + 1), "subtract", &V::Int(1)).unwrap(), &V::Int(INT_MIN)));
    assert!(same(&arithmetic(&V::Int(1 << 62), "multiply", &V::Int(1)).unwrap(), &V::Int(1 << 62)));
    assert!(same(&arithmetic(&V::Int(7), "divide", &V::Int(2)).unwrap(), &V::Float(3.5)));
    assert!(same(&arithmetic(&st("10"), "add", &st("5")).unwrap(), &V::Int(15)));
}

#[test]
fn repeated_multiplication_stops_at_the_range() {
    let mut value = V::Int(10);
    for _ in 0..200 {
        if let Ok(r) = arithmetic(&value, "multiply", &V::Int(1_000_000_000_000_000_000)) {
            value = r;
        }
    }
    assert!(matches!(value, V::Int(_)));
}

#[test]
fn clamp_with_unbounded_limits_stays_storable() {
    assert!(same(&clamp(&V::Int(5), &V::Int(0), &st("1e999")), &V::Int(5)));
    assert!(same(&clamp(&V::Int(5), &st("-1e999"), &st("1e999")), &V::Int(5)));
    for r in [
        clamp(&V::Int(5), &st("1e999"), &st("1e999")),
        clamp(&V::Float(f64::INFINITY), &V::Int(0), &st("1e999")),
        clamp(&V::Float(f64::NAN), &V::Int(0), &V::Int(10)),
        clamp(&V::Int(5), &st(&"9".repeat(40)), &st(&"9".repeat(41))),
    ] {
        assert!(storable(&r), "{r:?}");
    }
    assert!(same(&clamp(&V::Int(15), &V::Int(0), &V::Int(10)), &V::Int(10)));
    assert!(same(&clamp(&V::Int(-3), &V::Int(10), &V::Int(0)), &V::Int(0)));
    // The clamped results above, exactly as Python computes them.
    assert!(same(&clamp(&V::Int(5), &st("1e999"), &st("1e999")), &V::Float(f64::MAX)));
    assert!(same(&clamp(&V::Float(f64::NAN), &V::Int(0), &V::Int(10)), &V::Int(0)));
    assert!(same(&clamp(&V::Int(5), &st(&"9".repeat(40)), &st(&"9".repeat(41))), &V::Int(INT_MAX)));
}

#[test]
fn format_value_of_floats() {
    // test_format_value_never_raises_on_a_huge_integer (the float half)
    assert_eq!(format_value(&V::Int(12)), "12");
    assert_eq!(format_value(&V::Float(f64::INFINITY)), "inf");
}

#[test]
fn a_store_is_always_strict_json() {
    // test_a_store_is_always_strict_json_when_saved_or_loaded
    let dirty_json = format!(
        r#"{{"a": NaN, "b": Infinity, "c": -Infinity, "d": {}, "e": -{}, "ok": 5, "f": 1.5, "s": "x", "n": null, "t": true}}"#,
        "1".to_string() + &"0".repeat(5000),
        "1".to_string() + &"0".repeat(30)
    );
    let dirty = fio_json::parse(&dirty_json).unwrap();
    let loaded = load_store(&dirty);
    let saved = save_store(&loaded);
    for clean in [Value::Object(saved), Value::Object(save_store(&load_store(&dirty)))] {
        let m: &Map = clean.as_object().unwrap();
        assert_eq!(m.get("a"), Some(&Value::Str("nan".into())));
        assert_eq!(m.get("b"), Some(&Value::Str("inf".into())));
        assert_eq!(m.get("c"), Some(&Value::Str("-inf".into())));
        assert_eq!(m.get("d"), Some(&Value::Int(INT_MAX)));
        assert_eq!(m.get("e"), Some(&Value::Int(INT_MIN)));
        assert_eq!(m.get("ok"), Some(&Value::Int(5)));
        assert_eq!(m.get("f"), Some(&Value::Float(1.5)));
        assert_eq!(m.get("s"), Some(&Value::Str("x".into())));
        assert_eq!(m.get("n"), Some(&Value::Null));
        assert_eq!(m.get("t"), Some(&Value::Bool(true)));
    }
}

// --- Python subtleties the port must keep ------------------------------------

#[test]
fn python_parser_subtleties() {
    // The regex path (parse) refuses underscores; int()/float() (coerce) accept them.
    assert!(same(&parse_str("1_000"), &st("1_000")));
    assert!(same(&coerce(&st("1_000"), "int").unwrap(), &V::Int(1000)));
    assert!(same(&coerce(&st("1_0.5"), "float").unwrap(), &V::Float(10.5)));
    // \d is any Unicode decimal digit, and int()/float() read them.
    let arabic_42 = "\u{664}\u{662}";
    assert!(same(&parse_str(arabic_42), &V::Int(42)));
    // nan/inf are text to parse() (no regex match) and refused by coerce.
    assert!(same(&parse_str("nan"), &st("nan")));
    // A bool coerces to int and float.
    assert!(same(&coerce(&V::Bool(true), "int").unwrap(), &V::Int(1)));
    assert!(same(&coerce(&V::Bool(true), "float").unwrap(), &V::Float(1.0)));
    // bool(nan) is True.
    assert!(same(&coerce(&V::Float(f64::NAN), "bool").unwrap(), &V::Bool(true)));
    // null as int: int("None") fails.
    assert_eq!(coerce(&V::Null, "int"), None);
    assert!(same(&coerce(&V::Null, "string").unwrap(), &st("null")));
    // min/max keep the Python object: min(2**53+1, 2.0**53) is the float.
    let big = (1i64 << 53) + 1;
    assert!(same(&arithmetic(&V::Int(big), "min", &V::Float(9007199254740992.0)).unwrap(), &V::Float(9007199254740992.0)));
    // ... and an exact tie keeps the first argument.
    assert!(same(&arithmetic(&V::Int(2), "min", &V::Float(2.0)).unwrap(), &V::Int(2)));
    assert!(same(&arithmetic(&V::Int(2), "max", &V::Float(2.0)).unwrap(), &V::Int(2)));
    // Comparison is through float(): 2**53+1 == 2**53 numerically.
    assert!(compare(&V::Int(big), &V::Int(big - 1), "=="));
    // Strings compare by code point.
    assert!(compare(&st("Z"), &st("a"), "<"));
    assert!(compare(&st("\u{e9}"), &st("z"), ">"));
    // split_comparison takes the first operator *in OPERATORS order*.
    let (k, op, v) = split_comparison("a<b>=c").unwrap();
    assert_eq!((k.as_str(), op, v.as_str()), ("a<b", ">=", "c"));
    // An int+float sum is a float; float division of ints.
    assert!(same(&arithmetic(&V::Int(1), "add", &V::Float(0.5)).unwrap(), &V::Float(1.5)));
    // Information separators are whitespace to str.strip().
    assert!(same(&parse_str("\u{1c}5\u{1f}"), &V::Int(5)));
}

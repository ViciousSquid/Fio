//! `ast.literal_eval` subset (editor/things.py `_heal_legacy_strings`).
//! Expected values are CPython 3's for each input.

use fio_entities::literal::{heal_string, lit_repr, literal_eval, Healed, Lit};
use fio_json::Value;

fn ok(s: &str) -> Lit {
    literal_eval(s).unwrap_or_else(|_| panic!("{s:?} should parse"))
}
fn bad(s: &str) {
    assert!(literal_eval(s).is_err(), "{s:?} should be refused, got {:?}", literal_eval(s));
}
fn int(s: &str) -> Lit {
    Lit::Int(s.into())
}

#[test]
fn integers() {
    assert_eq!(ok("90"), int("90"));
    assert_eq!(ok("-5"), int("-5"));
    assert_eq!(ok("+5"), int("5"));
    assert_eq!(ok("- 5"), int("-5"));
    assert_eq!(ok("-(5)"), int("-5"));
    assert_eq!(ok("1_000"), int("1000"));
    assert_eq!(ok("0x1F"), int("31"));
    assert_eq!(ok("0o17"), int("15"));
    assert_eq!(ok("0B101"), int("5"));
    assert_eq!(ok("0x_ff"), int("255"));
    assert_eq!(ok("00"), int("0"));
    assert_eq!(ok("123456789012345678901234567890"), int("123456789012345678901234567890"));
    assert_eq!(ok("0xFFFFFFFFFFFFFFFFFFFF"), int("1208925819614629174706175"));
    bad("07");
    bad("1__0");
    bad("1_");
    bad("0x");
    bad("0b2");
    bad("1abc");
    bad("--5");
    bad("-True");
    bad("~5");
}

#[test]
fn floats_and_complex() {
    assert_eq!(ok("0.5"), Lit::Float(0.5));
    assert_eq!(ok(".5"), Lit::Float(0.5));
    assert_eq!(ok("5."), Lit::Float(5.0));
    assert_eq!(ok("1e3"), Lit::Float(1000.0));
    assert_eq!(ok("1.e5"), Lit::Float(100000.0));
    assert_eq!(ok("1_0.5_0"), Lit::Float(10.5));
    assert_eq!(ok("07.5"), Lit::Float(7.5));
    assert_eq!(ok("1e400"), Lit::Float(f64::INFINITY));
    assert!(matches!(ok("-0.0"), Lit::Float(x) if x == 0.0 && x.is_sign_negative()));
    assert_eq!(ok("2j"), Lit::Complex(0.0, 2.0));
    assert_eq!(ok("1+2j"), Lit::Complex(1.0, 2.0));
    assert_eq!(ok("1-2j"), Lit::Complex(1.0, -2.0));
    assert_eq!(lit_repr(&ok("1+2j")), "(1+2j)");
    assert_eq!(lit_repr(&ok("2j")), "2j");
    assert_eq!(lit_repr(&ok("-2j")), "(-0-2j)");
    // float - complex: the imaginary part is 0.0 - 0.0 == +0.0.
    assert_eq!(lit_repr(&ok("1.5-0j")), "(1.5+0j)");
    assert_eq!(lit_repr(&ok("-1.5j")), "(-0-1.5j)");
    bad("1e");
    bad("1+2");
    bad("2j+1");
    bad("1+2j+3");
    bad("2*3");
    bad("2**3");
    bad("nan");
    bad("inf");
}

#[test]
fn constants_and_strings() {
    assert_eq!(ok("True"), Lit::Bool(true));
    assert_eq!(ok("False"), Lit::Bool(false));
    assert_eq!(ok("None"), Lit::None);
    assert_eq!(ok("..."), Lit::Ellipsis);
    bad("true");
    bad("on");
    bad("abc");
    bad("x.y");
    assert_eq!(ok("'a'"), Lit::Str("a".into()));
    assert_eq!(ok("\"a\" 'b'"), Lit::Str("ab".into()));
    assert_eq!(ok("'a\\tb'"), Lit::Str("a\tb".into()));
    assert_eq!(ok("r'a\\tb'"), Lit::Str("a\\tb".into()));
    assert_eq!(ok("'\\x41\\101'"), Lit::Str("AA".into()));
    let u = format!("'{}{}00e9'", '\\', 'u');
    assert_eq!(ok(&u), Lit::Str(char::from_u32(0xe9).unwrap().to_string()));
    assert_eq!(ok("'\\q'"), Lit::Str("\\q".into()));
    assert_eq!(ok("'''a\nb'''"), Lit::Str("a\nb".into()));
    assert_eq!(ok("b'ab'"), Lit::Bytes(b"ab".to_vec()));
    assert_eq!(ok("Rb'\\n'"), Lit::Bytes(b"\\n".to_vec()));
    bad("'a");
    bad("'a\nb'");
    bad("f'x'");
    bad("b'a' 'b'");
    bad("'\\N{BULLET}'"); // divergence: CPython accepts named escapes
    bad("'a'[0]");
    bad("'a'.upper()");
}

#[test]
fn containers() {
    assert_eq!(ok("[1, 2]"), Lit::List(vec![int("1"), int("2")]));
    assert_eq!(ok("[255, 255, 255,]"), Lit::List(vec![int("255"); 3]));
    assert_eq!(ok("[\n 1,\n 2 # two\n]"), Lit::List(vec![int("1"), int("2")]));
    assert_eq!(ok("()"), Lit::Tuple(vec![]));
    assert_eq!(ok("(1)"), int("1"));
    assert_eq!(ok("(1,)"), Lit::Tuple(vec![int("1")]));
    assert_eq!(ok("1, 2"), Lit::Tuple(vec![int("1"), int("2")]));
    assert_eq!(ok("1,"), Lit::Tuple(vec![int("1")]));
    assert_eq!(ok("{}"), Lit::Dict(vec![]));
    assert_eq!(ok("{'a': 1, 'a': 2}"), Lit::Dict(vec![(Lit::Str("a".into()), int("2"))]));
    assert_eq!(ok("{1: 'x', True: 'y', 1.0: 'z'}"), Lit::Dict(vec![(int("1"), Lit::Str("z".into()))]));
    assert_eq!(ok("{1, 2, 1}"), Lit::Set(vec![int("1"), int("2")]));
    assert_eq!(ok("set()"), Lit::Set(vec![]));
    assert_eq!(lit_repr(&ok("set()")), "set()");
    assert_eq!(lit_repr(&ok("(1, 'a', [2.0, None])")), "(1, 'a', [2.0, None])");
    assert_eq!(lit_repr(&ok("(1,)")), "(1,)");
    bad("{[1]: 2}");
    bad("{[1]}");
    bad("{**a}");
    bad("[*a]");
    bad("[x for x in y]");
    bad("set([1])");
    bad("(1");
    bad("[1 2]");
}

#[test]
fn whitespace_and_lines() {
    assert_eq!(ok("  \t5"), int("5"));
    assert_eq!(ok("5  "), int("5"));
    assert_eq!(ok("5\n"), int("5"));
    assert_eq!(ok("5 # five\n\n"), int("5"));
    assert_eq!(ok("\n5"), int("5"));
    assert_eq!(ok("1 + \\\n 2j"), Lit::Complex(1.0, 2.0));
    bad("");
    bad("   ");
    bad("\n  5"); // IndentationError
    bad("5\n6");
    bad("1 +\n 2j");
    bad("5;");
    bad("a\0");
}

#[test]
fn heal_results() {
    assert_eq!(heal_string("90"), Healed::Value(Value::Int(90)));
    assert_eq!(heal_string("True"), Healed::Value(Value::Bool(true)));
    assert_eq!(heal_string("0.5"), Healed::Value(Value::Float(0.5)));
    assert_eq!(heal_string("hello"), Healed::Unchanged);
    assert_eq!(heal_string("'hello'"), Healed::Value(Value::Str("hello".into())));
    assert_eq!(heal_string("1e400"), Healed::Value(Value::Float(f64::INFINITY)));
    // to_dict writes str() of a top-level tuple / complex / set.
    match heal_string("(255,0,0)") {
        Healed::Tuple(v, repr) => {
            assert_eq!(repr, "(255, 0, 0)");
            assert_eq!(v, Value::Array(vec![255.into(), 0.into(), 0.into()]));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(heal_string("1+2j"), Healed::Value(Value::Str("(1+2j)".into())));
    assert_eq!(heal_string("{1, 2}"), Healed::Value(Value::Str("{1, 2}".into())));
    // json.dumps: tuples nested in lists are lists; non-str keys become text.
    let nested = heal_string("[(1, 2), {1: True, None: 2.5}]");
    let Healed::Value(Value::Array(items)) = nested else { panic!() };
    assert_eq!(items[0], Value::Array(vec![1.into(), 2.into()]));
    let obj = items[1].as_object().unwrap();
    assert_eq!(obj.keys().cloned().collect::<Vec<_>>(), vec!["1", "null"]);
    // json.dumps would raise on a nested set: left unhealed (documented).
    assert_eq!(heal_string("[{1}]"), Healed::Unchanged);
    assert_eq!(heal_string("99999999999999999999"), Healed::Value(Value::BigInt("99999999999999999999".into())));
}

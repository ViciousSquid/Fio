//! Documents made to do harm: from a stranger's package, a map or a save
//! mended by hand.

use fio_json::{parse, parse_bytes, Value};
use std::time::Instant;

#[test]
fn a_cut_escape_is_an_error() {
    for text in ["\"\\u12é\"", "\"\\u123é\"", "\"\\u1漢\"", "\"\\u🙂\"", "\"\\ud800\\u12é\"", "\"\\u", "\"\\u12", "{\"\\u123é\": 1}"] {
        assert!(parse(text).is_err(), "{text}");
        assert!(parse_bytes(text.as_bytes()).is_err(), "{text}");
    }
}

/// Some read a document on a thread of 2 MB, and a program's first has 1 MB on
/// Windows: nesting ends before that does.
#[test]
fn what_is_too_deep_is_refused_on_any_thread() {
    let deep = |n: usize| [format!("{}1{}", "[".repeat(n), "]".repeat(n)), format!("{}1{}", "{\"a\":".repeat(n), "}".repeat(n))];
    let work = move || {
        for text in deep(200_000) {
            assert!(parse(&text).is_err());
        }
        for n in [10, 100, 190, 200, 201, 1000] {
            for text in deep(n) {
                assert_eq!(parse(&text).is_ok(), n <= 200, "{n}");
                if let Ok(v) = parse(&text) {
                    // Written, copied, compared and let go of.
                    let copy = v.clone();
                    assert!(copy == v);
                    assert_eq!(parse(&fio_json::dumps_compact(&v)).unwrap(), v);
                }
            }
        }
    };
    std::thread::Builder::new().stack_size(1 << 20).spawn(work).unwrap().join().unwrap();
}

#[test]
fn an_object_of_many_keys_is_read_in_no_time() {
    let began = Instant::now();
    let keys: Vec<String> = (0..300_000).map(|i| format!("\"k{i}\": {i}")).collect();
    let v = parse(&format!("{{{}, \"k7\": \"last\"}}", keys.join(","))).unwrap();
    let m = v.as_object().unwrap();
    assert_eq!((m.len(), m.get("k7")), (300_000, Some(&Value::Str("last".into()))));
    assert_eq!(m.keys().nth(7).unwrap().as_str(), "k7");
    assert!(began.elapsed().as_secs_f64() < 10.0, "{:?}", began.elapsed());
}

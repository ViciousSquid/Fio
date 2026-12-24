//! Trace parity ratchet.
//!
//! Replays every fixture under `tests/diff/fixtures/trace` and compares the
//! verdicts with `tests/diff/trace_parity.json`, the parity the tree is known to
//! reach: per map, per component, `"same"` or the first divergent tick.
//!
//! * A component that diverges **earlier** than the ratchet says (or that
//!   was `"same"` and no longer is) fails the test: a regression.
//! * A component that got further is reported; run with `FIO_DIFF_BLESS=1`
//!   to rewrite the ratchet, and commit it.
//!
//! The port is complete for a map when every component is `"same"`: the
//! running digest is then `tools/trace_play.py`'s, bit for bit.

use fio_diff::{fixtures, render, replay_file, workspace_root, Verdict, COMPONENTS};
use fio_json::{Map, Value};

fn reach(v: &Value) -> u64 {
    match v.as_str() {
        Some("same") => u64::MAX,
        _ => v.as_f64().map(|f| f as u64).unwrap_or(0),
    }
}

#[test]
#[cfg_attr(
    not(feature = "platform-libm"),
    ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
)]
fn trace_parity_does_not_regress() {
    // (The players of Terrain_Test_small2 and Topdown_example walk off their
    // terrains, which have no walls in Python.)
    fio_sim::terrain::stack::open_edges();
    let files = fixtures();
    if files.is_empty() {
        eprintln!("skipped: no trace fixtures (run diff/python/emit_trace_fixtures.py)");
        return;
    }
    let ratchet_path = workspace_root().join("tests/diff/trace_parity.json");
    let ratchet = std::fs::read(&ratchet_path)
        .ok()
        .and_then(|b| fio_json::parse_bytes(&b).ok())
        .unwrap_or(Value::Object(Map::new()));
    let bless = std::env::var_os("FIO_DIFF_BLESS").is_some();
    let mut now = Map::new();
    let mut regressions = Vec::new();
    let mut improvements = Vec::new();
    for f in files {
        let report = replay_file(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        eprint!("{}", render(&report));
        let known = ratchet.get(&report.map);
        let mut entry = Map::new();
        for name in COMPONENTS {
            let verdict = report.get(name);
            let got = verdict.first_bad().unwrap_or(u64::MAX);
            let want = known.and_then(|k| k.get(name)).map(reach).unwrap_or(0);
            if got < want {
                regressions.push(format!(
                    "{} {name}: {verdict:?}, ratchet says {}",
                    report.map,
                    if want == u64::MAX {
                        "same".to_string()
                    } else {
                        format!("tick {want}")
                    }
                ));
            } else if got > want {
                improvements.push(format!(
                    "{} {name}: now {}",
                    report.map,
                    if got == u64::MAX {
                        "same".to_string()
                    } else {
                        format!("tick {got}")
                    }
                ));
            }
            entry.insert(
                name,
                match verdict {
                    Verdict::Same => Value::Str("same".into()),
                    Verdict::Differs(t, _) => Value::Int(*t as i64),
                },
            );
        }
        now.insert(report.map.as_str(), Value::Object(entry));
    }
    if bless {
        let text = fio_json::dumps_indent(&Value::Object(now), 1);
        std::fs::write(&ratchet_path, text + "\n").expect("write ratchet");
    } else if !improvements.is_empty() {
        eprintln!(
            "parity improved (FIO_DIFF_BLESS=1 to record):\n  {}",
            improvements.join("\n  ")
        );
    }
    assert!(
        regressions.is_empty() || bless,
        "trace parity regressed:\n  {}",
        regressions.join("\n  ")
    );
}

//! The simulation gives the same bits on every machine.
//!
//! Replays trace fixtures that exercise Soma bodies, monsters, movers,
//! portals, the player and terrain, and compares Rust's running digest of
//! the whole published state (every tick) with `tests/diff/portable_digests.json`.
//! The digests are Rust's own, not Python's: CI runs this on Linux, macOS
//! and Windows, so a platform-dependent result anywhere in the simulation
//! (a libm call, a CPU-dispatched kernel, a core-count-dependent split)
//! fails it on some machine. See `fio_math::det`.
//!
//! After an intended change to the simulation, rewrite the file with
//! `FIO_DIFF_BLESS=1 cargo test -p fio-diff --test portable` and commit it.
//! With `--features platform-libm` the simulation rounds as the platform's
//! libm does, so the digests are not these: the test is skipped then.

use fio_diff::{replay_file, workspace_root};
use fio_json::{Map, Value};

const MAPS: [&str; 7] = [
    "physics_test",
    "gravity_test",
    "Monster_Arena_4x12",
    "Portal_Test",
    "Office_1970s",
    "Lift_1970s_Test",
    "Terrain_Test_small",
];

#[test]
#[cfg_attr(
    feature = "platform-libm",
    ignore = "the digests are of the portable maths"
)]
fn simulation_digests_are_the_same_on_every_machine() {
    let dir = workspace_root().join("tests/diff/fixtures/trace");
    let golden_path = workspace_root().join("tests/diff/portable_digests.json");
    let golden = std::fs::read(&golden_path)
        .ok()
        .and_then(|b| fio_json::parse_bytes(&b).ok())
        .unwrap_or(Value::Object(Map::new()));
    let bless = std::env::var_os("FIO_DIFF_BLESS").is_some();
    let mut now = Map::new();
    let mut wrong = Vec::new();
    for map in MAPS {
        let report =
            replay_file(&dir.join(format!("{map}.json"))).unwrap_or_else(|e| panic!("{map}: {e}"));
        let want = golden.get(map).and_then(Value::as_str).unwrap_or("");
        if report.rust_digest != want {
            wrong.push(format!(
                "{map}: {} ticks, digest {} (file says {want:?})",
                report.ticks, report.rust_digest
            ));
        }
        now.insert(map, Value::Str(report.rust_digest));
    }
    if bless {
        let text = fio_json::dumps_indent(&Value::Object(now), 1);
        std::fs::write(&golden_path, text + "\n").expect("write digests");
    } else {
        assert!(
            wrong.is_empty(),
            "the simulation differs from the committed digests:\n  {}",
            wrong.join("\n  ")
        );
    }
}

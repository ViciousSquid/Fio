//! Every map shipped with the Python Fio must parse and re-serialise
//! byte-for-byte under one of the `json.dumps` layouts Fio writes with.

use fio_json::{dumps, parse_bytes, DumpOptions};
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn layouts() -> Vec<DumpOptions> {
    let mut v = Vec::new();
    for indent in [None, Some(1), Some(2), Some(4)] {
        for seps in [None, Some((",", ":"))] {
            for ensure_ascii in [true, false] {
                v.push(DumpOptions { indent, separators: seps, ensure_ascii, ..Default::default() });
            }
        }
    }
    v
}

#[test]
fn shipped_maps_round_trip_byte_identical() {
    let dir = repo_root().join("maps");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("no maps directory at {}; skipping", dir.display());
        return;
    };
    let mut checked = 0;
    let mut failures = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let value = parse_bytes(&bytes).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_end_matches('\n');
        if !layouts().iter().any(|o| dumps(&value, o) == text) {
            failures.push(path.file_name().unwrap().to_string_lossy().to_string());
        }
        checked += 1;
    }
    assert!(checked > 0);
    assert!(failures.is_empty(), "not byte-identical under any Python layout: {failures:?}");
}

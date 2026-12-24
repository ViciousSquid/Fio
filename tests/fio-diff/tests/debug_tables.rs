//! Debug Tables parity ratchet.
//!
//! Each `tests/diff/fixtures/debug_tables/<map>_t<N>.zip` is Python's Debug Tables
//! export (`diff/python/export_debug_tables.py --map maps/<map>.json
//! --ticks N`: Edit for N = 0, else Play after N ticks of
//! `tools/trace_play.py`'s input). The test makes Rust's export of the same
//! map after the same input (`fio_diff::export_tables`) and compares them
//! (`fio_diff::tables`), then checks the result against
//! `tests/diff/debug_tables_parity.json`: per fixture, the `Table/column`s (and
//! `Table#rows`, the live row count) known to agree.
//!
//! * One listed as agreeing that no longer does fails the test: a
//!   regression.
//! * One that newly agrees is reported; run with `FIO_DIFF_BLESS=1` to
//!   rewrite the ratchet, and commit it.
//!
//! The fixtures are committed, so this keeps working once Python is gone.

use std::path::Path;

use fio_diff::tables::{compare, read, read_file, render, Comparison, Opts};
use fio_diff::{export_tables, workspace_root};
use fio_json::{Map, Value};

fn fixtures() -> Vec<std::path::PathBuf> {
    let dir = workspace_root().join("tests/diff/fixtures/debug_tables");
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e == "zip"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// `<map>_t<N>` -> (`maps/<map>.json`, N).
fn map_and_ticks(stem: &str) -> (String, u64) {
    let (map, ticks) = stem.rsplit_once("_t").expect("fixture name <map>_t<N>");
    (format!("maps/{map}.json"), ticks.parse().expect("ticks"))
}

/// What agrees: equal columns, and `Table#rows` where the counts match.
fn agreeing(c: &Comparison) -> Vec<String> {
    let mut v = c.equal_columns();
    v.extend(c.tables.iter().filter(|t| t.count.0 == t.count.1).map(|t| format!("{}#rows", t.label)));
    v.sort();
    v
}

#[test]
fn debug_tables_parity_does_not_regress() {
    let files = fixtures();
    assert!(!files.is_empty(), "no Debug Tables fixtures under tests/diff/fixtures/debug_tables");
    let ratchet_path = workspace_root().join("tests/diff/debug_tables_parity.json");
    let ratchet = std::fs::read(&ratchet_path)
        .ok()
        .and_then(|b| fio_json::parse_bytes(&b).ok())
        .unwrap_or(Value::Object(Map::new()));
    let bless = std::env::var_os("FIO_DIFF_BLESS").is_some();
    let mut now = Map::new();
    let mut regressions = Vec::new();
    let mut improvements = Vec::new();
    for f in files {
        let stem = f.file_stem().unwrap().to_string_lossy().to_string();
        let (map, ticks) = map_and_ticks(&stem);
        let py = read_file(&f).unwrap();
        let rs = read(export_tables(Path::new(&map), ticks).unwrap()).unwrap();
        assert_eq!(rs.producer, "fio-rs");
        let c = compare(&py, &rs, ("python", "rust"), &Opts::default());
        eprintln!("== {stem}\n{}", render(&c, false));
        let got = agreeing(&c);
        let want: Vec<String> = ratchet
            .get(&stem)
            .and_then(|k| k.get("agree"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        for w in &want {
            if !got.contains(w) {
                regressions.push(format!("{stem}: {w} no longer agrees with Python"));
            }
        }
        for g in &got {
            if !want.contains(g) {
                improvements.push(format!("{stem}: {g} now agrees"));
            }
        }
        let mut entry = Map::new();
        entry.insert("agree", Value::Array(got.into_iter().map(Value::Str).collect()));
        let mut differ = c.differing_columns();
        differ.extend(c.tables.iter().filter(|t| t.count.0 != t.count.1).map(|t| format!("{}#rows", t.label)));
        entry.insert("differ", Value::Array(differ.into_iter().map(Value::Str).collect()));
        now.insert(stem.as_str(), Value::Object(entry));
    }
    if bless {
        let text = fio_json::dumps(&Value::Object(now), &fio_json::DumpOptions { indent: Some(1), ..Default::default() });
        std::fs::write(&ratchet_path, text + "\n").unwrap();
        eprintln!("wrote {}", ratchet_path.display());
    } else if !improvements.is_empty() {
        eprintln!(
            "Debug Tables parity improved (FIO_DIFF_BLESS=1 to raise the ratchet):\n  {}",
            improvements.join("\n  ")
        );
    }
    assert!(regressions.is_empty(), "Debug Tables parity regressed:\n  {}", regressions.join("\n  "));
}

/// The comparison itself: an export equals itself, and two different maps
/// do not.
#[test]
fn comparison_finds_differences() {
    let dir = workspace_root().join("tests/diff/fixtures/debug_tables");
    let a = read_file(&dir.join("conference_room_t0.zip")).unwrap();
    let b = read_file(&dir.join("physics_test_t120.zip")).unwrap();
    let same = compare(&a, &a, ("a", "b"), &Opts::default());
    assert_eq!(same.failures(), 0);
    assert!(same.equal_columns().len() > 100);
    let other = compare(&a, &b, ("a", "b"), &Opts::default());
    assert!(other.failures() > 0);
    assert!(render(&other, false).contains("DIFFERENT"));
}

/// Rust's export round-trips through the reader with Python's layout.
#[test]
fn rust_export_has_python_layout() {
    let bytes = export_tables(Path::new("maps/gravity_test.json"), 30).unwrap();
    let mut z = fio_format::zip::ZipArchive::from_bytes(bytes.clone()).unwrap();
    for member in [
        "manifest.json",
        "pipeline.json",
        "pipeline.txt",
        "memory.json",
        "memory.txt",
        "key_microscope.json",
        "key_microscope.txt",
        "follow_selection.txt",
        "row_ids.json",
        "RenderTable/bounds.npy",
        "EntityTable/model_base_matrix.npy",
        "MonsterTable/mode.npy",
        "SomaRows/position.npy",
        "GravityVolumes/down.npy",
        "PortalSight/a_basis.npy",
    ] {
        assert!(z.read(member).is_ok(), "{member} missing");
    }
    let e = read(bytes).unwrap();
    let m = e.tables["EntityTable"].field("model_base_matrix").unwrap();
    assert_eq!(m.shape[1..], [16]);
    assert_eq!(e.tables["PortalSight"].field("a_basis").unwrap().shape[1..], [3, 3]);
    assert!(e.pipeline.get("is_play_mode").is_some_and(Value::truthy));
}

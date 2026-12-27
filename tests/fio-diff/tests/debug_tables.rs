//! The Debug Tables export, and how two of them are compared
//! (`tests/diff/DEBUG_TABLES.md`).

use std::path::Path;

use fio_diff::export_tables;
use fio_diff::tables::{compare, read, render, Opts};
use fio_json::Value;

/// The comparison itself: an export equals itself, and two different maps
/// do not.
#[test]
fn comparison_finds_differences() {
    let export = |map: &str, ticks| read(export_tables(Path::new(map), ticks).unwrap()).unwrap();
    let a = export("maps/conference_room.json", 0);
    let b = export("maps/physics_test.json", 120);
    let same = compare(&a, &a, ("a", "b"), &Opts::default());
    assert_eq!(same.failures(), 0);
    assert!(same.equal_columns().len() > 30);
    let other = compare(&a, &b, ("a", "b"), &Opts::default());
    assert!(other.failures() > 0);
    assert!(render(&other, false).contains("DIFFERENT"));
}

/// An export has its members and reads back, with a matrix a row where one is.
#[test]
fn an_export_reads_back() {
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
    assert_eq!(e.producer, "fio-rs");
    let m = e.tables["EntityTable"].field("model_base_matrix").unwrap();
    assert_eq!(m.shape[1..], [16]);
    assert_eq!(e.tables["PortalSight"].field("a_basis").unwrap().shape[1..], [3, 3]);
    assert!(e.pipeline.get("is_play_mode").is_some_and(Value::truthy));
}

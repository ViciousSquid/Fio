//! The map document model, the editor's load/save document steps, and the
//! shipped-map corpus.

use fio_format::fileio::map_layout;
use fio_format::level::{
    drop_play_state, is_legacy_face_layout, is_world_plane_layout, load_level_data,
    migrate_legacy_mass, LoadError, NoGeometry, MASS_UNIT_KEY, MASS_UNIT_KG,
};
use fio_format::pycompat::PyExc;
use fio_format::{validate_level_data, Level, SeqUuids};
use fio_json::{dumps, parse, parse_bytes, DumpOptions, Map, Value};
use std::path::PathBuf;

fn j(s: &str) -> Value {
    parse(s).unwrap()
}
fn obj(s: &str) -> Map {
    j(s).as_object().unwrap().clone()
}

fn maps() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../maps");
    fio_format::pack_maps::files(&dir)
}

/// The layouts Fio writes maps in: the editor's indent=4 / minified, and
/// the other `json.dumps` layouts older tools used.
fn layouts() -> Vec<DumpOptions> {
    let mut v = vec![map_layout(false), map_layout(true)];
    for indent in [None, Some(1), Some(2), Some(4)] {
        for seps in [None, Some((",", ":"))] {
            for ensure_ascii in [true, false] {
                v.push(DumpOptions {
                    indent,
                    separators: seps,
                    ensure_ascii,
                    ..Default::default()
                });
            }
        }
    }
    v
}

/// Every shipped map loads as a `Level`, validates, and saves back to the
/// identical value and — in the layout it was written in — identical bytes.
#[test]
fn every_shipped_map_round_trips() {
    let paths = maps();
    if paths.is_empty() {
        return;
    }
    for path in &paths {
        let bytes = fio_format::pack_maps::read(path.as_ref()).unwrap();
        let original = parse_bytes(&bytes).unwrap();
        let level = Level::parse_bytes(&bytes).unwrap();
        level
            .validate()
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(level.to_value(), original, "{}", path.display());
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_end_matches('\n');
        assert!(
            layouts()
                .iter()
                .any(|o| fio_json::try_dumps(&level.to_value(), o).ok().as_deref() == Some(text)),
            "{}: not byte-identical under any layout",
            path.display()
        );
        // The typed accessors see what is there.
        assert_eq!(
            level.brushes().len(),
            original
                .get("brushes")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        );
        assert_eq!(level.thing_records().count(), level.things().len());
    }
    assert!(paths.len() >= 37, "{}", paths.len());
}

/// The editor's document pipeline over the corpus: load (no geometry
/// migrations), then `get_level_data`. For a map already in the current
/// layout the saved document equals the file except for what the Python
/// would also change; the differences are counted and every map must at
/// least keep every brush and thing, in order, with its id.
#[test]
fn editor_pipeline_over_the_corpus() {
    let mut identical = 0;
    let mut report = Vec::new();
    for path in maps() {
        let v = parse_bytes(&fio_format::pack_maps::read(path.as_ref()).unwrap()).unwrap();
        let mut uuids = SeqUuids::default();
        let mut loaded = load_level_data(&v, false, &mut uuids, &mut NoGeometry).unwrap();
        let saved = loaded.to_level_data(|| "2026-01-01T00:00:00".into());
        // Moved out of the level or copied, it is the same document.
        assert_eq!(
            loaded
                .clone()
                .into_level_data(|| "2026-01-01T00:00:00".into()),
            saved
        );
        let orig = v.as_object().unwrap();
        let ob = orig
            .get("brushes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let sb = saved.get("brushes").unwrap().as_array().unwrap();
        assert_eq!(ob.len(), sb.len());
        for (a, b) in ob.iter().zip(sb) {
            if let Some(id) = a.get("id") {
                assert_eq!(Some(id), b.get("id"));
            }
        }
        let ot = orig
            .get("things")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        assert_eq!(ot, saved.get("things").unwrap().as_array().unwrap().len());
        if Value::Object(saved.clone()) == v {
            identical += 1;
        } else {
            let diff: Vec<&fio_json::Key> = saved
                .keys()
                .chain(orig.keys())
                .filter(|k| saved.get(k) != orig.get(k))
                .collect();
            report.push(format!(
                "{}: {:?}",
                path.file_name().unwrap().to_string_lossy(),
                diff
            ));
        }
        // Saved again after a reload, nothing moves: the layout is a fixed point.
        let again_v = Value::Object(saved.clone());
        let mut again = load_level_data(&again_v, false, &mut uuids, &mut NoGeometry).unwrap();
        assert_eq!(
            again.to_level_data(|| unreachable!()),
            saved,
            "{}",
            path.display()
        );
    }
    eprintln!(
        "editor pipeline: {identical} maps identical; differing:\n{}",
        report.join("\n")
    );
}

// tests/persistence/test_mass_kilograms_migration.py
#[test]
fn mass_kilograms() {
    let crate_ = r#"{"type": "prop_physics", "pos": [0.0, 0.0, 0.0], "properties": {"name": "crate", "id": "crate-1", "mass": 2.0}}"#;
    let old = j(&format!(
        r#"{{"version": 5, "brushes": [], "things": [{crate_}]}}"#
    ));
    let untouched = old.clone();
    let mut l = load_level_data(&old, false, &mut SeqUuids::default(), &mut NoGeometry).unwrap();
    assert_eq!(
        l.things[0].get("properties").unwrap().get("mass"),
        Some(&Value::Float(40.0))
    );
    assert_eq!(old, untouched); // the document is not changed
                                // Saved: marked, and loading the save twice never multiplies again.
    let saved = Value::Object(l.to_level_data(|| "t".into()));
    assert_eq!(
        saved.get(MASS_UNIT_KEY),
        Some(&Value::Str(MASS_UNIT_KG.into()))
    );
    for _ in 0..2 {
        let again =
            load_level_data(&saved, false, &mut SeqUuids::default(), &mut NoGeometry).unwrap();
        assert_eq!(
            again.things[0].get("properties").unwrap().get("mass"),
            Some(&Value::Float(40.0))
        );
    }
    // A map with the marker keeps its kilograms.
    let marked = j(&format!(
        r#"{{"version": 5, "mass_unit": "kg", "brushes": [], "things": [{crate_}]}}"#
    ));
    let l = load_level_data(&marked, false, &mut SeqUuids::default(), &mut NoGeometry).unwrap();
    assert_eq!(
        l.things[0].get("properties").unwrap().get("mass"),
        Some(&Value::Float(2.0))
    );
}

// ::test_only_numbers_are_migrated
#[test]
fn only_numbers_are_migrated() {
    for v in [r#""heavy""#, "null", "true", "NaN"] {
        let mut props = obj(&format!(r#"{{"mass": {v}}}"#));
        let before = props.clone();
        assert!(!migrate_legacy_mass(&mut props));
        if v != "NaN" {
            assert_eq!(props, before);
        }
    }
    assert!(!migrate_legacy_mass(&mut Map::new()));
    let mut props = obj(r#"{"mass": "1.5"}"#);
    assert!(migrate_legacy_mass(&mut props));
    assert_eq!(props.get("mass"), Some(&Value::Float(30.0)));
}

// engine/prop_entity.py migrate_legacy_mass: `float(value)` raising leaves the
// mass alone. CPython's float() does not skip U+001C..U+001F (they are
// str.isspace() but not Py_ISSPACE), so such a mass is not migrated; Unicode
// whitespace (NBSP) is skipped. (fio-entities used to agree with this and
// fio-format did not; fio-entities now re-exports this implementation.)
#[test]
fn mass_text_is_read_as_python_float() {
    let mut props = Map::new();
    props.insert("mass", Value::Str("\u{1c}1.5".into()));
    assert!(!migrate_legacy_mass(&mut props));
    assert_eq!(props.get("mass"), Some(&Value::Str("\u{1c}1.5".into())));
    let mut props = Map::new();
    props.insert("mass", Value::Str("\u{a0}1.5 ".into()));
    assert!(migrate_legacy_mass(&mut props));
    assert_eq!(props.get("mass"), Some(&Value::Float(30.0)));
}

// player/tests/test_world_validation.py::test_a_world_from_a_newer_fio_is_refused
// and EditorState.validate_level_data's message.
#[test]
fn newer_version_refused() {
    let err =
        validate_level_data(&j(r#"{"version": 6, "brushes": [], "things": []}"#)).unwrap_err();
    assert_eq!(
        err.message,
        "this map was saved by a newer version of Fio (map format 6; this build reads up to 5)"
    );
    // A float or bool version is not an int: not refused.
    validate_level_data(&j(r#"{"version": 6.0}"#)).unwrap();
    validate_level_data(&j(r#"{"version": true}"#)).unwrap();
    validate_level_data(&j(r#"{"version": 5}"#)).unwrap();
    let big = j(r#"{"version": 99999999999999999999}"#);
    assert!(validate_level_data(&big)
        .unwrap_err()
        .message
        .contains("map format 99999999999999999999"));
}

#[test]
fn layout_predicates() {
    for (v, legacy, world) in [
        ("{}", true, true),
        (r#"{"version": 3}"#, true, true),
        (r#"{"version": 4}"#, false, true),
        (r#"{"version": 5}"#, false, false),
        (r#"{"version": "4"}"#, false, true),
        (r#"{"version": "4.0"}"#, true, true),
        (r#"{"version": 4.9}"#, false, true),
        (r#"{"version": NaN}"#, true, true),
        (r#"{"version": [5]}"#, true, true),
    ] {
        let m = obj(v);
        assert_eq!(is_legacy_face_layout(&m), Ok(legacy), "{v}");
        assert_eq!(is_world_plane_layout(&m), Ok(world), "{v}");
    }
    assert_eq!(
        is_legacy_face_layout(&obj(r#"{"version": Infinity}"#)),
        Err(PyExc::OverflowError)
    );
    let err = load_level_data(
        &j(r#"{"version": Infinity}"#),
        false,
        &mut SeqUuids::default(),
        &mut NoGeometry,
    );
    assert_eq!(err.unwrap_err(), LoadError::Version(PyExc::OverflowError));
}

#[test]
fn play_state_is_dropped() {
    let mut box_ = obj(
        r#"{"pos": [9, 9, 9], "original_pos": [1, 2, 3], "rotation_yaw": 5, "size": [1, 1, 1]}"#,
    );
    assert_eq!(drop_play_state(&mut box_), ["original_pos", "rotation_yaw"]);
    assert_eq!(
        Value::Object(box_),
        j(r#"{"pos": [1.0, 2.0, 3.0], "size": [1, 1, 1]}"#)
    );
    let mut angled = obj(r#"{"pos": [9, 9, 9], "original_pos": [1, 2, 3], "geometry": {}}"#);
    drop_play_state(&mut angled);
    assert_eq!(
        Value::Object(angled),
        j(r#"{"pos": [9, 9, 9], "geometry": {}}"#)
    );
    let mut plain = obj(r#"{"pos": [9, 9, 9]}"#);
    assert!(drop_play_state(&mut plain).is_empty());
}

/// `_dedupe_loaded_ids` and id backfill, with deterministic UUIDs.
#[test]
fn ids_backfilled_and_deduped() {
    let doc = j(r#"{"version": 5, "brushes": [
            {"id": "a", "pos": [0,0,0], "size": [1,1,1]},
            {"id": "a", "pos": [0,0,0], "size": [1,1,1]},
            {"pos": [0,0,0], "size": [1,1,1]}],
        "things": [{"type": "light", "properties": {"id": "a"}},
                   {"type": "light", "properties": {}},
                   {"type": "light", "properties": {"id": 1}},
                   {"type": "light", "properties": {"id": true}}]}"#);
    let mut u = SeqUuids::default();
    let l = load_level_data(&doc, false, &mut u, &mut NoGeometry).unwrap();
    let ids: Vec<&Value> = l
        .brushes
        .iter()
        .map(|b| b.record.get("id").unwrap())
        .collect();
    // The third brush was backfilled first (uuid 1); the duplicate got uuid 2.
    assert_eq!(
        ids,
        [
            &j(r#""a""#),
            &j(r#""00000000-0000-4000-8000-000000000002""#),
            &j(r#""00000000-0000-4000-8000-000000000001""#)
        ]
    );
    let tid = |i: usize| l.things[i].get("properties").unwrap().get("id").cloned();
    assert_eq!(tid(0), Some(j(r#""00000000-0000-4000-8000-000000000003""#)));
    assert_eq!(tid(1), None);
    assert_eq!(tid(2), Some(Value::Int(1)));
    // True == 1 in Python's set: the fourth thing is a duplicate.
    assert_eq!(tid(3), Some(j(r#""00000000-0000-4000-8000-000000000004""#)));
}

/// io_connections are held beside the brush and written back last; an
/// empty list is dropped; runtime keys never reach the file. A top-level key
/// this build does not know does (Rust only).
#[test]
fn save_layout() {
    let doc = j(
        r#"{"version": 4, "created": "2025-01-01T10:00:00", "things": [
            {"type": "x", "properties": {"_cutscene_temporary": true}},
            {"type": "light", "properties": {"id": "l"}}],
        "brushes": [{"id": "b", "io_connections": [{"output": "OnTrigger"}], "pos": [0,0,0], "size": [1,1,1], "_geo_cache": 1},
                    {"id": "c", "io_connections": [], "pos": [0,0,0], "size": [1,1,1]}],
        "logic_graph": {"node_positions": {"b": [1, 2]}},
        "additional_terrains": [{"id": "t2"}], "terrain_data": {"id": "t1"},
        "items": {"custom2": {"kind": "pickup"}, "custom1": {"kind": "weapon"}},
        "visgroups": [{"name": "G", "ids": ["l", "gone", "b"]}],
        "lightmap_scene_hash": "abc", "unknown": 1}"#,
    );
    let mut l = load_level_data(&doc, false, &mut SeqUuids::default(), &mut NoGeometry).unwrap();
    assert!(l.flags.legacy_mass && l.flags.world_planes && !l.flags.legacy_faces);
    let saved = Value::Object(l.to_level_data(|| unreachable!()));
    let expected = j(r#"{"version": 5, "mass_unit": "kg",
        "brushes": [{"id": "b", "pos": [0,0,0], "size": [1,1,1], "io_connections": [{"output": "OnTrigger"}]},
                    {"id": "c", "pos": [0,0,0], "size": [1,1,1]}],
        "things": [{"type": "light", "properties": {"id": "l"}}],
        "created": "2025-01-01T10:00:00",
        "items": {"custom1": {"kind": "weapon"}, "custom2": {"kind": "pickup"}},
        "terrain_data": {"id": "t1"}, "additional_terrains": [{"id": "t2"}],
        "visgroups": [{"id": "00000000-0000-4000-8000-000000000001", "name": "G", "visible": true, "ids": ["b", "l"]}],
        "cordon": {"enabled": false, "min": [-512.0, -512.0, -512.0], "max": [512.0, 512.0, 512.0]},
        "lightmap_scene_hash": "abc",
        "logic_graph": {"node_positions": {"b": [1, 2]}}, "unknown": 1}"#);
    assert_eq!(saved, expected);
    assert_eq!(
        dumps(&saved, &map_layout(true)),
        fio_json::dumps_compact(&expected),
    );
    // No created yet: stamped once, then kept.
    let mut l =
        load_level_data(&j("{}"), false, &mut SeqUuids::default(), &mut NoGeometry).unwrap();
    let first = l.to_level_data(|| "2026-12-11T09:00:00".into());
    assert_eq!(first.get("created"), Some(&j(r#""2026-12-11T09:00:00""#)));
    assert_eq!(
        l.to_level_data(|| unreachable!()).get("created"),
        first.get("created")
    );
}

#[test]
fn cordon_is_ordered() {
    let doc = j(r#"{"cordon": {"enabled": 1, "min": [10, "5", 0], "max": [0, 0, 0]}}"#);
    let mut l = load_level_data(&doc, false, &mut SeqUuids::default(), &mut NoGeometry).unwrap();
    let saved = l.to_level_data(|| "t".into());
    assert_eq!(
        saved.get("cordon").unwrap(),
        &j(r#"{"enabled": true, "min": [0.0, 0.0, 0.0], "max": [10.0, 5.0, 0.0]}"#)
    );
    assert_eq!(saved.get("visgroups").unwrap(), &j("[]"));
    // A cordon that cannot be read is the default.
    let l = load_level_data(
        &j(r#"{"cordon": {"min": [null]}}"#),
        false,
        &mut SeqUuids::default(),
        &mut NoGeometry,
    )
    .unwrap();
    assert_eq!(l.cordon, Default::default());
}

#[test]
fn level_accessors() {
    let mut level = Level::from_value(j(r#"{"version": 5, "mass_unit": "kg", "created": "c",
        "things": [{"type": "light", "properties": {"id": "x"}}, 3],
        "terrain_data": {"id": "a"}, "logic_graph": {"node_positions": {"n": [0, 0]}}, "custom": [1]}"#))
    .unwrap();
    assert_eq!(level.version_number(), Ok(5));
    assert!(level.masses_are_kg());
    assert_eq!(level.created(), Some("c"));
    assert_eq!(level.thing_records().count(), 1);
    assert_eq!(
        level.thing_records().next().unwrap().kind,
        Some(&j(r#""light""#))
    );
    assert_eq!(level.terrains().len(), 1);
    assert!(level.logic_graph_positions().unwrap().contains_key("n"));
    level.set_terrains([j(r#"{"id": "a"}"#), j(r#"{"id": "b"}"#)]);
    assert_eq!(level.terrains().len(), 2);
    assert_eq!(level.doc.keys().last().unwrap(), "additional_terrains");
    assert_eq!(level.doc.get("custom"), Some(&j("[1]")));
    assert!(Level::from_value(j("[]")).is_err());
}

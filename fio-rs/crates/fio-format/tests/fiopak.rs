//! Ports of player/tests/test_fiopak.py, tests/persistence/test_package_plugins.py
//! and related package assertions, plus reads of the shipped archives.

use fio_format::fiopak::{
    is_plugin_payload, FioPackage, LoadJsonError, Limits, MAX_ASSET_ENTRY_BYTES, MAX_DOCUMENT_BYTES,
    MAX_TOTAL_ASSET_BYTES,
};
use fio_format::zip::{self, ZipArchive, DEFLATED, STORED};
use fio_json::{dumps, dumps_indent, parse, DumpOptions, Value};

fn j(s: &str) -> Value {
    parse(s).unwrap()
}

fn dumps_default(v: &Value) -> String {
    dumps(v, &DumpOptions::default())
}

/// player/tests/fixtures.py::build_package
fn build_package(metadata: &str, maps: &[(&str, &str)], assets: &[(&str, &[u8])], manifest_name: &str) -> Vec<u8> {
    let manifest = dumps_indent(&j(metadata), 2);
    let mut entries: Vec<(String, Vec<u8>)> = vec![(manifest_name.into(), manifest.into_bytes())];
    for (p, m) in maps {
        entries.push((p.to_string(), dumps_default(&j(m)).into_bytes()));
    }
    for (p, b) in assets {
        entries.push((p.to_string(), b.to_vec()));
    }
    let refs: Vec<(&str, &[u8], u16)> = entries.iter().map(|(n, d)| (n.as_str(), d.as_slice(), DEFLATED)).collect();
    zip::build(&refs).unwrap()
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n-not-a-real-png-";

/// fixtures.minimal_package
fn minimal_package() -> Vec<u8> {
    build_package(
        r#"{"title": "Test Game", "author": "tests", "map_path": "maps/level.json"}"#,
        &[(
            "maps/level.json",
            r#"{"version": 3, "brushes": [{"pos": [0, 0, 0], "size": [100, 10, 100], "textures": {}, "id": 1}],
                "things": [{"type": "PlayerStart", "pos": [0.0, 32.0, 0.0], "properties": {}},
                           {"type": "light", "pos": [0, 100, 0], "properties": {"radius": 400}}]}"#,
        )],
        &[("assets/textures/floor.png", PNG)],
        "metadata.json",
    )
}

/// _archive_with_declared_sizes: stored entries holding b"X" whose central
/// directory declares other uncompressed sizes.
fn archive_with_declared_sizes(sizes: &[u64], names: Option<&[&str]>) -> Vec<u8> {
    let default: Vec<String> = (0..sizes.len()).map(|i| format!("assets/test{i}.bin")).collect();
    let names: Vec<String> = match names {
        Some(n) => n.iter().map(|s| s.to_string()).collect(),
        None => default,
    };
    let refs: Vec<(&str, &[u8], u16)> = names.iter().map(|n| (n.as_str(), &b"X"[..], STORED)).collect();
    let mut raw = zip::build(&refs).unwrap();
    let mut pos = 0;
    while let Some(off) = raw[pos..].windows(4).position(|w| w == b"PK\x01\x02") {
        let p = pos + off;
        let name_len = u16::from_le_bytes([raw[p + 28], raw[p + 29]]) as usize;
        let extra = u16::from_le_bytes([raw[p + 30], raw[p + 31]]) as usize;
        let comment = u16::from_le_bytes([raw[p + 32], raw[p + 33]]) as usize;
        let name = String::from_utf8(raw[p + 46..p + 46 + name_len].to_vec()).unwrap();
        if let Some(i) = names.iter().position(|n| *n == name) {
            raw[p + 24..p + 28].copy_from_slice(&(sizes[i] as u32).to_le_bytes());
        }
        pos = p + 46 + name_len + extra + comment;
    }
    raw
}

// test_open_from_bytes_and_metadata
#[test]
fn open_from_bytes_and_metadata() {
    let pak = FioPackage::from_bytes(minimal_package()).unwrap();
    assert_eq!(pak.title(), "Test Game");
    assert_eq!(pak.metadata().get("author"), Some(&j(r#""tests""#)));
}

// test_start_map_resolution
#[test]
fn start_map_resolution() {
    let mut pak = FioPackage::from_bytes(minimal_package()).unwrap();
    assert_eq!(pak.start_map_path().unwrap(), "maps/level.json");
    let level = pak.load_start_map().unwrap();
    assert_eq!(level.get("version"), Some(&Value::Int(3)));
    assert_eq!(level.get("brushes").unwrap().as_array().unwrap().len(), 1);
}

// test_list_maps_excludes_manifest
#[test]
fn list_maps_excludes_manifest() {
    let pak = FioPackage::from_bytes(minimal_package()).unwrap();
    assert_eq!(pak.list_maps(), ["maps/level.json"]);
}

// test_read_asset_direct / _by_basename_fallback / test_open_asset_returns_stream
#[test]
fn read_asset_direct_and_by_basename() {
    let mut pak = FioPackage::from_bytes(minimal_package()).unwrap();
    assert!(pak.read_asset("assets/textures/floor.png").unwrap().starts_with(b"\x89PNG"));
    assert!(pak.read_asset("floor.png").is_some());
}

// test_read_asset_assets_prefix_optional
#[test]
fn assets_prefix_optional() {
    let data = build_package(
        r#"{"title": "P", "map_path": "maps/m.json"}"#,
        &[("maps/m.json", r#"{"brushes": [], "things": []}"#)],
        &[("tex/x.png", b"XYZ")],
        "metadata.json",
    );
    let mut pak = FioPackage::from_bytes(data).unwrap();
    assert_eq!(pak.read_asset("tex/x.png").unwrap(), b"XYZ");
    assert_eq!(pak.read_asset("x.png").unwrap(), b"XYZ");
}

// test_oversized_asset_is_rejected_before_inflation
#[test]
fn oversized_asset_rejected() {
    let data = archive_with_declared_sizes(&[MAX_ASSET_ENTRY_BYTES + 1], None);
    let mut pak = FioPackage::from_bytes(data).unwrap();
    assert!(pak.read_asset("assets/test0.bin").is_none());
}

// test_cumulative_asset_budget_is_enforced
#[test]
fn cumulative_budget() {
    let per_entry = 100 * 1024 * 1024;
    let count = (MAX_TOTAL_ASSET_BYTES / per_entry) as usize + 1;
    let data = archive_with_declared_sizes(&vec![per_entry; count], None);
    let mut pak = FioPackage::from_bytes(data).unwrap();
    for i in 0..count - 1 {
        assert_eq!(pak.read_asset(&format!("assets/test{i}.bin")).unwrap(), b"X");
    }
    assert!(pak.read_asset(&format!("assets/test{}.bin", count - 1)).is_none());
}

// test_missing_asset_returns_none
#[test]
fn missing_asset() {
    let mut pak = FioPackage::from_bytes(minimal_package()).unwrap();
    assert!(pak.read_asset("nope/missing.png").is_none());
    assert!(!pak.has_asset("nope/missing.png"));
    assert_eq!(pak.missing.last().unwrap().path, "nope/missing.png");
}

// test_legacy_manifest_json_name
#[test]
fn legacy_manifest_name() {
    let data = build_package(
        r#"{"title": "Legacy", "map_path": "maps/m.json"}"#,
        &[("maps/m.json", r#"{"brushes": [], "things": []}"#)],
        &[],
        "manifest.json",
    );
    let pak = FioPackage::from_bytes(data).unwrap();
    assert_eq!(pak.title(), "Legacy");
    assert_eq!(pak.start_map_path().unwrap(), "maps/m.json");
}

// test_start_map_autodetect_when_manifest_missing
#[test]
fn autodetect_without_manifest() {
    let data = zip::build(&[("maps/only.json", br#"{"brushes": [], "things": []}"#, DEFLATED)]).unwrap();
    let pak = FioPackage::from_bytes(data).unwrap();
    assert_eq!(pak.start_map_path().unwrap(), "maps/only.json");
    assert_eq!(pak.title(), "Untitled");
}

// test_stale_manifest_map_path_recovers_by_basename
#[test]
fn stale_manifest_recovers_by_basename() {
    let data = build_package(
        r#"{"title": "P", "map_path": "wrong/place/level.json"}"#,
        &[("maps/level.json", r#"{"brushes": [], "things": []}"#)],
        &[],
        "metadata.json",
    );
    assert_eq!(FioPackage::from_bytes(data).unwrap().start_map_path().unwrap(), "maps/level.json");
}

// test_no_map_raises / test_bad_zip_raises / test_missing_file_raises
#[test]
fn errors() {
    let data = zip::build(&[("metadata.json", br#"{"title": "empty"}"#, DEFLATED)]).unwrap();
    let pak = FioPackage::from_bytes(data).unwrap();
    assert_eq!(pak.start_map_path().unwrap_err().0, "No map (.json) found in package: <bytes>");
    assert_eq!(FioPackage::from_bytes(b"this is not a zip".to_vec()).unwrap_err().0, "Not a valid .fiopak (bad zip)");
    assert_eq!(
        FioPackage::open("/no/such/package.fiopak").unwrap_err().0,
        "Package not found: /no/such/package.fiopak"
    );
}

// test_real_repo_map_roundtrips
#[test]
fn real_repo_map() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps/DevTest.json");
    let Ok(text) = std::fs::read_to_string(&src) else { return };
    let data = build_package(r#"{"title": "DevTest.json", "map_path": "maps/DevTest.json"}"#, &[("maps/DevTest.json", &text)], &[], "metadata.json");
    let mut pak = FioPackage::from_bytes(data).unwrap();
    let level = pak.load_start_map().unwrap();
    assert!(level.contains_key("brushes") && level.contains_key("things"));
    assert_eq!(Value::Object(level), parse(&text).unwrap());
}

// TestPackageDocumentLimits
#[test]
fn document_limits() {
    let data = archive_with_declared_sizes(&[MAX_DOCUMENT_BYTES + 1], Some(&["metadata.json"]));
    let err = FioPackage::from_bytes(data).unwrap_err();
    assert_eq!(err.0, format!("'metadata.json' is {} bytes, over the {MAX_DOCUMENT_BYTES} byte limit for package documents", MAX_DOCUMENT_BYTES + 1));
    let data = archive_with_declared_sizes(&[MAX_DOCUMENT_BYTES + 1], Some(&["maps/huge.json"]));
    let mut pak = FioPackage::from_bytes(data).unwrap();
    assert!(pak.load_start_map().is_err());
}

fn engine_package(entries: &[(&str, &[u8])]) -> FioPackage {
    let mut all: Vec<(&str, &[u8], u16)> = vec![
        ("metadata.json", &br#"{"map_path": "maps/a.json"}"#[..], DEFLATED),
        ("maps/a.json", br#"{"version": 3, "brushes": [], "things": []}"#, DEFLATED),
    ];
    all.extend(entries.iter().map(|(n, d)| (*n, *d, DEFLATED)));
    FioPackage::from_bytes(zip::build(&all).unwrap()).unwrap()
}

// TestEnginePackageCalls::test_member_names_an_entry_exactly_or_nothing
#[test]
fn member_names_exactly() {
    let p = engine_package(&[("cutscenes/intro.json", b"{}")]);
    assert_eq!(p.member(Some("cutscenes/intro.json")).as_deref(), Some("cutscenes/intro.json"));
    assert_eq!(p.member(Some("cutscenes\\intro.json")).as_deref(), Some("cutscenes/intro.json"));
    assert_eq!(p.member(Some("cutscenes/./intro.json")).as_deref(), Some("cutscenes/intro.json"));
    assert!(p.member(Some("intro.json")).is_none());
    assert!(p.member(Some("cutscenes/missing.json")).is_none());
    for unsafe_ in [Some(""), None, Some("/cutscenes/intro.json"), Some("C:/cutscenes/intro.json"), Some("../cutscenes/intro.json"), Some("cutscenes/../../intro.json")] {
        assert!(p.member(unsafe_).is_none(), "{unsafe_:?}");
    }
}

// ::test_load_json_parses_a_member / ::test_load_json_reports_bad_documents_as_the_engine_expects
#[test]
fn load_json() {
    let cutscene = r#"{"camera": [{"t": 0, "pos": [0, 0, 0]}]}"#;
    let mut p = engine_package(&[("cutscenes/intro.json", cutscene.as_bytes()), ("cutscenes/bad.json", b"{not json"), ("cutscenes/huge.json", b"{}")]);
    assert_eq!(p.load_json("cutscenes/intro.json").unwrap(), j(cutscene));
    assert_eq!(p.load_json("cutscenes/missing.json"), Err(LoadJsonError::KeyError("cutscenes/missing.json".into())));
    assert!(matches!(p.load_json("cutscenes/bad.json"), Err(LoadJsonError::ValueError(_))));
    p.archive().entry_mut("cutscenes/huge.json").unwrap().file_size = MAX_DOCUMENT_BYTES + 1;
    assert!(matches!(p.load_json("cutscenes/huge.json"), Err(LoadJsonError::ValueError(_))));
}

// tests/persistence/test_package_plugins.py
#[test]
fn plugin_payloads_refused() {
    let base: Vec<(&str, &[u8], u16)> = vec![
        ("metadata.json", &br#"{"title":"Demo"}"#[..], DEFLATED),
        ("maps/start.json", br#"{"version":3,"things":[]}"#, DEFLATED),
    ];
    for name in ["plugins/packagedemo/__init__.py", "plugins\\packagedemo\\plugin.py", "Plugins/packagedemo/__init__.py",
                 "maps/../plugins/packagedemo/__init__.py", "./PLUGINS/x.py"] {
        let mut e = base.clone();
        e.push((name, b"x", DEFLATED));
        let err = FioPackage::from_bytes(zip::build(&e).unwrap()).unwrap_err();
        assert!(err.0.contains("Bundled plugins are not permitted"), "{name}");
    }
    // test_package_plugin_dependency_metadata_is_not_code
    let data = zip::build(&[
        ("metadata.json", br#"{"title": "Demo", "plugins": ["packagedemo"]}"#, DEFLATED),
        ("maps/start.json", br#"{"version":3,"things":[]}"#, DEFLATED),
    ])
    .unwrap();
    assert_eq!(FioPackage::from_bytes(data).unwrap().required_plugins(), ["packagedemo"]);
    // test_a_map_merely_named_after_plugins_is_fine
    let data = zip::build(&[
        ("metadata.json", br#"{"title":"Demo"}"#, DEFLATED),
        ("maps/plugins_showcase.json", br#"{"version":3,"things":[]}"#, DEFLATED),
    ])
    .unwrap();
    assert_eq!(FioPackage::from_bytes(data).unwrap().list_maps(), ["maps/plugins_showcase.json"]);
    assert!(!is_plugin_payload("maps/plugins_showcase.json"));
}

// tests/regression/test_release_hardening_3_5_1.py::test_a_manifest_plugins_field_of_the_wrong_type_lists_none
#[test]
fn plugins_field_of_wrong_type() {
    for v in ["5", r#""tidy""#, r#"{"a": 1}"#, "null"] {
        let m = j(&format!(r#"{{"plugins": {v}}}"#));
        assert!(fio_format::fiopak::required_plugins(m.as_object().unwrap()).is_empty());
    }
    let m = j(r#"{"plugins": ["tidy", 3]}"#);
    assert_eq!(fio_format::fiopak::required_plugins(m.as_object().unwrap()), ["tidy"]);
}

// tests/persistence/test_package_import_safety.py::test_a_package_that_inflates_past_the_budget_is_refused
// (the reader's half: a shrunk budget refuses the fourth 512 KiB asset).
#[test]
fn shrunk_budget() {
    let zeros = vec![0u8; 512 * 1024];
    let mut e: Vec<(String, Vec<u8>)> = vec![
        ("metadata.json".into(), br#"{"map_path": "maps/level.json"}"#.to_vec()),
        ("maps/level.json".into(), br#"{"version": 3, "brushes": [], "things": []}"#.to_vec()),
    ];
    for i in 0..4 {
        e.push((format!("assets/pad{i}.bin"), zeros.clone()));
    }
    let refs: Vec<(&str, &[u8], u16)> = e.iter().map(|(n, d)| (n.as_str(), d.as_slice(), DEFLATED)).collect();
    let limits = Limits { max_total_asset_bytes: 1024 * 1024, ..Limits::default() };
    let mut pak = FioPackage::from_bytes_with(zip::build(&refs).unwrap(), "<bytes>", limits).unwrap();
    assert!(pak.read_asset("assets/pad0.bin").is_some());
    assert!(pak.read_asset("assets/pad1.bin").is_some());
    assert!(pak.read_asset("assets/pad2.bin").is_none());
    // Aliases of a cached entry do not count twice.
    assert!(pak.read_asset("pad0.bin").is_some());
}

#[test]
fn resolve_map_within_the_archive() {
    let data = zip::build(&[
        ("maps/a.json", b"{}", DEFLATED),
        ("maps/sub/b.json", b"{}", DEFLATED),
        ("maps/x/c.json", b"{}", DEFLATED),
        ("maps/y/c.json", b"{}", DEFLATED),
    ])
    .unwrap();
    let mut pak = FioPackage::from_bytes(data).unwrap();
    assert_eq!(pak.resolve_map("a", "").unwrap(), "maps/a.json");
    assert_eq!(pak.resolve_map("b.json", "maps/sub/a.json").unwrap(), "maps/sub/b.json");
    assert_eq!(pak.resolve_map("b", "").unwrap(), "maps/sub/b.json"); // unique basename
    assert_eq!(pak.resolve_map("c", "").unwrap_err().0, "Missing or ambiguous package map: c");
    assert_eq!(pak.resolve_map("x/c", "").unwrap(), "maps/x/c.json");
    assert!(pak.resolve_map("zzz", "").is_err());
    assert_eq!(pak.missing.last().unwrap().path, "zzz.json");
}

#[test]
fn terrain_paint_is_laid_over_a_packaged_map() {
    let map = br#"{"version": 5, "brushes": [], "things": [], "terrain_data": {"id": "t", "paint_file": true}}"#;
    let paint = br#"{"format":"terrain_paint","version":1,"stamps":[{"id":"s"}],"paint":{"texture_paint":["b"]}}"#;
    let data = zip::build(&[("maps/m.json", map, DEFLATED), ("maps/m.paint", paint, DEFLATED)]).unwrap();
    let mut pak = FioPackage::from_bytes(data).unwrap();
    let level = pak.load_map("maps/m.json").unwrap();
    assert_eq!(
        level.get("terrain_data").unwrap(),
        &j(r#"{"id": "t", "texture_paint": ["b"], "paint_stamps": [{"id": "s"}]}"#)
    );
    // Without the paint file: unpainted, and the miss is reported.
    let data = zip::build(&[("maps/m.json", map, DEFLATED)]).unwrap();
    let mut pak = FioPackage::from_bytes(data).unwrap();
    let level = pak.load_map("maps/m.json").unwrap();
    assert_eq!(level.get("terrain_data").unwrap(), &j(r#"{"id": "t", "paint_file": true}"#));
    assert_eq!(pak.missing[0].path, "maps/m.paint");
    assert_eq!(pak.missing[0].kind, Some("terrain paint"));
}

#[test]
fn latin1_and_bom_documents() {
    let mut latin = b"{\"title\": \"caf".to_vec();
    latin.push(0xE9);
    latin.extend_from_slice(b"\"}");
    let data = zip::build(&[("metadata.json", &latin, DEFLATED), ("maps/m.json", b"\xEF\xBB\xBF{}", DEFLATED)]).unwrap();
    let mut pak = FioPackage::from_bytes(data).unwrap();
    assert_eq!(pak.title(), "caf\u{e9}");
    assert!(pak.load_start_map().unwrap().is_empty());
}

/// Every shipped archive: entries listed, every member read and CRC-checked.
#[test]
fn shipped_archives_read_and_verify() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../assets");
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut archives = 0;
    let mut members = 0;
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "fiopak") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let mut z = ZipArchive::from_bytes(bytes).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        let entries = z.entries().to_vec();
        for entry in &entries {
            if entry.name.ends_with('/') {
                continue;
            }
            let data = z.read_entry(entry).unwrap_or_else(|err| panic!("{}:{}: {err}", path.display(), entry.name));
            assert_eq!(data.len() as u64, entry.file_size);
            members += 1;
        }
        // And through the package reader: opens, and every asset resolves.
        let mut pak = FioPackage::open(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        for name in pak.namelist() {
            assert_eq!(pak.resolve(&name).as_deref(), Some(name.as_str()));
        }
        if let Some(first) = pak.namelist().into_iter().find(|n| !n.ends_with('/')) {
            assert!(pak.read_asset(&first).is_some());
        }
        archives += 1;
    }
    assert!(archives >= 10, "{archives}");
    assert!(members > 0);
}

/// Archives written here round-trip through the reader.
#[test]
fn written_archives_round_trip() {
    let names: Vec<String> = (0..50).map(|i| format!("assets/textures/t{i}.bin")).collect();
    let datas: Vec<Vec<u8>> = (0..50).map(|i| (0..i * 997).map(|k| (k * 31 + i) as u8).collect()).collect();
    let refs: Vec<(&str, &[u8], u16)> = names
        .iter()
        .zip(&datas)
        .enumerate()
        .map(|(i, (n, d))| (n.as_str(), d.as_slice(), if i % 2 == 0 { DEFLATED } else { STORED }))
        .collect();
    let blob = zip::build(&refs).unwrap();
    let mut pak = FioPackage::from_bytes(blob).unwrap();
    for (n, d) in names.iter().zip(&datas) {
        assert_eq!(&pak.read_asset(n).unwrap(), d);
        let base = n.rsplit('/').next().unwrap();
        assert_eq!(&pak.read_asset(base).unwrap(), d);
    }
}

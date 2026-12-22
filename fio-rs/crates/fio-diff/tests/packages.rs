//! Game packages against Python's own (`diff/python/emit_package_fixtures.py`):
//! what an export packs and what it says it left out, archives in every
//! compression zipfile has, and which packages are refused.

use fio_format::package_export::{export, Hooks, Progress};
use fio_format::package_session::PackageSession;
use fio_format::zip::ZipArchive;
use fio_json::{Map, Value};

fn fixture() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../diff/fixtures/packages.json");
    fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-packages-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn texts<'a>(doc: &'a Value, key: &str) -> Vec<(&'a str, &'a str)> {
    let map = doc.get(key).unwrap().as_object().unwrap();
    map.iter().map(|(k, v)| (&**k, v.as_str().unwrap())).collect()
}

fn unpacked(bytes: Vec<u8>) -> Vec<(String, Vec<u8>)> {
    let mut zip = ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let entries = zip.entries().to_vec();
    let mut out: Vec<_> = entries.iter().map(|e| (e.name.clone(), zip.read_entry(e).unwrap())).collect();
    out.sort();
    out
}

fn base64(text: &str) -> Vec<u8> {
    fio_format::gltf::base64_decode(text).unwrap()
}

#[test]
fn an_export_packs_what_pythons_does() {
    let doc = fixture();
    let root = folder("export");
    for (path, text) in texts(&doc, "project") {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }
    let mut metadata = Map::new();
    for (key, text) in [("title", "A game"), ("author", "me"), ("version", "1.0.0"), ("description", "")] {
        metadata.insert(key, Value::Str(text.into()));
    }
    let fonts = fio_sim::decal_text::other_fonts(&root);
    let hooks = Hooks {
        own_maps: &[],
        font_file: &|name| fio_sim::decal_text::font_file(name, &fonts),
    };
    let out = root.join("game.fiopak");
    let done = export(&root, &out, &metadata, &root.join("maps/start.json"), &hooks, &Progress::default()).unwrap();

    let mut ours: Vec<_> = unpacked(std::fs::read(&out).unwrap()).into_iter().map(|(n, b)| (n, String::from_utf8(b).unwrap())).collect();
    let mut theirs: Vec<_> = texts(&doc, "members").into_iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
    // Python packs every sprite there is; here one that nothing names is left.
    let all = theirs.len();
    theirs.retain(|(n, _)| n != "assets/sprites/implicit.png");
    assert_eq!(theirs.len(), all - 1);
    theirs.sort();
    // A version-5 map goes in as it was saved; Python makes it version 4.
    for (name, text) in ours.iter_mut().filter(|(n, _)| n.starts_with("maps/") && n.ends_with(".json")) {
        let Ok(Value::Object(m)) = fio_json::parse(text) else { continue };
        if m.get("version").and_then(Value::as_i64) == Some(fio_format::level::MAP_VERSION) {
            println!("{name}");
            let old = Value::Object(fio_geometry::placement::export_world_level(&m));
            *text = fio_json::dumps(&old, &fio_json::DumpOptions { indent: Some(2), ..Default::default() });
        }
    }
    // The manifest says which Fio's it is (Rust only).
    let manifest = ours.iter_mut().find(|(n, _)| n == "metadata.json").unwrap();
    let Value::Object(mut m) = fio_json::parse(&manifest.1).unwrap() else { panic!() };
    assert_eq!(m.remove("fiopak_version"), Some(Value::Int(4)));
    assert_eq!(m.remove("exporter"), Some(Value::Str("Fio Package Exporter 4.0".into())));
    manifest.1 = fio_json::dumps(&Value::Object(m), &fio_json::DumpOptions { indent: Some(2), ..Default::default() });
    assert_eq!(ours, theirs);
    let mut said: Vec<String> = done.warnings.iter().map(|w| w.replace(&*root.to_string_lossy(), "<root>")).collect();
    said.sort();
    let theirs: Vec<&str> = doc.get("errors").unwrap().as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect();
    assert_eq!(said, theirs);

    // The same bytes each time, and played from where it is.
    let first = std::fs::read(&out).unwrap();
    export(&root, &out, &metadata, &root.join("maps/start.json"), &hooks, &Progress::default()).unwrap();
    assert!(std::fs::read(&out).unwrap() == first);
    assert_eq!(PackageSession::open(&out).unwrap().start_map, "maps/start.json");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn every_compression_zipfile_writes_is_read() {
    let doc = fixture();
    let mut files: Vec<_> = texts(&doc, "files").into_iter().map(|(n, t)| (n.to_string(), t.as_bytes().to_vec())).collect();
    files.sort();
    let archives = texts(&doc, "archives");
    assert_eq!(archives.len(), 4);
    for (method, packed) in archives {
        assert!(unpacked(base64(packed)) == files, "{method}");
    }
}

#[test]
fn the_packages_python_refuses_are_refused() {
    let doc = fixture();
    let dir = folder("hostile");
    for case in doc.get("hostile").unwrap().as_array().unwrap() {
        let [name, packed, said] = &case.as_array().unwrap()[..] else { panic!() };
        let path = dir.join("case.fiopak");
        // Marked as version 4, so that each is refused for its own fault.
        let mut data = base64(packed.as_str().unwrap());
        if data.len() >= 22 && data[data.len() - 22..].starts_with(b"PK\x05\x06") {
            data.truncate(data.len() - 2);
            data.extend(b"\x08\0fiopak 4");
        }
        std::fs::write(&path, data).unwrap();
        let ours = PackageSession::open(&path).err();
        assert_eq!(ours.as_deref(), said.as_str(), "{name:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

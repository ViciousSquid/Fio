//! What may go wrong with a `.fiopak` between two Fios: one of another
//! version, cut short, damaged on the way or made to do harm; and an export
//! that fails, which must leave the package that was there.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use fio_format::asset_archive;
use fio_format::package_export::{export, Exported, Hooks, Progress};
use fio_format::package_session::PackageSession;
use fio_format::zip::{ZipArchive, ZipWriter, STORED};
use fio_json::{Map, Value};
use fio_sim::assets::Assets;

const MAP: &str = r#"{"version": 5, "brushes": [{"id": "b", "name": "floor", "pos": [0, 0, 0], "size": [64, 64, 64], "textures": {"top": "only.png"}}], "things": []}"#;

fn project(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-package-edges-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (name, data) in [("maps/world.json", MAP.as_bytes().to_vec()), ("assets/textures/only.png", (0..5000u32).map(|i| (i * 7 % 251) as u8).collect())] {
        let full = dir.join(name);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, data).unwrap();
    }
    dir
}

fn pack(root: &Path, progress: &Progress) -> Result<Exported, String> {
    let hooks = Hooks { own_maps: &[], font_file: &|_| String::new() };
    export(root, &root.join("world.fiopak"), &Map::new(), &root.join("maps/world.json"), &hooks, progress)
}

/// A package of `files` with that comment.
fn zipped(files: &[(&str, &[u8])], comment: &str) -> Vec<u8> {
    let mut z = ZipWriter::new(Vec::new());
    z.comment = comment.into();
    files.iter().for_each(|(n, d)| z.add(n, d, STORED).unwrap());
    z.finish().unwrap()
}

#[test]
fn version_4_and_later_are_read() {
    let dir = project("version");
    pack(&dir, &Progress::default()).unwrap();
    let made = dir.join("world.fiopak");
    let mut zip = ZipArchive::from_bytes(std::fs::read(&made).unwrap()).unwrap();
    assert_eq!(zip.comment, b"fiopak 4");
    let entry = zip.entry("metadata.json").unwrap().clone();
    let manifest = fio_json::parse_bytes(&zip.read_entry(&entry).unwrap()).unwrap();
    assert_eq!(manifest.get("fiopak_version").and_then(Value::as_i64), Some(4));
    assert_eq!(manifest.get("exporter").and_then(Value::as_str), Some("Fio Package Exporter 4.0"));

    let file = dir.join("other.fiopak");
    let open = |meta: &str, comment: &str| {
        std::fs::write(&file, zipped(&[("metadata.json", meta.as_bytes()), ("maps/world.json", MAP.as_bytes())], comment)).unwrap();
        PackageSession::open(&file).map(|s| s.start_map)
    };
    let world = Ok("maps/world.json".to_string());
    assert_eq!(open("{}", "fiopak 4"), world);
    assert_eq!(open(r#"{"fiopak_version": 4}"#, ""), world);
    for (meta, comment) in [("{}", ""), ("{}", "made by hand"), ("{}", "fiopak 3"), (r#"{"fiopak_version": 3}"#, ""), (r#"{"fiopak_version": "x"}"#, "")] {
        assert!(open(meta, comment).unwrap_err().contains("older Fio"), "{meta} {comment}");
    }
    for (meta, comment) in [("{}", "fiopak 5"), (r#"{"fiopak_version": 5}"#, "")] {
        assert_eq!(open(meta, comment), world, "{meta} {comment}");
        assert_eq!(PackageSession::open(&file).unwrap().version, 5);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_asset_pack_of_an_older_version_is_not_used() {
    let dir = project("packs");
    let get = |name: &str| Assets::new(&dir).bytes(&format!("assets/textures/{name}.png"));
    for (name, comment) in [("old", ""), ("new", "fiopak 5"), ("now", "fiopak 4")] {
        std::fs::write(dir.join(format!("assets/{name}.fiopak")), zipped(&[(&format!("assets/textures/{name}.png"), b"x")], comment)).unwrap();
    }
    asset_archive::changed();
    // One zipped by hand says so in a file, beside `assets` or in its folder.
    let by_hand = [("Mine/metadata.json", &br#"{"fiopak_version": 4}"#[..]), ("Mine/textures/hand.png", b"y")];
    std::fs::write(dir.join("assets/hand.fiopak"), zipped(&by_hand, "")).unwrap();
    asset_archive::changed();
    assert_eq!(get("hand"), Some(b"y".to_vec()));
    assert_eq!((get("old"), get("new"), get("now")), (None, Some(b"x".to_vec()), Some(b"x".to_vec())));
    let index = fio_app::asset_index::AssetIndex::scan(&dir);
    assert_eq!(index.refused.len(), 1, "{:?}", index.refused);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_pack_fio_ships_is_version_4() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../assets");
    let mut n = 0;
    for e in std::fs::read_dir(assets).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "fiopak")) {
        let mut zip = ZipArchive::new(std::io::BufReader::new(std::fs::File::open(e.path()).unwrap())).unwrap();
        assert_eq!(asset_archive::readable(&mut zip), Ok(4), "{:?}", e.path());
        n += 1;
    }
    assert!(n >= 14);
}

#[test]
fn a_damaged_package_is_refused_or_reads_as_it_was() {
    let dir = project("damage");
    pack(&dir, &Progress::default()).unwrap();
    let whole = std::fs::read(dir.join("world.fiopak")).unwrap();
    let all = |file: &Path| -> Result<Vec<(String, Vec<u8>)>, String> {
        PackageSession::verify(file)?;
        let s = PackageSession::open(file)?;
        s.load_map(&s.start_map)?;
        s.names.iter().map(|n| Ok((n.clone(), s.read(n)?))).collect()
    };
    let file = dir.join("hurt.fiopak");
    std::fs::write(&file, &whole).unwrap();
    let mut good = all(&file).unwrap();
    good.sort();

    // Cut short anywhere, it is no package (but for the comment at the very
    // end, which the manifest repeats).
    for cut in (0..whole.len() - 8).step_by(whole.len() / 150 + 1).chain(whole.len() - 40..whole.len() - 8) {
        std::fs::write(&file, &whole[..cut]).unwrap();
        assert!(all(&file).is_err(), "cut at {cut}");
    }
    // One byte wrong: refused, or it did not matter.
    let mut state = 1u64;
    let mut refused = 0;
    for _ in 0..1500 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let (at, bit) = ((state >> 33) as usize % whole.len(), 1 << (state >> 29 & 7));
        let mut hurt = whole.clone();
        hurt[at] ^= bit;
        std::fs::write(&file, hurt).unwrap();
        match all(&file) {
            Err(_) => refused += 1,
            Ok(mut read) => {
                read.sort();
                for (name, data) in &read {
                    let was = good.iter().find(|(n, _)| n == name);
                    assert!(was.is_none_or(|(_, d)| d == data), "{name} was altered by byte {at} and nobody noticed");
                }
            }
        }
    }
    assert!(refused > 700, "{refused}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_package_cannot_reach_outside_itself() {
    let dir = project("hostile");
    let file = dir.join("bad.fiopak");
    for name in ["../evil.png", "/etc/evil.png", "assets/../../evil.png", "C:/evil.png", "assets\\..\\evil.png"] {
        std::fs::write(&file, zipped(&[("metadata.json", b"{}"), ("maps/world.json", MAP.as_bytes()), (name, b"x")], "fiopak 4")).unwrap();
        // Refused whole, or that file is not in it as far as Fio goes.
        if let Ok(s) = PackageSession::open(&file) {
            asset_archive::set_package(&dir, Some(&file));
            assert!(s.member(name).is_none_or(|m| !m.contains("..")) && Assets::new(&dir).bytes(name).is_none(), "{name}");
            asset_archive::set_package(&dir, None);
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failed_export_leaves_the_package_that_was_there() {
    let dir = project("failed");
    let file = dir.join("world.fiopak");
    pack(&dir, &Progress::default()).unwrap();
    let before = std::fs::read(&file).unwrap();
    let kept = |why: &str| {
        assert!(std::fs::read(&file).unwrap() == before, "{why}");
        let left = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().is_file()).count();
        assert_eq!(left, 1, "{why}: a half-written file was left");
    };
    std::fs::write(dir.join("assets/textures/only.png"), b"changed").unwrap();

    let stop = Progress::default();
    stop.cancel.store(true, Ordering::Relaxed);
    assert!(pack(&dir, &stop).is_err());
    kept("cancelled");

    // A file no package may hold: more than 128 MB (sparse, so quick).
    std::fs::File::create(dir.join("assets/textures/only.png")).unwrap().set_len((128 << 20) + 1).unwrap();
    assert!(pack(&dir, &Progress::default()).is_err());
    kept("too big");
    std::fs::write(dir.join("assets/textures/only.png"), b"changed").unwrap();

    std::fs::write(dir.join("maps/world.json"), "{ not a map").unwrap();
    assert!(pack(&dir, &Progress::default()).is_err());
    kept("not a map");

    // And one that works takes its place.
    std::fs::write(dir.join("maps/world.json"), MAP).unwrap();
    pack(&dir, &Progress::default()).unwrap();
    assert_eq!(PackageSession::open(&file).unwrap().read("assets/textures/only.png").unwrap(), b"changed");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A generated world's way out makes another one when it is reached: nothing
/// for the exporter to follow, and what it is to be made of comes along.
#[test]
fn a_generated_worlds_next_is_made_not_looked_for() {
    use fio_app::procedural::{create_map, Params, Rules};
    let dir = project("generated");
    let p = Params { wall_tex: "only.png".into(), floor_tex: "only.png".into(), ..Default::default() };
    let map = create_map(&p, 7, Rules::Fixed, |_| true);
    let mut m = map.as_object().unwrap().clone();
    // The way out alone still names the texture.
    m.insert("brushes", Value::Array(Vec::new()));
    let way_out = |m: &Map| {
        let things = m.get("things").unwrap().as_array().unwrap().iter();
        things.filter_map(|t| t.get("properties")).find(|p| p.get("generate_level").is_some_and(Value::truthy)).map(fio_json::dumps_compact)
    };
    assert!(way_out(&m).unwrap().contains("only.png"));
    std::fs::write(dir.join("maps/world.json"), fio_json::dumps_compact(&Value::Object(m.clone()))).unwrap();
    let done = pack(&dir, &Progress::default()).unwrap();
    // (This project has none of Fio's own sprites.)
    let odd: Vec<_> = done.warnings.iter().filter(|w| !w.contains("assets/sprites/")).collect();
    assert_eq!((done.maps, odd.len()), (1, 0), "{odd:?}");
    let s = PackageSession::open(&dir.join("world.fiopak")).unwrap();
    assert_eq!(way_out(&s.load_map(&s.start_map).unwrap().0), way_out(&m));
    assert!(s.names.contains("assets/textures/only.png"));
    std::fs::remove_dir_all(dir).unwrap();
}

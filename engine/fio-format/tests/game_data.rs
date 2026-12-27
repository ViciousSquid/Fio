//! The data files a game's own code reads: the same from its project and
//! from its `.fiopak`, and nothing but those.

use std::path::{Path, PathBuf};

use fio_format::game_data::{GameData, MAX_FILES, MAX_FILE_BYTES};
use fio_format::package_export::{export, Exported, Hooks, Progress};
use fio_format::package_session::PackageSession;
use fio_format::sha256::sha256_hex;
use fio_format::zip::{ZipWriter, DEFLATED};
use fio_game::Files;
use fio_json::Map;

const MAP: &str = r#"{"version": 5, "brushes": [], "things": []}"#;
const CODE: &[u8] = b"\0asm\x01\0\0\0 the game";

fn project(tag: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-data-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (name, data) in [("maps/world.json", MAP.as_bytes()), ("game/game.wasm", CODE)].iter().chain(files) {
        let full = dir.join(name);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, data).unwrap();
    }
    dir
}

fn pack(root: &Path) -> Result<Exported, String> {
    let hooks = Hooks { own_maps: &[], font_file: &|_| String::new() };
    export(root, &root.join("world.fiopak"), &Map::new(), &root.join("maps/world.json"), &hooks, &Progress::default())
}

fn refused(root: &Path) -> String {
    GameData::of_project(root).err().expect("it was taken")
}

#[test]
fn a_package_answers_as_its_project_does() {
    let long: Vec<u8> = (0..200_000u32).flat_map(|i| i.to_le_bytes()).collect();
    let dir = project(
        "round",
        &[
            ("game/data/npcs.json", b"[1, 2]"),
            ("game/data/places/north.txt", "Größe".as_bytes()),
            ("game/data/places/Zed.txt", b""),
            ("game/data/long.bin", &long),
            // Left as it is, though the same in assets/ would be read into.
            ("game/data/own.mtl", b"map_Kd C:\\somewhere\\a.png\n"),
            ("game/data/.notes", b"private"),
            ("game/data/.git/config", b"private"),
            ("game/data/Thumbs.db", b"private"),
            ("game/notes.txt", b"private"),
        ],
    );
    let done = pack(&dir).unwrap();
    assert_eq!((done.data, done.assets, done.warnings.len()), (5, 0, 0), "{:?}", done.warnings);
    let names = ["long.bin", "npcs.json", "own.mtl", "places/Zed.txt", "places/north.txt"];
    let session = PackageSession::open(&dir.join("world.fiopak")).unwrap();
    let packed: Vec<_> = session.names.iter().filter(|n| n.starts_with("game/")).cloned().collect();
    assert_eq!(packed, [&["game/data/long.bin", "game/data/npcs.json", "game/data/own.mtl", "game/data/places/Zed.txt", "game/data/places/north.txt"][..], &["game/game.wasm"]].concat());
    let (here, there) = (GameData::of_project(&dir).unwrap(), GameData::of_package(&session.path).unwrap());
    for files in [&here, &there] {
        assert_eq!(files.names(), names);
        for name in names {
            let data = std::fs::read(dir.join("game/data").join(name)).unwrap();
            assert_eq!(files.read(name).as_deref(), Some(&data[..]), "{name}");
            assert_eq!(files.size(name), Some(data.len() as u64));
        }
        for no in ["", "Npcs.json", "NPCS.JSON", "places", "places/", "places\\north.txt", "./npcs.json", "../game.wasm", "places/../npcs.json", ".notes", "/etc/hosts", "game/data/npcs.json"] {
            assert!(files.read(no).is_none() && files.size(no).is_none(), "{no:?}");
        }
    }
    // Without code, nothing of it goes along.
    std::fs::remove_file(dir.join("game/game.wasm")).unwrap();
    assert_eq!(pack(&dir).unwrap().data, 0);
    assert!(!PackageSession::open(&session.path).unwrap().names.iter().any(|n| n.starts_with("game/")));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn no_data_folder_is_no_files() {
    let dir = project("none", &[]);
    pack(&dir).unwrap();
    for files in [GameData::of_project(&dir).unwrap(), GameData::of_package(&dir.join("world.fiopak")).unwrap()] {
        assert!(files.names().is_empty() && files.read("a").is_none());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Only a game that has the file is told what Fio says in it.
#[test]
fn fio_fills_a_file_that_the_game_has_for_it() {
    let dir = project("said", &[("game/data/maps.txt", b"")]);
    let mut files = GameData::of_project(&dir).unwrap();
    files.say("maps.txt", || "hall\n".into());
    files.say("other.txt", || panic!("nobody asked"));
    assert_eq!(files.names(), ["maps.txt"]);
    assert_eq!((files.size("maps.txt"), files.read("maps.txt").as_deref()), (Some(5), Some(&b"hall\n"[..])));
    assert!(files.read("other.txt").is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_that_goes_or_changes_reads_as_missing() {
    let dir = project("gone", &[("game/data/a.txt", b"a"), ("game/data/b.txt", b"b"), ("game/data/c.txt", b"c")]);
    let files = GameData::of_project(&dir).unwrap();
    std::fs::remove_file(dir.join("game/data/a.txt")).unwrap();
    std::fs::write(dir.join("game/data/b.txt"), "another").unwrap();
    std::fs::write(dir.join("game/data/d.txt"), "new").unwrap();
    assert_eq!(files.names(), ["a.txt", "b.txt", "c.txt"]);
    assert_eq!(["a.txt", "b.txt", "c.txt", "d.txt"].map(|n| files.read(n).is_some()), [false, false, true, false]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_is_too_much_is_refused_plainly() {
    let dir = project("much", &[("game/data/big", b"")]);
    let big = dir.join("game/data/big");
    std::fs::File::create(&big).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
    assert!(refused(&dir).contains("game/data/big is too large"));
    assert!(pack(&dir).unwrap_err().contains("too large"));
    std::fs::remove_file(big).unwrap();
    for i in 0..=MAX_FILES {
        std::fs::write(dir.join(format!("game/data/{i}")), "").unwrap();
    }
    assert!(refused(&dir).contains("more than 10000 files"));
    std::fs::remove_file(dir.join("game/data/0")).unwrap();
    assert_eq!(GameData::of_project(&dir).unwrap().names().len(), MAX_FILES);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn names_that_other_systems_cannot_have() {
    let dir = project("names", &[("game/data/a.txt", b""), ("game/data/what?.txt", b""), ("game/data/nul", b"")]);
    let files = GameData::of_project(&dir).unwrap();
    assert_eq!(files.names(), ["a.txt"]);
    assert_eq!(files.warnings.len(), 2, "{:?}", files.warnings);
    assert_eq!(pack(&dir).unwrap().warnings.len(), 2, "told at export");
    std::fs::write(dir.join("game/data/A.TXT"), "").unwrap();
    assert!(refused(&dir).contains("capital letters"));
    assert!(pack(&dir).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    use std::os::unix::fs::symlink;
    let secret = project("secret", &[("a/key", b"secret")]);
    let dir = project("links", &[("game/data/in/a.txt", b"mine"), ("game/data/b.txt", b"mine")]);
    let data = dir.join("game/data");
    symlink(secret.join("a/key"), data.join("file")).unwrap();
    symlink(secret.join("a"), data.join("folder")).unwrap();
    symlink(data.join("b.txt"), data.join("own")).unwrap();
    let files = GameData::of_project(&dir).unwrap();
    assert_eq!(files.names(), ["b.txt", "in/a.txt"]);
    assert_eq!(files.warnings.len(), 3, "{:?}", files.warnings);
    // Links put there after the list was made.
    std::fs::remove_dir_all(data.join("in")).unwrap();
    std::fs::write(secret.join("a/a.txt"), "secr").unwrap();
    symlink(secret.join("a"), data.join("in")).unwrap();
    std::fs::remove_file(data.join("b.txt")).unwrap();
    symlink(secret.join("a/a.txt"), data.join("b.txt")).unwrap();
    assert!(files.read("in/a.txt").is_none() && files.read("b.txt").is_none());
    // The folder itself, and the one it is in.
    std::fs::remove_dir_all(&data).unwrap();
    symlink(secret.join("a"), &data).unwrap();
    let files = GameData::of_project(&dir).unwrap();
    assert!(files.names().is_empty() && files.warnings.len() == 1);
    std::fs::create_dir_all(secret.join("game/data")).unwrap();
    std::fs::write(secret.join("game/data/x"), "secret").unwrap();
    std::fs::remove_dir_all(dir.join("game")).unwrap();
    symlink(secret.join("game"), dir.join("game")).unwrap();
    assert!(GameData::of_project(&dir).unwrap().names().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(secret).unwrap();
}

#[test]
fn a_package_made_to_mislead_is_refused() {
    let dir = project("bad", &[]);
    let file = dir.join("made.fiopak");
    let meta = format!(r#"{{"fiopak_version": 5, "game_code": {{"path": "game/game.wasm", "sha256": "{}", "api": 1}}}}"#, sha256_hex(CODE));
    let open = |members: &[(&str, &[u8])]| {
        let mut z = ZipWriter::new(Vec::new());
        z.comment = b"fiopak 5".to_vec();
        for (n, d) in [("metadata.json", meta.as_bytes()), ("maps/world.json", MAP.as_bytes()), ("game/game.wasm", CODE)].iter().chain(members) {
            z.add(n, d, DEFLATED).unwrap();
        }
        std::fs::write(&file, z.finish().unwrap()).unwrap();
        PackageSession::open(&file)
    };
    let big = vec![0u8; MAX_FILE_BYTES as usize + 1];
    for (members, why) in [
        (vec![("game/data/a", &b"1"[..]), ("game/data/a", b"2")], "more than once"),
        (vec![("game/data/a", b"1"), ("game/data/A", b"2")], "capital letters"),
        (vec![("game/data/big", &big[..])], "too large"),
        (vec![("game/data/con", b"")], "Windows"),
        (vec![("game/data/../../a", b"")], ""),
    ] {
        let said = open(&members).unwrap_err();
        assert!(said.contains(why), "{why}: {said}");
    }
    // Dot-files are not the game's here either.
    open(&[("game/data/.a", b""), ("game/data/b", b"")]).unwrap();
    assert_eq!(GameData::of_package(&file).unwrap().names(), ["b"]);
    std::fs::remove_dir_all(dir).unwrap();
}

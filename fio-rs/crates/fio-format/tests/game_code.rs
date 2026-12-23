//! A game's own code in a `.fiopak`: exported with its hash, read back
//! checked, and refused when it is not what was packed.

use std::path::{Path, PathBuf};

use fio_format::asset_archive::CODE_VERSION;
use fio_format::game_code::{of_project, MAX_CODE_BYTES};
use fio_format::package_export::{export, Exported, Hooks, Progress};
use fio_format::package_session::PackageSession;
use fio_format::sha256::sha256_hex;
use fio_format::zip::{ZipArchive, ZipWriter, DEFLATED, STORED};
use fio_json::{Map, Value};

const MAP: &str = r#"{"version": 5, "brushes": [], "things": []}"#;
const CODE: &[u8] = b"\0asm\x01\0\0\0 the game";
const AT: &str = "game/game.wasm";

fn project(tag: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-code-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (name, data) in [("maps/world.json", MAP.as_bytes())].iter().chain(files) {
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

fn manifest(file: &Path) -> Value {
    PackageSession::open(file).unwrap().load_json("metadata.json").unwrap()
}

#[test]
fn code_goes_in_and_comes_out() {
    let dir = project("round", &[(AT, CODE), ("game/helper.exe", b"MZ"), ("game/run.sh", b"#!"), ("game/other.wasm", CODE)]);
    assert!(pack(&dir).unwrap().code);
    let file = dir.join("world.fiopak");
    let s = PackageSession::open(&file).unwrap();
    let code = s.code.as_ref().unwrap();
    assert_eq!((&code.bytes[..], code.api, s.version), (CODE, i64::from(fio_game::API_VERSION), CODE_VERSION));
    // That one file and no other.
    assert_eq!(s.names.iter().map(String::as_str).collect::<Vec<_>>(), [AT, "maps/world.json", "metadata.json"]);
    let said = format!(r#"{{"path": "{AT}", "sha256": "{}", "api": 1}}"#, sha256_hex(CODE));
    assert_eq!(manifest(&file).get("game_code"), Some(&fio_json::parse(&said).unwrap()));
    let zip = ZipArchive::from_bytes(std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(zip.comment, b"fiopak 5");

    // Without it, a package is as it always was.
    std::fs::remove_file(dir.join(AT)).unwrap();
    assert!(!pack(&dir).unwrap().code);
    let s = PackageSession::open(&file).unwrap();
    assert_eq!((s.version, &s.code, s.names.contains(AT)), (4, &None, false));
    assert_eq!(manifest(&file).get("game_code"), None);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_cannot_be_code_is_not_packed() {
    let dir = project("unfit", &[(AT, b"#!/bin/sh")]);
    assert!(pack(&dir).unwrap_err().contains("not a WebAssembly module"));
    let big = std::fs::File::create(dir.join(AT)).unwrap();
    big.set_len(MAX_CODE_BYTES + 1).unwrap();
    assert!(pack(&dir).unwrap_err().contains("too large"));
    assert!(!dir.join("world.fiopak").exists());
    #[cfg(unix)]
    {
        let elsewhere = project("elsewhere", &[(AT, CODE)]);
        std::fs::remove_file(dir.join(AT)).unwrap();
        std::os::unix::fs::symlink(elsewhere.join(AT), dir.join(AT)).unwrap();
        assert!(of_project(&dir).unwrap_err().contains("outside the project"));
        std::fs::remove_dir_all(elsewhere).unwrap();
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn code_that_is_not_what_was_packed_is_refused() {
    let dir = project("tampered", &[]);
    let file = dir.join("made.fiopak");
    let open = |code: &str, members: &[(&str, &[u8])]| {
        let meta = format!(r#"{{"fiopak_version": 5{code}}}"#);
        let mut z = ZipWriter::new(Vec::new());
        z.comment = b"fiopak 5".to_vec();
        for (n, d) in [("metadata.json", meta.as_bytes()), ("maps/world.json", MAP.as_bytes())].iter().chain(members) {
            z.add(n, d, if d.len() > 4096 { DEFLATED } else { STORED }).unwrap();
        }
        std::fs::write(&file, z.finish().unwrap()).unwrap();
        PackageSession::open(&file)
    };
    let says = |path: &str, sum: &str| format!(r#", "game_code": {{"path": "{path}", "sha256": "{sum}", "api": 1}}"#);
    let sum = sha256_hex(CODE);
    assert!(open(&says(AT, &sum), &[(AT, CODE)]).unwrap().code.is_some());

    let mut other = CODE.to_vec();
    *other.last_mut().unwrap() ^= 1;
    let big = [b"\0asm", &vec![0u8; MAX_CODE_BYTES as usize][..]].concat();
    for (manifest, members, why) in [
        (says(AT, &sum), vec![(AT, &other[..])], "changed after it was made"),
        (says(AT, &sum), vec![], "missing"),
        (says(AT, &sum), vec![(AT, CODE), (AT, CODE)], "more than once"),
        (says(AT, &sum), vec![(AT, CODE), ("Game/GAME.wasm", CODE)], "more than once"),
        (says(AT, &sha256_hex(&big)), vec![(AT, &big[..])], "too large"),
        (says("assets/game.wasm", &sum), vec![("assets/game.wasm", CODE)], "can only be at"),
        (says("../game/game.wasm", &sum), vec![("../game/game.wasm", CODE)], ""),
        (says(AT, &sha256_hex(b"MZ")), vec![(AT, b"MZ")], "not a WebAssembly"),
        (r#", "game_code": true"#.into(), vec![(AT, CODE)], ""),
        (format!(r#", "game_code": {{"path": "{AT}"}}"#), vec![(AT, CODE)], "does not say"),
    ] {
        let said = open(&manifest, &members).unwrap_err();
        assert!(said.contains(why), "{manifest}: {said}");
    }
    // A file there that the manifest does not name is no code; the world is
    // still good. One of a Fio to come opens too.
    assert_eq!(open("", &[(AT, CODE)]).unwrap().code, None);
    assert_eq!(open(&says(AT, &sum).replace("\"api\": 1", "\"api\": 99"), &[(AT, CODE)]).unwrap().code.unwrap().api, 99);
    // Plugins stay out, code or not.
    assert!(open(&says(AT, &sum), &[(AT, CODE), ("plugins/x.py", b"")]).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

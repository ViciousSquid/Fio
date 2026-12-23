//! Packages damaged at random or made to do harm: refused, or read as far as
//! they go, in little time and memory.

use fio_format::game_data::GameData;
use fio_format::package_session::PackageSession;
use fio_format::zip::{self, DEFLATED, STORED};
use fio_game::Files;
use std::time::Instant;

fn dice(mut seed: u64) -> impl FnMut(usize) -> usize {
    move |n| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    }
}

/// The most memory this program has held, in MB (Linux; 0 elsewhere).
fn peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:"));
    line.and_then(|l| l.trim().trim_end_matches("kB").trim().parse::<usize>().ok()).unwrap_or(0) / 1024
}

fn package() -> Vec<u8> {
    let map = br#"{"version":5,"brushes":[{"id":"b","pos":[0,0,0],"size":[64,64,64]}],"things":[{"type":"playerstart","pos":[0,40,0],"properties":{"id":"s"}}],"terrain":{"enabled":true}}"#;
    let nav = br#"{"meshes":[]}"#;
    let text = "a line of a table\n".repeat(200);
    let list: [(&str, &[u8], u16); 8] = [
        ("metadata.json", br#"{"title":"T","fiopak_version":5,"map_path":"maps/a.json","start_map":"maps/a.json"}"#, DEFLATED),
        ("maps/a.json", map, DEFLATED),
        ("navigation/a.json", nav, DEFLATED),
        ("game/data/table.txt", text.as_bytes(), DEFLATED),
        ("game/data/b/\u{e9}.txt", b"abc", STORED),
        ("assets/textures/a.png", &[7; 300], STORED),
        ("cutscenes/c.json", b"{}", DEFLATED),
        ("game/data/empty", b"", STORED),
    ];
    zip::build(&list).unwrap()
}

/// All that a player or the browser would read of it; whether it opened.
fn use_it(file: &std::path::Path) -> bool {
    let opened = PackageSession::open(file);
    if let Ok(s) = &opened {
        for name in &s.names {
            let _ = s.read(name);
            let _ = s.load_map(name);
        }
        let _ = PackageSession::verify(file);
    }
    if let Ok(data) = GameData::of_package(file) {
        for name in data.names() {
            if let Some(read) = data.read(name) {
                assert!(read.len() as u64 <= data.size(name).unwrap(), "no more than it was listed with");
            }
        }
    }
    opened.is_ok()
}

#[test]
fn damaged_packages_do_no_harm() {
    let file = std::env::temp_dir().join(format!("fio-hostile-{}.fiopak", std::process::id()));
    let whole = package();
    std::fs::write(&file, &whole).unwrap();
    assert!(use_it(&file), "{:?}", PackageSession::open(&file).err());
    let had = peak();
    let mut any = dice(0x9E37_79B9_7F4A_7C15);
    // Where the lists of the archive are: the likeliest place to mislead.
    let marks: Vec<usize> = (0..whole.len() - 4).filter(|&i| whole[i..].starts_with(b"PK")).collect();
    let began = Instant::now();
    let (mut n, mut opened) = (0, 0);
    while began.elapsed().as_secs() < 20 && n < 100_000 {
        n += 1;
        let mut b = whole.clone();
        for _ in 0..1 + any(4) {
            let at = if any(3) > 0 { marks[any(marks.len())] + any(46) } else { any(b.len()) }.min(b.len() - 1);
            match any(4) {
                // A number of four bytes.
                0 if at + 4 <= b.len() => b[at..at + 4].copy_from_slice(&[0xFFFF_FFFFu32, 0x7FFF_FFFF, 0x0800_0000, 1 << 24, 0][any(5)].to_le_bytes()),
                _ => b[at] = [0, 1, 8, 12, 14, 0x7F, 0x80, 0xFF, any(256) as u8][any(9)],
            }
        }
        if any(10) == 0 {
            b.truncate(any(b.len()));
        }
        std::fs::write(&file, &b).unwrap();
        let one = Instant::now();
        opened += usize::from(use_it(&file));
        assert!(one.elapsed().as_secs() < 5, "{:?}", one.elapsed());
    }
    println!("{n} packages, {opened} opened, {} MB", peak());
    assert!(peak() < had + 600, "{} MB, from {had}", peak());
    let _ = std::fs::remove_file(file);
}

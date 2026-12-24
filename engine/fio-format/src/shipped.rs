//! The assets every Fio is shipped with (Rust only). A game package leaves
//! them out: whoever plays it has them. One changed since is no longer
//! Fio's, and goes in.
//!
//! `shipped.txt` lists them, a checksum and a path a line: the loose files
//! under `assets/` and what the `assets/*.fiopak` hold, but for themes
//! (`assets/theme_*.fiopak`), which may be taken away. After adding or
//! changing an asset, `FIO_WRITE_SHIPPED=1 cargo test -p fio-format --test
//! shipped` writes it again; the same test fails until then.

use std::collections::HashMap;
use std::sync::OnceLock;

static LIST: &str = include_str!("../shipped.txt");

/// Every shipped asset's checksum, by its path (`assets/...`).
pub fn all() -> &'static HashMap<&'static str, u32> {
    static ALL: OnceLock<HashMap<&'static str, u32>> = OnceLock::new();
    ALL.get_or_init(|| {
        let line = |l: &'static str| Some((l.get(9..)?, u32::from_str_radix(l.get(..8)?, 16).ok()?));
        LIST.lines().filter_map(line).collect()
    })
}

/// The checksum of an asset's bytes. A text file's line ends do not count:
/// a Windows checkout has other ones.
pub fn checksum(name: &str, data: &[u8]) -> u32 {
    let text = [".obj", ".mtl", ".json", ".gltf", ".svg", ".md", ".txt"].contains(&crate::asset_archive::suffix(name).as_str());
    if !text || !data.contains(&b'\r') {
        return crate::crc32::crc32(data);
    }
    let mut plain = Vec::with_capacity(data.len());
    for (i, &b) in data.iter().enumerate() {
        if b != b'\r' || data.get(i + 1) != Some(&b'\n') {
            plain.push(b);
        }
    }
    crate::crc32::crc32(&plain)
}

/// Whether `data` is what every Fio has as `name`.
pub fn is(name: &str, data: &[u8]) -> bool {
    all().get(name).is_some_and(|c| *c == checksum(name, data))
}

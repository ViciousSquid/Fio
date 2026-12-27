//! The data files a game's own code may read (Rust only): what lies under
//! `game/data/` in its project's folder or in its `.fiopak`, listed once and
//! read by name, the same from either.
//!
//! A file is looked up in the list and nowhere else. Links are not followed.
//! What a system or an archiver puts beside a person's files, and any file
//! whose name begins with a dot, is not one of the game's. A name that would
//! not do on Windows, macOS and Linux alike is left out, and told. Only a
//! game with code of its own has data.

use crate::asset_archive::{casefold, junk_member, symlink};
use crate::zip::{ZipArchive, ZipEntry, DEFLATED, STORED};
use fio_game::{Files, DATA_PATH};
use std::collections::HashMap;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// The most one file can be, and the most files there can be: what the
/// sandbox lets the code see.
pub const MAX_FILE_BYTES: u64 = fio_game::limits::DATA_FILE_BYTES as u64;
pub const MAX_FILES: usize = fio_game::limits::DATA_FILES;
/// The longest name, in bytes: what is before it has to fit as well.
const MAX_NAME_BYTES: usize = 200;

/// Where a listed file is read, and as it was then.
enum Place {
    Disk(Option<SystemTime>),
    /// It is no file: Fio says it.
    Said(Arc<[u8]>),
    Member(Box<ZipEntry>),
}

struct Listed {
    size: u64,
    place: Place,
}

enum Home {
    Nowhere,
    /// The project's folder.
    Project(PathBuf),
    Package(Box<Mutex<ZipArchive<BufReader<std::fs::File>>>>),
}

/// A game's data files.
pub struct GameData {
    names: Vec<String>,
    listed: Vec<Listed>,
    home: Home,
    /// What was left out, and why.
    pub warnings: Vec<String>,
}

/// A name for a message: it may be a stranger's.
fn shown(name: &str) -> String {
    let mut out: String = name.chars().take(80).flat_map(|c| c.escape_debug()).collect();
    if name.chars().nth(80).is_some() {
        out.push_str("...");
    }
    format!("{DATA_PATH}{out}")
}

/// Not the game's, whatever its folder: a dot-file, or a desktop's own.
fn not_the_games(name: &str) -> bool {
    name.split('/').any(|p| (p.starts_with('.') && p != "." && p != "..") || junk_member(p))
}

/// Why `name` (under [`DATA_PATH`], with `/`) cannot be a file's on each of
/// the systems Fio runs on.
fn unfit(name: &str) -> Option<&'static str> {
    if name.len() > MAX_NAME_BYTES {
        return Some("its name is too long");
    }
    // (macOS may keep an accent as a letter of its own.)
    if !unicode_normalization::is_nfc(name) {
        return Some("an accent in its name is not written as other systems write it");
    }
    for part in name.split('/') {
        if matches!(part, "" | "." | "..") {
            return Some("its name is not a path");
        }
        if part.chars().any(|c| c.is_control() || r#"\:*?"<>|"#.contains(c)) {
            return Some("its name has a character that not every system allows");
        }
        if part.ends_with(['.', ' ']) || part.starts_with(' ') {
            return Some("its name begins or ends with a blank, or ends with a dot");
        }
        let stem = part.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
        // (Its raised digits are digits to Windows.)
        let numbered = ["com", "lpt"].iter().any(|d| stem.strip_prefix(d).is_some_and(|n| "0123456789\u{b9}\u{b2}\u{b3}".chars().any(|c| n.strip_prefix(c) == Some(""))));
        if matches!(stem.as_str(), "con" | "prn" | "aux" | "nul" | "conin$" | "conout$") || numbered {
            return Some("Windows has another use for its name");
        }
    }
    None
}

/// The rules for the list as a whole, and the list in order.
fn in_order(mut found: Vec<(String, Listed)>) -> Result<(Vec<String>, Vec<Listed>), String> {
    if found.len() > MAX_FILES {
        return Err(too_many());
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let mut seen: HashMap<String, &str> = HashMap::new();
    for (name, l) in &found {
        if l.size > MAX_FILE_BYTES {
            let mb = l.size as f64 / f64::from(1 << 20);
            return Err(format!("{} is too large: {mb:.1} MB; {} MB is the most a game's data file can be", shown(name), MAX_FILE_BYTES >> 20));
        }
        if let Some(other) = seen.insert(casefold(name), name) {
            return Err(if other == name {
                format!("{} is there more than once", shown(name))
            } else {
                format!("{} and {} differ only in capital letters, which not every system can tell apart", shown(other), shown(name))
            });
        }
    }
    Ok(found.into_iter().unzip())
}

fn too_many() -> String {
    format!("There are more than {MAX_FILES} files in {DATA_PATH}: that is the most a game can have")
}

#[derive(Default)]
struct Walk {
    found: Vec<(String, Listed)>,
    warnings: Vec<String>,
}

impl Walk {
    fn left_out(&mut self, name: &str, why: &str) {
        self.warnings.push(format!("{} is left out: {why}", shown(name)));
    }

    fn folder(&mut self, dir: &Path, before: &str) -> Result<(), String> {
        let read = match std::fs::read_dir(dir) {
            Ok(read) => read,
            Err(e) => {
                self.left_out(before, &e.to_string());
                return Ok(());
            }
        };
        for e in read.flatten() {
            let Ok(part) = e.file_name().into_string() else {
                self.left_out(&format!("{before}{}", e.file_name().to_string_lossy()), "its name is not text");
                continue;
            };
            if not_the_games(&part) {
                continue;
            }
            let name = format!("{before}{part}");
            // (Of the entry itself: a link, or a Windows junction, is one.)
            let m = match e.metadata() {
                Ok(m) => m,
                Err(why) => {
                    self.left_out(&name, &why.to_string());
                    continue;
                }
            };
            if m.is_symlink() {
                self.left_out(&name, "it is a link");
            } else if let Some(why) = unfit(&name) {
                self.left_out(&name, why);
            } else if m.is_dir() {
                self.folder(&e.path(), &format!("{name}/"))?;
            } else if !m.is_file() {
                self.left_out(&name, "it is not an ordinary file");
            } else if self.found.len() == MAX_FILES {
                return Err(too_many());
            } else {
                self.found.push((name, Listed { size: m.len(), place: Place::Disk(m.modified().ok()) }));
            }
        }
        Ok(())
    }
}

/// Whether `path` is itself a folder, not a link to one.
fn own_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// The file `name` of the project at `project`, if it is as it was listed;
/// a link on the way to it is not followed either.
fn read_disk(project: &Path, name: &str, size: u64, modified: Option<SystemTime>) -> Option<Vec<u8>> {
    let file = project.join(DATA_PATH).join(name);
    let real = project.canonicalize().ok()?.join(DATA_PATH).join(name);
    if !std::fs::symlink_metadata(&file).ok()?.is_file() || file.canonicalize().ok()? != real {
        return None;
    }
    let open = std::fs::File::open(&real).ok()?;
    let same = |m: std::fs::Metadata| m.is_file() && m.len() == size && m.modified().ok() == modified;
    if !same(open.metadata().ok()?) {
        return None;
    }
    let mut data = Vec::with_capacity(size as usize);
    open.take(size + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 == size).then_some(data)
}

impl GameData {
    pub fn none() -> GameData {
        GameData { names: Vec::new(), listed: Vec::new(), home: Home::Nowhere, warnings: Vec::new() }
    }

    /// The files of the project at `project`, as they are now.
    pub fn of_project(project: &Path) -> Result<GameData, String> {
        let dir = project.join(DATA_PATH);
        if !dir.is_dir() {
            return Ok(GameData::none());
        }
        let mut walk = Walk::default();
        if own_folder(&project.join("game")) && own_folder(&project.join(DATA_PATH.trim_end_matches('/'))) {
            walk.folder(&dir, "")?;
        } else {
            walk.left_out("", "it is a link");
        }
        walk.warnings.sort();
        let (names, listed) = in_order(walk.found)?;
        Ok(GameData { names, listed, home: Home::Project(project.into()), warnings: walk.warnings })
    }

    /// The files of the package at `path`.
    pub fn of_package(path: &Path) -> Result<GameData, String> {
        let zip = crate::package_session::archive(path)?;
        let (names, listed) = members(&zip)?;
        Ok(GameData { names, listed, home: Home::Package(Box::new(Mutex::new(zip))), warnings: Vec::new() })
    }

    /// One more that is no file, but what Fio says; a game's own file of the
    /// name comes before it.
    pub fn add(&mut self, name: &str, text: String) {
        if let Err(i) = self.names.binary_search_by(|n| n.as_str().cmp(name)) {
            self.names.insert(i, name.into());
            self.listed.insert(i, Listed { size: text.len() as u64, place: Place::Said(text.into_bytes().into()) });
        }
    }

    fn at(&self, name: &str) -> Option<&Listed> {
        let i = self.names.binary_search_by(|n| n.as_str().cmp(name)).ok()?;
        self.listed.get(i)
    }

    /// The size a file was listed with.
    pub fn size(&self, name: &str) -> Option<u64> {
        self.at(name).map(|l| l.size)
    }
}

impl Files for GameData {
    fn names(&self) -> &[String] {
        &self.names
    }

    fn read(&self, name: &str) -> Option<Arc<[u8]>> {
        let l = self.at(name)?;
        if let Place::Said(text) = &l.place {
            return Some(text.clone());
        }
        let data = match (&self.home, &l.place) {
            (Home::Project(dir), Place::Disk(modified)) => read_disk(dir, name, l.size, *modified)?,
            (Home::Package(zip), Place::Member(entry)) => {
                // (Inflated with the archive let go.)
                let raw = zip.lock().unwrap_or_else(|e| e.into_inner()).read_raw(entry).ok()?;
                raw.finish().ok()?
            }
            _ => return None,
        };
        Some(data.into())
    }
}

/// The data files of a package, checked: the error says why it is not to be
/// played.
fn members<R: std::io::Read + std::io::Seek>(zip: &ZipArchive<R>) -> Result<(Vec<String>, Vec<Listed>), String> {
    let mut found = Vec::new();
    for e in zip.entries() {
        let Some(name) = e.name.strip_prefix(DATA_PATH).filter(|n| !n.is_empty() && !n.ends_with('/') && !not_the_games(n)) else { continue };
        let refused = if symlink(e) {
            Some("it is a link")
        } else if e.method != STORED && e.method != DEFLATED {
            Some("it is compressed in a way that Fio does not use")
        } else if e.compressed_size > e.file_size + e.file_size / 100 + 100 {
            // (All of it would be read, for no more than that.)
            Some("it is not as large as it says")
        } else {
            unfit(name)
        };
        if let Some(why) = refused {
            return Err(format!("{} cannot be in a package: {why}", shown(name)));
        }
        found.push((name.to_string(), Listed { size: e.file_size, place: Place::Member(Box::new(e.clone())) }));
    }
    in_order(found)
}

pub(crate) fn check<R: std::io::Read + std::io::Seek>(zip: &ZipArchive<R>) -> Result<(), String> {
    members(zip).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_do_everywhere() {
        for good in ["a.txt", "npc/guard 1.json", "Gr\u{f6}\u{df}e.txt", "console.txt", "com10", "a/b/c"] {
            assert_eq!(unfit(good), None, "{good}");
        }
        let long = "x".repeat(MAX_NAME_BYTES + 1);
        for bad in ["", "../a", "a/../b", "a//b", "/a", "a\\b", "c:a", "a?", "a\n", "a.", "a ", " a", "con", "a/NUL.txt", "Com1.dat", "lpt\u{b2}", "COM\u{b9}.x", "conin$", "Gro\u{308}sse", &long] {
            assert!(unfit(bad).is_some(), "{bad:?}");
        }
        for (name, theirs) in [(".git/config", true), ("a/.DS_Store", true), ("Thumbs.db", true), ("a.b", false), ("../a", false)] {
            assert_eq!(not_the_games(name), theirs, "{name}");
        }
        assert_eq!(shown("a\x1b[2J"), "game/data/a\\u{1b}[2J");
        assert!(shown(&long).len() < 100);
    }
}

//! A game package being played, read in place and never extracted.
//!
//! Python reference: `editor/package_session.py` (`PackageSession`,
//! `load_map`, `_member`), `engine/asset_archives.py` (`read_zip_entry`).
//!
//! The package is checked when the session opens, before anything changes:
//! no plugin code, a start map, names that cannot climb out of it, and a
//! budget of entries and bytes. Its assets are served by
//! [`crate::asset_archive::set_package`]. The file is opened for each read
//! and never held, and never written.

use crate::fiopak::{self, FioPackage, MAX_ASSET_ENTRY_BYTES, MAX_DOCUMENT_BYTES, MAX_TOTAL_ASSET_BYTES};
use crate::terrain_stamp;
use crate::zip::ZipArchive;
use fio_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// `PackageSession.MAX_ENTRIES`.
pub const MAX_ENTRIES: usize = 20000;

/// `_member(path)`: `path` as a member name, or None when it is absolute or
/// climbs out.
pub fn member_name(path: &str) -> Option<String> {
    let raw = path.replace('\\', "/");
    let raw = crate::pycompat::py_strip(&raw);
    let mut parts = raw.split('/');
    if raw.is_empty() || raw.starts_with('/') || parts.clone().next().is_some_and(|p| p.contains(':')) || parts.any(|p| p == "..") {
        return None;
    }
    let name = crate::pycompat::normpath(raw);
    (name != "." && !name.is_empty()).then_some(name)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PackageSession {
    pub path: PathBuf,
    pub title: String,
    /// Who made it, or empty.
    pub author: String,
    pub start_map: String,
    /// Its `.fiopak` version, 4 or later.
    pub version: i64,
    pub names: BTreeSet<String>,
    /// Its assets, which come before this Fio's (`asset_archive::is_own`),
    /// case-folded.
    pub own: std::collections::HashSet<String>,
    /// Assets of Fio's own its worlds use, with their checksums: it has none
    /// of them ([`crate::shipped`]).
    pub shipped: Vec<(String, u32)>,
    /// The game's own code, checked ([`crate::game_code`]).
    pub code: Option<crate::game_code::GameCode>,
    /// Plugins the package says it needs.
    pub required_plugins: Vec<String>,
}

impl PackageSession {
    /// Check the package at `path` and open it; the error says what is
    /// wrong with it.
    pub fn open(path: &Path) -> Result<PackageSession, String> {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let package = FioPackage::open(&path).map_err(|e| e.to_string())?;
        let start_map = package.start_map_path().map_err(|e| e.to_string())?;
        let list = package.metadata().get(crate::asset_archive::SHIPPED_KEY).and_then(Value::as_object);
        let shipped = list.into_iter().flat_map(|m| m.iter()).filter_map(|(n, sum)| Some((n.to_string(), u32::try_from(sum.as_i64()?).ok()?))).collect();
        let (title, required_plugins) = (package.title(), package.required_plugins());
        let author = package.metadata().get("author").and_then(Value::as_str).unwrap_or_default().to_string();
        let mut zip = archive(&path)?;
        if zip.entries().len() > MAX_ENTRIES {
            return Err(format!("Package has too many files ({})", zip.entries().len()));
        }
        let mut total = 0u64;
        for e in zip.entries() {
            if !e.name.ends_with('/') && member_name(&e.name).as_deref() != Some(e.name.as_str()) {
                return Err(format!("Unsafe path in package: {}", e.name));
            }
            if e.file_size > MAX_ASSET_ENTRY_BYTES {
                return Err(format!("Package file too large: {}", e.name));
            }
            total = total.saturating_add(e.file_size);
            if total > MAX_TOTAL_ASSET_BYTES {
                return Err("Package expands past the size limit".into());
            }
        }
        let names: BTreeSet<String> = zip.names().filter(|n| !n.ends_with('/')).map(String::from).collect();
        if !names.contains(&start_map) {
            return Err(format!("Start map '{start_map}' missing from package"));
        }
        let version = crate::asset_archive::readable(&mut zip)?;
        let code = crate::game_code::of_package(&mut zip, package.metadata())?;
        if code.is_some() {
            crate::game_data::check(&zip)?;
        }
        let own = crate::asset_archive::own_assets(&path).unwrap_or_default();
        Ok(PackageSession { code, shipped, version, own, path, title, author, start_map, names, required_plugins })
    }

    /// Read all of it as a player would: it opens, every map in it parses
    /// and every file inflates to what was put in (Rust only; the exporter
    /// does it before a package takes the place of an older one).
    pub fn verify(path: &Path) -> Result<(), String> {
        let session = PackageSession::open(path)?;
        let mut zip = archive(path)?;
        for e in zip.entries().to_vec() {
            zip.read_entry(&e).map_err(|err| format!("{}: {err}", e.name))?;
        }
        for map in session.names.iter().filter(|n| n.starts_with("maps/") && n.ends_with(".json")) {
            session.load_map(map).map_err(|err| format!("{map}: {err}"))?;
        }
        Ok(())
    }

    /// Which of Fio's own files its worlds use that are not here as they were
    /// there, each as `(path, whether this Fio was ever shipped with it)`.
    /// `read` gives the bytes of one of this Fio's.
    pub fn unlike(&self, mut read: impl FnMut(&str) -> Option<Vec<u8>>) -> Vec<(String, bool)> {
        let odd = self.shipped.iter().filter(|(n, sum)| read(n).is_none_or(|data| crate::shipped::checksum(n, &data) != *sum));
        odd.map(|(n, sum)| (n.clone(), crate::shipped::all().get(n.as_str()) == Some(sum))).collect()
    }

    /// `member(relative_path)`: the member it names, if there is one.
    pub fn member(&self, relative: &str) -> Option<String> {
        let name = member_name(relative)?;
        if self.names.contains(&name) {
            return Some(name);
        }
        // As a Mac or Windows would find it (Rust only).
        let key = crate::asset_archive::casefold(&name);
        self.names.iter().find(|n| crate::asset_archive::casefold(n) == key).cloned()
    }

    /// `read(member)`.
    pub fn read(&self, member: &str) -> Result<Vec<u8>, String> {
        read_member(&self.path, member)
    }

    /// `load_json(member)`: a map or a cutscene, parsed.
    pub fn load_json(&self, member: &str) -> Result<Value, String> {
        load_json(&self.path, member)
    }

    /// `load_map(session, member)`: a packaged map with the terrain paint
    /// packaged beside it, and the message when that is missing or bad.
    pub fn load_map(&self, member: &str) -> Result<(Map, Option<String>), String> {
        let Value::Object(mut level) = self.load_json(member)? else {
            return Err(format!("Map must be a JSON object: {member}"));
        };
        let stamps = terrain_stamp::stamp_member(member);
        if self.member(&stamps).is_none() {
            let marked = level.get(terrain_stamp::TERRAIN_KEY).and_then(Value::as_object);
            let marked = marked.is_some_and(|t| t.get(terrain_stamp::MARKER_KEY).is_some_and(Value::truthy));
            let note = marked.then(|| terrain_stamp::missing_paint_message(stamps.rsplit('/').next().unwrap_or(&stamps)));
            return Ok((level, note));
        }
        let note = match self.load_json(&stamps) {
            Ok(doc) => {
                terrain_stamp::apply_stamp_delta(&mut level, &doc);
                None
            }
            Err(e) => Some(format!("{stamps} was not used: {e}")),
        };
        Ok((level, note))
    }
}

pub(crate) fn archive(path: &Path) -> Result<ZipArchive<std::io::BufReader<std::fs::File>>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| e.to_string())
}

/// `read_zip_entry(path, name)`: one member of the package at `path` as the
/// file is now, within the size limit.
pub fn read_member(path: &Path, member: &str) -> Result<Vec<u8>, String> {
    let mut zip = archive(path)?;
    let key = crate::asset_archive::casefold(member);
    let any_case = || zip.entries().iter().find(|e| crate::asset_archive::casefold(&e.name) == key);
    let entry = zip.entry(member).or_else(any_case).cloned().ok_or_else(|| format!("There is no item named '{member}' in the archive"))?;
    if entry.file_size > MAX_ASSET_ENTRY_BYTES {
        return Err(format!("Package file too large: {member}"));
    }
    zip.read_entry(&entry).map_err(|e| e.to_string())
}

/// `load_json(member)` of the package at `path`.
pub fn load_json(path: &Path, member: &str) -> Result<Value, String> {
    let mut zip = archive(path)?;
    let key = crate::asset_archive::casefold(member);
    let any_case = || zip.entries().iter().find(|e| crate::asset_archive::casefold(&e.name) == key);
    let entry = zip.entry(member).or_else(any_case).cloned().ok_or_else(|| format!("There is no item named '{member}' in the archive"))?;
    if entry.file_size > MAX_DOCUMENT_BYTES {
        return Err(format!("'{member}' is over the document size limit"));
    }
    let raw = zip.read_entry(&entry).map_err(|e| e.to_string())?;
    fio_json::parse(&fiopak::decode(&raw)).map_err(|e| e.to_string())
}

/// `_package_cutscene`: a cutscene of the package played over `root`, which
/// comes before the project's own of that name.
pub fn cutscene(root: &Path, filename: &str) -> Option<Value> {
    let package = crate::asset_archive::package_for(root)?;
    let member = member_name(filename).filter(|m| m.starts_with("cutscenes/"))?;
    load_json(&package, &member).ok()
}

/// Whether the package at `path` has `member` (as a Mac or Windows would
/// find it).
pub fn has_member(path: &Path, member: &str) -> bool {
    let key = crate::asset_archive::casefold(member);
    archive(path).is_ok_and(|zip| zip.entries().iter().any(|e| crate::asset_archive::casefold(&e.name) == key))
}

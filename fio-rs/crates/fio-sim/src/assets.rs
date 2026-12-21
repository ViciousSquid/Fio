//! Project assets by path: a loose file, else a member of an
//! `assets/*.fiopak` archive.
//!
//! Python reference: `engine/asset_archives.py` (`prepare_asset_archives`,
//! `user_pack_paths`, `user_member_name`, `asset_member`, `_find`,
//! `asset_bytes`).
//!
//! Search order as Python's: the loose file, the built-in category archives
//! (`editor`, `sprites`, `textures`, `models`, `fonts`, `music`, `sounds`),
//! then the user packs sorted by case-folded name; in each, the exact member
//! name, then a case-insensitive match. Archives are indexed once, lazily
//! (member name -> entry), and a read touches one archive only.
//!
//! Simplified: the built-in archives' admission rules (`category_member`,
//! size and count limits, symlink refusal) are not enforced -- a malformed
//! archive Python would refuse whole is read here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use fio_format::zip::ZipArchive;

const CATEGORIES: [&str; 7] = [
    "editor", "sprites", "textures", "models", "fonts", "music", "sounds",
];
const USER_CATEGORIES: [&str; 5] = ["textures", "models", "sounds", "music", "sprites"];

fn junk_member(member: &str) -> bool {
    let norm = member.replace('\\', "/");
    let first = norm.split('/').next().unwrap_or("");
    let name = norm.rsplit('/').next().unwrap_or("");
    first == "__MACOSX"
        || matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini")
        || name.starts_with("._")
}

/// `user_member_name(member)` (without the suffix whitelist).
fn user_member_name(member: &str) -> Option<String> {
    if junk_member(member) {
        return None;
    }
    let norm = member.replace('\\', "/");
    let mut parts: Vec<&str> = norm.split('/').collect();
    if parts
        .iter()
        .any(|p| matches!(*p, "" | "." | "..") || p.contains(':'))
    {
        return None;
    }
    let root = |p: &str| p == "assets" || USER_CATEGORIES.contains(&p);
    if !root(parts[0]) && parts.len() >= 3 && root(parts[1]) {
        parts.remove(0);
    }
    if parts[0] != "assets" {
        parts.insert(0, "assets");
    }
    (parts.len() >= 3 && USER_CATEGORIES.contains(&parts[1])).then(|| parts.join("/"))
}

struct Archive {
    /// Where it is, and its modification time and size when indexed.
    path: PathBuf,
    file_stamp: (Option<std::time::SystemTime>, u64),
    /// Kept open: a read seeks to its member instead of reopening the file
    /// and parsing the central directory again.
    zip: ZipArchive<std::io::BufReader<std::fs::File>>,
    /// asset path -> archive member name.
    members: HashMap<String, String>,
    /// case-folded asset path -> asset path.
    folded: HashMap<String, String>,
}

/// An asset's bytes, read but perhaps not yet inflated.
pub enum Deferred {
    Ready(Vec<u8>),
    Member(fio_format::zip::RawMember),
}

impl Deferred {
    /// The bytes [`Assets::bytes`] would have given.
    pub fn finish(self) -> Option<Vec<u8>> {
        match self {
            Deferred::Ready(b) => Some(b),
            Deferred::Member(m) => m.finish().ok(),
        }
    }
}

/// An asset's version ([`Assets::stamp`]): equal stamps, equal bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stamp {
    File {
        path: PathBuf,
        modified: Option<std::time::SystemTime>,
        size: u64,
    },
    Member {
        archive: PathBuf,
        archive_modified: Option<std::time::SystemTime>,
        archive_size: u64,
        member: String,
        crc: u32,
        size: u64,
    },
}

/// The project's assets (`<root>/assets`).
pub struct Assets {
    root: PathBuf,
    /// `root` with `..`, `.` and links resolved, made once: stamps name
    /// files by it, so two readers given the same folder spelt two ways
    /// agree on what is the same file.
    canonical: Option<PathBuf>,
    archives: Option<Vec<Archive>>,
}

impl Assets {
    pub fn new(root: &Path) -> Assets {
        Assets {
            root: root.to_path_buf(),
            canonical: None,
            archives: None,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn index(&mut self) -> &[Archive] {
        if self.archives.is_none() {
            let dir = self.root.join("assets");
            let mut paths: Vec<(bool, String, PathBuf)> = Vec::new();
            for c in CATEGORIES {
                let p = dir.join(format!("{c}.fiopak"));
                if p.is_file() {
                    paths.push((false, String::new(), p));
                }
            }
            let mut packs: Vec<(String, PathBuf)> = std::fs::read_dir(&dir)
                .map(|d| {
                    d.filter_map(|e| e.ok().map(|e| e.path()))
                        .filter(|p| p.is_file())
                        .filter_map(|p| {
                            let name = p.file_name()?.to_str()?.to_string();
                            let lower = name.to_lowercase();
                            let builtin = CATEGORIES.iter().any(|c| lower == format!("{c}.fiopak"));
                            (lower.ends_with(".fiopak") && !builtin).then(|| (lower, p))
                        })
                        .collect()
                })
                .unwrap_or_default();
            packs.sort();
            paths.extend(packs.into_iter().map(|(n, p)| (true, n, p)));
            let mut archives = Vec::new();
            for (pack, _, path) in paths {
                let Ok(file) = std::fs::File::open(&path) else {
                    continue;
                };
                let meta = file.metadata().ok();
                let file_stamp = (
                    meta.as_ref().and_then(|m| m.modified().ok()),
                    meta.map_or(0, |m| m.len()),
                );
                let Ok(zip) = ZipArchive::new(std::io::BufReader::new(file)) else {
                    continue;
                };
                let mut members = HashMap::new();
                let mut folded = HashMap::new();
                for name in zip.names() {
                    if name.ends_with('/') || junk_member(name) {
                        continue;
                    }
                    let asset = if pack {
                        user_member_name(name)
                    } else {
                        Some(name.to_string())
                    };
                    let Some(asset) = asset else { continue };
                    // The first of two that name the same asset wins.
                    if folded.contains_key(&asset.to_lowercase()) {
                        continue;
                    }
                    folded.insert(asset.to_lowercase(), asset.clone());
                    members.insert(asset, name.to_string());
                }
                archives.push(Archive {
                    path: path.canonicalize().unwrap_or(path),
                    file_stamp,
                    zip,
                    members,
                    folded,
                });
            }
            self.archives = Some(archives);
        }
        self.archives.as_deref().unwrap_or(&[])
    }

    /// `asset_bytes(path)` for a project-relative path (forward slashes).
    pub fn bytes(&mut self, rel: &str) -> Option<Vec<u8>> {
        let full = self.root.join(rel);
        if full.is_file() {
            return std::fs::read(full).ok();
        }
        if !rel.starts_with("assets/") {
            return None;
        }
        let key = rel.to_lowercase();
        self.index();
        for a in self.archives.iter_mut().flatten() {
            let member = a
                .members
                .get(rel)
                .or_else(|| a.folded.get(&key).and_then(|n| a.members.get(n)))
                .cloned();
            if let Some(member) = member {
                return a.zip.read(&member).ok();
            }
        }
        None
    }

    /// [`Assets::bytes`] in two halves: the file access now, and the rest
    /// ([`Deferred::finish`]: inflating an archive member and checking it)
    /// wherever the caller likes -- many at once on many threads.
    pub fn bytes_deferred(&mut self, rel: &str) -> Option<Deferred> {
        let full = self.root.join(rel);
        if full.is_file() {
            return std::fs::read(full).ok().map(Deferred::Ready);
        }
        if !rel.starts_with("assets/") {
            return None;
        }
        let key = rel.to_lowercase();
        self.index();
        for a in self.archives.iter_mut().flatten() {
            let member = a
                .members
                .get(rel)
                .or_else(|| a.folded.get(&key).and_then(|n| a.members.get(n)))
                .cloned();
            if let Some(member) = member {
                return a.zip.read_raw_named(&member).ok().map(Deferred::Member);
            }
        }
        None
    }

    /// `asset_stamp(path)`: what changes when the asset at `rel` does,
    /// without reading it -- a loose file's path, modification time and
    /// size; an archive member's archive (path, modification time, size),
    /// name, CRC and size. `None` when the asset is in neither. For caches
    /// keyed on an asset's content (`crate::model_cache`).
    pub fn stamp(&mut self, rel: &str) -> Option<Stamp> {
        let full = self.root.join(rel);
        if let Ok(meta) = std::fs::metadata(&full) {
            if meta.is_file() {
                let root = self.canonical.get_or_insert_with(|| {
                    self.root
                        .canonicalize()
                        .unwrap_or_else(|_| self.root.clone())
                });
                return Some(Stamp::File {
                    path: root.join(rel),
                    modified: meta.modified().ok(),
                    size: meta.len(),
                });
            }
        }
        if !rel.starts_with("assets/") {
            return None;
        }
        let key = rel.to_lowercase();
        self.index();
        for a in self.archives.iter().flatten() {
            let member = a
                .members
                .get(rel)
                .or_else(|| a.folded.get(&key).and_then(|n| a.members.get(n)));
            if let Some(member) = member {
                let e = a.zip.entry(member)?;
                return Some(Stamp::Member {
                    archive: a.path.clone(),
                    archive_modified: a.file_stamp.0,
                    archive_size: a.file_stamp.1,
                    member: member.clone(),
                    crc: e.crc32,
                    size: e.file_size,
                });
            }
        }
        None
    }

    /// `asset_exists(path)`.
    pub fn exists(&mut self, rel: &str) -> bool {
        if self.root.join(rel).is_file() {
            return true;
        }
        let key = rel.to_lowercase();
        rel.starts_with("assets/") && self.index().iter().any(|a| a.folded.contains_key(&key))
    }
}

/// The project folder a session reads `assets/` and `cutscenes/` from when
/// none is given. Python resolves both against the working directory (the
/// repository root, as for `main.py`); a Rust binary or test is often run
/// from elsewhere, and a built Fio is started from anywhere, so the first
/// of: `$FIO_ROOT`; the install the executable is in (its own folder, or
/// `Contents/Resources` in a macOS `Fio.app`); the working directory or
/// its nearest ancestor holding `assets/` and `maps/`; the executable's
/// nearest such ancestor (a build in a checkout's `target/`); else the
/// working directory.
pub fn default_project_root() -> PathBuf {
    if let Some(root) = std::env::var_os("FIO_ROOT") {
        return PathBuf::from(root);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let exe_dir = std::env::current_exe()
        .ok()
        .map(|e| e.canonicalize().unwrap_or(e))
        .and_then(|e| e.parent().map(Path::to_path_buf));
    project_root_from(&cwd, exe_dir.as_deref())
}

/// Whether `d` holds a project (`assets/` and `maps/`).
fn is_project(d: &Path) -> bool {
    d.join("assets").is_dir() && d.join("maps").is_dir()
}

/// [`default_project_root`] for a working directory and the executable's
/// folder.
pub fn project_root_from(cwd: &Path, exe_dir: Option<&Path>) -> PathBuf {
    if let Some(exe) = exe_dir {
        let resources = exe.parent().map(|c| c.join("Resources"));
        for d in [Some(exe.to_path_buf()), resources].into_iter().flatten() {
            if is_project(&d) {
                return d;
            }
        }
    }
    if let Some(d) = cwd.ancestors().find(|d| is_project(d)) {
        return d.to_path_buf();
    }
    if let Some(d) = exe_dir.and_then(|e| e.ancestors().find(|d| is_project(d))) {
        return d.to_path_buf();
    }
    cwd.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A built Fio uses its own install (beside the executable, or in a
    /// macOS bundle's Resources) wherever it is started; a checkout's build
    /// keeps the working directory's project, else its own checkout's.
    #[test]
    fn project_root_prefers_the_install() {
        let t = std::env::temp_dir().join(format!("fio-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let mk = |p: &Path| {
            std::fs::create_dir_all(p.join("assets")).unwrap();
            std::fs::create_dir_all(p.join("maps")).unwrap();
        };
        let flat = t.join("Fio");
        mk(&flat);
        let app = t.join("Fio.app/Contents");
        std::fs::create_dir_all(app.join("MacOS")).unwrap();
        mk(&app.join("Resources"));
        let checkout = t.join("checkout");
        mk(&checkout);
        let target = checkout.join("fio-rs/target/release");
        std::fs::create_dir_all(&target).unwrap();
        let elsewhere = t.join("home/user");
        std::fs::create_dir_all(&elsewhere).unwrap();

        assert_eq!(project_root_from(&checkout, Some(&flat)), flat);
        assert_eq!(
            project_root_from(&elsewhere, Some(&app.join("MacOS"))),
            app.join("Resources")
        );
        assert_eq!(
            project_root_from(&checkout.join("maps"), Some(&target)),
            checkout
        );
        assert_eq!(project_root_from(&elsewhere, Some(&target)), checkout);
        assert_eq!(project_root_from(&elsewhere, None), elsewhere);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn user_pack_members_map_to_asset_paths() {
        assert_eq!(
            user_member_name("assets/models/a.obj").as_deref(),
            Some("assets/models/a.obj")
        );
        assert_eq!(
            user_member_name("models/a.obj").as_deref(),
            Some("assets/models/a.obj")
        );
        assert_eq!(
            user_member_name("wrap/assets/models/a.obj").as_deref(),
            Some("assets/models/a.obj")
        );
        assert_eq!(user_member_name("__MACOSX/models/a.obj"), None);
        assert_eq!(user_member_name("assets/../x/a.obj"), None);
        assert_eq!(user_member_name("assets/fonts/a.ttf"), None);
    }

    /// A model that only exists inside a user pack is found there, and a
    /// loose file is read directly.
    #[test]
    fn reads_loose_files_and_pack_members() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        if !root.join("assets/models_office.fiopak").is_file() {
            return;
        }
        let mut a = Assets::new(&root);
        assert!(a
            .bytes("assets/models/Oil_Drum.obj")
            .is_some_and(|b| b.starts_with(b"#")));
        assert!(a.exists("assets/models/Retro_Dining_Chair_Cream.obj"));
        assert!(a
            .bytes("assets/models/retro_dining_chair_cream.OBJ")
            .is_some());
        assert!(a.bytes("assets/models/no_such_model.obj").is_none());
    }
}

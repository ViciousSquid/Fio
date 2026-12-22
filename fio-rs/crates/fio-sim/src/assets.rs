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
//! name, then a case-insensitive match. Archives are indexed lazily (member
//! name -> entry), once per version of the file for the whole process, and a
//! read touches one archive only.
//!
//! Simplified: the built-in archives' admission rules (`category_member`,
//! size and count limits, symlink refusal) are not enforced -- a malformed
//! archive Python would refuse whole is read here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use fio_format::zip::{Directory, ZipArchive};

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
    names: Arc<Names>,
}

/// One archive's members by asset path, with its central directory.
struct Names {
    directory: Arc<Directory>,
    /// asset path -> archive member name.
    members: HashMap<String, String>,
    /// case-folded asset path -> asset path.
    folded: HashMap<String, String>,
}

impl Names {
    /// `rel`'s member: the exact name, then a case-insensitive match
    /// (`key`: `rel` in lower case).
    fn member(&self, rel: &str, key: &str) -> Option<&String> {
        self.members
            .get(rel)
            .or_else(|| self.folded.get(key).and_then(|n| self.members.get(n)))
    }

    /// Index an archive's members; `pack`: a user pack's names.
    fn of(directory: &Arc<Directory>, names: impl Iterator<Item = String>, pack: bool) -> Names {
        let mut members = HashMap::new();
        let mut folded = HashMap::new();
        for name in names {
            if name.ends_with('/') || junk_member(&name) {
                continue;
            }
            let asset = if pack {
                user_member_name(&name)
            } else {
                Some(name.clone())
            };
            let Some(asset) = asset else { continue };
            // The first of two that name the same asset wins.
            let lower = asset.to_lowercase();
            if folded.contains_key(&lower) {
                continue;
            }
            folded.insert(lower, asset.clone());
            members.insert(asset, name);
        }
        Names {
            directory: directory.clone(),
            members,
            folded,
        }
    }
}

type FileStamp = (Option<std::time::SystemTime>, u64);

/// Open an archive, its index read once per version of the file (path,
/// modification time, size) for the whole process: every `Assets` made
/// later opens the file and shares it. `None` when it is not an archive.
fn open_archive(path: &Path, pack: bool) -> Option<Archive> {
    type Shared = HashMap<(PathBuf, bool), (FileStamp, Arc<Names>)>;
    static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok();
    let file_stamp: FileStamp = (
        meta.as_ref().and_then(|m| m.modified().ok()),
        meta.map_or(0, |m| m.len()),
    );
    let reader = std::io::BufReader::new(file);
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    // Held while an archive is indexed, so two readers never both do it.
    let mut shared = SHARED
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let key = (path.clone(), pack);
    let known = shared
        .get(&key)
        .filter(|(at, _)| *at == file_stamp && at.0.is_some())
        .map(|(_, n)| n.clone());
    let (zip, names) = match known {
        Some(names) => (
            ZipArchive::with_directory(reader, names.directory.clone()),
            names,
        ),
        None => {
            let zip = ZipArchive::new(reader).ok()?;
            let names = Arc::new(Names::of(
                zip.directory(),
                zip.names().map(String::from),
                pack,
            ));
            shared.insert(key, (file_stamp, names.clone()));
            (zip, names)
        }
    };
    Some(Archive {
        path,
        file_stamp,
        zip,
        names,
    })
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
    /// [`Assets::holding`]: each path's stamp and existence as first found.
    held: Option<(HashMap<String, Option<Stamp>>, HashMap<String, bool>)>,
}

impl Assets {
    pub fn new(root: &Path) -> Assets {
        Assets {
            root: root.to_path_buf(),
            canonical: None,
            archives: None,
            held: None,
        }
    }

    /// Ask the disk about each path once: what [`Assets::stamp`] and
    /// [`Assets::exists`] first find is their answer for as long as this
    /// reader lives. For one short piece of work over many objects sharing
    /// few files (Play start), which then also sees one state of them.
    pub fn holding(mut self) -> Assets {
        self.held = Some(Default::default());
        self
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
            let archives = paths
                .into_iter()
                .filter_map(|(pack, _, path)| open_archive(&path, pack))
                .collect();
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
            let member = a.names.member(rel, &key).cloned();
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
            let member = a.names.member(rel, &key).cloned();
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
        if let Some(found) = self.held.as_ref().and_then(|h| h.0.get(rel)) {
            return found.clone();
        }
        let found = self.read_stamp(rel);
        if let Some(h) = self.held.as_mut() {
            h.0.insert(rel.to_string(), found.clone());
        }
        found
    }

    fn read_stamp(&mut self, rel: &str) -> Option<Stamp> {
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
            let member = a.names.member(rel, &key);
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
        if let Some(&found) = self.held.as_ref().and_then(|h| h.1.get(rel)) {
            return found;
        }
        let found = self.look_for(rel);
        if let Some(h) = self.held.as_mut() {
            h.1.insert(rel.to_string(), found);
        }
        found
    }

    /// `asset_listdir(path)`: the names in folder `rel`, loose or in an
    /// archive, files and folders, sorted; none when it is no folder.
    pub fn list(&mut self, rel: &str) -> Vec<String> {
        let mut names = std::collections::BTreeSet::new();
        if let Ok(dir) = std::fs::read_dir(self.root.join(rel)) {
            names.extend(dir.filter_map(|e| e.ok()?.file_name().into_string().ok()));
        }
        if rel.starts_with("assets/") {
            let below = format!("{}/", rel.trim_end_matches('/').to_lowercase());
            for a in self.index() {
                for (lower, name) in &a.names.folded {
                    if lower.starts_with(&below) {
                        let rest = name.splitn(below.matches('/').count() + 1, '/').last();
                        names.extend(rest.and_then(|r| r.split('/').next()).map(String::from));
                    }
                }
            }
        }
        names.remove(".gitkeep");
        names.into_iter().collect()
    }

    fn look_for(&mut self, rel: &str) -> bool {
        if self.root.join(rel).is_file() {
            return true;
        }
        let key = rel.to_lowercase();
        rel.starts_with("assets/")
            && self
                .index()
                .iter()
                .any(|a| a.names.folded.contains_key(&key))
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

    /// Every reader shares an archive's index until the file changes; a
    /// holding reader keeps its first answers, a new one sees the change.
    #[test]
    fn archive_indexes_are_shared_until_the_file_changes() {
        let root = std::env::temp_dir().join(format!("fio-pak-{}", std::process::id()));
        std::fs::create_dir_all(root.join("assets")).unwrap();
        let pak = root.join("assets/mine.fiopak");
        let write = |members: &[(&str, &[u8], u16)]| {
            std::fs::write(&pak, fio_format::zip::build(members).unwrap()).unwrap();
        };
        let (one, two) = ("assets/models/one.obj", "assets/models/two.obj");
        write(&[("models/One.obj", b"v 1", 0)]);
        let (mut a, mut b) = (Assets::new(&root), Assets::new(&root).holding());
        assert_eq!(a.bytes(one).as_deref(), Some(&b"v 1"[..]));
        assert_eq!(b.bytes(one).as_deref(), Some(&b"v 1"[..]));
        assert_eq!(a.stamp(one), b.stamp(one));
        assert!(a.stamp(one).is_some() && !b.exists(two) && b.stamp(two).is_none());
        let names = |a: &Assets| a.archives.as_ref().unwrap()[0].names.clone();
        assert!(Arc::ptr_eq(&names(&a), &names(&b)));
        write(&[
            ("models/one.obj", b"v 1 2", 0),
            ("models/two.obj", b"v 2", 0),
        ]);
        let mut c = Assets::new(&root);
        assert_eq!(c.bytes(one).as_deref(), Some(&b"v 1 2"[..]));
        assert_eq!(c.bytes(two).as_deref(), Some(&b"v 2"[..]));
        assert!(!Arc::ptr_eq(&names(&a), &names(&c)));
        assert_ne!(c.stamp(one), b.stamp(one));
        // A loose file: held as it was first found.
        std::fs::create_dir_all(root.join("assets/models")).unwrap();
        std::fs::write(root.join(two), b"loose").unwrap();
        assert!(!b.exists(two) && b.stamp(two).is_none() && c.exists(two));
        std::fs::remove_dir_all(&root).unwrap();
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

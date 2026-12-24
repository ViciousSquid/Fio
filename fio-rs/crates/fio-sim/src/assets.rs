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
//! What the game package being played holds comes from it, before all of these
//! (`asset_archive::is_own`). What an archive may
//! hold (and that a bad one is refused whole) is
//! [`fio_format::asset_archive`]'s to say, for every reader.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use fio_format::asset_archive::{self, casefold, Kind};
use fio_format::user_files;
use fio_format::zip::{Directory, ZipArchive, ZipEntry};

struct Archive {
    /// Where it is, and its modification time and size when indexed.
    path: PathBuf,
    file_stamp: (Option<std::time::SystemTime>, u64),
    /// Kept open: a read seeks to its member instead of reopening the file
    /// and parsing the central directory again.
    zip: ZipArchive<std::io::BufReader<std::fs::File>>,
    names: Arc<Names>,
}

impl Archive {
    fn stamp(&self, member: usize) -> Stamp {
        let e = &self.zip.entries()[member];
        Stamp::Member {
            archive: self.path.clone(),
            archive_modified: self.file_stamp.0,
            archive_size: self.file_stamp.1,
            member: e.name.clone(),
            crc: e.crc32,
            size: e.file_size,
        }
    }
}

/// One archive's members by asset path, with its central directory.
struct Names {
    directory: Arc<Directory>,
    /// asset path -> its place in the directory.
    members: HashMap<String, usize>,
    /// case-folded asset path -> asset path.
    folded: HashMap<String, String>,
}

impl Names {
    /// `rel`'s member: the exact name, then a case-insensitive match
    /// (`key`: `rel` case-folded).
    fn member(&self, rel: &str, key: &str) -> Option<usize> {
        self.members
            .get(rel)
            .or_else(|| self.folded.get(key).and_then(|n| self.members.get(n)))
            .copied()
    }

    /// Index an archive's members; `None` for one refused.
    fn of(directory: &Arc<Directory>, entries: &[ZipEntry], kind: Kind) -> Option<Names> {
        let admitted = asset_archive::admit(entries, kind).ok()?;
        Some(Names {
            directory: directory.clone(),
            folded: admitted
                .members
                .iter()
                .map(|(n, _)| (casefold(n), n.clone()))
                .collect(),
            members: admitted.members.into_iter().collect(),
        })
    }
}

type FileStamp = (Option<std::time::SystemTime>, u64);

/// Open an archive, its index read once per version of the file (path,
/// modification time, size) for the whole process: every `Assets` made
/// later opens the file and shares it. `None` when it is not an archive, or
/// one refused.
fn open_archive(path: &Path, kind: Kind) -> Option<Archive> {
    type Shared = HashMap<(PathBuf, Kind), (FileStamp, Option<Arc<Names>>)>;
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
    let key = (path.clone(), kind);
    let known = shared
        .get(&key)
        .filter(|(at, _)| *at == file_stamp && at.0.is_some())
        .map(|(_, n)| n.clone());
    let (zip, names) = match known {
        Some(None) => return None,
        Some(Some(names)) => (
            ZipArchive::with_directory(reader, names.directory.clone()),
            names,
        ),
        None => {
            let mut zip = ZipArchive::new(reader).ok();
            if zip
                .as_mut()
                .is_some_and(|z| asset_archive::readable(z).is_err())
            {
                zip = None;
            }
            let names = zip
                .as_ref()
                .and_then(|z| Names::of(z.directory(), z.entries(), kind))
                .map(Arc::new);
            shared.insert(key, (file_stamp, names.clone()));
            (zip?, names?)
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
    /// Bytes still to be made, from others already read.
    Made(Box<dyn FnOnce() -> Option<Vec<u8>> + Send>),
}

impl Deferred {
    /// The bytes [`Assets::bytes`] would have given.
    pub fn finish(self) -> Option<Vec<u8>> {
        match self {
            Deferred::Ready(b) => Some(b),
            Deferred::Member(m) => m.finish().ok(),
            Deferred::Made(f) => f(),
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

impl Stamp {
    /// The asset's size in bytes.
    pub fn size(&self) -> u64 {
        match self {
            Stamp::File { size, .. } | Stamp::Member { size, .. } => *size,
        }
    }
}

/// The project's assets (`<root>/assets`).
pub struct Assets {
    root: PathBuf,
    /// `root` with `..`, `.` and links resolved, made once: stamps name
    /// files by it, so two readers given the same folder spelt two ways
    /// agree on what is the same file.
    canonical: Option<PathBuf>,
    archives: Option<Vec<Archive>>,
    /// [`asset_archive::generation`] when they were looked for.
    generation: u64,
    /// [`Assets::holding`]: each path's stamp and existence as first found.
    held: Option<(HashMap<String, Option<Stamp>>, HashMap<String, bool>)>,
}

impl Assets {
    pub fn new(root: &Path) -> Assets {
        Assets {
            root: root.to_path_buf(),
            canonical: None,
            archives: None,
            generation: 0,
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
        let now = asset_archive::generation();
        if self.archives.is_none() || self.generation != now {
            self.generation = now;
            self.archives = Some(
                asset_archive::mounted(&self.root)
                    .into_iter()
                    .filter_map(|(kind, path)| open_archive(&path, kind))
                    .collect(),
            );
        }
        self.archives.as_deref().unwrap_or(&[])
    }

    /// The archive and member of an asset that is the played package's own;
    /// the package is the last archive.
    fn own(&mut self, rel: &str) -> Option<(usize, usize)> {
        if !asset_archive::is_own(&self.root, rel) {
            return None;
        }
        let key = casefold(rel);
        self.index()
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, a)| Some((i, a.names.member(rel, &key)?)))
    }

    /// `asset_bytes(path)` for a project-relative path (forward slashes).
    pub fn bytes(&mut self, rel: &str) -> Option<Vec<u8>> {
        if let Some((a, member)) = self.own(rel) {
            let zip = &mut self.archives.as_mut()?[a].zip;
            let entry = zip.entries()[member].clone();
            return zip.read_entry(&entry).ok();
        }
        let full = user_files::find(&self.root, rel);
        if full.is_file() {
            return std::fs::read(full).ok();
        }
        if !rel.starts_with("assets/") {
            return None;
        }
        let key = casefold(rel);
        self.index();
        for a in self.archives.iter_mut().flatten() {
            let member = a.names.member(rel, &key);
            if let Some(member) = member {
                let entry = a.zip.entries()[member].clone();
                return a.zip.read_entry(&entry).ok();
            }
        }
        None
    }

    /// [`Assets::bytes`] in two halves: the file access now, and the rest
    /// ([`Deferred::finish`]: inflating an archive member and checking it)
    /// wherever the caller likes -- many at once on many threads.
    pub fn bytes_deferred(&mut self, rel: &str) -> Option<Deferred> {
        if let Some((a, member)) = self.own(rel) {
            let zip = &mut self.archives.as_mut()?[a].zip;
            let entry = zip.entries()[member].clone();
            return zip.read_raw(&entry).ok().map(Deferred::Member);
        }
        let full = user_files::find(&self.root, rel);
        if full.is_file() {
            return std::fs::read(full).ok().map(Deferred::Ready);
        }
        if !rel.starts_with("assets/") {
            return None;
        }
        let key = casefold(rel);
        self.index();
        for a in self.archives.iter_mut().flatten() {
            let member = a.names.member(rel, &key);
            if let Some(member) = member {
                let entry = a.zip.entries()[member].clone();
                return a.zip.read_raw(&entry).ok().map(Deferred::Member);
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
        if let Some((a, member)) = self.own(rel) {
            return Some(self.archives.as_ref()?[a].stamp(member));
        }
        let full = user_files::find(&self.root, rel);
        if let Ok(meta) = std::fs::metadata(&full) {
            if meta.is_file() {
                // The user's own copy (`user_files`), or the project's.
                let path = if full.starts_with(&self.root) {
                    let root = self.canonical.get_or_insert_with(|| {
                        self.root
                            .canonicalize()
                            .unwrap_or_else(|_| self.root.clone())
                    });
                    root.join(rel)
                } else {
                    full
                };
                return Some(Stamp::File {
                    path,
                    modified: meta.modified().ok(),
                    size: meta.len(),
                });
            }
        }
        if !rel.starts_with("assets/") {
            return None;
        }
        let key = casefold(rel);
        self.index();
        for a in self.archives.iter().flatten() {
            let member = a.names.member(rel, &key);
            if let Some(member) = member {
                return Some(a.stamp(member));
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
        names.extend(user_files::list(&self.root, rel));
        if rel.starts_with("assets/") {
            let below = format!("{}/", casefold(rel.trim_end_matches('/')));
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
        if user_files::find(&self.root, rel).is_file() {
            return true;
        }
        let key = casefold(rel);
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

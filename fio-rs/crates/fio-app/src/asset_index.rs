//! The project's mounted asset tree, as the Asset Browser reads it: loose
//! files under `assets/` and the members of every `assets/*.fiopak`, by
//! project-relative path (`assets/textures/x.png`).
//!
//! Python reference: `engine/asset_archives.py` (`prepare_asset_archives`,
//! `user_pack_paths`, `user_member_name`, `category_member`,
//! `user_pack_entries`, `pack_assets`, `asset_stamp`, `asset_bytes`,
//! `asset_exists`, `asset_archive_name`, `asset_isdir`, `asset_listdir`).
//!
//! Search order as Python's: the loose file, then the built-in category
//! archives (`editor`, `sprites`, `textures`, `models`, `fonts`, `music`,
//! `sounds`), then the user packs by case-folded name; in each the exact
//! member, then a case-insensitive match. The index is made once (every
//! archive's central directory) and is immutable afterwards, so any number
//! of threads read it at once (thumbnail decoding); a read locks only the
//! one archive's file handle, and inflating happens outside the lock.
//!
//! Simplified: a built-in archive Python refuses whole (a member outside
//! its category, a symlink, over the size limits) is indexed here.

use fio_format::zip::{ZipArchive, ZipEntry};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// `ASSET_CATEGORIES`, in search order.
pub const CATEGORIES: [&str; 7] = ["editor", "sprites", "textures", "models", "fonts", "music", "sounds"];
/// `USER_CATEGORIES`: what a user pack may hold.
pub const USER_CATEGORIES: [&str; 5] = ["textures", "models", "sounds", "music", "sprites"];
const ROOT_IMAGES: [&str; 11] = [".png", ".jpg", ".jpeg", ".gif", ".bmp", ".ico", ".icns", ".ppm", ".pbm", ".pgm", ".pnm"];
const DATA_SUFFIXES: [&str; 20] = [
    ".webp", ".tga", ".tif", ".tiff", ".dds", ".ktx", ".ktx2", ".ttf", ".otf", ".obj", ".mtl", ".glb", ".gltf", ".bin", ".json", ".txt",
    ".md", ".wav", ".ogg", ".mp3",
];
/// `MAX_ENTRY_BYTES`.
pub const MAX_ENTRY_BYTES: u64 = 256 * 1024 * 1024;

/// `Path(member).suffix.lower()`.
pub fn suffix(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) if i > 0 && i + 1 < base.len() => base[i..].to_lowercase(),
        _ => String::new(),
    }
}

/// `junk_member`.
pub fn junk_member(member: &str) -> bool {
    let norm = member.replace('\\', "/");
    let first = norm.split('/').next().unwrap_or("");
    let name = norm.rsplit('/').next().unwrap_or("");
    first == "__MACOSX" || matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini") || name.starts_with("._")
}

fn data_suffix(s: &str) -> bool {
    ROOT_IMAGES.contains(&s) || DATA_SUFFIXES.contains(&s)
}

/// `category_member(member, category)`.
pub fn category_member(member: &str, category: &str) -> bool {
    let parts: Vec<&str> = member.split('/').collect();
    if member.contains('\\') || parts.iter().any(|p| matches!(*p, "" | "." | "..") || p.contains(':')) {
        return false;
    }
    if parts.first() != Some(&"assets") {
        return false;
    }
    let s = suffix(member);
    if category == "textures" && member == "assets/noise_3d.bin" {
        return true;
    }
    if category == "editor" {
        if parts.len() >= 3 && parts[1] == "editor" {
            return data_suffix(&s);
        }
        return parts.len() == 2 && ROOT_IMAGES.contains(&s.as_str());
    }
    CATEGORIES.contains(&category) && parts.len() >= 3 && parts[1] == category && (data_suffix(&s) || s.is_empty())
}

/// `user_member_name(member)`: the asset path a user pack's member stands
/// for, or None.
pub fn user_member_name(member: &str) -> Option<String> {
    if junk_member(member) {
        return None;
    }
    let norm = member.replace('\\', "/");
    let mut parts: Vec<&str> = norm.split('/').collect();
    if parts.iter().any(|p| matches!(*p, "" | "." | "..") || p.contains(':')) {
        return None;
    }
    let root = |p: &str| p == "assets" || USER_CATEGORIES.contains(&p);
    if !root(parts[0]) && parts.len() >= 3 && root(parts[1]) {
        parts.remove(0);
    }
    if parts[0] != "assets" {
        parts.insert(0, "assets");
    }
    let name = parts.join("/");
    USER_CATEGORIES.iter().any(|c| category_member(&name, c)).then_some(name)
}

/// What changes when an asset does, without reading it (`asset_stamp`):
/// a loose file's modification time and size; an archived one's archive
/// signature, member CRC and size.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stamp {
    File { mtime_ns: u128, size: u64 },
    Member { archive: String, signature: (u128, u64), crc: u32, size: u64 },
}

impl Stamp {
    /// A stable text for disk-cache keys.
    pub fn key(&self) -> String {
        match self {
            Stamp::File { mtime_ns, size } => format!("file:{mtime_ns}:{size}"),
            Stamp::Member { archive, signature, crc, size } => {
                format!("member:{archive}:{}:{}:{crc:08x}:{size}", signature.0, signature.1)
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Member {
    entry: ZipEntry,
}

struct Archive {
    /// The archive's file name (`textures.fiopak`, a user pack's own).
    file_name: String,
    path: PathBuf,
    signature: (u128, u64),
    /// Asset path -> member, and the asset paths in sorted order.
    members: HashMap<String, Member>,
    sorted: Vec<String>,
    folded: HashMap<String, String>,
    dirs: HashSet<String>,
    folded_dirs: HashSet<String>,
    zip: Mutex<Option<ZipArchive<std::io::BufReader<std::fs::File>>>>,
}

fn signature(meta: &std::fs::Metadata) -> (u128, u64) {
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    (mtime, meta.len())
}

/// The mounted asset tree of one project.
pub struct AssetIndex {
    root: PathBuf,
    archives: Vec<Archive>,
}

impl std::fmt::Debug for AssetIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssetIndex").field("root", &self.root).field("archives", &self.archives.len()).finish()
    }
}

/// `user_pack_paths(assets_dir)`: the `.fiopak` files that are not
/// built-in category archives, by case-folded name.
fn user_pack_paths(assets: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(assets) else { return Vec::new() };
    let mut out: Vec<(String, PathBuf)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?.to_string();
            let lower = name.to_lowercase();
            let builtin = CATEGORIES.iter().any(|c| lower == format!("{c}.fiopak"));
            (lower.ends_with(".fiopak") && !builtin).then(|| (crate::asset_browser::casefold(&name), p))
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, p)| p).collect()
}

fn index_archive(path: &Path, pack: bool) -> Option<Archive> {
    let meta = std::fs::metadata(path).ok()?;
    let file = std::fs::File::open(path).ok()?;
    let zip = ZipArchive::new(std::io::BufReader::new(file)).ok()?;
    let mut members = HashMap::new();
    let mut folded = HashMap::new();
    for e in zip.entries() {
        if e.name.ends_with('/') || junk_member(&e.name) {
            continue;
        }
        let asset = if pack {
            // user_pack_entries: the first of two that name the same asset
            // wins; symlinks and oversized members are skipped.
            let symlink = (e.external_attr >> 16) & 0o170000 == 0o120000;
            match user_member_name(&e.name) {
                Some(n) if !symlink && e.file_size <= MAX_ENTRY_BYTES => n,
                _ => continue,
            }
        } else {
            e.name.clone()
        };
        let key = crate::asset_browser::casefold(&asset);
        if folded.contains_key(&key) {
            continue;
        }
        folded.insert(key, asset.clone());
        members.insert(asset, Member { entry: e.clone() });
    }
    let mut sorted: Vec<String> = members.keys().cloned().collect();
    sorted.sort();
    let mut dirs = HashSet::new();
    for name in &sorted {
        let parts: Vec<&str> = name.split('/').collect();
        for depth in 1..parts.len() {
            dirs.insert(parts[..depth].join("/"));
        }
    }
    let folded_dirs = dirs.iter().map(|d| crate::asset_browser::casefold(d)).collect();
    if pack {
        eprintln!("[Assets] User pack {}: {} assets", path.file_name().unwrap_or_default().to_string_lossy(), members.len());
    }
    Some(Archive {
        file_name: path.file_name()?.to_string_lossy().into_owned(),
        path: path.to_path_buf(),
        signature: signature(&meta),
        members,
        sorted,
        folded,
        dirs,
        folded_dirs,
        zip: Mutex::new(Some(zip)),
    })
}

impl AssetIndex {
    /// Index `root`'s `assets/*.fiopak` (`prepare_asset_archives`).
    pub fn scan(root: &Path) -> AssetIndex {
        let assets = root.join("assets");
        let mut archives = Vec::new();
        for c in CATEGORIES {
            let p = assets.join(format!("{c}.fiopak"));
            if p.is_file() {
                archives.extend(index_archive(&p, false));
            }
        }
        for p in user_pack_paths(&assets) {
            archives.extend(index_archive(&p, true));
        }
        AssetIndex { root: root.to_path_buf(), archives }
    }

    /// An index of loose files only (tests, a project with no archives).
    pub fn loose(root: &Path) -> AssetIndex {
        AssetIndex { root: root.to_path_buf(), archives: Vec::new() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether the set of archives on disk differs from the index (one
    /// added, removed or rewritten): `refresh_asset_archives`' test.
    pub fn stale(&self) -> bool {
        let assets = self.root.join("assets");
        let mut on_disk: Vec<PathBuf> = CATEGORIES.iter().map(|c| assets.join(format!("{c}.fiopak"))).filter(|p| p.is_file()).collect();
        on_disk.extend(user_pack_paths(&assets));
        if on_disk.len() != self.archives.len() {
            return true;
        }
        on_disk.iter().zip(&self.archives).any(|(p, a)| *p != a.path || std::fs::metadata(p).map(|m| signature(&m)).ok() != Some(a.signature))
    }

    fn full(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    /// `_find(member)`: the archive holding `rel` and its member.
    fn find(&self, rel: &str) -> Option<(&Archive, &Member)> {
        if !rel.starts_with("assets/") {
            return None;
        }
        let key = crate::asset_browser::casefold(rel);
        self.archives.iter().find_map(|a| {
            let m = a.members.get(rel).or_else(|| a.folded.get(&key).and_then(|n| a.members.get(n)))?;
            Some((a, m))
        })
    }

    /// Whether `rel` is a loose file.
    pub fn is_loose_file(&self, rel: &str) -> bool {
        self.full(rel).is_file()
    }

    /// `asset_stamp`.
    pub fn stamp(&self, rel: &str) -> Option<Stamp> {
        let full = self.full(rel);
        if let Ok(meta) = std::fs::metadata(&full) {
            if !meta.is_dir() {
                let (mtime_ns, size) = signature(&meta);
                return Some(Stamp::File { mtime_ns, size });
            }
        }
        let (a, m) = self.find(rel)?;
        Some(Stamp::Member { archive: a.file_name.clone(), signature: a.signature, crc: m.entry.crc32, size: m.entry.file_size })
    }

    /// `asset_exists`.
    pub fn exists(&self, rel: &str) -> bool {
        self.is_loose_file(rel) || self.find(rel).is_some()
    }

    /// Whether the game finds the sound `rel` (`assets/sounds/...`,
    /// `assets/music/...`): that folder's own archive, when there is one, is
    /// the only place looked in.
    pub fn has_sound(&self, rel: &str) -> bool {
        let folder = rel.split('/').nth(1).unwrap_or("");
        let name = format!("{folder}.fiopak");
        if !self.root.join("assets").join(&name).is_file() {
            return self.exists(rel);
        }
        self.archives.iter().any(|a| a.file_name == name && a.members.contains_key(rel))
    }

    /// `asset_bytes`: the loose file, else the archive member.
    pub fn bytes(&self, rel: &str) -> Option<Vec<u8>> {
        let full = self.full(rel);
        if full.is_file() {
            return std::fs::read(full).ok();
        }
        let (a, m) = self.find(rel)?;
        let raw = {
            let mut zip = a.zip.lock().ok()?;
            if zip.is_none() {
                let file = std::fs::File::open(&a.path).ok()?;
                *zip = ZipArchive::new(std::io::BufReader::new(file)).ok();
            }
            zip.as_mut()?.read_raw(&m.entry).ok()?
        };
        raw.finish().ok()
    }

    /// `asset_archive_name`: the `.fiopak` serving `rel`, None for a loose
    /// file or no asset.
    pub fn archive_name(&self, rel: &str) -> Option<&str> {
        if self.is_loose_file(rel) {
            return None;
        }
        self.find(rel).map(|(a, _)| a.file_name.as_str())
    }

    /// `asset_isdir`.
    pub fn is_dir(&self, rel: &str) -> bool {
        if self.full(rel).is_dir() {
            return true;
        }
        if !rel.starts_with("assets/") {
            return false;
        }
        let key = crate::asset_browser::casefold(rel);
        self.archives.iter().any(|a| a.dirs.contains(rel) || a.folded_dirs.contains(&key))
    }

    /// `asset_listdir`: names in folder `rel`, loose and archived, sorted.
    pub fn list_dir(&self, rel: &str) -> Vec<String> {
        let mut names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        if let Ok(rd) = std::fs::read_dir(self.full(rel)) {
            names.extend(rd.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)));
        }
        if rel.starts_with("assets/") || rel == "assets" {
            let prefix = format!("{}/", rel.trim_end_matches('/'));
            for a in &self.archives {
                for name in &a.sorted {
                    if let Some(rest) = name.strip_prefix(&prefix) {
                        names.insert(rest.split('/').next().unwrap_or(rest).to_string());
                    }
                }
            }
        }
        names.remove(".gitkeep");
        names.into_iter().collect()
    }

    /// `pack_assets(prefix)`: what each indexed archive holds under
    /// `prefix`, sorted; archives holding nothing there are left out.
    pub fn pack_assets(&self, prefix: &str) -> Vec<(String, Vec<String>)> {
        self.archives
            .iter()
            .filter_map(|a| {
                let held: Vec<String> = a.sorted.iter().filter(|m| m.starts_with(prefix)).cloned().collect();
                (!held.is_empty()).then(|| (a.file_name.clone(), held))
            })
            .collect()
    }

    /// The user packs' file names, in search order (`user_packs`).
    pub fn user_packs(&self) -> Vec<String> {
        let builtin = |n: &str| CATEGORIES.iter().any(|c| n.to_lowercase() == format!("{c}.fiopak"));
        self.archives.iter().map(|a| a.file_name.clone()).filter(|n| !builtin(n)).collect()
    }
}

impl crate::model_obj::AssetSource for &AssetIndex {
    fn bytes(&mut self, rel: &str) -> Option<Vec<u8>> {
        AssetIndex::bytes(self, rel)
    }
    fn exists(&mut self, rel: &str) -> bool {
        AssetIndex::exists(self, rel)
    }
    fn list(&mut self, rel: &str) -> Vec<String> {
        self.list_dir(rel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes_and_members() {
        assert_eq!(suffix("assets/a/b.PNG"), ".png");
        assert_eq!(suffix("assets/a/.hidden"), "");
        assert_eq!(suffix("assets/a/noext"), "");
        assert!(category_member("assets/textures/x.png", "textures"));
        assert!(!category_member("assets/textures/x.exe", "textures"));
        assert!(category_member("assets/models/sub/x", "models"));
        assert!(!category_member("assets/../x.png", "textures"));
        assert_eq!(user_member_name("wrap/textures/a.png").as_deref(), Some("assets/textures/a.png"));
        assert_eq!(user_member_name("textures/a.exe"), None);
        assert_eq!(user_member_name("fonts/a.ttf"), None);
    }

    #[test]
    fn packs_list_and_read_in_place() {
        let t = std::env::temp_dir().join(format!("fio-asset-index-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("assets/textures/loose")).unwrap();
        std::fs::write(t.join("assets/textures/loose/a.png"), b"loose").unwrap();
        let zip = fio_format::zip::build(&[
            ("textures/packed/b.png", b"packed", 8),
            ("textures/Loose/a.png", b"shadowed", 0),
            ("__MACOSX/x.png", b"junk", 0),
        ])
        .unwrap();
        std::fs::write(t.join("assets/mine.fiopak"), zip).unwrap();
        let idx = AssetIndex::scan(&t);
        assert_eq!(idx.user_packs(), ["mine.fiopak"]);
        // Case-sensitive like Python's asset_listdir: both spellings show.
        assert_eq!(idx.list_dir("assets/textures"), ["Loose", "loose", "packed"]);
        assert!(idx.is_dir("assets/textures/packed") && idx.is_dir("assets/textures/PACKED"));
        assert_eq!(idx.bytes("assets/textures/packed/b.png").as_deref(), Some(&b"packed"[..]));
        assert_eq!(idx.bytes("assets/textures/loose/a.png").as_deref(), Some(&b"loose"[..]));
        assert_eq!(idx.archive_name("assets/textures/packed/b.png"), Some("mine.fiopak"));
        assert_eq!(idx.archive_name("assets/textures/loose/a.png"), None);
        assert!(matches!(idx.stamp("assets/textures/packed/b.png"), Some(Stamp::Member { .. })));
        assert!(matches!(idx.stamp("assets/textures/loose/a.png"), Some(Stamp::File { .. })));
        assert_eq!(idx.stamp("assets/textures/none.png"), None);
        let packs = idx.pack_assets("assets/textures/");
        assert_eq!(packs, [("mine.fiopak".to_string(), vec!["assets/textures/Loose/a.png".to_string(), "assets/textures/packed/b.png".to_string()])]);
        assert!(!idx.stale());
        std::fs::remove_file(t.join("assets/mine.fiopak")).unwrap();
        assert!(idx.stale());
        let _ = std::fs::remove_dir_all(&t);
    }
}

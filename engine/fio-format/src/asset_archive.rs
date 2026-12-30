//! What an asset archive may hold, for every reader of `assets/`.
//!
//! Python reference: `engine/asset_archives.py` (`junk_member`,
//! `category_member`, `user_pack_paths`, `user_member_name`,
//! `user_pack_entries`, `_entries`, `set_package`).
//!
//! Three kinds of archive serve the paths loaders ask for
//! (`assets/textures/x.png`), after the loose file, in this order: the
//! built-in category archives (`assets/textures.fiopak`), end users' own
//! packs (any other `assets/*.fiopak`), and the game package being played
//! ([`set_package`]). [`mounted`] lists them and [`admit`] says which of an
//! archive's members count; a built-in archive holding anything it should
//! not is refused whole. Nothing is ever extracted, so a member's name is
//! only ever compared with, never used as a path.

use crate::zip::ZipEntry;
use std::path::{Path, PathBuf};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::RwLock;

/// `ASSET_CATEGORIES`, in search order.
pub const CATEGORIES: [&str; 7] = ["editor", "sprites", "textures", "models", "fonts", "music", "sounds"];
/// `USER_CATEGORIES`: what a user pack may hold.
pub const USER_CATEGORIES: [&str; 5] = ["textures", "models", "sounds", "music", "sprites"];
const ROOT_IMAGES: [&str; 11] = [".png", ".jpg", ".jpeg", ".gif", ".bmp", ".ico", ".icns", ".ppm", ".pbm", ".pgm", ".pnm"];
const DATA_SUFFIXES: [&str; 20] = [
    ".webp", ".tga", ".tif", ".tiff", ".dds", ".ktx", ".ktx2", ".ttf", ".otf", ".obj", ".mtl", ".glb", ".gltf", ".bin", ".json", ".txt",
    ".md", ".wav", ".ogg", ".mp3",
];
/// `MAX_ENTRY_BYTES`, `MAX_TOTAL_BYTES` (Python's is 512 MB), `MAX_ENTRIES`.
pub const MAX_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 10000;

/// `str.casefold()` for what asset names use, accents composed: a Mac may
/// write `é` as two characters where a map has one (Rust only).
pub fn casefold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let s: String = unicode_normalization::UnicodeNormalization::nfc(s).collect();
    let lower = s.to_lowercase();
    if lower.contains('ß') {
        lower.replace('ß', "ss")
    } else {
        lower
    }
}

/// `Path(member).suffix.lower()`.
pub fn suffix(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) if i > 0 && i + 1 < base.len() => base[i..].to_lowercase(),
        _ => String::new(),
    }
}

/// `junk_member`: what a desktop archiver adds, never an asset.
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

/// The version of the `.fiopak` archives Fio 4 writes; it reads that and later.
pub const FIOPAK_VERSION: i64 = 4;
/// The version of a world package with a game's own code
/// ([`crate::game_code`]), so that a Fio that cannot run it says that it left
/// something out; and the newest this Fio knows all of.
pub const CODE_VERSION: i64 = 5;
/// The comment of an archive of [`FIOPAK_VERSION`]. (A file in it would have
/// Python refuse a built-in one; it takes no notice of a comment.)
pub const MARK: &str = "fiopak 4";
/// The key of a `metadata.json` in the archive that says it as well: a world
/// package has both, a pack zipped by hand may have only this.
pub const FORMAT_KEY: &str = "fiopak_version";
/// The key naming the assets a world uses of those Fio ships
/// ([`crate::shipped`]), which are not in its package: `{path: checksum}`.
pub const SHIPPED_KEY: &str = "fio_assets";

/// The archive's version, if this Fio reads it: 4 or later (owner). One from
/// before is refused, and the error says so (Rust only).
pub fn readable<R: std::io::Read + std::io::Seek>(zip: &mut crate::zip::ZipArchive<R>) -> Result<i64, String> {
    let said = std::str::from_utf8(&zip.comment).ok().and_then(|c| c.trim().strip_prefix("fiopak ")?.trim().parse::<i64>().ok());
    let version = said.or_else(|| {
        // (A pack may be all in one folder.)
        let wrapped = || zip.entries().iter().find(|e| e.name.strip_suffix("/metadata.json").is_some_and(|d| !d.contains('/')));
        let entry = zip.entry("metadata.json").or_else(wrapped).filter(|e| e.file_size < 16 << 20)?.clone();
        let doc = fio_json::parse(&crate::fiopak::decode(&zip.read_entry(&entry).ok()?)).ok()?;
        doc.get(FORMAT_KEY)?.as_i64()
    });
    match version {
        Some(v) if v >= FIOPAK_VERSION => Ok(v),
        _ => Err(format!("It was made for an older Fio; this one reads .fiopak version {FIOPAK_VERSION} and later. Export the world again with Fio 4")),
    }
}

/// Which rules an archive is read by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// `assets/<category>.fiopak`.
    Category(&'static str),
    /// An end user's own pack.
    Pack,
    /// The game package being played: its `assets/...` members.
    Package,
}

/// An archive's usable members, `(asset path, index into entries)`, no asset
/// twice whatever its case, and how many others it holds (`_entries`,
/// `user_pack_entries`). The error is Python's message for one refused.
#[derive(Debug, Default, PartialEq)]
pub struct Admitted {
    pub members: Vec<(String, usize)>,
    pub skipped: usize,
}

pub(crate) fn symlink(e: &ZipEntry) -> bool {
    (e.external_attr >> 16) & 0o170000 == 0o120000
}

pub fn admit(entries: &[ZipEntry], kind: Kind) -> Result<Admitted, String> {
    let used = || entries.iter().enumerate().filter(|(_, e)| !e.name.ends_with('/') && !junk_member(&e.name));
    let mut out = Admitted::default();
    let mut total = 0u64;
    let mut add = |size: u64| {
        total = total.saturating_add(size);
        if total > MAX_TOTAL_BYTES {
            return Err("asset archive exceeds total size limit".to_string());
        }
        Ok(())
    };
    let mut seen = std::collections::HashSet::new();
    if kind != Kind::Package && used().count() > MAX_ENTRIES {
        return Err("too many asset entries".into());
    }
    for (i, e) in used() {
        match kind {
            Kind::Category(category) => {
                if !category_member(&e.orig_name, category) {
                    return Err(format!("invalid {category} asset path: {}", crate::pycompat::str_repr(&e.orig_name)));
                }
                if symlink(e) {
                    return Err("asset archive contains a symbolic link".into());
                }
                if !seen.insert(e.name.clone()) {
                    return Err("asset archive contains duplicate members".into());
                }
                if e.file_size > MAX_ENTRY_BYTES {
                    return Err("asset entry exceeds size limit".into());
                }
                add(e.file_size)?;
                out.members.push((e.name.clone(), i));
            }
            Kind::Pack => match user_member_name(&e.name) {
                Some(name) if !symlink(e) && e.file_size <= MAX_ENTRY_BYTES && !seen.contains(&casefold(&name)) => {
                    add(e.file_size)?;
                    seen.insert(casefold(&name));
                    out.members.push((name, i));
                }
                // (`pack_maps` reads them.)
                _ if crate::pack_maps::map_name(&e.name).is_some() => {}
                _ => out.skipped += 1,
            },
            // Checked as a whole when it was opened (`crate::package`); only
            // what lies under `assets/` is served, and the maps' pictures.
            Kind::Package => {
                if (e.name.starts_with("assets/") || crate::package::is_map_picture(&e.name)) && !symlink(e) && e.file_size <= MAX_ENTRY_BYTES && seen.insert(casefold(&e.name)) {
                    out.members.push((e.name.clone(), i));
                } else {
                    out.skipped += 1;
                }
            }
        }
    }
    Ok(out)
}

/// `user_pack_paths(<root>/assets)`: the `.fiopak` files that are not built-in
/// category archives, by case-folded name.
pub fn user_pack_paths(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(root.join("assets")) else { return Vec::new() };
    let mut out: Vec<(String, PathBuf)> = rd
        .flatten()
        .map(|e| e.path())
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?.to_string();
            let lower = name.to_lowercase();
            let builtin = CATEGORIES.iter().any(|c| lower == format!("{c}.fiopak"));
            (lower.ends_with(".fiopak") && lower != ".fiopak" && !builtin && archive_there(root, &name)).then(|| (casefold(&name), p))
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, p)| p).collect()
}

/// Whether the project has the archive `name`, and no link leads it out.
fn archive_there(root: &Path, name: &str) -> bool {
    crate::user_files::in_project(root, format!("assets/{name}")).is_file()
}

/// Every archive serving `root`'s assets, in search order.
pub fn mounted(root: &Path) -> Vec<(Kind, PathBuf)> {
    let assets = root.join("assets");
    let mut out: Vec<(Kind, PathBuf)> = CATEGORIES
        .iter()
        .filter(|c| archive_there(root, &format!("{c}.fiopak")))
        .map(|c| (Kind::Category(c), assets.join(format!("{c}.fiopak"))))
        .collect();
    out.extend(user_pack_paths(root).into_iter().map(|p| (Kind::Pack, p)));
    out.extend(package_for(root).map(|p| (Kind::Package, p)));
    out
}

/// A played package and the project it plays over.
struct Played {
    root: PathBuf,
    package: PathBuf,
    /// Its assets, case-folded.
    own: HashSet<String>,
}

impl Played {
    fn over(&self, root: &Path) -> bool {
        self.root == root || self.root == resolved(root)
    }
}

/// The played packages, one a project: two Fios in one process (a host and a
/// guest under test) have each their own. `ANY_OWN`: one has assets.
static PLAYED: RwLock<Vec<Played>> = RwLock::new(Vec::new());
static ANY_OWN: AtomicBool = AtomicBool::new(false);
static GENERATION: AtomicU64 = AtomicU64::new(0);

fn resolved(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// `set_package(path, names)`: serve a played game package's `assets/...`
/// members, read in place, to every reader of `root`'s assets, before
/// anything of the same name ([`is_own`]); `None` ends it.
pub fn set_package(root: &Path, package: Option<&Path>) {
    let (root, package) = (resolved(root), package.map(resolved));
    let mut all = PLAYED.write().unwrap_or_else(|e| e.into_inner());
    if all.iter().find(|p| p.root == root).map(|p| &p.package) == package.as_ref() {
        return;
    }
    all.retain(|p| p.root != root);
    if let Some(package) = package {
        let own = own_assets(&package).unwrap_or_default();
        all.push(Played { root, package, own });
    }
    ANY_OWN.store(all.iter().any(|p| !p.own.is_empty()), Ordering::Release);
    changed();
}

/// The `assets/...` members of the package at `package`, case-folded.
pub(crate) fn own_assets(package: &Path) -> Option<HashSet<String>> {
    let file = std::fs::File::open(package).ok()?;
    let zip = crate::zip::ZipArchive::new(std::io::BufReader::new(file)).ok()?;
    Some(admit(zip.entries(), Kind::Package).ok()?.members.iter().map(|(n, _)| casefold(n)).collect())
}

/// Whether `rel` is read from the package played over `root` before
/// anything else. All it holds is: it plays here as it did where it was
/// made, whatever this Fio has under the same names (Rust only; Python's
/// loose files come first).
pub fn is_own(root: &Path, rel: &str) -> bool {
    if !ANY_OWN.load(Ordering::Acquire) {
        return false;
    }
    let rel = casefold(rel);
    let all = PLAYED.read().unwrap_or_else(|e| e.into_inner());
    all.iter().any(|p| p.own.contains(&rel) && p.over(root))
}

/// The package played over `root`, if any.
pub fn package_for(root: &Path) -> Option<PathBuf> {
    let all = PLAYED.read().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|p| p.over(root)).map(|p| p.package.clone())
}

/// The set of archives changed: a reader holding an older [`generation`]
/// looks at the folder again (`refresh_asset_archives`).
pub fn changed() {
    GENERATION.fetch_add(1, Ordering::Release);
}

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host and a guest in one process: neither's package is the other's,
    /// and one that ends leaves the other's.
    #[test]
    fn each_project_has_its_own_package() {
        let (a, b) = (Path::new("/no such folder/a"), Path::new("/no such folder/b"));
        set_package(a, Some(Path::new("/no such folder/one.fiopak")));
        set_package(b, Some(Path::new("/no such folder/two.fiopak")));
        assert_eq!(package_for(a), Some(PathBuf::from("/no such folder/one.fiopak")));
        set_package(b, None);
        assert_eq!((package_for(a).is_some(), package_for(b)), (true, None));
        let was = generation();
        set_package(a, Some(Path::new("/no such folder/one.fiopak")));
        assert_eq!(generation(), was);
        set_package(a, None);
        assert_eq!(package_for(a), None);
    }
}

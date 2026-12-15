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
    /// Kept open: a read seeks to its member instead of reopening the file
    /// and parsing the central directory again.
    zip: ZipArchive<std::io::BufReader<std::fs::File>>,
    /// asset path -> archive member name.
    members: HashMap<String, String>,
    /// case-folded asset path -> asset path.
    folded: HashMap<String, String>,
}

/// The project's assets (`<root>/assets`).
pub struct Assets {
    root: PathBuf,
    archives: Option<Vec<Archive>>,
}

impl Assets {
    pub fn new(root: &Path) -> Assets {
        Assets {
            root: root.to_path_buf(),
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
/// from elsewhere, so: `$FIO_ROOT`, else the working directory when it
/// holds `assets/`, else its nearest ancestor that does, else the working
/// directory.
pub fn default_project_root() -> PathBuf {
    if let Some(root) = std::env::var_os("FIO_ROOT") {
        return PathBuf::from(root);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut dir: Option<&Path> = Some(&cwd);
    while let Some(d) = dir {
        if d.join("assets").is_dir() && d.join("maps").is_dir() {
            return d.to_path_buf();
        }
        dir = d.parent();
    }
    cwd
}

#[cfg(test)]
mod tests {
    use super::*;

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

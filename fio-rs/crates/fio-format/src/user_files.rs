//! Project files the user makes, where the project's own folder must not be
//! written: a built Fio (writing inside a signed `Fio.app` breaks its
//! signature, and a new build replaces the install) or a read-only
//! checkout. Collision files, GUIs, cutscenes and imported assets then go
//! under the user's data folder at the same project path
//! (`<user data>/assets/models/x.collision.json`), and every reader looks
//! there first.
//!
//! Python keeps settings, saves, autosaves and logs out of the install
//! (`editor/user_paths.py`) but wrote these into it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

static ANY: AtomicBool = AtomicBool::new(false);
static PLACE: RwLock<Option<(PathBuf, PathBuf)>> = RwLock::new(None);

/// Keep what is written for the project at `root` under `dir`; `None`: in
/// the project itself.
pub fn set(root: &Path, dir: Option<PathBuf>) {
    let real = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    ANY.store(dir.is_some(), Ordering::Release);
    *PLACE.write().unwrap_or_else(|e| e.into_inner()) = dir.map(|d| (real, d));
}

/// The user's folder for the project at `root`, if it has one.
pub fn dir(root: &Path) -> Option<PathBuf> {
    if !ANY.load(Ordering::Acquire) {
        return None;
    }
    let held = PLACE.read().unwrap_or_else(|e| e.into_inner());
    let (r, d) = held.as_ref()?;
    (r == root || root.canonicalize().is_ok_and(|x| x == *r)).then(|| d.clone())
}

/// The file a project path is read from: the user's own when there is one.
pub fn find(root: &Path, rel: impl AsRef<Path>) -> PathBuf {
    let rel = rel.as_ref();
    match dir(root).map(|d| d.join(rel)).filter(|p| p.is_file()) {
        Some(p) => p,
        None => root.join(rel),
    }
}

/// Where a project path is written.
pub fn to_write(root: &Path, rel: impl AsRef<Path>) -> PathBuf {
    dir(root).unwrap_or_else(|| root.to_path_buf()).join(rel)
}

/// The names in a project folder, the user's with the project's, sorted.
pub fn list(root: &Path, rel: &str) -> Vec<String> {
    let mut names = std::collections::BTreeSet::new();
    for folder in dir(root).into_iter().chain([root.to_path_buf()]) {
        let read = std::fs::read_dir(folder.join(rel)).into_iter().flatten().flatten();
        names.extend(read.filter_map(|e| e.file_name().into_string().ok()));
    }
    names.into_iter().collect()
}

/// A file somewhere on disk as a project path, when it is in the project or
/// the user's folder for it.
pub fn project_path(root: &Path, file: &Path) -> Option<String> {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let file = real(file);
    dir(root).into_iter().chain([root.to_path_buf()]).find_map(|base| {
        let rel = file.strip_prefix(real(&base)).ok()?;
        Some(rel.to_string_lossy().replace('\\', "/"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_users_file_comes_first() {
        let t = std::env::temp_dir().join(format!("fio-user-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (root, user) = (t.join("Fio.app/Contents/Resources"), t.join("user"));
        std::fs::create_dir_all(root.join("cutscenes")).unwrap();
        std::fs::create_dir_all(user.join("cutscenes")).unwrap();
        std::fs::write(root.join("cutscenes/a.json"), "shipped").unwrap();
        assert_eq!(to_write(&root, "cutscenes/a.json"), root.join("cutscenes/a.json"));
        set(&root, Some(user.clone()));
        assert_eq!(find(&root, "cutscenes/a.json"), root.join("cutscenes/a.json"));
        let mine = to_write(&root, "cutscenes/a.json");
        assert_eq!(mine, user.join("cutscenes/a.json"));
        std::fs::write(&mine, "mine").unwrap();
        std::fs::write(user.join("cutscenes/b.json"), "mine").unwrap();
        assert_eq!(find(&root, "cutscenes/a.json"), mine);
        assert_eq!(list(&root, "cutscenes"), ["a.json", "b.json"]);
        assert_eq!(project_path(&root, &mine).as_deref(), Some("cutscenes/a.json"));
        assert_eq!(project_path(&root, &t.join("x")), None);
        // Another project is not touched by it.
        assert_eq!(to_write(&t, "x"), t.join("x"));
        set(&root, None);
        std::fs::remove_dir_all(&t).unwrap();
    }
}

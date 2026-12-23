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
//!
//! A project path comes from a map, a model or a game's own code, which a
//! stranger may have written: one that leads out of the project
//! ([`inside`]) is never opened, not even to look whether it is there.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};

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

/// Whether a project path stays in its project, by its text alone: asking the
/// disk about `\\server\share` already calls that server, and tells it who
/// the user is. `/` and `\` both part folders, on every system.
pub fn inside(rel: &str) -> bool {
    inside_on(rel, cfg!(windows))
}

fn inside_on(rel: &str, windows: bool) -> bool {
    if rel.starts_with(['/', '\\']) || rel.contains('\0') {
        return false;
    }
    let mut depth = 0usize;
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => match depth.checked_sub(1) {
                Some(up) => depth = up,
                None => return false,
            },
            // (`C:x` is on another drive, `x.png:y` a hidden stream of x.png,
            // and Windows takes `.. ` for `..`.)
            _ if windows
                && (part.contains(':') || is_device(part) || part.trim_end_matches([' ', '.']).is_empty()) =>
            {
                return false
            }
            _ => depth += 1,
        }
    }
    true
}

/// A name Windows takes for a device in every folder, whatever its ending
/// (`CON`, `nul.png`, `COM1 .txt`): opening one may wait for ever.
pub fn is_device(name: &str) -> bool {
    let stem = name.split(['.', ':']).next().unwrap_or("").trim_end().to_ascii_uppercase();
    let digit = |n: &str| matches!(n, "\u{b9}" | "\u{b2}" | "\u{b3}") || (n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    let numbered = |of: &str| stem.strip_prefix(of).is_some_and(digit);
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT")
}

/// The project path `rel` if it may be used: one [`inside`] the project, or
/// a whole path to somewhere in it (or in the user's folder for it).
fn allowed(root: &Path, user: Option<&Path>, rel: &Path) -> bool {
    let Some(text) = rel.to_str() else { return false };
    inside(text)
        || [Some(root), user].into_iter().flatten().any(|base| {
            base.is_absolute() && rel.strip_prefix(base).is_ok_and(|r| r.to_str().is_some_and(inside))
        })
}

/// The refused paths, each with its project, and whether it was told of.
static REFUSED: Mutex<Vec<(PathBuf, String, bool)>> = Mutex::new(Vec::new());
/// No more are told of than this: a map may name any number.
const MOST_REFUSED: usize = 50;

fn refused() -> std::sync::MutexGuard<'static, Vec<(PathBuf, String, bool)>> {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The path given in place of a refused one: no system has such a file, and
/// none is asked for it.
fn refuse(root: &Path, rel: &Path) -> PathBuf {
    let mut held = refused();
    let name: String = rel.to_string_lossy().chars().filter(|c| !c.is_control()).take(200).collect();
    if held.len() < MOST_REFUSED && !held.iter().any(|(r, n, _)| r == root && *n == name) {
        held.push((root.to_path_buf(), name, false));
    }
    root.join("\0")
}

/// The paths refused in the project at `root` since the last call, to say so
/// in the console.
pub fn take_refused(root: &Path) -> Vec<String> {
    let mut held = refused();
    let new = held.iter_mut().filter(|(r, _, told)| !told && r == root);
    new.map(|(_, name, told)| {
        *told = true;
        name.clone()
    })
    .collect()
}

/// Tell of refused paths anew (another map is open).
pub fn forget_refused(root: &Path) {
    refused().retain(|(r, ..)| r != root);
}

/// `folder.join(name)` for a name out of a map or a file, when it stays in
/// `folder`; else a path that is no file's.
pub fn join(folder: &Path, name: impl AsRef<Path>) -> PathBuf {
    let name = name.as_ref();
    if allowed(folder, None, name) { folder.join(name) } else { refuse(folder, name) }
}

/// The file a project path is read from: the user's own when there is one.
pub fn find(root: &Path, rel: impl AsRef<Path>) -> PathBuf {
    let rel = rel.as_ref();
    if !allowed(root, dir(root).as_deref(), rel) {
        return refuse(root, rel);
    }
    match dir(root).map(|d| d.join(rel)).filter(|p| p.is_file()) {
        Some(p) => p,
        None => root.join(rel),
    }
}

/// Where a project path is written.
pub fn to_write(root: &Path, rel: impl AsRef<Path>) -> PathBuf {
    let (rel, user) = (rel.as_ref(), dir(root));
    if !allowed(root, user.as_deref(), rel) {
        return refuse(root, rel);
    }
    user.unwrap_or_else(|| root.to_path_buf()).join(rel)
}

/// The file at a path the user typed or chose: any on the computer.
pub fn chosen(root: &Path, path: &str) -> PathBuf {
    if inside(path) { find(root, path) } else { root.join(path) }
}

/// Where the user says to write: anywhere.
pub fn to_write_chosen(root: &Path, path: &str) -> PathBuf {
    if inside(path) { to_write(root, path) } else { root.join(path) }
}

/// The names in a project folder, the user's with the project's, sorted.
pub fn list(root: &Path, rel: &str) -> Vec<String> {
    let mut names = std::collections::BTreeSet::new();
    if !allowed(root, dir(root).as_deref(), Path::new(rel)) {
        refuse(root, Path::new(rel));
        return Vec::new();
    }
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
    fn a_path_out_of_the_project_is_known_by_its_text() {
        for (path, windows, unix) in [
            ("assets/textures/a.png", true, true),
            ("assets/a/../b.png", true, true),
            ("assets\\a\\..\\b.png", true, true),
            ("a/./b//c", true, true),
            ("", true, true),
            ("../a", false, false),
            ("a/../../b", false, false),
            ("a\\..\\..\\b", false, false),
            ("/etc/passwd", false, false),
            ("\\\\server\\share\\a.png", false, false),
            ("//server/share/a.png", false, false),
            ("\\\\?\\C:\\a", false, false),
            ("\\a", false, false),
            ("a\0b", false, false),
            ("C:\\a.png", false, true),
            ("C:a.png", false, true),
            ("a.png:hidden", false, true),
            ("assets/CON", false, true),
            ("assets/nul.png", false, true),
            ("com1 .txt/x", false, true),
            ("a/.. /.. /b", false, true),
            ("assets/console.png", true, true),
            ("assets/com10.png", true, true),
        ] {
            assert_eq!(inside_on(path, true), windows, "{path:?} on Windows");
            assert_eq!(inside_on(path, false), unix, "{path:?} elsewhere");
        }
    }

    #[test]
    fn nothing_outside_the_project_is_found_written_or_listed() {
        let t = std::env::temp_dir().join(format!("fio-outside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let root = t.join("project");
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(t.join("secret.txt"), "x").unwrap();
        std::fs::write(root.join("assets/a.txt"), "x").unwrap();
        let out = t.join("secret.txt");
        for bad in ["../secret.txt", "assets/../../secret.txt", out.to_str().unwrap()] {
            assert!(!find(&root, bad).is_file(), "{bad}");
            assert!(std::fs::write(to_write(&root, bad), "changed").is_err(), "{bad}");
            assert!(!join(&root, bad).exists(), "{bad}");
        }
        assert!(list(&root, "..").is_empty() && list(&root, t.to_str().unwrap()).is_empty());
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "x");
        // The whole path to one of its own files is the project's too.
        let whole = root.join("assets/a.txt");
        assert_eq!(find(&root, &whole), whole);
        assert_eq!(find(&root, "assets/../assets/a.txt").canonicalize().unwrap(), whole.canonicalize().unwrap());
        assert!(!find(&root, root.join("../secret.txt")).is_file());
        assert!(take_refused(&root).iter().any(|p| p == "../secret.txt"));
        std::fs::remove_dir_all(&t).unwrap();
    }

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

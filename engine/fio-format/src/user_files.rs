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
//! ([`inside`]) is never opened, not even to look whether it is there, and
//! neither is one that a link in the project leads out ([`leads_out`]).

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

/// The folders of a project that may themselves be links to anywhere: a
/// person keeps a big one on another disk. (One in a stranger's project is
/// no different to look at.)
const MAY_BE_A_LINK: [&str; 4] = ["assets", "maps", "cutscenes", "navigation"];
/// Links followed one after another: more are a ring.
const MOST_LINKS: usize = 40;

/// A folder's path as people write it: `\\?\C:\x` is `C:\x` on Windows, and
/// macOS's own links are always there (`/private/var/x` is `/var/x`).
fn plain(p: PathBuf) -> PathBuf {
    if cfg!(windows) { plain_windows(p) } else if cfg!(target_os = "macos") { plain_mac(p) } else { p }
}

fn plain_windows(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(s) if !s.starts_with("UNC") => PathBuf::from(s),
        _ => p,
    }
}

fn plain_mac(p: PathBuf) -> PathBuf {
    match p.strip_prefix("/private") {
        Ok(rest) if ["var", "tmp", "etc"].iter().any(|d| rest.starts_with(d)) => Path::new("/").join(rest),
        _ => p,
    }
}

/// Whether a link (or a Windows junction) on the way leads the project path
/// `rel` out of the project at `root`. The project's own folder may be a
/// link, and so may [`MAY_BE_A_LINK`]: then what is in the folder it leads
/// to is the project's. Any other link has to stay in the project. What a
/// link says is read, and where it leads not asked: that may be another
/// computer, which is then told who the user is.
fn leads_out(root: &Path, rel: &Path) -> bool {
    use std::collections::VecDeque;
    use std::ffi::OsString;
    let parts = |p: &Path| -> VecDeque<OsString> {
        let text = p.to_string_lossy();
        // (A map's `\` parts folders on every system; see `inside`.)
        text.split(if cfg!(windows) { &['/', '\\'][..] } else { &['/'][..] }).filter(|s| !s.is_empty() && *s != ".").map(OsString::from).collect()
    };
    let real = |p: &Path| p.canonicalize().map(plain).ok();
    let at = |way: &[OsString]| way.iter().fold(root.to_path_buf(), |p, s| p.join(s));
    let link = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink());
    let (mut todo, mut way, mut links) = (parts(rel), Vec::<OsString>::new(), 0);
    // Whether `way` begins with a folder that is a link itself.
    let mut linked = false;
    while let Some(part) = todo.pop_front() {
        if part == ".." {
            way.pop();
            if way.is_empty() && linked {
                return true;
            }
            continue;
        }
        way.push(part);
        let here = at(&way);
        if !link(&here) {
            if way.len() == 1 {
                linked = false;
            }
            continue;
        }
        if way.len() == 1 && !todo.is_empty() && MAY_BE_A_LINK.iter().any(|n| way[0] == *n) {
            linked = true;
            continue;
        }
        links += 1;
        let Ok(target) = std::fs::read_link(&here).map(plain) else { return true };
        if links > MOST_LINKS {
            return true;
        }
        let mut next = if target.is_absolute() {
            let folder = linked.then(|| at(&way[..1])).and_then(|p| real(&p));
            let bases = [Some(plain(root.to_path_buf())), real(root)].into_iter().flatten();
            if let Some(rest) = folder.and_then(|f| target.strip_prefix(f).ok().map(parts)) {
                way.truncate(1);
                rest
            } else if let Some(rest) = bases.into_iter().find_map(|b| target.strip_prefix(b).ok().map(parts)) {
                way.clear();
                linked = false;
                rest
            } else {
                return true;
            }
        } else if target.has_root() || matches!(target.components().next(), Some(std::path::Component::Prefix(_))) {
            return true;
        } else {
            way.pop();
            parts(&target)
        };
        // (Out of the project by its text.)
        let mut depth = way.len();
        for p in &next {
            match (p == "..", depth) {
                (true, 0) => return true,
                (true, _) => depth -= 1,
                _ => depth += 1,
            }
        }
        next.append(&mut todo);
        todo = next;
    }
    false
}

/// `rel` ([`allowed`]) in the project itself; refused when a link leads it
/// out.
fn own(root: &Path, rel: &Path) -> PathBuf {
    let below = if rel.is_absolute() { rel.strip_prefix(root).ok() } else { Some(rel) };
    if below.is_some_and(|b| leads_out(root, b)) { refuse(root, rel) } else { root.join(rel) }
}

/// The project's own file at `rel`, not looked for in the user's folder.
pub fn in_project(root: &Path, rel: impl AsRef<Path>) -> PathBuf {
    let rel = rel.as_ref();
    if allowed(root, None, rel) { own(root, rel) } else { refuse(root, rel) }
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
        None => own(root, rel),
    }
}

/// The project of a map that is not in the one at `root` (nor among the
/// user's own files for it): the folder its `maps` folder is in, as for a
/// game's own code. `None`: it is in it, or a map by itself.
pub fn other_project(root: &Path, map: &Path) -> Option<PathBuf> {
    let maps = map.ancestors().skip(1).find(|d| d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("maps")))?;
    let known = [Some(root.to_path_buf()), dir(root)].into_iter().flatten().any(|d| crate::package::inside(map, &d));
    maps.parent().filter(|p| !known && !p.as_os_str().is_empty()).map(Path::to_path_buf)
}

/// Where a project path is written.
pub fn to_write(root: &Path, rel: impl AsRef<Path>) -> PathBuf {
    let (rel, user) = (rel.as_ref(), dir(root));
    if !allowed(root, user.as_deref(), rel) {
        return refuse(root, rel);
    }
    match user {
        Some(user) => user.join(rel),
        None => own(root, rel),
    }
}

/// The file at a path the user typed or chose: any on the computer.
pub fn chosen(root: &Path, path: &str) -> PathBuf {
    if inside(path) { find(root, path) } else { root.join(path) }
}

/// Where the user says to write: anywhere.
pub fn to_write_chosen(root: &Path, path: &str) -> PathBuf {
    if inside(path) { to_write(root, path) } else { root.join(path) }
}

/// Whether an entry of the project folder `rel` is one to list: a linked
/// folder is only right under a top folder (`assets/textures`), so that one
/// that leads back up is not walked round and round.
pub fn listed(rel: &str, entry: &std::fs::DirEntry) -> bool {
    !rel.trim_end_matches('/').contains('/') || !entry.file_type().is_ok_and(|t| t.is_symlink()) || !entry.path().is_dir()
}

/// The names in a project folder, the user's with the project's, sorted.
pub fn list(root: &Path, rel: &str) -> Vec<String> {
    let mut names = std::collections::BTreeSet::new();
    if !allowed(root, dir(root).as_deref(), Path::new(rel)) {
        refuse(root, Path::new(rel));
        return Vec::new();
    }
    for folder in dir(root).map(|d| d.join(rel)).into_iter().chain([own(root, Path::new(rel))]) {
        let read = std::fs::read_dir(folder).into_iter().flatten().flatten();
        names.extend(read.filter(|e| listed(rel, e)).filter_map(|e| e.file_name().into_string().ok()));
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

/// `text`, which may be a stranger's (an object's name, a file's), as it is
/// written to the terminal: nothing in it moves the cursor, changes the
/// colours or passes for a line of Fio's own.
pub fn said(text: &str) -> String {
    let odd = |c: char| c.is_control() || matches!(c, '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let mut out = String::new();
    for c in text.chars().take(1000) {
        match odd(c) {
            true => out.extend(c.escape_default()),
            false => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_does_nothing_to_the_terminal() {
        for name in ["Light_1", "caf\u{e9} 'x' \"y\" \\", "\u{6F22}\u{5B57}"] {
            assert_eq!(super::said(name), name);
        }
        assert_eq!(super::said("a\u{1b}[2J\nb\u{9b}\u{202E}"), r"a\u{1b}[2J\nb\u{9b}\u{202e}");
        assert_eq!(super::said(&"x".repeat(5000)).len(), 1000);
    }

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
    fn a_folder_has_one_name() {
        for (is, plain) in [("/private/var/x", "/var/x"), ("/private/tmp", "/tmp"), ("/private/variety/x", "/private/variety/x"), ("/private/x", "/private/x"), ("/var/x", "/var/x")] {
            assert_eq!(plain_mac(is.into()), Path::new(plain));
        }
        assert_eq!(plain_windows(r"\\?\C:\x".into()), Path::new(r"C:\x"));
        assert_eq!(plain_windows(r"\\?\UNC\a\b".into()), Path::new(r"\\?\UNC\a\b"));
    }

    /// A project a stranger packed with links, and one whose owner keeps the
    /// whole of it, or its assets, elsewhere.
    #[cfg(unix)]
    #[test]
    fn links_lead_nowhere_but_the_persons_own_folders_may_be_links() {
        use std::os::unix::fs::symlink;
        let t = std::env::temp_dir().join(format!("fio-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let root = t.join("project");
        for d in ["project/assets/a", "project/cutscenes", "mine", "disk/b"] {
            std::fs::create_dir_all(t.join(d)).unwrap();
        }
        let is = |root: &Path, rel: &str| (find(root, rel).is_file(), to_write(root, rel).is_file(), in_project(root, rel).is_file());
        let (yes, no) = ((true, true, true), (false, false, false));
        std::fs::write(t.join("mine/x.png"), "x").unwrap();
        std::fs::write(root.join("assets/a/x.png"), "x").unwrap();
        let link = |to: &str, at: &str| symlink(to, root.join(at)).unwrap();
        // Out: a file, a folder, by a whole path, by way of another link.
        link("../../mine/x.png", "assets/file.png");
        link("../../mine", "assets/folder");
        link(t.join("mine").to_str().unwrap(), "assets/whole");
        link("folder/x.png", "assets/twice.png");
        link("../assets/file.png", "cutscenes/c.json");
        link("ring", "assets/ring");
        link("../mine/x.png", "x.png");
        link("../mine", "other");
        for out in ["assets/file.png", "assets/folder/x.png", "assets/whole/x.png", "assets/twice.png", "cutscenes/c.json", "assets/ring", "x.png", "other/x.png", "assets/a/../folder/x.png"] {
            assert_eq!(is(&root, out), no, "{out}");
        }
        link("../../mine/p.zip", "assets/p.fiopak");
        std::fs::write(t.join("mine/p.zip"), "x").unwrap();
        std::fs::write(root.join("assets/q.fiopak"), "x").unwrap();
        assert_eq!(crate::asset_archive::mounted(&root).len(), 1);
        assert!(list(&root, "assets/folder").is_empty());
        assert!(take_refused(&root).iter().any(|p| p == "assets/folder/x.png"));
        // In it: they are followed.
        link("a/x.png", "assets/same.png");
        link("../assets/a", "cutscenes/a");
        link(root.join("assets/a").to_str().unwrap(), "assets/b");
        for within in ["assets/a/x.png", "assets/same.png", "cutscenes/a/x.png", "assets/b/x.png"] {
            assert_eq!(is(&root, within), yes, "{within}");
        }
        // One that leads back up is walked once.
        link(".", "assets/round");
        assert!(list(&root, "assets").contains(&"round".to_string()));
        assert!(!list(&root, "assets/round").contains(&"round".to_string()));
        // The whole project is a link.
        symlink(&root, t.join("link")).unwrap();
        assert_eq!(is(&t.join("link"), "assets/b/x.png"), yes);
        assert_eq!(is(&t.join("link"), "assets/file.png"), no);
        // The assets folder is.
        let second = t.join("second");
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(t.join("disk/b/x.png"), "x").unwrap();
        symlink("../disk", second.join("assets")).unwrap();
        symlink("b/x.png", t.join("disk/y.png")).unwrap();
        symlink(t.join("disk/b"), t.join("disk/c")).unwrap();
        symlink("../mine/x.png", t.join("disk/out.png")).unwrap();
        for within in ["assets/b/x.png", "assets/y.png", "assets/c/x.png"] {
            assert_eq!(is(&second, within), yes, "{within}");
        }
        assert_eq!(is(&second, "assets/out.png"), no);
        assert_eq!(list(&second, "assets/b"), ["x.png"]);
        std::fs::remove_dir_all(&t).unwrap();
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

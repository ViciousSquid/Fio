//! Autosave (`MainWindow.setup_autosave`, `_write_autosave`,
//! `_autosave_path`): while the map has unsaved changes a copy of it is
//! written beside the maps every few minutes, by a thread of its own. The
//! map's own file and its unsaved flag are left alone. Its navigation is
//! written with it, under the copy's name, so that opening the copy finds it. The app's side is
//! `autosave_ui.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use fio_json::{Map, Value};

use crate::settings::{get_ini, parse_bool};
use crate::user_paths;

/// `[Editor] autosave_enabled` / `autosave_interval` (minutes): how often,
/// or `None` for never.
pub fn interval(ini: &str) -> Option<Duration> {
    let on = get_ini(ini, "Editor", "autosave_enabled").and_then(|v| parse_bool(&v)).unwrap_or(true);
    // The file is hand-editable: no less than a minute, no more than an hour.
    let minutes = get_ini(ini, "Editor", "autosave_interval").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(10).clamp(1, 60);
    on.then(|| Duration::from_secs(minutes as u64 * 60))
}

/// Where a map is autosaved: `<name>-<key>_autosave.json` in `dir`. The key
/// tells apart maps of one name: a hash of the full path, or `untitled` (when
/// this editor started, and its process) for a map with no file.
pub fn path(dir: &Path, map: Option<&Path>, untitled: &str) -> PathBuf {
    let (base, key) = match map {
        Some(p) => {
            let full = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
            let mut full = tidy(&full).to_string_lossy().into_owned();
            if cfg!(windows) {
                full = full.replace('/', "\\").to_lowercase();
            }
            let hash = fio_format::savegame::sha1(full.as_bytes());
            let key: String = hash[..4].iter().map(|b| format!("{b:02x}")).collect();
            (p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), key)
        }
        None => ("untitled".into(), untitled.into()),
    };
    dir.join(format!("{base}-{key}_autosave.json"))
}

/// `os.path.normpath` of an absolute path: `a/../b` is `b`.
fn tidy(p: &Path) -> PathBuf {
    use std::path::Component as C;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            C::CurDir => {}
            C::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// The untitled map's key: `20261222-041618-1234`.
pub fn untitled_key(now: std::time::SystemTime) -> String {
    let t = crate::local_time::local(now);
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}-{}", t.year, t.month, t.day, t.hour, t.minute, t.second, std::process::id())
}

/// Write `level` to `path`, minified, its paint file beside it. No backup:
/// an autosave is a copy already.
pub fn write(path: &Path, level: &Map) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let (text, stamps) = fio_format::fileio::map_texts(level, true)?;
    fio_format::fileio::commit_map_texts(path, &text, stamps.as_ref()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

/// The navigation of an autosaved map: `None` when it has none.
pub struct Beside {
    pub root: PathBuf,
    pub nav: Option<Arc<fio_nav::Navigation>>,
}

impl Beside {
    /// Write it for the autosave at `map`: `navigation/<its name>.json`,
    /// never the map's own file.
    fn write(&self, map: &Path) -> Result<(), String> {
        let doc = match &self.nav {
            Some(nav) => nav.clone(),
            // What an earlier autosave had is not this one's.
            None if matches!(fio_nav::load(&self.root, map), Ok(None)) => return Ok(()),
            None => Arc::default(),
        };
        fio_nav::save(&self.root, map, &doc).map(|_| ())
    }
}

/// Write a map and what goes beside it. (`None`: its navigation could not
/// be read, so nothing is known of it.)
pub fn write_all(path: &Path, level: &Map, beside: Option<&Beside>) -> Result<(), String> {
    write(path, level)?;
    beside.map_or(Ok(()), |b| b.write(path))
}

type Job = (PathBuf, Map, Option<Beside>);

/// The folder autosaves go in: the project's `maps`, or the user's.
pub fn folder(root: &Path) -> PathBuf {
    user_paths::maps_dir(root)
}

type Done = (PathBuf, Result<(), String>);

/// The thread that writes autosaves, one after another in the order taken
/// (so an older one is never put over a newer), and when the next is due.
#[derive(Default)]
pub struct Autosave {
    /// `[Editor] autosave_*`, read at launch and when Settings are saved.
    pub every: Option<Duration>,
    /// Since when the map has had changes no autosave holds.
    waiting: Option<Instant>,
    /// What the last autosave held (the caller's word for the map's state).
    saved: Option<(u64, u64)>,
    writer: Option<(Sender<Job>, Receiver<Done>)>,
    /// Writes not yet heard of.
    busy: usize,
    untitled: Option<String>,
}

impl Autosave {
    /// Whether an autosave is due. `modified`: the map's state when it has
    /// unsaved changes. The time runs from the first change on.
    pub fn due(&mut self, modified: Option<(u64, u64)>, now: Instant) -> bool {
        let (Some(every), Some(state)) = (self.every, modified) else {
            self.waiting = None;
            return false;
        };
        if self.saved == Some(state) {
            self.waiting = None;
            return false;
        }
        if now.duration_since(*self.waiting.get_or_insert(now)) < every {
            return false;
        }
        self.saved = Some(state);
        self.waiting = None;
        true
    }

    /// How long until the next one is due: when to wake for it.
    pub fn next(&self, now: Instant) -> Option<Duration> {
        Some((self.waiting? + self.every?).saturating_duration_since(now))
    }

    /// Another map is open: nothing of it is autosaved.
    pub fn map_changed(&mut self) {
        (self.waiting, self.saved) = (None, None);
    }

    /// Where `map` goes ([`path`]).
    pub fn path(&mut self, root: &Path, map: Option<&Path>) -> PathBuf {
        let key = self.untitled.get_or_insert_with(|| untitled_key(std::time::SystemTime::now()));
        path(&folder(root), map, key)
    }

    /// Encode and write `level`, and its navigation, on the autosave thread.
    pub fn queue(&mut self, path: PathBuf, level: Value, beside: Option<Beside>) {
        let Value::Object(level) = level else { return };
        let (send, _) = self.writer.get_or_insert_with(|| {
            let (send, jobs) = channel::<Job>();
            let (said, done) = channel();
            std::thread::Builder::new()
                .name("fio-autosave".into())
                .spawn(move || {
                    for (path, level, beside) in jobs {
                        let result = write_all(&path, &level, beside.as_ref());
                        if said.send((path, result)).is_err() {
                            break;
                        }
                    }
                })
                .expect("autosave thread");
            (send, done)
        });
        if send.send((path, level, beside)).is_ok() {
            self.busy += 1;
        }
    }

    /// The writes finished since last asked; waiting up to `wait` for those
    /// still going (0: not at all).
    pub fn finished(&mut self, wait: Duration) -> Vec<Done> {
        let mut out = Vec::new();
        let Some((_, done)) = &self.writer else { return out };
        let end = Instant::now() + wait;
        while self.busy > 0 {
            match done.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(d) => out.push(d),
                Err(_) => break,
            }
            self.busy -= 1;
        }
        out
    }

    pub fn busy(&self) -> bool {
        self.busy > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_say_how_often() {
        assert_eq!(interval(""), Some(Duration::from_secs(600)));
        assert_eq!(interval("[Editor]\nautosave_interval = 0\n"), Some(Duration::from_secs(60)));
        assert_eq!(interval("[Editor]\nautosave_interval = 500\n"), Some(Duration::from_secs(3600)));
        assert_eq!(interval("[Editor]\nautosave_enabled = False\n"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_maps_file_is_named_as_python_names_it() {
        // hashlib.sha1(b'/w/maps/a/level.json').hexdigest()[:8]
        let p = path(Path::new("/w/maps"), Some(Path::new("/w/maps/b/../a/level.json")), "x");
        assert_eq!(p, Path::new("/w/maps/level-bf03f0a1_autosave.json"));
        assert_eq!(path(Path::new("/w/maps"), None, "20261222-041618-7"), Path::new("/w/maps/untitled-20261222-041618-7_autosave.json"));
    }

    #[test]
    fn it_runs_from_the_first_change_and_rests_when_nothing_changed_since() {
        let mut a = Autosave { every: Some(Duration::from_secs(60)), ..Default::default() };
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        assert!(!a.due(None, at(0)));
        assert_eq!(a.next(at(0)), None);
        // An hour idle, then an edit: not at once, a minute later.
        assert!(!a.due(Some((1, 0)), at(3600)));
        assert_eq!(a.next(at(3610)), Some(Duration::from_secs(50)));
        assert!(a.due(Some((2, 0)), at(3660)));
        assert!(!a.due(Some((2, 0)), at(7200)));
        assert_eq!(a.next(at(7200)), None);
        assert!(!a.due(Some((3, 0)), at(7201)));
        assert!(a.due(Some((3, 0)), at(7261)));
        // Off, or saved.
        a.every = None;
        assert!(!a.due(Some((9, 0)), at(9000)));
    }

    #[test]
    fn a_background_write_makes_a_map_that_opens() {
        let dir = std::env::temp_dir().join(format!("fio-autosave-{}", std::process::id()));
        let file = dir.join("maps/x_autosave.json");
        let mut a = Autosave::default();
        let level = fio_json::parse(r#"{"version": 1, "brushes": [], "things": []}"#).unwrap();
        a.queue(file.clone(), level.clone(), None);
        let done = a.finished(Duration::from_secs(20));
        assert_eq!(done, vec![(file.clone(), Ok(()))]);
        assert!(!a.busy());
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.trim().contains('\n'));
        assert_eq!(fio_json::parse(&text).unwrap(), level);
        // A folder where the file should be: said, not lost.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir_all(&file).unwrap();
        a.queue(file.clone(), level, None);
        assert!(a.finished(Duration::from_secs(20))[0].1.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

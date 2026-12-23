//! A game's own code (`game/game.wasm`), from its file to Play (Rust only).
//!
//! It is only ever the open package's, or that of the project the open map
//! is in ([`project_of`]): never one lying about in Fio's own folders, or in
//! an asset pack. It is read when Play needs it, compiled once, and used
//! again by the next Play and the next world ([`Cache`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use fio_format::package_session::PackageSession;
use fio_game::{Event, Game, Hit, Host, API_VERSION, CODE_PATH};

/// What is said of a game that has some.
pub const SAYS: &str =
    "This game has its own code. Fio runs it in a sandbox: it can't read your files, use the internet, or run other programs.";
/// The same over the game itself, where a line is 50 characters.
pub const SAYS_SHORT: &str = "This game has its own code, kept in a sandbox";

/// Compiled code: each call is the game anew, not started.
pub type Make = Box<dyn FnMut() -> Result<Box<dyn Game>, String> + Send>;

/// Compile `bytes` for as many Plays as there will be.
pub fn compile(bytes: &[u8]) -> Result<Make, String> {
    // MERGE: sandbox. With its `fresh` (a new instance of the same module):
    //     let made = fio_game::Sandbox::new(bytes)?;
    //     Ok(Box::new(move || Ok(Box::new(made.fresh()?) as Box<dyn Game>)))
    let _ = bytes;
    Err("this Fio has no sandbox to run it in".into())
}

/// The game in `bytes`, not started.
pub fn load(bytes: &[u8]) -> Result<Box<dyn Game>, String> {
    compile(bytes)?()
}

/// Whose code it is.
#[derive(Clone, Debug)]
pub enum Home {
    Package(Arc<PackageSession>),
    /// A project's folder.
    Project(PathBuf),
}

impl PartialEq for Home {
    fn eq(&self, other: &Home) -> bool {
        match (self, other) {
            (Home::Package(a), Home::Package(b)) => Arc::ptr_eq(a, b),
            (Home::Project(a), Home::Project(b)) => a == b,
            _ => false,
        }
    }
}

/// The project the map at `map` is in: `root` for one in it, else the folder
/// its `maps` folder is in. None: no project (a map by itself), or what a
/// built Fio (`packaged`) is shipped with.
pub fn project_of(root: &Path, map: &Path, packaged: bool) -> Option<PathBuf> {
    if fio_format::package::inside(map, root) {
        return (!packaged).then(|| root.to_path_buf());
    }
    let maps = map.ancestors().skip(1).find(|d| d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("maps")))?;
    let project = maps.parent()?;
    // (Fio's own folder is not one to look in from outside either.)
    (!packaged || !fio_format::package::inside(project, root)).then(|| project.to_path_buf())
}

impl Home {
    /// Whether it has code at all; its bytes when it has.
    pub fn size(&self) -> Option<u64> {
        match self {
            Home::Package(p) => p.code.as_ref().map(|c| c.bytes.len() as u64),
            Home::Project(dir) => std::fs::metadata(dir.join(CODE_PATH)).ok().filter(|m| m.is_file()).map(|m| m.len()),
        }
    }

    /// The code itself. A package's was checked when it was opened.
    pub fn read(&self) -> Result<Option<Arc<[u8]>>, String> {
        match self {
            Home::Package(p) => Ok(p.code.as_ref().map(|c| c.bytes.clone())),
            Home::Project(dir) => Ok(fio_format::game_code::of_project(dir)?.map(Arc::from)),
        }
    }

    /// Changes when a project's code is built again.
    fn stamp(&self) -> Option<(u64, SystemTime)> {
        let Home::Project(dir) = self else { return None };
        let m = std::fs::metadata(dir.join(CODE_PATH)).ok()?;
        Some((m.len(), m.modified().ok()?))
    }
}

type Compile = Arc<dyn Fn(&[u8]) -> Result<Make, String> + Send + Sync>;

struct Held {
    home: Home,
    stamp: Option<(u64, SystemTime)>,
    made: Result<Make, String>,
}

/// The code of the game being played or made, compiled: one, kept until
/// another is wanted. Its copies are the same cache, for a worker to fill.
#[derive(Clone)]
pub struct Cache {
    compile: Compile,
    held: Arc<Mutex<Option<Held>>>,
}

impl Default for Cache {
    fn default() -> Self {
        Cache::with(compile)
    }
}

impl Cache {
    pub fn with(compile: impl Fn(&[u8]) -> Result<Make, String> + Send + Sync + 'static) -> Cache {
        Cache { compile: Arc::new(compile), held: Default::default() }
    }

    /// Whether [`Cache::game`] would have to compile now (or wait for who is).
    pub fn slow(&self, home: &Home) -> bool {
        let there = |h: &Option<Held>| h.as_ref().is_some_and(|h| h.home == *home && h.stamp == home.stamp());
        home.size().is_some() && !self.held.try_lock().is_ok_and(|h| there(&h))
    }

    /// Compile `home`'s code, unless it is.
    pub fn prepare(&self, home: &Home) {
        let _ = self.within(home, |_| Ok(()));
    }

    /// Whether `home`'s code, if it has any, would run here; the error says
    /// why not.
    pub fn check(&self, home: &Home) -> Result<(), String> {
        self.game(home).map(drop)
    }

    /// The game of `home`, not started; None: it has no code.
    pub fn game(&self, home: &Home) -> Result<Option<Box<dyn Game>>, String> {
        self.within(home, |make| make())
    }

    fn within<T>(&self, home: &Home, then: impl FnOnce(&mut Make) -> Result<T, String>) -> Result<Option<T>, String> {
        if home.size().is_none() {
            return Ok(None);
        }
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let stamp = home.stamp();
        if !held.as_ref().is_some_and(|h| h.home == *home && h.stamp == stamp) {
            let made = match home {
                Home::Package(p) if p.code.as_ref().is_some_and(|c| c.api > i64::from(API_VERSION)) => Err("it was made for a newer Fio".into()),
                _ => match home.read() {
                    Ok(Some(code)) => (self.compile)(&code),
                    Ok(None) => return Ok(None),
                    Err(e) => Err(e),
                },
            };
            *held = Some(Held { home: home.clone(), stamp, made });
        }
        match held.as_mut().map(|h| &mut h.made) {
            Some(Ok(make)) => then(make).map(Some),
            Some(Err(e)) => Err(e.clone()),
            None => Ok(None),
        }
    }
}

/// A game gone on to its next world: what it saved in the one before is
/// given back to it as soon as it has started there.
pub struct Carried {
    game: Box<dyn Game>,
    state: Option<Vec<u8>>,
}

impl Carried {
    pub fn new(game: Box<dyn Game>, state: Vec<u8>) -> Carried {
        Carried { game, state: Some(state) }
    }
}

impl Game for Carried {
    fn start(&mut self, host: &mut dyn Host) {
        self.game.start(host);
        if let Some(state) = self.state.take().filter(|_| self.game.running()) {
            self.game.load(host, &state);
        }
    }
    fn tick(&mut self, host: &mut dyn Host, dt: f64) {
        self.game.tick(host, dt);
    }
    fn event(&mut self, host: &mut dyn Host, event: &Event) {
        self.game.event(host, event);
    }
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        self.game.before_hit(hit)
    }
    fn minds_hits(&self) -> bool {
        self.game.minds_hits()
    }
    fn save(&mut self) -> Vec<u8> {
        // (Not started here yet: as it left the last world.)
        self.state.clone().unwrap_or_else(|| self.game.save())
    }
    fn load(&mut self, host: &mut dyn Host, state: &[u8]) {
        // A saved game's state takes the place of what was carried.
        self.state = None;
        self.game.load(host, state);
    }
    fn take_fault(&mut self) -> Option<String> {
        self.game.take_fault()
    }
    fn running(&self) -> bool {
        self.game.running()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_maps_project_is_where_its_maps_folder_is() {
        let dir = std::env::temp_dir().join(format!("fio-project-of-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["Fio/maps", "Fio/assets/maps", "mine/maps/deep"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let root = dir.join("Fio");
        let of = |map: &str, packaged| project_of(&root, &dir.join(map), packaged);
        assert_eq!(of("Fio/maps/a.json", false), Some(root.clone()));
        assert_eq!(of("mine/maps/deep/a.json", false), Some(dir.join("mine")));
        assert_eq!(of("mine/a.json", false), None);
        // In Fio's assets it is still the project's, not the folder's.
        assert_eq!(of("Fio/assets/maps/a.json", false), Some(root.clone()));
        // A built Fio's own folder is no project; the user's are.
        for shipped in ["Fio/maps/a.json", "Fio/assets/maps/a.json"] {
            assert_eq!(of(shipped, true), None);
        }
        assert_eq!(of("mine/maps/a.json", true), Some(dir.join("mine")));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

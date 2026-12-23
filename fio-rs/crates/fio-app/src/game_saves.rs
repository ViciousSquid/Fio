//! The saves of a whole game (Rust only): what a map's logic or the game's
//! own code saves in one of its worlds, it finds in all of them.
//!
//! A game is the open package, or a project with code of its own
//! (`game/game.wasm`); a map by itself keeps to its own slots, as before
//! (`savegame_ui.rs`). Its slots are `game-<title>-<hash>-<name>.fiosave`:
//! the hash is of a package's title and author, so an updated game still has
//! its saves, or of a project's folder. No other part has a `-` before the
//! name's, so no slot of one game is ever another's.
//!
//! A save says which of the game's worlds it was made in, and that is gone
//! to; one made in no world of this game is refused.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fio_format::package::inside;
use fio_format::package_session::{member_name, PackageSession};
use fio_json::{Map, Value};

use crate::loading::Source;
use crate::App;

/// How many saves a game's own menu may keep.
pub(crate) const MAX_GAME_SAVES: usize = 32;

pub(crate) enum Game {
    Package(Arc<PackageSession>),
    /// A project's folder.
    Project(PathBuf),
}

/// The project the map at `map` is in: `root`, or the folder its `maps`
/// folder is in. (Not what a built Fio is shipped with.)
fn project_of(root: &Path, map: &Path, packaged: bool) -> Option<PathBuf> {
    if inside(map, root) {
        return (!packaged).then(|| root.to_path_buf());
    }
    let maps = map.ancestors().skip(1).find(|d| d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("maps")))?;
    let project = maps.parent()?;
    (!packaged || !inside(project, root)).then(|| project.to_path_buf())
}

/// `text` as part of a file's name: letters, digits, `_` and what `also`
/// has, at most `most` bytes.
fn safe(text: &str, also: &str, most: usize) -> String {
    let mut out = String::new();
    for c in text.trim().chars() {
        let c = if c.is_alphanumeric() || also.contains(c) { c } else { '_' };
        if out.len() + c.len_utf8() > most {
            break;
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// A slot's name, made safe.
pub(crate) fn slot_name(name: &str) -> String {
    let name = safe(name, "- _", 120);
    if name.is_empty() { crate::savegame_ui::QUICKSAVE_NAME.into() } else { name }
}

fn prefix(title: &str, of: &str) -> String {
    let hash = fio_sim::sha256::sha256_hex(of.as_bytes());
    format!("game-{}-{}-", safe(title, "", 60), &hash[..8])
}

impl Game {
    /// What the names of its saves begin with.
    pub(crate) fn prefix(&self) -> String {
        match self {
            Game::Package(p) => prefix(&p.title, &format!("{}\0{}", p.title.trim(), p.author.trim())),
            Game::Project(dir) => {
                let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
                let name = dir.file_name().unwrap_or_default().to_string_lossy();
                prefix(&name, &dir.to_string_lossy())
            }
        }
    }

    /// The world of it a save calls `name` ([`App::world_name`]).
    pub(crate) fn world(&self, name: &str) -> Option<Source> {
        let name = member_name(name).filter(|n| n.to_lowercase().ends_with(".json"))?;
        [format!("maps/{name}"), name].into_iter().find_map(|rel| match self {
            Game::Package(p) => p.member(&rel).map(|m| Source::Package(p.clone(), m)),
            Game::Project(dir) => Some(dir.join(rel)).filter(|f| f.is_file() && inside(f, dir)).map(Source::File),
        })
    }
}

/// `path` in a game's folder as its saves call it: from `maps`, if in it.
fn from_maps(path: &str) -> String {
    let maps = path.get(..5).filter(|p| p.eq_ignore_ascii_case("maps/"));
    maps.map_or(path, |_| &path[5..]).to_string()
}

impl App {
    /// The game the open world is one of, if it is one.
    pub(crate) fn game(&self) -> Option<Game> {
        if let Some(p) = &self.package {
            return Some(Game::Package(p.clone()));
        }
        let dir = project_of(&self.root, self.ed.path.as_deref()?, fio_app::user_paths::is_packaged())?;
        dir.join(fio_game::CODE_PATH).is_file().then_some(Game::Project(dir))
    }

    /// What a save calls the open world: its map's file name, "" if it has
    /// none; in a game, with the folders below `maps` it is in.
    pub(crate) fn world_name(&self) -> String {
        let file = self.ed.path.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match self.game() {
            Some(Game::Package(_)) if file.is_empty() => self.saves.world.as_deref().map(from_maps).unwrap_or_default(),
            Some(Game::Project(dir)) => {
                let real = |p: &Path| std::fs::canonicalize(p).ok();
                let path = self.ed.path.as_deref().and_then(real);
                let rel = path.zip(real(&dir)).and_then(|(p, d)| Some(p.strip_prefix(d).ok()?.to_path_buf()));
                let parts = |p: PathBuf| p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                rel.map_or(file, |p| from_maps(&parts(p)))
            }
            _ => file,
        }
    }

    /// Whether `source` is the open world.
    pub(crate) fn is_open_world(&self, source: &Source) -> bool {
        let real = |p: &Path| std::fs::canonicalize(p).ok();
        match source {
            Source::File(p) => self.ed.path.as_deref().is_some_and(|open| real(open) == real(p)),
            Source::Package(p, member) => {
                let open = self.package.as_ref().is_some_and(|open| Arc::ptr_eq(open, p));
                open && self.ed.path.is_none() && self.saves.world.as_ref() == Some(member)
            }
        }
    }

    /// Whether a save kept under a map's own name was made in the open
    /// world: such a name is any map's that is called the same. Half of what
    /// is in it is here, by UUID. (A save of changes says itself what it is
    /// to be laid on.)
    pub(crate) fn made_here(&self, save: &Map) -> bool {
        let Some(level) = save.get("level") else { return true };
        let list = |key: &str| level.get(key).and_then(Value::as_array).into_iter().flatten();
        let ids = list("brushes").map(|b| b.get("id")).chain(list("things").map(|t| t.get("properties")?.get("id")));
        let ids: Vec<&str> = ids.filter_map(|id| id?.as_str()).filter(|id| fio_format::ids::is_official(id)).collect();
        let here = ids.iter().filter(|id| self.ed.world.lookup_id(id).is_some()).count();
        here * 2 >= ids.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_and_no_game_can_reach_another() {
        assert_eq!(slot_name(" My save-1 "), "My save-1");
        assert_eq!(slot_name("a:b*c.."), "a_b_c__");
        assert_eq!(slot_name("  "), "quicksave");
        assert_eq!(slot_name(&"é".repeat(200)).len(), 120);
        let a = prefix("Lost Hills", "Lost Hills\0Ann");
        assert!(a.starts_with("game-Lost_Hills-") && a.len() == "game-Lost_Hills-".len() + 9, "{a}");
        assert_ne!(a, prefix("Lost Hills", "Lost Hills\0Bob"));
        // A title that is another's whole prefix.
        assert!(!prefix(&a[5..], "x").starts_with(&a));
    }

    #[test]
    fn a_project_is_where_the_maps_folder_is() {
        let dir = std::env::temp_dir().join(format!("fio-game-of-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Fio/maps")).unwrap();
        std::fs::create_dir_all(dir.join("mine/maps/deep")).unwrap();
        let of = |map: &str, packaged| project_of(&dir.join("Fio"), &dir.join(map), packaged);
        assert_eq!(of("Fio/maps/a.json", false), Some(dir.join("Fio")));
        assert_eq!(of("Fio/maps/a.json", true), None);
        assert_eq!(of("mine/maps/deep/a.json", true), Some(dir.join("mine")));
        assert_eq!(of("mine/a.json", false), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

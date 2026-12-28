//! What is kept from one session to the next, all of it one way: stores, each
//! in a file of its own in the folder `persistence`, named by a UUID.
//!
//! - **LogicStates with `persistent` ticked.** The file has the UUID of the
//!   LogicState that made it, and says of which store it is: whoever has that
//!   store's name, in whichever world, finds it there. One whose store has no
//!   name keeps to its own file.
//! - **What a game remembers** ([`REMEMBERED`]): the text its code gave
//!   `remember` (the minds of its bots) and how busy the ways of its maps
//!   are, where a mesh keeps a heat map.
//!
//! A game's files are in a folder of its own there, `game-<title>-<hash>`;
//! those of maps that are of no game lie in `persistence` itself.
//!
//! The files are read as Play begins, and written when it ends, when a game
//! is saved and when Fio closes; nothing is looked at in between. In the
//! editor LogicStates have no part in it while **Restore the world when
//! leaving Play** is on: every Play begins as authored. A saved game takes
//! the files along ([`put_in`]) and loading it puts the stores back.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fio_format::ids::{is_official, OsUuids, UuidSource};
use fio_json::{Map, Value};
use fio_logic::store::store_name_of;
use fio_logic::values::{load_store, save_store};
use fio_logic::{StateMap, StateValue};
use fio_nav::Navigation;
use fio_sim::index::KeptStores;
use fio_world::{Kind, World};

use crate::App;

/// The property.
pub(crate) const PERSISTENT: &str = "persistent";
/// The UUID of the store a game's own memory is: of no LogicState.
pub(crate) const REMEMBERED: &str = "b0750000-0000-4000-8000-000000000001";
/// Where a save has them, in `runtime` / `rust`.
const IN_A_SAVE: &str = "persistence";
/// No such file is longer: 256 KB of a game's, and its maps' heat.
const MOST_BYTES: u64 = 32 << 20;
/// No link is hotter ([`fio_nav::heat`] halves them from there).
const HOTTEST: i64 = 4_000;

/// Whose values they are.
#[derive(Clone, Debug, PartialEq)]
enum Of {
    /// Every LogicState's of this store name.
    Store(String),
    /// Those of the LogicState with this UUID, whose store has no name.
    State(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Kept {
    /// Its file's name: a UUID.
    id: String,
    of: Of,
    values: StateMap,
}

impl Kept {
    /// What makes no sense is no store: it begins again.
    fn from_json(id: &str, all: &Value) -> Option<Kept> {
        let text = |key: &str| Some(all.get(key)?.as_str()?.to_string());
        let of = match (text("store"), text("state")) {
            (Some(name), _) if !name.is_empty() => Of::Store(name),
            (_, Some(id)) => Of::State(id),
            _ => return None,
        };
        let values = all.get("values").filter(|v| v.as_object().is_some())?;
        Some(Kept {
            id: Some(id).filter(|id| is_official(id))?.into(),
            of,
            values: load_store(values),
        })
    }

    fn to_json(&self) -> Value {
        let mut all = Map::new();
        all.insert("version", Value::Int(1));
        let (key, of) = match &self.of {
            Of::Store(name) => ("store", name),
            Of::State(id) => ("state", id),
        };
        all.insert(key, Value::Str(of.clone()));
        all.insert("values", Value::Object(save_store(&self.values)));
        Value::Object(all)
    }

    fn read(file: &Path) -> Option<Kept> {
        let id = file.file_name()?.to_str()?.strip_suffix(".json")?;
        let small = std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() <= MOST_BYTES);
        let bytes = std::fs::read(file).ok().filter(|_| small)?;
        Kept::from_json(id, &fio_json::parse_bytes(&bytes).ok()?)
    }

    fn write(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let text = fio_json::dumps_indent(&self.to_json(), 1);
        let file = dir.join(format!("{}.json", self.id));
        fio_format::fileio::atomic_output(&file, |f| f.write_all(text.as_bytes()))
    }
}

/// Every store kept in `dir`, by its file's name.
fn all_in(dir: &Path) -> Vec<Kept> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<Kept> = files.filter_map(|f| Kept::read(&f.path())).collect();
    all.sort_by(|a, b| a.id.cmp(&b.id));
    all
}

/// The files of `dir`, into the save being written.
pub(crate) fn put_in(save: &mut Map, dir: &Path) {
    let all: Vec<(String, Value)> = all_in(dir)
        .into_iter()
        .map(|k| (k.id.clone(), k.to_json()))
        .collect();
    let mut at = Some(save).filter(|_| !all.is_empty());
    for key in ["runtime", fio_sim::savegame::RUST_KEY] {
        at = at.and_then(|m| m.get_mut(key)?.as_object_mut());
    }
    if let Some(rust) = at {
        rust.insert(IN_A_SAVE, Value::Object(all.into_iter().collect()));
    }
}

/// What [`put_in`] put into the save whose `runtime` this is.
pub(crate) fn in_save(runtime: &Map) -> Option<Value> {
    let rust = runtime.get(fio_sim::savegame::RUST_KEY)?;
    rust.get(IN_A_SAVE).cloned()
}

/// What the LogicStates of a world say about being kept.
struct Said {
    /// By store name: one that is ticked speaks for all of that name.
    names: HashMap<String, bool>,
    /// Each that is ticked, in the world's order: its UUID and store.
    ticked: Vec<(String, String)>,
}

impl Said {
    fn by(world: &World) -> Said {
        let mut said = Said {
            names: HashMap::new(),
            ticked: Vec::new(),
        };
        for r in world.things.of_kind(Kind::LogicState) {
            let props = &world.things.props[r];
            let Some(ticked) = props.get(PERSISTENT).map(fio_json::Value::truthy) else {
                continue;
            };
            let name = store_name_of(props);
            if !name.is_empty() {
                *said.names.entry(name.clone()).or_default() |= ticked;
            }
            if ticked {
                said.ticked.push((world.things.ids[r].to_string(), name));
            }
        }
        said
    }

    /// Whether this world has a part in it: a store does unless its box was
    /// cleared here.
    fn takes(&self, of: &Of) -> bool {
        match of {
            Of::Store(name) => self.names.get(name) != Some(&false),
            Of::State(id) => self.ticked.iter().any(|(t, s)| t == id && s.is_empty()),
        }
    }
}

fn now_of<'a>(now: &'a KeptStores, of: &Of) -> Option<&'a StateMap> {
    match of {
        Of::Store(name) => now.registry.get(name),
        Of::State(id) => now.own.get(id),
    }
}

/// A name for the file of a LogicState: its UUID, unless another store's
/// file is called that (it was made before the LogicState changed stores).
fn file_for(kept: &[Kept], id: &str) -> String {
    let free = is_official(id) && kept.iter().all(|k| k.id != id);
    Some(id.to_string())
        .filter(|_| free)
        .unwrap_or_else(|| OsUuids.uuid4())
}

/// `kept` as the stores are `now`; which of them are new or have changed.
fn note(kept: &mut Vec<Kept>, said: &Said, now: &KeptStores) -> Vec<usize> {
    let mut changed = Vec::new();
    for (i, k) in kept.iter_mut().enumerate() {
        let values = now_of(now, &k.of).filter(|v| **v != k.values && said.takes(&k.of));
        if let Some(values) = values {
            k.values = values.clone();
            changed.push(i);
        }
    }
    for (id, name) in &said.ticked {
        let of = match name.is_empty() {
            true => Of::State(id.clone()),
            false => Of::Store(name.clone()),
        };
        if kept.iter().any(|k| k.of == of) {
            continue;
        }
        if let Some(values) = now_of(now, &of).cloned() {
            let id = file_for(kept, id);
            changed.push(kept.len());
            kept.push(Kept { id, of, values });
        }
    }
    changed
}

/// By the map's name, then by the link's UUID.
type Heats = BTreeMap<String, BTreeMap<String, u32>>;

/// What a game remembers, as it is worked with.
#[derive(Debug, Default, PartialEq)]
struct Memory {
    said: String,
    heat: Heats,
}

impl Memory {
    /// What makes no sense is left out: a game begins again, not less.
    fn of(values: &StateMap) -> Memory {
        let text = |key| match values.get(key) {
            Some(StateValue::Str(s)) => s.as_str(),
            _ => "",
        };
        let heat = fio_json::parse(text("heat")).unwrap_or(Value::Null);
        Memory {
            said: text("remembered").into(),
            heat: heats(&heat),
        }
    }

    fn values(&self) -> StateMap {
        let mut heat = Map::new();
        for (map, links) in &self.heat {
            let mut to = Map::new();
            for (id, n) in links {
                to.insert(id.as_str(), Value::Int(i64::from(*n)));
            }
            heat.insert(map.as_str(), Value::Object(to));
        }
        let mut all = StateMap::new();
        let heat = fio_json::dumps_compact(&Value::Object(heat));
        // (In the order of a file, which is by name.)
        all.insert("heat", StateValue::Str(heat));
        all.insert("remembered", StateValue::Str(self.said.clone()));
        all
    }

    /// From a file as it was before there was `persistence`.
    fn before(file: &Path) -> Option<Memory> {
        let small = std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() <= MOST_BYTES);
        let bytes = small.then(|| std::fs::read(file).ok()).flatten()?;
        let had = fio_json::parse_bytes(&bytes).ok()?;
        let said = match had.get("remembered")? {
            Value::Str(s) => s.to_string(),
            all => fio_json::dumps_compact(all),
        };
        let heat = had.get("heat").map(heats).unwrap_or_default();
        Some(Memory { said, heat })
    }

    fn read(file: &Path) -> Memory {
        let kept = Kept::read(file).map(|k| k.values);
        Memory::of(&kept.unwrap_or_default())
    }
}

fn heats(maps: &Value) -> Heats {
    let links = |v: &Value| -> Option<BTreeMap<String, u32>> {
        let of = |(id, n): (_, &Value)| {
            let n = n.as_i64().filter(|n| (1..=HOTTEST).contains(n))?;
            Some((String::from(id), n as u32))
        };
        let links = v.as_object()?.iter();
        Some(links.filter_map(|(k, n)| of((k.as_str(), n))).collect())
    };
    let maps = maps.as_object().into_iter().flat_map(Map::iter);
    maps.filter_map(|(m, v)| Some((m.as_str().to_string(), links(v)?)))
        .collect()
}

/// What the game of `file` had Fio remember, if that is JSON.
pub(crate) fn said_in(file: &Path) -> Option<Value> {
    fio_json::parse(&Memory::read(file).said).ok()
}

/// The file of a game that remembers `said`, whose folder is `dir`.
#[cfg(test)]
pub(crate) fn remember(dir: &Path, said: &str) {
    let memory = Memory {
        said: said.into(),
        ..Memory::default()
    };
    memory_file(&memory).write(dir).unwrap();
}

fn memory_file(memory: &Memory) -> Kept {
    Kept {
        id: REMEMBERED.into(),
        of: Of::State(REMEMBERED.into()),
        values: memory.values(),
    }
}

/// How warm it is in all.
fn sum(nav: &Navigation) -> u64 {
    let links = nav.meshes.iter().flat_map(|m| &m.links);
    links.map(|l| u64::from(l.heat)).sum()
}

/// What is known after a play that began with `had`: what it came back with,
/// unless that is less than half (which is what counting afresh from the top
/// leaves), for then an older saved game was loaded.
pub(crate) fn warmer(had: Option<&Arc<Navigation>>, now: Arc<Navigation>) -> Arc<Navigation> {
    match had {
        Some(had) if sum(&now) * 2 < sum(had) => had.clone(),
        _ => now,
    }
}

impl App {
    /// The folder of what is kept for the open world.
    fn persistence_here(&self) -> PathBuf {
        let all = fio_app::user_paths::persistence_dir(&self.root);
        match self.game() {
            Some(game) => all.join(game.prefix().trim_end_matches('-')),
            None => all,
        }
    }

    fn keep(&mut self, dir: &Path, kept: &Kept) {
        if let Err(e) = kept.write(dir) {
            let file = dir.join(format!("{}.json", kept.id));
            let what = format!("This could not be kept ({}): {e}", file.display());
            self.log("Error", what);
        }
    }

    /// Play is about to begin: the stores it begins with.
    pub(crate) fn persistence_to_play(&mut self) {
        // (Who joined somebody's game plays in the host's world.)
        let part = self.package.is_some() || !self.ui.settings.prefs.restore_world;
        self.persistent = (part && !self.joined()).then(|| all_in(&self.persistence_here()));
        let Some(kept) = &self.persistent else { return };
        let said = Said::by(&self.ed.world);
        let mut here = kept.iter().filter(|k| said.takes(&k.of)).peekable();
        if here.peek().is_none() {
            return;
        }
        let stores = self.next_stores.take();
        let mut stores = stores.unwrap_or_else(|| self.stores.clone());
        for k in here {
            match &k.of {
                Of::Store(name) => stores.registry.set(name, k.values.clone()),
                Of::State(id) => {
                    stores.own.insert(id.clone(), k.values.clone());
                }
            }
        }
        self.next_stores = Some(stores);
    }

    /// The stores as they are, if this Play has a part in it.
    pub(crate) fn persistence_now(&self) -> Option<KeptStores> {
        let s = self.session.as_ref().filter(|_| self.persistent.is_some());
        Some(s?.kept_stores(&self.ed.world))
    }

    /// What changed is written.
    pub(crate) fn persistence_from_play(&mut self, now: Option<KeptStores>) {
        let Some((now, mut kept)) = now.zip(self.persistent.take()) else {
            return;
        };
        let changed = note(&mut kept, &Said::by(&self.ed.world), &now);
        if !changed.is_empty() {
            let dir = self.persistence_here();
            changed.iter().for_each(|&i| self.keep(&dir, &kept[i]));
        }
        self.persistent = Some(kept);
    }

    /// A game is saved: the files are written, and where the save finds them.
    pub(crate) fn persistence_for_save(&mut self) -> Option<PathBuf> {
        let now = self.persistence_now()?;
        self.persistence_from_play(Some(now));
        Some(self.persistence_here())
    }

    /// A saved game has been put back, with these stores ([`in_save`]):
    /// they are again what they were when it was made, those of other worlds too.
    /// What the bots have learned since is not unlearned.
    pub(crate) fn persistence_from_save(&mut self, saved: Option<Value>) {
        let saved = saved.as_ref().and_then(Value::as_object);
        let Some((saved, mut kept)) = saved.zip(self.persistent.take()) else {
            return;
        };
        let (dir, said) = (self.persistence_here(), Said::by(&self.ed.world));
        for (id, v) in saved.iter() {
            let Some(mut was) = Kept::from_json(id.as_str(), v) else {
                continue;
            };
            let at = kept.iter().position(|k| k.of == was.of);
            if at.is_some() && was.id == REMEMBERED {
                continue;
            }
            if let (Of::Store(name), true) = (&was.of, said.takes(&was.of)) {
                if let Some(s) = self.session.as_mut() {
                    s.set_store(name, was.values.clone());
                }
            }
            match at {
                Some(i) if kept[i].values == was.values => continue,
                Some(i) => {
                    was.id.clone_from(&kept[i].id);
                    kept[i] = was.clone();
                }
                None => {
                    was.id = file_for(&kept, &was.id);
                    kept.push(was.clone());
                }
            }
            self.keep(&dir, &was);
        }
        self.persistent = Some(kept);
    }

    /// The file of what the open game remembers.
    pub(crate) fn memory_file(&self) -> Option<PathBuf> {
        self.game()?;
        Some(self.persistence_here().join(format!("{REMEMBERED}.json")))
    }

    /// The open map, as its game's memory calls it.
    fn memory_map(&self) -> Option<String> {
        self.package.as_ref()?;
        Some(self.nav_map_key()?.to_string_lossy().replace('\\', "/"))
    }

    /// The memory of a game that was last played before there was
    /// `persistence` moves there.
    fn memory_moves_in(&mut self, file: &Path) {
        let Some(game) = self.game().filter(|_| !file.exists()) else {
            return;
        };
        let saves = fio_app::user_paths::saves_dir(&self.root);
        let old = saves.join(format!("{}memory.json", game.prefix()));
        let Some((memory, dir)) = Memory::before(&old).zip(file.parent()) else {
            return;
        };
        if memory_file(&memory).write(dir).is_ok() {
            let _ = std::fs::remove_file(old);
        }
    }

    /// Play begins, and its navigation is not given to it yet.
    pub(crate) fn memory_to_play(&mut self) {
        let Some(file) = self.memory_file() else {
            return;
        };
        self.memory_moves_in(&file);
        let had = Memory::read(&file);
        if let Some(s) = self.session.as_mut() {
            s.set_game_memory(&had.said);
        }
        // (One that was played since Fio started is known already.)
        let Some((place, map)) = self.nav_map_key().zip(self.memory_map()) else {
            return;
        };
        let known = self.ui.nav.heat.contains_key(&place);
        let Some(links) = had.heat.get(&map).filter(|_| !known) else {
            return;
        };
        let mut nav = (*self.nav_doc()).clone();
        let meshes = nav.meshes.iter_mut().filter(|m| m.learns);
        for l in meshes.flat_map(|m| &mut m.links) {
            l.heat = links.get(l.id.as_str()).copied().unwrap_or(0);
        }
        self.ui.nav.heat.insert(place, Arc::new(nav));
    }

    /// Play is over, and what came of its navigation is noted.
    pub(crate) fn memory_from_play(&mut self, said: Option<Arc<str>>) {
        let Some(file) = self.memory_file() else {
            return;
        };
        let mut memory = Memory::read(&file);
        let was = (memory.said.clone(), memory.heat.clone());
        if let Some(said) = said {
            memory.said = said.to_string();
        }
        let known = self.nav_map_key().and_then(|p| self.ui.nav.heat.get(&p));
        if let Some((map, nav)) = self.memory_map().zip(known) {
            let meshes = nav.meshes.iter().filter(|m| m.learns);
            let links = meshes.flat_map(|m| &m.links).filter(|l| l.heat > 0);
            let warm = links.map(|l| (l.id.clone(), l.heat));
            memory.heat.insert(map, warm.collect());
        }
        if (&was.0, &was.1) != (&memory.said, &memory.heat) {
            if let Some(dir) = file.parent() {
                self.keep(dir, &memory_file(&memory));
            }
        }
    }

    /// Fio closes while a game is played.
    pub(crate) fn persistence_at_close(&mut self) {
        let now = self.persistence_now();
        self.persistence_from_play(now);
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let said = s.take_game_memory();
        let had = s.take_nav();
        self.nav_stuck_in(had.stuck);
        if let Some(heat) = had.heat {
            self.nav_warmed(heat);
        }
        self.memory_from_play(said);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_is_read_as_it_was_written_and_nonsense_is_none() {
        let dir = std::env::temp_dir().join(format!("fio-memory-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join(format!("{REMEMBERED}.json"));
        assert_eq!(Memory::read(&file), Memory::default());
        let links = BTreeMap::from([("0b7e".to_string(), 7)]);
        for said in ["won\t3\n\"é\"", r#"{"a":{"b":1}}"#, "[1]", "{\"a\": "] {
            let memory = Memory {
                said: said.into(),
                heat: BTreeMap::from([("maps/a.json".into(), links.clone())]),
            };
            memory_file(&memory).write(&dir).unwrap();
            assert_eq!(Memory::read(&file), memory);
            assert_eq!(all_in(&dir), [memory_file(&memory)]);
        }
        let odd = r#"{"a": 1, "b": {"x": -1, "y": 1e300, "z": 5}}"#;
        let had = heats(&fio_json::parse(odd).unwrap());
        assert_eq!((had.len(), had["b"].len()), (1, 1));
        for odd in ["", "[]", "{\"values\": {}}", "{\"state\": \"x\"}", "\u{0}"] {
            std::fs::write(&file, odd).unwrap();
            assert_eq!(Memory::read(&file), Memory::default());
            assert!(all_in(&dir).is_empty(), "{odd}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A save is somebody else's: no name in it leads out of the folder.
    #[test]
    fn a_file_is_called_by_a_uuid_alone() {
        let all = fio_json::parse(r#"{"store": "s", "values": {"a": 1}}"#).unwrap();
        for id in ["../x", "x", "", "0B750000-0000-4000-8000-000000000001"] {
            assert_eq!(Kept::from_json(id, &all), None, "{id}");
        }
        assert!(Kept::from_json(REMEMBERED, &all).is_some());
        assert!(is_official(&file_for(&[], "t-1")));
    }
}

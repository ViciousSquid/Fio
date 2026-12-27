//! What a game remembers from one play to the next (Rust only): the text its
//! code gave `remember`, and how busy the ways of its maps are, where a mesh
//! keeps a heat map. A map that is being made keeps its heat in its own
//! navigation; a package cannot be written to, so its heat is here.
//!
//! A text that is a JSON object is kept as one, so that the file can be read:
//! the game is given the same JSON, though its spaces may be others. What of
//! it are minds, Debug > Bot Brains shows (`minds_ui.rs`).
//!
//! One file a game, beside its saves and named as they are:
//! `game-<title>-<hash>-memory.json`. To have a game forget, delete it. It is
//! read when Play begins and written when Play ends or Fio is closed.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use fio_app::user_paths::saves_dir;
use fio_json::{Map, Value};
use fio_nav::Navigation;

use crate::App;

/// No such file is longer: 256 KB of the game's, and the maps' heat.
const MOST_BYTES: u64 = 32 << 20;
/// No link is hotter ([`fio_nav::heat`] halves them from there).
const HOTTEST: i64 = 4_000;

/// By the map's name, then by the link's UUID.
type Heats = BTreeMap<String, BTreeMap<String, u32>>;

#[derive(Debug, Default, PartialEq)]
struct Memory {
    said: String,
    heat: Heats,
}

impl Memory {
    /// What makes no sense is left out: a game begins again, not less.
    fn read(file: &std::path::Path) -> Memory {
        let small = std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() <= MOST_BYTES);
        let bytes = small.then(|| std::fs::read(file).ok()).flatten();
        let had = bytes.and_then(|b| fio_json::parse_bytes(&b).ok());
        let Some(had) = had.as_ref().and_then(Value::as_object) else {
            return Memory::default();
        };
        let said = match had.get("remembered") {
            Some(Value::Str(s)) => s.to_string(),
            Some(all @ Value::Object(_)) => fio_json::dumps_compact(all),
            _ => String::new(),
        };
        let maps = had.get("heat").and_then(Value::as_object);
        let links = |v: &Value| -> Option<BTreeMap<String, u32>> {
            let of = |(id, n): (_, &Value)| {
                let n = n.as_i64().filter(|n| (1..=HOTTEST).contains(n))?;
                Some((String::from(id), n as u32))
            };
            let links = v.as_object()?.iter();
            Some(links.filter_map(|(k, n)| of((k.as_str(), n))).collect())
        };
        let maps = maps.into_iter().flat_map(Map::iter);
        Memory {
            said,
            heat: maps.filter_map(|(m, v)| Some((m.as_str().to_string(), links(v)?))).collect(),
        }
    }

    fn write(&self, file: &std::path::Path) -> std::io::Result<()> {
        let mut heat = Map::new();
        for (map, links) in &self.heat {
            let mut to = Map::new();
            for (id, n) in links {
                to.insert(id.as_str(), Value::Int(i64::from(*n)));
            }
            heat.insert(map.as_str(), Value::Object(to));
        }
        let mut all = Map::new();
        all.insert("version", Value::Int(1));
        let said = fio_json::parse(&self.said).ok().filter(|v| v.as_object().is_some());
        all.insert("remembered", said.unwrap_or_else(|| Value::Str(self.said.as_str().into())));
        all.insert("heat", Value::Object(heat));
        let text = fio_json::dumps_indent(&Value::Object(all), 1);
        fio_format::fileio::atomic_output(file, |f| f.write_all(text.as_bytes()))
    }
}

/// What the game of `file` had Fio remember, if that is JSON.
pub(crate) fn said_in(file: &std::path::Path) -> Option<Value> {
    fio_json::parse(&Memory::read(file).said).ok()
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
    pub(crate) fn memory_file(&self) -> Option<PathBuf> {
        let game = self.game()?;
        Some(saves_dir(&self.root).join(format!("{}memory.json", game.prefix())))
    }

    /// The open map, as its game's memory calls it.
    fn memory_map(&self) -> Option<String> {
        self.package.as_ref()?;
        Some(self.nav_map_key()?.to_string_lossy().replace('\\', "/"))
    }

    /// Play begins, and its navigation is not given to it yet.
    pub(crate) fn memory_to_play(&mut self) {
        let Some(file) = self.memory_file() else { return };
        let had = Memory::read(&file);
        if let Some(s) = self.session.as_mut() {
            s.set_game_memory(&had.said);
        }
        // (One that was played since Fio started is known already.)
        let Some((place, map)) = self.nav_map_key().zip(self.memory_map()) else { return };
        let Some(links) = had.heat.get(&map).filter(|_| !self.ui.nav.heat.contains_key(&place)) else { return };
        let mut nav = (*self.nav_doc()).clone();
        for l in nav.meshes.iter_mut().filter(|m| m.learns).flat_map(|m| &mut m.links) {
            l.heat = links.get(l.id.as_str()).copied().unwrap_or(0);
        }
        self.ui.nav.heat.insert(place, Arc::new(nav));
    }

    /// Play is over, and what came of its navigation is noted.
    pub(crate) fn memory_from_play(&mut self, said: Option<Arc<str>>) {
        let Some(file) = self.memory_file() else { return };
        let mut memory = Memory::read(&file);
        let was = (memory.said.clone(), memory.heat.clone());
        if let Some(said) = said {
            memory.said = said.to_string();
        }
        let known = self.nav_map_key().and_then(|p| self.ui.nav.heat.get(&p));
        if let Some((map, nav)) = self.memory_map().zip(known) {
            let links = nav.meshes.iter().filter(|m| m.learns).flat_map(|m| &m.links);
            let warm = links.filter(|l| l.heat > 0).map(|l| (l.id.clone(), l.heat));
            memory.heat.insert(map, warm.collect());
        }
        if was != (memory.said.clone(), memory.heat.clone()) {
            if let Err(e) = memory.write(&file) {
                self.log("Error", format!("What the game learned could not be kept ({}): {e}", file.display()));
            }
        }
    }

    /// Fio closes while a game is played.
    pub(crate) fn memory_at_close(&mut self) {
        let Some(s) = self.session.as_mut() else { return };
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
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("game-x-memory.json");
        assert_eq!(Memory::read(&file), Memory::default());
        let links = BTreeMap::from([("0b7e".to_string(), 7)]);
        let memory = Memory {
            said: "won\t3\n\"é\"".into(),
            heat: BTreeMap::from([("maps/a.json".into(), links)]),
        };
        memory.write(&file).unwrap();
        assert_eq!(Memory::read(&file), memory);
        // JSON is kept as JSON; what only looks like it, as it is.
        for (said, kept) in [(r#"{"a":{"b":1}}"#, "\"b\": 1"), ("[1]", "\"[1]\""), ("{\"a\": ", "\"{\\\"a\\\": \"")] {
            let memory = Memory { said: said.into(), ..Memory::default() };
            memory.write(&file).unwrap();
            assert!(std::fs::read_to_string(&file).unwrap().contains(kept), "{said}");
            assert_eq!(Memory::read(&file), memory);
        }
        std::fs::write(&file, r#"{"remembered": 4, "heat": {"a": 1, "b": {"x": -1, "y": 1e300, "z": 5}}}"#).unwrap();
        let had = Memory::read(&file);
        assert_eq!((&*had.said, had.heat.len(), had.heat["b"].len()), ("", 1, 1));
        for odd in ["", "[]", "{\"heat\": []", "\u{0}"] {
            std::fs::write(&file, odd).unwrap();
            assert_eq!(Memory::read(&file), Memory::default());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

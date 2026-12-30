//! A map of the person's own, played in a game: the console's
//! `map <file> with <kit>` while a package is played. The map is one of
//! Fio's `maps` folder or of the user's own; the kit is a map of the package
//! that has no rooms, only what its game needs (screens, LogicStates, bots).
//! The package stays, and its game's code with it, as when a game goes from
//! one of its own maps to another.
//!
//! What the kit has goes into the map as it is read; no file is changed. It
//! stands round the map's Player Start, which is 0, 0, 0 in the kit.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fio_editor::Editor;
use fio_format::package_session::PackageSession;
use fio_format::{pack_maps, user_files};
use fio_json::{Map, Value};

use crate::game_saves::Game;
use crate::loading::Source;
use crate::App;

/// Between the map and the kit in the command, and in what a saved game
/// calls the world.
const WITH: &str = " with ";
/// A property of a kit's object that is this is the map's name.
const NAME: &str = "$map";
/// The data file a package's game finds the names of these maps in, if it has
/// one of that name (empty).
pub(crate) const LIST: &str = "maps.txt";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Guest {
    /// The map's name in its folder: `hall.json`.
    file: String,
    /// Where that is.
    pub map: PathBuf,
    /// The package's member that is the kit: `maps/kit.json`.
    kit: String,
    /// It is the editor's, as it is there (`play_with.rs`), not the file's.
    of_editor: bool,
}

impl Guest {
    /// What a saved game calls this world: `hall.json with kit`.
    pub fn world(&self) -> String {
        let kit = self.kit.strip_prefix("maps/").unwrap_or(&self.kit);
        format!("{}{WITH}{}", self.file, kit.strip_suffix(".json").unwrap_or(kit))
    }

    pub fn of_editor(file: String, map: PathBuf, kit: String) -> Guest {
        Guest { file, map, kit, of_editor: true }
    }

    pub fn of_the_editor(&self) -> bool {
        self.of_editor
    }

    /// The package's member that is the kit.
    pub fn kit(&self) -> &str {
        &self.kit
    }

    /// The map's file.
    pub fn name(&self) -> &str {
        &self.file
    }

    /// Read the map, and put the kit in. `level`: the editor's.
    pub fn read(&self, package: &PackageSession, level: Option<Value>, root: &Path, say: impl Fn(&str)) -> Result<Editor, String> {
        let registry = || fio_editor::default_registry(Some(root));
        let said = |e| crate::loading::said(&e);
        let placing = || say("Placing its brushes and things");
        let now = fio_editor::editor::now_iso;
        let mut map = match level {
            Some(level) => {
                placing();
                Editor::load_doc_owned(level, registry(), crate::new_context(), now)
            }
            None => Editor::open_staged(&self.map, registry(), crate::new_context(), placing),
        }
        .map_err(said)?;
        let (mut kit, note) = package.load_map(&self.kit)?;
        fio_editor::ids::mend(&mut kit);
        let kit = Editor::load_doc_owned(Value::Object(kit), registry(), crate::new_context(), now).map_err(said)?;
        let name = self.file.strip_suffix(".json").unwrap_or(&self.file);
        let start = fio_sim::session::pick_start(&map.world).map(|s| s.pos);
        let whole = put_in(map.world.to_level(), kit.world.to_level(), start, name);
        let mut ed = Editor::load_doc_owned(whole, registry(), crate::new_context(), now).map_err(said)?;
        // (It has no path: nothing saves it over the map.)
        ed.load_errors = std::mem::take(&mut map.load_errors);
        ed.load_errors.extend(note);
        ed.load_notices = std::mem::take(&mut map.load_notices);
        ed.mended = map.mended.take();
        Ok(ed)
    }
}

fn numbers(at: Option<&Value>) -> Option<[f64; 3]> {
    let at: Vec<f64> = at?.as_array()?.iter().filter_map(Value::as_f64).collect();
    at.try_into().ok()
}

fn list<'a>(level: &'a mut Value, key: &str) -> Option<&'a mut Vec<Value>> {
    level.as_object_mut()?.get_mut(key)?.as_array_mut()
}

/// The names of a level's LogicStates.
fn states(level: &Value) -> impl Iterator<Item = &str> {
    let all = level.get("things").and_then(Value::as_array).into_iter().flatten();
    let is = |o: &&Value| o.get("type").and_then(Value::as_str).is_some_and(|t| fio_app::props::token(t) == "logicstate");
    let states = all.filter(is);
    states.filter_map(|o| o.get("properties")?.get("name")?.as_str())
}

/// A map with all the LogicStates of the kit is one that was made for the
/// game (an arena of its own, or a copy of one): it has the rest as well.
fn made_for(level: &Value, kit: &Value) -> bool {
    let has: std::collections::HashSet<&str> = states(level).collect();
    let mut needs = states(kit).peekable();
    needs.peek().is_some() && needs.all(|n| has.contains(n))
}

/// `level` with everything of `kit` it has not, round `start`.
fn put_in(mut level: Value, mut kit: Value, start: Option<[f64; 3]>, name: &str) -> Value {
    if made_for(&level, &kit) {
        return level;
    }
    let at = start.unwrap_or_default();
    for key in ["brushes", "things"] {
        let inner = |o: &Value| match key {
            "things" => o.get("properties").and_then(Value::as_object).cloned(),
            _ => o.as_object().cloned(),
        };
        let id = |o: &Value| inner(o)?.get("id")?.as_str().map(String::from);
        let had: std::collections::HashSet<String> =
            list(&mut level, key).into_iter().flatten().filter_map(|o| id(o)).collect();
        let more = list(&mut kit, key).map(std::mem::take).unwrap_or_default();
        for mut o in more {
            if id(&o).is_some_and(|id| had.contains(&id)) {
                continue;
            }
            if o.get("type").and_then(Value::as_str) == Some("playerstart") {
                lay_over(&mut level, inner(&o).unwrap_or_default(), start);
                continue;
            }
            let Some(rec) = o.as_object_mut() else { continue };
            if let Some(pos) = numbers(rec.get("pos")) {
                let pos = (0..3).map(|k| Value::Float(pos[k] + at[k])).collect();
                rec.insert("pos", Value::Array(pos));
            }
            let rec = match key {
                "things" => rec.get_mut("properties").and_then(Value::as_object_mut),
                _ => Some(rec),
            };
            for (_, v) in rec.into_iter().flat_map(Map::iter_mut) {
                if v.as_str() == Some(NAME) {
                    *v = Value::Str(name.into());
                }
            }
            if let Some(all) = list(&mut level, key) {
                all.push(o);
            }
        }
    }
    level
}

/// A kit's Player Start is no place: it says what the map's own is like in
/// the game (its keys, no death screen).
fn lay_over(level: &mut Value, says: Map, start: Option<[f64; 3]>) {
    const ITS_OWN: [&str; 6] = ["id", "name", "type", "angle", "team", "creation_index"];
    let is = |o: &Value| o.get("type").and_then(Value::as_str) == Some("playerstart") && numbers(o.get("pos")) == start;
    let mut all = list(level, "things").into_iter().flatten().filter(|o| is(o));
    let Some(own) = all.next().and_then(|o| o.as_object_mut()?.get_mut("properties")?.as_object_mut()) else { return };
    for (key, v) in says.iter().filter(|(k, _)| !ITS_OWN.contains(&k.as_str())) {
        own.insert(key.clone(), v.clone());
    }
    own.insert("primary", Value::Bool(true));
}

/// The map `file` in `folder`, if it really is in there (not by a link that
/// leads out), or in a pack that gives it maps.
fn in_folder(folder: &Path, file: &str) -> Option<PathBuf> {
    let path = folder.join(file);
    let real = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.into());
    match std::fs::canonicalize(&path) {
        Ok(p) => (p.starts_with(real) && p.is_file()).then_some(path),
        Err(_) => pack_maps::pack_of(&path).map(|_| path),
    }
}

/// The names of the maps in `folders` a game of `package` can be played in:
/// one to a line, without `.json`, sorted, and none the package has itself.
fn listed(folders: &[PathBuf], package: &PackageSession) -> String {
    let files = folders.iter().flat_map(|f| pack_maps::files(f));
    let names = files.filter_map(|p| Some(p.file_name()?.to_str()?.to_string()));
    // (A command ends at a `;`, and what begins with a dot is a system's.)
    let fit = |n: &String| !n.starts_with('.') && !n.contains(';') && !n.chars().any(char::is_control);
    let mut names: Vec<String> = names
        .filter(|n| fit(n) && package.member(&format!("maps/{n}")).is_none())
        .map(|n| n[..n.len() - ".json".len()].to_string())
        .collect();
    names.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
    names.dedup();
    names.iter().map(|n| format!("{n}\n")).collect()
}

/// Where a person keeps their own maps. (A test looks at nobody's.)
fn own_folder(root: &Path) -> PathBuf {
    match cfg!(test) {
        true => root.join("own maps"),
        false => fio_app::user_paths::user_maps_dir(),
    }
}

impl App {
    /// Where a person's maps are: Fio's folder, and their own.
    fn maps_folders(&self) -> [PathBuf; 2] {
        [self.root.join("maps"), own_folder(&self.root)]
    }

    /// What the console's `map` has in `name`: `<file> with <kit>`, where the
    /// played package has that kit. None: it is a map's name as it is.
    pub(crate) fn guest(&self, name: &str) -> Option<Result<Source, String>> {
        let Some((file, kit)) = name.rsplit_once(WITH) else {
            // (The map the match began on, and no copy of the package's.)
            let open = self.own_match_map(&json(name.trim()))?;
            return self.package.as_ref().map(|p| Ok(Source::Guest(p.clone(), open)));
        };
        let (file, kit) = (file.trim(), kit.trim());
        let Some(p) = &self.package else {
            let there = in_folder(&self.root.join("maps"), &json(name)).is_some();
            return (!there).then(|| Err(format!("'{file}' with '{kit}': only while a game package is played")));
        };
        let member = user_files::inside(kit).then(|| p.member(&format!("maps/{}", json(kit)))).flatten();
        let Some(kit) = member else {
            return Some(Err(format!("this game has no map '{kit}' to play others with")));
        };
        Some(self.guest_of(p, &json(file), kit))
    }

    fn guest_of(&self, p: &Arc<PackageSession>, file: &str, kit: String) -> Result<Source, String> {
        // (As `cmd_map`: nothing is looked for outside.)
        if !user_files::inside(file) {
            return Err(format!("'{file}' is outside the maps folder"));
        }
        if let Some(open) = self.own_match_map(file) {
            return Ok(Source::Guest(p.clone(), open));
        }
        // One of the game's own has all it needs.
        if let Some(own) = p.member(&format!("maps/{file}")) {
            return Ok(Source::Package(p.clone(), own));
        }
        let Some(Source::File(map)) = self.own_map(file) else { return Err(format!("'{file}' not found")) };
        Ok(Source::Guest(p.clone(), Guest { file: file.into(), map, kit, of_editor: false }))
    }

    /// The person's map `name`, as it is.
    pub(crate) fn own_map(&self, name: &str) -> Option<Source> {
        let file = Some(json(name)).filter(|f| user_files::inside(f))?;
        self.maps_folders().iter().find_map(|f| in_folder(f, &file)).map(Source::File)
    }

    /// The files of this machine's maps called `name` (which another machine
    /// may have said), without `.json`: of the maps folders, and the open one.
    pub(crate) fn maps_called(&self, name: &str) -> Vec<PathBuf> {
        if name.contains(['/', '\\']) || !user_files::inside(name) || matches!(name, "" | "." | "..") {
            return Vec::new();
        }
        let file = format!("{name}.json");
        let open = self.own_match.editor().map_or(&self.ed, |e| e.0).path.clone();
        let open = open.filter(|p| p.file_name().is_some_and(|n| n == file.as_str()));
        self.maps_folders().iter().filter_map(|f| in_folder(f, &file)).chain(open).collect()
    }

    /// The world of `game` a save calls `name`.
    pub(crate) fn world_of(&self, game: &Game, name: &str) -> Option<Source> {
        let guest = || self.guest(name).and_then(Result::ok);
        game.world(name).or_else(guest)
    }

    /// Where a map leads, `source`: from one that is played with a kit to the
    /// next with the same, so that the game goes on there.
    pub(crate) fn still_guest(&self, source: Source) -> Source {
        let (Some(p), Some(now), Source::File(path)) = (&self.package, &self.saves.guest, &source) else { return source };
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        self.guest_of(p, &file, now.kit.clone()).unwrap_or(source)
    }

    /// The person's maps, for a game to offer ([`LIST`]).
    pub(crate) fn guests_listed(&self, package: &PackageSession) -> String {
        listed(&self.maps_folders(), package)
    }
}

fn json(name: &str) -> String {
    match name.to_lowercase().ends_with(".json") {
        true => name.into(),
        false => format!("{name}.json"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kit_goes_round_the_start_and_says_what_it_is_like() {
        let read = |s: &str| fio_json::parse(s).unwrap();
        let level = read(
            r#"{"brushes": [{"id": "a", "pos": [0, 0, 0]}], "things": [
                {"type": "playerstart", "pos": [9.0, 9.0, 9.0], "properties": {"id": "x"}},
                {"type": "playerstart", "pos": [10.0, 20.0, 30.0], "properties": {"id": "s", "name": "Hall", "angle": 90}}]}"#,
        );
        let kit = read(
            r#"{"brushes": [{"id": "a", "pos": [5, 5, 5]}, {"id": "b", "name": "$map", "pos": [0, -100, 0]}], "things": [
                {"type": "playerstart", "pos": [0, 0, 0], "properties": {"id": "k", "name": "Kit", "angle": 0, "game_keys": "R"}},
                {"type": "monster", "pos": [1, 2, 3], "properties": {"id": "m", "of": "$map", "say": "a $map"}}]}"#,
        );
        let got = put_in(level, kit, Some([10.0, 20.0, 30.0]), "hall");
        let want = read(
            r#"{"brushes": [{"id": "a", "pos": [0, 0, 0]}, {"id": "b", "name": "hall", "pos": [10.0, -80.0, 30.0]}], "things": [
                {"type": "playerstart", "pos": [9.0, 9.0, 9.0], "properties": {"id": "x"}},
                {"type": "playerstart", "pos": [10.0, 20.0, 30.0], "properties": {"id": "s", "name": "Hall", "angle": 90, "game_keys": "R", "primary": true}},
                {"type": "monster", "pos": [11.0, 22.0, 33.0], "properties": {"id": "m", "of": "hall", "say": "a $map"}}]}"#,
        );
        assert_eq!(fio_json::dumps_compact(&got), fio_json::dumps_compact(&want));
    }
}

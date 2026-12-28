//! Writing a `.fiopak` the way `editor/package_exporter.py` lays one out:
//!
//! ```text
//! metadata.json          json.dumps(manifest, indent=2), map_path = entry map
//! maps/<name>.paint      the map's paint file (minified), before the map
//! maps/<name>.json       copied byte for byte, or re-encoded (indent=2 /
//!                        minified as the source was) when paint was split out
//!                        or a player copy was made
//! cutscenes/...          sorted by archive name
//! navigation/<map>.json  how a map's monsters find their way (Rust only)
//! maps/<name>.png        the map's picture, for a menu (Rust only)
//! assets/...             sorted by archive name
//! ```
//! every member deflated. Also the exporter's document-level discovery:
//! which maps a map links to by level change, which cutscenes it plays, and
//! the archive name each map gets.
//!
//! The assets are [`crate::package_assets`]'s; the whole export, with them
//! and the version-4 player copy of a version-5 map, is
//! [`crate::package_export`].

use crate::pycompat;
use crate::terrain_stamp;
use crate::zip::{ZipError, ZipWriter, DEFLATED};
use fio_json::{DumpOptions, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Property keys naming another map a level can change to.
pub const MAP_KEYS: [&str; 7] = ["target_map", "map", "next_map", "next_level", "target_level", "level_name", "map_name"];
/// The property naming the cutscene a LogicCamera plays.
pub const CUTSCENE_KEY: &str = "cutscene_file";

/// The endings of a map's picture, beside it and by its name (Rust only):
/// what a menu shows of `maps/fortress.json` is `maps/fortress.png`.
pub const MAP_PICTURES: [&str; 4] = [".png", ".jpg", ".jpeg", ".webp"];

/// Whether a package's `member` is a map's picture.
pub fn is_map_picture(member: &str) -> bool {
    let low = member.to_ascii_lowercase();
    low.starts_with("maps/") && MAP_PICTURES.iter().any(|end| low.ends_with(end))
}

/// What goes into the archive for one map.
#[derive(Clone, Debug, PartialEq)]
pub enum MapSource {
    /// The map file's bytes, copied as they are (`zf.write`).
    Raw(Vec<u8>),
    /// A document re-encoded: minified, or `indent=2`.
    Json { doc: Value, minified: bool },
}

/// One packaged map.
#[derive(Clone, Debug, PartialEq)]
pub struct PackagedMap {
    pub archive_path: String,
    pub source: MapSource,
    /// The paint file written beside it (`<archive path stem>.paint`).
    pub paint: Option<Map>,
}

/// `b"\n" not in raw.strip()`: a map kept minified (all on one line).
pub fn is_minified(raw: &[u8]) -> bool {
    let ws = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c);
    let start = raw.iter().position(|b| !ws(b)).unwrap_or(raw.len());
    let end = raw.iter().rposition(|b| !ws(b)).map(|i| i + 1).unwrap_or(start);
    !raw[start..end.max(start)].contains(&b'\n')
}

/// The paint decision of `PackageExporter.export` for one map.
///
/// * `raw`: the map file's bytes; `doc`: it parsed.
/// * `paint_file`: the `.paint` beside it, already loaded, if any.
/// * `player_copy`: the version-4 export of a version-5 map, if made.
/// * `stamp_file_name`: `os.path.basename(default_stamp_path(map_file))`,
///   for the "not found" message.
///
/// Returns the packaged map and the errors the exporter would report.
pub fn prepare_map(
    archive_path: &str,
    raw: &[u8],
    doc: &Map,
    paint_file: Option<Map>,
    player_copy: Option<Map>,
    stamp_file_name: &str,
) -> (PackagedMap, Vec<String>) {
    let mut errors = Vec::new();
    let mut paint = paint_file;
    let mut copy = player_copy;
    if paint.is_none() {
        let source = copy.clone().unwrap_or_else(|| doc.clone());
        match terrain_stamp::split_level(&source) {
            Ok((without, Some(inline)))
                if inline.get("stamps").is_some_and(Value::truthy) || inline.get("paint").is_some_and(Value::truthy) =>
            {
                paint = Some(inline);
                copy = Some(without);
            }
            _ => {
                let marked = source
                    .get(terrain_stamp::TERRAIN_KEY)
                    .and_then(Value::as_object)
                    .is_some_and(|t| t.get(terrain_stamp::MARKER_KEY).is_some_and(Value::truthy));
                if marked {
                    errors.push(terrain_stamp::missing_paint_message(stamp_file_name));
                }
            }
        }
    }
    let source = match copy {
        None => MapSource::Raw(raw.to_vec()),
        Some(c) => MapSource::Json { doc: Value::Object(c), minified: is_minified(raw) },
    };
    (PackagedMap { archive_path: archive_path.to_string(), source, paint }, errors)
}

/// Write the archive: manifest, maps (paint first), cutscenes, assets.
/// `cutscenes` and `assets` are written sorted by archive name.
pub fn write_package<W: Write>(
    out: W,
    manifest: &Map,
    maps: &[PackagedMap],
    cutscenes: &BTreeMap<String, Vec<u8>>,
    assets: &BTreeMap<String, Vec<u8>>,
) -> Result<W, ZipError> {
    let mut zf = ZipWriter::new(out);
    let indent2 = DumpOptions { indent: Some(2), ..Default::default() };
    zf.add("metadata.json", fio_json::dumps(&Value::Object(manifest.clone()), &indent2).as_bytes(), DEFLATED)?;
    for m in maps {
        if let Some(p) = &m.paint {
            zf.add(&terrain_stamp::stamp_member(&m.archive_path), terrain_stamp::stamp_file_text(p).as_bytes(), DEFLATED)?;
        }
        match &m.source {
            MapSource::Raw(bytes) => zf.add(&m.archive_path, bytes, DEFLATED)?,
            MapSource::Json { doc, minified } => {
                let text = if *minified { fio_json::dumps_compact(doc) } else { fio_json::dumps(doc, &indent2) };
                zf.add(&m.archive_path, text.as_bytes(), DEFLATED)?;
            }
        }
    }
    for (name, data) in cutscenes {
        zf.add(name, data, DEFLATED)?;
    }
    for (name, data) in assets {
        zf.add(name, data, DEFLATED)?;
    }
    zf.finish()
}

/// The entities of a map: things then brushes, objects only.
fn entities(doc: &Map) -> impl Iterator<Item = &Map> {
    doc.get("things")
        .filter(|v| v.truthy())
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(doc.get("brushes").filter(|v| v.truthy()).and_then(Value::as_array).into_iter().flatten())
        .filter_map(Value::as_object)
}

/// `_cutscene_references(data)`: every cutscene file a map's entities name.
pub fn cutscene_references(doc: &Map) -> BTreeSet<String> {
    let mut refs = BTreeSet::new();
    for e in entities(doc) {
        let props = match e.get("properties") {
            Some(Value::Object(p)) => p,
            _ => e,
        };
        if let Some(Value::Str(v)) = props.get(CUTSCENE_KEY) {
            let t = pycompat::py_strip(v);
            if !t.is_empty() {
                refs.insert(t.to_string());
            }
        }
    }
    refs
}

/// The level-change targets a map names (`MAP_KEYS`, first present per
/// entity, `properties` over the record's own keys), `.json` added.
pub fn map_references(doc: &Map) -> Vec<String> {
    let mut out = Vec::new();
    for e in entities(doc) {
        let mut props = e.clone();
        if let Some(Value::Object(p)) = e.get("properties") {
            for (k, v) in p {
                props.insert(k.clone(), v.clone());
            }
        }
        for key in MAP_KEYS {
            if let Some(Value::Str(v)) = props.get(key) {
                let t = pycompat::py_strip(v);
                if !t.is_empty() {
                    let mut t = t.to_string();
                    if !pycompat::lower(&t).ends_with(".json") {
                        t.push_str(".json");
                    }
                    out.push(t);
                    break;
                }
            }
        }
    }
    out
}

/// The maps only a wire or a console command leads to: `ChangeLevel` with a
/// name, `map <name>` (Rust only).
pub fn wire_maps(doc: &Map) -> Vec<String> {
    let mut out = Vec::new();
    let mut add = |name: &str| {
        let name = pycompat::py_strip(name).trim_matches('"');
        if !name.is_empty() {
            let json = pycompat::lower(name).ends_with(".json");
            out.push(if json { name.to_string() } else { format!("{name}.json") });
        }
    };
    each_told(doc, &mut |told| match told {
        Told::Map(name) => add(name),
        Told::Command(line) => {
            // (`each player map x` is no command.)
            if let Some(("map", name)) = line.split_once(' ') {
                // (Of `map hall with kit` the kit is the game's.)
                add(name.rsplit_once(" with ").map_or(name, |(_, kit)| kit));
            }
        }
    });
    out
}

/// The sounds only a console command plays: `sound <file>` (Rust only), as
/// paths in the project.
pub fn command_sounds(doc: &Map) -> Vec<String> {
    let mut out = Vec::new();
    each_told(doc, &mut |told| out.extend(sound_of(told)));
    out
}

/// [`command_sounds`] of one object: its `command` (a LogicCommand's), and
/// its wires' parameters.
pub fn object_sounds(command: Option<&str>, wires: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    let mut add = |told: Told<'_>| out.extend(sound_of(told));
    command.into_iter().for_each(|line| commands(line, &mut add));
    wires.iter().for_each(|w| wire_tells(w, &|| false, &mut add));
    out
}

fn sound_of(told: Told<'_>) -> Option<String> {
    let Told::Command(line) = told else { return None };
    let (word, rest) = line.split_once(char::is_whitespace)?;
    let file = sound_and_place(rest).0;
    match word.to_lowercase().as_str() {
        "sound" => crate::audio_paths::speaker_sound_path(file),
        "music" => crate::audio_paths::music_path(file),
        _ => None,
    }
}

/// What follows `sound`: the file (in quotes, if there are blanks in its
/// name), and the place.
pub fn sound_and_place(rest: &str) -> (&str, &str) {
    let rest = rest.trim();
    let quoted = rest.strip_prefix('"').and_then(|r| r.split_once('"'));
    let (file, place) = quoted.or_else(|| rest.split_once(char::is_whitespace)).unwrap_or((rest, ""));
    (file.trim(), place.trim())
}

enum Told<'a> {
    /// A map's name, given to a level changer.
    Map(&'a str),
    /// A console command.
    Command(&'a str),
}

fn commands(line: &str, tell: &mut dyn FnMut(Told<'_>)) {
    for c in line.split([';', '\n']) {
        tell(Told::Command(pycompat::py_strip(c)));
    }
}

/// What one wire says; `leads`: whether it goes to a level changer.
fn wire_tells(wire: &Value, leads: &dyn Fn() -> bool, tell: &mut dyn FnMut(Told<'_>)) {
    let text = |k| wire.get(k).and_then(Value::as_str).unwrap_or("");
    match pycompat::lower(text("input")).as_str() {
        "changelevel" => tell(Told::Map(text("parameter"))),
        "trigger" if leads() => tell(Told::Map(text("parameter"))),
        "runcommand" | "setcommand" | "trigger" => commands(text("parameter"), tell),
        _ => {}
    }
}

/// Everything `doc`'s wires and logic commands say to the console and to
/// level changers.
fn each_told(doc: &Map, tell: &mut dyn FnMut(Told<'_>)) {
    // What the level changers are called: `Trigger` with a name goes there too.
    let texts = |e: &Map, k: &str| {
        let props = e.get("properties").and_then(Value::as_object);
        [Some(e), props].into_iter().flatten().filter_map(|r| r.get(k)?.as_str().map(pycompat::lower)).collect::<Vec<_>>()
    };
    let mut changers = BTreeSet::new();
    for e in entities(doc).filter(|e| texts(e, "type").iter().any(|t| t.replace('_', "") == "levelchanger")) {
        changers.extend(texts(e, "id").into_iter().chain(texts(e, "name")));
    }
    for e in entities(doc) {
        let props = e.get("properties").and_then(Value::as_object);
        for rec in [Some(e), props].into_iter().flatten() {
            if let Some(line) = rec.get("command").and_then(Value::as_str) {
                commands(line, tell);
            }
            let wires = ["io_connections", "_io_connections"].into_iter().filter_map(|k| rec.get(k)?.as_array());
            for wire in wires.flatten() {
                let named = |k: &str| wire.get(k).and_then(Value::as_str).is_some_and(|t| changers.contains(&pycompat::lower(t)));
                wire_tells(wire, &|| ["target_id", "target"].into_iter().any(named), tell);
            }
        }
    }
}

/// `os.path.realpath`: for what is not there (yet), its folder's real path
/// and the rest as it is, so that it still compares with others. (Windows
/// has short names and `\\?\`, macOS a link for its temporary folder.)
fn real(p: &Path) -> PathBuf {
    use std::path::Component;
    for there in p.ancestors() {
        let Ok(mut r) = std::fs::canonicalize(there) else { continue };
        for part in p.strip_prefix(there).into_iter().flat_map(Path::components) {
            match part {
                Component::Normal(name) => r.push(name),
                // (Out of a folder that is not there, as Python goes.)
                Component::ParentDir => drop(r.pop()),
                _ => {}
            }
        }
        return r;
    }
    p.to_path_buf()
}

/// `_inside(path, base)` on real paths.
pub fn inside(path: &Path, base: &Path) -> bool {
    let (p, b) = (real(path), real(base));
    p == b || p.starts_with(&b)
}

/// `_collect_map_dependencies`: `map_path` plus every project map it reaches
/// by a level change, with the exporter's error messages for the misses.
/// Maps that cannot be read or parsed end the walk at them (reported).
pub fn collect_map_dependencies(root: &Path, map_path: &Path, collected: &mut BTreeSet<PathBuf>, errors: &mut Vec<String>) {
    collect_with(root, &[], map_path, collected, errors);
}

/// [`collect_map_dependencies`], a map also looked for by its name in the
/// folders `own` (the user's maps, which a built Fio keeps outside the
/// project; Rust-only).
pub fn collect_with(root: &Path, own: &[PathBuf], map_path: &Path, collected: &mut BTreeSet<PathBuf>, errors: &mut Vec<String>) {
    let abs = std::path::absolute(map_path).unwrap_or_else(|_| map_path.to_path_buf());
    if collected.contains(&abs) || !crate::pack_maps::is_file(&abs) {
        return;
    }
    // Each file once, however it is written: maps in folders that name each
    // other by `../` would be new for ever (Rust only).
    let named = |p: &Path| p.file_name().map(|n| pycompat::lower(&n.to_string_lossy()));
    let this = real(&abs);
    if collected.iter().any(|c| named(c) == named(&abs) && real(c) == this) {
        return;
    }
    collected.insert(abs.clone());
    let shown = abs.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let doc = match crate::pack_maps::read(&abs).ok().and_then(|b| fio_json::parse_bytes(&b).ok()) {
        Some(Value::Object(m)) => m,
        _ => {
            errors.push(format!("Could not read {}", abs.display()));
            return;
        }
    };
    let maps_root = root.join("maps");
    let mut targets = map_references(&doc);
    for target in wire_maps(&doc) {
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    for target in targets {
        // (`../next.json`, from a map beside it, is allowed below.)
        if Path::new(&target).is_absolute() || !crate::user_files::inside(&format!("x/x/x/{target}")) {
            errors.push(format!("Skipped map outside the project: '{target}' referenced in {shown}"));
            continue;
        }
        let base_dir = abs.parent().unwrap_or(root);
        let candidates = [maps_root.join(&target), root.join(&target), base_dir.join(&target)];
        match candidates.iter().find(|c| inside(c, &maps_root) && crate::pack_maps::is_file(c)) {
            Some(c) => collect_with(root, own, c, collected, errors),
            None if Path::new(&target).components().all(|c| matches!(c, std::path::Component::Normal(_)))
                && own.iter().any(|d| file_in(d, &target).is_some()) =>
            {
                let file = own.iter().find_map(|d| file_in(d, &target)).unwrap_or_default();
                collect_with(root, own, &file, collected, errors)
            }
            None => errors.push(format!("Missing dependency: map '{target}' referenced in {shown}")),
        }
    }
}

/// The file `target` names, in `folder` itself.
fn file_in(folder: &Path, target: &str) -> Option<PathBuf> {
    let file = folder.join(Path::new(target).file_name()?);
    file.is_file().then_some(file)
}

/// Archive names for the maps: the current map first (keeping its name),
/// then the rest sorted; a map under `<root>/maps` keeps its relative path,
/// any other becomes `maps/<name>`; collisions get `_1`, `_2`, ...
pub fn archive_paths(root: &Path, current: &Path, all: &BTreeSet<PathBuf>) -> Vec<(PathBuf, String)> {
    let maps_root = root.join("maps");
    let mut used = BTreeSet::new();
    let mut out = Vec::new();
    let order = std::iter::once(current.to_path_buf()).chain(all.iter().filter(|p| *p != current).cloned());
    for map_file in order {
        let file = map_file.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let (name, ext) = pycompat::splitext(&file);
        let mut archive = if inside(&map_file, &maps_root) {
            let rel = real(&map_file);
            let rel = rel.strip_prefix(real(root)).unwrap_or(&rel);
            rel.to_string_lossy().replace('\\', "/")
        } else {
            format!("maps/{name}{ext}")
        };
        let mut counter = 1;
        while used.contains(&archive) {
            archive = format!("maps/{name}_{counter}{ext}");
            counter += 1;
        }
        used.insert(archive.clone());
        out.push((map_file, archive));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minified_detection() {
        assert!(is_minified(b"{\"a\":1}\n"));
        assert!(!is_minified(b"{\n    \"a\": 1\n}"));
    }

    #[test]
    fn references() {
        let doc = fio_json::parse(
            r#"{"things": [{"type": "LevelChanger", "properties": {"target_map": " next "}},
                           {"type": "LogicCamera", "properties": {"cutscene_file": "cutscenes/intro.json"}}],
                "brushes": [{"is_trigger": true, "next_level": "boss.JSON"}]}"#,
        )
        .unwrap();
        let doc = doc.as_object().unwrap();
        assert_eq!(map_references(doc), ["next.json", "boss.JSON"]);
        assert_eq!(cutscene_references(doc).into_iter().collect::<Vec<_>>(), ["cutscenes/intro.json"]);
    }

    #[test]
    fn maps_only_a_wire_leads_to() {
        let doc = r#"{"things": [
            {"type": "levelchanger", "properties": {"id": "c", "name": "Way out"}},
            {"type": "logic_command", "properties": {"id": "k", "command": "god; map by_command"}},
            {"type": "logic_relay", "properties": {"id": "r"}, "io_connections": [
                {"input": "ChangeLevel", "target_id": "c", "parameter": "by wire"},
                {"input": "Trigger", "target": "Way Out", "parameter": "by_trigger.json"},
                {"input": "Trigger", "target": "someone", "parameter": "no map"},
                {"input": "RunCommand", "target_id": "k", "parameter": "map by_run"}]}],
            "brushes": [{"id": "b", "io_connections": [{"input": "changelevel", "target_id": "c", "parameter": "by_brush"}]}]}"#;
        let doc = fio_json::parse(doc).unwrap();
        let mut maps = wire_maps(doc.as_object().unwrap());
        maps.sort();
        assert_eq!(maps, ["by wire.json", "by_brush.json", "by_command.json", "by_run.json", "by_trigger.json"]);
        let doc = fio_json::parse(
            r#"{"things": [{"type": "logic_command", "properties": {"id": "k", "command": "sound hit.mp3 !player"}},
                {"type": "logic_relay", "properties": {"id": "r"}, "io_connections": [
                    {"input": "RunCommand", "target_id": "k", "parameter": "sound \"music/my song.ogg\" lamp"},
                    {"input": "RunCommand", "target_id": "k", "parameter": "sound ../../secret.wav"},
                    {"input": "RunCommand", "target_id": "k", "parameter": "soundless x.wav"}]}]}"#,
        )
        .unwrap();
        let sounds = command_sounds(doc.as_object().unwrap());
        assert_eq!(sounds, ["assets/sounds/hit.mp3", "assets/music/my song.ogg"]);
    }

    #[test]
    fn maps_that_lead_in_circles_are_each_found_once() {
        let root = std::env::temp_dir().join(format!("fio-circles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("maps/sub")).unwrap();
        let put = |name: String, to: &[&str]| {
            let things: Vec<String> = to.iter().map(|t| format!(r#"{{"type": "levelchanger", "properties": {{"target_map": "{t}"}}}}"#)).collect();
            std::fs::write(root.join("maps").join(name), format!(r#"{{"things": [{}]}}"#, things.join(","))).unwrap();
        };
        put("a.json".into(), &["a.json", "sub/b.json", "../maps/a.json", "./a.json", "chain0"]);
        put("sub/b.json".into(), &["../sub/c.json", "../a.json", "../sub/../sub/b.json"]);
        put("sub/c.json".into(), &["../sub/b.json", "a.json"]);
        for i in 0..400 {
            put(format!("chain{i}.json"), &[&format!("chain{}", (i + 1) % 400)]);
        }
        let (mut found, mut errors) = (BTreeSet::new(), Vec::new());
        collect_map_dependencies(&root, &root.join("maps/a.json"), &mut found, &mut errors);
        assert_eq!((found.len(), errors), (403, vec![]));
        std::fs::remove_dir_all(root).unwrap();
    }
}

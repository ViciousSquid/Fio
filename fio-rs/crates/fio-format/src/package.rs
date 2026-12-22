//! Writing a `.fiopak` the way `editor/package_exporter.py` lays one out:
//!
//! ```text
//! metadata.json          json.dumps(manifest, indent=2), map_path = entry map
//! maps/<name>.paint      the map's paint file (minified), before the map
//! maps/<name>.json       copied byte for byte, or re-encoded (indent=2 /
//!                        minified as the source was) when paint was split out
//!                        or a player copy was made
//! cutscenes/...          sorted by archive name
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

fn real(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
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
    if collected.contains(&abs) || !abs.is_file() {
        return;
    }
    collected.insert(abs.clone());
    let shown = abs.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let doc = match std::fs::read(&abs).ok().and_then(|b| fio_json::parse_bytes(&b).ok()) {
        Some(Value::Object(m)) => m,
        _ => {
            errors.push(format!("Could not read {}", abs.display()));
            return;
        }
    };
    let maps_root = root.join("maps");
    for target in map_references(&doc) {
        if Path::new(&target).is_absolute() {
            errors.push(format!("Skipped map outside the project: '{target}' referenced in {shown}"));
            continue;
        }
        let base_dir = abs.parent().unwrap_or(root);
        let candidates = [maps_root.join(&target), root.join(&target), base_dir.join(&target)];
        match candidates.iter().find(|c| inside(c, &maps_root) && c.is_file()) {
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
}

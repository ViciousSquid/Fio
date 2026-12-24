//! Terrain paint files (`engine/terrain_stamp.py`, the document half): a
//! map's terrain paint and placed stamps, kept beside the map in
//! `<map name>.paint` and laid over it as a delta when it is loaded.

use crate::pycompat::{self, py_int};
use fio_json::{Map, Value};

pub const STAMP_FORMAT: &str = "terrain_stamp";
pub const PAINT_FORMAT: &str = "terrain_paint";
const FORMATS: [&str; 2] = [STAMP_FORMAT, PAINT_FORMAT];
pub const STAMP_VERSION: i64 = 1;
pub const STAMP_EXTENSION: &str = ".paint";
/// Read as well as [`STAMP_EXTENSION`] beside a map (earlier builds).
pub const LEGACY_EXTENSIONS: [&str; 1] = [".terrainstamps"];

pub const TERRAIN_KEY: &str = "terrain_data";
pub const STAMPS_KEY: &str = "paint_stamps";
/// The terrain dict's paint, as `Terrain.to_dict` writes it.
pub const PAINT_KEYS: [&str; 3] = ["texture_paint_resolution", "texture_paint", "texture_paint_base"];
/// Set in a saved map's terrain when it has a paint file beside it.
pub const MARKER_KEY: &str = "paint_file";
pub const ADDITIONAL_KEY: &str = "additional_terrains";
pub const TERRAINS_KEY: &str = "terrains";

fn moved_key(k: &str) -> bool {
    PAINT_KEYS.contains(&k) || k == STAMPS_KEY
}

fn truthy(m: &Map, key: &str) -> bool {
    m.get(key).is_some_and(Value::truthy)
}

/// A stamp file that cannot be read (`StampError`, a `ValueError`).
#[derive(Clone, Debug, PartialEq)]
pub struct StampError(pub String);

impl std::fmt::Display for StampError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for StampError {}

/// `dict(x)` for a stamp record: an object, or a list of `[key, value]`
/// pairs. Anything else is the `TypeError`/`ValueError` Python raises.
fn dict_of(v: &Value) -> Result<Value, StampError> {
    match v {
        Value::Object(_) => Ok(v.clone()),
        Value::Array(items) => {
            let mut m = Map::new();
            for item in items {
                match item {
                    Value::Array(pair) if pair.len() == 2 => match &pair[0] {
                        Value::Str(k) => {
                            m.insert(k.clone(), pair[1].clone());
                        }
                        // A non-string key cannot be a JSON key; it would
                        // fail when the paint file is written.
                        _ => return Err(StampError("keys must be str".into())),
                    },
                    _ => {
                        return Err(StampError(
                            "dictionary update sequence element has the wrong length".into(),
                        ))
                    }
                }
            }
            Ok(Value::Object(m))
        }
        Value::Str(s) if s.is_empty() => Ok(Value::Object(Map::new())),
        other => Err(StampError(format!("'{}' object is not iterable", other.py_type_name()))),
    }
}

/// `paint_path(map_path)`: the paint file beside a map, if there is one.
pub fn paint_path(map: &std::path::Path) -> Option<std::path::PathBuf> {
    std::iter::once(STAMP_EXTENSION)
        .chain(LEGACY_EXTENSIONS)
        .map(|e| map.with_extension(&e[1..]))
        .find(|p| p.exists())
}

/// `join_level(level, map_path)`: give a level read from `map` the paint
/// saved beside it. A map that still carries its paint keeps it. Returns
/// what to tell when the paint is missing (`missing_paint_file`) or cannot
/// be read: the terrain is then unpainted.
pub fn join_level(level: &mut Map, map: &std::path::Path) -> Option<String> {
    let name = |p: &std::path::Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some(paint) = paint_path(map) else {
        let marked = level.get(TERRAIN_KEY).and_then(Value::as_object).is_some_and(|t| truthy(t, MARKER_KEY));
        return marked.then(|| missing_paint_message(&name(&map.with_extension(&STAMP_EXTENSION[1..]))));
    };
    if !any_wants_paint(level) {
        return None;
    }
    let read = std::fs::read(&paint).map_err(|e| e.to_string());
    match read.and_then(|b| load_stamp_bytes(&b).map_err(|e| e.to_string())) {
        Ok(data) => {
            apply_stamp_delta(level, &Value::Object(data));
            None
        }
        Err(e) => Some(format!("{} was not used: {e}", name(&paint))),
    }
}

/// `paint_file(terrain_dict)`: a paint file's contents for a terrain record.
pub fn paint_file(terrain: &Map) -> Result<Map, StampError> {
    let mut stamps = Vec::new();
    if let Some(v) = terrain.get(STAMPS_KEY).filter(|v| v.truthy()) {
        match v {
            Value::Array(items) => {
                for s in items {
                    stamps.push(dict_of(s)?);
                }
            }
            Value::Object(m) => {
                // Iterating a dict yields its keys; dict(key) fails unless
                // the key is empty.
                for k in m.keys() {
                    stamps.push(dict_of(&Value::Str(k.to_string()))?);
                }
            }
            Value::Str(s) => {
                for c in s.chars() {
                    stamps.push(dict_of(&Value::Str(c.to_string()))?);
                }
            }
            other => {
                return Err(StampError(format!("'{}' object is not iterable", other.py_type_name())))
            }
        }
    }
    let mut paint = Map::new();
    for key in PAINT_KEYS {
        if truthy(terrain, key) {
            paint.insert(key, terrain.get(key).unwrap().clone());
        }
    }
    let mut out = Map::new();
    out.insert("format", PAINT_FORMAT.into());
    out.insert("version", Value::Int(STAMP_VERSION));
    out.insert("stamps", Value::Array(stamps));
    out.insert("paint", Value::Object(paint));
    Ok(out)
}

fn is_empty(data: &Map) -> bool {
    !truthy(data, "stamps") && !truthy(data, "paint") && !truthy(data, TERRAINS_KEY)
}

/// `_split_terrain`: `(record for the map file, its paint)`. `None` for the
/// record means "unchanged" (Python returns the same object).
fn split_terrain(terrain: &Map) -> Result<(Option<Map>, Map), StampError> {
    let data = paint_file(terrain)?;
    if terrain.keys().any(|k| moved_key(k)) || terrain.contains_key(MARKER_KEY) {
        let mut kept: Map = terrain
            .iter()
            .filter(|(k, _)| !moved_key(k) && k.as_str() != MARKER_KEY)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if !is_empty(&data) {
            kept.insert(MARKER_KEY, Value::Bool(true));
        }
        return Ok((Some(kept), data));
    }
    Ok((None, data))
}

/// `split_level(level)`: `(level for the map file, paint file or None)`.
/// The level passed in is not changed.
pub fn split_level(level: &Map) -> Result<(Map, Option<Map>), StampError> {
    let Some(terrain) = level.get(TERRAIN_KEY).and_then(Value::as_object) else {
        return Ok((level.clone(), None));
    };
    let mut out = level.clone();
    let (kept, mut data) = split_terrain(terrain)?;
    if let Some(kept) = kept {
        out.insert(TERRAIN_KEY, Value::Object(kept));
    }
    if let Some(Value::Array(others)) = level.get(ADDITIONAL_KEY) {
        if !others.is_empty() {
            let mut records = Vec::with_capacity(others.len());
            let mut by_id = Map::new();
            let mut changed = false;
            for record in others {
                let id = match record.get("id") {
                    Some(Value::Str(s)) => s.clone(),
                    _ => {
                        records.push(record.clone());
                        continue;
                    }
                };
                let rec = record.as_object().unwrap();
                let (kept, paint) = split_terrain(rec)?;
                match kept {
                    Some(k) => {
                        records.push(Value::Object(k));
                        changed = true;
                    }
                    None => records.push(record.clone()),
                }
                if !is_empty(&paint) {
                    let mut entry = Map::new();
                    entry.insert("stamps", paint.get("stamps").cloned().unwrap());
                    entry.insert("paint", paint.get("paint").cloned().unwrap());
                    by_id.insert(id, Value::Object(entry));
                }
            }
            if changed {
                out.insert(ADDITIONAL_KEY, Value::Array(records));
            }
            if !by_id.is_empty() {
                data.insert(TERRAINS_KEY, Value::Object(by_id));
                let first = out.get_mut(TERRAIN_KEY).and_then(Value::as_object_mut).unwrap();
                if !truthy(first, MARKER_KEY) {
                    first.insert(MARKER_KEY, Value::Bool(true));
                }
            }
        }
    }
    Ok((out, Some(data)))
}

fn wants_paint(level: &Map) -> bool {
    match level.get(TERRAIN_KEY) {
        Some(Value::Object(t)) => !carries_paint(t),
        _ => false,
    }
}

fn carries_paint(terrain: &Map) -> bool {
    PAINT_KEYS.iter().chain([STAMPS_KEY].iter()).any(|k| truthy(terrain, k))
}

/// `_any_wants_paint`: the map's terrain, or one of its others, lacks paint.
pub fn any_wants_paint(level: &Map) -> bool {
    if wants_paint(level) {
        return true;
    }
    match level.get(ADDITIONAL_KEY) {
        Some(Value::Array(others)) => {
            others.iter().any(|r| r.as_object().is_some_and(|m| !carries_paint(m)))
        }
        _ => false,
    }
}

fn lay_paint(terrain: &mut Map, entry: &Map) {
    terrain.remove(MARKER_KEY);
    if let Some(Value::Object(paint)) = entry.get("paint") {
        for key in PAINT_KEYS {
            if truthy(paint, key) {
                terrain.insert(key, paint.get(key).unwrap().clone());
            }
        }
    }
    let stamps: Vec<Value> = match entry.get("stamps") {
        Some(Value::Array(s)) => s.iter().filter(|s| s.as_object().is_some()).cloned().collect(),
        _ => Vec::new(),
    };
    if !stamps.is_empty() {
        terrain.insert(STAMPS_KEY, Value::Array(stamps));
    }
}

/// `apply_stamp_delta(level, data)`: lay a parsed paint file over a level
/// document, in place. Anything that is not a paint file leaves the level as
/// it is, as does a terrain that already carries paint.
///
/// Python raises `TypeError` for an additional terrain whose `id` is a list
/// or object (an unhashable dict key); here such a record simply matches
/// nothing.
pub fn apply_stamp_delta(level: &mut Map, data: &Value) {
    let Some(data) = data.as_object() else { return };
    match data.get("format") {
        Some(Value::Str(f)) if FORMATS.contains(&f.as_str()) => {}
        _ => return,
    }
    if wants_paint(level) {
        lay_paint(level.get_mut(TERRAIN_KEY).and_then(Value::as_object_mut).unwrap(), data);
    }
    let Some(Value::Object(by_id)) = data.get(TERRAINS_KEY) else { return };
    let Some(Value::Array(others)) = level.get_mut(ADDITIONAL_KEY) else { return };
    for record in others.iter_mut() {
        let Some(rec) = record.as_object_mut() else { continue };
        if carries_paint(rec) {
            continue;
        }
        let entry = match rec.get("id") {
            Some(Value::Str(id)) => by_id.get(id),
            _ => None,
        };
        if let Some(Value::Object(entry)) = entry {
            let entry = entry.clone();
            lay_paint(rec, &entry);
        }
    }
}

/// `stamp_member(map_member)`: the archive name of a packaged map's paint
/// file, beside the map.
pub fn stamp_member(map_member: &str) -> String {
    let (base, _) = pycompat::splitext(map_member);
    format!("{base}{STAMP_EXTENSION}")
}

/// `stamp_file_text(data)`: minified JSON.
pub fn stamp_file_text(data: &Map) -> String {
    fio_json::dumps_compact(&Value::Object(data.clone()))
}

/// `missing_paint_message(name)`.
pub fn missing_paint_message(name: &str) -> String {
    format!("{name} was not found so this map will not display paint/stamps")
}

/// `load_stamp_file`, on the file's bytes: read and validate a stamp file.
/// The file is opened as `utf-8-sig` (strict UTF-8, optional BOM).
pub fn load_stamp_bytes(bytes: &[u8]) -> Result<Map, StampError> {
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = std::str::from_utf8(body).map_err(|e| {
        StampError(format!(
            "Could not read stamp file: 'utf-8' codec can't decode byte 0x{:02x} in position {}: invalid start byte",
            body[e.valid_up_to()],
            e.valid_up_to()
        ))
    })?;
    let data = fio_json::parse(text).map_err(|e| StampError(format!("Could not read stamp file: {e}")))?;
    let ok_format = matches!(data.get("format"), Some(Value::Str(f)) if FORMATS.contains(&f.as_str()));
    let Value::Object(data) = data else {
        return Err(StampError("Not a terrain paint file".into()));
    };
    if !ok_format {
        return Err(StampError("Not a terrain paint file".into()));
    }
    let version = match data.get("version") {
        None => 0,
        // TypeError/ValueError read as 0; Python lets the OverflowError of an
        // infinite version escape -- here it is refused as unsupported too.
        Some(v) => py_int(v).unwrap_or(0),
    };
    if version < 1 || version > STAMP_VERSION as i128 {
        let shown = data.get("version").map(pycompat::repr).unwrap_or_else(|| "None".into());
        return Err(StampError(format!("Unsupported stamp version: {shown}")));
    }
    match data.get("stamps") {
        None | Some(Value::Array(_)) => {}
        _ => return Err(StampError("Stamp file has no stamp list".into())),
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::parse;

    fn obj(s: &str) -> Map {
        parse(s).unwrap().as_object().unwrap().clone()
    }

    // tests/regression/test_release_hardening_3_5_1.py::
    //   test_a_paint_file_whose_stamps_are_not_a_list_is_ignored
    #[test]
    fn stamps_not_a_list_are_ignored() {
        let mut level = obj(r#"{"terrain_data": {}}"#);
        apply_stamp_delta(&mut level, &parse(r#"{"format": "terrain_paint", "stamps": 7}"#).unwrap());
        assert!(!level.get("terrain_data").unwrap().as_object().unwrap().contains_key("paint_stamps"));
    }

    #[test]
    fn member_is_beside_the_map() {
        assert_eq!(stamp_member("maps/a.json"), "maps/a.paint");
        assert_eq!(stamp_member("maps/sub.d/a"), "maps/sub.d/a.paint");
    }

    #[test]
    fn split_then_apply_round_trips() {
        let level = obj(
            r#"{"version": 5, "terrain_data": {"id": "t1", "seed": 3, "texture_paint": ["blob"],
               "texture_paint_resolution": 512, "paint_stamps": [{"id": "s1", "x": 1}]},
               "additional_terrains": [{"id": "t2", "paint_stamps": [{"id": "s2"}]}, {"id": "t3"}, 5]}"#,
        );
        let (map, paint) = split_level(&level).unwrap();
        let paint = paint.unwrap();
        // The map keeps no paint; it says it has a paint file.
        assert_eq!(
            Value::Object(map.clone()),
            parse(r#"{"version": 5, "terrain_data": {"id": "t1", "seed": 3, "paint_file": true},
                      "additional_terrains": [{"id": "t2", "paint_file": true}, {"id": "t3"}, 5]}"#)
            .unwrap()
        );
        assert_eq!(
            Value::Object(paint.clone()),
            parse(r#"{"format": "terrain_paint", "version": 1, "stamps": [{"id": "s1", "x": 1}],
                      "paint": {"texture_paint_resolution": 512, "texture_paint": ["blob"]},
                      "terrains": {"t2": {"stamps": [{"id": "s2"}], "paint": {}}}}"#)
            .unwrap()
        );
        // The input level is untouched.
        assert!(level.get("terrain_data").unwrap().get("paint_stamps").is_some());
        // Laid back over, the paint returns (key order: paint after the
        // terrain's own keys, the marker gone).
        let mut back = map.clone();
        apply_stamp_delta(&mut back, &Value::Object(paint));
        let t = back.get("terrain_data").unwrap().as_object().unwrap();
        assert_eq!(t.get("texture_paint"), Some(&parse(r#"["blob"]"#).unwrap()));
        assert!(!t.contains_key("paint_file"));
        let t2 = back.get("additional_terrains").unwrap().as_array().unwrap()[0].as_object().unwrap();
        assert_eq!(t2.get("paint_stamps"), Some(&parse(r#"[{"id": "s2"}]"#).unwrap()));
    }

    // tests/engine/test_terrain_set_data.py::test_a_one_terrain_maps_paint_file_has_no_terrains_key
    #[test]
    fn one_terrain_paint_file_has_no_terrains_key() {
        let level = obj(r#"{"version": 5, "terrain_data": {"id": "a"}}"#);
        let (_map, paint) = split_level(&level).unwrap();
        assert!(!paint.unwrap().contains_key("terrains"));
    }

    #[test]
    fn a_terrain_that_carries_paint_keeps_it() {
        let mut level = obj(r#"{"terrain_data": {"paint_stamps": [{"id": "mine"}]}}"#);
        apply_stamp_delta(&mut level, &parse(r#"{"format": "terrain_paint", "stamps": [{"id": "file"}]}"#).unwrap());
        assert_eq!(level.get("terrain_data").unwrap().get("paint_stamps"), Some(&parse(r#"[{"id": "mine"}]"#).unwrap()));
        // Not a paint file: nothing happens.
        let mut level = obj(r#"{"terrain_data": {}}"#);
        apply_stamp_delta(&mut level, &parse(r#"{"format": "other", "stamps": [{"id": "x"}]}"#).unwrap());
        assert_eq!(level.get("terrain_data").unwrap().as_object().unwrap().len(), 0);
    }

    // tests/engine/test_terrain_stamp.py::test_rejects_non_stamp_files (shape)
    #[test]
    fn stamp_file_checks() {
        assert_eq!(load_stamp_bytes(b"[1]").unwrap_err().0, "Not a terrain paint file");
        assert_eq!(load_stamp_bytes(br#"{"format": "x"}"#).unwrap_err().0, "Not a terrain paint file");
        assert_eq!(
            load_stamp_bytes(br#"{"format": "terrain_paint", "version": 2}"#).unwrap_err().0,
            "Unsupported stamp version: 2"
        );
        assert_eq!(
            load_stamp_bytes(br#"{"format": "terrain_paint"}"#).unwrap_err().0,
            "Unsupported stamp version: None"
        );
        assert_eq!(
            load_stamp_bytes(br#"{"format": "terrain_paint", "version": 1, "stamps": {}}"#).unwrap_err().0,
            "Stamp file has no stamp list"
        );
        assert!(load_stamp_bytes(b"\xEF\xBB\xBF{\"format\": \"terrain_stamp\", \"version\": \"1\"}").is_ok());
        assert!(load_stamp_bytes(b"{nope").unwrap_err().0.starts_with("Could not read stamp file: "));
    }
}

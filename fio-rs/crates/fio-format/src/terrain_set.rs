//! A map's terrains as stored in the level document (`engine/terrain_set.py`,
//! the document half): the first is `terrain_data`, any others are
//! `additional_terrains`.

use crate::pycompat::{py_int, PyInt};
use fio_json::{Map, Value};

/// The level key of the terrains after the first.
pub const ADDITIONAL_KEY: &str = "additional_terrains";
/// The level key of the first terrain.
pub const FIRST_KEY: &str = "terrain_data";
/// Most terrains a map may have.
pub const MAX_TERRAINS: usize = 64;
/// Most chunks all of a map's terrains may cover together.
pub const MAX_TOTAL_CHUNKS: i128 = 4 * 128 * 128;

/// `level_terrains(level)`: the terrain records, first first. Records that
/// are not (non-empty) objects are left out; more than [`MAX_TERRAINS`] are
/// cut off.
pub fn level_terrains(level: &Value) -> Vec<&Map> {
    let Some(level) = level.as_object() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(first) = level.get(FIRST_KEY).and_then(Value::as_object) {
        if !first.is_empty() {
            out.push(first);
        }
    }
    if let Some(others) = level.get(ADDITIONAL_KEY).and_then(Value::as_array) {
        out.extend(others.iter().filter_map(Value::as_object).filter(|m| !m.is_empty()));
    }
    out.truncate(MAX_TERRAINS);
    out
}

/// `set_level_terrains(level, records)`: the first record as `terrain_data`,
/// the rest as `additional_terrains` (only when there are any). Records that
/// are not objects are dropped.
pub fn set_level_terrains(level: &mut Map, records: impl IntoIterator<Item = Value>) {
    let records: Vec<Value> = records.into_iter().filter(|r| r.as_object().is_some()).collect();
    level.remove(ADDITIONAL_KEY);
    let mut it = records.into_iter();
    match it.next() {
        Some(first) => {
            level.insert(FIRST_KEY, first);
            let rest: Vec<Value> = it.collect();
            if !rest.is_empty() {
                level.insert(ADDITIONAL_KEY, Value::Array(rest));
            }
        }
        None => {
            level.remove(FIRST_KEY);
        }
    }
}

/// `record_id(record)`: a terrain record's non-empty string `id`.
pub fn record_id(record: &Value) -> Option<&str> {
    match record.get("id") {
        Some(Value::Str(s)) if !s.is_empty() => Some(s),
        _ => None,
    }
}

/// `record_chunks(record)`: how many chunks a record's bounds cover (0 when
/// they are not numbers or not a range). Bounds go through Python's `int()`,
/// so `"3"` and `2.9` count.
pub fn record_chunks(record: &Map) -> PyInt {
    let get = |key: &str, default: i64| -> Option<PyInt> {
        match record.get(key) {
            None => Some(default as PyInt),
            Some(v) => py_int(v).ok(),
        }
    };
    let (Some(max_x), Some(min_x), Some(max_z), Some(min_z)) = (
        get("max_chunk_x", 2),
        get("min_chunk_x", -2),
        get("max_chunk_z", 2),
        get("min_chunk_z", -2),
    ) else {
        return 0;
    };
    let span_x = max_x.saturating_sub(min_x).saturating_add(1);
    let span_z = max_z.saturating_sub(min_z).saturating_add(1);
    if span_x > 0 && span_z > 0 { span_x.saturating_mul(span_z) } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::parse;

    fn obj(s: &str) -> Map {
        parse(s).unwrap().as_object().unwrap().clone()
    }

    // tests/engine/test_terrain_set_data.py::test_level_terrains_and_back
    #[test]
    fn level_terrains_and_back() {
        let a = parse(r#"{"id": "a", "seed": 0}"#).unwrap();
        let b = parse(r#"{"id": "b", "seed": 1}"#).unwrap();
        let c = parse(r#"{"id": "c", "seed": 2}"#).unwrap();
        let mut level = obj(r#"{"version": 5}"#);
        set_level_terrains(&mut level, [a.clone()]);
        assert_eq!(Value::Object(level.clone()), parse(r#"{"version": 5, "terrain_data": {"id": "a", "seed": 0}}"#).unwrap());
        let lv = Value::Object(level.clone());
        assert_eq!(level_terrains(&lv), vec![a.as_object().unwrap()]);
        let mut level = obj(r#"{"version": 5}"#);
        set_level_terrains(&mut level, [a.clone(), b.clone(), c.clone()]);
        assert_eq!(level.get(FIRST_KEY), Some(&a));
        assert_eq!(level.get(ADDITIONAL_KEY), Some(&Value::Array(vec![b.clone(), c.clone()])));
        let lv = Value::Object(level.clone());
        assert_eq!(level_terrains(&lv).len(), 3);
        assert!(level_terrains(&parse(r#"{"version": 5}"#).unwrap()).is_empty());
        set_level_terrains(&mut level, []);
        assert_eq!(Value::Object(level), parse(r#"{"version": 5}"#).unwrap());
    }

    #[test]
    fn empty_and_odd_records_are_left_out() {
        let lv = parse(r#"{"terrain_data": {}, "additional_terrains": [1, {}, {"id": "x"}]}"#).unwrap();
        let got = level_terrains(&lv);
        assert_eq!(got.len(), 1);
        assert_eq!(record_id(&Value::Object(got[0].clone())), Some("x"));
    }

    #[test]
    fn chunks() {
        assert_eq!(record_chunks(&obj("{}")), 25);
        assert_eq!(record_chunks(&obj(r#"{"min_chunk_x": 0, "max_chunk_x": 127, "min_chunk_z": 0, "max_chunk_z": 127}"#)), 128 * 128);
        assert_eq!(record_chunks(&obj(r#"{"max_chunk_x": "abc"}"#)), 0);
        assert_eq!(record_chunks(&obj(r#"{"max_chunk_x": null}"#)), 0);
        assert_eq!(record_chunks(&obj(r#"{"max_chunk_x": -5}"#)), 0);
        assert_eq!(record_chunks(&obj(r#"{"max_chunk_x": "3", "min_chunk_x": 2.9}"#)), 2 * 5);
    }
}

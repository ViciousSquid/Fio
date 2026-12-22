//! The `.fiosave` format (`engine/savegame.py`): reading, validating,
//! migrating and writing a snapshot document, and the pure document helpers
//! (base-map identity and classification, Big World cell flattening).
//! Capturing and restoring a live session is the simulation's job.

use crate::fileio;
use crate::level::{masses_are_kg, migrate_legacy_records, MASS_UNIT_KEY, MASS_UNIT_KG};
use crate::pycompat::{self, PyExc};
use crate::validation::{validate_snapshot, ValidationError};
use fio_json::{DumpOptions, Map, Value};
use std::fmt;
use std::path::Path;

/// The save file format version.
pub const SAVE_VERSION: i64 = 3;
/// Marker key so a stray JSON file is never mistaken for a save.
pub const MAGIC: &str = "fio_savegame";
pub const SAVE_MODE_FULL: &str = "full";
pub const SAVE_MODE_DELTA: &str = "delta";
pub const SAVE_MODE_BOTH: &str = "both";
pub const VALID_SAVE_MODES: [&str; 3] = [SAVE_MODE_FULL, SAVE_MODE_DELTA, SAVE_MODE_BOTH];
pub const WORLD_MODE_BIGWORLD: &str = "bigworld";
/// The side of a Big World streaming cell (`plugins/bigworld/cell.py`).
pub const BIGWORLD_CELL: f64 = 512.0;
pub const BASE_EXACT: &str = "exact";
pub const BASE_RELATED: &str = "related";
pub const BASE_INCOMPATIBLE: &str = "incompatible";

/// A save that cannot be read. `kind` is the Python exception class
/// (`ValueError`, or `OverflowError` escaping validation); `Io` is `OSError`.
#[derive(Debug)]
pub enum SaveError {
    Invalid { kind: PyExc, message: String },
    Io(std::io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::Invalid { message, .. } => f.write_str(message),
            SaveError::Io(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for SaveError {}

fn invalid(message: String) -> SaveError {
    SaveError::Invalid {
        kind: PyExc::ValueError,
        message,
    }
}

/// `migrate_masses(data)`: a save written before kilograms, brought to
/// kilograms in place (level, delta level, cell deltas) and marked.
pub fn migrate_masses(data: &mut Map) {
    if !data.get(MAGIC).is_some_and(Value::truthy) || masses_are_kg(&Value::Object(data.clone())) {
        return;
    }
    let fix = |level: &mut Value| {
        if let Some(l) = level.as_object_mut() {
            migrate_legacy_records(l.get_mut("things"));
            if l.contains_key("version") {
                l.insert(MASS_UNIT_KEY, Value::Str(MASS_UNIT_KG.into()));
            }
        }
    };
    if let Some(l) = data.get_mut("level") {
        fix(l);
    }
    // (data.get("delta") or {}).get("level")
    if let Some(Value::Object(delta)) = data.get_mut("delta").filter(|v| v.truthy()) {
        if let Some(l) = delta.get_mut("level") {
            fix(l);
        }
    }
    if let Some(Value::Object(cells)) = data.get_mut("cell_deltas").filter(|v| v.truthy()) {
        for (_, l) in cells.iter_mut() {
            fix(l);
        }
    }
    data.insert(MASS_UNIT_KEY, Value::Str(MASS_UNIT_KG.into()));
}

/// `read(path)`'s checks on already-loaded text. `path` is used in the
/// messages exactly as Python formats them.
pub fn read_text(path: &str, text: &str) -> Result<Map, SaveError> {
    if text.starts_with('\u{feff}') {
        return Err(invalid(
            "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)".into(),
        ));
    }
    let v = fio_json::parse(text).map_err(|e| invalid(e.to_string()))?;
    let mut data = match v {
        Value::Object(m) if m.get(MAGIC).is_some_and(Value::truthy) => m,
        _ => return Err(invalid(format!("'{path}' is not a Fio save file"))),
    };
    let ver = data.get("save_version").cloned().unwrap_or(Value::Int(0));
    let newer = match &ver {
        Value::Int(i) => *i > SAVE_VERSION,
        Value::BigInt(s) => !s.starts_with('-'),
        Value::Float(f) => *f > SAVE_VERSION as f64,
        other => {
            return Err(invalid(format!(
                "'{path}' has an invalid save_version: {}",
                pycompat::repr(other)
            )))
        }
    };
    if newer {
        return Err(invalid(format!(
            "save '{path}' is version {}, newer than this build supports (v{SAVE_VERSION})",
            pycompat::str_of(&ver)
        )));
    }
    if let Err(ValidationError { kind, message }) = validate_snapshot(&data) {
        if kind != PyExc::ValueError {
            return Err(SaveError::Invalid { kind, message });
        }
        let base = Path::new(path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Err(invalid(format!("'{base}' is not a valid save: {message}")));
    }
    migrate_masses(&mut data);
    Ok(data)
}

/// `read(path)`: read, validate and migrate a save file.
pub fn read(path: impl AsRef<Path>) -> Result<Map, SaveError> {
    let p = path.as_ref();
    let bytes = std::fs::read(p).map_err(SaveError::Io)?;
    let shown = p.display().to_string();
    let text = String::from_utf8(bytes).map_err(|e| {
        invalid(format!(
            "'utf-8' codec can't decode byte at position {}",
            e.utf8_error().valid_up_to()
        ))
    })?;
    read_text(&shown, &text)
}

/// The layout a save is written in: `indent=2, allow_nan=False`.
pub fn save_layout() -> DumpOptions {
    DumpOptions {
        indent: Some(2),
        allow_nan: false,
        ..Default::default()
    }
}

/// `write(path, snapshot)`: parent directories created, written atomically;
/// a NaN or infinity is refused before the old file is touched.
pub fn write(path: impl AsRef<Path>, snapshot: &Map) -> std::io::Result<()> {
    let path = path.as_ref();
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    fileio::write_json_atomic(path, &Value::Object(snapshot.clone()), &save_layout())
}

/// `_flatten_cell_deltas(cell_deltas)`: every cell's records in one partial level.
pub fn flatten_cell_deltas(cell_deltas: &Map) -> Map {
    flatten_cells_owned(cell_deltas.clone())
}

fn flatten_cells_owned(cells: Map) -> Map {
    let (mut things, mut brushes) = (Vec::new(), Vec::new());
    for (_, cell) in cells {
        let Value::Object(mut cell) = cell else {
            continue;
        };
        for (key, out) in [("things", &mut things), ("brushes", &mut brushes)] {
            if let Some(Value::Array(records)) = cell.remove(key) {
                out.extend(records);
            }
        }
    }
    let mut out = Map::new();
    out.insert("things", Value::Array(things));
    out.insert("brushes", Value::Array(brushes));
    out
}

/// `_base_map_identity(base_level, map_name)`: name, a 16-hex SHA-1
/// fingerprint over the sorted thing and brush ids, and their counts.
/// (Ids are assumed to be strings, as every saved id is.)
pub fn base_map_identity(base_level: &Value, map_name: &str) -> Map {
    let things: Vec<&str> = records(base_level, "things")
        .iter()
        .filter_map(thing_record_id)
        .collect();
    let brushes: Vec<&str> = records(base_level, "brushes")
        .iter()
        .filter_map(brush_record_id)
        .collect();
    identity_of_ids(things, brushes, map_name)
}

/// [`base_map_identity`] from the base's ids alone, in any order (empty
/// ones are nobody's).
pub fn identity_of_ids<'a>(
    mut thing_ids: Vec<&'a str>,
    mut brush_ids: Vec<&'a str>,
    map_name: &str,
) -> Map {
    for ids in [&mut thing_ids, &mut brush_ids] {
        ids.retain(|i| !i.is_empty());
        ids.sort_unstable();
    }
    let raw = format!("{}\0{}", thing_ids.join("\n"), brush_ids.join("\n"));
    let digest = sha1(raw.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let name = map_name.rsplit('/').next().unwrap_or("");
    let mut m = Map::new();
    m.insert("name", Value::Str(name.to_string()));
    m.insert("fingerprint", Value::Str(hex[..16].to_string()));
    m.insert("thing_count", Value::Int(thing_ids.len() as i64));
    m.insert("brush_count", Value::Int(brush_ids.len() as i64));
    m
}

/// `classify_base_map(data, current_level, current_map_name)`.
pub fn classify_base_map(
    data: &Map,
    current_level: &Value,
    current_map_name: &str,
) -> &'static str {
    let current = base_map_identity(current_level, current_map_name);
    classify_identity(data, &current, current_level)
}

/// [`classify_base_map`] with the current map's identity worked out
/// already. `current_level` is only asked for its ids, and only by a save
/// with a whole level in it (`both`).
fn classify_identity(data: &Map, current: &Map, current_level: &Value) -> &'static str {
    let base = match data.get("base_map") {
        Some(Value::Object(b)) if !b.is_empty() => b,
        _ => return BASE_RELATED,
    };
    if let Some(fp) = base.get("fingerprint").filter(|v| v.truthy()) {
        if Some(fp) == current.get("fingerprint") {
            return BASE_EXACT;
        }
    }
    let same_name = base
        .get("name")
        .is_some_and(|n| n.truthy() && Some(n) == current.get("name"));
    let ids_of = |level: Option<&Value>| -> std::collections::HashSet<String> {
        level
            .and_then(|l| l.get("things"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.get("properties").and_then(|p| p.get("id")))
                    .filter(|v| !v.is_null())
                    .map(pycompat::repr)
                    .collect()
            })
            .unwrap_or_default()
    };
    let base_ids = ids_of(data.get("level"));
    if base_ids.is_empty() {
        return if same_name {
            BASE_RELATED
        } else {
            BASE_INCOMPATIBLE
        };
    }
    let live_ids = ids_of(Some(current_level));
    let overlap = base_ids.intersection(&live_ids).count() as f64 / base_ids.len() as f64;
    if same_name || overlap >= 0.5 {
        BASE_RELATED
    } else {
        BASE_INCOMPATIBLE
    }
}

// ---------------------------------------------------------------------------
// The document half of a save's three strategies
// ---------------------------------------------------------------------------

/// The keys play changes in a GUI's layout, and in its elements
/// (`gui_surface.RUNTIME_LAYOUT_KEYS`, `RUNTIME_ELEMENT_KEYS`).
pub const GUI_LAYOUT_KEYS: [&str; 4] = ["enabled", "page", "params", "background"];
pub const GUI_ELEMENT_KEYS: [&str; 5] = ["text", "visible", "enabled", "selected", "items"];
/// A brush record's GUI screens as play left them (`GUI_STATE_KEY`).
pub const GUI_STATE_KEY: &str = "gui_state";
/// `_BRUSH_OVERLAY_KEYS`: the brush keys a restore may write (sorted; the
/// two first are not gravity's).
pub const BRUSH_OVERLAY_KEYS: [&str; 6] = [
    "hidden",
    "tint",
    "gravity_blend_time",
    "gravity_direction",
    "gravity_enabled",
    "gravity_strength",
];

/// `_BRUSH_GRAVITY_KEYS`.
pub fn is_gravity_key(key: &str) -> bool {
    key.starts_with("gravity_")
}

/// Python's `==` between two JSON values: numbers by value whatever their
/// spelling (`1 == 1.0 == True`), objects whatever their keys' order.
pub fn same_value(a: &Value, b: &Value) -> bool {
    let number = |v: &Value| match v {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    };
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same_value(a, b))
        }
        (Value::Object(x), Value::Object(y)) => same_map(x, y, |_| false),
        _ => match (number(a), number(b)) {
            (Some(x), Some(y)) => x == y,
            (None, None) => a == b,
            _ => false,
        },
    }
}

/// Two objects equal but for the keys `skip` leaves out of the comparison.
fn same_map(a: &Map, b: &Map, skip: impl Fn(&str) -> bool) -> bool {
    let count = |m: &Map| m.keys().filter(|k| !skip(k)).count();
    count(a) == count(b)
        && a.iter()
            .filter(|(k, _)| !skip(k))
            .all(|(k, x)| b.get(k).is_some_and(|y| same_value(x, y)))
}

fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(v) if v.truthy() => pycompat::str_of(v),
        _ => String::new(),
    }
}

/// `gui_surface.runtime_state(faces)`: what play changed in a brush's GUIs.
pub fn gui_runtime_state(faces: &Value) -> Option<Value> {
    let faces = faces.as_object().filter(|m| !m.is_empty())?;
    let mut out = Map::new();
    for (key, layout) in faces.iter() {
        let Some(layout) = layout.as_object() else {
            continue;
        };
        let mut entry = Map::new();
        for name in GUI_LAYOUT_KEYS {
            if let Some(v) = layout.get(name) {
                entry.insert(name, v.clone());
            }
        }
        let mut named = Map::new();
        for element in layout
            .get("elements")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(element) = element.as_object() else {
                continue;
            };
            let name = text_of(element.get("name"));
            if name.is_empty() || named.contains_key(&name) {
                continue;
            }
            let mut held = Map::new();
            for field in GUI_ELEMENT_KEYS {
                if let Some(v) = element.get(field) {
                    held.insert(field, v.clone());
                }
            }
            named.insert(name, Value::Object(held));
        }
        entry.insert("elements", Value::Object(named));
        out.insert(key.clone(), Value::Object(entry));
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// `gui_surface.restore_runtime_state(brush, state)` onto a `gui_faces`
/// value: only faces and elements both have. Whether anything was restored.
pub fn restore_gui_state(faces: &mut Value, state: &Value) -> bool {
    let (Some(held), Some(state)) = (faces.as_object_mut(), state.as_object()) else {
        return false;
    };
    let mut restored = false;
    for (key, entry) in state.iter() {
        let (Some(layout), Some(entry)) = (
            held.get_mut(key).and_then(Value::as_object_mut),
            entry.as_object(),
        ) else {
            continue;
        };
        for name in GUI_LAYOUT_KEYS {
            if let Some(v) = entry.get(name) {
                layout.insert(name, v.clone());
            }
        }
        let saved = entry.get("elements").and_then(Value::as_object);
        for element in layout
            .get_mut("elements")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            let Some(element) = element.as_object_mut() else {
                continue;
            };
            let Some(values) = saved
                .and_then(|s| s.get(&text_of(element.get("name"))))
                .and_then(Value::as_object)
            else {
                continue;
            };
            for field in GUI_ELEMENT_KEYS {
                if let Some(v) = values.get(field) {
                    element.insert(field, v.clone());
                }
            }
        }
        restored = true;
    }
    restored
}

/// `_gui_state(b_data)`: a delta record's own `gui_state`, else read from a
/// whole record's `gui_faces`.
pub fn gui_state_of(brush: &Map) -> Option<Value> {
    match brush.get(GUI_STATE_KEY) {
        Some(Value::Null) => None,
        Some(v) => Some(v.clone()),
        None => brush
            .get("gui_faces")
            .filter(|v| v.truthy())
            .and_then(gui_runtime_state),
    }
}

/// `_brush_overlay(b_data)`: the gameplay-mutable slice of a brush record.
fn brush_overlay(brush: &Map) -> Map {
    let mut out = Map::new();
    for k in BRUSH_OVERLAY_KEYS {
        if let Some(v) = brush.get(k) {
            out.insert(k, v.clone());
        }
    }
    if let Some(gui) = gui_state_of(brush) {
        out.insert(GUI_STATE_KEY, gui);
    }
    out
}

/// `(t_data.get("properties") or {}).get("id")`, when it names anything.
pub fn thing_record_id(thing: &Value) -> Option<&str> {
    thing
        .get("properties")?
        .get("id")?
        .as_str()
        .filter(|s| !s.is_empty())
}

/// `_is_store_record(t_data)`.
pub fn is_store_record(thing: &Map) -> bool {
    thing
        .get("properties")
        .and_then(|p| p.get("type"))
        .and_then(Value::as_str)
        == Some("logic_state")
}

/// `_store_values(t_data)`: a LogicState record's values (`None`: `{}`).
pub fn store_values(thing: &Map) -> Option<&Map> {
    match thing.get("runtime_data") {
        Some(Value::Object(m)) => Some(m),
        _ => thing.get("properties")?.get("initial_data")?.as_object(),
    }
}

/// Whether two thing records' gameplay state is the same
/// (`_thing_state(a) == _thing_state(b)`): position, public properties, a
/// LogicState's values.
fn same_thing_state(a: &Map, b: &Map) -> bool {
    let (null, none) = (Value::Null, Map::new());
    if !same_value(a.get("pos").unwrap_or(&null), b.get("pos").unwrap_or(&null)) {
        return false;
    }
    let pa = a
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&none);
    let pb = b
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&none);
    // A flag that is off and one that is not there are the same (Rust-only:
    // Python records the thing, as an unchanged one).
    let flags = ["hidden", "disabled"];
    if !same_map(pa, pb, |k| k.starts_with('_') || flags.contains(&k)) {
        return false;
    }
    let on = |m: &Map, k: &str| m.get(k).is_some_and(Value::truthy);
    if flags.iter().any(|k| on(pa, k) != on(pb, k)) {
        return false;
    }
    match (is_store_record(a), is_store_record(b)) {
        (false, false) => true,
        (true, true) => same_map(
            store_values(a).unwrap_or(&none),
            store_values(b).unwrap_or(&none),
            |_| false,
        ),
        _ => false,
    }
}

fn records<'a>(level: &'a Value, key: &str) -> &'a [Value] {
    level
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn brush_record_id(brush: &Value) -> Option<&str> {
    brush.get("id")?.as_str().filter(|s| !s.is_empty())
}

/// `compute_delta_level(base_level, live_level)`: the records that changed
/// from the base, matched by UUID; a brush's as its overlay slice.
pub fn compute_delta_level(base: &Value, live: &Value) -> Value {
    use std::collections::HashMap;
    let base_things: HashMap<&str, &Map> = records(base, "things")
        .iter()
        .filter_map(|t| Some((thing_record_id(t)?, t.as_object()?)))
        .collect();
    let base_brushes: HashMap<&str, &Map> = records(base, "brushes")
        .iter()
        .filter_map(|b| Some((brush_record_id(b)?, b.as_object()?)))
        .collect();
    let mut things = Vec::new();
    for t in records(live, "things") {
        let (Some(id), Some(rec)) = (thing_record_id(t), t.as_object()) else {
            continue;
        };
        if !base_things
            .get(id)
            .is_some_and(|b| same_thing_state(b, rec))
        {
            things.push(t.clone());
        }
    }
    let mut brushes = Vec::new();
    for b in records(live, "brushes") {
        let (Some(id), Some(rec)) = (brush_record_id(b), b.as_object()) else {
            continue;
        };
        let overlay = brush_overlay(rec);
        let hidden = |m: &Map| m.get("hidden").is_some_and(Value::truthy);
        if base_brushes.get(id).is_some_and(|b| {
            same_map(&brush_overlay(b), &overlay, |k| k == "hidden") && hidden(b) == hidden(rec)
        }) {
            continue;
        }
        let mut entry = Map::new();
        entry.insert("id", Value::Str(id.into()));
        for (k, v) in overlay.into_entries() {
            entry.insert(k, v);
        }
        if rec.get("is_gravity_volume").is_some_and(Value::truthy) {
            // Every gravity key it has: one it lacks is the default.
            entry.insert("is_gravity_volume", Value::Bool(true));
        }
        brushes.push(Value::Object(entry));
    }
    let mut out = Map::new();
    out.insert("things", Value::Array(things));
    out.insert("brushes", Value::Array(brushes));
    Value::Object(out)
}

/// `normalize_base_level`'s last step on a map read through the editor's own
/// pipeline (`fio_world::load`): the base's stores hold the authored values.
pub fn forget_runtime_data(level: &mut Value) {
    let things = level.as_object_mut().and_then(|m| m.get_mut("things"));
    for t in things.and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(rec) = t.as_object_mut().filter(|r| is_store_record(r)) {
            rec.remove("runtime_data");
        }
    }
}

/// `build_snapshot(save_mode, base_level)` from the full snapshot of a
/// session: `full` as it is, `delta` and `both` with only what differs from
/// `base` (without one, a full save: a save is never lost for want of it).
pub fn with_mode(full: Map, mode: &str, base: Option<&Value>) -> Map {
    let base = base.filter(|b| b.truthy());
    let (false, Some(base)) = (mode == SAVE_MODE_FULL, base) else {
        return full;
    };
    let empty = Value::Object(Map::new());
    let level = full.get("level").unwrap_or(&empty);
    let map_name = full
        .get("map")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut delta = Map::new();
    delta.insert("level", compute_delta_level(base, level));
    let base_map = base_map_identity(base, &map_name);
    let mut out = Map::new();
    let mut full = full;
    let mut take = |k: &str| full.remove(k).unwrap_or(Value::Null);
    out.insert(MAGIC, Value::Bool(true));
    out.insert("save_version", Value::Int(SAVE_VERSION));
    out.insert(MASS_UNIT_KEY, Value::Str(MASS_UNIT_KG.into()));
    out.insert("saved_at", take("saved_at"));
    out.insert("map", Value::Str(map_name));
    out.insert("base_map", Value::Object(base_map));
    out.insert("delta", Value::Object(delta));
    for k in ["player", "player2", "runtime"] {
        out.insert(k, take(k));
    }
    if mode == SAVE_MODE_BOTH {
        out.insert("save_mode", Value::Str(SAVE_MODE_BOTH.into()));
        out.insert("level", take("level"));
    } else {
        out.insert("save_mode", Value::Str(SAVE_MODE_DELTA.into()));
    }
    out
}

/// `cell_key_for_pos(pos)`: the registry key of the streaming cell a
/// position is in.
fn cell_key(pos: Option<&Value>) -> String {
    let at = |i: usize| {
        pos.and_then(Value::as_array)?
            .get(i)?
            .as_f64()
            .filter(|v| v.is_finite())
    };
    let cell = |v: f64| (v / BIGWORLD_CELL).floor() as i64;
    match (at(0), at(2)) {
        (Some(x), Some(z)) => format!("{},{}", cell(x), cell(z)),
        _ => "0,0".into(),
    }
}

/// `build_cell_delta_registry(base, live)`: the delta filed by streaming
/// cell. `live` may be a partial level, as long as it holds every record
/// that differs from `base`.
pub fn cell_deltas(base: &Value, live: &Value) -> Map {
    use std::collections::HashMap;
    let delta = compute_delta_level(base, live);
    let mut cells = Map::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut file = |key: String, kind: &str, record: Value| {
        let next = at.len();
        let i = *at.entry(key).or_insert_with_key(|key| {
            let mut cell = Map::new();
            cell.insert("things", Value::Array(Vec::new()));
            cell.insert("brushes", Value::Array(Vec::new()));
            cells.insert(key.as_str(), Value::Object(cell));
            next
        });
        let list = cells
            .value_at_mut(i)
            .as_object_mut()
            .and_then(|c| c.get_mut(kind));
        list.and_then(Value::as_array_mut)
            .expect("a cell's list")
            .push(record);
    };
    let Value::Object(mut delta) = delta else {
        unreachable!("a level")
    };
    let mut take = |key: &str| match delta.remove(key) {
        Some(Value::Array(a)) => a,
        _ => Vec::new(),
    };
    for t in take("things") {
        file(cell_key(t.get("pos")), "things", t);
    }
    let places: HashMap<&str, &Value> = records(live, "brushes")
        .iter()
        .filter_map(|b| Some((brush_record_id(b)?, b.get("pos")?)))
        .collect();
    for b in take("brushes") {
        let pos = brush_record_id(&b).and_then(|id| places.get(id)).copied();
        file(cell_key(pos), "brushes", b);
    }
    cells
}

/// `build_snapshot(world_mode="bigworld")`: `full` as a Big World save, its
/// level replaced by what differs from `base`, filed by cell. A Big World
/// save is always a delta, whatever the save mode. `identity` is the base
/// world's ([`identity_of_ids`]); `base` and the level of `full` may leave
/// out what is the same in both.
pub fn bigworld_save(mut full: Map, base: &Value, mut identity: Map) -> Map {
    let level = full.remove("level").unwrap_or(Value::Null);
    identity.insert("world_mode", Value::Str(WORLD_MODE_BIGWORLD.into()));
    let mut take = |k: &str| full.remove(k).unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert(MAGIC, Value::Bool(true));
    out.insert("save_version", Value::Int(SAVE_VERSION));
    out.insert(MASS_UNIT_KEY, Value::Str(MASS_UNIT_KG.into()));
    out.insert("save_mode", Value::Str(SAVE_MODE_DELTA.into()));
    out.insert("world_mode", Value::Str(WORLD_MODE_BIGWORLD.into()));
    out.insert("saved_at", take("saved_at"));
    out.insert("map", take("map"));
    out.insert("base_map", Value::Object(identity));
    out.insert("cell_deltas", Value::Object(cell_deltas(base, &level)));
    for k in ["player", "player2", "runtime"] {
        out.insert(k, take(k));
    }
    out
}

/// What [`plan`] decided a save restores.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The partial or whole levels to overlay, in order: a delta's base
    /// records it does not mention, then the delta, or the full level.
    pub levels: Vec<Value>,
    /// A Big World save: the session puts back as authored whatever it has
    /// changed and `levels` does not mention, from what it knows itself
    /// (the base map is not needed for it).
    pub rest_authored: bool,
    pub player: Option<Value>,
    pub runtime: Map,
    /// The ids of the saved level's brushes, in its order (a save that has
    /// one): what the index a door's or mover's state is kept by meant.
    pub brush_ids: Option<Vec<Option<String>>>,
    /// `restore_auto`'s report: the mode used and its warning ("" for none).
    pub mode: &'static str,
    pub warning: &'static str,
}

/// The words in a refused delta's message that ask for the prompt
/// (`_load_from_editor` looks for them).
pub const DIFFERENT_BASE: &str = "different base map";
/// The same words of a Big World save's refusal.
pub const DIFFERENT_WORLD: &str = "different world";

/// Whether a refusal is one the player may overrule ([`plan`]'s `force`).
pub fn can_be_forced(refusal: &str) -> bool {
    refusal.contains(DIFFERENT_BASE) || refusal.contains(DIFFERENT_WORLD)
}

/// Whether `data` is a Big World save (its changes kept per cell).
pub fn is_bigworld(data: &Map) -> bool {
    data.get("world_mode").and_then(Value::as_str) == Some(WORLD_MODE_BIGWORLD)
}

/// `_restore_bigworld` up to the point where it changes anything: every
/// cell's records in one level, or why the save is refused. `identity` is
/// the current world's ([`base_map_identity`]); `force` takes the save
/// whatever its world, and nothing it does not mention is put back.
pub fn plan_bigworld(mut data: Map, identity: &Map, force: bool) -> Result<Plan, SaveError> {
    if !data.get(MAGIC).is_some_and(Value::truthy) {
        return Err(invalid("not a Fio save file".into()));
    }
    migrate_masses(&mut data);
    let class = if force {
        BASE_EXACT
    } else {
        classify_identity(&data, identity, &Value::Null)
    };
    if class == BASE_INCOMPATIBLE {
        let name = data
            .get("base_map")
            .and_then(|b| b.get("name"))
            .map_or("?".into(), pycompat::str_of);
        return Err(invalid(format!(
            "this Big World save was made on a {DIFFERENT_WORLD} ('{name}'); load that world first"
        )));
    }
    let level = match data.remove("cell_deltas") {
        Some(Value::Object(cells)) => flatten_cells_owned(cells),
        _ => Map::new(),
    };
    Ok(Plan {
        levels: vec![Value::Object(level)],
        rest_authored: !force,
        player: data.remove("player").filter(Value::truthy),
        runtime: match data.remove("runtime") {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        },
        brush_ids: None,
        mode: SAVE_MODE_DELTA,
        warning: match class {
            BASE_RELATED => {
                "base world changed since this save; applied by UUID, missing entities skipped"
            }
            _ => "",
        },
    })
}

/// `restore_auto` up to the point where it changes anything: which levels to
/// overlay, or why the save is refused. `base` is the map as loaded; `force`
/// applies a delta whatever its base (`_confirm_force_delta`: Python then
/// passes no base level, and nothing is put back first).
pub fn plan(
    mut data: Map,
    base: Option<&Value>,
    map_name: &str,
    force: bool,
) -> Result<Plan, SaveError> {
    if !data.get(MAGIC).is_some_and(Value::truthy) {
        return Err(invalid("not a Fio save file".into()));
    }
    if is_bigworld(&data) {
        let nothing = Value::Null;
        return plan_bigworld(
            data,
            &base_map_identity(base.unwrap_or(&nothing), map_name),
            force,
        );
    }
    migrate_masses(&mut data);
    let mode = match data.get("save_mode") {
        None | Some(Value::Null) => SAVE_MODE_FULL.to_string(),
        Some(Value::Str(s)) => s.clone(),
        Some(other) => {
            return Err(invalid(format!(
                "unknown save_mode {}",
                pycompat::repr(other)
            )))
        }
    };
    let object = |v: Option<Value>| match v {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let level_or_empty =
        |v: Option<Value>| v.filter(Value::truthy).unwrap_or(Value::Object(Map::new()));
    let brush_ids: Option<Vec<Option<String>>> = data
        .get("level")
        .and_then(|l| l.get("brushes"))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|b| brush_record_id(b).map(String::from))
                .collect()
        });
    let done = |mut data: Map, levels: Vec<Value>, mode, warning| Plan {
        brush_ids: brush_ids.clone(),
        levels,
        rest_authored: false,
        player: data.remove("player").filter(Value::truthy),
        runtime: object(data.remove("runtime")),
        mode,
        warning,
    };
    let full = |mut data: Map, warning| {
        let level = level_or_empty(data.remove("level"));
        done(data, vec![level], SAVE_MODE_FULL, warning)
    };
    let delta = |mut data: Map, base: Option<&Value>, warning| {
        let level = level_or_empty(object(data.remove("delta")).remove("level"));
        let mut levels = Vec::new();
        levels.extend(base.map(|b| not_in(b, &level)));
        levels.push(level);
        done(data, levels, SAVE_MODE_DELTA, warning)
    };
    if mode == SAVE_MODE_FULL {
        return Ok(full(data, ""));
    }
    if mode != SAVE_MODE_DELTA && mode != SAVE_MODE_BOTH {
        return Err(invalid(format!(
            "unknown save_mode {}",
            pycompat::repr(&Value::Str(mode))
        )));
    }
    if force {
        return Ok(delta(data, None, ""));
    }
    let empty = Value::Object(Map::new());
    let class = classify_base_map(&data, base.unwrap_or(&empty), map_name);
    if mode == SAVE_MODE_DELTA {
        if class == BASE_INCOMPATIBLE {
            let name = data
                .get("base_map")
                .and_then(|b| b.get("name"))
                .map_or("?".into(), pycompat::str_of);
            return Err(invalid(format!(
                "this delta save was made on a {DIFFERENT_BASE} ('{name}'); load that map first, or use a full/both save"
            )));
        }
        let warning = if class == BASE_RELATED {
            "base map has changed since this delta was saved; applied by UUID, entities that no longer exist were skipped"
        } else {
            ""
        };
        return Ok(delta(data, base, warning));
    }
    match class {
        BASE_EXACT => Ok(delta(data, base, "")),
        BASE_RELATED => Ok(delta(
            data,
            base,
            "base map changed; applied delta by UUID, missing entities skipped",
        )),
        _ => Ok(full(
            data,
            "base map incompatible; restored from the full fallback snapshot",
        )),
    }
}

/// `restore_delta`'s first overlay: the base's records the delta says
/// nothing about.
fn not_in(base: &Value, delta: &Value) -> Value {
    use std::collections::HashSet;
    let things: HashSet<&str> = records(delta, "things")
        .iter()
        .filter_map(thing_record_id)
        .collect();
    let brushes: HashSet<&str> = records(delta, "brushes")
        .iter()
        .filter_map(brush_record_id)
        .collect();
    let keep = |key: &str, id: fn(&Value) -> Option<&str>, named: &HashSet<&str>| {
        let left = records(base, key)
            .iter()
            .filter(|r| !id(r).is_some_and(|i| named.contains(i)));
        Value::Array(left.cloned().collect())
    };
    let mut out = Map::new();
    out.insert("things", keep("things", thing_record_id, &things));
    out.insert("brushes", keep("brushes", brush_record_id, &brushes));
    Value::Object(out)
}

/// SHA-1 (for the base-map fingerprint; `hashlib.sha1`).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[4 * i],
                block[4 * i + 1],
                block[4 * i + 2],
                block[4 * i + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

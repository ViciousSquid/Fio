//! Structural validation for maps and save games (`engine/level_validation.py`).
//!
//! Every check, its order and its message text follow the Python exactly, so
//! the first error reported for a document is the one Python raises. Errors
//! are [`ValidationError`]s carrying the Python exception class: nearly always
//! `ValueError`, but an integer too large for a float reaching
//! `math.isfinite` raises `OverflowError` in Python, and does here too.

use crate::pycompat::{self, PyExc};
use fio_json::{Map, Value};
use std::fmt;
use std::sync::OnceLock;

/// A refused document: the Python exception class and its message.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidationError {
    pub kind: PyExc,
    pub message: String,
}

impl ValidationError {
    pub fn value(message: impl Into<String>) -> Self {
        ValidationError { kind: PyExc::ValueError, message: message.into() }
    }
    fn overflow() -> Self {
        ValidationError { kind: PyExc::OverflowError, message: "int too large to convert to float".into() }
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ValidationError {}

type R<T> = Result<T, ValidationError>;

fn fail<T>(message: String) -> R<T> {
    Err(ValidationError::value(message))
}

/// Brush fields that are always objects.
pub const BRUSH_OBJECT_FIELDS: [&str; 7] =
    ["textures", "uv_scale", "uv_angle", "uv_shift", "uv_offset", "uv_natural", "geometry"];
/// Brush scalars play start converts with `float()`.
pub const BRUSH_NUMBER_FIELDS: [&str; 5] = ["door_speed", "door_distance", "door_lip", "speed", "distance"];
const RUNTIME_NUMBERS: [&str; 9] = [
    "player_health", "player_max_health", "player_armor", "player2_health",
    "player2_max_health", "player_ammo", "player_rockets", "overhead_height", "overhead_tilt",
];
const RUNTIME_STRINGS: [&str; 4] = ["current_hud_message", "active_weapon", "camera_mode", "overhead_orientation"];
const PLAYER_VECTORS: [&str; 2] = ["pos", "velocity"];
const PLAYER_NUMBERS: [&str; 3] = ["angle", "pitch", "camera_height"];

#[derive(Clone, Copy)]
enum Check {
    Num,
    Vec,
    Bool,
    Str,
}

/// `_STATE_SCHEMAS`, in the dict's order.
const STATE_SCHEMAS: [(&str, &[(&str, Check)]); 5] = [
    ("door_states", &[
        ("progress", Check::Num), ("open_timer", Check::Num), ("speed", Check::Num),
        ("distance", Check::Num), ("state", Check::Str), ("direction", Check::Vec),
    ]),
    ("mover_states", &[("progress", Check::Num), ("forward", Check::Bool)]),
    ("mover_path_states", &[
        ("lerp_t", Check::Num), ("wait_remaining", Check::Num), ("waiting", Check::Bool),
        ("current_node", Check::Str), ("origin", Check::Vec), ("stop_here", Check::Bool),
    ]),
    ("timer_states", &[
        ("interval", Check::Num), ("remaining", Check::Num), ("elapsed", Check::Num), ("last_fire", Check::Num),
    ]),
    ("monster_states", &[
        ("shoot_timer", Check::Num), ("anim_timer", Check::Num), ("vel_y", Check::Num), ("in_sight", Check::Bool),
    ]),
];

fn state_required(family: &str) -> &'static [&'static str] {
    if family == "mover_path_states" {
        &["lerp_t", "wait_remaining", "waiting", "current_node", "origin"]
    } else {
        &[]
    }
}

/// Largest coordinate a map may place anything at.
pub const WORLD_COORDINATE_LIMIT: f64 = 1.0e7;
const WORLD_LIMIT_TEXT: &str = "1e+07"; // f"{WORLD_COORDINATE_LIMIT:g}"
/// The most 512-unit cells one brush's footprint may cover.
pub const MAX_FOOTPRINT_CELLS: f64 = (1u64 << 18) as f64;
const CELL: f64 = 512.0;
/// Most planes one angled brush may have.
pub const MAX_BRUSH_PLANES: usize = 256;

/// `terrain_data` scalars the terrain converts or does arithmetic with.
pub const TERRAIN_NUMBER_FIELDS: [&str; 15] = [
    "chunk_size", "mesh_scale", "base_resolution", "offset_x", "offset_y", "offset_z",
    "min_chunk_x", "max_chunk_x", "min_chunk_z", "max_chunk_z", "grass_density", "grass_height",
    "sculpt_grid_resolution", "texture_paint_resolution", "heightmap_strength",
];
pub const TERRAIN_OBJECT_FIELDS: [&str; 2] = ["appearance", "custom_biome"];
pub const TERRAIN_LIST_FIELDS: [&str; 7] = [
    "sculpt_offsets", "sculpt_tiles", "csg_subtractions", "texture_paint",
    "texture_paint_base", "paint_stamps", "texture_stamps",
];
pub const TERRAIN_BIOME_NUMBER_FIELDS: [&str; 14] = [
    "base_height", "height_scale", "hills_scale", "hills_intensity", "mountains_scale",
    "mountains_intensity", "mountains_sharpness", "valleys_scale", "valleys_depth",
    "plateaus_scale", "plateaus_intensity", "plateaus_flatness", "tree_density",
    "terrain_height_scale",
];
/// Largest terrain seed (`2**32 - 1 - 2000`).
pub const TERRAIN_SEED_MAX: i64 = (1i64 << 32) - 1 - 2000;

/// `engine.items.ITEM_IDS`.
pub const ITEM_IDS: [&str; 5] = ["gun1", "gun2", "gun3", "custom1", "custom2"];
/// `engine.items.CUSTOM_ITEM_IDS`.
pub const CUSTOM_ITEM_IDS: [&str; 2] = ["custom1", "custom2"];

/// `finite_number(value)`: a real, finite number — not a bool, string, NaN
/// or infinity. An integer too large for a float is `OverflowError`, as
/// `math.isfinite` raises it.
pub fn finite_number(v: &Value) -> R<bool> {
    match v {
        Value::Int(_) => Ok(true),
        Value::Float(f) => Ok(f.is_finite()),
        Value::BigInt(s) => {
            let f: f64 = s.parse().unwrap_or(f64::INFINITY);
            if f.is_finite() { Ok(true) } else { Err(ValidationError::overflow()) }
        }
        _ => Ok(false),
    }
}

/// `int(sys.float_info.max)` in decimal, built once.
fn largest_float_digits() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(|| {
        // (2**53 - 1) * 2**971, in base 1e9 limbs (little-endian).
        let mut limbs: Vec<u64> = vec![(1u64 << 53) - 1];
        let norm = |limbs: &mut Vec<u64>| {
            let mut carry = 0u64;
            for l in limbs.iter_mut() {
                let v = *l + carry;
                *l = v % 1_000_000_000;
                carry = v / 1_000_000_000;
            }
            while carry > 0 {
                limbs.push(carry % 1_000_000_000);
                carry /= 1_000_000_000;
            }
        };
        norm(&mut limbs);
        for _ in 0..971 {
            for l in limbs.iter_mut() {
                *l *= 2;
            }
            norm(&mut limbs);
        }
        let mut s = limbs.last().unwrap().to_string();
        for l in limbs.iter().rev().skip(1) {
            s.push_str(&format!("{l:09}"));
        }
        s
    })
}

/// `_unusable_number(value)`: NaN, infinite, or an integer no float holds.
pub fn unusable_number(v: &Value) -> bool {
    match v {
        Value::Float(f) => !f.is_finite(),
        Value::BigInt(s) => {
            let digits = s.trim_start_matches(['-', '+']);
            let digits = digits.trim_start_matches('0');
            let max = largest_float_digits();
            digits.len() > max.len() || (digits.len() == max.len() && digits > max)
        }
        _ => false,
    }
}

/// `_vector(value)`: three finite numbers.
pub fn vector(v: &Value) -> R<bool> {
    let Some(a) = v.as_array() else { return Ok(false) };
    if a.len() != 3 {
        return Ok(false);
    }
    for x in a {
        if !finite_number(x)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn abs_value(v: &Value) -> f64 {
    match v {
        Value::Int(i) => (*i as f64).abs(),
        Value::Float(f) => f.abs(),
        // At least 2**63 in magnitude: beyond every limit used here.
        Value::BigInt(_) => f64::INFINITY,
        _ => f64::NAN,
    }
}

/// `_world_vector(value)`.
pub fn world_vector(v: &Value) -> R<bool> {
    Ok(vector(v)? && v.as_array().unwrap().iter().all(|x| abs_value(x) <= WORLD_COORDINATE_LIMIT))
}

fn footprint_cells(size: &Value) -> f64 {
    let a = size.as_array().unwrap();
    (abs_value(&a[0]) / CELL + 2.0) * (abs_value(&a[2]) / CELL + 2.0)
}

fn validate_planes(geometry: &Map, label: &str) -> R<()> {
    let Some(planes) = geometry.get("planes") else { return Ok(()) };
    if planes.is_null() {
        return Ok(());
    }
    let Some(planes) = planes.as_array() else {
        return fail(format!("{label}['geometry']['planes'] must be a list"));
    };
    if planes.len() > MAX_BRUSH_PLANES {
        return fail(format!(
            "{label}['geometry']['planes'] has {} planes (a brush may have at most {MAX_BRUSH_PLANES})",
            planes.len()
        ));
    }
    for (index, plane) in planes.iter().enumerate() {
        let at = format!("{label}['geometry']['planes'][{index}]");
        let Some(plane) = plane.as_object() else {
            return fail(format!("{at} must be an object"));
        };
        let normal = plane.get("n").unwrap_or(&Value::Null);
        if !vector(normal)? || !normal.as_array().unwrap().iter().any(|v| abs_value(v) > 1e-12) {
            return fail(format!("{at}['n'] must be a non-zero 3-element vector"));
        }
        let offset = plane.get("d").unwrap_or(&Value::Null);
        if !finite_number(offset)? || abs_value(offset) > WORLD_COORDINATE_LIMIT * 4.0 {
            return fail(format!("{at}['d'] must be a number within the world"));
        }
    }
    Ok(())
}

fn validate_terrain(terrain: &Value, at: &str) -> R<()> {
    let Some(terrain) = terrain.as_object() else {
        return fail(format!("a {at}'s 'terrain_data' must be an object"));
    };
    if let Some(seed) = terrain.get("seed").filter(|v| !v.is_null()) {
        let ok = match seed {
            Value::Int(i) => (0..=TERRAIN_SEED_MAX).contains(i),
            _ => false, // bool, float, BigInt (beyond the range), str, ...
        };
        if !ok {
            return fail(format!("terrain_data['seed'] must be a whole number from 0 to {TERRAIN_SEED_MAX}"));
        }
    }
    for field in TERRAIN_NUMBER_FIELDS {
        if let Some(v) = terrain.get(field) {
            if !finite_number(v)? {
                return fail(format!("terrain_data['{field}'] must be a number"));
            }
        }
    }
    for field in ["biome", "heightmap_blob", "heightmap_blend"] {
        if let Some(v) = terrain.get(field) {
            if !v.is_null() && v.as_str().is_none() {
                return fail(format!("terrain_data['{field}'] must be a string"));
            }
        }
    }
    for field in TERRAIN_OBJECT_FIELDS {
        if let Some(v) = terrain.get(field) {
            if !v.is_null() && v.as_object().is_none() {
                return fail(format!("terrain_data['{field}'] must be an object"));
            }
        }
    }
    for field in TERRAIN_LIST_FIELDS {
        if let Some(v) = terrain.get(field) {
            if !v.is_null() && v.as_array().is_none() {
                return fail(format!("terrain_data['{field}'] must be a list"));
            }
        }
    }
    if let Some(Value::Object(biome)) = terrain.get("custom_biome") {
        for field in TERRAIN_BIOME_NUMBER_FIELDS {
            if let Some(v) = biome.get(field) {
                if !finite_number(v)? {
                    return fail(format!("terrain_data['custom_biome']['{field}'] must be a number"));
                }
            }
        }
    }
    validate_sculpt(terrain.get("sculpt_offsets"))?;
    if let Some(Value::Array(cuts)) = terrain.get("csg_subtractions") {
        for (index, cut) in cuts.iter().enumerate() {
            let ok = match cut.as_array() {
                Some(a) if a.len() == 6 => {
                    let mut ok = true;
                    for v in a {
                        if !(finite_number(v)? && abs_value(v) <= WORLD_COORDINATE_LIMIT) {
                            ok = false;
                            break;
                        }
                    }
                    ok
                }
                _ => false,
            };
            if !ok {
                return fail(format!(
                    "terrain_data['csg_subtractions'][{index}] must be six numbers within the world"
                ));
            }
        }
    }
    Ok(())
}

/// The NumPy fast path of `_validate_sculpt`: `np.asarray(entries)` is a 2-D
/// numeric array of width 3 with every value finite. NumPy promotes bools
/// mixed with numbers to numbers, so `[[1, True, 2]]` passes here though the
/// entry-by-entry walk would refuse it; an all-bool array is dtype `bool`
/// and falls through to the walk. Integers beyond `i64` are sent to the walk
/// (NumPy's handling of them depends on its version).
fn sculpt_fast_path(entries: &[Value]) -> bool {
    let mut any_number = false;
    for e in entries {
        let Some(row) = e.as_array() else { return false };
        if row.len() != 3 {
            return false;
        }
        for v in row {
            match v {
                Value::Bool(_) => {}
                Value::Int(_) => any_number = true,
                Value::Float(f) => {
                    if !f.is_finite() {
                        return false;
                    }
                    any_number = true;
                }
                _ => return false,
            }
        }
    }
    any_number
}

fn validate_sculpt(entries: Option<&Value>) -> R<()> {
    let Some(entries) = entries.filter(|v| v.truthy()) else { return Ok(()) };
    // Only a list reaches here (TERRAIN_LIST_FIELDS checked it first).
    let Some(list) = entries.as_array() else { return Ok(()) };
    if sculpt_fast_path(list) {
        return Ok(());
    }
    for (index, entry) in list.iter().enumerate() {
        let ok = match entry.as_array() {
            Some(a) if a.len() == 3 => {
                let mut ok = true;
                for v in a {
                    if !finite_number(v)? {
                        ok = false;
                        break;
                    }
                }
                ok
            }
            _ => false,
        };
        if !ok {
            return fail(format!(
                "terrain_data['sculpt_offsets'][{index}] must be [gx, gz, offset], three finite numbers"
            ));
        }
    }
    Ok(())
}

/// `validate_level(level_data, partial=..., where=...)`.
///
/// `partial` is for save-game deltas: nothing is required, whatever is
/// present is checked. `at` is the `where` the messages name (`"map"`).
pub fn validate_level(level: &Value, partial: bool, at: &str) -> R<()> {
    let Some(level) = level.as_object() else {
        return fail(format!("a {at} must be a JSON object"));
    };
    for kind in ["brushes", "things"] {
        let items = match level.get(kind) {
            Some(v) if v.truthy() => v,
            _ => continue,
        };
        let Some(items) = items.as_array() else {
            return fail(format!("a {at}'s '{kind}' must be a list"));
        };
        let is_brush = kind == "brushes";
        for (index, item) in items.iter().enumerate() {
            validate_record(item, is_brush, &format!("{kind}[{index}]"), partial)?;
        }
    }
    validate_items(level.get("items"), at)?;
    if let Some(t) = level.get("terrain_data").filter(|v| !v.is_null()) {
        validate_terrain(t, at)?;
    }
    validate_additional_terrains(level.get("additional_terrains"), at)
}

/// `validate_level(level_data)` with the defaults (`partial=False`, `where="map"`).
pub fn validate_map(level: &Value) -> R<()> {
    validate_level(level, false, "map")
}

/// Why a brush or entity record lies too far out, or covers too much
/// ground, for [`validate_map`] to take: said where it is made or changed,
/// not when its map is next opened (Rust only). Nothing else is checked.
pub fn beyond_world(record: &Map, is_brush: bool) -> Option<String> {
    let fields: &[&str] = if is_brush { &["pos", "size"] } else { &["pos"] };
    for &field in fields {
        let Some(v) = record.get(field).filter(|v| matches!(vector(v), Ok(true))) else {
            continue;
        };
        if !matches!(world_vector(v), Ok(true)) {
            return Some(format!("The {field} would be beyond the world (over {WORLD_LIMIT_TEXT} units)"));
        }
        if field == "size" && footprint_cells(v) > MAX_FOOTPRINT_CELLS {
            return Some("The brush would cover too much ground to be played".into());
        }
    }
    None
}

fn validate_additional_terrains(records: Option<&Value>, at: &str) -> R<()> {
    let Some(records) = records.filter(|v| !v.is_null()) else { return Ok(()) };
    let Some(records) = records.as_array() else {
        return fail(format!("a {at}'s 'additional_terrains' must be a list"));
    };
    let max = crate::terrain_set::MAX_TERRAINS;
    if records.len() > max - 1 {
        return fail(format!("a {at} may have at most {max} terrains"));
    }
    for record in records {
        validate_terrain(record, at)?;
        match record.get("id") {
            None | Some(Value::Null) | Some(Value::Str(_)) => {}
            _ => return fail("additional_terrains[]['id'] must be a string".into()),
        }
    }
    Ok(())
}

fn validate_items(items: Option<&Value>, at: &str) -> R<()> {
    let Some(items) = items.filter(|v| !v.is_null()) else { return Ok(()) };
    let Some(items) = items.as_object() else {
        return fail(format!("a {at}'s 'items' must be an object"));
    };
    for (item_id, definition) in items {
        let id = item_id.as_str();
        if ITEM_IDS.contains(&id) && !CUSTOM_ITEM_IDS.contains(&id) {
            return fail(format!("items['{id}'] is a built-in item and cannot be redefined"));
        }
        if !CUSTOM_ITEM_IDS.contains(&id) {
            return fail(format!(
                "items['{id}'] is not an item slot (custom slots: {})",
                CUSTOM_ITEM_IDS.join(", ")
            ));
        }
        if definition.as_object().is_none() {
            return fail(format!("items['{id}'] must be an object"));
        }
    }
    Ok(())
}

fn has_planes(item: &Map) -> bool {
    matches!(item.get("geometry"), Some(Value::Object(g)) if g.get("planes").is_some_and(Value::truthy))
}

fn non_null<'a>(m: &'a Map, key: &str) -> Option<&'a Value> {
    m.get(key).filter(|v| !v.is_null())
}

fn validate_record(item: &Value, is_brush: bool, label: &str, partial: bool) -> R<()> {
    let Some(item) = item.as_object() else {
        return fail(format!("{label} is not an object"));
    };
    let fields: &[&str] = if is_brush { &["pos", "size"] } else { &["pos"] };
    for &field in fields {
        let Some(value) = non_null(item, field) else {
            if field == "size" && has_planes(item) {
                continue;
            }
            if is_brush && !partial {
                return fail(format!("{label} has no '{field}'"));
            }
            continue;
        };
        if !vector(value)? {
            return fail(format!("{label}['{field}'] must be a 3-element vector"));
        }
        if !world_vector(value)? {
            return fail(format!(
                "{label}['{field}'] lies beyond the world (more than {WORLD_LIMIT_TEXT} units out)"
            ));
        }
        if field == "size" && footprint_cells(value) > MAX_FOOTPRINT_CELLS {
            return fail(format!(
                "{label}['size'] covers too much ground to be played (more than {} cells of 512 units)",
                MAX_FOOTPRINT_CELLS as u64
            ));
        }
    }

    if is_brush {
        for field in BRUSH_OBJECT_FIELDS {
            if let Some(v) = non_null(item, field) {
                if v.as_object().is_none() {
                    return fail(format!("{label}['{field}'] must be an object"));
                }
            }
        }
        if let Some(Value::Object(g)) = item.get("geometry") {
            validate_planes(g, label)?;
        }
        for field in BRUSH_NUMBER_FIELDS {
            if let Some(v) = item.get(field) {
                if !finite_number(v)? {
                    return fail(format!("{label}['{field}'] must be a number"));
                }
            }
        }
    }

    if let Some(c) = non_null(item, "io_connections") {
        let ok = c.as_array().is_some_and(|a| a.iter().all(|x| x.as_object().is_some()));
        if !ok {
            return fail(format!("{label}['io_connections'] must be a list of objects"));
        }
    }

    let props = if is_brush {
        item
    } else {
        match non_null(item, "properties") {
            None => return Ok(()),
            Some(Value::Object(p)) => p,
            Some(_) => return fail(format!("{label}['properties'] must be an object")),
        }
    };
    for (field, value) in props {
        if field.ends_with("_pos") && !value.is_null() && !vector(value)? {
            return fail(format!("{label}['{field}'] must be a 3-element vector"));
        }
    }
    if is_brush {
        if let Some(d) = non_null(props, "direction") {
            if !vector(d)? {
                return fail(format!("{label}['direction'] must be a 3-element vector"));
            }
        }
    }
    for (field, value) in props {
        let bad = unusable_number(value)
            || value.as_array().is_some_and(|a| a.iter().any(unusable_number));
        if bad {
            return fail(format!("{label}['{field}'] holds a number that is not finite"));
        }
    }
    for field in ["name", "id"] {
        if let Some(v @ (Value::Array(_) | Value::Object(_))) = props.get(field) {
            return fail(format!("{label}['{field}'] must be a name, not a {}", v.py_type_name()));
        }
    }
    if !is_brush {
        for field in ["colour", "color"] {
            if let Some(v) = non_null(props, field) {
                let ok = match v.as_array() {
                    Some(a) if a.len() >= 3 => {
                        let mut ok = true;
                        for x in &a[..3] {
                            if !finite_number(x)? {
                                ok = false;
                                break;
                            }
                        }
                        ok
                    }
                    _ => false,
                };
                if !ok {
                    return fail(format!("{label}['{field}'] must be an RGB list"));
                }
            }
        }
        let record_type = match item.get("type") {
            None => String::new(),
            Some(v) => pycompat::lower(&pycompat::str_of(v)),
        };
        if matches!(record_type.as_str(), "prop" | "prop_physics" | "model") {
            for field in ["rotation", "collision_size"] {
                if let Some(v) = non_null(props, field) {
                    if !world_vector(v)? {
                        return fail(format!(
                            "{label}['{field}'] must be a 3-element vector within {WORLD_LIMIT_TEXT}"
                        ));
                    }
                }
            }
            if let Some(size) = non_null(props, "collision_size") {
                if footprint_cells(size) > MAX_FOOTPRINT_CELLS {
                    return fail(format!("{label}['collision_size'] covers too much ground to be played"));
                }
            }
            if let Some(scale) = non_null(props, "scale") {
                if !(finite_number(scale)? || vector(scale)?) {
                    return fail(format!("{label}['scale'] must be a number or a 3-element vector"));
                }
            }
            if !matches!(props.get("model_path"), None | Some(Value::Str(_))) {
                return fail(format!("{label}['model_path'] must be a path"));
            }
        }
        if record_type == "playerstart" {
            if let Some(p) = props.get("primary") {
                if p.as_bool().is_none() {
                    return fail(format!("{label}['primary'] must be true or false"));
                }
            }
            if let Some(index) = non_null(props, "creation_index") {
                if !matches!(index, Value::Int(_) | Value::BigInt(_)) {
                    return fail(format!("{label}['creation_index'] must be a whole number"));
                }
            }
        } else if record_type == "levelchanger"
            && !matches!(props.get("destination_spawn"), None | Some(Value::Str(_)))
        {
            return fail(format!("{label}['destination_spawn'] must be a PlayerStart name"));
        }
    }
    Ok(())
}

fn check(kind: Check, v: &Value) -> R<bool> {
    match kind {
        Check::Num => finite_number(v),
        Check::Vec => vector(v),
        Check::Bool => Ok(v.as_bool().is_some()),
        Check::Str => Ok(v.as_str().is_some()),
    }
}

/// `validate_snapshot(data)`: a save game's contents.
pub fn validate_snapshot(data: &Map) -> R<()> {
    if let Some(level) = non_null(data, "level") {
        validate_level(level, false, "save's level")?;
    }
    if let Some(delta) = non_null(data, "delta") {
        let Some(delta) = delta.as_object() else {
            return fail("a save's 'delta' must be an object".into());
        };
        if let Some(level) = non_null(delta, "level") {
            validate_level(level, true, "save's delta")?;
        }
    }
    if let Some(cells) = non_null(data, "cell_deltas") {
        let Some(cells) = cells.as_object() else {
            return fail("a save's 'cell_deltas' must be an object".into());
        };
        for (cell, record) in cells {
            validate_level(record, true, &format!("save's cell {cell}"))?;
        }
    }
    for key in ["player", "player2"] {
        let Some(player) = non_null(data, key) else { continue };
        let Some(player) = player.as_object() else {
            return fail(format!("a save's '{key}' must be an object"));
        };
        for field in PLAYER_VECTORS {
            if let Some(v) = non_null(player, field) {
                if !vector(v)? {
                    return fail(format!("save {key}['{field}'] must be a 3-element vector"));
                }
            }
        }
        for field in PLAYER_NUMBERS {
            if let Some(v) = non_null(player, field) {
                if !finite_number(v)? {
                    return fail(format!("save {key}['{field}'] must be a number"));
                }
            }
        }
    }
    let Some(runtime) = non_null(data, "runtime") else { return Ok(()) };
    let Some(runtime) = runtime.as_object() else {
        return fail("a save's 'runtime' must be an object".into());
    };
    for field in RUNTIME_NUMBERS {
        if let Some(v) = non_null(runtime, field) {
            if !finite_number(v)? {
                return fail(format!("save runtime['{field}'] must be a number"));
            }
        }
    }
    for field in RUNTIME_STRINGS {
        if let Some(v) = non_null(runtime, field) {
            if v.as_str().is_none() {
                return fail(format!("save runtime['{field}'] must be a string"));
            }
        }
    }
    if let Some(w) = non_null(runtime, "weapons") {
        if !w.as_array().is_some_and(|a| a.iter().all(|x| x.as_str().is_some())) {
            return fail("save runtime['weapons'] must be a list of item ids".into());
        }
    }
    for (family, schema) in STATE_SCHEMAS {
        let Some(states) = non_null(runtime, family) else { continue };
        let Some(states) = states.as_object() else {
            return fail(format!("save runtime['{family}'] must be an object"));
        };
        for (key, state) in states {
            let key_repr = pycompat::str_repr(key);
            let Some(state) = state.as_object() else {
                return fail(format!("save runtime['{family}'][{key_repr}] must be an object"));
            };
            let missing: Vec<&str> =
                state_required(family).iter().copied().filter(|f| !state.contains_key(f)).collect();
            if !missing.is_empty() {
                return fail(format!("save runtime['{family}'][{key_repr}] is missing {}", missing.join(", ")));
            }
            for &(field, kind) in schema {
                if let Some(v) = state.get(field) {
                    if !check(kind, v)? {
                        return fail(format!("save runtime['{family}'][{key_repr}]['{field}'] has the wrong type"));
                    }
                }
            }
        }
    }
    if let Some(keys) = non_null(runtime, "collected_keys") {
        if !keys.as_array().is_some_and(|a| a.iter().all(|x| x.as_str().is_some())) {
            return fail("save runtime['collected_keys'] must be a list of names".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn largest_float_is_right() {
        let s = largest_float_digits();
        assert_eq!(s.len(), 309);
        assert!(s.starts_with("17976931348623157"));
        assert_eq!(s.parse::<f64>().unwrap(), f64::MAX);
        assert!(!unusable_number(&Value::BigInt(s.into())));
        let mut bigger = s.to_string();
        bigger.push('0');
        assert!(unusable_number(&Value::BigInt(bigger.into())));
    }
}

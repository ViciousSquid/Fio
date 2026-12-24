//! The map document.
//!
//! [`Level`] wraps a map's top-level object losslessly: parse, then
//! [`Level::to_value`], gives back the identical value, unknown keys and key
//! order included. Typed accessors read the fields the engine knows.
//!
//! [`load_level_data`] / [`LoadedLevel::to_level_data`] are the document
//! steps of `EditorState.load_from_data` and `EditorState.get_level_data`
//! (`editor/editor_state.py`): validation and the newer-version refusal, the
//! layout predicates, the kilogram migration, play-state removal, id
//! backfill and de-duplication, I/O connections held beside each brush, and
//! the save layout with its key order. The geometric migrations (legacy face
//! records, localising world-space planes, tool-texture and brush-kind
//! mending, curve sanitising) belong to `fio-geometry` and plug in through
//! [`BrushMigrator`]; entity normalisation (`Thing.from_dict` / `to_dict`,
//! player-start settling, item-prop sync) belongs to the entity layer.

use crate::ids::UuidSource;
use crate::pycompat::{self, py_float, py_int, PyExc, PyInt};
use crate::terrain_set;
use crate::validation::{self, ValidationError, CUSTOM_ITEM_IDS};
use fio_json::{Map, Value};
use std::fmt;

/// Map format this build writes (`engine.brush_placement.MAP_VERSION`).
pub const MAP_VERSION: i64 = 5;
/// First version with one material record per face
/// (`engine.brush_faces.CANONICAL_MAP_VERSION`).
pub const CANONICAL_MAP_VERSION: i64 = 4;
/// `engine.prop_entity.MASS_UNIT_KEY`.
pub const MASS_UNIT_KEY: &str = "mass_unit";
/// `engine.prop_entity.MASS_UNIT_KG`.
pub const MASS_UNIT_KG: &str = "kg";
/// `engine.physics.rules.LEGACY_MASS_TO_KG`.
pub const LEGACY_MASS_TO_KG: f64 = 20.0;
/// `engine.brush_placement.PLAY_STATE_KEYS`.
pub const PLAY_STATE_KEYS: [&str; 3] = ["original_pos", "_rot_angle", "rotation_yaw"];

/// `editor_state._RENDERER_PRIVATE_KEYS`: runtime keys stripped from every
/// brush record before it is saved (renderer caches, `GEO_RUNTIME_KEYS`,
/// `AABB_RUNTIME_KEYS`, `PLAY_STATE_KEYS`, placement caches, physics keys).
pub const RENDERER_PRIVATE_KEYS: &[&str] = &[
    "_mat_cache_key",
    "_mat_cache",
    "_nmat_cache_key",
    "_nmat_cache",
    "_render_mesh",
    "_render_sig",
    "_geo_cache",
    "_geo_cache_sig",
    "_geo_epoch",
    "_world_cache",
    "_collision_mode",
    "_mesh_triangles",
    "_mesh_bounds",
    "_mesh_planes",
    "_mesh_columns",
    "_mesh_columns_turned",
    "_mesh_arrays",
    "_triangle_bounds",
    "_turned_mesh",
    "_world_planes",
    "_ball_planes",
    "_curve_planes",
    "_collision_simple",
    "_passes",
    "_patch_mesh",
    "_box_shape",
    "_box_shape_sig",
    "_aabb_sig",
    "_aabb_bounds",
    "_aabb_box",
    "_aabb_runtime",
    "_world_bounds",
    "_aabb_turn",
    "original_pos",
    "_rot_angle",
    "rotation_yaw",
    "_collision_entry",
    "_collision_box",
    "_travel_filed",
    "_physics_body",
    "_physics_entity",
    "_body_geometry",
];

// ---------------------------------------------------------------------------
// The lossless document
// ---------------------------------------------------------------------------

/// A map document: the top-level JSON object, kept as written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Level {
    pub doc: Map,
}

/// A thing record seen through its two fields the engine always reads.
#[derive(Clone, Copy, Debug)]
pub struct ThingRef<'a> {
    pub record: &'a Map,
    /// `record["type"]`, when present.
    pub kind: Option<&'a Value>,
    /// `record["properties"]`, when it is an object.
    pub properties: Option<&'a Map>,
}

/// Why bytes are not a map document.
#[derive(Clone, Debug, PartialEq)]
pub enum LevelReadError {
    Json(fio_json::ParseError),
    NotAnObject,
}

impl fmt::Display for LevelReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LevelReadError::Json(e) => write!(f, "{e}"),
            LevelReadError::NotAnObject => f.write_str("a map must be a JSON object"),
        }
    }
}
impl std::error::Error for LevelReadError {}

impl Level {
    fn list(&self, key: &str) -> &[Value] {
        match self.doc.get(key) {
            Some(Value::Array(a)) => a,
            _ => &[],
        }
    }

    pub fn new(doc: Map) -> Self {
        Level { doc }
    }

    /// A level from a parsed value (must be an object).
    pub fn from_value(v: Value) -> Result<Self, LevelReadError> {
        match v {
            Value::Object(doc) => Ok(Level { doc }),
            _ => Err(LevelReadError::NotAnObject),
        }
    }

    /// Parse a map file's bytes (UTF-8, optional BOM, Latin-1 fallback).
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self, LevelReadError> {
        Self::from_value(fio_json::parse_bytes(bytes).map_err(LevelReadError::Json)?)
    }

    pub fn to_value(&self) -> Value {
        Value::Object(self.doc.clone())
    }

    pub fn into_value(self) -> Value {
        Value::Object(self.doc)
    }

    /// The raw `version` value.
    pub fn version(&self) -> Option<&Value> {
        self.doc.get("version")
    }

    /// `int(level.get('version') or 0)`: `TypeError`/`ValueError` become 0 at
    /// the call sites; an infinite version is `OverflowError`.
    pub fn version_number(&self) -> Result<PyInt, PyExc> {
        version_number(&self.doc)
    }

    /// The `brushes` list (empty when absent or not a list).
    pub fn brushes(&self) -> &[Value] {
        self.list("brushes")
    }

    /// Brush records that are objects.
    pub fn brush_records(&self) -> impl Iterator<Item = &Map> {
        self.brushes().iter().filter_map(Value::as_object)
    }

    pub fn brushes_mut(&mut self) -> Option<&mut Vec<Value>> {
        self.doc.get_mut("brushes").and_then(Value::as_array_mut)
    }

    /// The `things` list (empty when absent or not a list).
    pub fn things(&self) -> &[Value] {
        self.list("things")
    }

    /// Thing records that are objects, with their type and properties.
    pub fn thing_records(&self) -> impl Iterator<Item = ThingRef<'_>> {
        self.things()
            .iter()
            .filter_map(Value::as_object)
            .map(|record| ThingRef {
                record,
                kind: record.get("type"),
                properties: record.get("properties").and_then(Value::as_object),
            })
    }

    pub fn things_mut(&mut self) -> Option<&mut Vec<Value>> {
        self.doc.get_mut("things").and_then(Value::as_array_mut)
    }

    /// The terrain records, first first (`terrain_set.level_terrains`).
    pub fn terrains(&self) -> Vec<&Map> {
        // level_terrains takes a Value; avoid cloning by matching its rules.
        let mut out = Vec::new();
        if let Some(first) = self
            .doc
            .get(terrain_set::FIRST_KEY)
            .and_then(Value::as_object)
        {
            if !first.is_empty() {
                out.push(first);
            }
        }
        if let Some(others) = self
            .doc
            .get(terrain_set::ADDITIONAL_KEY)
            .and_then(Value::as_array)
        {
            out.extend(
                others
                    .iter()
                    .filter_map(Value::as_object)
                    .filter(|m| !m.is_empty()),
            );
        }
        out.truncate(terrain_set::MAX_TERRAINS);
        out
    }

    /// `terrain_set.set_level_terrains(level, records)`.
    pub fn set_terrains(&mut self, records: impl IntoIterator<Item = Value>) {
        terrain_set::set_level_terrains(&mut self.doc, records)
    }

    /// The custom item definitions (`items`), when an object.
    pub fn items(&self) -> Option<&Map> {
        self.doc.get("items").and_then(Value::as_object)
    }

    /// The raw `logic_graph` value.
    pub fn logic_graph(&self) -> Option<&Value> {
        self.doc.get("logic_graph")
    }

    /// `logic_graph.node_positions`, when both are objects.
    pub fn logic_graph_positions(&self) -> Option<&Map> {
        self.logic_graph()?.get("node_positions")?.as_object()
    }

    pub fn visgroups(&self) -> Option<&Value> {
        self.doc.get("visgroups")
    }

    pub fn cordon(&self) -> Option<&Value> {
        self.doc.get("cordon")
    }

    /// `created`, when a string.
    pub fn created(&self) -> Option<&str> {
        self.doc.get("created").and_then(Value::as_str)
    }

    pub fn lightmap_scene_hash(&self) -> Option<&Value> {
        self.doc.get("lightmap_scene_hash")
    }

    /// `masses_are_kg(level)`.
    pub fn masses_are_kg(&self) -> bool {
        self.doc.get(MASS_UNIT_KEY).and_then(Value::as_str) == Some(MASS_UNIT_KG)
    }

    /// `EditorState.validate_level_data(level)`.
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_map_document(&self.doc)
    }
}

// ---------------------------------------------------------------------------
// Load-time predicates and migrations
// ---------------------------------------------------------------------------

fn version_number(doc: &Map) -> Result<PyInt, PyExc> {
    match doc.get("version").filter(|v| v.truthy()) {
        None => Ok(0),
        Some(v) => match py_int(v) {
            Ok(i) => Ok(i),
            Err(PyExc::OverflowError) => Err(PyExc::OverflowError),
            Err(_) => Ok(0),
        },
    }
}

/// `EditorState.is_legacy_face_layout`: version below 4, or none. Errors
/// only with `OverflowError` (an infinite version), as Python does.
pub fn is_legacy_face_layout(level: &Map) -> Result<bool, PyExc> {
    Ok(version_number(level)? < CANONICAL_MAP_VERSION as PyInt)
}

/// `EditorState.is_world_plane_layout`: version below 5, or none.
pub fn is_world_plane_layout(level: &Map) -> Result<bool, PyExc> {
    Ok(version_number(level)? < MAP_VERSION as PyInt)
}

/// The newer-version refusal of `validate_level_data`, alone.
pub fn check_map_version(level: &Map) -> Result<(), ValidationError> {
    let newer = match level.get("version") {
        Some(Value::Int(v)) => (*v > MAP_VERSION).then(|| v.to_string()),
        Some(Value::BigInt(s)) => (!s.starts_with('-')).then(|| s.to_string()),
        _ => None,
    };
    match newer {
        Some(v) => Err(ValidationError::value(format!(
            "this map was saved by a newer version of Fio (map format {v}; this build reads up to {MAP_VERSION})"
        ))),
        None => Ok(()),
    }
}

/// `EditorState.validate_level_data(level_data)`: `validate_level`, then
/// the newer-version refusal.
pub fn validate_level_data(level: &Value) -> Result<(), ValidationError> {
    validation::validate_map(level)?;
    match level.as_object() {
        Some(m) => check_map_version(m),
        None => Ok(()),
    }
}

fn validate_map_document(doc: &Map) -> Result<(), ValidationError> {
    // validate_level only needs a Value view; wrap without cloning the map
    // by validating through a temporary Value that borrows nothing.
    validate_level_data(&Value::Object(doc.clone()))
}

/// `masses_are_kg(document)`.
pub fn masses_are_kg(doc: &Value) -> bool {
    doc.get(MASS_UNIT_KEY).and_then(Value::as_str) == Some(MASS_UNIT_KG)
}

/// `migrate_legacy_mass(properties)`: `mass` from the old unit to
/// kilograms. Only numbers (and numeric strings, which `float()` reads)
/// that are finite are changed. Returns whether a mass changed.
pub fn migrate_legacy_mass(props: &mut Map) -> bool {
    let Some(value) = props.get("mass") else {
        return false;
    };
    if matches!(value, Value::Bool(_)) {
        return false;
    }
    let Ok(number) = py_float(value) else {
        return false;
    };
    if !number.is_finite() {
        return false;
    }
    props.insert("mass", Value::Float(number * LEGACY_MASS_TO_KG));
    true
}

/// `legacy_record_in_kg(record)`: a copy with its mass in kilograms, or the
/// record itself (cloned) when it stores none.
pub fn legacy_record_in_kg(record: &Value) -> Value {
    let mut out = record.clone();
    if let Some(props) = out
        .as_object_mut()
        .and_then(|r| r.get_mut("properties"))
        .and_then(Value::as_object_mut)
    {
        if props.contains_key("mass") {
            migrate_legacy_mass(props);
        }
    }
    out
}

/// `migrate_legacy_records(records)`: in place over a `things` list;
/// returns how many masses changed.
pub fn migrate_legacy_records(records: Option<&mut Value>) -> usize {
    let Some(Value::Array(list)) = records else {
        return 0;
    };
    let mut n = 0;
    for r in list {
        if let Some(props) = r
            .as_object_mut()
            .and_then(|r| r.get_mut("properties"))
            .and_then(Value::as_object_mut)
        {
            if migrate_legacy_mass(props) {
                n += 1;
            }
        }
    }
    n
}

/// `engine.brush_placement.drop_play_state(brush)`: remove play-time keys;
/// a box saved mid-motion goes back to `original_pos`. Returns the keys
/// that were present.
///
/// DUPLICATE: `fio_geometry::placement::drop_play_state` implements the same
/// function (fio-geometry's load pipeline runs it too; the step is
/// idempotent). Keep the two in step until one is removed. Known
/// differences, all on malformed `original_pos` values:
/// * an element that is an integer too large for a float: Python raises
///   `OverflowError` (not caught); here `pos` is left alone, fio-geometry
///   writes an infinite coordinate;
/// * a string `original_pos`: Python indexes its characters
///   (`"123"` gives `[1.0, 2.0, 3.0]`); both Rust versions leave `pos`;
/// * an object `original_pos`: Python raises `KeyError` (not caught); both
///   Rust versions leave `pos`.
pub fn drop_play_state(brush: &mut Map) -> Vec<&'static str> {
    let found: Vec<&'static str> = PLAY_STATE_KEYS
        .iter()
        .copied()
        .filter(|k| brush.contains_key(k))
        .collect();
    if found.is_empty() {
        return found;
    }
    if let Some(rest) = brush.get("original_pos").filter(|v| !v.is_null()) {
        if !brush.contains_key("geometry") {
            // float(rest[i]) for i in 0..3; TypeError/ValueError/IndexError
            // leave pos alone.
            if let Some(a) = rest.as_array() {
                if a.len() >= 3 {
                    let xyz: Result<Vec<f64>, PyExc> = a[..3].iter().map(py_float).collect();
                    if let Ok(xyz) = xyz {
                        brush.insert(
                            "pos",
                            Value::Array(xyz.into_iter().map(Value::Float).collect()),
                        );
                    }
                }
            }
        }
    }
    for k in &found {
        brush.remove(k);
    }
    found
}

// ---------------------------------------------------------------------------
// The editor's load and save
// ---------------------------------------------------------------------------

/// The layout facts a load works out once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutFlags {
    /// Version below [`CANONICAL_MAP_VERSION`]: per-tag face copies.
    pub legacy_faces: bool,
    /// Version below [`MAP_VERSION`]: world-space planes.
    pub world_planes: bool,
    /// No `mass_unit: "kg"`: masses in the old unit.
    pub legacy_mass: bool,
}

/// The geometric per-brush load steps (`fio-geometry` implements them):
/// called for every brush after its id backfill and play-state removal,
/// before its I/O connections are taken out — where `_deserialize_brushes`
/// runs `migrate_legacy` / `drop_tag_copies`, `localise_legacy` /
/// `normalise_loaded`, `migrate_tool_textures`, `patch_geometry.sanitise`
/// and `brush_kinds.sanitise`. Returns warnings to report.
pub trait BrushMigrator {
    fn migrate(&mut self, brush: &mut Map, flags: &LayoutFlags) -> Vec<String>;
}

/// No geometric migration (records are kept as read).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoGeometry;

impl BrushMigrator for NoGeometry {
    fn migrate(&mut self, _brush: &mut Map, _flags: &LayoutFlags) -> Vec<String> {
        Vec::new()
    }
}

/// A loaded brush: its record (without `io_connections`) and its I/O
/// connections held beside it, as `brush['_io_connections']` is.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedBrush {
    pub record: Map,
    pub io_connections: Vec<Value>,
}

/// A visgroup (`engine.view_filters.Visgroup`).
#[derive(Clone, Debug, PartialEq)]
pub struct Visgroup {
    pub id: String,
    pub name: String,
    pub visible: bool,
    /// Member ids, sorted (a set in Python, saved sorted).
    pub ids: Vec<String>,
}

/// The cordon box (`engine.view_filters.Cordon`).
#[derive(Clone, Debug, PartialEq)]
pub struct Cordon {
    pub enabled: bool,
    pub lo: Vec<f64>,
    pub hi: Vec<f64>,
}

impl Default for Cordon {
    fn default() -> Self {
        Cordon {
            enabled: false,
            lo: vec![-512.0; 3],
            hi: vec![512.0; 3],
        }
    }
}

/// A scene as `load_from_data` leaves it, in document terms.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedLevel {
    /// Top-level keys this build does not know, kept for the next save (Rust
    /// only: Python drops them).
    pub unknown: Map,
    pub flags: LayoutFlags,
    pub brushes: Vec<LoadedBrush>,
    /// Thing records (kilograms), in file order.
    pub things: Vec<Map>,
    /// `terrains_data`.
    pub terrains: Vec<Map>,
    /// The custom item definitions kept (`ItemDefinitions.load`), in
    /// `CUSTOM_ITEM_IDS` order. Python saves only those differing from the
    /// shipped defaults; comparing against the defaults is the item layer's
    /// job, so these are all saved.
    pub items: Vec<(String, Map)>,
    /// `created_at` (the raw `created` value, `""` when absent).
    pub created: Value,
    pub logic_graph_positions: Map,
    pub visgroups: Vec<Visgroup>,
    pub cordon: Cordon,
    /// `bake_state.scene_hash` as loaded (truthy values only).
    pub lightmap_scene_hash: Option<Value>,
    /// Warnings from the brush migrator.
    pub warnings: Vec<String>,
}

/// Why a load was refused.
#[derive(Clone, Debug, PartialEq)]
pub enum LoadError {
    /// `validate_level_data` refused it.
    Invalid(ValidationError),
    /// `int(version)` raised (an infinite version: `OverflowError`).
    Version(PyExc),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Invalid(e) => write!(f, "{e}"),
            LoadError::Version(_) => f.write_str("cannot convert float infinity to integer"),
        }
    }
}
impl std::error::Error for LoadError {}

/// A hashable stand-in for a Python id value: `1`, `1.0` and `True` are one
/// key; strings and `None` are themselves.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum IdKey {
    None,
    Num(i128),
    FloatBits(u64),
    Big(String),
    Str(String),
    Unhashable,
}

fn id_key(v: Option<&Value>) -> IdKey {
    match v {
        None | Some(Value::Null) => IdKey::None,
        Some(Value::Bool(b)) => IdKey::Num(*b as i128),
        Some(Value::Int(i)) => IdKey::Num(*i as i128),
        Some(Value::Float(f)) if f.fract() == 0.0 && f.abs() < 1e30 => IdKey::Num(*f as i128),
        Some(Value::Float(f)) => IdKey::FloatBits(f.to_bits()),
        Some(Value::BigInt(s)) => IdKey::Big(s.to_string()),
        Some(Value::Str(s)) => IdKey::Str(s.clone()),
        Some(_) => IdKey::Unhashable,
    }
}

/// `EditorState._dedupe_loaded_ids`: every object after the first sharing
/// an id gets a fresh UUID. Brushes first, then things' `properties.id`
/// (things without an id are skipped), one shared set.
pub fn dedupe_loaded_ids(
    brushes: &mut [LoadedBrush],
    things: &mut [Map],
    uuids: &mut dyn UuidSource,
) {
    let mut seen = std::collections::HashSet::new();
    for b in brushes.iter_mut() {
        let mut key = id_key(b.record.get("id"));
        if seen.contains(&key) {
            let fresh = uuids.uuid4();
            key = IdKey::Str(fresh.clone());
            b.record.insert("id", Value::Str(fresh));
        }
        seen.insert(key);
    }
    for t in things.iter_mut() {
        let Some(props) = t.get_mut("properties").and_then(Value::as_object_mut) else {
            continue;
        };
        let key = id_key(props.get("id"));
        if key == IdKey::None {
            continue;
        }
        let key = if seen.contains(&key) {
            let fresh = uuids.uuid4();
            props.insert("id", Value::Str(fresh.clone()));
            IdKey::Str(fresh)
        } else {
            key
        };
        seen.insert(key);
    }
}

fn load_visgroups(level: &Map, uuids: &mut dyn UuidSource) -> Vec<Visgroup> {
    let mut out = Vec::new();
    let Some(list) = level.get("visgroups").filter(|v| v.truthy()) else {
        return out;
    };
    let Some(list) = list.as_array() else {
        return out;
    };
    for data in list {
        let Some(d) = data.as_object() else { continue };
        let Some(name) = d.get("name").filter(|v| v.truthy()) else {
            continue;
        };
        let mut ids: Vec<String> = match d.get("ids").filter(|v| v.truthy()) {
            Some(Value::Array(a)) => a
                .iter()
                .filter(|v| v.truthy())
                .map(pycompat::str_of)
                .collect(),
            Some(Value::Object(m)) => m
                .keys()
                .filter(|k| !k.is_empty())
                .map(|k| k.to_string())
                .collect(),
            Some(Value::Str(s)) => s.chars().map(|c| c.to_string()).collect(),
            _ => Vec::new(),
        };
        ids.sort();
        ids.dedup();
        let visible = d.get("visible").map(Value::truthy).unwrap_or(true);
        let id = match d.get("id").filter(|v| v.truthy()) {
            Some(v) => pycompat::str_of(v),
            None => uuids.uuid4(),
        };
        out.push(Visgroup {
            id,
            name: pycompat::str_of(name),
            visible,
            ids,
        });
    }
    out
}

fn load_cordon(level: &Map) -> Cordon {
    let empty = Map::new();
    let cordon = match level.get("cordon").filter(|v| v.truthy()) {
        None => &empty,
        Some(Value::Object(m)) => m,
        Some(_) => return Cordon::default(), // AttributeError
    };
    let enabled = cordon.get("enabled").map(Value::truthy).unwrap_or(false);
    let floats = |key: &str| -> Option<Vec<f64>> {
        match cordon.get(key) {
            None => Some(vec![if key == "min" { -512.0 } else { 512.0 }; 3]),
            Some(Value::Array(a)) => a.iter().map(|v| py_float(v).ok()).collect(),
            Some(Value::Str(s)) => s
                .chars()
                .map(|c| py_float(&Value::Str(c.to_string())).ok())
                .collect(),
            Some(Value::Object(m)) => m
                .keys()
                .map(|k| py_float(&Value::Str(k.to_string())).ok())
                .collect(),
            Some(_) => None,
        }
    };
    let (Some(lo), Some(hi)) = (floats("min"), floats("max")) else {
        return Cordon::default();
    };
    // min()/max() of two floats as Python evaluates them (NaN-sensitive).
    let pymin = |a: f64, b: f64| if b < a { b } else { a };
    let pymax = |a: f64, b: f64| if b > a { b } else { a };
    Cordon {
        enabled,
        lo: lo.iter().zip(&hi).map(|(a, b)| pymin(*a, *b)).collect(),
        hi: lo.iter().zip(&hi).map(|(a, b)| pymax(*a, *b)).collect(),
    }
}

/// The document steps of `EditorState.load_from_data(level_data)`.
///
/// `validated`: the caller has already run [`validate_level_data`] on this
/// exact document. `uuids` mints ids (brushes without one, duplicates,
/// visgroups without one), in Python's order. The input is not changed.
pub fn load_level_data(
    level: &Value,
    validated: bool,
    uuids: &mut dyn UuidSource,
    migrator: &mut dyn BrushMigrator,
) -> Result<LoadedLevel, LoadError> {
    load_level_data_owned(level.clone(), validated, uuids, migrator)
}

/// [`load_level_data`] taking the document: the brush and thing records
/// move out of it instead of being copied (opening a map file).
pub fn load_level_data_owned(
    mut level: Value,
    validated: bool,
    uuids: &mut dyn UuidSource,
    migrator: &mut dyn BrushMigrator,
) -> Result<LoadedLevel, LoadError> {
    if !validated {
        validate_level_data(&level).map_err(LoadError::Invalid)?;
    }
    let Some(doc) = level.as_object() else {
        return Err(LoadError::Invalid(ValidationError::value(
            "a map must be a JSON object",
        )));
    };
    let flags = LayoutFlags {
        legacy_faces: is_legacy_face_layout(doc).map_err(LoadError::Version)?,
        world_planes: is_world_plane_layout(doc).map_err(LoadError::Version)?,
        legacy_mass: !masses_are_kg(&level),
    };
    // The two record lists move out (nothing below reads them from the
    // document again).
    let mut take = |key: &str| -> Vec<Value> {
        let Some(v) = level.as_object_mut().and_then(|d| d.get_mut(key)) else {
            return Vec::new();
        };
        if !v.truthy() || !matches!(v, Value::Array(_)) {
            return Vec::new();
        }
        match std::mem::replace(v, Value::Array(Vec::new())) {
            Value::Array(a) => a,
            _ => Vec::new(),
        }
    };
    let brush_list = take("brushes");
    let thing_list = take("things");
    let level = &level;
    let doc = level.as_object().expect("checked above");

    let mut warnings = Vec::new();
    let mut brushes = Vec::new();
    for b in brush_list {
        let Value::Object(mut brush) = b else {
            continue;
        };
        if !brush.contains_key("id") {
            brush.insert("id", Value::Str(uuids.uuid4()));
        }
        drop_play_state(&mut brush);
        warnings.extend(migrator.migrate(&mut brush, &flags));
        let io = match brush.remove("io_connections") {
            Some(Value::Array(a)) => a,
            _ => Vec::new(),
        };
        brushes.push(LoadedBrush {
            record: brush,
            io_connections: io,
        });
    }
    let mut things = Vec::new();
    for t in thing_list {
        let t = if flags.legacy_mass {
            legacy_record_in_kg(&t)
        } else {
            t
        };
        if let Value::Object(m) = t {
            things.push(m);
        }
    }
    dedupe_loaded_ids(&mut brushes, &mut things, uuids);

    let terrains: Vec<Map> = terrain_set::level_terrains(level)
        .into_iter()
        .cloned()
        .collect();
    let visgroups = load_visgroups(doc, uuids);
    let cordon = load_cordon(doc);

    let mut items = Vec::new();
    if let Some(Value::Object(defs)) = doc.get("items").filter(|v| v.truthy()) {
        for id in CUSTOM_ITEM_IDS {
            if let Some(Value::Object(d)) = defs.get(id) {
                items.push((id.to_string(), d.clone()));
            }
        }
    }
    let created = doc
        .get("created")
        .cloned()
        .unwrap_or_else(|| Value::Str(String::new()));
    let logic_graph_positions = match doc.get("logic_graph") {
        None => Map::new(),
        Some(Value::Object(lg)) => match lg.get("node_positions") {
            Some(Value::Object(p)) => p.clone(),
            _ => Map::new(),
        },
        Some(_) => Map::new(),
    };
    let lightmap_scene_hash = doc
        .get("lightmap_scene_hash")
        .filter(|v| v.truthy())
        .cloned();
    let unknown = doc
        .iter()
        .filter(|(k, _)| !LEVEL_KEYS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Ok(LoadedLevel {
        flags,
        unknown,
        brushes,
        things,
        terrains,
        items,
        created,
        logic_graph_positions,
        visgroups,
        cordon,
        lightmap_scene_hash,
        warnings,
    })
}

/// The top-level keys of a map this build reads and writes itself.
const LEVEL_KEYS: [&str; 12] = [
    "version",
    "mass_unit",
    "brushes",
    "things",
    "created",
    "items",
    "terrain_data",
    "additional_terrains",
    "visgroups",
    "cordon",
    "lightmap_scene_hash",
    "logic_graph",
];

/// `_serialize_brushes` for one brush: runtime keys stripped, a non-empty
/// I/O list written back as the record's last key.
pub fn serialize_brush(b: &LoadedBrush) -> Map {
    serialize_owned(b.clone())
}

fn serialize_owned(b: LoadedBrush) -> Map {
    let mut record = b.record;
    // (All of them start so, and hardly any other key does.)
    let private = |k: &str| {
        k.starts_with(['_', 'o', 'r'])
            && (RENDERER_PRIVATE_KEYS.contains(&k) || k == "_io_connections")
    };
    record.retain(|k, _| !private(k));
    if !b.io_connections.is_empty() {
        record.insert("io_connections", Value::Array(b.io_connections));
    }
    record
}

fn is_cutscene_temporary(thing: &Map) -> bool {
    thing
        .get("properties")
        .and_then(Value::as_object)
        .and_then(|p| p.get("_cutscene_temporary"))
        .is_some_and(Value::truthy)
}

impl LoadedLevel {
    /// `EditorState.get_level_data()`: the document a save writes, keys in
    /// Python's order — `version`, `mass_unit`, `brushes`, `things`,
    /// `created`, `items`, `terrain_data`, `additional_terrains`,
    /// `visgroups`, `cordon`, `lightmap_scene_hash`, `logic_graph`.
    ///
    /// `now` gives the ISO timestamp (`datetime.now().isoformat(timespec=
    /// 'seconds')`) used, and kept, when the map has no `created` yet.
    pub fn to_level_data(&mut self, now: impl FnOnce() -> String) -> Map {
        let (brushes, things) = (self.brushes.clone(), self.things.clone());
        self.document(brushes, things, now)
    }

    /// [`LoadedLevel::to_level_data`] of a level nobody needs again: its
    /// records move into the document.
    pub fn into_level_data(mut self, now: impl FnOnce() -> String) -> Map {
        let (brushes, things) = (
            std::mem::take(&mut self.brushes),
            std::mem::take(&mut self.things),
        );
        self.document(brushes, things, now)
    }

    fn document(
        &mut self,
        brushes: Vec<LoadedBrush>,
        things: Vec<Map>,
        now: impl FnOnce() -> String,
    ) -> Map {
        let mut data = Map::new();
        data.insert("version", Value::Int(MAP_VERSION));
        data.insert(MASS_UNIT_KEY, Value::Str(MASS_UNIT_KG.into()));
        let brushes: Vec<Value> = brushes
            .into_iter()
            .map(|b| Value::Object(serialize_owned(b)))
            .collect();
        data.insert("brushes", Value::Array(brushes));
        let things: Vec<Value> = things
            .into_iter()
            .filter(|t| !is_cutscene_temporary(t))
            .map(Value::Object)
            .collect();
        data.insert("things", Value::Array(things));
        if !self.created.truthy() {
            self.created = Value::Str(now());
        }
        data.insert("created", self.created.clone());
        if !self.items.is_empty() {
            let items: Map = self
                .items
                .iter()
                .map(|(k, v)| (k.clone(), Value::Object(v.clone())))
                .collect();
            data.insert("items", Value::Object(items));
        }
        if self.terrains.first().is_some_and(|t| !t.is_empty()) {
            terrain_set::set_level_terrains(
                &mut data,
                self.terrains
                    .iter()
                    .filter(|t| !t.is_empty())
                    .cloned()
                    .map(Value::Object),
            );
        }
        if !self.visgroups.is_empty() || self.cordon.enabled {
            let mut live = std::collections::HashSet::new();
            for b in data.get("brushes").and_then(Value::as_array).unwrap() {
                if let Some(id) = b.get("id").filter(|v| v.truthy()) {
                    live.insert(pycompat::str_of(id));
                }
            }
            for t in data.get("things").and_then(Value::as_array).unwrap() {
                if let Some(id) = t
                    .get("properties")
                    .and_then(|p| p.get("id"))
                    .filter(|v| v.truthy())
                {
                    live.insert(pycompat::str_of(id));
                }
            }
            let groups: Vec<Value> = self
                .visgroups
                .iter()
                .map(|g| {
                    let mut m = Map::new();
                    m.insert("id", Value::Str(g.id.clone()));
                    m.insert("name", Value::Str(g.name.clone()));
                    m.insert("visible", Value::Bool(g.visible));
                    let ids = g
                        .ids
                        .iter()
                        .filter(|i| live.contains(*i))
                        .map(|i| Value::Str(i.clone()))
                        .collect();
                    m.insert("ids", Value::Array(ids));
                    Value::Object(m)
                })
                .collect();
            data.insert("visgroups", Value::Array(groups));
            let mut c = Map::new();
            c.insert("enabled", Value::Bool(self.cordon.enabled));
            c.insert(
                "min",
                Value::Array(self.cordon.lo.iter().map(|x| Value::Float(*x)).collect()),
            );
            c.insert(
                "max",
                Value::Array(self.cordon.hi.iter().map(|x| Value::Float(*x)).collect()),
            );
            data.insert("cordon", Value::Object(c));
        }
        if let Some(h) = &self.lightmap_scene_hash {
            data.insert("lightmap_scene_hash", h.clone());
        }
        if !self.logic_graph_positions.is_empty() {
            let mut lg = Map::new();
            lg.insert(
                "node_positions",
                Value::Object(self.logic_graph_positions.clone()),
            );
            data.insert("logic_graph", Value::Object(lg));
        }
        for (k, v) in self.unknown.iter() {
            data.insert(k.clone(), v.clone());
        }
        data
    }
}

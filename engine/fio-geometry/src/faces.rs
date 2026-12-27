//! One material record per brush face (`engine/brush_faces.py`): the
//! precedence rule, the reader and the writer, on brush records as
//! `fio_json::Map` so unknown keys survive.

use fio_json::{Map, Value};

use crate::brush::{self, invalidate_geometry_cache, Solve};
use crate::placement;
use crate::py::{pair, py_float, py_int, py_str};
use crate::tool_textures;

/// The material fields of a face, in a fixed order.
pub const FIELDS: [&str; 5] = ["texture", "uv_scale", "uv_shift", "uv_angle", "uv_natural"];

/// Box face tags in the cube VAO's order.
pub const FACE_TAGS: [&str; 6] = ["south", "north", "west", "east", "down", "top"];

/// The map version from which brushes are saved one record per face.
pub const CANONICAL_MAP_VERSION: i64 = 4;

pub const DEFAULT_TEXTURE: &str = "default.png";
/// Texture names that leave a brush untextured.
pub const UNTEXTURED: [&str; 2] = [DEFAULT_TEXTURE, "caulk.jpg"];
/// The clip texture.
pub const CLIP_TEXTURE: &str = tool_textures::CLIP;
/// Stems of the tool textures (always drawn at natural size).
pub const TOOL_TEXTURE_STEMS: [&str; 4] = ["clip", "nodraw", "trigger", "gravity"];

/// The brush-level per-tag dict holding `field` for tagged faces.
pub fn tag_dict(field: &str) -> &'static str {
    match field {
        "texture" => "textures",
        "uv_scale" => "uv_scale",
        "uv_shift" => "uv_shift",
        "uv_angle" => "uv_angle",
        _ => "uv_natural",
    }
}

/// Which home wins for a legacy tagged face (`PRECEDENCE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precedence {
    Plane,
    Tag,
    Either,
}

pub fn precedence(field: &str) -> Precedence {
    match field {
        "texture" => Precedence::Plane,
        "uv_natural" => Precedence::Either,
        _ => Precedence::Tag,
    }
}

/// One field's value (`_value`): a non-empty texture name, a finite pair,
/// a finite angle, or the Natural flag (only ever `true`).
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Texture(String),
    Pair(f64, f64),
    Angle(f64),
    Natural,
}

impl FieldValue {
    /// `_stored`: as written into a dict.
    pub fn stored(&self) -> Value {
        match self {
            FieldValue::Texture(s) => Value::Str(s.clone()),
            FieldValue::Pair(a, b) => crate::py::pval(*a, *b),
            FieldValue::Angle(a) => Value::Float(*a),
            FieldValue::Natural => Value::Bool(true),
        }
    }
}

/// `_value(field, raw)`.
pub fn field_value(field: &str, raw: Option<&Value>) -> Option<FieldValue> {
    let raw = raw?;
    if raw.is_null() {
        return None;
    }
    match field {
        "texture" => match raw {
            Value::Str(s) if !s.is_empty() => Some(FieldValue::Texture(s.clone())),
            _ => None,
        },
        "uv_scale" | "uv_shift" => {
            let (u, v) = pair(raw)?;
            (u.is_finite() && v.is_finite()).then_some(FieldValue::Pair(u, v))
        }
        "uv_angle" => {
            let a = py_float(raw)?;
            a.is_finite().then_some(FieldValue::Angle(a))
        }
        _ => raw.truthy().then_some(FieldValue::Natural),
    }
}

/// A face's record: the fields that have a value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceRecord {
    pub texture: Option<String>,
    pub uv_scale: Option<(f64, f64)>,
    pub uv_shift: Option<(f64, f64)>,
    pub uv_angle: Option<f64>,
    pub uv_natural: bool,
}

impl FaceRecord {
    pub fn get(&self, field: &str) -> Option<FieldValue> {
        match field {
            "texture" => self.texture.clone().map(FieldValue::Texture),
            "uv_scale" => self.uv_scale.map(|(a, b)| FieldValue::Pair(a, b)),
            "uv_shift" => self.uv_shift.map(|(a, b)| FieldValue::Pair(a, b)),
            "uv_angle" => self.uv_angle.map(FieldValue::Angle),
            _ => self.uv_natural.then_some(FieldValue::Natural),
        }
    }
    pub fn set(&mut self, field: &str, v: Option<FieldValue>) {
        match (field, v) {
            ("texture", Some(FieldValue::Texture(s))) => self.texture = Some(s),
            ("texture", _) => self.texture = None,
            ("uv_scale", Some(FieldValue::Pair(a, b))) => self.uv_scale = Some((a, b)),
            ("uv_scale", _) => self.uv_scale = None,
            ("uv_shift", Some(FieldValue::Pair(a, b))) => self.uv_shift = Some((a, b)),
            ("uv_shift", _) => self.uv_shift = None,
            ("uv_angle", Some(FieldValue::Angle(a))) => self.uv_angle = Some(a),
            ("uv_angle", _) => self.uv_angle = None,
            (_, v) => self.uv_natural = v.is_some(),
        }
    }
    /// The record as `{field: stored value}` (Python's record dict).
    pub fn to_map(&self) -> Map {
        let mut m = Map::new();
        for f in FIELDS {
            if let Some(v) = self.get(f) {
                m.insert(f, v.stored());
            }
        }
        m
    }
}

/// What a face is drawn with (`Material`).
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub texture: String,
    pub uv_scale: Option<(f64, f64)>,
    pub uv_shift: (f64, f64),
    pub uv_angle: f64,
    pub natural: bool,
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// `tag_value(brush, field, tag)`.
pub fn tag_value(brush: &Map, field: &str, tag: Option<&Value>) -> Option<FieldValue> {
    let tag = match tag {
        Some(Value::Str(s)) if !s.is_empty() => s.as_str(),
        _ => return None,
    };
    let entries = brush.get(tag_dict(field))?.as_object()?;
    field_value(field, entries.get(tag))
}

/// `plane_value(plane, field)`.
pub fn plane_value(plane: &Map, field: &str) -> Option<FieldValue> {
    field_value(field, plane.get(field))
}

/// `choose(field, plane_value, tag_value)`.
pub fn choose(
    field: &str,
    plane: Option<FieldValue>,
    tag: Option<FieldValue>,
) -> Option<FieldValue> {
    match precedence(field) {
        Precedence::Plane => plane,
        Precedence::Tag => tag.or(plane),
        Precedence::Either => (plane.is_some() || tag.is_some()).then_some(FieldValue::Natural),
    }
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// `has_geometry(brush)`.
pub fn has_geometry(brush: &Map) -> bool {
    brush::brush_has_geometry(brush)
}

/// `plane_record(brush, plane)`: a convex face's record (its plane only).
pub fn plane_record(plane: &Map) -> FaceRecord {
    let mut r = FaceRecord::default();
    for f in FIELDS {
        r.set(f, plane_value(plane, f));
    }
    r
}

/// `legacy_record(brush, plane)`: plane and per-tag dicts settled by the rule.
pub fn legacy_record(brush: &Map, plane: &Map) -> FaceRecord {
    let tag = plane.get("face");
    let mut r = FaceRecord::default();
    for f in FIELDS {
        r.set(
            f,
            choose(f, plane_value(plane, f), tag_value(brush, f, tag)),
        );
    }
    r
}

/// `box_record(brush, tag)`: a box face's per-tag entries.
pub fn box_record(brush: &Map, tag: &str) -> FaceRecord {
    let t = Value::Str(tag.to_string());
    let mut r = FaceRecord::default();
    for f in FIELDS {
        r.set(f, tag_value(brush, f, Some(&t)));
    }
    r
}

/// `resolve(record, tiling)`.
pub fn resolve(record: &FaceRecord, tiling: bool) -> Material {
    let texture = record
        .texture
        .clone()
        .unwrap_or_else(|| DEFAULT_TEXTURE.to_string());
    let shift = record.uv_shift.unwrap_or((0.0, 0.0));
    // `record.get('uv_angle') or 0.0`: a zero angle (of either sign) is 0.0.
    let angle = match record.uv_angle {
        Some(a) if a != 0.0 => a,
        _ => 0.0,
    };
    if is_tool_texture(&texture) {
        return Material {
            texture,
            uv_scale: None,
            uv_shift: shift,
            uv_angle: angle,
            natural: true,
        };
    }
    let natural = record.uv_natural || (tiling && record.uv_scale.is_none());
    Material {
        texture,
        uv_scale: record.uv_scale,
        uv_shift: shift,
        uv_angle: angle,
        natural,
    }
}

fn tiling(brush: &Map) -> bool {
    brush.get("texture_tiling").is_some_and(Value::truthy)
}

/// `plane_material(brush, plane)`.
pub fn plane_material(brush: &Map, plane: &Map) -> Material {
    resolve(&plane_record(plane), tiling(brush))
}

/// `convex_materials(convex, tiling)`: each face's material, by face index.
pub fn convex_materials(convex: &crate::ConvexGeometry, tiling: bool) -> Vec<Material> {
    convex
        .faces()
        .map(|f| resolve(&plane_record(f.record), tiling))
        .collect()
}

/// `box_material(brush, tag)`.
pub fn box_material(brush: &Map, tag: &str) -> Material {
    resolve(&box_record(brush, tag), tiling(brush))
}

/// `face_textures(brush)`: every face's texture by its authoritative record.
pub fn face_textures(brush: &Map) -> Vec<String> {
    if has_geometry(brush) {
        return brush::planes_of(brush)
            .iter()
            .map(|p| match plane_value(p, "texture") {
                Some(FieldValue::Texture(t)) => t,
                _ => DEFAULT_TEXTURE.to_string(),
            })
            .collect();
    }
    match brush.get("textures") {
        Some(Value::Object(t)) => t
            .values()
            .filter_map(|v| v.as_str().filter(|s| !s.is_empty()).map(String::from))
            .collect(),
        _ => Vec::new(),
    }
}

/// `_texture_stem(name)`: the file stem, lower case ('' for a non-name).
pub fn texture_stem(name: &str) -> String {
    let unified = name.replace('\\', "/");
    let file = unified.rsplit('/').next().unwrap_or("");
    let stem = match file.rfind('.') {
        Some(i) => &file[..i],
        None => file,
    };
    stem.to_lowercase()
}

fn stem_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(s)) if !s.is_empty() => texture_stem(s),
        _ => String::new(),
    }
}

pub fn is_clip_texture(name: &str) -> bool {
    texture_stem(name) == "clip"
}
pub fn is_nodraw_texture(name: &str) -> bool {
    texture_stem(name) == "nodraw"
}
/// Whether `name` is the mirror tool texture (`tools/mirror`, any image
/// extension; a texture elsewhere may be called mirror).
pub fn is_mirror_texture(name: &str) -> bool {
    let path = name.trim().replace('\\', "/").to_lowercase();
    texture_stem(&path) == "mirror" && path.rsplit('/').nth(1) == Some("tools")
}
/// `is_tool_texture(name)`.
pub fn is_tool_texture(name: &str) -> bool {
    TOOL_TEXTURE_STEMS.contains(&texture_stem(name).as_str())
}
/// [`is_tool_texture`] of a raw value (non-strings are not).
pub fn is_tool_texture_value(v: Option<&Value>) -> bool {
    TOOL_TEXTURE_STEMS.contains(&stem_of(v).as_str())
}

fn every_face(brush: &Map, test: impl Fn(&str) -> bool) -> bool {
    if brush::is_curve(brush) {
        return false;
    }
    if has_geometry(brush) {
        // (Read where they lie: `plane_value(p, "texture")` of each.)
        let planes = brush
            .get("geometry")
            .and_then(|g| g.get("planes"))
            .and_then(Value::as_array);
        let planes = planes.map_or(&[][..], Vec::as_slice);
        return !planes.is_empty()
            && planes.iter().all(|p| match p.get("texture") {
                Some(Value::Str(t)) if !t.is_empty() => test(&texture_stem(t)),
                _ => test(""),
            });
    }
    match brush.get("textures") {
        Some(Value::Object(t)) => FACE_TAGS.iter().all(|tag| test(&stem_of(t.get(*tag)))),
        _ => false,
    }
}

/// `is_clip(brush)`: every face the clip texture.
pub fn is_clip(brush: &Map) -> bool {
    every_face(brush, |s| s == "clip")
}

/// `solid_tool_kind(brush)`: `"clip"`, `"nodraw"` or `None`.
pub fn solid_tool_kind(brush: &Map) -> Option<&'static str> {
    if is_clip(brush) {
        return Some("clip");
    }
    if every_face(brush, |s| s == "nodraw") {
        return Some("nodraw");
    }
    None
}

/// `is_textured(brush)`.
pub fn is_textured(brush: &Map) -> bool {
    face_textures(brush)
        .iter()
        .any(|n| !UNTEXTURED.contains(&n.as_str()))
}

/// [`is_textured`] by a picture that is drawn: one nodraw face alone leaves
/// the other faces of a plain brush in their colour.
pub fn wears_texture(brush: &Map) -> bool {
    face_textures(brush)
        .iter()
        .any(|n| !UNTEXTURED.contains(&n.as_str()) && !is_nodraw_texture(n))
}

/// `box_material_dicts(brush)`: the five per-tag dicts describing the
/// tagged faces (a copy of a box's, or built from a convex brush's planes).
pub fn box_material_dicts(brush: &Map) -> Map {
    let mut out = Map::new();
    let geo = has_geometry(brush);
    let planes = if geo {
        brush::planes_of(brush)
    } else {
        Vec::new()
    };
    for field in FIELDS {
        let mut entries = Map::new();
        if geo {
            for plane in &planes {
                let Some(Value::Str(tag)) = plane.get("face") else {
                    continue;
                };
                if !FACE_TAGS.contains(&tag.as_str()) {
                    continue;
                }
                if let Some(v) = plane_value(plane, field) {
                    entries.insert(tag.clone(), v.stored());
                }
            }
        } else {
            for tag in FACE_TAGS {
                if let Some(v) = tag_value(brush, field, Some(&Value::Str(tag.into()))) {
                    entries.insert(tag, v.stored());
                }
            }
        }
        if !entries.is_empty() {
            out.insert(tag_dict(field), Value::Object(entries));
        }
    }
    out
}

/// `tag_textures(brush)`.
pub fn tag_textures(brush: &Map) -> Map {
    box_material_dicts(brush)
        .get("textures")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// `face_keys(brush)`: box tags, or the convex faces' keys.
pub fn face_keys(brush: &Map) -> Vec<String> {
    if has_geometry(brush) {
        return match brush::local_convex(brush, &Solve) {
            Some(c) if c.is_valid() => c.faces().map(|f| f.key()).collect(),
            _ => Vec::new(),
        };
    }
    FACE_TAGS.iter().map(|s| s.to_string()).collect()
}

/// `_plane_for_key`: the index of the plane backing a convex face key.
pub fn plane_for_key(brush: &Map, key: &str) -> Option<usize> {
    let planes = brush.get("geometry")?.get("planes")?.as_array()?;
    if brush::is_curve(brush) {
        return (!planes.is_empty()).then_some(0);
    }
    if let Some(rest) = key.strip_prefix('#') {
        let index = crate::py::py_int_str(rest)?;
        return (index >= 0 && (index as usize) < planes.len()).then_some(index as usize);
    }
    planes
        .iter()
        .position(|p| p.get("face").and_then(Value::as_str) == Some(key))
}

/// `face_record(brush, key)`: what the Surface Inspector shows.
pub fn face_record(brush: &Map, key: &str) -> FaceRecord {
    if has_geometry(brush) {
        let planes = brush::planes_of(brush);
        return plane_for_key(brush, key)
            .map(|i| plane_record(&planes[i]))
            .unwrap_or_default();
    }
    box_record(brush, key)
}

/// `face_material(brush, key)`.
pub fn face_material(brush: &Map, key: &str) -> Material {
    resolve(&face_record(brush, key), tiling(brush))
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// The fields a [`set_face_material`] call writes: `None` leaves a field
/// alone; `Some(Value::Null)` (or any value `_value` rejects, e.g. `false`
/// for Natural) clears it.
#[derive(Clone, Debug, Default)]
pub struct MaterialEdit {
    pub texture: Option<Value>,
    pub uv_scale: Option<Value>,
    pub uv_shift: Option<Value>,
    pub uv_angle: Option<Value>,
    pub uv_natural: Option<Value>,
}

impl MaterialEdit {
    pub fn texture(mut self, v: impl Into<Value>) -> Self {
        self.texture = Some(v.into());
        self
    }
    pub fn uv_scale(mut self, v: impl Into<Value>) -> Self {
        self.uv_scale = Some(v.into());
        self
    }
    pub fn uv_shift(mut self, v: impl Into<Value>) -> Self {
        self.uv_shift = Some(v.into());
        self
    }
    pub fn uv_angle(mut self, v: impl Into<Value>) -> Self {
        self.uv_angle = Some(v.into());
        self
    }
    pub fn uv_natural(mut self, v: impl Into<Value>) -> Self {
        self.uv_natural = Some(v.into());
        self
    }
    fn values(&self) -> Vec<(&'static str, Option<FieldValue>)> {
        let mut out = Vec::new();
        for (f, v) in [
            ("texture", &self.texture),
            ("uv_scale", &self.uv_scale),
            ("uv_shift", &self.uv_shift),
            ("uv_angle", &self.uv_angle),
            ("uv_natural", &self.uv_natural),
        ] {
            if let Some(v) = v {
                out.push((f, field_value(f, Some(v))));
            }
        }
        out
    }
}

fn write(target: &mut Map, field: &str, value: &Option<FieldValue>) {
    match value {
        None => {
            target.remove(field);
        }
        Some(v) => {
            target.insert(field, v.stored());
        }
    }
}

fn drop_tag_entry(brush: &mut Map, field: &str, tag: &str) {
    let key = tag_dict(field);
    let Some(Value::Object(entries)) = brush.get(key) else {
        return;
    };
    if !entries.contains_key(tag) {
        return;
    }
    let mut entries = entries.clone();
    entries.remove(tag);
    if entries.is_empty() {
        brush.remove(key);
    } else {
        brush.insert(key, Value::Object(entries));
    }
}

/// `set_face_material(brush, key, ...)`: write fields to the face's one
/// home. `false` when `key` names no face.
pub fn set_face_material(brush: &mut Map, key: &str, edit: &MaterialEdit) -> bool {
    let values = edit.values();
    if has_geometry(brush) && brush::is_curve(brush) {
        let Some(planes) = brush::planes_mut(brush) else {
            return false;
        };
        if planes.is_empty() {
            return false;
        }
        for p in planes.iter_mut() {
            if let Some(p) = p.as_object_mut() {
                for (f, v) in &values {
                    write(p, f, v);
                }
            }
        }
        invalidate_geometry_cache(brush);
        return true;
    }
    if has_geometry(brush) {
        let Some(index) = plane_for_key(brush, key) else {
            return false;
        };
        let tag = {
            let planes = brush::planes_mut(brush).unwrap();
            let Some(plane) = planes[index].as_object_mut() else {
                return false;
            };
            for (f, v) in &values {
                write(plane, f, v);
            }
            plane.get("face").filter(|t| t.truthy()).map(py_str)
        };
        if let Some(tag) = tag {
            for (f, _) in &values {
                drop_tag_entry(brush, f, &tag);
            }
        }
        invalidate_geometry_cache(brush);
        return true;
    }
    if !FACE_TAGS.contains(&key) {
        return false;
    }
    for (f, v) in &values {
        let dict = tag_dict(f);
        let mut entries = brush
            .get(dict)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        match v {
            None => {
                entries.remove(key);
            }
            Some(v) => {
                entries.insert(key, v.stored());
            }
        }
        if entries.is_empty() {
            brush.remove(dict);
        } else {
            brush.insert(dict, Value::Object(entries));
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Conversion and normalisation
// ---------------------------------------------------------------------------

/// A field whose two homes disagreed during [`migrate_legacy`].
#[derive(Clone, Debug, PartialEq)]
pub struct Resolution {
    pub tag: String,
    pub field: &'static str,
    /// `"plane"` or `"tag"`.
    pub kept: &'static str,
    pub plane: Option<FieldValue>,
    pub per_tag: FieldValue,
}

fn tags_on_planes(brush: &Map) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for p in brush::planes_of(brush) {
        if let Some(Value::Str(t)) = p.get("face") {
            if !t.is_empty() && !tags.contains(t) {
                tags.push(t.clone());
            }
        }
    }
    tags
}

fn has_tag_copies(brush: &Map, tags: &[String]) -> bool {
    FIELDS.iter().any(|f| match brush.get(tag_dict(f)) {
        Some(Value::Object(m)) => m.keys().any(|k| tags.iter().any(|t| t == k.as_str())),
        _ => false,
    })
}

fn drop_tag_entries(brush: &mut Map, tags: &[String]) {
    for f in FIELDS {
        let key = tag_dict(f);
        let Some(Value::Object(entries)) = brush.get(key) else {
            continue;
        };
        let mut kept = entries.clone();
        kept.retain(|k, _| !tags.iter().any(|t| t == k));
        if kept.is_empty() {
            brush.remove(key);
        } else {
            brush.insert(key, Value::Object(kept));
        }
    }
}

/// `migrate_legacy(brush)`: settle every tagged face of a legacy convex
/// brush onto its plane; returns the fields whose two homes disagreed.
pub fn migrate_legacy(brush: &mut Map) -> Vec<Resolution> {
    if !has_geometry(brush) {
        return Vec::new();
    }
    let tags = tags_on_planes(brush);
    if !has_tag_copies(brush, &tags) {
        return Vec::new();
    }
    let mut resolutions = Vec::new();
    let source = brush.clone();
    let planes = brush::planes_mut(brush).unwrap();
    for pv in planes.iter_mut() {
        let Some(plane) = pv.as_object_mut() else {
            continue;
        };
        let tag = plane.get("face").cloned();
        if !tag.as_ref().is_some_and(Value::truthy) {
            continue;
        }
        for field in FIELDS {
            let on_plane = plane_value(plane, field);
            let per_tag = tag_value(&source, field, tag.as_ref());
            let kept = choose(field, on_plane.clone(), per_tag.clone());
            if let Some(pt) = &per_tag {
                if Some(pt) != on_plane.as_ref() {
                    resolutions.push(Resolution {
                        tag: py_str(tag.as_ref().unwrap()),
                        field,
                        kept: if kept == on_plane { "plane" } else { "tag" },
                        plane: on_plane.clone(),
                        per_tag: pt.clone(),
                    });
                }
            }
            write(plane, field, &kept);
        }
    }
    drop_tag_entries(brush, &tags);
    invalidate_geometry_cache(brush);
    resolutions
}

/// `drop_tag_copies(brush)`: remove per-tag entries for tags the planes
/// carry; returns how many entries went.
pub fn drop_tag_copies(brush: &mut Map) -> usize {
    if !has_geometry(brush) {
        return 0;
    }
    let tags = tags_on_planes(brush);
    if !has_tag_copies(brush, &tags) {
        return 0;
    }
    let mut dropped = 0;
    for f in FIELDS {
        if let Some(Value::Object(m)) = brush.get(tag_dict(f)) {
            dropped += tags.iter().filter(|t| m.contains_key(t)).count();
        }
    }
    drop_tag_entries(brush, &tags);
    dropped
}

/// `legacy_layout(brush)`: a copy laid out as builds before Stage 1 read it,
/// and the faces that layout cannot express.
pub fn legacy_layout(brush: &Map) -> (Map, Vec<String>) {
    let mut out = brush.clone();
    if !has_geometry(&out) {
        return (out, Vec::new());
    }
    let dicts = box_material_dicts(&out);
    for (field, entries) in dicts.iter() {
        let mut merged = match out.get(field) {
            Some(Value::Object(m)) => m.clone(),
            _ => Map::new(),
        };
        if let Value::Object(e) = entries {
            for (k, v) in e.iter() {
                merged.insert(k.clone(), v.clone());
            }
        }
        out.insert(field.clone(), Value::Object(merged));
    }
    let mut lossy = Vec::new();
    for (index, plane) in brush::planes_of(&out).iter().enumerate() {
        if !plane.get("face").is_some_and(Value::truthy)
            && plane.get("uv_natural").is_some_and(Value::truthy)
        {
            lossy.push(format!("#{index}.uv_natural"));
        }
    }
    if out.get("texture_tiling").is_some_and(Value::truthy) {
        lossy.push("tiling".to_string());
    }
    (out, lossy)
}

/// A level's `version` as Python's `int(level.get('version') or 0)` reads
/// it (0 when unreadable).
pub fn level_version(level: &Map) -> i64 {
    match level.get("version") {
        Some(v) if v.truthy() => py_int(v).unwrap_or(0),
        _ => 0,
    }
}

/// `export_legacy_level(level)`: a version-3 copy for builds before Stage 1,
/// and the faces it cannot express (`{brush id: [face, ...]}`).
pub fn export_legacy_level(level: &Map) -> (Map, Map) {
    let world;
    let level = if level_version(level) >= 5 {
        world = placement::export_world_level(level);
        &world
    } else {
        level
    };
    let mut out = Map::new();
    for (k, v) in level.iter() {
        if k != "brushes" {
            out.insert(k.clone(), v.clone());
        }
    }
    out.insert("version", Value::Int(CANONICAL_MAP_VERSION - 1));
    let mut brushes = Vec::new();
    let mut lossy = Map::new();
    if let Some(Value::Array(list)) = level.get("brushes") {
        for b in list {
            let Some(b) = b.as_object() else {
                brushes.push(b.clone());
                continue;
            };
            let (converted, faces) = legacy_layout(b);
            brushes.push(Value::Object(converted));
            if !faces.is_empty() {
                let id = py_str(b.get("id").unwrap_or(&Value::Null));
                lossy.insert(
                    id,
                    Value::Array(faces.into_iter().map(Value::Str).collect()),
                );
            }
        }
    }
    out.insert("brushes", Value::Array(brushes));
    (out, lossy)
}

/// `tag_material_onto_planes(brush, planes)`: a box's per-tag material onto
/// the tagged planes made from it.
pub fn tag_material_onto_planes(brush: &Map, planes: &mut [Map]) {
    for plane in planes.iter_mut() {
        let tag = match plane.get("face") {
            Some(Value::Str(t)) if !t.is_empty() => t.clone(),
            _ => continue,
        };
        let rec = box_record(brush, &tag);
        for f in FIELDS {
            if let Some(v) = rec.get(f) {
                plane.insert(f, v.stored());
            }
        }
    }
}

/// `planes_onto_tags(brush)`: tagged planes' material into the per-tag dicts.
pub fn planes_onto_tags(brush: &mut Map) {
    if !has_geometry(brush) {
        return;
    }
    for plane in brush::planes_of(brush) {
        let tag = match plane.get("face") {
            Some(Value::Str(t)) if FACE_TAGS.contains(&t.as_str()) => t.clone(),
            _ => continue,
        };
        let record = plane_record(&plane);
        for f in FIELDS {
            let dict = tag_dict(f);
            let mut entries = brush
                .get(dict)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            match record.get(f) {
                Some(v) => {
                    entries.insert(tag.clone(), v.stored());
                }
                None => {
                    entries.remove(&tag);
                }
            }
            if entries.is_empty() {
                brush.remove(dict);
            } else {
                brush.insert(dict, Value::Object(entries));
            }
        }
    }
}

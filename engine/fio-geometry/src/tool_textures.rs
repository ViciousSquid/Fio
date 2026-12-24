//! The editor's tool textures and old maps' names for them
//! (`engine/tool_textures.py`): the load-time rename every map goes through.

use fio_json::{Map, Value};

use crate::faces::{self, MaterialEdit};

pub const FOLDER: &str = "tools";
pub const PACK: &str = "editor_tools.fiopak";
pub const CLIP: &str = "tools/clip.jpg";
pub const NODRAW: &str = "tools/nodraw.jpg";
pub const TRIGGER: &str = "tools/trigger.jpg";
pub const GRAVITY: &str = "tools/gravity.jpg";
pub const GUI: &str = "tools/gui.png";
/// A mirror: a face that is drawn, as [`GUI`]'s is, showing the world
/// reflected (`fio_app::mirror_views`).
pub const MIRROR: &str = "tools/mirror.jpg";
pub const ALL: [&str; 6] = [CLIP, NODRAW, TRIGGER, GRAVITY, GUI, MIRROR];
/// Never listed by the asset browser.
pub const HIDDEN: [&str; 2] = [TRIGGER, GRAVITY];
pub const OPACITY_KEY: &str = "ToolOpacity";
pub const DEFAULT_OPACITY_PERCENT: f64 = 30.0;

const LEADING: [&str; 4] = ["/", "./", "assets/", "textures/"];
const IMAGE_EXTENSIONS: [&str; 6] = [".jpg", ".jpeg", ".png", ".tga", ".bmp", ".dds"];

/// Each tool texture by its stem.
pub fn by_stem(stem: &str) -> Option<&'static str> {
    match stem {
        "clip" => Some(CLIP),
        "nodraw" => Some(NODRAW),
        "trigger" => Some(TRIGGER),
        "gravity" => Some(GRAVITY),
        _ => None,
    }
}

/// `opacity(config)` given the setting's text (`None` when absent): 0..1.
pub fn opacity(setting: Option<&str>) -> f64 {
    let mut value = match setting {
        None => DEFAULT_OPACITY_PERCENT,
        Some(s) => crate::py::py_float_str(s).unwrap_or(DEFAULT_OPACITY_PERCENT),
    };
    if value.is_nan() {
        value = DEFAULT_OPACITY_PERCENT;
    }
    100.0f64.min(0.0f64.max(value)) / 100.0
}

/// `migrate_name(name)`: an old top-level tool texture name as its
/// `tools/` name; anything else unchanged.
pub fn migrate_name(name: &str) -> Option<&'static str> {
    let mut path = name.trim().replace('\\', "/").to_lowercase();
    let mut stripped = true;
    while stripped {
        stripped = false;
        for lead in LEADING {
            if let Some(rest) = path.strip_prefix(lead) {
                path = rest.to_string();
                stripped = true;
            }
        }
    }
    if let Some(rest) = path.strip_prefix("tools/") {
        path = rest.to_string();
    }
    if path.contains('/') {
        return None;
    }
    let dot = path.rfind('.')?;
    let (stem, ext) = (&path[..dot], &path[dot..]);
    if !IMAGE_EXTENSIONS.contains(&ext) {
        return None;
    }
    by_stem(stem)
}

/// [`migrate_name`] of a raw value (non-strings unchanged).
pub fn migrate_value(v: &Value) -> Value {
    match v {
        Value::Str(s) => match migrate_name(s) {
            Some(n) => Value::Str(n.to_string()),
            None => v.clone(),
        },
        other => other.clone(),
    }
}

/// The texture names a record holds: `textures` entries and plane `texture`s.
fn faces_of(brush: &Map) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(Value::Object(t)) = brush.get("textures") {
        out.extend(t.values().cloned());
    }
    if let Some(Value::Object(g)) = brush.get("geometry") {
        if let Some(Value::Array(planes)) = g.get("planes") {
            for p in planes {
                if let Some(t) = p.as_object().and_then(|p| p.get("texture")) {
                    out.push(t.clone());
                }
            }
        }
    }
    out
}

/// The texture every face of `brush` has for what it is: a gravity volume's,
/// or a section's (Rust-only), which is drawn as a trigger is.
fn volume_texture(brush: &Map) -> Option<&'static str> {
    let on = |k: &str| brush.get(k).is_some_and(Value::truthy);
    match (on("is_gravity_volume"), on("is_section")) {
        (true, _) => Some(GRAVITY),
        (_, true) => Some(TRIGGER),
        _ => None,
    }
}

/// `needs_migration(brush)`.
pub fn needs_migration(brush: &Map) -> bool {
    let faces = faces_of(brush);
    if let Some(own) = volume_texture(brush) {
        if faces.is_empty() || faces.iter().any(|v| v.as_str() != Some(own)) {
            return true;
        }
    }
    faces.iter().any(|v| &migrate_value(v) != v)
}

/// `migrate_brush(brush)`: rename the record's tool textures in place; a
/// gravity volume's faces take [`GRAVITY`], a section's [`TRIGGER`]. Returns whether anything changed.
pub fn migrate_brush(brush: &mut Map) -> bool {
    if !needs_migration(brush) {
        return false;
    }
    if let Some(Value::Object(t)) = brush.get_mut("textures") {
        for (_, v) in t.iter_mut() {
            *v = migrate_value(v);
        }
    }
    if let Some(Value::Object(g)) = brush.get_mut("geometry") {
        if let Some(Value::Array(planes)) = g.get_mut("planes") {
            for p in planes.iter_mut() {
                if let Some(p) = p.as_object_mut() {
                    if let Some(t) = p.get_mut("texture") {
                        *t = migrate_value(t);
                    }
                }
            }
        }
        for key in ["_geo_cache", "_geo_cache_sig", "_world_cache"] {
            brush.remove(key);
        }
    }
    if let Some(Value::Object(stash)) = brush.get("plain_face_textures") {
        let renamed: Map = stash.iter().map(|(k, v)| (k.clone(), migrate_value(v))).collect();
        brush.insert("plain_face_textures", Value::Object(renamed));
    }
    if let Some(own) = volume_texture(brush) {
        let keys = faces::face_keys(brush);
        if !matches!(brush.get(crate::kinds::STASH_KEY), Some(Value::Object(_))) {
            let mut kept = Map::new();
            for key in &keys {
                let tex = faces::face_record(brush, key).texture;
                if tex.as_deref() != Some(TRIGGER) && tex.as_deref() != Some(GRAVITY) {
                    kept.insert(key.clone(), tex.map(Value::Str).unwrap_or(Value::Null));
                }
            }
            brush.insert(crate::kinds::STASH_KEY, Value::Object(kept));
        }
        for key in &keys {
            faces::set_face_material(brush, key, &MaterialEdit::default().texture(own));
        }
    }
    true
}

/// `migrate_level(level)`: every brush record through [`migrate_brush`];
/// returns how many changed.
pub fn migrate_level(level: &mut Map) -> usize {
    let mut changed = 0;
    if let Some(Value::Array(brushes)) = level.get_mut("brushes") {
        for b in brushes.iter_mut() {
            if let Some(m) = b.as_object_mut() {
                if needs_migration(m) {
                    migrate_brush(m);
                    changed += 1;
                }
            }
        }
    }
    changed
}

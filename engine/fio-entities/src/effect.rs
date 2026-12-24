//! `engine/effect_entity.py`: the Effect entity's authored defaults and
//! constructor-time normalisation.

use crate::class::Ctor;
use crate::core_types::{b, f, iv, s};
use crate::pyval::{py_float, py_int_mod32, py_max, py_min, py_str, py_strip};
use crate::thing::Thing;
use fio_json::Value;

pub const EFFECT_TYPES: [&str; 5] = ["FIRE", "ORB", "EXPLOSION", "CUSTOM", "PARTICLES"];
pub const EMITTER_PRESETS: [&str; 7] =
    ["NONE", "SMOKE", "STEAM", "SPARKS", "SPLASH", "MIST", "DUST"];
pub const EMITTER_SCALE_RANGE: (f64, f64) = (0.1, 8.0);
pub const EFFECT_ORB_LIGHT_COLOUR: [i64; 3] = [74, 155, 255];

pub fn fire_textures() -> Vec<String> {
    (1..=5)
        .map(|n| format!("assets/textures/effects/fire{n:02}.gif"))
        .collect()
}
pub fn orb_textures() -> Vec<String> {
    (1..=5)
        .map(|n| format!("assets/textures/effects/orb{n:02}.gif"))
        .collect()
}

/// `EFFECT_DEFAULTS`, in order.
pub fn effect_defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("effect_type", s("FIRE")),
        ("preview", b(false)),
        ("silent", b(false)),
        ("fire_texture", Value::Str(fire_textures()[0].clone())),
        ("orb_texture", Value::Str(orb_textures()[0].clone())),
        ("custom_gif", s("")),
        ("custom_loop", b(true)),
        ("width", f(32.0)),
        ("height", f(46.0)),
        ("intensity", f(1.0)),
        ("colour", iv(&[255, 110, 25])),
        ("lifetime", f(0.5)),
        ("light_enabled", b(true)),
        ("light_radius", f(128.0)),
        ("light_intensity", f(2.5)),
        ("light_colour", iv(&[255, 165, 70])),
        ("emitter", s("NONE")),
        ("emitter_rate", f(1.0)),
        ("emitter_scale", f(1.0)),
        ("emitter_tint", iv(&[255, 255, 255])),
    ]
}

/// `_clamped_float(value, default, lo, hi)`.
pub fn clamped_float(v: Option<&Value>, default: f64, lo: f64, hi: f64) -> f64 {
    match v.and_then(py_float) {
        None => default,
        Some(x) if x.is_nan() => default,
        Some(x) => py_max(lo, py_min(hi, x)),
    }
}

/// `normalise_emitter(value)`.
pub fn normalise_emitter(v: Option<&Value>) -> String {
    let name = match v {
        None | Some(Value::Null) => "NONE".to_string(),
        Some(x) => py_strip(&py_str(x)).to_uppercase(),
    };
    if EMITTER_PRESETS.contains(&name.as_str()) {
        name
    } else {
        "NONE".into()
    }
}

/// `normalise_tint(value)`: three 0..255 ints, else white. `round()` is
/// half-to-even; an infinite component (OverflowError in Python) gives white.
pub fn normalise_tint(v: Option<&Value>) -> Value {
    let white = || iv(&[255, 255, 255]);
    let items: Vec<Value> = match v {
        Some(Value::Array(a)) => a.iter().take(3).cloned().collect(),
        Some(Value::Str(st)) => st
            .chars()
            .take(3)
            .map(|c| Value::Str(c.to_string()))
            .collect(),
        Some(Value::Object(m)) => m
            .keys()
            .take(3)
            .map(|k| Value::Str(k.to_string()))
            .collect(),
        _ => return white(),
    };
    let mut out = Vec::new();
    for it in &items {
        match py_float(it) {
            Some(x) if x.is_finite() => out.push(x.round_ties_even().clamp(0.0, 255.0) as i64),
            _ => return white(),
        }
    }
    if out.len() != 3 {
        return white();
    }
    iv(&out)
}

/// `_seed_from_id(value)`: FNV-1a over `str(value)`'s UTF-8, never 0.
pub fn seed_from_id(v: &Value) -> u32 {
    let mut h: u32 = 2166136261;
    for byte in py_str(v).bytes() {
        h = (h ^ byte as u32).wrapping_mul(16777619);
    }
    if h == 0 {
        1
    } else {
        h
    }
}

fn truthy_text(v: &str) -> bool {
    matches!(
        v.trim().to_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

pub(crate) fn effect_init(c: &mut Ctor<'_>) {
    c.super_init();
    c.set("type", s("effect"));
    c.remove("size");
    c.remove("scale");
    let supplied: Vec<String> = c.props.keys().map(|k| k.to_string()).collect();
    let was = |k: &str| supplied.iter().any(|x| x == k);
    for (k, v) in effect_defaults() {
        c.setdefault(k, v);
    }
    let et = c
        .get("effect_type")
        .map(|v| py_strip(&py_str(v)).to_uppercase())
        .unwrap_or_else(|| "FIRE".into());
    let effect_type = if EFFECT_TYPES.contains(&et.as_str()) {
        et
    } else {
        "FIRE".into()
    };
    c.set("effect_type", Value::Str(effect_type.clone()));
    if effect_type == "ORB" {
        if !was("width") {
            c.set("width", f(32.0));
        }
        if !was("height") {
            c.set("height", f(32.0));
        }
        c.set("light_colour", iv(&EFFECT_ORB_LIGHT_COLOUR));
    } else if effect_type == "PARTICLES" {
        if !was("width") {
            c.set("width", f(32.0));
        }
        if !was("height") {
            c.set("height", f(8.0));
        }
        if !was("light_enabled") {
            c.set("light_enabled", b(false));
        }
        if !was("emitter") {
            c.set("emitter", s("SMOKE"));
        }
    }
    let em = normalise_emitter(c.get("emitter"));
    c.set("emitter", Value::Str(em));
    let rate = clamped_float(c.get("emitter_rate"), 1.0, 0.0, 1.0);
    c.set("emitter_rate", f(rate));
    let scale = clamped_float(
        c.get("emitter_scale"),
        1.0,
        EMITTER_SCALE_RANGE.0,
        EMITTER_SCALE_RANGE.1,
    );
    c.set("emitter_scale", f(scale));
    let tint = normalise_tint(c.get("emitter_tint"));
    c.set("emitter_tint", tint);

    for (key, list) in [
        ("fire_texture", fire_textures()),
        ("orb_texture", orb_textures()),
    ] {
        let t = c
            .get(key)
            .map(|v| py_str(v).replace('\\', "/"))
            .unwrap_or_else(|| list[0].clone());
        let t = if list.contains(&t) {
            t
        } else {
            list[0].clone()
        };
        c.set(key, Value::Str(t));
    }
    let gif = c
        .get("custom_gif")
        .map(|v| py_strip(&py_str(v)).replace('\\', "/"))
        .unwrap_or_default();
    c.set("custom_gif", Value::Str(gif));
    let cl = match c.get("custom_loop") {
        Some(Value::Str(t)) => truthy_text(t),
        Some(v) => v.truthy(),
        None => true,
    };
    c.set("custom_loop", b(cl));
    let silent = match c.get("silent") {
        Some(Value::Str(t)) => truthy_text(t),
        Some(v) => v.truthy(),
        None => false,
    };
    c.set("silent", b(silent));
    let seed = match c.get("effect_seed").and_then(py_int_mod32) {
        Some(x) => x,
        None => seed_from_id(c.get("id").unwrap_or(&s("effect"))),
    };
    c.set(
        "effect_seed",
        Value::Int(if seed == 0 { 1 } else { seed as i64 }),
    );
}

pub(crate) fn effect_after_duplicate(t: &mut Thing) {
    let seed = seed_from_id(t.properties.get("id").unwrap_or(&s("effect")));
    t.set_property("effect_seed", Value::Int(seed as i64));
}

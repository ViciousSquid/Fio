//! A map's sky cycle: the time of day passing slowly while the map is
//! played (`engine/sky_cycle.py`).
//!
//! A map may give its primary PlayerStart a `sky_cycle`: keyframes of the
//! day, each a sky panorama, an HD look (`hd_*` values, [`crate::hd_sky`])
//! and how the map's lights and light volumes are lit (by name pattern: a
//! colour and a multiplier on the authored intensity). In Play the look
//! moves from each keyframe to the next over `stage_seconds` of real time
//! (210 by default), continuously, then holds at the last keyframe -- or
//! goes back round to the first, with `loop`. It runs only in Play and only
//! on unpaused ticks.
//!
//! The parsing, validation and maths are plain functions on the authored
//! value; [`SkyCycleRuntime`] is the Play-time part the session owns. Its
//! [`Frame`] is what a view reads: the panoramas to show and how far
//! between them, the HD sky of the moment and Classic's tint. The lights it
//! drives are written into the World through the session's [`WriteLog`]
//! (journalled, so the renderers' light rows refresh from the journal, and
//! put back at Stop), ten times a second at most and only when a light's
//! rounded value changed. The frame carries a version ([`SkyCycleRuntime::
//! look_version`]) that moves only when what a renderer draws from changed,
//! so a view re-reads it on a change and never per frame.

use crate::hd_sky::{self, Default as HdDefault, HdSky, Kind};
use crate::writes::WriteLog;
use fio_geometry::py::{py_float, py_round, py_str};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::{Handle, ObjectRef, World};

/// `PROPERTY`: the PlayerStart property that holds a map's cycle.
pub const PROPERTY: &str = "sky_cycle";
/// `DEFAULT_STAGE_SECONDS`.
pub const DEFAULT_STAGE_SECONDS: f64 = 210.0;
/// `MIN_STAGE_SECONDS`: no transition is shorter.
pub const MIN_STAGE_SECONDS: f64 = 0.5;
/// `UPDATE_INTERVAL`: real seconds between two updates of what the cycle
/// drives (ten a second: a continuous change to the eye).
pub const UPDATE_INTERVAL: f64 = 0.1;
/// `BLEND_STEP`: how far apart two blend values must be for the published
/// frame to change.
pub const BLEND_STEP: f64 = 1.0 / 512.0;
/// The widest a sun that moves goes between two published frames, in
/// degrees: a transition it goes far in is cut finer than [`BLEND_STEP`].
pub const SUN_STEP: f64 = 0.1;
/// How far the sun goes before the lamps that stand in for it follow
/// ([`SUN_AIM`]), in degrees: each step has their shadows drawn again.
pub const LAMP_STEP: f64 = 0.2;
/// Whether a Light stands in for a sky cycle's sun.
pub const FOLLOWS_SUN: &str = "follows_sun";
/// The `[x, y, z]` such a Light shines at: it stands as far from there as it
/// was placed, on the sun's side, and faces it.
pub const SUN_AIM: &str = "sun_aim";

/// `EASES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    Smooth,
    Linear,
}

/// `LightOverride`: one entry of a keyframe's `lights`.
#[derive(Clone, Debug, PartialEq)]
pub struct LightOverride {
    pub pattern: String,
    /// `(r, g, b)` 0..255, or `None`: authored.
    pub colour: Option<[f64; 3]>,
    /// A multiplier, or `None`: 1.
    pub intensity: Option<f64>,
}

/// `Keyframe`.
#[derive(Clone, Debug, PartialEq)]
pub struct Keyframe {
    pub name: String,
    pub sky_image: String,
    pub seconds: Option<f64>,
    /// The keyframe's `hd_*` values (only hd keys kept), as authored.
    pub hd: Map,
    pub lights: Vec<LightOverride>,
    /// Classic's tint: the frame multiplier (r, g, b, 0..1) it makes.
    pub classic: Option<[f64; 3]>,
}

/// `Cycle`.
#[derive(Clone, Debug, PartialEq)]
pub struct Cycle {
    pub keyframes: Vec<Keyframe>,
    pub stage_seconds: f64,
    pub looping: bool,
    pub ease: Ease,
}

/// `_finite(value, default)`: Python `float(value)` when finite.
fn finite(v: Option<&Value>) -> Option<f64> {
    v.and_then(py_float).filter(|x| x.is_finite())
}

/// `str(value or "")`.
fn str_or_empty(v: Option<&Value>) -> String {
    match v {
        Some(v) if v.truthy() => py_str(v),
        _ => String::new(),
    }
}

/// `display_colour(value)`: an authored colour -- `[r, g, b]` 0..255 or
/// `#rrggbb` -- as 0..255 floats (a hex one is not clamped, as Python's).
pub fn display_colour(v: Option<&Value>) -> Option<[f64; 3]> {
    let v = v?;
    if let Value::Str(s) = v {
        return hd_sky::hex_rgb(s);
    }
    let rgb = hd_sky::first_three(v)?;
    if !rgb.iter().all(|x| x.is_finite()) {
        return None;
    }
    Some(rgb.map(|x| x.clamp(0.0, 255.0)))
}

/// `_light_override(entry)`.
fn light_override(entry: &Value) -> Option<LightOverride> {
    let m = entry.as_object()?;
    let name = match m.get("match") {
        Some(v) if v.truthy() => Some(v),
        _ => m.get("name"),
    };
    let pattern = str_or_empty(name).trim().to_string();
    if pattern.is_empty() {
        return None;
    }
    // `entry.get("colour", entry.get("color"))`: a `colour` key wins even
    // when it holds nothing readable.
    let colour = display_colour(if m.contains_key("colour") {
        m.get("colour")
    } else {
        m.get("color")
    });
    let intensity = finite(m.get("intensity")).map(|x| x.clamp(0.0, 100.0));
    if colour.is_none() && intensity.is_none() {
        return None;
    }
    Some(LightOverride {
        pattern,
        colour,
        intensity,
    })
}

/// `_classic(entry)`: a keyframe's `classic` as the frame multiplier it
/// makes, or `None` (none, or unreadable).
fn classic(entry: Option<&Value>) -> Option<[f64; 3]> {
    let m = entry?.as_object()?;
    let tint = display_colour(m.get("tint"))?;
    let strength = finite(m.get("strength")).unwrap_or(1.0).clamp(0.0, 1.0);
    Some(tint.map(|c| 1.0 + (c / 255.0 - 1.0) * strength))
}

/// `_keyframe(entry)`.
fn keyframe(entry: &Value) -> Option<Keyframe> {
    let m = entry.as_object()?;
    let mut hd = Map::new();
    if let Some(Value::Object(h)) = m.get("hd") {
        for (k, v) in h.iter() {
            if hd_sky::is_hd_key(k.as_str()) {
                hd.insert(k.clone(), v.clone());
            }
        }
    }
    let lights = match m.get("lights") {
        Some(Value::Array(a)) => a.iter().filter_map(light_override).collect(),
        _ => Vec::new(),
    };
    let sky_image = match m.get("sky_image") {
        Some(Value::Str(s)) => s.trim().to_string(),
        _ => String::new(),
    };
    Some(Keyframe {
        name: str_or_empty(m.get("name")),
        sky_image,
        seconds: finite(m.get("seconds")).map(|s| s.max(MIN_STAGE_SECONDS)),
        hd,
        lights,
        classic: classic(m.get("classic")),
    })
}

/// `parse(value)`: the cycle a stored `sky_cycle` value describes (an
/// object, or its JSON text), or `None` (absent, switched off, unreadable
/// or without keyframes).
pub fn parse(value: Option<&Value>) -> Option<Cycle> {
    let parsed;
    let value = match value? {
        Value::Str(s) => {
            let text = s.trim();
            if text.is_empty() {
                return None;
            }
            parsed = fio_json::parse(text).ok()?;
            &parsed
        }
        v => v,
    };
    let m = value.as_object()?;
    if !hd_sky::truth(Some(m.get("enabled").unwrap_or(&Value::Bool(true))), true) {
        return None;
    }
    let frames = m.get("keyframes")?.as_array()?;
    let keyframes: Vec<Keyframe> = frames.iter().filter_map(keyframe).collect();
    if keyframes.is_empty() {
        return None;
    }
    let seconds = finite(m.get("stage_seconds")).unwrap_or(DEFAULT_STAGE_SECONDS);
    let ease = match m.get("ease") {
        Some(v) if v.truthy() => py_str(v).trim().to_lowercase(),
        _ => "smooth".into(),
    };
    Some(Cycle {
        keyframes,
        stage_seconds: seconds.max(MIN_STAGE_SECONDS),
        looping: hd_sky::truth(Some(m.get("loop").unwrap_or(&Value::Bool(false))), false),
        ease: if ease == "linear" {
            Ease::Linear
        } else {
            Ease::Smooth
        },
    })
}

/// What Python's `for x in value` walks for a keyframe's `hd` or `lights`
/// (`value or ()`): a list's items, an object's keys, a text's characters.
/// (A number or `true` makes Python raise; nothing is walked here.)
fn iterate(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::Object(m)) => m
            .iter()
            .map(|(k, _)| Value::Str(k.as_str().to_string()))
            .collect(),
        Some(Value::Str(s)) => s.chars().map(|c| Value::Str(c.to_string())).collect(),
        _ => Vec::new(),
    }
}

/// `problems(value)`: what is wrong with a stored `sky_cycle` (an object,
/// or its JSON text), as sentences (none for a good one), for the editor
/// to show before it stores it.
pub fn problems(value: &Value) -> Vec<String> {
    match value {
        Value::Str(text) => problems_text(text),
        v => problems_of(v),
    }
}

/// `problems(text)`: the cycle as the editor's dialog holds it, as JSON
/// text.
pub fn problems_text(text: &str) -> Vec<String> {
    match fio_json::parse(text) {
        Ok(v) => problems_of(&v),
        Err(e) => vec![format!("Not JSON: {e}")],
    }
}

/// `problems` once the value is read (a text is not read again).
fn problems_of(value: &Value) -> Vec<String> {
    let Some(m) = value.as_object() else {
        return vec!["The cycle is an object with a \"keyframes\" list.".into()];
    };
    let mut out = Vec::new();
    let frames = match m.get("keyframes").and_then(Value::as_array) {
        Some(f) if !f.is_empty() => f,
        _ => {
            out.push("\"keyframes\" must be a list of at least one keyframe.".into());
            return out;
        }
    };
    for (index, entry) in frames.iter().enumerate() {
        let label = format!("Keyframe {}", index + 1);
        let Some(e) = entry.as_object() else {
            out.push(format!("{label} is not an object."));
            continue;
        };
        for key in iterate(e.get("hd")) {
            let key = py_str(&key);
            if !hd_sky::is_hd_key(&key) {
                out.push(format!("{label}: \"{key}\" is not an hd_* property."));
            }
        }
        match e.get("classic") {
            None | Some(Value::Null) => {}
            c @ Some(_) => {
                if classic(c).is_none() {
                    out.push(format!(
                        "{label}: \"classic\" is {{\"tint\": [r, g, b], \"strength\": 0..1}}."
                    ));
                }
            }
        }
        for light in iterate(e.get("lights")) {
            if light_override(&light).is_none() {
                out.push(format!(
                    "{label}: a light entry needs a \"match\" and a colour or an intensity."
                ));
            }
        }
    }
    match m.get("ease") {
        None | Some(Value::Null) => {}
        Some(Value::Str(s)) if s == "smooth" || s == "linear" => {}
        _ => out.push("\"ease\" is \"smooth\" or \"linear\".".into()),
    }
    out
}

// ---------------------------------------------------------------------------
// Time
// ---------------------------------------------------------------------------

/// `transition_seconds(cycle, index)`.
pub fn transition_seconds(cycle: &Cycle, index: usize) -> f64 {
    cycle.keyframes[index]
        .seconds
        .unwrap_or(cycle.stage_seconds)
}

/// `transitions(cycle)`: one between each two keyframes, and one back to
/// the first when it loops.
pub fn transitions(cycle: &Cycle) -> usize {
    match cycle.keyframes.len() {
        n if n < 2 => 0,
        n if cycle.looping => n,
        n => n - 1,
    }
}

/// `duration(cycle)`: real seconds from the first keyframe to the last
/// (round to the first again, looping). Summed in order, as Python's
/// `sum`.
pub fn duration(cycle: &Cycle) -> f64 {
    let mut total = 0.0;
    for i in 0..transitions(cycle) {
        total += transition_seconds(cycle, i);
    }
    total
}

/// `ease(t, kind)`.
pub fn ease(t: f64, kind: Ease) -> f64 {
    let t = t.clamp(0.0, 1.0);
    match kind {
        Ease::Linear => t,
        Ease::Smooth => t * t * (3.0 - 2.0 * t),
    }
}

/// `position(cycle, clock)`: `(a, b, t)` -- between keyframes `a` and `b`,
/// `t` (eased) of the way. Past the end of a cycle that does not loop, at
/// its last keyframe.
pub fn position(cycle: &Cycle, clock: f64) -> (usize, usize, f64) {
    let count = cycle.keyframes.len();
    let steps = transitions(cycle);
    if steps == 0 {
        return (0, 0, 0.0);
    }
    let mut clock = clock.max(0.0);
    let total = duration(cycle);
    if cycle.looping {
        clock = if total > 0.0 { clock % total } else { 0.0 };
    } else if clock >= total {
        return (count - 1, count - 1, 0.0);
    }
    for index in 0..steps {
        let span = transition_seconds(cycle, index);
        if clock < span {
            return (index, (index + 1) % count, ease(clock / span, cycle.ease));
        }
        clock -= span;
    }
    (count - 1, count - 1, 0.0)
}

/// `clock_at_stage(cycle, stage)`: keyframe `int(stage)` plus the
/// (un-eased) fraction of the transition after it.
pub fn clock_at_stage(cycle: &Cycle, stage: f64) -> f64 {
    let steps = transitions(cycle);
    if steps == 0 {
        return 0.0;
    }
    let stage = stage.max(0.0);
    let whole = stage.trunc();
    if !cycle.looping && whole >= steps as f64 {
        return duration(cycle);
    }
    let whole_i = whole as usize;
    let (laps, index) = (whole_i / steps, whole_i % steps);
    let mut before = 0.0;
    for i in 0..index {
        before += transition_seconds(cycle, i);
    }
    laps as f64 * duration(cycle) + before + (stage - whole) * transition_seconds(cycle, index)
}

/// `stage_of(cycle, clock)`: the inverse of [`clock_at_stage`].
pub fn stage_of(cycle: &Cycle, clock: f64) -> f64 {
    let steps = transitions(cycle);
    if steps == 0 {
        return 0.0;
    }
    let mut clock = clock.max(0.0);
    let total = duration(cycle);
    let mut laps = 0usize;
    if cycle.looping && total > 0.0 {
        // `int(clock // total)`: CPython's float floor division
        // (`float_floor_div`: from the exact remainder, rounded to the
        // nearer whole number).
        let div = (clock - clock % total) / total;
        let mut floor = div.floor();
        if div - floor > 0.5 {
            floor += 1.0;
        }
        laps = floor as usize;
        clock -= laps as f64 * total;
    } else if clock >= total {
        return steps as f64;
    }
    for index in 0..steps {
        let span = transition_seconds(cycle, index);
        if clock < span {
            return (laps * steps + index) as f64 + clock / span;
        }
        clock -= span;
    }
    (laps * steps + steps) as f64
}

// ---------------------------------------------------------------------------
// What a moment looks like
// ---------------------------------------------------------------------------

/// `keyframe_skies(cycle, default_sky)`: each keyframe's panorama -- its
/// own, else the one before it, else the map's.
pub fn keyframe_skies(cycle: &Cycle, default_sky: &str) -> Vec<String> {
    let mut current = default_sky.trim().to_string();
    cycle
        .keyframes
        .iter()
        .map(|k| {
            if !k.sky_image.is_empty() {
                current = k.sky_image.clone();
            }
            current.clone()
        })
        .collect()
}

/// `_property_default(field)`: a field's default as a property stores it.
fn property_default(field: &hd_sky::Field) -> Value {
    match field.default {
        HdDefault::Rgb(c) if field.kind == Kind::Colour => {
            Value::Array(c.iter().map(|x| Value::Float(x * 255.0)).collect())
        }
        HdDefault::Num(x) => Value::Float(x),
        _ => Value::Null,
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// How far compass bearing `b` is from `a`, the short way round: -180
/// (left out) to 180. (Halfway round it goes up: 90 to 270 by 180.)
fn turn(a: f64, b: f64) -> f64 {
    let d = (b - a).rem_euclid(360.0);
    if d > 180.0 {
        d - 360.0
    } else {
        d
    }
}

/// `t` in the steps a frame is published in: [`BLEND_STEP`], or as much
/// finer as has the sun go [`SUN_STEP`] at most.
fn sun_steps(cycle: &Cycle, a: usize, b: usize, t: f64, base: &Map) -> f64 {
    let at = |i: usize, key: &str| {
        let own = cycle.keyframes[i].hd.get(key).or_else(|| base.get(key));
        finite(own).or_else(|| finite(Some(&property_default(hd_sky::field(key)?))))
    };
    let (az, el) = ("hd_sun_azimuth", "hd_sun_elevation");
    let along = at(a, az).zip(at(b, az)).map_or(0.0, |(a, b)| turn(a, b));
    let (e, f) = at(a, el).zip(at(b, el)).unwrap_or_default();
    // (A bearing is less of a way the higher the sun.)
    let along = along * fio_math::det::cos(e.min(f).to_radians());
    let finer = (fio_math::det::hypot(along, f - e) * BLEND_STEP / SUN_STEP)
        .ceil()
        .max(1.0);
    (t / BLEND_STEP * finer).round_ties_even() * BLEND_STEP / finer
}

/// The way toward the sun (0 is +Z, 90 is +X).
fn toward(azimuth: f64, elevation: f64) -> [f64; 3] {
    let ((s, c), (up, level)) = (
        fio_math::det::sin_cos(azimuth.to_radians()),
        fio_math::det::sin_cos(elevation.clamp(1.0, 89.5).to_radians()),
    );
    [s * level, up, c * level]
}

/// `blend_hd(cycle, a, b, t, base)`: the `hd_*` values between keyframes
/// `a` and `b`, `t` of the way -- every key either names, blended; `base`
/// holds the map's own values (where a keyframe leaves a key out).
pub fn blend_hd(cycle: &Cycle, a: usize, b: usize, t: f64, base: &Map) -> Map {
    let (first, second) = (&cycle.keyframes[a].hd, &cycle.keyframes[b].hd);
    let mut out = Map::new();
    let keys = first.iter().map(|(k, _)| k).chain(
        second
            .iter()
            .map(|(k, _)| k)
            .filter(|k| !first.contains_key(k.as_str())),
    );
    for key in keys {
        let field = hd_sky::field(key.as_str()).expect("parse keeps only hd keys");
        let fallback = base
            .get(key.as_str())
            .cloned()
            .unwrap_or_else(|| property_default(field));
        let va = first
            .get(key.as_str())
            .cloned()
            .unwrap_or_else(|| fallback.clone());
        let vb = second
            .get(key.as_str())
            .cloned()
            .unwrap_or_else(|| fallback.clone());
        let pick = |va: Value, vb: Value| if t < 0.5 { va } else { vb };
        let value = match field.kind {
            Kind::Float => {
                let d = match field.default {
                    HdDefault::Num(d) => d,
                    _ => 0.0,
                };
                let na = finite(Some(&va)).unwrap_or(d);
                let nb = finite(Some(&vb)).unwrap_or(d);
                // A bearing goes the short way round (Python: 350 to 10 by
                // way of 180).
                Value::Float(if key.as_str() == "hd_sun_azimuth" {
                    match turn(na, nb) {
                        d if d == nb - na => lerp(na, nb, t),
                        d => (na + d * t).rem_euclid(360.0),
                    }
                } else {
                    lerp(na, nb, t)
                })
            }
            Kind::Colour => match (display_colour(Some(&va)), display_colour(Some(&vb))) {
                (Some(ca), Some(cb)) => Value::Array(
                    (0..3)
                        .map(|i| Value::Float(py_round(lerp(ca[i], cb[i], t), 3)))
                        .collect(),
                ),
                _ => pick(va, vb),
            },
            _ => pick(va, vb),
        };
        out.insert(key.clone(), value);
    }
    out
}

/// `blend_classic(cycle, a, b, t)`: Classic's frame multiplier between two
/// keyframes, or `None` where it would change nothing.
pub fn blend_classic(cycle: &Cycle, a: usize, b: usize, t: f64) -> Option<[f64; 3]> {
    let (first, second) = (cycle.keyframes[a].classic, cycle.keyframes[b].classic);
    if first.is_none() && second.is_none() {
        return None;
    }
    let (x, y) = (first.unwrap_or([1.0; 3]), second.unwrap_or([1.0; 3]));
    let out = [0, 1, 2].map(|i| py_round(lerp(x[i], y[i], t), 4));
    if out.iter().all(|&c| c == 1.0) {
        None
    } else {
        Some(out)
    }
}

/// `matches(cycle, names)`: for each keyframe, for each name, the index of
/// the first of its light entries whose pattern matches the name.
pub fn matches(cycle: &Cycle, names: &[String]) -> Vec<Vec<Option<usize>>> {
    let patterns: Vec<Vec<Pattern>> = cycle
        .keyframes
        .iter()
        .map(|k| k.lights.iter().map(|o| Pattern::new(&o.pattern)).collect())
        .collect();
    patterns
        .iter()
        .map(|row| {
            names
                .iter()
                .map(|n| row.iter().position(|p| p.matches(n)))
                .collect()
        })
        .collect()
}

/// `light_at(base_colour, base_intensity, first, second, t)`: a light's
/// colour and intensity between two keyframes' entries for it.
pub fn light_at(
    base_colour: [f64; 3],
    base_intensity: f64,
    first: Option<&LightOverride>,
    second: Option<&LightOverride>,
    t: f64,
) -> ([f64; 3], f64) {
    let ca = first.and_then(|o| o.colour).unwrap_or(base_colour);
    let cb = second.and_then(|o| o.colour).unwrap_or(base_colour);
    let ma = first.and_then(|o| o.intensity).unwrap_or(1.0);
    let mb = second.and_then(|o| o.intensity).unwrap_or(1.0);
    (
        [0, 1, 2].map(|i| lerp(ca[i], cb[i], t)),
        base_intensity * lerp(ma, mb, t),
    )
}

// ---------------------------------------------------------------------------
// fnmatch.fnmatchcase
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Tok {
    Star,
    AnyChar,
    Never,
    Lit(char),
    Set {
        negate: bool,
        items: Vec<(char, char)>,
    },
}

/// A compiled `fnmatch` pattern (`fnmatch.translate`, matched case
/// sensitively over the whole name, `*` and `?` crossing every character).
#[derive(Clone, Debug)]
pub struct Pattern(Vec<Tok>);

impl Pattern {
    /// `fnmatch._translate`'s reading of a pattern.
    pub fn new(pat: &str) -> Pattern {
        let p: Vec<char> = pat.chars().collect();
        let n = p.len();
        let mut out = Vec::new();
        let mut i = 0;
        while i < n {
            let c = p[i];
            i += 1;
            match c {
                '*' => {
                    if !matches!(out.last(), Some(Tok::Star)) {
                        out.push(Tok::Star);
                    }
                }
                '?' => out.push(Tok::AnyChar),
                '[' => {
                    let mut j = i;
                    if j < n && p[j] == '!' {
                        j += 1;
                    }
                    if j < n && p[j] == ']' {
                        j += 1;
                    }
                    while j < n && p[j] != ']' {
                        j += 1;
                    }
                    if j >= n {
                        out.push(Tok::Lit('['));
                        continue;
                    }
                    out.push(set(&p, i, j));
                    i = j + 1;
                }
                c => out.push(Tok::Lit(c)),
            }
        }
        Pattern(out)
    }

    /// `fnmatchcase(name, pattern)`.
    pub fn matches(&self, name: &str) -> bool {
        let s: Vec<char> = name.chars().collect();
        // Iterative glob matching with one backtrack point per star (any
        // later star supersedes it), which is exact for these tokens.
        let toks = &self.0;
        let (mut ti, mut si) = (0usize, 0usize);
        let mut back: Option<(usize, usize)> = None;
        loop {
            if ti < toks.len() {
                let one = |t: &Tok, c: char| match t {
                    Tok::AnyChar => true,
                    Tok::Never | Tok::Star => false,
                    Tok::Lit(l) => *l == c,
                    Tok::Set { negate, items } => {
                        items.iter().any(|&(lo, hi)| lo <= c && c <= hi) != *negate
                    }
                };
                match &toks[ti] {
                    Tok::Star => {
                        back = Some((ti, si));
                        ti += 1;
                        continue;
                    }
                    t if si < s.len() && one(t, s[si]) => {
                        ti += 1;
                        si += 1;
                        continue;
                    }
                    _ => {}
                }
            } else if si == s.len() {
                return true;
            }
            match back {
                Some((bt, bs)) if bs < s.len() => {
                    back = Some((bt, bs + 1));
                    ti = bt + 1;
                    si = bs + 1;
                }
                _ => return false,
            }
        }
    }
}

/// A `[...]` set between `p[i]` (after the `[`) and `p[j]` (the `]`), as
/// `fnmatch._translate` turns it into a regular expression's class.
fn set(p: &[char], i: usize, j: usize) -> Tok {
    let stuff: Vec<char> = p[i..j].to_vec();
    let negate_mark = p[i] == '!';
    // The class's pieces: literal runs, a range between the end of one and
    // the start of the next.
    let chunks: Vec<Vec<char>> = if !stuff.contains(&'-') {
        vec![stuff]
    } else {
        let mut chunks: Vec<Vec<char>> = Vec::new();
        let mut i = i;
        let mut k = if negate_mark { i + 2 } else { i + 1 };
        loop {
            let found = (k..j).find(|&q| p[q] == '-');
            let Some(q) = found else { break };
            chunks.push(p[i..q].to_vec());
            i = q + 1;
            k = q + 3;
        }
        let last: Vec<char> = p[i..j].to_vec();
        if !last.is_empty() {
            chunks.push(last);
        } else if let Some(c) = chunks.last_mut() {
            c.push('-');
        }
        // Remove empty ranges -- invalid in RE.
        let mut k = chunks.len().saturating_sub(1);
        while k > 0 {
            let (prev_last, next_first) =
                (chunks[k - 1].last().copied(), chunks[k].first().copied());
            if let (Some(a), Some(b)) = (prev_last, next_first) {
                if a > b {
                    let tail: Vec<char> = chunks[k][1..].to_vec();
                    chunks[k - 1].pop();
                    chunks[k - 1].extend(tail);
                    chunks.remove(k);
                }
            }
            k -= 1;
        }
        chunks
    };
    // `stuff` as joined: empty never matches, a lone `!` is any character.
    let total: usize = chunks.iter().map(Vec::len).sum::<usize>() + chunks.len().saturating_sub(1);
    if total == 0 {
        return Tok::Never;
    }
    let negate = chunks.first().and_then(|c| c.first()) == Some(&'!');
    if negate && total == 1 {
        return Tok::AnyChar;
    }
    let mut items = Vec::new();
    for (n, chunk) in chunks.iter().enumerate() {
        let body: &[char] = if n == 0 && negate { &chunk[1..] } else { chunk };
        let lo = usize::from(n > 0);
        let hi = if n + 1 < chunks.len() {
            body.len().saturating_sub(1)
        } else {
            body.len()
        };
        for &c in body.iter().take(hi).skip(lo) {
            items.push((c, c));
        }
        if n > 0 {
            if let (Some(&a), Some(&b)) = (chunks[n - 1].last(), chunk.first()) {
                items.push((a, b));
            }
        }
    }
    // A chunk of one character between two ranges is both an end and a
    // start: the loop above adds it through the ranges.
    Tok::Set { negate, items }
}

// ---------------------------------------------------------------------------
// Play
// ---------------------------------------------------------------------------

/// `Frame`: what the cycle shows now, as a view reads it.
///
/// `sky` is the panorama to draw, `next_sky` the one fading in over it
/// (`""`: none) and `blend` how far (0..1). `preload` are panoramas to have
/// ready next. `exposure_sky` is the panorama an HD frame's exposure is
/// measured from (the first keyframe's, for the whole cycle). `hd_sky` is
/// the HD sky of this moment, `classic_tint` Classic's frame multiplier.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub sky: String,
    pub next_sky: String,
    pub blend: f64,
    pub preload: Vec<String>,
    pub exposure_sky: String,
    pub hd_sky: Option<HdSky>,
    pub stage: f64,
    pub clock: f64,
    pub label: String,
    pub classic_tint: Option<[f64; 3]>,
}

impl Frame {
    /// Whether a renderer would draw `self` and `other` alike (everything
    /// but the clock, the stage and the label).
    pub fn same_look(&self, other: &Frame) -> bool {
        self.sky == other.sky
            && self.next_sky == other.next_sky
            && self.blend == other.blend
            && self.preload == other.preload
            && self.exposure_sky == other.exposure_sky
            && self.hd_sky == other.hd_sky
            && self.classic_tint == other.classic_tint
    }
}

/// `_base_light(props)`: a light's authored colour and intensity.
fn base_light(props: &Map) -> ([f64; 3], f64) {
    let colour = display_colour(props.get("colour")).unwrap_or([255.0; 3]);
    let intensity = finite(props.get("intensity")).unwrap_or(1.0);
    (colour, intensity.max(0.0))
}

/// One light the cycle drives: `(thing, name, base colour, base intensity)`.
#[derive(Clone, Debug)]
struct DrivenLight {
    thing: Handle,
    colour: [f64; 3],
    intensity: f64,
}

/// A lamp that stands in for the sun ([`FOLLOWS_SUN`]): Classic has no other.
#[derive(Clone, Debug)]
struct SunLamp {
    thing: Handle,
    aim: [f64; 3],
    away: f64,
    /// Toward the sun it was last put for.
    at: Option<[f64; 3]>,
}

/// `SkyCycleRuntime`: the map's sky cycle in a Play session.
///
/// [`start`](Self::start) reads the cycle from the primary PlayerStart and
/// the lights it drives, [`update`](Self::update) advances it by each
/// unpaused tick's time. The lights it wrote go back as authored through
/// the session's write log at Stop (as Python's `stop`). `speed` and `held`
/// are for previewing (the `skycycle` console command).
#[derive(Debug)]
pub struct SkyCycleRuntime {
    cycle: Option<Cycle>,
    pub clock: f64,
    /// Cycle seconds per real second (preview only).
    pub speed: f64,
    /// Frozen where it is (preview only).
    pub held: bool,
    frame: Option<Frame>,
    look_version: u64,
    since: f64,
    lights: Vec<DrivenLight>,
    sun_lamps: Vec<SunLamp>,
    /// Per keyframe, per driven light: its entry in the keyframe's lights.
    matches: Vec<Vec<Option<usize>>>,
    /// Per driven light: the `(colour, intensity)` last written.
    written: Vec<Option<([f64; 3], f64)>>,
    /// The clock of the moment shown, and where between which keyframes the
    /// lights were last set: while it is the same they are right.
    shown: Option<u64>,
    lit: Option<(usize, usize, u64)>,
    skies: Vec<String>,
    hd_base: Map,
    /// The lights that follow a picture (`texture_light_runtime.follows`):
    /// the cycle tints those instead of writing their colour.
    pub tinting: Vec<Handle>,
    /// The tints not handed to the texture lights yet (`set_tint`).
    pub tints: Vec<(Handle, [f64; 3])>,
}

impl Default for SkyCycleRuntime {
    fn default() -> Self {
        SkyCycleRuntime {
            cycle: None,
            clock: 0.0,
            speed: 1.0,
            held: false,
            frame: None,
            look_version: 0,
            since: 0.0,
            lights: Vec::new(),
            sun_lamps: Vec::new(),
            matches: Vec::new(),
            written: Vec::new(),
            shown: None,
            lit: None,
            skies: Vec::new(),
            hd_base: Map::new(),
            tinting: Vec::new(),
            tints: Vec::new(),
        }
    }
}

/// Put `lamp` where `sun` (the way toward it) has it, once that is
/// [`LAMP_STEP`] from where it stands; not while it is out.
fn put_sun_lamp(lamp: &mut SunLamp, sun: [f64; 3], world: &mut World, writes: &mut WriteLog) {
    let near = |at: [f64; 3]| {
        let cos: f64 = (0..3).map(|i| at[i] * sun[i]).sum();
        cos > fio_math::det::cos(LAMP_STEP.to_radians())
    };
    if lamp.at.is_some_and(near) {
        return;
    }
    let Some(r) = world.things.row(lamp.thing) else {
        return;
    };
    let props = &world.things.props[r];
    if finite(props.get("intensity")).is_some_and(|i| i <= 0.0) {
        return;
    }
    lamp.at = Some(sun);
    let at = std::array::from_fn(|i| lamp.aim[i] + sun[i] * lamp.away);
    writes.set_thing_pos(world, lamp.thing, DVec3::from_array(at), true);
    // (`spot_yaw`: 0 shines along +X, 90 along -Z.)
    let yaw = fio_math::det::atan2(sun[2], -sun[0]).to_degrees();
    let pitch = -fio_math::det::asin(sun[1].clamp(-1.0, 1.0)).to_degrees();
    let keys = &["spot_yaw", "spot_pitch"];
    writes.write_keys(world, ObjectRef::Thing(lamp.thing), keys, true, |m| {
        m.insert("spot_yaw", Value::Float(yaw));
        m.insert("spot_pitch", Value::Float(pitch));
    });
}

impl SkyCycleRuntime {
    /// `active`.
    pub fn active(&self) -> bool {
        self.cycle.is_some()
    }

    pub fn cycle(&self) -> Option<&Cycle> {
        self.cycle.as_ref()
    }

    /// `frame`: the moment as a view reads it (`None` without a cycle).
    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    /// Moves whenever the frame's look (not its clock) changes: a renderer
    /// keyed on it re-reads the frame only then.
    pub fn look_version(&self) -> u64 {
        self.look_version
    }

    /// `start(...)`: Play started. Read the cycle (the primary start's,
    /// else the first other start's that has one) and the lights it
    /// drives, and show its first moment. `primary` is the primary
    /// PlayerStart's row (`session._primary_start()`). Returns whether the
    /// map has a cycle.
    pub fn start(
        &mut self,
        world: &mut World,
        writes: &mut WriteLog,
        primary: Option<usize>,
    ) -> bool {
        let version = self.look_version;
        let tinting = std::mem::take(&mut self.tinting);
        *self = SkyCycleRuntime {
            look_version: version,
            tinting,
            ..Default::default()
        };
        let t = &world.things;
        let empty = Map::new();
        let primary_props = primary.map_or(&empty, |r| &t.props[r]);
        let others: Vec<&Map> = (0..t.len())
            .filter(|&r| Some(r) != primary && &*t.kind[r] == "playerstart")
            .map(|r| &t.props[r])
            .collect();
        let ordered: Vec<&Map> = std::iter::once(primary_props)
            .chain(others.iter().copied())
            .collect();
        let Some(cycle) = ordered.iter().find_map(|p| parse(p.get(PROPERTY))) else {
            return false;
        };
        let sky_default = ordered
            .iter()
            .find_map(|p| match p.get("sky_image") {
                Some(Value::Str(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
                _ => None,
            })
            .unwrap_or_default();
        self.skies = keyframe_skies(&cycle, &sky_default);
        self.hd_base = hd_sky::resolve_properties(Some(primary_props), &others);
        // The lights and light volumes, in the World's order.
        let mut lights = Vec::new();
        let mut names = Vec::new();
        for r in 0..t.len() {
            if !matches!(&*t.kind[r], "light" | "lightvolume") {
                continue;
            }
            let follows = t.props[r].get(FOLLOWS_SUN).is_some_and(Value::truthy);
            let aim = follows.then(|| {
                let aim = t.props[r].get(SUN_AIM).and_then(hd_sky::first_three);
                aim.unwrap_or_default()
            });
            if let Some(aim) = aim.filter(|a| a.iter().all(|v| v.is_finite())) {
                self.sun_lamps.push(SunLamp {
                    thing: t.handle(r),
                    aim,
                    away: (t.pos[r] - DVec3::from_array(aim)).length(),
                    at: None,
                });
            }
            let (colour, intensity) = base_light(&t.props[r]);
            names.push(str_or_empty(t.props[r].get("name")));
            lights.push(DrivenLight {
                thing: t.handle(r),
                colour,
                intensity,
            });
        }
        let all = matches(&cycle, &names);
        // Only the lights some keyframe names are the cycle's to drive.
        let keep: Vec<usize> = (0..lights.len())
            .filter(|&i| all.iter().any(|row| row[i].is_some()))
            .collect();
        self.lights = keep.iter().map(|&i| lights[i].clone()).collect();
        self.matches = all
            .iter()
            .map(|row| keep.iter().map(|&i| row[i]).collect())
            .collect();
        self.written = vec![None; self.lights.len()];
        self.cycle = Some(cycle);
        self.refresh(world, writes);
        true
    }

    /// `stop()`: the cycle ends. The lights it wrote are the write log's to
    /// put back (internal writes: every Stop policy restores them).
    pub fn stop(&mut self) {
        let version = self.look_version + u64::from(self.frame.is_some());
        *self = SkyCycleRuntime {
            look_version: version,
            ..Default::default()
        };
    }

    /// `update(delta)`: one unpaused Play tick of `delta` real seconds.
    pub fn update(&mut self, world: &mut World, writes: &mut WriteLog, delta: f64) {
        if self.cycle.is_none() {
            return;
        }
        if !self.held {
            self.clock += delta.max(0.0) * self.speed;
        }
        self.since += delta.max(0.0);
        if self.since >= UPDATE_INTERVAL {
            if self.shown == Some(self.clock.to_bits()) {
                self.since = 0.0; // it stands still
            } else {
                self.refresh(world, writes);
            }
        }
    }

    /// `seek(clock)`.
    pub fn seek(&mut self, world: &mut World, writes: &mut WriteLog, clock: f64) {
        if self.cycle.is_none() {
            return;
        }
        self.clock = clock.max(0.0);
        self.refresh(world, writes);
    }

    /// `seek_stage(stage)`.
    pub fn seek_stage(&mut self, world: &mut World, writes: &mut WriteLog, stage: f64) {
        let Some(cycle) = self.cycle.as_ref() else {
            return;
        };
        let clock = clock_at_stage(cycle, stage);
        self.seek(world, writes, clock);
    }

    /// `refresh()`: work out the moment at the clock, write the lights that
    /// changed and publish a new frame.
    pub fn refresh(&mut self, world: &mut World, writes: &mut WriteLog) {
        self.since = 0.0;
        let Some(cycle) = self.cycle.as_ref() else {
            return;
        };
        let (a, b, t) = position(cycle, self.clock);
        self.shown = Some(self.clock.to_bits());
        let lit = Some((a, b, t.to_bits()));
        let lights = if std::mem::replace(&mut self.lit, lit) == lit {
            0
        } else {
            self.lights.len()
        };
        fio_prof::tally::rows(lights);
        for (index, light) in self.lights[..lights].iter().enumerate() {
            let first = self.matches[a][index].map(|i| &cycle.keyframes[a].lights[i]);
            let second = self.matches[b][index].map(|i| &cycle.keyframes[b].lights[i]);
            let (colour, intensity) = light_at(light.colour, light.intensity, first, second, t);
            let value = (colour.map(|c| py_round(c, 2)), py_round(intensity, 4));
            if self.written[index] == Some(value) {
                continue;
            }
            self.written[index] = Some(value);
            let tinted = self.tinting.contains(&light.thing);
            if tinted {
                self.tints.push((light.thing, value.0));
            }
            let keys: &[&str] = if tinted {
                &["intensity"]
            } else {
                &["colour", "intensity"]
            };
            writes.write_keys(world, ObjectRef::Thing(light.thing), keys, true, |m| {
                if !tinted {
                    m.insert(
                        "colour",
                        Value::Array(value.0.iter().map(|&c| Value::Float(c)).collect()),
                    );
                }
                m.insert("intensity", Value::Float(value.1));
            });
        }
        let (sky_a, sky_b) = (&self.skies[a], &self.skies[b]);
        let stepped = (t / BLEND_STEP).round_ties_even() * BLEND_STEP;
        let (next_sky, blend) = if sky_a == sky_b {
            (String::new(), 0.0)
        } else if stepped <= 0.0 {
            (sky_b.clone(), 0.0)
        } else {
            (sky_b.clone(), stepped)
        };
        let count = cycle.keyframes.len();
        let after = if cycle.looping || b + 1 < count {
            (b + 1) % count
        } else {
            b
        };
        let mut preload: Vec<String> = Vec::new();
        for p in [sky_b, &self.skies[after]] {
            if !p.is_empty() && p != sky_a && !preload.contains(p) {
                preload.push(p.clone());
            }
        }
        let mut hd = self.hd_base.clone();
        let fine = sun_steps(cycle, a, b, t, &self.hd_base);
        for (k, v) in blend_hd(cycle, a, b, fine, &self.hd_base).iter() {
            hd.insert(k.clone(), v.clone());
        }
        let hd_sky = hd_sky::sky_settings(&hd, sky_a);
        let sun = toward(hd_sky.sun_azimuth, hd_sky.sun_elevation);
        for lamp in &mut self.sun_lamps {
            put_sun_lamp(lamp, sun, world, writes);
        }
        let name = |i: usize| {
            let n = &cycle.keyframes[i].name;
            if n.is_empty() {
                (i + 1).to_string()
            } else {
                n.clone()
            }
        };
        let label = if a == b || t <= 0.0 {
            name(a)
        } else {
            format!("{} -> {} {}%", name(a), name(b), (t * 100.0).trunc() as i64)
        };
        let frame = Frame {
            sky: sky_a.clone(),
            next_sky,
            blend,
            preload,
            exposure_sky: self.skies[0].clone(),
            hd_sky: Some(hd_sky),
            stage: stage_of(cycle, self.clock),
            clock: self.clock,
            label,
            classic_tint: blend_classic(cycle, a, b, stepped),
        };
        if self.frame.as_ref().is_none_or(|f| !f.same_look(&frame)) {
            self.look_version += 1;
        }
        self.frame = Some(frame);
    }

    // -- saving ---------------------------------------------------------------

    /// `snapshot()`: the clock and the lights' authored values
    /// (`engine.savegame`), as the save stores them.
    pub fn snapshot(&self, world: &World) -> Value {
        let mut out = Map::new();
        if self.cycle.is_none() {
            return Value::Object(out);
        }
        let mut bases = Map::new();
        for light in &self.lights {
            let Some(r) = world.things.row(light.thing) else {
                continue;
            };
            let id = str_or_empty(world.things.props[r].get("id"));
            if id.is_empty() {
                continue;
            }
            let mut entry = Map::new();
            entry.insert(
                "colour",
                Value::Array(light.colour.iter().map(|&c| Value::Float(c)).collect()),
            );
            entry.insert("intensity", Value::Float(light.intensity));
            bases.insert(id, Value::Object(entry));
        }
        out.insert("clock", Value::Float(self.clock));
        out.insert("speed", Value::Float(self.speed));
        out.insert("held", Value::Bool(self.held));
        out.insert("lights", Value::Object(bases));
        Value::Object(out)
    }

    /// `restore(saved)`: carry on from where [`snapshot`](Self::snapshot)
    /// was taken; the saved authored values replace the ones read at Play.
    pub fn restore(&mut self, world: &mut World, writes: &mut WriteLog, saved: Option<&Value>) {
        if self.cycle.is_none() {
            return;
        }
        self.written = vec![None; self.lights.len()];
        self.lit = None;
        self.sun_lamps.iter_mut().for_each(|l| l.at = None);
        let Some(saved) = saved.and_then(Value::as_object) else {
            self.refresh(world, writes);
            return;
        };
        if let Some(Value::Object(bases)) = saved.get("lights") {
            for light in self.lights.iter_mut() {
                let Some(r) = world.things.row(light.thing) else {
                    continue;
                };
                let id = str_or_empty(world.things.props[r].get("id"));
                let Some(entry) = bases.get(&id).and_then(Value::as_object) else {
                    continue;
                };
                light.colour = display_colour(entry.get("colour")).unwrap_or(light.colour);
                light.intensity = finite(entry.get("intensity"))
                    .unwrap_or(light.intensity)
                    .max(0.0);
            }
        }
        self.speed = finite(saved.get("speed")).unwrap_or(1.0).max(0.0);
        self.held = saved.get("held").is_some_and(Value::truthy);
        let clock = finite(saved.get("clock")).unwrap_or(0.0).max(0.0);
        self.seek(world, writes, clock);
    }

    /// `status()`: one line on where the cycle is.
    pub fn status(&self) -> String {
        let Some(cycle) = self.cycle.as_ref() else {
            return "This map has no sky cycle.".into();
        };
        let names: Vec<String> = cycle
            .keyframes
            .iter()
            .enumerate()
            .map(|(i, k)| {
                if k.name.is_empty() {
                    (i + 1).to_string()
                } else {
                    k.name.clone()
                }
            })
            .collect();
        format!(
            "Sky cycle: {} | clock {:.1} s of {:.1} s (stage {:.2}), speed x{}{}{} | keyframes: {}",
            self.frame.as_ref().map_or("", |f| f.label.as_str()),
            self.clock,
            duration(cycle),
            stage_of(cycle, self.clock),
            py_g(self.speed),
            if self.held { ", held" } else { "" },
            if cycle.looping { ", loops" } else { "" },
            names.join(", "),
        )
    }
}

/// Python's `"%g" % x`: six significant digits, trailing zeros dropped,
/// exponent form below 1e-4 and from 1e6.
pub fn py_g(x: f64) -> String {
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    if !x.is_finite() {
        return if x.is_nan() {
            "nan".into()
        } else if x > 0.0 {
            "inf".into()
        } else {
            "-inf".into()
        };
    }
    let e = format!("{:.5e}", x);
    let (mantissa, exp) = e.split_once('e').expect("exponent form");
    let exp: i32 = exp.parse().expect("exponent");
    let trim = |s: &str| {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if !(-4..6).contains(&exp) {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{}{:02}", trim(mantissa), sign, exp.abs())
    } else {
        let decimals = (5 - exp).max(0) as usize;
        trim(&format!("{:.*}", decimals, x))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = "assets/backgrounds/city_day_panorama.webp";
    const DUSK: &str = "assets/backgrounds/city_dusk_panorama.webp";

    fn value(extra: &str) -> Value {
        let text = format!(
            r#"{{"stage_seconds": 100, {extra} "keyframes": [
              {{"name": "Day", "sky_image": "{DAY}",
                "hd": {{"hd_exposure": 0.0, "hd_tint": [255, 255, 255], "hd_sky": "panorama"}},
                "lights": [{{"match": "Sun_*", "colour": [200, 220, 255], "intensity": 1.0}},
                           {{"match": "Lamp", "intensity": 0.5}}]}},
              {{"name": "Dusk", "sky_image": "{DUSK}",
                "hd": {{"hd_exposure": -1.0, "hd_tint": [255, 155, 55]}},
                "lights": [{{"match": "Sun_*", "colour": [255, 120, 80], "intensity": 0.5}}]}},
              {{"name": "Night",
                "hd": {{"hd_exposure": -2.0, "hd_sky": "none"}},
                "lights": [{{"match": "Sun_*", "intensity": 0.0}},
                           {{"match": "Lamp", "colour": [255, 200, 150], "intensity": 2.0}}]}}]}}"#
        );
        fio_json::parse(&text).unwrap()
    }

    fn cycle(extra: &str) -> Cycle {
        parse(Some(&value(extra))).unwrap()
    }

    #[test]
    fn parse_reads_a_value_or_its_json_text() {
        let text = Value::Str(fio_json::dumps_compact(&value("")));
        for v in [value(""), text] {
            let c = parse(Some(&v)).unwrap();
            let names: Vec<&str> = c.keyframes.iter().map(|k| k.name.as_str()).collect();
            assert_eq!(names, ["Day", "Dusk", "Night"]);
            assert_eq!(
                (c.stage_seconds, c.looping, c.ease),
                (100.0, false, Ease::Smooth)
            );
            assert_eq!(
                c.keyframes[0].lights[0],
                LightOverride {
                    pattern: "Sun_*".into(),
                    colour: Some([200.0, 220.0, 255.0]),
                    intensity: Some(1.0)
                }
            );
        }
        assert!(parse(Some(&value(r#""enabled": false,"#))).is_none());
    }

    #[test]
    fn the_clock_runs_from_keyframe_to_keyframe_then_holds() {
        let c = cycle("");
        assert_eq!(duration(&c), 200.0);
        assert_eq!(position(&c, 0.0), (0, 1, 0.0));
        assert_eq!(position(&c, 50.0), (0, 1, 0.5));
        assert_eq!(position(&c, 150.0), (1, 2, 0.5));
        assert_eq!(position(&c, 10_000.0), (2, 2, 0.0));
        let linear = cycle(r#""ease": "linear","#);
        assert!(position(&c, 10.0).2 < 0.1 && (position(&linear, 10.0).2 - 0.1).abs() < 1e-12);
        let looping = cycle(r#""loop": true,"#);
        assert_eq!(duration(&looping), 300.0);
        let (a, b, _) = position(&looping, 250.0);
        assert_eq!((a, b), (2, 0));
        assert_eq!(position(&looping, 350.0).0, 0);
        for stage in [0.0, 0.25, 1.0, 1.5, 2.0] {
            assert!((stage_of(&c, clock_at_stage(&c, stage)) - stage).abs() < 1e-12);
        }
    }

    #[test]
    fn hd_numbers_and_colours_blend_and_choices_switch_half_way() {
        let c = cycle("");
        let half = blend_hd(&c, 0, 1, 0.5, &Map::new());
        assert_eq!(half.get("hd_exposure"), Some(&Value::Float(-0.5)));
        assert_eq!(
            half.get("hd_tint"),
            Some(&fio_json::parse("[255.0, 205.0, 155.0]").unwrap())
        );
        assert_eq!(
            blend_hd(&c, 0, 2, 0.4, &Map::new()).get("hd_sky"),
            Some(&Value::Str("panorama".into()))
        );
        assert_eq!(
            blend_hd(&c, 0, 2, 0.6, &Map::new()).get("hd_sky"),
            Some(&Value::Str("none".into()))
        );
    }

    #[test]
    fn lights_match_by_pattern_first_entry_wins_and_unmatched_are_authored() {
        let c = cycle("");
        let rows = matches(&c, &["Sun_1".into(), "Lamp".into(), "Other".into()]);
        assert_eq!(rows[0], [Some(0), Some(1), None]);
        assert_eq!(rows[1][1], None);
        let (colour, intensity) = light_at(
            [255.0; 3],
            2.0,
            Some(&c.keyframes[0].lights[0]),
            Some(&c.keyframes[1].lights[0]),
            0.5,
        );
        assert_eq!((colour, intensity), ([227.5, 170.0, 167.5], 1.5));
        let (colour, intensity) = light_at(
            [10.0, 20.0, 30.0],
            2.0,
            None,
            Some(&c.keyframes[2].lights[1]),
            0.5,
        );
        assert_eq!((colour, intensity), ([132.5, 110.0, 90.0], 3.0));
    }

    /// The place in a cycle as a stage and back, and when a stage begins.
    #[test]
    fn a_stage_has_its_time_and_a_time_its_stage() {
        let c = cycle(r#""ease": "linear","#);
        assert_eq!((transitions(&c), duration(&c)), (2, 200.0));
        for (clock, stage) in [
            (0.0, 0.0),
            (50.0, 0.5),
            (100.0, 1.0),
            (150.0, 1.5),
            (200.0, 2.0),
        ] {
            assert_eq!(stage_of(&c, clock), stage);
            assert_eq!(clock_at_stage(&c, stage), clock);
        }
        assert_eq!((stage_of(&c, 999.0), clock_at_stage(&c, 7.0)), (2.0, 200.0));
        let c = cycle(r#""loop": true, "ease": "linear","#);
        assert_eq!((transitions(&c), duration(&c)), (3, 300.0));
        assert_eq!((stage_of(&c, 450.0), clock_at_stage(&c, 4.5)), (4.5, 450.0));
        assert_eq!(position(&c, 250.0), (2, 0, 0.5));
        // The night has no sky of its own: the one before it stays.
        assert_eq!(keyframe_skies(&c, "map.webp"), [DAY, DUSK, DUSK]);
    }

    /// What the editor says of a cycle that is wrong, word for word.
    #[test]
    fn what_is_wrong_with_a_cycle_is_said() {
        assert!(problems(&value("")).is_empty());
        let said = |text: &str| problems_text(text);
        assert_eq!(
            said(
                r#"{"ease": "fast", "keyframes": [3, {"hd": {"exposure": 1, "hd_bloom": 2}},
                {"classic": {"tint": "red"}, "lights": [{"match": "A"}, {"match": "A", "intensity": 1}]}]}"#
            ),
            [
                "Keyframe 1 is not an object.",
                "Keyframe 2: \"exposure\" is not an hd_* property.",
                "Keyframe 3: \"classic\" is {\"tint\": [r, g, b], \"strength\": 0..1}.",
                "Keyframe 3: a light entry needs a \"match\" and a colour or an intensity.",
                "\"ease\" is \"smooth\" or \"linear\".",
            ]
        );
        assert_eq!(
            said(r#"{"keyframes": []}"#),
            ["\"keyframes\" must be a list of at least one keyframe."]
        );
        assert_eq!(
            said("[1, 2]"),
            ["The cycle is an object with a \"keyframes\" list."]
        );
        assert!(said("{")[0].starts_with("Not JSON: "));
        // And such a one does not run.
        for text in [
            "",
            "{not json",
            r#"{"keyframes": []}"#,
            r#"{"keyframes": [1, "x"]}"#,
        ] {
            assert!(parse(Some(&Value::Str(text.into()))).is_none(), "{text}");
        }
        assert!(parse(None).is_none());
    }

    #[test]
    fn a_pattern_names_lights() {
        for (pattern, yes, no) in [
            ("*", &["", "Sun_1"][..], &[][..]),
            ("Sun_*", &["Sun_1", "Sun_"], &["sun_1", "A Sun_1"]),
            ("Lamp?", &["Lamp1", "LampX"], &["Lamp", "Lamp12"]),
            ("Lamp[0-9]", &["Lamp1"], &["LampX"]),
            ("[!S]*", &["Lamp"], &["Sun_1", ""]),
            (
                "Rooms/Conf_*_0",
                &["Rooms/Conf_Fill_0"],
                &["Rooms/Conf_Fill_1"],
            ),
            ("a*b*c", &["aXbYc", "abc"], &["acb"]),
            // A bracket that never closes is itself.
            ("a[", &["a["], &["a"]),
        ] {
            let p = Pattern::new(pattern);
            assert!(yes.iter().all(|n| p.matches(n)), "{pattern} {yes:?}");
            assert!(!no.iter().any(|n| p.matches(n)), "{pattern} {no:?}");
        }
    }

    #[test]
    fn percent_g_formats_as_python() {
        for (x, s) in [
            (1.0, "1"),
            (50.0, "50"),
            (0.5, "0.5"),
            (10000.0, "10000"),
            (0.0001, "0.0001"),
            (1e-5, "1e-05"),
            (123456.0, "123456"),
            (1234567.0, "1.23457e+06"),
            (3.14159265, "3.14159"),
            (100.0, "100"),
        ] {
            assert_eq!(py_g(x), s);
        }
    }
}

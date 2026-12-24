//! What the Terrain Editor does to a terrain: `Terrain.set_biome`,
//! `set_appearance`, `apply_appearance_preset`, `set_grass`, `fit_to_box`
//! and the like, and `MainWindow.add_terrain`, as edits of the map's own
//! records (`terrain_data`, `additional_terrains`).
//!
//! The record is the terrain: the editor changes it, the World hands the
//! new one to whoever draws or walks on it, and undo puts the old one back.
//! What the editor offers (biomes, looks, palettes, a new terrain) is
//! `presets.json`, written from the Python editor's own tables by
//! `diff/python/emit_terrain_edit_fixtures.py`.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use fio_format::terrain_set::MAX_TERRAINS;
use fio_json::{Key, Map, Value};
use fio_world::World;

use super::look::{Appearance, Rgb, MAX_PALETTE};
use super::set::overlaps;
use super::{records, sculpt, Terrain, TerrainSet};

/// `MIN_PALETTE`.
pub const MIN_PALETTE: usize = 2;
/// `MAX_GRASS_DENSITY`, `GRASS_HEIGHT_LIMITS`.
pub const MAX_GRASS_DENSITY: f64 = 0.24;
pub const GRASS_HEIGHT_LIMITS: (f64, f64) = (0.1, 256.0);
/// `Terrain.MAX_BOUNDED_CHUNKS`.
pub const MAX_BOUNDED_CHUNKS: i64 = super::MAX_BOUNDED_CHUNKS;

/// A biome the editor offers.
pub struct BiomePreset {
    pub key: String,
    /// `BiomeConfig.to_dict()`.
    pub record: Map,
    /// `BIOME_LAYER_HEIGHTS`.
    pub layers: [f64; 3],
}

/// A look (`PRESETS`), applied to a plain appearance.
pub struct LookPreset {
    pub key: String,
    pub label: String,
    pub record: Map,
}

pub struct Presets {
    pub biomes: Vec<BiomePreset>,
    pub looks: Vec<LookPreset>,
    /// Key, label, colours.
    pub palettes: Vec<(String, String, Vec<Rgb>)>,
    terrain: Map,
}

fn rgb(v: &Value) -> Option<Rgb> {
    let a = v.as_array()?;
    Some([
        a.first()?.as_f64()?,
        a.get(1)?.as_f64()?,
        a.get(2)?.as_f64()?,
    ])
}

fn color_value(c: Rgb) -> Value {
    Value::Array(c.iter().map(|&v| Value::Float(v)).collect())
}

/// The editor's tables.
pub fn presets() -> &'static Presets {
    static TABLES: OnceLock<Presets> = OnceLock::new();
    TABLES.get_or_init(|| {
        let doc = fio_json::parse_bytes(include_bytes!("presets.json")).expect("presets.json");
        let rows = |key: &str| {
            let rows = doc.get(key).and_then(Value::as_array);
            rows.expect("a table of presets.json").clone()
        };
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        let map = |v: &Value| v.as_object().cloned().unwrap_or_default();
        let row = |v: &Value| v.as_array().cloned().unwrap_or_default();
        Presets {
            biomes: rows("biomes")
                .iter()
                .map(row)
                .map(|r| BiomePreset {
                    key: text(&r[0]),
                    record: map(&r[1]),
                    layers: rgb(&r[2]).unwrap_or_default(),
                })
                .collect(),
            looks: rows("looks")
                .iter()
                .map(row)
                .map(|r| LookPreset {
                    key: text(&r[0]),
                    label: text(&r[1]),
                    record: map(&r[2]),
                })
                .collect(),
            palettes: rows("palettes")
                .iter()
                .map(row)
                .map(|r| {
                    let colours = row(&r[2]).iter().filter_map(rgb).collect();
                    (text(&r[0]), text(&r[1]), colours)
                })
                .collect(),
            terrain: doc.get("terrain").map(map).unwrap_or_default(),
        }
    })
}

/// `Terrain(seed=42).to_dict()`: a new terrain's record, named `id`.
pub fn new_terrain(id: &str) -> Map {
    let mut rec = presets().terrain.clone();
    rec.insert("id", Value::Str(id.into()));
    rec
}

/// `to_dict`'s order of keys: what an edit adds takes its place among
/// them, whatever else a record holds stays after.
const ORDER: [&str; 46] = [
    "enabled",
    "solid",
    "seed",
    "biome",
    "chunk_size",
    "mesh_scale",
    "base_resolution",
    "offset_x",
    "offset_z",
    "offset_y",
    "min_chunk_x",
    "max_chunk_x",
    "min_chunk_z",
    "max_chunk_z",
    "use_textures",
    "flat_mode",
    "grass_enabled",
    "grass_density",
    "grass_height",
    "grass_color",
    "grass_color_custom",
    "grass_tip_color",
    "grass_height_range",
    "appearance",
    "custom_biome",
    "height_rect",
    "height_gain",
    "height_bias",
    "blend_width",
    "stacked",
    "id",
    "name",
    "lock",
    "sculpt_offsets",
    "sculpt_tiles",
    "sculpt_grid_resolution",
    "csg_subtractions",
    "texture_paint_resolution",
    "texture_paint",
    "texture_stamps",
    "paint_stamps",
    "texture_paint_base",
    "heightmap_blob",
    "heightmap_strength",
    "heightmap_blend",
    "paint_file",
];

/// Put `rec`'s keys in the order Python saves them.
pub fn settle(rec: &mut Map) {
    let rank = |k: &Key| ORDER.iter().position(|o| *o == k.as_str());
    let mut entries = std::mem::take(rec).into_entries();
    entries.sort_by_key(|(k, _)| rank(k).unwrap_or(ORDER.len()));
    *rec = Map::from_unique_entries(entries);
}

fn put(rec: &mut Map, key: &str, value: Value) {
    let new = !rec.contains_key(key);
    rec.insert(key, value);
    if new {
        settle(rec);
    }
}

// -- Reading a record --------------------------------------------------------

/// `terrain_set.display_name(terrain, index)`.
pub fn display_name(rec: &Map, index: usize) -> String {
    let name = rec.get("name").and_then(Value::as_str).unwrap_or("").trim();
    if !name.is_empty() {
        return name.to_string();
    }
    let label = format!("Terrain {}", index + 1);
    match biome(rec).get("name").and_then(Value::as_str) {
        Some(b) if !b.is_empty() => format!("{label} ({b})"),
        _ => label,
    }
}

/// `terrain_set.short_id(terrain)`.
pub fn short_id(rec: &Map) -> String {
    let id = rec.get("id").and_then(Value::as_str).unwrap_or("");
    id.chars().take(6).collect()
}

pub fn is_locked(rec: &Map) -> bool {
    rec.get("lock").is_some_and(Value::truthy)
}

/// The biome a record is generated from, every field there
/// (`BiomeConfig.to_dict()`).
pub fn biome(rec: &Map) -> Map {
    let shown = |name: &str| -> String {
        let s: String = name.chars().filter(|c| (' '..='~').contains(c)).collect();
        s.trim().to_string()
    };
    let table = &presets().biomes;
    let preset = |key: &str| table.iter().find(|b| b.key == key).map(|b| &b.record);
    let Some(custom) = rec.get("custom_biome").and_then(Value::as_object) else {
        let name = rec.get("biome").and_then(Value::as_str);
        return preset(name.unwrap_or("grassy_hills"))
            .or_else(|| preset("rocky_mountains"))
            .cloned()
            .unwrap_or_default();
    };
    // `BiomeConfig.from_dict`, over a plain biome.
    let parsed = super::Biome::from_dict(custom);
    let mut out = preset("grassy_hills").cloned().unwrap_or_default();
    out.insert(
        "name",
        Value::Str(shown(
            custom
                .get("name")
                .map_or("Custom", |n| n.as_str().unwrap_or("Custom")),
        )),
    );
    let mut number = |key: &str, v: f64| {
        // As it was written, where it is what was read (`200`, `200.0`).
        let held = custom.get(key).filter(|h| h.as_f64() == Some(v)).cloned();
        out.insert(key, held.unwrap_or(Value::Float(v)));
    };
    number("base_height", parsed.base_height);
    number("height_scale", parsed.height_scale);
    number("hills_scale", parsed.hills_scale);
    number("hills_intensity", parsed.hills_intensity);
    number("mountains_scale", parsed.mountains_scale);
    number("mountains_intensity", parsed.mountains_intensity);
    number("mountains_sharpness", parsed.mountains_sharpness);
    number("valleys_scale", parsed.valleys_scale);
    number("valleys_depth", parsed.valleys_depth);
    number("plateaus_scale", parsed.plateaus_scale);
    number("plateaus_intensity", parsed.plateaus_intensity);
    number("plateaus_flatness", parsed.plateaus_flatness);
    number(
        "tree_density",
        super::finite_number(custom.get("tree_density"), 0.0, -1e9, 1e9),
    );
    number(
        "terrain_height_scale",
        super::finite_number(custom.get("terrain_height_scale"), 0.003, -1e9, 1e9),
    );
    for (key, on) in [
        ("mountains_enabled", parsed.mountains_enabled),
        ("valleys_enabled", parsed.valleys_enabled),
        ("plateaus_enabled", parsed.plateaus_enabled),
        (
            "trees_enabled",
            super::flag(custom.get("trees_enabled"), false),
        ),
    ] {
        out.insert(key, Value::Bool(on));
    }
    let look = super::look::Look::from_dict(rec);
    out.insert(
        "color_gradient",
        Value::Array(
            look.gradient
                .iter()
                .map(|(h, c)| Value::Array(vec![Value::Float(*h), color_value(*c)]))
                .collect(),
        ),
    );
    let weights = custom.get("blend_weights").filter(|w| {
        let four = w.as_array().filter(|a| a.len() == 4);
        four.is_some_and(|a| a.iter().all(|v| v.as_f64().is_some_and(f64::is_finite)))
    });
    let plain = [1.0, 0.3, 0.0, 0.0].map(Value::Float).to_vec();
    out.insert(
        "blend_weights",
        weights.cloned().unwrap_or(Value::Array(plain)),
    );
    out
}

/// `biome_key_for_name` of a record's biome, when it is one of the
/// editor's.
pub fn biome_key(rec: &Map) -> Option<&'static str> {
    let name = biome(rec);
    let name = name.get("name").and_then(Value::as_str)?;
    let key = name.to_lowercase().replace(' ', "_");
    let found = presets().biomes.iter().find(|b| b.key == key)?;
    Some(&found.key)
}

/// Terrace modes and colour modes: key, label (`TERRACE_MODE_LABELS`,
/// `COLOR_MODE_LABELS`).
pub const TERRACE_MODES: [(&str, &str); 4] = [
    ("none", "Off"),
    ("smooth", "Smooth Terraces"),
    ("sharp", "Sharp Terraces"),
    ("blocks", "Blocks"),
];
pub const COLOR_MODES: [(&str, &str); 3] = [
    ("natural", "Natural (biome / textures)"),
    ("palette", "Palette by Height"),
    ("bands", "Strata Bands"),
];

/// `TerrainAppearance.from_dict(rec['appearance']).to_dict()`, with what
/// `Terrain.from_dict` adds: every option, in range.
pub fn appearance(rec: &Map) -> Map {
    let saved = rec.get("appearance");
    let mut look = presets().looks[0].record.clone();
    let shape = super::Shape::from_appearance(saved);
    let a = Appearance::from_dict(saved);
    let held = saved.and_then(Value::as_object);
    let text = |key: &str| {
        held.and_then(|m| m.get(key))
            .map(|v| v.as_str().unwrap_or(""))
    };
    if let Some(p) = held.and_then(|m| m.get("preset")) {
        let p = p.as_str().unwrap_or("custom");
        look.insert("preset", p.into());
    }
    let known = |table: &[(&str, &str)], v: &str| table.iter().any(|t| t.0 == v);
    if let Some(m) = text("terrace_mode").filter(|m| known(&TERRACE_MODES, m)) {
        look.insert("terrace_mode", m.into());
    }
    if let Some(m) = text("color_mode").filter(|m| known(&COLOR_MODES, m)) {
        look.insert("color_mode", m.into());
    }
    let custom = held
        .and_then(|m| m.get("custom_palette"))
        .and_then(Value::as_array)
        .map(|c| {
            c.iter()
                .take(MAX_PALETTE)
                .filter_map(super::look::color)
                .collect::<Vec<Rgb>>()
        })
        .filter(|c| c.len() >= MIN_PALETTE);
    let palette = match text("palette") {
        None => "meadow",
        Some("custom") if custom.is_some() => "custom",
        Some(p) if presets().palettes.iter().any(|q| q.0 == p) => p,
        Some(_) => "meadow",
    };
    look.insert("palette", palette.into());
    if let Some(c) = custom {
        look.insert(
            "custom_palette",
            Value::Array(c.into_iter().map(color_value).collect()),
        );
    }
    if let Some(l) = a.layer_heights {
        look.insert("layer_heights", color_value(l));
    }
    for (key, v) in [
        ("terrace_step", shape.step),
        ("terrace_ramp", shape.ramp),
        ("block_size", shape.block_size),
        ("band_height", a.band_height),
        ("layer_blend", a.layer_blend),
        ("slope_rock", a.slope_rock),
        ("contour_lines", a.contour_lines),
        ("contour_width", a.contour_width),
        ("grid_lines", a.grid_lines),
        ("grid_size", a.grid_size),
        ("cell_variation", a.cell_variation),
        ("wall_amount", a.wall_amount),
        ("wall_stripes", a.wall_stripes),
        ("speckle_amount", a.speckle_amount),
        ("patch_amount", a.patch_amount),
    ] {
        look.insert(key, Value::Float(v));
    }
    for (key, v) in [
        ("skirt", a.skirt),
        ("strata", a.strata),
        ("smooth_shading", a.smooth_shading),
        ("fixed_lighting", a.fixed_lighting),
    ] {
        look.insert(key, Value::Bool(v));
    }
    // Rust-only: written where it is on, so other records are Python's.
    if a.strata_blocks {
        look.insert("strata_blocks", Value::Bool(true));
    }
    for (key, v) in [
        ("strata_layers", a.strata_layers),
        ("light_steps", a.light_steps),
        ("dither_levels", a.dither_levels),
    ] {
        look.insert(key, Value::Int(v));
    }
    for (key, v) in [
        ("wall_color", a.wall_color),
        ("speckle_color", a.speckle_color),
        ("patch_color", a.patch_color),
    ] {
        look.insert(key, color_value(v));
    }
    look
}

/// `palette_colors(appearance)`: the colours a record's palette stands for.
pub fn palette_colors(look: &Map) -> Vec<Rgb> {
    let key = look.get("palette").and_then(Value::as_str).unwrap_or("");
    if key == "custom" {
        let custom = look.get("custom_palette").and_then(Value::as_array);
        if let Some(c) = custom {
            return c.iter().filter_map(rgb).collect();
        }
    }
    let table = &presets().palettes;
    let found = table.iter().find(|p| p.0 == key);
    found
        .or_else(|| table.iter().find(|p| p.0 == "meadow"))
        .map(|p| p.2.clone())
        .unwrap_or_default()
}

// -- Changing a record -------------------------------------------------------

/// The key's own texture layers: a preset or a changed option keeps them,
/// and a change of them leaves the preset chosen (`EDGE_OPTIONS` too).
const NOT_THE_LOOK: [&str; 6] = [
    "layer_heights",
    "layer_blend",
    "slope_rock",
    "strata",
    "strata_blocks",
    "strata_layers",
];

/// `Terrain.set_appearance(**options)`.
pub fn set_appearance(rec: &mut Map, options: Vec<(&str, Value)>) {
    let mut look = appearance(rec);
    let has = |k: &str| options.iter().any(|o| o.0 == k);
    let custom = options
        .iter()
        .any(|o| o.0 == "palette" && o.1.as_str() == Some("custom"));
    if custom && !has("custom_palette") && !look.get("custom_palette").is_some_and(Value::truthy) {
        // Start a custom palette from the colours on screen.
        let colours = palette_colors(&look).into_iter().map(color_value).collect();
        look.insert("custom_palette", Value::Array(colours));
    }
    if !has("preset") && options.iter().any(|o| !NOT_THE_LOOK.contains(&o.0)) {
        look.insert("preset", "custom".into());
    }
    for (key, v) in options {
        look.insert(key, v);
    }
    put(rec, "appearance", Value::Object(look));
    let clean = appearance(rec);
    rec.insert("appearance", Value::Object(clean));
}

/// `Terrain.apply_appearance_preset(name)`.
pub fn apply_look(rec: &mut Map, key: &str) {
    let Some(preset) = presets().looks.iter().find(|l| l.key == key) else {
        return;
    };
    let was = appearance(rec);
    let mut look = preset.record.clone();
    for keep in NOT_THE_LOOK.iter().chain(&["fixed_lighting"]) {
        if let Some(v) = was.get(keep) {
            look.insert(*keep, v.clone());
        }
    }
    put(rec, "appearance", Value::Object(look));
}

/// `Terrain.set_palette_color(index, color)`.
pub fn set_palette_color(rec: &mut Map, index: usize, c: Rgb) {
    let mut colours = palette_colors(&appearance(rec));
    if let Some(slot) = colours.get_mut(index) {
        *slot = c.map(|v| v.clamp(0.0, 1.0));
        set_custom_palette(rec, colours);
    }
}

/// `Terrain.resize_palette(count)`.
pub fn resize_palette(rec: &mut Map, count: usize) {
    let mut colours = palette_colors(&appearance(rec));
    let count = count.clamp(MIN_PALETTE, MAX_PALETTE);
    while colours.len() < count {
        colours.push(colours[colours.len() % (colours.len() - 1).max(1)]);
    }
    colours.truncate(count);
    set_custom_palette(rec, colours);
}

fn set_custom_palette(rec: &mut Map, colours: Vec<Rgb>) {
    let colours = colours.into_iter().map(color_value).collect();
    set_appearance(
        rec,
        vec![
            ("palette", "custom".into()),
            ("custom_palette", Value::Array(colours)),
        ],
    );
}

/// The colour a biome's grass takes: its gradient's first.
fn ground_color(rec: &Map) -> Value {
    let b = biome(rec);
    let first = b.get("color_gradient").and_then(Value::as_array);
    let first = first.and_then(|g| g.first()?.as_array()?.get(1).cloned());
    first.unwrap_or(Value::Array(vec![Value::Float(0.0); 3]))
}

fn custom_grass(rec: &Map) -> bool {
    super::look::Look::from_dict(rec).grass.color_custom
}

/// `Terrain.set_biome(name)`.
pub fn set_biome(rec: &mut Map, key: &str) {
    let Some(preset) = presets().biomes.iter().find(|b| b.key == key) else {
        return;
    };
    let custom = custom_grass(rec);
    if let Some(name) = preset.record.get("name") {
        put(rec, "biome", name.clone());
    }
    put(rec, "custom_biome", Value::Object(preset.record.clone()));
    if !custom {
        let c = ground_color(rec);
        put(rec, "grass_color", c);
        put(rec, "grass_color_custom", Value::Bool(false));
    }
    let mut look = appearance(rec);
    look.insert("layer_heights", Value::Null);
    put(rec, "appearance", Value::Object(look));
}

/// One of the biome's own numbers or switches (`terrain.biome.<key> = v`).
pub fn set_biome_value(rec: &mut Map, key: &str, v: Value) {
    let mut b = biome(rec);
    b.insert(key, v);
    if let Some(name) = b.get("name") {
        let name = name.clone();
        put(rec, "biome", name);
    }
    put(rec, "custom_biome", Value::Object(b));
}

/// What `Terrain.set_grass` is asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum GrassEdit {
    Enabled(bool),
    Density(f64),
    Height(f64),
    /// `None`: the ground's.
    Color(Option<Rgb>),
    /// `None`: automatic.
    Tip(Option<Rgb>),
    /// `None`: the texture layers'.
    Range(Option<[f64; 2]>),
}

/// `Terrain.set_grass(...)`.
pub fn set_grass(rec: &mut Map, edit: GrassEdit) {
    let unit = |c: Rgb| color_value(c.map(|v| v.clamp(0.0, 1.0)));
    match edit {
        GrassEdit::Enabled(on) => put(rec, "grass_enabled", Value::Bool(on)),
        GrassEdit::Density(d) => put(
            rec,
            "grass_density",
            Value::Float(d.clamp(0.0, MAX_GRASS_DENSITY)),
        ),
        GrassEdit::Height(h) => {
            let h = h.clamp(GRASS_HEIGHT_LIMITS.0, GRASS_HEIGHT_LIMITS.1);
            put(rec, "grass_height", Value::Float(h));
        }
        GrassEdit::Color(c) => {
            let colour = c.map_or_else(|| ground_color(rec), unit);
            put(rec, "grass_color", colour);
            put(rec, "grass_color_custom", Value::Bool(c.is_some()));
        }
        GrassEdit::Tip(c) => put(rec, "grass_tip_color", c.map_or(Value::Null, unit)),
        GrassEdit::Range(r) => {
            let r = r.map(|[a, b]| {
                let (a, b) = (a.clamp(0.0, 1.0), b.clamp(0.0, 1.0));
                Value::Array(vec![Value::Float(a.min(b)), Value::Float(a.max(b))])
            });
            put(rec, "grass_height_range", r.unwrap_or(Value::Null));
        }
    }
}

/// `Terrain.set_mesh_scale(factor)`.
pub fn set_mesh_scale(rec: &mut Map, factor: f64) {
    let factor = factor.max(0.01);
    put(rec, "mesh_scale", Value::Float(factor));
    let chunk = super::DEFAULT_CHUNK_SIZE * factor;
    put(rec, "chunk_size", Value::Float(chunk));
}

/// `Terrain.set_bounds(min_x, max_x, min_z, max_z)`.
pub fn set_bounds(rec: &mut Map, b: [i64; 4]) {
    for (key, v) in ["min_chunk_x", "max_chunk_x", "min_chunk_z", "max_chunk_z"]
        .into_iter()
        .zip(b)
    {
        put(rec, key, Value::Int(v));
    }
}

/// Any other key; `None` takes it away.
pub fn set_value(rec: &mut Map, key: &str, v: Option<Value>) {
    match v {
        Some(v) => put(rec, key, v),
        None => {
            rec.remove(key);
        }
    }
}

/// `MainWindow.rename_terrain`: trimmed, 128 characters at most; empty
/// takes the name away.
pub fn rename(rec: &mut Map, name: &str) {
    let name: String = name.trim().chars().take(128).collect();
    set_value(rec, "name", (!name.is_empty()).then_some(Value::Str(name)));
}

/// `MainWindow.set_terrain_locked`.
pub fn set_locked(rec: &mut Map, on: bool) {
    set_value(rec, "lock", on.then_some(Value::Bool(true)));
}

/// `Terrain.clear_sculpt()`.
pub fn clear_sculpt(rec: &mut Map) {
    for key in ["sculpt_offsets", "sculpt_tiles", "sculpt_grid_resolution"] {
        rec.remove(key);
    }
}

/// `Terrain.clear_texture_paint()`.
pub fn clear_paint(rec: &mut Map) {
    for key in [
        "texture_paint_resolution",
        "texture_paint",
        "texture_stamps",
        "paint_stamps",
        "texture_paint_base",
    ] {
        rec.remove(key);
    }
}

// -- The map's terrains --------------------------------------------------------

/// The level values that hold `list` (`set_level_terrains`), for the
/// editor's undoable write.
pub fn level_values(list: Vec<Map>) -> Vec<(String, Option<Value>)> {
    let mut list = list.into_iter().map(Value::Object);
    let first = list.next();
    let rest: Vec<Value> = list.collect();
    vec![
        ("terrain_data".into(), first),
        (
            "additional_terrains".into(),
            (!rest.is_empty()).then_some(Value::Array(rest)),
        ),
    ]
}

/// [`level_values`] of the map with terrain `index` replaced: only the
/// value it is in.
pub fn replaced(world: &World, index: usize, rec: Map) -> Vec<(String, Option<Value>)> {
    if index == 0 {
        return vec![("terrain_data".into(), Some(Value::Object(rec)))];
    }
    let mut rest: Vec<Value> = records(world)[1..]
        .iter()
        .map(|m| Value::Object((*m).clone()))
        .collect();
    if let Some(slot) = rest.get_mut(index - 1) {
        *slot = Value::Object(rec);
    }
    vec![("additional_terrains".into(), Some(Value::Array(rest)))]
}

/// A side of a terrain (`'-x'`, `'+x'`, `'-z'`, `'+z'`) and what Add
/// Terrain Beside calls it.
pub const SIDES: [(&str, [f64; 2]); 4] = [
    ("-x", [-1.0, 0.0]),
    ("+x", [1.0, 0.0]),
    ("-z", [0.0, -1.0]),
    ("+z", [0.0, 1.0]),
];

/// `MainWindow.add_terrain(beside=..., side=...)`'s record: a terrain like
/// `rec` against its side `side` ([`SIDES`]), without what was done to
/// `rec`'s own ground.
pub fn beside(rec: &Map, side: usize, id: &str) -> Option<Map> {
    let t = Terrain::from_dict(rec)?;
    let r = t.rect();
    let mut out = rec.clone();
    clear_paint(&mut out);
    for key in [
        "name",
        "sculpt_tiles",
        "sculpt_offsets",
        "csg_subtractions",
        "heightmap_blob",
        "heightmap_strength",
        "heightmap_blend",
        "height_rect",
        "lock",
        "paint_file",
    ] {
        out.remove(key);
    }
    put(&mut out, "id", Value::Str(id.into()));
    let [dx, dz] = SIDES.get(side)?.1;
    let x = t.offset_x + dx * (r[1] - r[0]);
    let z = t.offset_z + dz * (r[3] - r[2]);
    put(&mut out, "offset_x", Value::Float(x));
    put(&mut out, "offset_z", Value::Float(z));
    Some(out)
}

/// A terrain on top of `rec`'s (Rust-only): over its high-X half, its lowest
/// ground above the highest under it, cliffs of strata round it.
pub fn on_top(rec: &Map, id: &str) -> Option<Map> {
    let mut out = beside(rec, 0, id)?;
    let t = Terrain::from_dict(rec)?;
    let half = ((t.max_chunk_x - t.min_chunk_x + 1) / 2).max(1);
    for key in ["offset_x", "offset_z"] {
        out.remove(key);
        if let Some(v) = rec.get(key) {
            put(&mut out, key, v.clone());
        }
    }
    set_bounds(
        &mut out,
        [
            t.max_chunk_x - half + 1,
            t.max_chunk_x,
            t.min_chunk_z,
            t.max_chunk_z,
        ],
    );
    // Hills of its own.
    put(
        &mut out,
        "seed",
        Value::Int((t.seed as i64 + 1) % 1_000_000),
    );
    set_stacked(&mut out, true);
    let over = Terrain::from_dict(&out)?;
    let raise = t.own_range()[1] - over.own_range()[0];
    // `offset_y` is in the terrain's own units, which Scale and the height
    // gain then multiply: the same number of world units, in those.
    let k = over.mesh_scale * over.height_gain;
    let k = if k.is_finite() && k.abs() > 1e-9 {
        k
    } else {
        1.0
    };
    put(
        &mut out,
        "offset_y",
        Value::Float(((t.offset_y * k + raise + 32.0) / k).round()),
    );
    Some(out)
}

/// Whether a record's terrain lies on top of others.
pub fn is_stacked(rec: &Map) -> bool {
    rec.get("stacked").is_some_and(Value::truthy)
}

/// Lay it on top of others, its walls drawn, or no more. The key is there
/// while it is on: another record is Python's.
pub fn set_stacked(rec: &mut Map, on: bool) {
    set_value(rec, "stacked", on.then_some(Value::Bool(true)));
    if on {
        let blocks = appearance(rec).get("terrace_mode").and_then(Value::as_str) == Some("blocks");
        let key = if blocks { "strata_blocks" } else { "strata" };
        set_appearance(rec, vec![(key, Value::Bool(true))]);
    }
}

/// `Terrain.subtract_aabb(lo, hi)`: the ground inside the box goes down to
/// its floor. Whether it reaches this terrain (and is not there already).
pub fn subtract_aabb(rec: &mut Map, lo: [f64; 3], hi: [f64; 3]) -> bool {
    let Some(t) = Terrain::from_dict(rec) else {
        return false;
    };
    let [x0, x1, z0, z1] = t.rect();
    if (0..3).any(|k| hi[k] - lo[k] <= 1e-6)
        || hi[0] <= x0
        || lo[0] >= x1
        || hi[2] <= z0
        || lo[2] >= z1
    {
        return false;
    }
    let cut = Value::Array([lo, hi].concat().into_iter().map(Value::Float).collect());
    let mut cuts = match rec.get("csg_subtractions") {
        Some(Value::Array(a)) => a.clone(),
        _ => Default::default(),
    };
    if cuts.contains(&cut) {
        return false;
    }
    cuts.push(cut);
    put(rec, "csg_subtractions", Value::Array(cuts));
    true
}

/// `Terrain.fit_to_box(lo, hi)`: whole chunks over the box's footprint,
/// the lowest ground on its floor. The size it came to.
pub fn fit_to_box(rec: &mut Map, lo: [f64; 3], hi: [f64; 3]) -> Option<[f64; 2]> {
    let cs = Terrain::from_dict(rec)?.chunk_size;
    let n = |a: f64, b: f64| ((b - a) / cs).round_ties_even().max(1.0);
    let (nx, nz) = (n(lo[0], hi[0]), n(lo[2], hi[2]));
    let x = (lo[0] + hi[0]) * 0.5 - nx * cs * 0.5;
    let z = (lo[2] + hi[2]) * 0.5 - nz * cs * 0.5;
    put(rec, "offset_x", Value::Float(x));
    put(rec, "offset_z", Value::Float(z));
    put(rec, "offset_y", Value::Float(0.0));
    set_bounds(rec, [0, nx as i64 - 1, 0, nz as i64 - 1]);
    let low = Terrain::from_dict(rec)?.own_range()[0];
    put(rec, "offset_y", Value::Float(lo[1] - low));
    Some([nx * cs, nz * cs])
}

/// `terrain_set.snap_offset(moving, others)`: what puts `moving`'s edge on
/// the nearest edge of another within an eighth of a chunk, on each axis.
pub fn snap_offset(moving: &Terrain, others: &[Terrain]) -> [f64; 2] {
    let reach = moving.chunk_size / 8.0;
    let m = moving.rect();
    let mut best: [Option<f64>; 2] = [None, None];
    for o in others.iter().map(Terrain::rect) {
        for (axis, best) in best.iter_mut().enumerate() {
            let (m0, m1) = (m[2 * axis], m[2 * axis + 1]);
            let (o0, o1) = (o[2 * axis], o[2 * axis + 1]);
            for gap in [o0 - m1, o1 - m0, o0 - m0, o1 - m1] {
                if gap.abs() <= reach && best.is_none_or(|b| gap.abs() < b.abs()) {
                    *best = Some(gap);
                }
            }
        }
    }
    best.map(|b| b.unwrap_or(0.0))
}

/// The map's records with `rec` after them, or the editor's refusal
/// (`MainWindow.add_terrain`).
pub fn added(world: &World, rec: Map) -> Result<Vec<Map>, String> {
    let held = records(world);
    if held.len() >= MAX_TERRAINS {
        return Err(format!("A map has at most {MAX_TERRAINS} terrains"));
    }
    let own = Terrain::from_dict(&rec).ok_or("Could not make a terrain")?;
    let clash = TerrainSet::shared(world).is_some_and(|set| {
        let r = own.rect();
        set.terrains
            .iter()
            .any(|o| !o.stacked && overlaps(r, o.authored_rect()))
    });
    if clash && !own.stacked {
        return Err("Terrains may not overlap, unless one is on top of the other".into());
    }
    let mut out: Vec<Map> = held.into_iter().cloned().collect();
    out.push(rec);
    Ok(out)
}

// -- Resizing (the 2D views' handles) ------------------------------------------

/// `Terrain.resize_chunks(left, right, front, back)`: whole chunks grown
/// (or, below 0, shrunk) on the -X, +X, -Z and +Z sides, one a side at
/// least. The ground stays where it is; what grows goes on flat from the
/// edge, its sculpt too. Whether the bounds changed.
pub fn resize_chunks(rec: &mut Map, by: [i64; 4]) -> bool {
    let Some(t) = Terrain::from_dict(rec) else {
        return false;
    };
    let was = [t.min_chunk_x, t.max_chunk_x, t.min_chunk_z, t.max_chunk_z];
    let mut b = [
        was[0] - by[0],
        was[1] + by[1],
        was[2] - by[2],
        was[3] + by[3],
    ];
    // The side that moved gives way.
    for (lo, moved) in [(0, by[0]), (2, by[2])] {
        if b[lo + 1] < b[lo] {
            if moved != 0 {
                b[lo] = b[lo + 1];
            } else {
                b[lo + 1] = b[lo];
            }
        }
    }
    let span = (b[1] - b[0] + 1).saturating_mul(b[3] - b[2] + 1);
    if b == was || span > MAX_BOUNDED_CHUNKS {
        return false;
    }
    let old = t.rect();
    let own = t.height_rect.unwrap_or(old);
    set_bounds(rec, b);
    let cs = t.chunk_size;
    let new = [
        b[0] as f64 * cs + t.offset_x,
        (b[1] + 1) as f64 * cs + t.offset_x,
        b[2] as f64 * cs + t.offset_z,
        (b[3] + 1) as f64 * cs + t.offset_z,
    ];
    // The part of the surface left inside, or its point nearest.
    let keep = |k: usize| {
        let lo = own[k].max(new[k]).min(own[k + 1]);
        [lo, own[k + 1].min(new[k + 1]).max(lo)]
    };
    let kept = [keep(0), keep(2)].concat();
    put(
        rec,
        "height_rect",
        Value::Array(kept.into_iter().map(Value::Float).collect()),
    );
    resize_sculpt(rec, &t, old, new);
    true
}

/// `_resize_sculpt`. The grown cells of a side all read the edge beside
/// them, so an edge is sampled once, not once a cell.
fn resize_sculpt(rec: &mut Map, t: &Terrain, old: [f64; 4], new: [f64; 4]) {
    if t.sculpt_cells().is_empty() {
        return;
    }
    let res = t.sculpt_grid_resolution;
    let mut touched = BTreeSet::new();
    let mut tile = |k: (i64, i64)| touched.insert((k.0 >> sculpt::SHIFT, k.1 >> sculpt::SHIFT));
    // A cell reaches one cell's width into the ground beside it.
    let inside =
        |v: i64, lo: f64, hi: f64| lo - res < v as f64 * res && (v as f64 * res) < hi + res;
    let mut cells = sculpt::Cells::clone(t.sculpt_cells());
    cells.retain(|k, _| {
        let stays = inside(k.0, new[0], new[1]) && inside(k.1, new[2], new[3]);
        if !stays {
            tile(*k);
        }
        stays
    });
    if !cells.is_empty() {
        let left = t.with_cells(cells.clone());
        let range = |k: usize| (new[k] / res).floor() as i64..=(new[k + 1] / res).ceil() as i64;
        // Along an axis: the grid lines beyond the old low edge, over the
        // old ground, and beyond its high edge.
        let split = |k: usize| {
            let mut out: [Vec<i64>; 3] = Default::default();
            for v in range(k) {
                let w = v as f64 * res;
                out[if w <= old[k] - res {
                    0
                } else if w >= old[k + 1] + res {
                    2
                } else {
                    1
                }]
                .push(v);
            }
            out
        };
        let clip = |v: i64, k: usize| (v as f64 * res).max(old[k]).min(old[k + 1]);
        let (xs, zs) = (split(0), split(2));
        let mut grown = Vec::new();
        for (i, xs) in xs.iter().enumerate() {
            for (j, zs) in zs.iter().enumerate() {
                let (Some(&x0), Some(&z0)) = (xs.first(), zs.first()) else {
                    continue;
                };
                if (i, j) == (1, 1) {
                    continue;
                }
                let xs_read = if i == 1 {
                    &xs[..]
                } else {
                    std::slice::from_ref(&x0)
                };
                let zs_read = if j == 1 {
                    &zs[..]
                } else {
                    std::slice::from_ref(&z0)
                };
                for x in xs_read {
                    for z in zs_read {
                        let v = left.sample_sculpt_f32(clip(*x, 0) as f32, clip(*z, 2) as f32);
                        if v == 0.0 {
                            continue;
                        }
                        let to_x = if i == 1 {
                            std::slice::from_ref(x)
                        } else {
                            &xs[..]
                        };
                        let to_z = if j == 1 {
                            std::slice::from_ref(z)
                        } else {
                            &zs[..]
                        };
                        for gx in to_x {
                            grown.extend(to_z.iter().map(|gz| ((*gx, *gz), f64::from(v))));
                        }
                    }
                }
            }
        }
        for (k, v) in grown {
            tile(k);
            cells.insert(k, v);
        }
    }
    sculpt::write(rec, &cells, res, &touched);
}

/// `height_gain` and `height_bias` as `to_dict` writes them.
fn set_heights(rec: &mut Map, gain: f64, bias: f64) {
    set_value(
        rec,
        "height_gain",
        (gain != 1.0).then_some(Value::Float(gain)),
    );
    set_value(
        rec,
        "height_bias",
        (bias != 0.0).then_some(Value::Float(bias)),
    );
}

/// `Terrain.scale_heights(factor, floor)`.
pub fn scale_heights(rec: &mut Map, factor: f64, floor: f64) -> bool {
    if !factor.is_finite() || factor <= 0.0 || (factor - 1.0).abs() < 1e-9 {
        return false;
    }
    let Some(t) = Terrain::from_dict(rec) else {
        return false;
    };
    set_heights(
        rec,
        t.height_gain * factor,
        floor + (t.height_bias - floor) * factor,
    );
    true
}

/// `Terrain.raise_heights(dy)`.
pub fn raise_heights(rec: &mut Map, dy: f64) -> bool {
    if !dy.is_finite() || dy.abs() < 1e-9 {
        return false;
    }
    let Some(t) = Terrain::from_dict(rec) else {
        return false;
    };
    set_heights(rec, t.height_gain, t.height_bias + dy);
    true
}

/// A drag of a terrain's 2D handles, worked out from where it began, so
/// that ground dragged over and back is as it was.
pub struct Resizing {
    start: Map,
    own: Terrain,
    others: Vec<Terrain>,
    range: [f64; 2],
}

impl Resizing {
    /// Of terrain `i`; none while a Big World's fill widens it.
    pub fn begin(world: &World, i: usize) -> Option<Resizing> {
        let start = (*records(world).get(i)?).clone();
        let own = Terrain::from_dict(&start)?;
        let others = records(world)
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != i)
            .filter_map(|(_, r)| Terrain::from_dict(r))
            // One on top may lie anywhere.
            .filter(|t| !t.stacked && !own.stacked)
            .collect();
        let range = own.own_range();
        Some(Resizing {
            start,
            own,
            others,
            range,
        })
    }

    pub fn start(&self) -> &Map {
        &self.start
    }

    /// The chunks each side takes on and the new height of the edge held,
    /// for `pulls` of (world axis, low (-1) or high (1) side, position).
    /// An edge stops at a neighbour's (`_update_terrain_resize`).
    pub fn aim(
        &self,
        pulls: [(usize, i32, f64); 2],
        grid: Option<f64>,
    ) -> ([i64; 4], Option<(i32, f64)>) {
        let t = &self.own;
        let mut by = [0; 4];
        let mut height = None;
        for (axis, side, at) in pulls {
            if side == 0 {
                continue;
            }
            if axis == 1 {
                let at = grid.map_or(at, |g| (at / g).round_ties_even() * g);
                height = Some((
                    side,
                    if side > 0 {
                        at.max(self.range[0] + 1.0)
                    } else {
                        at
                    },
                ));
                continue;
            }
            let (offset, lo, hi) = if axis == 0 {
                (t.offset_x, t.min_chunk_x, t.max_chunk_x)
            } else {
                (t.offset_z, t.min_chunk_z, t.max_chunk_z)
            };
            let line = ((at - offset) / t.chunk_size).round_ties_even() as i64;
            let (k, want) = if side < 0 {
                (axis, lo - line.min(hi))
            } else {
                (axis + 1, (line - 1).max(lo) - hi)
            };
            by[k] = want;
            while by[k] > 0 && self.clash(by) {
                by[k] -= 1;
            }
        }
        (by, height)
    }

    fn clash(&self, by: [i64; 4]) -> bool {
        let (r, cs) = (self.own.rect(), self.own.chunk_size);
        let c = by.map(|n| n as f64 * cs);
        let r = [r[0] - c[0], r[1] + c[1], r[2] - c[2], r[3] + c[3]];
        self.others.iter().any(|o| overlaps(r, o.rect()))
    }

    /// The record for what [`Resizing::aim`] said.
    pub fn record(&self, by: [i64; 4], height: Option<(i32, f64)>) -> Map {
        let mut rec = self.start.clone();
        if resize_chunks(&mut rec, by) {
            self.snap(&mut rec);
        }
        let [low, high] = self.range;
        match height {
            Some((1, at)) => scale_heights(&mut rec, (at - low) / (high - low).max(1e-6), low),
            Some((_, at)) => raise_heights(&mut rec, at - low),
            None => false,
        };
        rec
    }

    /// `_snap_terrain_to_neighbour`.
    fn snap(&self, rec: &mut Map) {
        let Some(t) = Terrain::from_dict(rec) else {
            return;
        };
        let [dx, dz] = snap_offset(&t, &self.others);
        let r = t.rect();
        let to = [r[0] + dx, r[1] + dx, r[2] + dz, r[3] + dz];
        if (dx, dz) != (0.0, 0.0) && !self.others.iter().any(|o| overlaps(to, o.rect())) {
            put(rec, "offset_x", Value::Float(t.offset_x + dx));
            put(rec, "offset_z", Value::Float(t.offset_z + dz));
        }
    }
}

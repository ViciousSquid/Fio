//! Per-row resolvers of the entity table: what one thing's row holds.
//!
//! Python reference: `engine/entity_table.py` — `_entity_class_bits`,
//! `sprite_candidates`, `_monster_sprite_candidates` / `_sprite_recipe`,
//! `sprite_size`, `_model_recipe`, `_model_tint`, `_model_transform_columns`,
//! `_decal_light` (the offset only), with `engine/entity_models.py`
//! (`model_path`, `model_rotation`, `model_scale`), `engine/pickup_look.py`
//! (`icon_of`, `WEAPON_ICONS`), `engine/monster_facing.py`
//! (`rotation_filename`) and `editor/things.py::LightVolume.get_source_offset`.
//!
//! Everything here is a pure function of a thing's class and properties;
//! [`crate::entity_table`] decides *when* a row is resolved and interns the
//! recipes. Precision follows Python: property arithmetic is `f64`, the
//! model matrix is PyGLM `mat4` (`f32`, GLM's operation order).

use fio_entities::class::{ClassInfo, Registry};
use fio_geometry::py::{py_float, py_float_str, py_str};
use fio_json::{Map, Value};
use fio_math::det;

// -- classification bits (`ENT_*`) ----------------------------------------

pub const ENT_SKIP: u16 = 1 << 0;
pub const ENT_ALWAYS_SPRITE: u16 = 1 << 1;
pub const ENT_HAS_MODEL: u16 = 1 << 2;
pub const ENT_MODE_MODEL: u16 = 1 << 3;
pub const ENT_MODE_BILLBOARD: u16 = 1 << 4;
pub const ENT_HAS_SPRITE: u16 = 1 << 5;
pub const ENT_EDITOR_MODEL: u16 = 1 << 6;
pub const ENT_ENTITY_SPRITE: u16 = 1 << 7;
pub const ENT_PROP: u16 = 1 << 8;
pub const ENT_LIGHT: u16 = 1 << 9;
pub const ENT_MONSTER: u16 = 1 << 10;
pub const ENT_PORTAL: u16 = 1 << 11;
pub const ENT_PATH_NODE: u16 = 1 << 12;
pub const ENT_EFFECT: u16 = 1 << 13;
pub const ENT_PROBE: u16 = 1 << 14;
/// A monster that is drawn bright, whatever light it stands in
/// (`lit_by_world` off; Rust only).
pub const ENT_BRIGHT: u16 = 1 << 15;

/// The bits the render classification reads (`_CLASSIFY_BITS`).
pub const CLASSIFY_BITS: u16 = ENT_SKIP
    | ENT_EFFECT
    | ENT_ALWAYS_SPRITE
    | ENT_HAS_MODEL
    | ENT_MODE_MODEL
    | ENT_MODE_BILLBOARD
    | ENT_HAS_SPRITE
    | ENT_ENTITY_SPRITE
    | ENT_PROP
    | ENT_EDITOR_MODEL;
/// [`render_kind`]: drawn by the model pass.
pub const KIND_MODEL: u8 = 1;
/// [`render_kind`]: drawn by the sprite pass.
pub const KIND_SPRITE: u8 = 2;

/// Which passes draw an entity row (`_render_kind_words`, the truth table
/// `classify_slots` gathers from): [`KIND_MODEL`] and/or [`KIND_SPRITE`].
/// `show_ordinary` is `not is_play or show_sprites`; `hidden` the live flag.
///
/// The chain: a PathNode, effect or non-Thing is skipped (and an editor
/// model outside the editor); a Portal or monster snapshot is a sprite; a
/// visible model (`model_path`, `render_mode == 'model'`) is a model;
/// otherwise the kind decides -- the entity-sprite classes, then a
/// billboard with a sprite, then an ordinary entity drawn only while
/// editing -- with a Prop a sprite only as a billboard with a sprite and a
/// hidden model drawn nowhere.
pub fn render_kind(bits: u16, hidden: bool, show_ordinary: bool) -> u8 {
    let has = |b: u16| bits & b != 0;
    let skip = has(ENT_SKIP) || has(ENT_EFFECT) || (has(ENT_EDITOR_MODEL) && !show_ordinary);
    let always_sprite = has(ENT_ALWAYS_SPRITE);
    let has_model = has(ENT_HAS_MODEL);
    let mode_model = has(ENT_MODE_MODEL);
    let mode_billboard = has(ENT_MODE_BILLBOARD);
    let entity_sprite = has(ENT_ENTITY_SPRITE);
    let prop = has(ENT_PROP);
    let model = !skip && !always_sprite && has_model && mode_model && !hidden;
    let kind_sprite = !entity_sprite && mode_billboard && has(ENT_HAS_SPRITE);
    let remainder = !skip && !always_sprite && !model;
    let prop_sprite = remainder && prop && mode_billboard && kind_sprite;
    let others = remainder && !prop;
    let sprite = prop_sprite
        || (others && entity_sprite)
        || (others
            && !entity_sprite
            && !(has_model && mode_model)
            && (kind_sprite || show_ordinary));
    u8::from(model) | (u8::from(sprite || (!skip && always_sprite)) << 1)
}

/// `SPRITE_NONE`.
pub const SPRITE_NONE: i32 = -1;

// -- class facts ------------------------------------------------------------

/// `isinstance` answers the resolvers ask, one bit each.
pub mod isa {
    pub const PATH_NODE: u16 = 1 << 0;
    pub const PORTAL: u16 = 1 << 1;
    pub const MONSTER: u16 = 1 << 2;
    pub const LOGIC_GATE: u16 = 1 << 3;
    pub const LOGIC_RELAY: u16 = 1 << 4;
    pub const LOGIC_TIMER: u16 = 1 << 5;
    pub const LEVEL_CHANGER: u16 = 1 << 6;
    pub const PROP: u16 = 1 << 7;
    pub const LIGHT: u16 = 1 << 8;
    pub const LIGHT_VOLUME: u16 = 1 << 9;
    pub const PROBE: u16 = 1 << 10;
    pub const EFFECT: u16 = 1 << 11;
    pub const LOGIC_SPAWNER: u16 = 1 << 12;
    pub const LOGIC_CAMERA: u16 = 1 << 13;
    /// Has a class-level `editor_model_path` (PlayerStart and subclasses).
    pub const EDITOR_MODEL: u16 = 1 << 14;
}

/// What the resolvers need of a Python class, derived once per class.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassFacts {
    /// `type(thing).__name__`.
    pub name: Box<str>,
    pub isa: u16,
}

/// A clear menu stand with room for one picture (the material `picture`),
/// and the person it shows for a Player Start. Any Prop may stand on it with
/// a picture of its own (`texture`); [`ModelRecipe::editor`] keeps the
/// Player Start's apart from those.
pub const EDITOR_MODEL_PATH: &str = fio_entities::prop::STAND_MODEL_PATH;
pub const EDITOR_MODEL_PICTURE: &str = "assets/models/menu_stand_person.png";

/// Whose a Player Start is (`team`): a side's name, or absent: anyone's.
pub const START_TEAM: &str = "team";
/// A PlayerStart's **Spawn effect**: whether light and fire rise round who
/// begins here (absent: yes), and in what colour (`[r, g, b]` of 255; absent:
/// white).
pub const SPAWN_EFFECT: &str = "spawn_effect";
pub const SPAWN_COLOUR: &str = "spawn_colour";

/// And a side's own Player Starts': these colours always. No property changes
/// them or turns the effect off.
pub const ORANGE_SPAWN: [u8; 3] = [255, 125, 8];
pub const AVOCADO_SPAWN: [u8; 3] = [164, 172, 72];

/// The colour of a PlayerStart's spawn effect. None: it has none.
pub fn spawn_effect(props: &Map) -> Option<[u8; 3]> {
    let team = props.get(START_TEAM).and_then(Value::as_str).unwrap_or("");
    match team.to_lowercase().as_str() {
        "red" | "orange" => return Some(ORANGE_SPAWN),
        "blue" | "avocado" => return Some(AVOCADO_SPAWN),
        _ => {}
    }
    let on = props.get(SPAWN_EFFECT).is_none_or(Value::truthy);
    let colour = props.get(SPAWN_COLOUR);
    let colour = colour.and_then(crate::entity_table::glow_of);
    on.then(|| colour.map_or([255; 3], |c| c.map(|v| (v * 255.0).round() as u8)))
}

/// The person on a Player Start's stand, in its side's colour. (The sides are
/// shown as Orange and Avocado; maps say `red` and `blue`.)
pub fn start_picture(props: &Map) -> &'static str {
    match props.get(START_TEAM).and_then(Value::as_str) {
        Some("red" | "orange") => "assets/models/menu_stand_person_red.png",
        Some("blue" | "avocado") => "assets/models/menu_stand_person_blue.png",
        _ => EDITOR_MODEL_PICTURE,
    }
}

impl ClassFacts {
    /// The facts of a registered class.
    pub fn of(info: &ClassInfo) -> Self {
        let mut bits = 0;
        for (class, bit) in [
            ("PathNode", isa::PATH_NODE),
            ("Portal", isa::PORTAL),
            ("Monster", isa::MONSTER),
            ("LogicGate", isa::LOGIC_GATE),
            ("LogicRelay", isa::LOGIC_RELAY),
            ("LogicTimer", isa::LOGIC_TIMER),
            ("LevelChanger", isa::LEVEL_CHANGER),
            ("Prop", isa::PROP),
            ("Light", isa::LIGHT),
            ("LightVolume", isa::LIGHT_VOLUME),
            ("ReflectionProbe", isa::PROBE),
            ("Effect", isa::EFFECT),
            ("LogicSpawner", isa::LOGIC_SPAWNER),
            ("LogicCamera", isa::LOGIC_CAMERA),
            ("PlayerStart", isa::EDITOR_MODEL),
        ] {
            if info.is_a(class) {
                bits |= bit;
            }
        }
        ClassFacts {
            name: info.name().into(),
            isa: bits,
        }
    }

    /// `UnresolvedThing`: a Thing of no particular class.
    pub fn unresolved() -> Self {
        ClassFacts {
            name: "UnresolvedThing".into(),
            isa: 0,
        }
    }

    #[inline]
    pub fn is(&self, bit: u16) -> bool {
        self.isa & bit != 0
    }
}

/// The class Python instantiates for a stored thing: the registry's class
/// for the type token, a physics-wanting plain `Prop` adopted as
/// `prop_physics` (`Prop.__new__`), `UnresolvedThing` for an unknown token.
pub fn class_of(registry: &Registry, kind: &str, props: &Map) -> ClassFacts {
    match registry.resolve_token(kind) {
        Some(info) => {
            if info.name() == "Prop" && fio_entities::prop::wants_physics_prop(props) {
                if let Some(physics) = registry.get("prop_physics") {
                    return ClassFacts::of(&physics);
                }
            }
            ClassFacts::of(&info)
        }
        None => ClassFacts::unresolved(),
    }
}

// -- Python value helpers -----------------------------------------------------

#[inline]
fn truthy(v: Option<&Value>) -> bool {
    v.is_some_and(Value::truthy)
}

/// `float(value)` or `None` where Python raises.
#[inline]
fn float_of(v: Option<&Value>) -> Option<f64> {
    v.and_then(py_float)
}

/// `_float_property(props.get(key, default), default)`.
#[inline]
pub fn float_property(props: &Map, key: &str, default: f64) -> f64 {
    match props.get(key) {
        None => default,
        Some(v) => py_float(v).unwrap_or(default),
    }
}

/// Python's `max(a, b)` for floats: `b` only when `b > a`.
#[inline]
fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// Python's `min(a, b)` for floats: `b` only when `b < a`.
#[inline]
fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// `str(props.get(key, default)).lower()`.
fn lower_str(props: &Map, key: &str, default: &str) -> String {
    match props.get(key) {
        None => default.to_lowercase(),
        Some(v) => py_str(v).to_lowercase(),
    }
}

/// `(float(v[0]), float(v[1]), float(v[2]))`, `None` where Python raises
/// `TypeError`, `ValueError` or `IndexError`. A string indexes by character.
fn index_floats<const N: usize>(v: Option<&Value>) -> Option<[f64; N]> {
    let mut out = [0.0; N];
    match v? {
        Value::Array(items) => {
            for (slot, item) in out.iter_mut().zip(items.iter()) {
                *slot = py_float(item)?;
            }
            (items.len() >= N).then_some(out)
        }
        Value::Str(s) => {
            let mut chars = s.chars();
            let mut buf = [0u8; 4];
            for slot in out.iter_mut() {
                *slot = py_float_str(chars.next()?.encode_utf8(&mut buf))?;
            }
            Some(out)
        }
        _ => None,
    }
}

/// `os.path.basename` / `os.path.dirname` (posix).
fn split_path(p: &str) -> (&str, &str) {
    match p.rfind('/') {
        None => (p, ""),
        Some(i) => {
            let head = &p[..i + 1];
            let trimmed = head.trim_end_matches('/');
            (&p[i + 1..], if trimmed.is_empty() { head } else { trimmed })
        }
    }
}

/// `_split_asset_path(path)`: `(filename, subfolder)`.
fn split_asset_path(path: &str) -> (String, String) {
    let rel = path.replace('\\', "/");
    let rel = rel.strip_prefix("assets/").unwrap_or(&rel);
    let (name, dir) = split_path(rel);
    (name.to_string(), dir.to_string())
}

// -- class bits ---------------------------------------------------------------

/// `decal_table.is_emissive(props)` for a record whose `type` is `decal`.
pub fn is_emissive_decal(props: &Map) -> bool {
    if !matches!(props.get("type"), Some(Value::Str(s)) if s == "decal") {
        return false;
    }
    match props.get("emissive") {
        None => false,
        Some(Value::Str(s)) => matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Some(v) => v.truthy(),
    }
}

/// `_entity_class_bits(thing)`.
pub fn class_bits(class: &ClassFacts, props: &Map) -> u16 {
    if class.is(isa::PATH_NODE) {
        return ENT_SKIP | ENT_PATH_NODE;
    }
    if class.is(isa::PORTAL) {
        return ENT_ALWAYS_SPRITE | ENT_PORTAL;
    }
    let mut bits = 0;
    if class.is(isa::MONSTER) {
        bits |= ENT_MONSTER | ENT_ALWAYS_SPRITE;
    }
    let editor = class.is(isa::EDITOR_MODEL);
    if editor || truthy(props.get("model_path")) {
        bits |= ENT_HAS_MODEL;
    }
    if editor {
        bits |= ENT_EDITOR_MODEL;
    }
    if truthy(props.get("sprite_path")) {
        bits |= ENT_HAS_SPRITE;
    }
    if editor {
        bits |= ENT_MODE_MODEL;
    } else {
        match props.get("render_mode") {
            None => bits |= ENT_MODE_MODEL,
            Some(v) => match py_str(v).to_lowercase().as_str() {
                "model" => bits |= ENT_MODE_MODEL,
                // Big World's switch is a marker for the editor: Python
                // hangs its globe in the played map too.
                "billboard" if &*class.name != "BigWorld" => bits |= ENT_MODE_BILLBOARD,
                _ => {}
            },
        }
    }
    // (A gate, relay or timer is a mark for the editor, never seen in Play
    // whatever it carries: Python shows their pictures there too.)
    if class.is(isa::LOGIC_GATE | isa::LOGIC_RELAY | isa::LOGIC_TIMER) {
        bits = ENT_MODE_MODEL;
    }
    if class.is(isa::MONSTER | isa::LEVEL_CHANGER) {
        bits |= ENT_ENTITY_SPRITE;
    }
    if class.is(isa::MONSTER) && !lit_flag(props.get("lit_by_world")) {
        bits |= ENT_BRIGHT;
    }
    if class.is(isa::PROP) {
        bits |= ENT_PROP;
    }
    if class.is(isa::LIGHT | isa::LIGHT_VOLUME) || is_emissive_decal(props) {
        bits |= ENT_LIGHT;
    }
    if class.is(isa::PROBE) {
        bits |= ENT_PROBE;
    }
    if class.is(isa::EFFECT) {
        bits |= ENT_EFFECT;
    }
    bits
}

// -- sprites ------------------------------------------------------------------

/// One candidate: `(cache_key, filename, subfolder, cache)`.
pub type Candidate = (String, String, String, bool);
/// An interned sprite recipe: the ordered candidate tuple.
pub type SpriteRecipe = Vec<Candidate>;

/// Which monster frame a recipe is for; `Live` reads `dead` / `is_shooting`
/// from the properties, the others are `dict(props, ...)` overrides
/// (`EntityTable._intern_fight_frames`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonsterState {
    Live,
    Shooting,
    Dead,
}

/// `rotation_filename(filename, rotation)`.
fn rotation_filename(filename: &str, rotation: u8) -> String {
    // os.path.splitext: the last dot of the last component, unless leading.
    let base_start = filename.rfind('/').map_or(0, |i| i + 1);
    let base = &filename[base_start..];
    let dot = base
        .rfind('.')
        .filter(|&i| base[..i].chars().any(|c| c != '.'))
        .map(|i| base_start + i);
    let (stem, ext) = match dot {
        Some(i) => (&filename[..i], &filename[i..]),
        None => (filename, ""),
    };
    let bytes = stem.as_bytes();
    let stem = if bytes.len() >= 2
        && bytes[bytes.len() - 2] == b'_'
        && (b'1'..=b'8').contains(&bytes[bytes.len() - 1])
    {
        &stem[..stem.len() - 2]
    } else {
        stem
    };
    format!("{stem}_{rotation}{ext}")
}

/// Where the hazmat man's pictures are in his white suit, which he wears for
/// a `tint`, among the human monsters'.
pub const WHITE_HAZMAT: &str = "hazmat/white";

/// `_monster_sprite_candidates(props, rotation)` with `_sprite_recipe`.
pub fn monster_sprite_candidates(
    props: &Map,
    state: MonsterState,
    rotation: Option<u8>,
) -> SpriteRecipe {
    let (dead, shooting) = match state {
        MonsterState::Live => (truthy(props.get("dead")), truthy(props.get("is_shooting"))),
        MonsterState::Shooting => (false, true),
        MonsterState::Dead => (true, truthy(props.get("is_shooting"))),
    };
    let (custom_key, sprite_type) = if dead {
        ("custom_dead", "dead")
    } else if shooting {
        ("custom_shoot", "shoot")
    } else {
        ("custom_idle", "idle")
    };
    let custom = props.get(custom_key);
    let custom_text = custom.map(py_str).unwrap_or_default();
    let mtype = props
        .get("monster_type")
        .map(py_str)
        .unwrap_or_else(|| "human".into());
    let variant = props.get("variant");
    let variant_text = variant.map(py_str).unwrap_or_else(|| "<None>".into());
    let mut key = format!("msprite_{mtype}_{variant_text}_{sprite_type}_{custom_text}");

    // Rust only: the other head, and the default's suit's colour. Both go in the
    // key, so they change nothing about a monster without them.
    let human = mtype == "human";
    let head = human.then(|| other_head(props, &variant_text)).flatten();
    if let Some(head) = head {
        key.push_str(&format!("|{head}"));
    }
    // A flying one is of its colour whole, and the hazmat man has a white suit
    // for his.
    let mut variant_folder = variant_text.as_str();
    if mtype == "flying" || human && matches!(&*variant_text, "<None>" | "hazmat") {
        if let Some(c) = props
            .get("tint")
            .and_then(Value::as_array)
            .filter(|c| c.len() >= 3)
        {
            let c =
                [0, 1, 2].map(|i| c[i].as_f64().unwrap_or(255.0).round().clamp(0.0, 255.0) as u8);
            key.push_str(&format!("|tint={:02x}{:02x}{:02x}|", c[0], c[1], c[2]));
            if variant_text == "hazmat" {
                variant_folder = WHITE_HAZMAT;
            }
        }
    }

    let mut candidates: SpriteRecipe = Vec::new();
    let mut beat = None;
    if let Some(Value::Str(custom)) = custom.filter(|v| v.truthy()) {
        let clean = custom.replacen("assets/", "", 1);
        let (name, dir) = split_path(&clean);
        candidates.push((key.clone(), name.to_string(), dir.to_string(), true));
    }
    let filename = format!("{sprite_type}.png");
    let base_folder = format!("sprites/monsters/{mtype}");
    // One that a game brings turns with who looks at it, whichever its view.
    let own_flyer = mtype == "flying"
        && crate::character::is_own_flyers(&format!("flying/{variant_text}"))
        && !matches!(&*variant_text, "" | "<None>");
    if own_flyer {
        let name = if dead { "dead" } else { "1" };
        let name = format!("{}{name}.png", crate::character::BEAT);
        beat = Some((name, format!("{base_folder}/{variant_text}")));
    }
    let has_variant = match variant {
        None => true, // the default '<None>' is truthy, then excluded below
        Some(v) => v.truthy(),
    } && variant_text != "<None>";
    if let Some(head) = head {
        let folder = if has_variant {
            format!("{base_folder}/{variant_text}/{head}")
        } else {
            format!("{base_folder}/{head}")
        };
        candidates.push((key.clone(), filename.clone(), folder, true));
    }
    if has_variant {
        let variant_folder = format!("{base_folder}/{variant_folder}");
        candidates.push((key.clone(), filename.clone(), variant_folder.clone(), true));
        candidates.push((key.clone(), filename.clone(), base_folder.clone(), true));
        if sprite_type != "idle" {
            candidates.push((key.clone(), "idle.png".into(), variant_folder, true));
            candidates.push((key.clone(), "idle.png".into(), base_folder, true));
        }
    } else {
        candidates.push((key.clone(), filename, base_folder.clone(), true));
        if sprite_type != "idle" {
            candidates.push((key.clone(), "idle.png".into(), base_folder, true));
        }
    }
    match rotation {
        Some(rotation) if sprite_type != "dead" => {
            key.push_str(&format!("_rotation_{rotation}"));
            let mut out: SpriteRecipe = Vec::with_capacity(candidates.len() * 2);
            out.extend(beat.map(|(name, folder)| (key.clone(), name, folder, true)));
            for (_, name, folder, cache) in &candidates {
                out.push((
                    key.clone(),
                    rotation_filename(name, rotation),
                    folder.clone(),
                    *cache,
                ));
            }
            for (_, name, folder, cache) in candidates {
                out.push((key.clone(), name, folder, cache));
            }
            out
        }
        _ => {
            if let Some((name, folder)) = beat {
                candidates.insert(0, (key, name, folder, true));
            }
            candidates
        }
    }
}

/// The folder of the head a human monster does not come with, when its
/// `helmet` asks for one it can wear (Rust only).
fn other_head(props: &Map, variant: &str) -> Option<&'static str> {
    let want = props.get("helmet").and_then(Value::as_str)?;
    let can = fio_entities::core_types::helmets_of(variant);
    let other = can.iter().skip(1).any(|h| *h == want);
    fio_entities::core_types::HELMETS
        .into_iter()
        .find(|h| other && h.0 == want)
        .map(|h| h.1)
}

/// The colour in a recipe's key (0 to 1), when it has one.
pub fn tint_of_key(key: &str) -> Option<[f32; 3]> {
    let hex = u32::from_str_radix(key.split_once("|tint=")?.1.get(..6)?, 16).ok()?;
    Some([16, 8, 0].map(|s| ((hex >> s) & 255) as f32 / 255.0))
}

/// `_prop_sprite_recipe(path)`'s one candidate.
fn prop_sprite_candidate(path: &str) -> Candidate {
    let key = format!("propsprite__{}", path.replace('/', "__").replace('.', "_"));
    let (filename, subfolder) = split_asset_path(path);
    (key, filename, subfolder, true)
}

/// `sprite_candidates(thing)`; `None` for a row the sprite pass draws
/// nothing for.
pub fn sprite_candidates(class: &ClassFacts, props: &Map) -> Option<SpriteRecipe> {
    if class.is(isa::EDITOR_MODEL) || class.is(isa::PORTAL) {
        return None;
    }
    if class.is(isa::MONSTER) {
        return Some(monster_sprite_candidates(props, MonsterState::Live, None));
    }
    if !class.is(isa::PROP) && &*class.name != "Decal" {
        // What the 2D views show it by. (A decal is seen as itself.)
        if let Some(path) = fio_entities::icon::icon_path(&class.name, props) {
            let (filename, subfolder) = split_asset_path(&path);
            // (Each kind of gate has a picture of its own.)
            let key = match class.is(isa::LOGIC_GATE) {
                true => filename.trim_end_matches(".png").to_string(),
                false => class.name.to_string(),
            };
            return Some(vec![(key, filename, subfolder, true)]);
        }
    }
    let mut out: SpriteRecipe = Vec::with_capacity(2);
    let own = props.get("sprite_path").filter(|v| v.truthy()).map(py_str);
    if let Some(path) = own {
        // `str(thing.get_sprite_path() or '')`
        if class.is(isa::PROP) && lower_str(props, "render_mode", "model") == "billboard" {
            out.push(prop_sprite_candidate(&path));
        }
        let (filename, subfolder) = split_asset_path(&path);
        out.push((class.name.to_string(), filename, subfolder, true));
    } else {
        out.push((class.name.to_string(), String::new(), String::new(), false));
    }
    Some(out)
}

/// `pickup_look.WEAPON_ICONS`: `(item_id, flat_sprite, neon_sprite)`.
pub const WEAPON_ICONS: [(&str, &str, &str); 5] = [
    (
        "gun1",
        "assets/sprites/gun1.png",
        "assets/sprites/gun1_neon.png",
    ),
    (
        "gun2",
        "assets/sprites/gun2.png",
        "assets/sprites/gun2_neon.png",
    ),
    (
        "gun3",
        "assets/sprites/gun3.png",
        "assets/sprites/gun3_neon.png",
    ),
    (
        "custom1",
        "assets/sprites/custom1.png",
        "assets/sprites/custom1_neon.png",
    ),
    (
        "custom2",
        "assets/sprites/custom2.png",
        "assets/sprites/custom2_neon.png",
    ),
];

/// `_prop_sprite_recipe(icon.neon_sprite)` for one weapon icon.
pub fn neon_recipe(icon: usize) -> SpriteRecipe {
    vec![prop_sprite_candidate(WEAPON_ICONS[icon].2)]
}

/// `pickup_look.icon_of(properties)`: the weapon icon index, if any.
pub fn icon_of(props: &Map) -> Option<usize> {
    if !truthy(props.get("collect_enabled")) {
        return None;
    }
    if lower_str(props, "render_mode", "") != "billboard"
        || lower_str(props, "collect_type", "") != "item"
    {
        return None;
    }
    let item = props.get("collect_item")?.as_str()?;
    let index = WEAPON_ICONS.iter().position(|icon| icon.0 == item)?;
    let sprite = match props.get("sprite_path").filter(|v| v.truthy()) {
        Some(v) => py_str(v).replace('\\', "/"),
        None => String::new(),
    };
    (WEAPON_ICONS[index].1 == sprite).then_some(index)
}

/// `_flag(properties.get('collect_lit'), True)`; a monster's `lit_by_world`.
fn lit_flag(v: Option<&Value>) -> bool {
    match v {
        None => true,
        Some(Value::Str(s)) => matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Some(v) => v.truthy(),
    }
}

/// `is_lit_pickup(properties)`: a collectible billboard lit by the world.
pub fn is_lit_pickup(props: &Map) -> bool {
    props.get("collect_enabled").is_some_and(Value::truthy)
        && props
            .get("render_mode")
            .is_some_and(|v| fio_entities::pyval::py_str(v).to_lowercase() == "billboard")
        && lit_flag(props.get("collect_lit"))
}

/// `spin_phase(entity_id)`: where in its turn a pickup starts, from its id.
pub fn spin_phase(id: &str) -> f32 {
    let crc = fio_format::crc32::crc32(id.as_bytes());
    ((crc % 3600) as f64 * (2.0 * std::f64::consts::PI / 3600.0)) as f32
}

/// A Prop row's pickup columns (`_resolve_pickup`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickupRow {
    /// `pickup_icon`.
    pub icon: Option<u8>,
    pub lit: bool,
    pub phase: f32,
    /// A game's own picture that turns as a coin (Rust only), and the colour
    /// of its edge: the property `coin`.
    pub coin: Option<[u8; 3]>,
    /// Sml health: several near each other do a Mexican wave (Rust only).
    pub waves: bool,
}

/// The property `coin`: `[r, g, b]`, 0 to 255.
fn coin_of(props: &Map) -> Option<[u8; 3]> {
    let c = props.get("coin")?.as_array().filter(|c| c.len() == 3)?;
    let part = |v: &Value| v.as_f64().map(|v| v.round().clamp(0.0, 255.0) as u8);
    Some([part(&c[0])?, part(&c[1])?, part(&c[2])?])
}

impl PickupRow {
    /// Of a Prop's properties: `None` when it has no icon, is not lit and
    /// does not wave.
    pub fn of(props: &Map) -> Option<PickupRow> {
        let icon = icon_of(props).map(|i| i as u8);
        let lit = is_lit_pickup(props);
        let coin = coin_of(props);
        let waves = fio_entities::prop::collect_kind(props) == fio_entities::prop::SML_HEALTH;
        (icon.is_some() || lit || coin.is_some() || waves).then(|| {
            let id = match props.get("id") {
                Some(v) if v.truthy() => fio_entities::pyval::py_str(v),
                _ => String::new(),
            };
            PickupRow {
                icon,
                lit,
                phase: spin_phase(&id),
                coin,
                waves,
            }
        })
    }
}

/// `sprite_size(thing)`, then an Effect's `(width, height)` over it
/// (`_resolve_row`), as the `float32` pair stored.
pub fn sprite_size(class: &ClassFacts, bits: u16, props: &Map) -> [f32; 2] {
    if bits & ENT_EFFECT != 0 {
        let effect_type = match props.get("effect_type") {
            None => "FIRE".to_string(),
            Some(v) => py_str(v).trim().to_uppercase(),
        };
        let effect_float = |key: &str, default: f64| match props.get(key) {
            None => default,
            Some(v) => py_float(v).unwrap_or(default),
        };
        let width = py_max(0.01, effect_float("width", 32.0));
        let height = py_max(
            0.01,
            effect_float("height", if effect_type == "ORB" { 32.0 } else { 46.0 }),
        );
        return [width as f32, height as f32];
    }
    if class.is(isa::MONSTER) {
        // (A size past what the renderer can hold: the default.)
        let side = |key| Some(float_property(props, key, 128.0) as f32).filter(|v| v.is_finite());
        return ["sprite_width", "sprite_height"].map(|key| side(key).unwrap_or(128.0));
    }
    if class.is(isa::LIGHT) {
        return [16.0, 16.0];
    }
    if truthy(props.get("sprite_path")) {
        return match props.get("sprite_size") {
            None => [32.0, 32.0],
            size => match index_floats::<2>(size) {
                Some([w, h]) => [w as f32, h as f32],
                None => [32.0, 32.0],
            },
        };
    }
    [32.0, 32.0]
}

// -- models -------------------------------------------------------------------

/// An interned model recipe: `(model_path, manual_texture, colour, tint)`.
/// Floats are held as bits with `-0.0` folded into `0.0`, so equality is the
/// Python tuple's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ModelRecipe {
    pub path: String,
    /// The class's private `editor_model_path` rather than an authored one.
    pub editor: bool,
    pub texture: Option<String>,
    pub colour: Option<[u64; 3]>,
    pub tint: Option<[u64; 3]>,
    /// Its back faces are not drawn (`hide_back_faces`).
    pub one_sided: bool,
}

fn key_bits(v: [f64; 3]) -> [u64; 3] {
    v.map(|c| if c == 0.0 { 0 } else { c.to_bits() })
}

/// Whether a model's back faces are left out: where it asks for it, unless
/// its scale turns it inside out (its back faces are the outside then).
fn one_sided(props: &Map) -> bool {
    let turned = |v: &Value| match v {
        Value::Array(a) => a
            .iter()
            .filter(|s| s.as_f64().is_some_and(|s| s < 0.0))
            .count(),
        v => 3 * usize::from(v.as_f64().is_some_and(|s| s < 0.0)),
    };
    props.get("hide_back_faces").is_some_and(Value::truthy)
        && props.get("scale").map_or(0, turned) % 2 == 0
}

/// `_model_tint(props)`.
fn model_tint(props: &Map) -> Option<[f64; 3]> {
    let mut rgb = index_floats::<3>(props.get("tint"))?;
    if rgb.iter().any(|&c| c > 1.0) {
        rgb = rgb.map(|c| c / 255.0);
    }
    let rgb = rgb.map(|c| py_min(1.0, py_max(0.0, c)));
    (rgb != [1.0, 1.0, 1.0]).then_some(rgb)
}

/// `_model_recipe(thing)`.
pub fn model_recipe(class: &ClassFacts, props: &Map) -> Option<ModelRecipe> {
    if class.is(isa::EDITOR_MODEL) {
        return Some(ModelRecipe {
            path: EDITOR_MODEL_PATH.into(),
            editor: true,
            texture: Some(start_picture(props).into()),
            colour: None,
            tint: None,
            one_sided: false,
        });
    }
    let mut path = py_str(props.get("model_path").filter(|v| v.truthy())?);
    let mut tint = model_tint(props);
    // A barrel that explodes is red, and only that.
    if let Some(look) = fio_entities::prop::barrel_look(props) {
        path = look.into();
        tint = match look == fio_entities::prop::RED_BARREL {
            true => None,
            false => tint.map(fio_entities::prop::barrel_paint),
        };
    }
    let tint = tint.map(key_bits);
    let one_sided = one_sided(props);
    let Some(texture) = props.get("texture").filter(|v| v.truthy()) else {
        return Some(ModelRecipe {
            path,
            editor: false,
            texture: None,
            colour: None,
            tint,
            one_sided,
        });
    };
    let colour = match props.get("color") {
        None => [0.8, 0.8, 0.8],
        v => index_floats::<3>(v).unwrap_or([0.8, 0.8, 0.8]),
    };
    Some(ModelRecipe {
        path,
        editor: false,
        texture: Some(py_str(texture)),
        colour: Some(key_bits(colour)),
        tint,
        one_sided,
    })
}

/// A PyGLM `mat4`: four `vec4` columns of `float32`.
type Mat4 = [[f32; 4]; 4];

const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// `glm::rotate(m, angle, axis)` (GLM `matrix_transform.inl`), in `float`.
fn glm_rotate(m: &Mat4, angle: f32, v: [f32; 3]) -> Mat4 {
    let c = det::cos(angle);
    let s = det::sin(angle);
    let inv = 1.0f32 / (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let axis = [v[0] * inv, v[1] * inv, v[2] * inv];
    let k = 1.0f32 - c;
    let temp = [k * axis[0], k * axis[1], k * axis[2]];
    let rot = [
        [
            c + temp[0] * axis[0],
            temp[0] * axis[1] + s * axis[2],
            temp[0] * axis[2] - s * axis[1],
        ],
        [
            temp[1] * axis[0] - s * axis[2],
            c + temp[1] * axis[1],
            temp[1] * axis[2] + s * axis[0],
        ],
        [
            temp[2] * axis[0] + s * axis[1],
            temp[2] * axis[1] - s * axis[0],
            c + temp[2] * axis[2],
        ],
    ];
    let mut out = *m;
    for (col, r) in rot.iter().enumerate() {
        for row in 0..4 {
            out[col][row] = m[0][row] * r[0] + m[1][row] * r[1] + m[2][row] * r[2];
        }
    }
    out
}

/// `glm::scale(m, v)`.
fn glm_scale(m: &Mat4, v: [f32; 3]) -> Mat4 {
    let mut out = *m;
    for col in 0..3 {
        for row in 0..4 {
            out[col][row] = m[col][row] * v[col];
        }
    }
    out
}

/// Runtime model state that is not a property (`Prop._rotate_angle`,
/// `Prop._rotate_axis`): the Rotate animation's turn, degrees, about one of
/// the model's own axes (`engine/model_rotate.py::axis_vector`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelTurn {
    pub angle: f64,
    pub axis: u8,
}

/// `model_base_matrix` of a row with a model: `_model_transform_columns`
/// flattened column-major, its fourth row `(0, 0, 0, 1)`.
pub fn model_matrix(class: &ClassFacts, props: &Map, turn: ModelTurn) -> [f32; 16] {
    let mat = model_mat4(class, props, turn).unwrap_or(IDENTITY);
    let mut out = [0.0f32; 16];
    for col in 0..4 {
        out[col * 4] = mat[col][0];
        out[col * 4 + 1] = mat[col][1];
        out[col * 4 + 2] = mat[col][2];
    }
    out[15] = 1.0;
    out
}

/// `entity_table._turnable_scale`: the model's scale as three floats when
/// its matrices are its `rotation` and that scale alone; `None` for an
/// editor model, a model turned by Rotate, or a scale that cannot be
/// inverted.
pub fn turnable_scale(class: &ClassFacts, props: &Map, turn: ModelTurn) -> Option<[f64; 3]> {
    if class.is(isa::EDITOR_MODEL) || turn.angle != 0.0 {
        return None;
    }
    let scale = match props.get("scale") {
        None => [1.0; 3],
        Some(Value::Int(i)) => [*i as f64; 3],
        Some(Value::Float(f)) => [*f; 3],
        Some(Value::Bool(b)) => [f64::from(u8::from(*b)); 3],
        Some(Value::Array(items)) if items.len() >= 3 => {
            let mut out = [0.0; 3];
            for (slot, item) in out.iter_mut().zip(items) {
                *slot = fio_geometry::py::num(item)?;
            }
            out
        }
        Some(_) => return None,
    };
    scale
        .iter()
        .all(|v| v.abs() > 1e-9 && v.is_finite())
        .then_some(scale)
}

/// `logic_render._model_matrices` for one body: the model matrix of a
/// model scaled by `scale` and turned by the unit quaternion `q`
/// (`qmat(q) . S`, column-major, no translation).
pub fn body_matrix(q: [f64; 4], scale: [f64; 3]) -> [f32; 16] {
    let scale = scale.map(|v| if v.abs() > 1e-9 { v } else { 1.0 });
    let [w, x, y, z] = q;
    let rot = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - w * z),
            2.0 * (x * z + w * y),
        ],
        [
            2.0 * (x * y + w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - w * x),
        ],
        [
            2.0 * (x * z - w * y),
            2.0 * (y * z + w * x),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    let mut out = [0.0f32; 16];
    for col in 0..3 {
        for row in 0..3 {
            out[4 * col + row] = (rot[row][col] * scale[col]) as f32;
        }
    }
    out[15] = 1.0;
    out
}

/// A model matrix turned on by the unit quaternion `q`.
pub fn turned_on(q: [f64; 4], m: [f32; 16]) -> [f32; 16] {
    if q == [1.0, 0.0, 0.0, 0.0] {
        return m;
    }
    let r = body_matrix(q, [1.0; 3]);
    let mut out = m;
    for col in 0..3 {
        for row in 0..3 {
            out[4 * col + row] = (0..3).map(|k| r[4 * k + row] * m[4 * col + k]).sum();
        }
    }
    out
}

/// The `try` block of `_model_transform_columns`; `None` where it raises.
fn model_mat4(class: &ClassFacts, props: &Map, turn: ModelTurn) -> Option<Mat4> {
    let (rot, scale): ([f64; 3], [f64; 3]) = if class.is(isa::EDITOR_MODEL) {
        // entity_models.model_rotation / model_scale for an editor model.
        let heading = 90.0 + float_of(props.get("angle").or(Some(&Value::Float(0.0))))?;
        let yaw = heading.to_radians_py();
        let fit = 1.0 / (det::cos(yaw).abs() + det::sin(yaw).abs());
        ([0.0, heading, 0.0], [fit, 1.0, fit])
    } else {
        let scale = match props.get("scale") {
            None => [1.0; 3],
            Some(Value::Int(i)) => [*i as f64; 3],
            Some(Value::Float(f)) => [*f; 3],
            Some(Value::Bool(b)) => [f64::from(u8::from(*b)); 3],
            // `glm.vec3(*scale_vec)`: three numbers.
            Some(Value::Array(items)) if items.len() == 3 => {
                let mut out = [0.0; 3];
                for (slot, item) in out.iter_mut().zip(items) {
                    *slot = fio_geometry::py::num(item)?;
                }
                out
            }
            Some(_) => return None,
        };
        let rot = match props.get("rotation") {
            None => [0.0; 3],
            rot => index_floats::<3>(rot)?,
        };
        (rot, scale)
    };
    let mut mat = glm_rotate(&IDENTITY, rot[1].to_radians_py() as f32, [0.0, 1.0, 0.0]);
    mat = glm_rotate(&mat, rot[0].to_radians_py() as f32, [1.0, 0.0, 0.0]);
    mat = glm_rotate(&mat, rot[2].to_radians_py() as f32, [0.0, 0.0, 1.0]);
    if turn.angle != 0.0 {
        let mut axis = [0.0f32; 3];
        axis[usize::from(turn.axis.min(2))] = 1.0;
        mat = glm_rotate(&mat, turn.angle.to_radians_py() as f32, axis);
    }
    Some(glm_scale(&mat, scale.map(|v| v as f32)))
}

/// `glm.radians(x)` / `math.radians(x)` on a Python float: `x * (pi / 180)`.
trait RadiansPy {
    fn to_radians_py(self) -> f64;
}

impl RadiansPy for f64 {
    #[inline]
    fn to_radians_py(self) -> f64 {
        self * (std::f64::consts::PI / 180.0)
    }
}

// -- light offsets ------------------------------------------------------------

/// `DECAL_LIGHT_STANDOFF`.
const DECAL_LIGHT_STANDOFF: f64 = 1.0;

/// Where a row's light stands relative to its entity (`light_offset`), for
/// the rows that have one: a LightVolume's `source_offset`, an emissive
/// decal's standoff from its face. `None` for every other row.
pub fn light_offset(class: &ClassFacts, bits: u16, props: &Map) -> Option<[f64; 3]> {
    if class.is(isa::LIGHT_VOLUME) && bits & ENT_LIGHT != 0 {
        // LightVolume._vec3(props.get('source_offset'), (0, 0, 0))
        let offset = match props.get("source_offset") {
            Some(Value::Array(items)) if items.len() >= 3 => {
                let mut out = [0.0; 3];
                let mut ok = true;
                for (i, item) in items.iter().enumerate() {
                    // every element is converted before the slice
                    match py_float(item) {
                        Some(v) if i < 3 => out[i] = v,
                        Some(_) => {}
                        None => ok = false,
                    }
                }
                if ok && out.iter().all(|v| v.is_finite()) {
                    out
                } else {
                    [0.0; 3]
                }
            }
            _ => [0.0; 3],
        };
        return Some(offset);
    }
    if bits & (ENT_LIGHT | ENT_EFFECT) == ENT_LIGHT && is_emissive_decal(props) {
        let light_float = |key: &str, default: f64| float_property(props, key, default);
        let intensity = py_max(0.0, light_float("emissive_intensity", 1.0));
        let radius = py_max(0.01, light_float("emissive_radius", 256.0));
        let yaw = light_float("yaw", 0.0).to_radians_py();
        let pitch = light_float("pitch", -90.0).to_radians_py();
        let throw = [
            det::cos(pitch) * det::cos(yaw),
            det::sin(pitch),
            -det::cos(pitch) * det::sin(yaw),
        ];
        let offset = throw.map(|axis| -DECAL_LIGHT_STANDOFF * axis);
        if offset.iter().all(|v| v.is_finite()) && intensity.is_finite() && radius.is_finite() {
            return Some(offset);
        }
        return Some([0.0; 3]);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The person on a Player Start has the colour of the side it is for.
    #[test]
    fn a_start_shows_its_team() {
        let of = |team: &str| start_picture(&obj(&[(START_TEAM, Value::Str(team.into()))]));
        assert_eq!(start_picture(&Map::new()), EDITOR_MODEL_PICTURE);
        assert_eq!(of("any"), EDITOR_MODEL_PICTURE);
        assert!(of("red").ends_with("_red.png"));
        assert!(of("blue").ends_with("_blue.png"));
        assert_eq!((of("orange"), of("avocado")), (of("red"), of("blue")));
    }

    /// Only where it is asked for, and not of a model its scale turns inside
    /// out: what one sees of that are its back faces.
    #[test]
    fn back_faces_are_hidden_where_asked() {
        assert!(!one_sided(&Map::new()));
        let asked = |scale: [f64; 3]| {
            let scale = Value::Array(scale.map(Value::Float).to_vec());
            one_sided(&obj(&[
                ("hide_back_faces", Value::Bool(true)),
                ("scale", scale),
            ]))
        };
        assert!(asked([1.0; 3]) && asked([2.0, 1.0, 3.0]));
        assert!(!asked([-1.0, 1.0, 1.0]) && !asked([-1.0; 3]));
        assert!(asked([-1.0, 1.0, -1.0]), "turned round twice");
        let whole = |scale: f64| {
            obj(&[
                ("hide_back_faces", Value::Bool(true)),
                ("scale", Value::Float(scale)),
            ])
        };
        assert!(one_sided(&whole(2.0)) && !one_sided(&whole(-2.0)));
        assert!(!one_sided(&obj(&[("hide_back_faces", Value::Bool(false))])));
    }

    fn obj(pairs: &[(&str, Value)]) -> Map {
        let mut m = Map::new();
        for (k, v) in pairs {
            m.insert(*k, v.clone());
        }
        m
    }

    fn s(text: &str) -> Value {
        Value::Str(text.into())
    }

    fn class(name: &str, bits: u16) -> ClassFacts {
        ClassFacts {
            name: name.into(),
            isa: bits,
        }
    }

    /// The owner's rule: nothing a map's wiring is made of is seen in Play,
    /// whatever picture or model it is given; the editor shows it always.
    #[test]
    fn a_relay_a_gate_and_a_timer_are_never_seen_in_play() {
        let registry = Registry::core(fio_entities::EntityEnv::default());
        for kind in ["logicrelay", "logicgate", "logictimer"] {
            for props in [
                obj(&[]),
                obj(&[
                    ("render_mode", s("billboard")),
                    ("sprite_path", s("assets/sprites/pickup.png")),
                ]),
                obj(&[
                    ("render_mode", s("model")),
                    ("model_path", s("assets/models/Oil_Drum.obj")),
                ]),
            ] {
                let class = class_of(&registry, kind, &props);
                assert!(
                    class.is(isa::LOGIC_RELAY | isa::LOGIC_GATE | isa::LOGIC_TIMER),
                    "{kind}"
                );
                let bits = class_bits(&class, &props);
                assert_eq!(render_kind(bits, false, false), 0, "{kind} in Play");
                assert_eq!(
                    render_kind(bits, false, true),
                    KIND_SPRITE,
                    "{kind} in the editor"
                );
            }
        }
        // What is meant to be seen in Play still is.
        for kind in ["monster", "levelchanger"] {
            let class = class_of(&registry, kind, &obj(&[]));
            assert_eq!(
                render_kind(class_bits(&class, &obj(&[])), false, false),
                KIND_SPRITE,
                "{kind}"
            );
        }
    }

    /// Who draws an entity: the model pass, the sprite pass, or nobody.
    #[test]
    fn an_entity_is_drawn_by_one_pass_or_none() {
        let model = ENT_HAS_MODEL | ENT_MODE_MODEL;
        let billboard = ENT_MODE_BILLBOARD | ENT_HAS_SPRITE;
        for (what, bits, play, edit) in [
            ("a plain entity", 0, 0, KIND_SPRITE),
            ("one with a picture", billboard, KIND_SPRITE, KIND_SPRITE),
            (
                "one to be a picture, with none",
                ENT_MODE_BILLBOARD,
                0,
                KIND_SPRITE,
            ),
            ("one with a model", model, KIND_MODEL, KIND_MODEL),
            (
                "a prop with a model",
                ENT_PROP | model,
                KIND_MODEL,
                KIND_MODEL,
            ),
            (
                "a prop with a picture",
                ENT_PROP | billboard,
                KIND_SPRITE,
                KIND_SPRITE,
            ),
            ("a prop with neither", ENT_PROP, 0, 0),
            ("a path node", ENT_SKIP | model, 0, 0),
            ("an effect", ENT_EFFECT | billboard, 0, 0),
            (
                "a monster or a portal",
                ENT_ALWAYS_SPRITE | model,
                KIND_SPRITE,
                KIND_SPRITE,
            ),
            (
                "a world changer",
                ENT_ENTITY_SPRITE,
                KIND_SPRITE,
                KIND_SPRITE,
            ),
            (
                "the editor's own model",
                ENT_EDITOR_MODEL | model,
                0,
                KIND_MODEL,
            ),
        ] {
            assert_eq!(render_kind(bits, false, false), play, "{what} in Play");
            assert_eq!(render_kind(bits, false, true), edit, "{what} in the editor");
        }
        // Hidden, a model is nowhere, in the editor either.
        assert_eq!(render_kind(model, true, true), 0);
        assert_eq!(render_kind(ENT_PROP | model, true, true), 0);
        // Whatever an entity is, no two passes draw it.
        for bits in 0..=u16::MAX {
            for (hidden, show) in [(false, false), (false, true), (true, false), (true, true)] {
                assert!(
                    render_kind(bits & CLASSIFY_BITS, hidden, show) < 3,
                    "{bits:#x}"
                );
            }
        }
    }

    #[test]
    fn asset_paths_split_like_os_path() {
        assert_eq!(
            split_asset_path("assets/sprites/bluekey.png"),
            ("bluekey.png".into(), "sprites".into())
        );
        assert_eq!(
            split_asset_path("plugins/bigworld/assets/x.png"),
            ("x.png".into(), "plugins/bigworld/assets".into())
        );
        assert_eq!(split_asset_path("x.png"), ("x.png".into(), String::new()));
        assert_eq!(split_path("/x.png"), ("x.png", "/"));
    }

    /// Rust only: a monster is lit by the world unless it says otherwise, and
    /// nothing else asks for that.
    #[test]
    fn a_monster_may_be_bright() {
        let bright = |name: &str, is: u16, v: Option<Value>| {
            let own: Vec<_> = v.into_iter().map(|v| ("lit_by_world", v)).collect();
            class_bits(&class(name, is), &obj(&own)) & ENT_BRIGHT != 0
        };
        assert!(!bright("Monster", isa::MONSTER, None));
        assert!(!bright("Monster", isa::MONSTER, Some(Value::Bool(true))));
        assert!(bright("Monster", isa::MONSTER, Some(Value::Bool(false))));
        assert!(!bright("Prop", isa::PROP, Some(Value::Bool(false))));
    }

    /// Rust only: `helmet` and `tint` add to a human's recipe, and change
    /// nothing about one without them or one they do not apply to.
    #[test]
    fn a_human_wears_what_it_is_given() {
        let recipe =
            |p: &[(&str, Value)]| monster_sprite_candidates(&obj(p), MonsterState::Live, Some(3));
        let plain = recipe(&[("variant", s("hazmat"))]);
        assert_eq!(plain[0].0, "msprite_human_hazmat_idle__rotation_3");
        // His own hood, never off, and never the soldier's helmet.
        for h in ["variant2", "<None>", "variant1", "hat"] {
            assert_eq!(recipe(&[("variant", s("hazmat")), ("helmet", s(h))]), plain);
        }
        // The Brute comes bareheaded; a helmet is his to choose.
        let brute = |h: &[(&str, Value)]| {
            recipe(&[&[("variant", s("variant1"))], h].concat())[0]
                .2
                .clone()
        };
        assert_eq!(brute(&[]), "sprites/monsters/human/variant1");
        assert_eq!(
            brute(&[("helmet", s("variant2"))]),
            "sprites/monsters/human/variant1/helmet_variant2"
        );
        assert_eq!(
            recipe(&[("helmet", s("variant2"))])[0].2,
            "sprites/monsters/human/helmet_variant2"
        );
        let rgb = Value::Array([200, 20, 255].map(|v| Value::Int(v)).to_vec());
        let red = recipe(&[("variant", s("<None>")), ("tint", rgb.clone())]);
        assert_eq!(
            tint_of_key(&red[0].0),
            Some([200.0 / 255.0, 20.0 / 255.0, 1.0])
        );
        let suit = recipe(&[("variant", s("hazmat")), ("tint", rgb.clone())]);
        assert_eq!(suit[0].2, "sprites/monsters/human/hazmat/white");
        assert_eq!(plain[0].2, "sprites/monsters/human/hazmat");
        assert!(tint_of_key(&suit[0].0).is_some() && tint_of_key(&plain[0].0).is_none());
        // The Brute has nothing that takes one.
        let brown = recipe(&[("variant", s("variant1")), ("tint", rgb.clone())]);
        assert_eq!(tint_of_key(&brown[0].0), None);
        let flying =
            |more: &[(&str, Value)]| recipe(&[&[("monster_type", s("flying"))], more].concat());
        assert_eq!(flying(&[("helmet", s("variant2"))]), flying(&[]));
        let red = flying(&[("tint", rgb)]);
        assert_eq!(red[0].2, flying(&[])[0].2);
        assert_eq!(
            tint_of_key(&red[0].0),
            Some([200.0 / 255.0, 20.0 / 255.0, 1.0])
        );
    }

    #[test]
    fn rotation_filename_replaces_a_view_suffix() {
        assert_eq!(rotation_filename("idle.png", 3), "idle_3.png");
        assert_eq!(rotation_filename("idle_7.png", 3), "idle_3.png");
        assert_eq!(rotation_filename("idle", 8), "idle_8");
    }

    /// The recipes of `_sprite_recipe`, as the oracle's intern tables list
    /// them for `_SHOWCASE.json`'s variant monsters.
    #[test]
    fn monster_recipes_follow_variant_and_rotation() {
        let props = obj(&[("monster_type", s("human")), ("variant", s("variant1"))]);
        let idle = monster_sprite_candidates(&props, MonsterState::Live, None);
        assert_eq!(
            idle,
            vec![
                (
                    "msprite_human_variant1_idle_".into(),
                    "idle.png".into(),
                    "sprites/monsters/human/variant1".into(),
                    true
                ),
                (
                    "msprite_human_variant1_idle_".into(),
                    "idle.png".into(),
                    "sprites/monsters/human".into(),
                    true
                ),
            ]
        );
        let shoot = monster_sprite_candidates(&props, MonsterState::Shooting, Some(2));
        assert_eq!(shoot.len(), 8);
        assert_eq!(shoot[0].0, "msprite_human_variant1_shoot__rotation_2");
        assert_eq!(shoot[0].1, "shoot_2.png");
        assert_eq!(shoot[2].1, "idle_2.png");
        assert_eq!(shoot[4].1, "shoot.png");
        let dead = monster_sprite_candidates(&props, MonsterState::Dead, Some(2));
        assert_eq!(dead.len(), 4);
        assert_eq!(dead[0].0, "msprite_human_variant1_dead_");
        // The Angel's is one picture, whichever way it looks.
        let props = obj(&[("monster_type", s("flying")), ("variant", s("angel"))]);
        for (state, name) in [
            (MonsterState::Shooting, "fly_1.png"),
            (MonsterState::Dead, "fly_dead.png"),
        ] {
            let first = &monster_sprite_candidates(&props, state, Some(2))[0];
            assert_eq!(
                (&*first.1, &*first.2),
                (name, "sprites/monsters/flying/angel")
            );
        }
        let plain = monster_sprite_candidates(&Map::new(), MonsterState::Live, Some(1));
        assert_eq!(
            plain,
            vec![
                (
                    "msprite_human_<None>_idle__rotation_1".into(),
                    "idle_1.png".into(),
                    "sprites/monsters/human".into(),
                    true
                ),
                (
                    "msprite_human_<None>_idle__rotation_1".into(),
                    "idle.png".into(),
                    "sprites/monsters/human".into(),
                    true
                ),
            ]
        );
    }

    #[test]
    fn billboard_prop_has_its_sprite_then_the_class_sprite() {
        let prop = class("prop_physics", isa::PROP);
        let props = obj(&[
            ("render_mode", s("billboard")),
            ("sprite_path", s("assets/sprites/bluekey.png")),
        ]);
        assert_eq!(
            sprite_candidates(&prop, &props).unwrap(),
            vec![
                (
                    "propsprite__assets__sprites__bluekey_png".into(),
                    "bluekey.png".into(),
                    "sprites".into(),
                    true
                ),
                (
                    "prop_physics".into(),
                    "bluekey.png".into(),
                    "sprites".into(),
                    true
                ),
            ]
        );
        assert_eq!(
            class_bits(&prop, &props),
            ENT_HAS_SPRITE | ENT_MODE_BILLBOARD | ENT_PROP
        );
        let light = class("Light", isa::LIGHT);
        assert_eq!(
            sprite_candidates(&light, &Map::new()).unwrap(),
            vec![("Light".into(), "light.png".into(), "sprites".into(), true)]
        );
        assert_eq!(class_bits(&light, &Map::new()), ENT_MODE_MODEL | ENT_LIGHT);
        assert!(sprite_candidates(&class("PlayerStart", isa::EDITOR_MODEL), &Map::new()).is_none());
    }

    #[test]
    fn weapon_icon_needs_the_shipped_sprite() {
        let mut props = obj(&[
            ("collect_enabled", Value::Bool(true)),
            ("render_mode", s("billboard")),
            ("collect_type", s("item")),
            ("collect_item", s("gun2")),
            ("sprite_path", s("assets/sprites/gun2.png")),
        ]);
        assert_eq!(icon_of(&props), Some(1));
        props.insert("sprite_path", s("assets/sprites/mine.png"));
        assert_eq!(icon_of(&props), None);
    }

    /// Key_Test's PlayerStart (angle 270) as the oracle publishes it.
    #[test]
    fn editor_model_matrix_matches_pyglm() {
        let start = class("PlayerStart", isa::EDITOR_MODEL);
        let props = obj(&[("angle", Value::Float(270.0))]);
        let m = model_matrix(&start, &props, ModelTurn::default());
        let expect: [f32; 16] = [
            1.0,
            0.0,
            -1.7484555314695172e-07,
            0.0,
            0.0,
            1.0,
            0.0,
            0.0,
            1.7484555314695172e-07,
            0.0,
            1.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ];
        assert_eq!(m.map(f32::to_bits), expect.map(f32::to_bits));
    }

    #[test]
    fn tint_reads_0_255_and_drops_white() {
        let tinted = obj(&[(
            "tint",
            Value::Array(vec![Value::Int(255), Value::Int(0), Value::Int(0)]),
        )]);
        assert_eq!(model_tint(&tinted), Some([1.0, 0.0, 0.0]));
        let white = obj(&[(
            "tint",
            Value::Array(vec![Value::Int(1), Value::Int(1), Value::Int(1)]),
        )]);
        assert_eq!(model_tint(&white), None);
        assert_eq!(model_tint(&Map::new()), None);
    }

    #[test]
    fn emissive_decal_light_stands_off_its_face() {
        let decal = class("Decal", 0);
        let props = obj(&[("type", s("decal")), ("emissive", Value::Bool(true))]);
        let bits = class_bits(&decal, &props);
        assert_eq!(bits & ENT_LIGHT, ENT_LIGHT);
        // pitch -90: thrown straight down, so the light stands 1 above.
        let offset = light_offset(&decal, bits, &props).unwrap();
        assert_eq!(offset[1], 1.0);
        assert!(light_offset(&class("Light", isa::LIGHT), ENT_LIGHT, &Map::new()).is_none());
    }
}

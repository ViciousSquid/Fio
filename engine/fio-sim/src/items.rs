//! Item definitions: what a pickup gives and what the player holds.
//!
//! Python reference: `engine/items.py` (`DEFAULT_DEFINITIONS`,
//! `compile_definition`, `ItemRegistry`, `ItemDefinitions.load` /
//! `registry`). Five stable slots (`gun1`, `gun2`, `gun3`, `custom1`,
//! `custom2`); the two custom slots may be redefined by the map's top-level
//! `items`. A definition that does not validate does not compile: its id
//! resolves to `None` and its error is kept.
//!
//! The registry is compiled once at Play start; nothing reads the authoring
//! form during play, and an item is addressed by its slot index.

use fio_ai::constants::{
    bite_reach, monster_shoot_sound, BITE_DAMAGE, BITE_INTERVAL, BITE_SOUND, MONSTER_PROJECTILE_MAX_DIST, MONSTER_PROJECTILE_SPEED, PISTOL_DAMAGE,
};
use fio_json::{Map, Value};

/// `ITEM_IDS`, in slot order (number keys 1-5).
pub const ITEM_IDS: [&str; 5] = ["gun1", "gun2", "gun3", "custom1", "custom2"];
/// `CUSTOM_ITEM_IDS`.
pub const CUSTOM_ITEM_IDS: [&str; 2] = ["custom1", "custom2"];
/// `MAX_PROJECTILE_SPEED`.
pub const MAX_PROJECTILE_SPEED: f64 = 100000.0;
/// `MAX_SPLASH_RADIUS`.
pub const MAX_SPLASH_RADIUS: f64 = 4096.0;

/// `WeaponSpec.mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    None,
    Hitscan,
    Projectile,
    Melee,
}

/// `WeaponSpec`.
#[derive(Clone, Debug, PartialEq)]
pub struct WeaponSpec {
    pub mode: Mode,
    pub damage: i64,
    pub range: f64,
    pub cooldown: f64,
    pub pellets: i64,
    pub spread: f64,
    /// All the pellets that hit somebody are one blow, those that pass beside
    /// a monster's body go by, and the pattern is turned from shot to shot:
    /// the shotgun's. One's own weapons strike once
    /// a pellet, always in the same pattern.
    pub as_one: bool,
    pub ammo: i64,
    pub ammo_per_shot: i64,
    /// It shoots rockets, which are counted apart from other ammunition.
    pub rockets: bool,
    pub sound: String,
    pub noise: f64,
    pub muzzle_flash: String,
    pub projectile_speed: f64,
    pub splash_damage: i64,
    pub splash_radius: f64,
    pub splash_force: f64,
    pub light_radius: f64,
    pub light_intensity: f64,
    pub light_colour: [i64; 3],
}

impl WeaponSpec {
    /// `fires`.
    pub fn fires(&self) -> bool {
        self.mode != Mode::None
    }
}

/// `PickupSpec.effect`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Health,
    Ammo,
    /// For what shoots rockets (Rust only).
    Rockets,
    Armor,
    Weapon,
    Key,
}

/// `PickupSpec`.
#[derive(Clone, Debug, PartialEq)]
pub struct PickupSpec {
    /// `activation == 'use'` (else walked over).
    pub by_use: bool,
    pub effect: Effect,
    pub amount: i64,
    pub item_id: String,
    pub key_name: String,
    pub respawns: bool,
    pub respawn_time: f64,
}

/// `Item`.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Slot index into [`ITEM_IDS`].
    pub slot: usize,
    pub name: String,
    pub world_sprite: String,
    pub hud_sprite: String,
    pub hud_align: String,
    pub hud_height: f64,
    /// A weapon item's behaviour, or
    pub weapon: Option<WeaponSpec>,
    /// a pickup item's (exactly one of the two is set).
    pub pickup: Option<PickupSpec>,
}

impl Item {
    pub fn id(&self) -> &'static str {
        ITEM_IDS[self.slot]
    }
}

/// The slot of an item id.
pub fn slot_of(id: &str) -> Option<usize> {
    ITEM_IDS.iter().position(|i| *i == id)
}

fn default_weapon() -> WeaponSpec {
    WeaponSpec {
        mode: Mode::None,
        damage: 0,
        range: 10000.0,
        cooldown: 0.0,
        pellets: 1,
        spread: 0.0,
        as_one: false,
        ammo: 0,
        ammo_per_shot: 0,
        rockets: false,
        sound: String::new(),
        noise: 0.0,
        muzzle_flash: String::new(),
        projectile_speed: 900.0,
        splash_damage: 0,
        splash_radius: 0.0,
        splash_force: 0.0,
        light_radius: 0.0,
        light_intensity: 0.0,
        light_colour: [255, 255, 255],
    }
}

/// What a player who is a flyer shoots from its mouth ([`crate::character`]):
/// the pistol of those who fly (owner), as hard, as often and never used up,
/// but a ball as slow as a flying monster's.
pub fn mouth() -> &'static WeaponSpec {
    static MOUTH: std::sync::OnceLock<WeaponSpec> = std::sync::OnceLock::new();
    MOUTH.get_or_init(|| WeaponSpec {
        mode: Mode::Projectile,
        damage: PISTOL_DAMAGE,
        range: MONSTER_PROJECTILE_MAX_DIST,
        cooldown: 0.0,
        sound: monster_shoot_sound("flying").into(),
        noise: 1.0,
        projectile_speed: MONSTER_PROJECTILE_SPEED,
        ..default_weapon()
    })
}

/// What it does to whom it touches: a bite, one a second.
pub fn bite() -> WeaponSpec {
    let mouth = mouth();
    WeaponSpec {
        mode: Mode::Melee,
        damage: BITE_DAMAGE,
        cooldown: BITE_INTERVAL,
        range: bite_reach(0.0),
        sound: BITE_SOUND.into(),
        ..mouth.clone()
    }
}

fn shipped(slot: usize) -> Item {
    let (name, align, height) = match slot {
        0 => ("Pistol", "right", 200.0),
        1 => ("Shotgun", "center", 200.0),
        2 => ("Rocket Launcher", "center", 280.0),
        3 => ("Cigarette", "right", 200.0),
        _ => ("Wine Glass", "left", 220.0),
    };
    let id = ITEM_IDS[slot];
    let mut w = default_weapon();
    match slot {
        0 => {
            w.mode = Mode::Hitscan;
            w.damage = PISTOL_DAMAGE;
            w.sound = "shoot.wav".into();
            w.noise = 1.0;
            w.muzzle_flash = "assets/sprites/gun1HUD_flash.png".into();
        }
        1 => {
            w.mode = Mode::Hitscan;
            (w.damage, w.pellets) = (11, 7);
            (w.spread, w.as_one) = (5.6, true);
            // (Python's is 1. Owner, 2026-12-28.)
            w.cooldown = 0.4;
            w.ammo = 8;
            w.ammo_per_shot = 1;
            w.sound = "shoot2.wav".into();
            w.noise = 1.0;
            w.muzzle_flash = "assets/sprites/gun2HUD_flash.png".into();
        }
        2 => {
            w.mode = Mode::Projectile;
            w.damage = 50;
            w.cooldown = 0.4;
            w.ammo = 10;
            w.ammo_per_shot = 1;
            w.rockets = true;
            w.sound = "RPG.mp3".into();
            w.noise = 1.0;
            w.muzzle_flash = "assets/sprites/gun3HUD_flash.png".into();
            w.projectile_speed = 950.0;
            w.splash_damage = 100;
            // (As far as a barrel's, and with more of a push: 160 and 500
            // hardly showed. Owner, 2026-12-27.)
            w.splash_radius = 300.0;
            w.splash_force = 750.0;
            w.light_radius = 400.0;
            w.light_intensity = 3.0;
            w.light_colour = [255, 170, 80];
        }
        _ => {}
    }
    Item {
        slot,
        name: name.into(),
        world_sprite: format!("assets/sprites/{id}.png"),
        hud_sprite: format!("assets/sprites/{id}HUD.png"),
        hud_align: align.into(),
        hud_height: height,
        weapon: Some(w),
        pickup: None,
    }
}

type Check<T> = Result<T, String>;

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Int(_) | Value::BigInt(_) => "int",
        Value::Float(_) => "float",
        Value::Str(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

fn text(v: Option<&Value>, default: &str, field: &str) -> Check<String> {
    match v {
        None => Ok(default.trim().to_string()),
        Some(Value::Str(s)) => Ok(s.trim().to_string()),
        Some(other) => Err(format!("{field} must be text, not {}", type_name(other))),
    }
}

fn choice(v: Option<&Value>, default: &str, field: &str, choices: &[&str]) -> Check<String> {
    let value = text(v, default, field)?;
    if choices.contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(format!(
            "{field} must be one of {}, not '{value}'",
            choices.join(", ")
        ))
    }
}

/// `_number(value, field, minimum, integer, maximum)` on a present value.
fn number(v: &Value, field: &str, minimum: f64, maximum: Option<f64>) -> Check<f64> {
    let value = match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        _ => return Err(format!("{field} must be a number")),
    };
    if !value.is_finite() {
        return Err(format!("{field} must be finite"));
    }
    if value < minimum {
        return Err(format!("{field} must be at least {minimum}"));
    }
    if maximum.is_some_and(|m| value > m) {
        return Err(format!("{field} must be at most {}", maximum.unwrap()));
    }
    Ok(value)
}

fn whole(v: &Value, field: &str, minimum: f64, maximum: Option<f64>) -> Check<i64> {
    let value = number(v, field, minimum, maximum)?;
    if value != value.trunc() {
        return Err(format!("{field} must be a whole number"));
    }
    Ok(value as i64)
}

fn section<'a>(definition: &'a Map, key: &str, known: &[&str]) -> Check<Option<&'a Map>> {
    match definition.get(key) {
        None => Ok(None),
        Some(Value::Object(m)) => {
            let mut unknown: Vec<&str> = m
                .keys()
                .map(|k| k.as_str())
                .filter(|k| !known.contains(k))
                .collect();
            if !unknown.is_empty() {
                unknown.sort_unstable();
                return Err(format!(
                    "{key} has unknown settings: {}",
                    unknown.join(", ")
                ));
            }
            Ok(Some(m))
        }
        Some(_) => Err(format!("{key} must be an object")),
    }
}

const WEAPON_KEYS: [&str; 13] = [
    "mode",
    "damage",
    "range",
    "cooldown",
    "pellets",
    "spread",
    "ammo",
    "ammo_per_shot",
    "ammo_type",
    "sound",
    "noise",
    "muzzle_flash",
    "projectile_speed",
];
const BUILTIN_WEAPON_KEYS: [&str; 6] = [
    "splash_damage",
    "splash_radius",
    "splash_force",
    "light_radius",
    "light_intensity",
    "light_colour",
];
const PICKUP_KEYS: [&str; 7] = [
    "activation",
    "effect",
    "amount",
    "item_id",
    "key_name",
    "respawns",
    "respawn_time",
];

/// `compile_definition(item_id, definition)`: missing settings take the
/// defaults of an unarmed, display-only item.
pub fn compile_definition(slot: usize, definition: &Map) -> Check<Item> {
    const KNOWN: [&str; 8] = [
        "name",
        "kind",
        "world_sprite",
        "hud_sprite",
        "hud_align",
        "hud_height",
        "weapon",
        "pickup",
    ];
    let mut unknown: Vec<&str> = definition
        .keys()
        .map(|k| k.as_str())
        .filter(|k| !KNOWN.contains(k))
        .collect();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        return Err(format!("unknown settings: {}", unknown.join(", ")));
    }
    let name = text(definition.get("name"), "", "name")?;
    if name.is_empty() {
        return Err("name must not be empty".into());
    }
    let kind = choice(
        definition.get("kind"),
        "weapon",
        "kind",
        &["weapon", "pickup"],
    )?;
    let (mut weapon, mut pickup) = (None, None);
    if kind == "weapon" {
        let builtin = !CUSTOM_ITEM_IDS.contains(&ITEM_IDS[slot]);
        let mut known: Vec<&str> = WEAPON_KEYS.to_vec();
        if builtin {
            known.extend(BUILTIN_WEAPON_KEYS);
        }
        let empty = Map::new();
        let w = section(definition, "weapon", &known)?.unwrap_or(&empty);
        let d = default_weapon();
        let num = |key: &str, default: f64, min: f64, max: Option<f64>| match w.get(key) {
            None => Ok(default),
            Some(v) => number(v, &format!("weapon.{key}"), min, max),
        };
        let int = |key: &str, default: i64, min: f64| match w.get(key) {
            None => Ok(default),
            Some(v) => whole(v, &format!("weapon.{key}"), min, None),
        };
        let mut spec = d.clone();
        if builtin {
            spec.splash_damage = int("splash_damage", 0, 0.0)?;
            spec.splash_radius = num("splash_radius", 0.0, 0.0, Some(MAX_SPLASH_RADIUS))?;
            spec.splash_force = num("splash_force", 0.0, 0.0, None)?;
            spec.light_radius = num("light_radius", 0.0, 0.0, None)?;
            spec.light_intensity = num("light_intensity", 0.0, 0.0, None)?;
            if let Some(v) = w.get("light_colour") {
                let field = "weapon.light_colour";
                let a = v
                    .as_array()
                    .filter(|a| a.len() == 3)
                    .ok_or_else(|| format!("{field} must be three numbers (0-255)"))?;
                for (slot, c) in spec.light_colour.iter_mut().zip(a) {
                    *slot = whole(c, field, 0.0, Some(255.0))?;
                }
            }
        }
        spec.mode = match choice(
            w.get("mode"),
            "none",
            "weapon.mode",
            &["none", "hitscan", "projectile", "melee"],
        )?
        .as_str()
        {
            "hitscan" => Mode::Hitscan,
            "projectile" => Mode::Projectile,
            "melee" => Mode::Melee,
            _ => Mode::None,
        };
        spec.damage = int("damage", d.damage, 0.0)?;
        spec.range = num("range", d.range, 1.0, None)?;
        spec.cooldown = num("cooldown", d.cooldown, 0.0, None)?;
        spec.pellets = int("pellets", d.pellets, 1.0)?;
        spec.spread = num("spread", d.spread, 0.0, None)?;
        spec.ammo = int("ammo", d.ammo, 0.0)?;
        spec.ammo_per_shot = int("ammo_per_shot", d.ammo_per_shot, 0.0)?;
        let of = choice(
            w.get("ammo_type"),
            "ammo",
            "weapon.ammo_type",
            &["ammo", "rockets"],
        )?;
        spec.rockets = of == "rockets";
        spec.sound = text(w.get("sound"), "", "weapon.sound")?;
        spec.noise = num("noise", d.noise, 0.0, None)?;
        spec.muzzle_flash = text(w.get("muzzle_flash"), "", "weapon.muzzle_flash")?;
        spec.projectile_speed = num(
            "projectile_speed",
            d.projectile_speed,
            1.0,
            Some(MAX_PROJECTILE_SPEED),
        )?;
        weapon = Some(spec);
    } else {
        let empty = Map::new();
        let p = section(definition, "pickup", &PICKUP_KEYS)?.unwrap_or(&empty);
        let effect = match choice(
            p.get("effect"),
            "health",
            "pickup.effect",
            &["health", "ammo", "rockets", "armor", "weapon", "key"],
        )?
        .as_str()
        {
            "ammo" => Effect::Ammo,
            "rockets" => Effect::Rockets,
            "armor" => Effect::Armor,
            "weapon" => Effect::Weapon,
            "key" => Effect::Key,
            _ => Effect::Health,
        };
        let item_id = text(p.get("item_id"), "", "pickup.item_id")?;
        if effect == Effect::Weapon && slot_of(&item_id).is_none() {
            return Err(format!(
                "pickup.item_id must name an item ({}), not '{item_id}'",
                ITEM_IDS.join(", ")
            ));
        }
        let key_name = text(p.get("key_name"), "blue_key", "pickup.key_name")?;
        if effect == Effect::Key && key_name.is_empty() {
            return Err("pickup.key_name must not be empty".into());
        }
        let activation = choice(
            p.get("activation"),
            "walk_over",
            "pickup.activation",
            &["walk_over", "use"],
        )?;
        let amount = match p.get("amount") {
            None => 25,
            Some(v) => whole(v, "pickup.amount", 0.0, None)?,
        };
        let respawns = match p.get("respawns") {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err("pickup.respawns must be true or false".into()),
        };
        let respawn_time = match p.get("respawn_time") {
            None => 20.0,
            Some(v) => number(v, "pickup.respawn_time", 0.0, None)?,
        };
        pickup = Some(PickupSpec {
            by_use: activation == "use",
            effect,
            amount,
            item_id,
            key_name,
            respawns,
            respawn_time,
        });
    }
    let hud_height = match definition.get("hud_height") {
        None => 200.0,
        Some(v) => number(v, "hud_height", 1.0, None)?,
    };
    Ok(Item {
        slot,
        name,
        world_sprite: text(definition.get("world_sprite"), "", "world_sprite")?,
        hud_sprite: text(definition.get("hud_sprite"), "", "hud_sprite")?,
        hud_align: choice(
            definition.get("hud_align"),
            "right",
            "hud_align",
            &["right", "center", "left"],
        )?,
        hud_height,
        weapon,
        pickup,
    })
}

/// `complete_definition(item)`: the full authoring definition of an item of
/// a custom slot: every setting present, the section its kind does not use
/// at its defaults.
pub fn complete_definition(item: &Item) -> Map {
    let map = |pairs: Vec<(&str, Value)>| {
        let mut m = Map::new();
        for (k, v) in pairs {
            m.insert(k, v);
        }
        Value::Object(m)
    };
    let s = |t: &str| Value::Str(t.into());
    let w = item.weapon.clone().unwrap_or_else(default_weapon);
    let mode = match w.mode {
        Mode::None => "none",
        Mode::Hitscan => "hitscan",
        Mode::Projectile => "projectile",
        Mode::Melee => "melee",
    };
    let mut weapon = map(vec![
        ("mode", s(mode)),
        ("damage", Value::Int(w.damage)),
        ("range", Value::Float(w.range)),
        ("cooldown", Value::Float(w.cooldown)),
        ("pellets", Value::Int(w.pellets)),
        ("spread", Value::Float(w.spread)),
        ("ammo", Value::Int(w.ammo)),
        ("ammo_per_shot", Value::Int(w.ammo_per_shot)),
        ("sound", s(&w.sound)),
        ("noise", Value::Float(w.noise)),
        ("muzzle_flash", s(&w.muzzle_flash)),
        ("projectile_speed", Value::Float(w.projectile_speed)),
    ]);
    // (Only what Python has not: a definition that uses none of it is its.)
    if w.rockets {
        if let Value::Object(weapon) = &mut weapon {
            weapon.insert("ammo_type", s("rockets"));
        }
    }
    // `_PICKUP_DEFAULTS`.
    let p = item.pickup.clone().unwrap_or_else(|| PickupSpec {
        by_use: false,
        effect: Effect::Health,
        amount: 25,
        item_id: String::new(),
        key_name: "blue_key".into(),
        respawns: false,
        respawn_time: 20.0,
    });
    let effect = match p.effect {
        Effect::Health => "health",
        Effect::Ammo => "ammo",
        Effect::Rockets => "rockets",
        Effect::Armor => "armor",
        Effect::Weapon => "weapon",
        Effect::Key => "key",
    };
    let pickup = map(vec![
        ("activation", s(if p.by_use { "use" } else { "walk_over" })),
        ("effect", s(effect)),
        ("amount", Value::Int(p.amount)),
        ("item_id", s(&p.item_id)),
        ("key_name", s(&p.key_name)),
        ("respawns", Value::Bool(p.respawns)),
        ("respawn_time", Value::Float(p.respawn_time)),
    ]);
    let mut out = Map::new();
    out.insert("name", s(&item.name));
    out.insert("kind", s(if item.pickup.is_some() { "pickup" } else { "weapon" }));
    out.insert("world_sprite", s(&item.world_sprite));
    out.insert("hud_sprite", s(&item.hud_sprite));
    out.insert("hud_align", s(&item.hud_align));
    out.insert("hud_height", Value::Float(item.hud_height));
    out.insert("weapon", weapon);
    out.insert("pickup", pickup);
    out
}

/// `default_definition(item_id)` of a custom slot.
pub fn default_definition(slot: usize) -> Map {
    complete_definition(&shipped(slot))
}

/// `ItemRegistry`: the compiled items of one session, by slot.
#[derive(Clone, Debug)]
pub struct ItemRegistry {
    items: [Option<Item>; 5],
    /// `errors`: slot -> message, for each definition that did not compile.
    pub errors: [Option<String>; 5],
}

impl Default for ItemRegistry {
    /// `DEFAULT_REGISTRY`.
    fn default() -> Self {
        ItemRegistry {
            items: [0, 1, 2, 3, 4].map(|slot| Some(shipped(slot))),
            errors: Default::default(),
        }
    }
}

impl ItemRegistry {
    /// `ItemDefinitions.load(items).registry()`: the shipped definitions,
    /// the custom slots as the map's top-level `items` redefines them.
    pub fn from_level(items: Option<&Value>) -> Self {
        let mut reg = Self::default();
        let Some(Value::Object(items)) = items else {
            return reg;
        };
        for id in CUSTOM_ITEM_IDS {
            let slot = slot_of(id).expect("custom slot");
            if let Some(Value::Object(definition)) = items.get(id) {
                match compile_definition(slot, definition) {
                    Ok(item) => reg.items[slot] = Some(item),
                    Err(e) => {
                        reg.items[slot] = None;
                        reg.errors[slot] = Some(e);
                    }
                }
            }
        }
        reg
    }

    /// `resolve(item_id)`: unknown, or invalid, is `None`.
    pub fn resolve(&self, id: &str) -> Option<&Item> {
        self.items[slot_of(id)?].as_ref()
    }

    pub fn by_slot(&self, slot: usize) -> Option<&Item> {
        self.items.get(slot)?.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(text: &str) -> Map {
        match fio_json::parse(text).unwrap() {
            Value::Object(m) => m,
            _ => panic!("object"),
        }
    }

    /// tests/engine/test_items.py: the shipped pistol and shotgun.
    #[test]
    fn shipped_weapons_are_the_defaults() {
        let reg = ItemRegistry::default();
        let pistol = reg.resolve("gun1").unwrap().weapon.clone().unwrap();
        assert_eq!((pistol.mode, pistol.damage), (Mode::Hitscan, 17));
        assert_eq!((pistol.ammo, pistol.ammo_per_shot), (0, 0));
        assert_eq!(pistol.cooldown, 0.0);
        let shotgun = reg.resolve("gun2").unwrap().weapon.clone().unwrap();
        assert_eq!((shotgun.damage, shotgun.pellets), (11, 7));
        assert_eq!((shotgun.spread, shotgun.cooldown), (5.6, 0.4));
        assert_eq!((shotgun.ammo, shotgun.ammo_per_shot), (8, 1));
        let rocket = reg.resolve("gun3").unwrap().weapon.clone().unwrap();
        assert_eq!((rocket.mode, rocket.cooldown), (Mode::Projectile, 0.4));
        assert_eq!((rocket.splash_damage, rocket.splash_radius), (100, 300.0));
        assert!(!reg
            .resolve("custom1")
            .unwrap()
            .weapon
            .clone()
            .unwrap()
            .fires());
        assert!(reg.resolve("gun9").is_none());
    }

    /// tests/engine/test_items.py: a custom slot redefined as a pickup; an
    /// invalid one resolves to nothing and never stands in as another.
    #[test]
    fn custom_slots_compile_or_resolve_to_nothing() {
        let level = fio_json::parse(
            r#"{"custom1":{"name":"Medkit","kind":"pickup","pickup":{"effect":"health","amount":40,"respawns":true,"respawn_time":5}},
                "custom2":{"name":"Bad","kind":"weapon","weapon":{"mode":"laser"}},
                "gun1":{"name":"Ignored"}}"#,
        )
        .unwrap();
        let reg = ItemRegistry::from_level(Some(&level));
        let medkit = reg.resolve("custom1").unwrap();
        let p = medkit.pickup.as_ref().unwrap();
        assert_eq!((p.effect, p.amount, p.respawns), (Effect::Health, 40, true));
        assert_eq!(p.respawn_time, 5.0);
        assert!(medkit.weapon.is_none());
        assert!(reg.resolve("custom2").is_none());
        assert!(reg.errors[4].as_ref().unwrap().contains("weapon.mode"));
        assert_eq!(reg.resolve("gun1").unwrap().name, "Pistol");
    }

    /// Python's `default_definition('custom1')` / `('custom2')`, and a
    /// pickup's whole definition compiled back to itself.
    #[test]
    fn complete_definitions_are_pythons() {
        let tail = r#""weapon": {"mode": "none", "damage": 0, "range": 10000.0, "cooldown": 0.0, "pellets": 1, "spread": 0.0, "ammo": 0, "ammo_per_shot": 0, "sound": "", "noise": 0.0, "muzzle_flash": "", "projectile_speed": 900.0}, "pickup": {"activation": "walk_over", "effect": "health", "amount": 25, "item_id": "", "key_name": "blue_key", "respawns": false, "respawn_time": 20.0}}"#;
        let one = format!(r#"{{"name": "Cigarette", "kind": "weapon", "world_sprite": "assets/sprites/custom1.png", "hud_sprite": "assets/sprites/custom1HUD.png", "hud_align": "right", "hud_height": 200.0, {tail}"#);
        let two = format!(r#"{{"name": "Wine Glass", "kind": "weapon", "world_sprite": "assets/sprites/custom2.png", "hud_sprite": "assets/sprites/custom2HUD.png", "hud_align": "left", "hud_height": 220.0, {tail}"#);
        assert_eq!(default_definition(3), obj(&one));
        assert_eq!(default_definition(4), obj(&two));
        let kit = compile_definition(3, &obj(r#"{"name":"Kit","kind":"pickup","pickup":{"effect":"armor","amount":7}}"#)).unwrap();
        assert_eq!(compile_definition(3, &complete_definition(&kit)).unwrap(), kit);
    }

    /// One's own weapon may shoot rockets, and a pickup bring them; only
    /// then does the definition say so.
    #[test]
    fn an_item_of_ones_own_may_be_for_rockets() {
        let tube = compile_definition(3, &obj(r#"{"name":"Tube","weapon":{"mode":"projectile","ammo":4,"ammo_per_shot":1,"ammo_type":"rockets"}}"#)).unwrap();
        assert!(tube.weapon.as_ref().unwrap().rockets);
        assert_eq!(compile_definition(3, &complete_definition(&tube)).unwrap(), tube);
        let crate_ = compile_definition(4, &obj(r#"{"name":"Crate","kind":"pickup","pickup":{"effect":"rockets","amount":6}}"#)).unwrap();
        assert_eq!(crate_.pickup.unwrap().effect, Effect::Rockets);
        let e = compile_definition(3, &obj(r#"{"name":"X","weapon":{"ammo_type":"arrows"}}"#));
        assert!(e.unwrap_err().contains("weapon.ammo_type must be one of ammo, rockets"));
    }

    #[test]
    fn validation_names_the_first_thing_wrong() {
        let e = compile_definition(3, &obj(r#"{"name":"X","weapon":{"splash_radius":3}}"#));
        assert_eq!(e.unwrap_err(), "weapon has unknown settings: splash_radius");
        let e = compile_definition(3, &obj(r#"{"name":" "}"#));
        assert_eq!(e.unwrap_err(), "name must not be empty");
        let e = compile_definition(
            3,
            &obj(r#"{"name":"K","kind":"pickup","pickup":{"effect":"weapon","item_id":"gun7"}}"#),
        );
        assert!(e
            .unwrap_err()
            .starts_with("pickup.item_id must name an item"));
        let ok = compile_definition(3, &obj(r#"{"name":"W","weapon":{"pellets":3.0}}"#)).unwrap();
        assert_eq!(ok.weapon.unwrap().pellets, 3);
    }
}

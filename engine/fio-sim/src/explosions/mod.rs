//! Explosions: explosive Props (barrels), Effect explosions and the blasts
//! of projectiles.
//!
//! Python reference: `engine/explosions.py` -- the settings readers
//! (`_flag`, `returns_after_explosion`, `explosion_volume`,
//! `explosion_shake`, `blast_settings`, `blast_centre`, `_number`,
//! `_setting`, `wreck_of`, `fuse_of`, `is_explosive`, `_turn`), the Effects
//! a barrel and a projectile spawn (`barrel_effect`, `projectile_effect`),
//! `explode_effect`, `preview_explosion`, `finish_explosions`,
//! `shake_for_explosion`, `queue_explosion_sound`, and `ExplosionRuntime`
//! ([`Explosions`], `runtime.rs`); with `engine/effect_table.py`'s
//! `EffectStore` (`effects.rs`) and `engine/shake.py` (`feedback.rs`).
//!
//! Callers, as Python's: the hitscan, the projectiles and their blasts
//! (`crate::combat`: `logic_combat.py`'s `_fire_rays`, `_jolt`,
//! `_update_monster_projectiles_scalar`, `_sweep_projectile`,
//! `_spend_armed`, `_set_off_blasts`), a monster's hitscan
//! (`crate::monsters`: `MonsterAI._shot_hits_barrel`), the I/O inputs
//! Effect `Explode`, Prop `Explode` / `Damage` (`editor/io_handlers.py`:
//! taken by the I/O host, which has no physics world; the chain of
//! connections they are in is held up until [`Explosions::run_requests`],
//! as the phase that delivered them ends, has run them and what follows),
//! and the tick
//! (`LogicThread._tick`'s `finish_explosions` before the play tick,
//! `explosion_runtime.update()` after the projectiles).
//!
//! ## Physics
//!
//! Every push of a physics body goes through one seam,
//! [`seam::BlastPush`], implemented on `crate::props::PropPhysics`. A
//! barrel's hard knocks (`impact_damage`) are heard from Soma's listeners
//! after each physics step (`PropPhysics::take_impacts`).
//!
//! ## Not ported
//!
//! * The order of side effects in two places: a barrel a monster's shot
//!   sets burning catches fire (its fire Effect, sound and `OnBurn`) after
//!   the AI step instead of inside it, and one a player's shot sets burning,
//!   after the shot's rays instead of between them. Its damage, its fuse
//!   and every number are as Python's.

use fio_math::det;
pub mod effects;
pub mod feedback;
mod runtime;
pub mod seam;
#[cfg(test)]
mod tests;

use fio_ai::blow::{Blow, By};
use fio_json::{Map, Value};
use fio_logic::pystr::{py_float_of, py_str};
use fio_physics::SpatialGrid;
use fio_world::{Handle, Kind, ObjectRef, World};

use crate::gameplay::Gameplay;
use crate::hits::{hurt_player, Hits};
use crate::io_host::Parts;
use crate::monsters::Monsters;
use crate::pickups::Pickups;
use crate::players::Players;

pub use effects::{EffectRow, EffectStore};
pub use feedback::{Scorch, ShakeRuntime, Wobble, SHAKE_DURATION_RANGE};
pub use runtime::{Burning, Explosions};
pub use seam::{BlastPush, BodyPose};

/// `EXPLOSION_SOUND`, `FIRE_LOOP_SOUND`.
pub const EXPLOSION_SOUND: &str = "assets/sounds/explode.mp3";
pub const FIRE_LOOP_SOUND: &str = "assets/sounds/fireloop.mp3";
/// `EXPLOSION_SHAKE`, `SHAKE_REACH_RADII`, `SHAKE_MIN_REACH`,
/// `SHAKE_DURATION`, `EXPLOSION_LOUDNESS`.
pub const EXPLOSION_SHAKE: f64 = 0.6;
pub const SHAKE_REACH_RADII: f64 = 4.0;
pub const SHAKE_MIN_REACH: f64 = 768.0;
pub const SHAKE_DURATION: (f64, f64) = (0.35, 0.9);
pub const EXPLOSION_LOUDNESS: f64 = 2.0;
/// `BLAST_DEFAULTS` / `BLAST_MAXIMUMS` (damage, radius, force).
pub const BLAST_DEFAULTS: [f64; 3] = [0.0, 192.0, 0.0];
pub const BLAST_MAXIMUMS: [f64; 3] = [1.0e6, 4096.0, 20000.0];
/// `BURN_FIRE_SINK`, `BURN_DAMAGE`, `BURN_PULSE`, `BURN_REACH`, and the
/// fire's `width` / `height` (`BURN_FIRE_LOOK`).
pub const BURN_FIRE_SINK: f64 = 10.0;
pub const BURN_DAMAGE: i64 = 5;
pub const BURN_PULSE: f64 = 0.5;
pub const BURN_REACH: f64 = 0.3;
pub const BURN_FIRE_WIDTH: f64 = 52.0;
pub const BURN_FIRE_HEIGHT: f64 = 80.0;
/// `HUSK_TINT`, `HUSK_LAUNCH`, `HUSK_TUMBLE`, `HUSK_KNOCK`,
/// `HUSK_KNOCK_TUMBLE`, `HUSK_WALL_REACH`, `HUSK_HEADROOM`.
pub const HUSK_TINT: [f64; 3] = [0.22, 0.2, 0.18];
pub const HUSK_LAUNCH: f64 = 420.0;
pub const HUSK_TUMBLE: f64 = 7.0;
pub const HUSK_KNOCK: f64 = 150.0;
pub const HUSK_KNOCK_TUMBLE: f64 = 2.5;
pub const HUSK_WALL_REACH: f64 = 24.0;
pub const HUSK_HEADROOM: f64 = 160.0;
/// `IGNITE_SHARE`.
pub const IGNITE_SHARE: f64 = 0.75;
/// `DEBRIS_MODEL_PATH`, `DEBRIS_TIME`, `DEBRIS_SPEED`, `DEBRIS_MAX`.
pub const DEBRIS_MODEL_PATH: &str = "assets/models/barrel_shard.obj";
/// What is left of somebody blown to pieces, how many of them, how fast they
/// fly, how long they lie there, and how many there are at most.
pub const GIB_MODELS: [&str; 3] = [
    "assets/models/gib_1.obj",
    "assets/models/gib_2.obj",
    "assets/models/gib_3.obj",
];
/// How far somebody is felt to be blown to pieces (as a blast so wide is).
pub const GIB_SHAKE_RADIUS: f64 = 260.0;
pub const GIBS: usize = 8;
pub const GIB_SPEED: f64 = 400.0;
pub const GIB_TIME: f64 = 9.0;
pub const GIBS_MAX: usize = 48;
pub const DEBRIS_TIME: f64 = 6.0;
pub const DEBRIS_SPEED: f64 = 380.0;
pub const DEBRIS_MAX: usize = 8;
/// `SCORCH_IMAGE`, `SCORCH_FRACTION`.
pub const SCORCH_IMAGE: &str = "scorch_01.png";
pub const SCORCH_FRACTION: f64 = 0.55;
/// `IMPACT_MIN_SPEED`, `IMPACT_FULL_SPEED`.
pub const IMPACT_MIN_SPEED: f64 = 450.0;
pub const IMPACT_FULL_SPEED: f64 = 950.0;
/// The knocks of one landing come within this, in seconds (Rust only).
pub const LANDING: f64 = 0.25;
/// `BARREL_FIREBALL_FRACTION`, `BARREL_COVER`, `BARREL_SKIP`,
/// `TRANSIENT_LINGER`, `PROJECTILE_FIREBALL_FRACTION`.
pub const BARREL_FIREBALL_FRACTION: f64 = 0.3;
pub const BARREL_COVER: f64 = 1.5;
pub const BARREL_SKIP: f64 = 0.12;
pub const TRANSIENT_LINGER: f64 = 1.5;
pub const PROJECTILE_FIREBALL_FRACTION: f64 = 0.6;
/// `ExplosionRuntime.CHAIN_DELAY`, `ACTOR_PUSH`, `PLAYER_LIFT`.
pub const CHAIN_DELAY: f64 = 0.15;
pub const ACTOR_PUSH: f64 = 0.8;
pub const PLAYER_LIFT: f64 = 0.35;
/// A rocket under one's feet throws one up, on top of a jump (Rust only): no
/// faster than this. Whoever fired it is hurt by half.
pub const THROWN_AT_MOST: f64 = 790.0;
pub const OWN_ROCKET: f64 = 0.5;
/// `physics.rules.STANDARD_MASS`.
pub const STANDARD_MASS: f64 = fio_physics::rules::STANDARD_MASS;

/// Who set an explosion off (`source`): `BLAME_PLAYER`, or a monster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blame {
    /// A player, by id.
    Player(u32),
    Monster(Handle),
}

impl From<Blame> for By {
    fn from(blame: Blame) -> By {
        match blame {
            Blame::Player(id) => By::Player(id),
            Blame::Monster(h) => h.into(),
        }
    }
}

/// Who the monsters hurt by `by`'s doing turn on: a player, or a living
/// monster.
pub fn blame_of(world: &World, by: By) -> Option<Blame> {
    match by {
        By::Player(id) => Some(Blame::Player(id)),
        By::Object(ObjectRef::Thing(h)) => {
            let r = world.things.row(h)?;
            let living = world.things.kinds[r] == Kind::Monster
                && !world.things.props[r].get("dead").is_some_and(Value::truthy);
            living.then_some(Blame::Monster(h))
        }
        _ => None,
    }
}

/// Where an explosion came from (Rust only, but for the blame).
#[derive(Clone, Copy, Debug, Default)]
pub struct Origin {
    /// Who the monsters it hurts turn on.
    pub blame: Option<Blame>,
    /// Whose doing it is, as the game and `OnDeath` are told.
    pub by: By,
    /// The weapon that shot it, or empty.
    pub weapon: &'static str,
}

impl Origin {
    /// What it does to whatever it reaches.
    pub fn blow(&self, centre: [f64; 3]) -> Blow {
        Blow::new("explosion", self.by)
            .with(self.weapon)
            .from(centre)
    }
}

/// An explosions input the I/O host took (`effect_explode`,
/// `prop_explode`, `prop_damage`, `effect_set_type`, `shake_shake`,
/// `shake_stop` of `editor/io_handlers.py`), for
/// [`Explosions::run_requests`], and the chain of connections it is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub what: Asked,
    pub context: fio_logic::manager::ChainContext,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Asked {
    ExplodeEffect(Handle),
    ExplodeProp(Handle),
    /// The amount (`param`, default 10).
    DamageProp(Handle, f64),
    /// An Effect's `effect_type` was set (`effect_store.set_type`).
    EffectType(Handle),
    /// `shake_runtime.start(intensity, duration)`, `shake_runtime.stop()`.
    Shake(f64, f64),
    StopShake,
    /// The Prop runtime's (`prop_collect`, `prop_respawn`): it is run from
    /// here because it too fires outputs inside the chain that asked.
    CollectProp(Handle),
    RespawnProp(Handle),
    /// The `Reset` of a Prop, and of a receptacle (`crate::receptacles`).
    ResetProp(Handle),
    EmptyReceptacle(Handle),
    /// A goal's input (`crate::goals`).
    Goal(Handle, crate::goals::GoalAsk),
}

/// What explosions touch, for one call.
pub struct Cx<'a> {
    pub parts: Parts<'a>,
    pub gameplay: &'a mut Gameplay,
    pub monsters: &'a mut Monsters,
    pub grid: &'a SpatialGrid,
    /// The physics world (`session_runtime.physics_world`), through the seam.
    pub physics: &'a mut crate::props::PropPhysics,
    /// The Prop index (`prop_runtime.props_within`).
    pub pickups: &'a mut Pickups,
    /// `LogicPlayer.kill_height()`.
    pub kill_height: f64,
    /// `time.perf_counter()`.
    pub now: f64,
}

/// `_flag(value, default)`.
pub fn flag(value: Option<&Value>, default: bool) -> bool {
    match value {
        None | Some(Value::Null) => default,
        Some(Value::Str(s)) => !matches!(
            s.trim().to_lowercase().as_str(),
            "0" | "false" | "no" | "off" | ""
        ),
        Some(v) => v.truthy(),
    }
}

/// `returns_after_explosion(props)`.
pub fn returns_after_explosion(props: &Map) -> bool {
    flag(
        Some(
            props
                .get("return_after_explosion")
                .unwrap_or(&Value::Bool(true)),
        ),
        true,
    )
}

/// `_finite(value, default)`.
pub fn finite(value: Option<&Value>, default: f64) -> f64 {
    value
        .and_then(py_float_of)
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

/// `explosion_volume(props)`.
pub fn explosion_volume(props: &Map) -> f64 {
    let Some(raw) = props
        .get("explosion_volume")
        .filter(|v| !matches!(v, Value::Null))
    else {
        return if flag(props.get("silent"), false) {
            0.0
        } else {
            1.0
        };
    };
    match py_float_of(raw) {
        Some(v) if !v.is_nan() => 0.0f64.max(1.0f64.min(v)),
        _ => 1.0,
    }
}

/// `explosion_shake(props)`.
pub fn explosion_shake(props: &Map) -> f64 {
    match props
        .get("explosion_shake")
        .filter(|v| !matches!(v, Value::Null))
    {
        None => EXPLOSION_SHAKE,
        Some(raw) => match py_float_of(raw) {
            Some(v) if !v.is_nan() => 0.0f64.max(1.0f64.min(v)),
            _ => EXPLOSION_SHAKE,
        },
    }
}

const BLAST_KEYS: [&str; 3] = ["explosion_damage", "explosion_radius", "explosion_force"];

/// `_blast_number(props, key)`.
fn blast_number(props: &Map, k: usize) -> f64 {
    let v = finite(props.get(BLAST_KEYS[k]), BLAST_DEFAULTS[k]);
    BLAST_MAXIMUMS[k].min(v.max(0.0))
}

/// `blast_settings(props)`: `(damage, radius, force)`.
pub fn blast_settings(props: &Map) -> (f64, f64, f64) {
    (
        blast_number(props, 0),
        blast_number(props, 1),
        blast_number(props, 2),
    )
}

/// `EXPLOSIVE_DEFAULTS` of the numeric settings.
pub fn explosive_default(key: &str) -> f64 {
    match key {
        "explosive_health" => 20.0,
        "explosion_damage" => 60.0,
        "explosion_radius" => 192.0,
        "explosion_force" => 400.0,
        "explosion_volume" => 1.0,
        "explosion_shake" => EXPLOSION_SHAKE,
        "burn_time" => 4.0,
        "husk_launch" => 420.0,
        "husk_time" => 10.0,
        "debris" => 6.0,
        _ => 0.0,
    }
}

/// `_number(props, key)`: an explosive's number, a blast setting held to
/// its maximum.
pub fn number(props: &Map, key: &str) -> f64 {
    let default = explosive_default(key);
    let v = finite(props.get(key), default);
    match BLAST_KEYS.iter().position(|k| *k == key) {
        Some(k) => BLAST_MAXIMUMS[k].min(v.max(0.0)),
        None => v,
    }
}

/// `_setting(props, key)`: never negative.
pub fn setting(props: &Map, key: &str) -> f64 {
    finite(props.get(key), explosive_default(key)).max(0.0)
}

/// `wreck_of(props)`: `pieces`, `husk` or `launched`.
pub fn wreck_of(props: &Map) -> &'static str {
    if let Some(Value::Str(s)) = props.get("wreck") {
        for w in ["pieces", "husk", "launched"] {
            if s == w {
                return w;
            }
        }
    }
    if props.contains_key("leaves_husk") {
        return if flag(props.get("leaves_husk"), true) {
            "launched"
        } else {
            "pieces"
        };
    }
    "pieces"
}

/// `fuse_of(props)`: `fixed` or `damage`.
pub fn fuse_of(props: &Map) -> &'static str {
    match props.get("fuse") {
        Some(Value::Str(s)) if s == "fixed" => "fixed",
        _ => "damage",
    }
}

/// `is_explosive(thing)` by its kind token and properties.
pub fn is_explosive(kind: &str, props: &Map) -> bool {
    matches!(kind, "prop" | "propphysics") && flag(props.get("explosive"), false)
}

/// `is_explosive` of a thing in the world.
pub fn thing_is_explosive(world: &World, h: Handle) -> bool {
    world
        .things
        .row(h)
        .is_some_and(|r| is_explosive(&world.things.kind[r], &world.things.props[r]))
}

/// `_turn(rotation)`: the rotation `[x, y, z]` degrees as three rows (Y,
/// then X, then Z), or `None` for none.
pub fn turn(rotation: Option<&Value>) -> Option<[[f64; 3]; 3]> {
    let a = rotation?.as_array()?;
    if a.len() < 3 {
        return None;
    }
    let (rx, ry, rz) = (
        py_float_of(&a[0])?,
        py_float_of(&a[1])?,
        py_float_of(&a[2])?,
    );
    if rx == 0.0 && ry == 0.0 && rz == 0.0 {
        return None;
    }
    let rad = fio_ai::props::radians;
    let (cx, sx) = (det::cos(rad(rx)), det::sin(rad(rx)));
    let (cy, sy) = (det::cos(rad(ry)), det::sin(rad(ry)));
    let (cz, sz) = (det::cos(rad(rz)), det::sin(rad(rz)));
    let y = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
    let x = [[1.0, 0.0, 0.0], [0.0, cx, -sx], [0.0, sx, cx]];
    let z = [[cz, -sz, 0.0], [sz, cz, 0.0], [0.0, 0.0, 1.0]];
    // `sum(a[i][k] * b[k][j] for k in range(3))`: from the integer 0.
    fn mul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
        let mut out = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                let mut s = 0.0;
                for k in 0..3 {
                    s += a[i][k] * b[k][j];
                }
                out[i][j] = s;
            }
        }
        out
    }
    Some(mul(&mul(&y, &x), &z))
}

/// `_rotate(turn, v)`.
pub fn rotate(t: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = t[i][0] * v[0] + t[i][1] * v[1] + t[i][2] * v[2];
    }
    out
}

/// `_rotate_back(turn, v)`.
pub fn rotate_back(t: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = t[0][i] * v[0] + t[1][i] * v[1] + t[2][i] * v[2];
    }
    out
}

/// `blast_centre(effect)`: an EXPLOSION stands on its position (its
/// fireball rises from it), any other type is centred on it.
pub fn blast_centre(pos: [f64; 3], props: &Map) -> [f64; 3] {
    let [x, mut y, z] = pos;
    let kind = props
        .get("effect_type")
        .map(py_str)
        .unwrap_or_else(|| "FIRE".into());
    if kind.trim().to_uppercase() == "EXPLOSION" {
        match props.get("height") {
            None => y += 46.0 * 0.5,
            Some(v) => {
                if let Some(h) = py_float_of(v) {
                    y += h * 0.5;
                }
            }
        }
    }
    [x, y, z]
}

fn f(v: f64) -> Value {
    Value::Float(v)
}

/// `BARREL_EFFECT_LOOK`, then the settings the caller adds, in Python's
/// key order.
fn effect_look() -> Map {
    let mut m = Map::new();
    m.insert("effect_type", Value::Str("EXPLOSION".into()));
    m.insert("preview", Value::Bool(false));
    m.insert("lifetime", f(0.9));
    m.insert("emitter", Value::Str("SPARKS".into()));
    m.insert("light_enabled", Value::Bool(true));
    m.insert("light_intensity", f(3.0));
    m
}

/// `barrel_effect(prop, base, model_size)`'s properties: the EXPLOSION
/// Effect a barrel spawns where its model was, sized to cover it.
pub fn barrel_effect_props(props: &Map, model_size: (f64, f64)) -> Map {
    let radius = number(props, "explosion_radius");
    let (cover_w, cover_h) = (BARREL_COVER * model_size.0, BARREL_COVER * model_size.1);
    let name = match props.get("name") {
        Some(v) if v.truthy() => py_str(v),
        _ => "barrel".into(),
    };
    let mut volume = Map::new();
    volume.insert(
        "explosion_volume",
        props.get("explosion_volume").cloned().unwrap_or(f(1.0)),
    );
    let mut m = effect_look();
    m.insert("name", Value::Str(format!("{name}_explosion")));
    m.insert(
        "width",
        f((radius * BARREL_FIREBALL_FRACTION).max(cover_w).max(16.0)),
    );
    m.insert(
        "height",
        f((radius * BARREL_FIREBALL_FRACTION).max(cover_h).max(16.0)),
    );
    m.insert("explosion_skip", f(BARREL_SKIP));
    m.insert("light_radius", f((radius * 2.0).max(128.0)));
    m.insert("explosion_damage", f(number(props, "explosion_damage")));
    m.insert("explosion_radius", f(radius));
    m.insert("explosion_force", f(number(props, "explosion_force")));
    m.insert("explosion_volume", f(explosion_volume(&volume)));
    m.insert("explosion_shake", f(explosion_shake(props)));
    m.insert("heat_haze", Value::Bool(flag(props.get("heat_haze"), true)));
    m
}

/// `projectile_effect(centre, radius, name)`: the properties and base
/// (`centre` less half its height) of a projectile's EXPLOSION Effect.
pub fn projectile_effect(centre: [f64; 3], radius: f64, name: &str) -> ([f64; 3], Map) {
    let size = (radius * PROJECTILE_FIREBALL_FRACTION).max(16.0);
    let mut m = effect_look();
    m.insert("name", Value::Str(name.into()));
    m.insert("width", f(size));
    m.insert("height", f(size));
    m.insert("explosion_skip", f(BARREL_SKIP));
    m.insert("light_radius", f((radius * 3.0).max(128.0)));
    m.insert("explosion_damage", Value::Int(0));
    m.insert("explosion_radius", f(radius));
    m.insert("explosion_force", f(0.0));
    m.insert("explosion_volume", f(1.0));
    m.insert("explosion_shake", f(EXPLOSION_SHAKE));
    m.insert("heat_haze", Value::Bool(true));
    ([centre[0], centre[1] - size * 0.5, centre[2]], m)
}

/// `BURN_FIRE_LOOK` and the fire's name.
pub fn burn_fire_props(barrel_name: Option<&Value>) -> Map {
    let name = match barrel_name {
        Some(v) if v.truthy() => py_str(v),
        _ => "barrel".into(),
    };
    let mut m = Map::new();
    m.insert("effect_type", Value::Str("FIRE".into()));
    m.insert("width", f(BURN_FIRE_WIDTH));
    m.insert("height", f(BURN_FIRE_HEIGHT));
    m.insert("light_enabled", Value::Bool(true));
    m.insert("light_radius", f(192.0));
    m.insert("light_intensity", f(2.0));
    m.insert("emitter", Value::Str("SMOKE".into()));
    m.insert("name", Value::Str(format!("{name}_fire")));
    m
}

/// Python's `int(round(x))`: halves to even.
pub fn py_round(x: f64) -> i64 {
    x.round_ties_even() as i64
}

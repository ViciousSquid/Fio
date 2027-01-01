//! The player's combat: weapons in hand, switching, shooting, bullet marks,
//! player noise and the flight of projectiles.
//!
//! Python reference: `engine/logic_combat.py::LogicCombat` --
//! `reset_weapons`, `award_starting_weapon`, `give_weapon`, `select_slot`,
//! `_take`, `advance_switch`, `advance_gui_lower`, `shown_weapon`,
//! `shot_ready`, `_handle_shooting`, `_aim`, `_scatter`, `_fire_rays`,
//! `_trace_brushes` (`CollisionRows.ray_hits`, `intersect_ray_aabb`,
//! `_ray_mesh`), `_hitscan_monster_snapshot`, `_trace_monsters`, `_wound`,
//! `_damage_monster`, `_update_bullet_marks`, `_emit_noise_event`,
//! `prune_noise_events`, `launch_projectile`,
//! `_update_monster_projectiles_scalar`, `_sweep_projectile`, `_jolt`,
//! `_blame`, `_spend_armed`, `_first_wall`, `_set_off_blasts` -- in the order
//! `engine/logic_thread.py::_tick_play_mode` runs them after the portals.
//!
//! ## Precision
//!
//! The aim is PyGLM (`f32`): the eye, the unit direction, the scatter
//! cone, the hit point `origin + dir * dist`. The slab test against the
//! brushes runs in `f64` on `f32`-rounded box corners (`lo32` / `hi32`);
//! the monster spheres are tested with `f32` offsets and dot products and
//! an `f64` quadratic, as `_trace_monsters` does. Projectiles are `f32`
//! columns stepped in `f32` (NumPy 2 keeps `float32 * python float` in
//! `float32`), their travel and lifetime summed in `f64` and stored `f32`.
//!
//! ## The clock
//!
//! `time.perf_counter()` is the session clock
//! (`crate::session::CLOCK_START` plus a sixtieth per tick, summed as the
//! oracle's pinned clock is), the one the monster AI's host answers with.
//! The oracle's base differs per run, and an age that is *exactly* a whole
//! number of ticks at a threshold (the shotgun's 1 s cooldown at tick +60,
//! a 3 s noise at +180) falls on either side of it depending on that
//! base's binade: Python does not reproduce itself there. The session
//! clock is the run with base 1024 -- the boundary is "not yet", as in
//! most binades -- so a trace emitted with `perf_counter() + 1000` in
//! [2048, 4096) or [32768, 65536) (uptime of 17 to 52 minutes, or of 8.8
//! to 18 hours) differs from this port at such a boundary and nowhere
//! else.
//!
//! ## What stops a shot
//!
//! [`Walls`]: the brushes (a physics brush where its body is), the solid
//! curves' and Mesh / Simplified Props' meshes, and the Props that collide
//! as a box. Physics Props stop shots where their body is now
//! (`PropPhysics::stops_shot`): Python tests the box each was built with,
//! which stays where the Prop stood at Play start, so its shots stop in the
//! air there and pass through the crate that was pushed away. A shot meets
//! a Mesh / Simplified Prop's triangles, as a curve's; Python its box.
//!
//! ## Not ported
//!
//! * An armed projectile's light (`_light_projectile`, `_carry_lights`) is
//!   not a session Light thing: each armed row keeps its weapon's light
//!   ([`Armed::light`]) and the renderer adds a light at the row while it
//!   flies (`fio_app::sprites`), as the session thing lit the world. Its
//!   blast is ported (`_spend_armed`, `_first_wall`, `_set_off_blasts`),
//!   as are the explosive Props a shot or a projectile meets
//!   (`crate::explosions`).
//! * Blood decals are placed by the native simulation and rendered with
//!   authored albedo, normal and roughness maps; actor wounds remain a
//!   separate sprite attribute. Sounds, the `player_shoot` / `noise` plugin
//!   events and gravity-frame aim remain
//!   outside this port.
//! * The dense (100+) projectile path, which the scalar one stands for
//!   (projectiles go through portals on the scalar path,
//!   `transit_projectile_through_portals`).

use fio_ai::blow::{Blow, By};
use fio_ai::constants::MONSTER_PROJECTILE_MAX_DIST;
use fio_ai::projectile::{owner_handle, owner_player, player_key};
use fio_ai::props::{py_int, radians};
use fio_ai::roll::{ALLY, NO_SIDE};
use fio_geometry::placement;
use fio_geometry::GeoCache;
use fio_json::{Map, Value};
use fio_math::det;
use fio_math::{DVec3, Vec3};
use fio_physics::classify::{self, shots};
pub use fio_physics::classify::{blocks_hitscan, stops_shots};
use fio_physics::grid::along::Along;
use fio_physics::num::{glm_length, glm_normalize, v3, vmul};
use fio_physics::{MeshWorld, MoverRuntime, SpatialGrid};
use fio_world::{Handle, Kind, ObjectRef, World};

use crate::explosions::{self, Blame, BlastPush, Explosions};
use crate::gameplay::Gameplay;
use crate::io_host::Parts;
use crate::items::{self, ItemRegistry, Mode, WeaponSpec, ITEM_IDS};
use crate::monsters::Monsters;
use crate::props::PropPhysics;

/// `SWITCH_TIME`, `SWITCH_LOWER_SHARE`, `SWITCH_LOWER_EASE`,
/// `SWITCH_RAISE_EASE`.
pub const SWITCH_TIME: f64 = 0.4;
pub const SWITCH_LOWER_SHARE: f64 = 0.44;
pub const SWITCH_LOWER_EASE: f64 = 2.0;
pub const SWITCH_RAISE_EASE: f64 = 2.0;
/// `BULLET_FADE_TIME`, `MAX_BULLET_MARKS`.
pub const BULLET_FADE_TIME: f64 = 20.0;
pub const MAX_BULLET_MARKS: usize = 128;
/// `WOUND_STEPS`, `WOUND_PER_HIT`, `BLOOD_HEAVY_DAMAGE`.
pub const WOUND_STEPS: i64 = 15;
pub const WOUND_PER_HIT: [(i64, i64); 4] = [(0, 0), (2, 5), (3, 8), (5, 15)];
pub const BLOOD_HEAVY_DAMAGE: i64 = 50;
pub const MAX_BLOOD_DECALS: usize = 128;
/// The gore level that spares nothing (Rust-only beyond Python's more and
/// larger marks: [`verhoeven`]), and how many marks it keeps.
pub const VERHOEVEN: usize = 3;
pub const MAX_VERHOEVEN_DECALS: usize = 384;
pub const BLOOD_LIFETIME: f64 = 90.0;
pub const BLOOD_FADE_TIME: f64 = 20.0;
/// The weapon of monsters whose shot bleeds as a heavy one: the shotgun.
const HEAVY_ARM: &str = "gun2";
/// How far before the middle of whom it bites a flyer's teeth are.
const BITE_DEPTH: f64 = 24.0;
pub const BLOOD_WALL_VARIANTS: usize = 8;
/// A flyer's spit on what it hit (Rust-only): how long it stays, how long it
/// then takes to eat itself away, how many there are, and how wide.
pub const SPIT_LIFETIME: f64 = 10.0;
pub const SPIT_DISSOLVES: f64 = 3.0;
pub const MAX_SPIT_DECALS: usize = 64;
const SPIT_WIDTH: (f64, f64) = (260.0, 340.0);
/// How far round what it hit its picture is laid.
const SPIT_DEPTH: f64 = 40.0;
/// A mark on a model that collides as a box is at least this deep.
const ROUGH_DEPTH: f64 = 140.0;
pub const BLOOD_FLOOR_VARIANTS: usize = 6;
/// `PROJECTILE_MONSTER_RADIUS`, `PROJECTILE_PLAYER_RADIUS`,
/// `PROJECTILE_SWEEP_STEP`, `PROJECTILE_SWEEP_BITE`.
pub const PROJECTILE_MONSTER_RADIUS: f64 = 64.0;
pub const PROJECTILE_PLAYER_RADIUS: f64 = 32.0;
pub const PROJECTILE_SWEEP_STEP: f64 = 16.0;
pub const PROJECTILE_SWEEP_BITE: f64 = 0.5;
/// `BARREL_WALL_SLACK`, `SHOT_PUSH`, `BLAST_STANDOFF`.
pub const BARREL_WALL_SLACK: f64 = 0.01;
pub const SHOT_PUSH: f64 = 12.0;
pub const BLAST_STANDOFF: f64 = 4.0;
/// How long a player noise is kept (`prune_noise_events(3.0)`).
pub const NOISE_KEPT_SECONDS: f64 = 3.0;

/// `LogicCombat._switch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Lower,
    Raise,
}

/// Blood in the air: `drops` of it leave `from` round `dir` over `lasts`
/// seconds, thrown at up to `speed`, and fall ([`BloodSpurt::drop_at`]).
/// Only seen; the marks on the world are made as the shot lands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BloodSpurt {
    pub from: [f64; 3],
    pub dir: [f64; 3],
    pub speed: f64,
    /// How wide of `dir` they go (0: along it, 1: every way).
    pub spread: f64,
    pub drops: u32,
    pub lasts: f64,
    pub seed: u64,
    pub born: f64,
}

impl BloodSpurt {
    /// How long a drop is in the air, and what pulls it down.
    pub const AIR: f64 = 1.6;
    pub const FALL: f64 = 620.0;

    /// Drop `k` at the clock `now`: where it is, how it moves and its size.
    pub fn drop_at(&self, k: u32, now: f64) -> Option<([f64; 3], [f64; 3], f64)> {
        let n = (self.seed.wrapping_mul(97) + k as u64) as f64;
        let r = |s: f64| (n * s).fract();
        let (a, b, c, e) = (
            r(0.618_033_988_75),
            r(0.754_877_666_25),
            r(0.569_840_290_99),
            r(0.819_172_513_39),
        );
        let t = now - self.born - self.lasts * k as f64 / self.drops.max(1) as f64;
        if !(0.0..Self::AIR).contains(&t) {
            return None;
        }
        // A point on the sphere, `spread` of the way from `dir` to it.
        let (y, turn) = (1.0 - 2.0 * b, a * std::f64::consts::TAU);
        let flat = (1.0 - y * y).max(0.0).sqrt();
        let any = [flat * det::cos(turn), y, flat * det::sin(turn)];
        let v0 = [0, 1, 2]
            .map(|i| (self.dir[i] + any[i] * self.spread) * self.speed * (0.35 + 0.65 * c));
        let v = [v0[0], v0[1] - Self::FALL * t, v0[2]];
        let at = [0, 1, 2].map(|i| self.from[i] + v0[i] * t);
        Some((
            [at[0], at[1] - 0.5 * Self::FALL * t * t, at[2]],
            v,
            1.4 + 5.0 * e * e * e,
        ))
    }
}

/// Who has just come (the console's `arrive`): where they stand on the floor,
/// the colour of the light and the fire round them, and since when. They fade
/// in as a pickup does that comes back. Only seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrival {
    pub who: Comer,
    pub at: [f64; 3],
    pub tint: [u8; 3],
    /// How large it is: 1 round somebody 100 tall.
    pub size: f64,
    pub seed: u64,
    pub born: f64,
}

/// Whose arrival it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Comer {
    /// By their id.
    Player(u32),
    Thing(Handle),
    /// Nobody: a place.
    Place,
}

impl Arrival {
    /// How much of them is to be seen at `now`.
    pub fn there(&self, now: f64) -> f64 {
        ((now - self.born) / crate::pickups::RESPAWN_FADE_DURATION).clamp(0.0, 1.0)
    }

    /// How long it is to be seen.
    pub const LASTS: f64 = 2.3;
    /// The most at a time.
    pub const MOST: usize = 32;
}

/// Who has been bitten (or hit with something held in the hand) or shot: where
/// they are, where it came from, which monster (`None`: a player), and whether
/// that killed them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hurt {
    /// The weapon that shot them. None: teeth, or something in the hand.
    pub by: Option<&'static str>,
    pub at: [f64; 3],
    pub from: [f64; 3],
    pub monster: Option<Handle>,
    pub dead: bool,
}

/// An armed projectile row (`ProjectileStore.blast` / `.light`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Armed {
    /// `(damage, radius, force)`: radius 0 for a row armed by its light
    /// alone.
    pub blast: [f32; 3],
    /// The light it carries (`_light_projectile`'s session Light): colour
    /// (0-255 as authored), intensity, radius; None without one.
    pub light: Option<([i64; 3], f64, f64)>,
}

/// One bullet mark (`bullet_marks` entry).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    /// Where the ray struck: a PyGLM vector.
    pub pos: Vec3,
    pub time: f64,
}

/// Whether a blood mark was projected onto a wall or horizontal surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BloodKind {
    Wall,
    Floor,
}

/// A finite-lived world-space blood decal; the renderer supplies the PBR maps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BloodDecal {
    pub centre: [f64; 3],
    pub forward: [f64; 3],
    pub width: f64,
    pub depth: f64,
    pub height: f64,
    pub roll: f64,
    pub variant: u32,
    pub kind: BloodKind,
    pub mirrored: bool,
    pub born: f64,
    /// The brush it lies on, if it is one: it goes along with it.
    pub on: Option<LiesOn>,
}

/// The brush a mark was left on, and how that stood then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiesOn {
    pub brush: Handle,
    /// Its middle as the map has it, and where it was.
    home: [f64; 3],
    then: placement::Runtime,
}

/// How something on a brush has moved: turned about the first point, which
/// is at the second now.
pub type Carried = (placement::Rot3, [f64; 3], [f64; 3]);

impl LiesOn {
    pub fn new(brush: Handle, home: [f64; 3], then: Option<placement::Runtime>) -> LiesOn {
        let then = then.unwrap_or(placement::Runtime::moved(home));
        LiesOn { brush, home, then }
    }

    /// The way since, with the brush at `now` (`None`: where the map has
    /// it); `None` if it is where it was.
    pub fn carried(&self, now: Option<placement::Runtime>) -> Option<Carried> {
        let now = now.unwrap_or(placement::Runtime::moved(self.home));
        if now == self.then {
            return None;
        }
        let turned = |r: &placement::Runtime| {
            let still = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            placement::rotation_matrix(r.axis, r.angle).unwrap_or(still)
        };
        let (a, b) = (turned(&self.then), turned(&now));
        // (Back to how the brush was made, and from there to how it is.)
        let turn = std::array::from_fn(|i| {
            std::array::from_fn(|j| (0..3).map(|k| b[i][k] * a[j][k]).sum())
        });
        Some((turn, self.then.centre, now.centre))
    }
}

/// Where the last shots went off, for their light (`muzzle_lights` in the
/// app). Nothing in the simulation goes by it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flashes {
    pub count: u64,
    at: [[f64; 3]; 8],
    /// The next was seen already (`crate::ahead`).
    pub(crate) seen: bool,
}

impl Flashes {
    pub fn note(&mut self, at: [f64; 3]) {
        if std::mem::take(&mut self.seen) {
            return;
        }
        self.at[(self.count % 8) as usize] = at;
        self.count += 1;
    }

    /// The last `n`, of the eight there are.
    pub fn last(&self, n: u64) -> impl Iterator<Item = [f64; 3]> + '_ {
        let n = n.min(8).min(self.count);
        (self.count - n..self.count).map(|k| self.at[(k % 8) as usize])
    }
}

/// The weapons and ammunition the player carries through a level change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loadout {
    pub active: Option<usize>,
    pub weapons: [bool; 5],
    pub ammo: i64,
    pub rockets: i64,
}

/// One player's weapons (`LogicCombat`'s own state).
#[derive(Clone, Debug)]
pub struct Arms {
    /// `items`: the session's compiled registry, every player's.
    pub items: std::sync::Arc<ItemRegistry>,
    /// Weapon switches started since the session last queued their sound
    /// (`WEAPON_SWITCH_SOUND`, once as each switch starts):
    /// [`Arms::take_switch_sounds`].
    pub switch_sounds: u32,
    /// `active_weapon`: a slot of [`ITEM_IDS`].
    pub active: Option<usize>,
    /// `weapons`: the slots the player has.
    pub weapons: [bool; 5],
    /// `player_ammo`.
    pub ammo: i64,
    /// What the rocket launcher shoots (Rust only).
    pub rockets: i64,
    /// `_last_player_shot_time`.
    pub last_shot: f64,
    /// When a flyer last bit whom it touched ([`Gunfire::bite`]).
    pub last_bite: f64,
    /// How much faster than usual it shoots: the console's `firing`.
    pub fires: f64,
    /// The shots still to come by themselves, and when the next goes off: a
    /// weapon that waits for nothing but the click shoots so many times for
    /// each, one who shoots twice as fast.
    pub more: Option<(u32, f64)>,
    /// `_switch`.
    pub switch: Option<Phase>,
    /// `hud_weapon`.
    pub hud_weapon: Option<usize>,
    /// `weapon_offset`.
    pub weapon_offset: f64,
    /// `gui_lower`.
    pub gui_lower: f64,
    /// `weapon_switch_serial`.
    pub weapon_switch_serial: u64,
    /// `muzzle_flash_active`.
    pub muzzle_flash_active: bool,
    /// Shots that went off this session.
    pub shots: u64,
    /// The player is a flyer, and shoots from its mouth ([`items::mouth`])
    /// where others have a pistol: with nothing in hand, and in its slot.
    mouth: bool,
}

impl Default for Arms {
    fn default() -> Self {
        Arms {
            items: Default::default(),
            active: None,
            weapons: [false; 5],
            ammo: 0,
            rockets: 0,
            last_shot: f64::NEG_INFINITY,
            last_bite: f64::NEG_INFINITY,
            fires: 1.0,
            more: None,
            switch: None,
            hud_weapon: None,
            weapon_offset: 0.0,
            gui_lower: 0.0,
            weapon_switch_serial: 0,
            switch_sounds: 0,
            muzzle_flash_active: false,
            shots: 0,
            mouth: false,
        }
    }
}

/// What the players' shots leave in the world, and the projectiles in it:
/// the part of `LogicCombat` that is no one player's.
#[derive(Debug)]
pub struct Gunfire {
    /// Whether a player's shots and blasts hurt the other players: read from
    /// the map at every tick (`PlaySession::players_hurt_each_other`).
    pub friendly_fire: bool,
    /// `bullet_marks`, oldest first.
    pub marks: Vec<Mark>,
    /// `bullet_marks_version`.
    pub marks_version: u64,
    /// World blood decals in insertion order, oldest first.
    pub blood: Vec<BloodDecal>,
    pub blood_version: u64,
    blood_serial: u64,
    /// Splats of spit, oldest first ([`Self::blood_version`] is theirs too).
    pub spit: Vec<BloodDecal>,
    spit_serial: u64,
    /// Blood in the air (gore level [`VERHOEVEN`]), oldest first.
    pub spurts: Vec<BloodSpurt>,
    /// Who has just come, oldest first.
    pub arrivals: Vec<Arrival>,
    arrival_serial: u64,
    /// `gore_level`.
    pub gore_level: usize,
    /// `projectile_sweeps`.
    pub projectile_sweeps: u64,
    /// Each armed row of the projectile store, by row (shorter than the
    /// store: plain rows).
    blasts: Vec<Option<Armed>>,
    /// `projectile_blasts`: armed projectiles' blasts set off.
    pub projectile_blasts: u64,
    /// `_blasts`: queued this pass, `(centre, damage, radius, force,
    /// owner_id)`, and the weapon that fired it.
    queued: Vec<([f64; 3], f64, f64, f64, i64, &'static str)>,
    /// Every monster, as a shot or an aim asks of it.
    pub(crate) targets: crate::targets::Targets,
    // -- scratch --
    monsters: Vec<Handle>,
    centres: Vec<[f32; 3]>,
    radii: Vec<f64>,
    hits: Vec<(f64, usize)>,
    landed: Vec<[f64; 3]>,
    killed: Vec<Handle>,
    survivors: Vec<usize>,
    /// The rows of the projectiles that came through a portal in the last
    /// pass, for whoever draws them.
    through: Vec<usize>,
}

impl Default for Gunfire {
    fn default() -> Self {
        Gunfire {
            friendly_fire: false,
            marks: Vec::new(),
            marks_version: 0,
            blood: Vec::new(),
            blood_version: 0,
            blood_serial: 0,
            spit: Vec::new(),
            spit_serial: 0,
            spurts: Vec::new(),
            arrivals: Vec::new(),
            arrival_serial: 0,
            gore_level: 1,
            projectile_sweeps: 0,
            blasts: Vec::new(),
            projectile_blasts: 0,
            queued: Vec::new(),
            targets: Default::default(),
            monsters: Vec::new(),
            centres: Vec::new(),
            radii: Vec::new(),
            hits: Vec::new(),
            landed: Vec::new(),
            killed: Vec::new(),
            through: Vec::new(),
            survivors: Vec::new(),
        }
    }
}

/// What a shot may touch.
pub struct Cx<'a> {
    pub parts: Parts<'a>,
    pub gameplay: &'a mut Gameplay,
    pub monsters: &'a mut Monsters,
    pub grid: &'a SpatialGrid,
    /// The solid curves' mesh proxies.
    pub meshes: &'a MeshWorld,
    /// `time.perf_counter()`.
    pub now: f64,
    /// `logic.explosion_runtime`.
    pub explosions: &'a mut Explosions,
    /// The Prop index (`prop_runtime`), for a blast's push.
    pub pickups: &'a mut crate::pickups::Pickups,
    /// The physics world, through the blast seam.
    pub physics: &'a mut crate::props::PropPhysics,
    /// `logic.portal_runtime`: projectiles go through open pairs.
    pub portals: &'a mut crate::portals::Portals,
    /// `LogicPlayer.kill_height()`.
    pub kill_height: f64,
}

impl Cx<'_> {
    /// The explosions and what they touch, for one call.
    pub fn blast(&mut self) -> (&mut Explosions, explosions::Cx<'_>) {
        (
            &mut *self.explosions,
            explosions::Cx {
                parts: self.parts.reborrow(),
                gameplay: &mut *self.gameplay,
                monsters: &mut *self.monsters,
                grid: self.grid,
                physics: &mut *self.physics,
                pickups: &mut *self.pickups,
                kill_height: self.kill_height,
                now: self.now,
            },
        )
    }
}

/// The [`Walls`] of a [`Cx`], leaving its other parts free.
macro_rules! walls {
    ($cx:expr) => {
        Walls {
            world: &*$cx.parts.world,
            solver: $cx.parts.solver,
            runtime: crate::brush_bodies::PlayRuntime {
                movers: &$cx.gameplay.state.movers,
                bodies: &$cx.physics.brush_poses,
            },
            meshes: $cx.meshes,
            grid: $cx.grid,
            props: &*$cx.physics,
        }
    };
}

/// `_blame(owner_id)`: the player, the monster that fired it, or `None`
/// when that monster is gone.
pub fn blame(world: &World, owner_id: i64) -> Option<Blame> {
    if let Some(id) = owner_player(owner_id) {
        return Some(Blame::Player(id));
    }
    let m = owner_handle(owner_id)?;
    let things = &world.things;
    things.is_a(m, Kind::Monster).then_some(Blame::Monster(m))
}

impl Arms {
    /// Play start: the registry compiled from the world's definitions, the
    /// player unarmed (`reset_weapons`) or with the weapon the spawn awards
    /// (`award_starting_weapon(spawn_start)`).
    pub fn start(world: &World, start_row: usize) -> Arms {
        let mut arms = Arms {
            items: std::sync::Arc::new(ItemRegistry::from_level(world.level_value("items"))),
            ..Default::default()
        };
        arms.award_starting_weapon(world.things.props.get(start_row));
        arms
    }

    /// `award_starting_weapon(start)`.
    pub fn award_starting_weapon(&mut self, start: Option<&Map>) {
        let Some(props) = start else { return };
        let value = match props.get("starting_weapon") {
            Some(v) if v.truthy() => fio_logic::pystr::py_str(v),
            _ => return,
        };
        let value = value.trim().to_lowercase();
        if !matches!(value.as_str(), "gun1" | "gun2" | "gun3") {
            return;
        }
        if let Some(item) = self.items.resolve(&value) {
            if item.weapon.is_some() {
                let slot = item.slot;
                self.give_weapon(slot, false);
            }
        }
    }

    /// `carried_loadout()`: what the player takes through a level change.
    pub fn loadout(&self) -> Loadout {
        Loadout {
            active: self.active,
            weapons: self.weapons,
            ammo: self.ammo,
            rockets: self.rockets,
        }
    }

    /// `restore_loadout(loadout)`, once Play has started on the new level.
    pub fn restore_loadout(&mut self, l: Loadout) {
        (self.active, self.weapons) = (l.active, l.weapons);
        (self.ammo, self.rockets) = (l.ammo, l.rockets);
    }

    /// `active_weapon` as an item id.
    pub fn active_id(&self) -> Option<&'static str> {
        self.active.map(|slot| ITEM_IDS[slot])
    }

    /// The weapons of a save's `runtime`; one that was being drawn is drawn.
    pub(crate) fn restore(&mut self, runtime: &Map, last_shot: Option<f64>) {
        let slot = |v: &Value| ITEM_IDS.iter().position(|id| Some(*id) == v.as_str());
        if let Some(v) = runtime.get("active_weapon") {
            self.active = slot(v);
        }
        if let Some(weapons) = runtime.get("weapons").and_then(Value::as_array) {
            self.weapons = [false; 5];
            for slot in weapons.iter().filter_map(slot) {
                self.weapons[slot] = true;
            }
        } else if runtime.contains_key("active_weapon") {
            // A v2 save: the weapon in hand and whether the shotgun had been
            // picked up, which is what the player had.
            self.weapons = [false; 5];
            if let Some(slot) = self.active {
                self.weapons[slot] = true;
            }
            if runtime.get("gun2_obtained").is_some_and(Value::truthy) {
                self.weapons[1] = true;
            }
        }
        if let Some(ammo) = runtime.get("player_ammo").and_then(Value::as_f64) {
            self.ammo = ammo as i64;
        }
        // (One from before rockets were counted apart: what it had was for
        // the launcher as well.)
        self.rockets = match runtime.get("player_rockets").and_then(Value::as_f64) {
            Some(rockets) => rockets as i64,
            None if self.weapons[2] => self.ammo,
            None => 0,
        };
        self.last_shot = last_shot.unwrap_or(f64::NEG_INFINITY);
        self.switch = None;
        self.switch_sounds = 0;
        self.hud_weapon = None;
        self.weapon_offset = 0.0;
        self.muzzle_flash_active = false;
    }

    /// `give_weapon(item, switch)`: ammunition is granted the first time.
    pub fn give_weapon(&mut self, slot: usize, switch: bool) {
        let Some(weapon) = self.items.by_slot(slot).and_then(|i| i.weapon.as_ref()) else {
            return;
        };
        if !self.weapons[slot] {
            self.weapons[slot] = true;
            if weapon.ammo != 0 {
                let has = match weapon.rockets {
                    true => &mut self.rockets,
                    false => &mut self.ammo,
                };
                *has = weapon.ammo.max(*has);
            }
        }
        if switch {
            self.take(slot);
        } else {
            self.active = Some(slot);
        }
    }

    /// The weapon in `slot` taken away (Rust only: the console's `take`): the
    /// next one it has comes to hand. False when it had none there.
    pub fn take_weapon(&mut self, slot: usize) -> bool {
        if !std::mem::take(&mut self.weapons[slot]) {
            return false;
        }
        if self.active == Some(slot) {
            self.step_slot(1);
            if self.active == Some(slot) {
                (self.active, self.switch, self.hud_weapon) = (None, None, None);
                self.weapon_offset = 0.0;
            }
        }
        true
    }

    /// The switches' sounds started since the last call, onto `sounds`.
    pub fn take_switch_sounds(&mut self, sounds: &mut Vec<crate::sounds::SoundRequest>) {
        for _ in 0..std::mem::take(&mut self.switch_sounds) {
            sounds.push(crate::sounds::SoundRequest::Play(crate::sounds::Play::new(
                crate::sounds::WEAPON_SWITCH_SOUND,
                1.0,
            )));
        }
    }

    /// Whether slot 1 is the player's own mouth: while it is a flyer.
    /// Whoever has it is a flyer, alive or not.
    pub(crate) fn is_mouth(&self) -> bool {
        self.mouth
    }

    pub(crate) fn set_mouth(&mut self, on: bool) {
        if std::mem::replace(&mut self.mouth, on) && !on && !self.has(0) && self.active == Some(0) {
            // (What was in its slot goes with it.)
            (self.active, self.switch, self.hud_weapon) = (None, None, None);
            self.weapon_offset = 0.0;
        }
    }

    /// Whether what is ready to shoot is the player's own mouth.
    pub fn uses_mouth(&self) -> bool {
        self.mouth && matches!(self.active, None | Some(0))
    }

    /// Whether there is anything in `slot` to take up.
    fn has(&self, slot: usize) -> bool {
        self.weapons[slot] || (self.mouth && slot == 0)
    }

    /// `select_slot(slot)` (1-5).
    pub fn select_slot(&mut self, slot: u8) {
        if (1..=ITEM_IDS.len() as u8).contains(&slot) {
            let slot = slot as usize - 1;
            if self.has(slot) {
                self.take(slot);
                self.weapon_switch_serial += 1;
            }
        }
    }

    /// The next weapon the player has (`by` 1) or the one before (-1), round
    /// the slots; with none in hand, the first or the last.
    pub fn step_slot(&mut self, by: i32) {
        let n = ITEM_IDS.len() as i32;
        let from = self
            .active
            .map_or(if by > 0 { -1 } else { n }, |a| a as i32);
        let next = (1..=n).map(|k| (from + by * k).rem_euclid(n) as usize);
        if let Some(slot) = next.into_iter().find(|&s| self.has(s)) {
            if self.active != Some(slot) {
                self.select_slot(slot as u8 + 1);
            }
        }
    }

    /// `_take(item_id)`.
    fn take(&mut self, slot: usize) {
        let previous = self.active;
        self.active = Some(slot);
        match self.switch {
            None => {
                if previous == Some(slot) {
                    return; // already in hand: no switch
                }
                self.hud_weapon = previous;
                // Once as a switch starts, from the player, as the shots are.
                self.switch_sounds += 1;
                if previous.is_none() {
                    // Nothing to put away.
                    self.hud_weapon = Some(slot);
                    self.weapon_offset = 1.0;
                    self.switch = Some(Phase::Raise);
                } else {
                    self.weapon_offset = 0.0;
                    self.switch = Some(Phase::Lower);
                }
            }
            Some(Phase::Lower) => {
                if self.hud_weapon == Some(slot) {
                    self.switch = Some(Phase::Raise); // changed its mind
                }
            }
            Some(Phase::Raise) => {
                if self.hud_weapon != Some(slot) {
                    self.switch = Some(Phase::Lower); // down again
                }
            }
        }
    }

    /// `switching`.
    pub fn switching(&self) -> bool {
        self.switch.is_some()
    }

    /// `shown_weapon()`: the slot the HUD draws and how far down it is.
    pub fn shown_weapon(&self) -> (Option<usize>, f64) {
        let lower = self.gui_lower;
        let screen = if lower != 0.0 {
            lower * lower * (3.0 - 2.0 * lower)
        } else {
            0.0
        };
        match self.switch {
            None => (self.active, screen),
            Some(_) => (self.hud_weapon, self.weapon_offset.max(screen)),
        }
    }

    /// `advance_switch(delta)`.
    pub fn advance_switch(&mut self, mut delta: f64) {
        let Some(phase) = self.switch else { return };
        let lower = SWITCH_TIME * SWITCH_LOWER_SHARE;
        let raise_time = SWITCH_TIME - lower;
        let mut offset = self.weapon_offset;
        if phase == Phase::Lower {
            let t = det::powf(offset, 1.0 / SWITCH_LOWER_EASE) * lower + delta;
            if t < lower {
                self.weapon_offset = det::powf(t / lower, SWITCH_LOWER_EASE);
                return;
            }
            delta = t - lower;
            offset = 1.0;
            self.hud_weapon = self.active;
            self.switch = Some(Phase::Raise);
        }
        let t = (1.0 - det::powf(offset, 1.0 / SWITCH_RAISE_EASE)) * raise_time + delta;
        if t >= raise_time {
            self.weapon_offset = 0.0;
            self.switch = None;
            self.hud_weapon = None;
            return;
        }
        self.weapon_offset = det::powf(1.0 - t / raise_time, SWITCH_RAISE_EASE);
    }

    /// `advance_gui_lower(delta, screen_focused)`.
    pub fn advance_gui_lower(&mut self, delta: f64, screen_focused: bool) {
        let lower = self.gui_lower;
        if screen_focused {
            if lower < 1.0 {
                self.gui_lower = (lower + delta / (SWITCH_TIME * SWITCH_LOWER_SHARE)).min(1.0);
            }
        } else if lower > 0.0 {
            self.gui_lower = (lower - delta / (SWITCH_TIME * (1.0 - SWITCH_LOWER_SHARE))).max(0.0);
        }
    }

    /// `held_weapon()`.
    pub fn held_weapon(&self) -> Option<&WeaponSpec> {
        if self.uses_mouth() {
            return Some(items::mouth());
        }
        self.items.by_slot(self.active?)?.weapon.as_ref()
    }

    /// A cigarette is in hand: it does not shoot, it is smoked.
    pub fn smokes(&self) -> bool {
        let item = self.active.and_then(|slot| self.items.by_slot(slot));
        let smoked = item.is_some_and(|i| {
            i.hud_sprite == crate::smoke::PICTURE && i.weapon.as_ref().is_some_and(|w| !w.fires())
        });
        smoked && !self.uses_mouth() && self.switch.is_none() && self.gui_lower == 0.0
    }

    /// `shot_ready(now)`.
    pub fn shot_ready(&self, now: f64) -> bool {
        self.held_weapon().is_some_and(|w| {
            w.fires()
                && self.switch.is_none()
                && self.gui_lower == 0.0
                && now - self.last_shot >= w.cooldown / self.fires
                && self.shots_for(w) >= w.ammo_per_shot
        })
    }

    /// What it has of what `weapon` shoots.
    pub fn shots_for(&self, weapon: &WeaponSpec) -> i64 {
        match weapon.rockets {
            true => self.rockets,
            false => self.ammo,
        }
    }

    /// The shots left for the weapon it holds, or is about to.
    pub fn shots_left(&self) -> i64 {
        let held = self.active.filter(|_| !self.uses_mouth());
        let held = held.and_then(|slot| self.items.by_slot(slot)?.weapon.as_ref());
        held.map_or(self.ammo, |w| self.shots_for(w)).max(0)
    }
}

/// Where the unit ray from `o` along `d` first enters the box `lo..hi`
/// (0: it starts inside).
pub(crate) fn ray_box(o: [f64; 3], d: [f64; 3], lo: [f64; 3], hi: [f64; 3]) -> Option<f64> {
    let (mut near, mut far) = (0.0f64, f64::INFINITY);
    for k in 0..3 {
        if d[k].abs() < 1e-12 {
            if o[k] < lo[k] || o[k] > hi[k] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[k] - o[k]) / d[k], (hi[k] - o[k]) / d[k]);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    (near <= far).then_some(near)
}

/// Between a click's shots, where it gives more than one ([`Arms::more`]).
const AGAIN: f64 = 0.08;

impl Gunfire {
    /// The fire button was pressed (`clicked`), or not: a shot, if it can be.
    pub fn shoots(&mut self, cx: &mut Cx<'_>, clicked: bool) {
        let now = cx.now;
        let due = cx.parts.players.arms.more.filter(|m| now >= m.1);
        if !(clicked || due.is_some()) {
            return;
        }
        let went = self.handle_shooting(cx);
        let arms = &mut cx.parts.players.arms;
        let extra = match arms.held_weapon() {
            Some(w) if went && clicked && w.cooldown <= 0.0 => {
                (arms.fires as u32).saturating_sub(1)
            }
            _ => 0,
        };
        // (One that cannot shoot now has lost them.)
        let left = arms.more.filter(|_| went).map_or(0, |m| m.0) + extra;
        let left = left.saturating_sub(u32::from(!clicked));
        arms.more = (left > 0).then_some((left.min(4), now + AGAIN));
    }

    /// Whether the last pass took the projectile in `row` through a portal.
    pub(crate) fn came_through(&self, row: usize) -> bool {
        self.through.contains(&row)
    }

    /// `_handle_shooting()`: fire the weapon in hand, as its definition
    /// says. Returns whether a shot went off.
    pub fn handle_shooting(&mut self, cx: &mut Cx<'_>) -> bool {
        let now = cx.now;
        let arms = &mut cx.parts.players.arms;
        let Some(weapon) = arms.held_weapon().filter(|w| w.fires()) else {
            return false;
        };
        if !arms.shot_ready(now) {
            return false;
        }
        let mut weapon = weapon.clone();
        // (A flyer's own shots have no weapon's name, as the monsters'.)
        let held = arms.active.filter(|_| !arms.uses_mouth());
        let id = held.map_or("", |slot| ITEM_IDS[slot]);
        match weapon.rockets {
            true => arms.rockets -= weapon.ammo_per_shot,
            false => arms.ammo -= weapon.ammo_per_shot,
        }
        arms.last_shot = now;
        arms.muzzle_flash_active = true;
        arms.shots += 1;
        if !weapon.sound.is_empty() {
            cx.gameplay
                .state
                .sounds
                .push(crate::sounds::SoundRequest::Play(crate::sounds::Play::new(
                    weapon.sound.clone(),
                    1.0,
                )));
        }
        let (origin, dir) = aim(&cx.parts.players.body);
        let origin64 = [origin.x as f64, origin.y as f64, origin.z as f64];
        if held.is_some() {
            let ahead = [dir.x, dir.y, dir.z].map(|v| f64::from(v) * 36.0);
            let at = std::array::from_fn(|k| origin64[k] + ahead[k]);
            cx.monsters.combat.flashes.note(at);
        }
        if held.is_none() && self.touches(cx, origin64, dir) {
            weapon = items::bite();
        }
        if weapon.mode == Mode::Projectile {
            let owner = player_key(cx.parts.players.id);
            let row = self.launch_projectile(cx, &weapon, origin, dir, owner);
            cx.monsters.combat.projectiles.weapon[row] = id;
            cx.monsters
                .combat
                .noise
                .emit(origin64, "gunfire", weapon.noise, now);
            return true;
        }
        let any_miss = self.fire_rays(cx, &weapon, id, origin, dir);
        // Monsters hear a shot that hit nothing; one that hits is the fight.
        if any_miss && weapon.noise > 0.0 {
            cx.monsters
                .combat
                .noise
                .emit(origin64, "gunfire", weapon.noise, now);
        }
        true
    }

    /// A flyer bites whom it presses against, by itself, whatever it holds
    /// (owner). Only what is before it.
    pub fn bite(&mut self, cx: &mut Cx<'_>) {
        let (now, body) = (cx.now, &cx.parts.players.body);
        let arms = &cx.parts.players.arms;
        let bite = items::bite();
        let ready = now - arms.last_bite >= bite.cooldown / arms.fires;
        if !arms.mouth || !ready || cx.parts.players.vitals.dead {
            return;
        }
        let (origin, dir) = aim(body);
        let origin64 = [origin.x as f64, origin.y as f64, origin.z as f64];
        if !self.touches(cx, origin64, dir) {
            return;
        }
        cx.parts.players.arms.last_bite = now;
        if !bite.sound.is_empty() {
            let play = crate::sounds::Play::new(bite.sound.clone(), 1.0);
            let sounds = &mut cx.gameplay.state.sounds;
            sounds.push(crate::sounds::SoundRequest::Play(play));
        }
        self.fire_rays(cx, &bite, "", origin, dir);
    }

    /// Whether a flyer that looks along `dir` from `origin` has someone it may
    /// hurt within a bite.
    fn touches(&mut self, cx: &Cx<'_>, origin: [f64; 3], dir: Vec3) -> bool {
        let reach = items::bite().range;
        let d = [f64::from(dir.x), f64::from(dir.y), f64::from(dir.z)];
        let me = cx.parts.players.id;
        let other = self.friendly_fire
            && cx.parts.players.iter().any(|p| {
                p.id != me
                    && !p.vitals.dead
                    && ray_player(origin, d, p).is_some_and(|t| t < reach)
            });
        self.targets.refresh(cx.parts.world);
        let mut foes = self.targets.living(cx.parts.world).filter(|t| t.hostile);
        other
            || foes.any(|t| {
                let to: [f64; 3] = std::array::from_fn(|k| t.centre[k] - origin[k]);
                let along = (0..3).map(|k| to[k] * d[k]).sum::<f64>();
                let aside = (0..3).map(|k| to[k] * to[k]).sum::<f64>() - along * along;
                let r = f64::from(t.radius);
                let near = r * r - aside;
                near >= 0.0 && along > 0.0 && along - near.sqrt() < reach
            })
    }

    /// `launch_projectile(weapon, origin, direction, owner_id)`.
    pub fn launch_projectile(
        &mut self,
        cx: &mut Cx<'_>,
        weapon: &WeaponSpec,
        origin: Vec3,
        direction: Vec3,
        owner_id: i64,
    ) -> usize {
        let speed = weapon.projectile_speed;
        let pos = [origin.x as f64, origin.y as f64, origin.z as f64];
        let vel = [
            direction.x as f64 * speed,
            direction.y as f64 * speed,
            direction.z as f64 * speed,
        ];
        let store = &mut cx.monsters.combat.projectiles;
        let row = store.add(
            pos,
            vel,
            owner_id,
            weapon.damage as f64,
            weapon.range.min(MONSTER_PROJECTILE_MAX_DIST) / speed,
        );
        if weapon.splash_radius > 0.0 || weapon.light_radius > 0.0 {
            self.blasts.resize(row, None);
            let blast = if weapon.splash_radius > 0.0 {
                [
                    weapon.splash_damage as f32,
                    weapon.splash_radius as f32,
                    weapon.splash_force as f32,
                ]
            } else {
                [0.0; 3]
            };
            let light = (weapon.light_radius > 0.0).then_some((
                weapon.light_colour,
                weapon.light_intensity,
                weapon.light_radius,
            ));
            self.blasts.push(Some(Armed { blast, light }));
        }
        row
    }

    /// `_fire_rays(weapon, ray_origin, directions)`; returns whether any
    /// ray missed every monster.
    fn fire_rays(
        &mut self,
        cx: &mut Cx<'_>,
        weapon: &WeaponSpec,
        id: &'static str,
        origin: Vec3,
        dir: Vec3,
    ) -> bool {
        let reach = weapon.range;
        let pellets = weapon.pellets.max(1) as usize;
        let turn = match weapon.as_one {
            true => cx.parts.players.arms.shots as f64,
            false => 0.0,
        };
        // Every ray traces against one instant of the world: the brushes
        // first, then one snapshot of the monsters.
        let mut rays: Vec<(Vec3, f64, Option<Vec3>)> = Vec::with_capacity(pellets);
        {
            let walls = walls!(cx);
            for pellet in 0..pellets {
                let d = scatter(dir, weapon.spread, [pellet, pellets], turn);
                let (dist, point) = walls.trace(origin, d, reach);
                rays.push((d, dist, point));
            }
        }
        // ... and the physics Props, the explosive ones apart (below).
        if !cx.physics.soma.is_empty() {
            let past = cx.explosions.explosives(cx.parts.world);
            let o = [origin.x as f64, origin.y as f64, origin.z as f64];
            for (d, dist, point) in rays.iter_mut() {
                let u = [d.x as f64, d.y as f64, d.z as f64];
                let far = dist.min(reach);
                if let Some(at) = cx.physics.stops_shot(cx.parts.world, o, u, far, past) {
                    if at < *dist {
                        let step = vmul(*d, at);
                        *dist = at;
                        *point = Some(origin + step);
                    }
                }
            }
        }
        // Explosive Props in the way (none on most maps: one check). A
        // barrel stops the ray like a wall, but takes the hit; one flush
        // with a wall in front of it is given `BARREL_WALL_SLACK`.
        let mut barrels: Vec<Option<Handle>> = vec![None; rays.len()];
        if cx.explosions.any_standing(cx.parts.world) {
            let o = [origin.x as f64, origin.y as f64, origin.z as f64];
            for (k, ray) in rays.iter_mut().enumerate() {
                let d = [ray.0.x as f64, ray.0.y as f64, ray.0.z as f64];
                let reach = (ray.1 + BARREL_WALL_SLACK).min(reach);
                if let Some((barrel, at)) =
                    cx.explosions
                        .trace(cx.parts.world, cx.parts.root, o, d, reach)
                {
                    barrels[k] = Some(barrel);
                    // Never past the wall: a monster in the slack behind
                    // it is not hit through it.
                    ray.1 = ray.1.min(at);
                    ray.2 = None;
                }
            }
        }
        // The other players in the way, where players hurt each other.
        let shooter = cx.parts.players.id;
        let mut struck: Vec<Option<u32>> = vec![None; rays.len()];
        if self.friendly_fire && cx.parts.players.len() > 1 {
            let o = [origin.x as f64, origin.y as f64, origin.z as f64];
            for (k, ray) in rays.iter_mut().enumerate() {
                let d = [ray.0.x as f64, ray.0.y as f64, ray.0.z as f64];
                for p in cx.parts.players.iter() {
                    if p.id == shooter || p.vitals.dead {
                        continue;
                    }
                    let hit = ray_player(o, d, p).filter(|t| *t < ray.1.min(reach));
                    if let Some(t) = hit {
                        (ray.1, ray.2) = (t, None);
                        struck[k] = Some(p.id);
                        barrels[k] = None;
                    }
                }
            }
        }
        let mut wounded: Vec<(u32, i64)> = Vec::new();
        let mut shares: Vec<i64> = Vec::new();
        // `_hitscan_monster_snapshot()`: the shootable monsters, in things
        // order, with their hit spheres.
        self.monsters.clear();
        self.centres.clear();
        self.radii.clear();
        self.targets.refresh(cx.parts.world);
        // The player's allies: a shot passes them by, as a monster's does
        // its own team (Rust only).
        for t in self.targets.living(cx.parts.world).filter(|t| t.hostile) {
            self.monsters.push(t.monster);
            self.centres.push(t.centre.map(|x| x as f32));
            self.radii.push(t.radius);
        }
        let origin64 = [origin.x as f64, origin.y as f64, origin.z as f64];
        let player_at = {
            let p = cx.parts.players.body.pos;
            [p.x as f64, p.y as f64, p.z as f64]
        };
        let hitscan = weapon.mode == Mode::Hitscan;
        let kind = if hitscan { "bullet" } else { "melee" };
        let blow = Blow::new(kind, By::Player(shooter))
            .with(id)
            .from(player_at);
        let gore = self.gore_level;
        let now = cx.now;
        let mut any_miss = false;
        let mut bleeding: Vec<([f64; 3], Vec3)> = Vec::new();
        let mut bitten: Vec<(Handle, [f64; 3])> = Vec::new();
        let mut burst: Vec<([f64; 3], Vec3)> = Vec::new();
        self.killed.clear();
        self.landed.clear();
        let Gunfire {
            monsters,
            centres,
            radii,
            hits,
            landed,
            killed,
            marks,
            marks_version,
            blood,
            blood_version,
            blood_serial,
            spurts,
            ..
        } = self;
        let parts = Parts {
            world: &mut *cx.parts.world,
            index: &mut *cx.parts.index,
            writes: &mut *cx.parts.writes,
            players: &mut *cx.parts.players,
            solver: cx.parts.solver,
            cutscene: &mut *cx.parts.cutscene,
            root: cx.parts.root,
            grid: cx.parts.grid,
        };
        let barrels_hit = &mut *cx.explosions;
        let physics = &mut *cx.physics;
        cx.monsters
            .with_ai(parts, cx.gameplay, cx.grid, now, |ai, ax| {
                // How many pellets each ray stands for: the first of those
                // that meet somebody for all of them, where they are one blow.
                let mut met = Vec::new();
                if weapon.as_one {
                    met.extend(rays.iter().enumerate().map(|(k, &(d, wall, _))| {
                        trace_monsters(origin, d, reach, wall, centres, radii, hits);
                        hits.retain(|h| meets_body(origin, d, centres[h.1], radii[h.1]));
                        let monster = hits.first().map(|h| Met::Monster(h.1));
                        monster
                            .or(struck[k].map(Met::Player))
                            .or(barrels[k].map(Met::Barrel))
                    }));
                }
                shares.extend((0..rays.len()).map(|k| {
                    let Some(who) = met.get(k).filter(|m| m.is_some()) else {
                        return 1;
                    };
                    match met[..k].contains(who) {
                        true => 0,
                        false => met[k..].iter().filter(|m| *m == who).count() as i64,
                    }
                }));
                for (k, &(d, wall, point)) in rays.iter().enumerate() {
                    let share = shares[k];
                    if share == 0 {
                        continue;
                    }
                    trace_monsters(origin, d, reach, wall, centres, radii, hits);
                    if weapon.as_one {
                        hits.retain(|h| meets_body(origin, d, centres[h.1], radii[h.1]));
                    }
                    let target = hits
                        .iter()
                        .map(|&(_, row)| (monsters[row], row))
                        .find(|(m, _)| !killed.contains(m));
                    if let Some((target, hit_row)) = target {
                        // (Else each pellet is a blow of its own: the game's
                        // code is asked about each.)
                        let Some(damage) =
                            fio_ai::blow::lands(ax, target, weapon.damage * share, &blow)
                        else {
                            continue;
                        };
                        if !hitscan {
                            bitten.push((target, centres[hit_row].map(f64::from)));
                        } else if gore != 0 {
                            wound(ax.world, weapon, target, gore);
                            bleeding.push((centres[hit_row].map(f64::from), d));
                        }
                        if hitscan {
                            if let Some(r) = ax.world.things.row(target) {
                                landed.push(ax.world.things.pos[r].to_array());
                            }
                        }
                        // `_damage_monster(weapon, target)`.
                        let health = ax
                            .world
                            .things
                            .row(target)
                            .and_then(|r| ax.world.things.props[r].get("health"))
                            .map_or(Some(100), py_int)
                            .unwrap_or(100);
                        let new_health = health - damage;
                        ax.world
                            .set_thing_property(target, "health", Value::Int(new_health));
                        ax.host.queue_sound(crate::sounds::HIT_SOUND, 1.0, target);
                        ax.host
                            .fire_output_by(ax.world, target, "OnDamaged", blow.by);
                        if new_health > 0 {
                            // Shot from out of its sight: it goes to look.
                            ai.hurt(ax, target, Some(player_at));
                        } else {
                            ax.world
                                .set_thing_property(target, "dead", Value::Bool(true));
                            ax.world.remove_thing_property(target, "is_shooting");
                            ai.died(ax, target);
                            ax.host.fire_output_by(ax.world, target, "OnDeath", blow.by);
                            killed.push(target);
                            burst.push((centres[hit_row].map(f64::from), d));
                        }
                        continue;
                    }
                    if let Some(id) = struck[k] {
                        wounded.push((id, weapon.damage * share));
                        continue;
                    }
                    any_miss = true;
                    if let Some(barrel) = barrels[k] {
                        let damage = (weapon.damage * share) as f64;
                        let blame = Some(Blame::Player(shooter));
                        let (world, host) = (&*ax.world, &mut *ax.host);
                        let damage =
                            barrels_hit.hit_prop(world, barrel, damage, 0.0, now, blame, |left| {
                                host.before_hit(world, barrel, Some(left), damage, &blow)
                            });
                        if barrels_hit.physics_enabled {
                            jolt(ax.world, physics, barrel, d, damage);
                        }
                        continue;
                    }
                    // A melee strike leaves no mark on the wall it meets.
                    if let (Some(point), true) = (point, hitscan) {
                        landed.push([point.x as f64, point.y as f64, point.z as f64]);
                        marks.push(Mark {
                            pos: point,
                            time: now,
                        });
                        *marks_version += 1;
                        if marks.len() > MAX_BULLET_MARKS {
                            let extra = marks.len() - MAX_BULLET_MARKS;
                            marks.drain(..extra);
                        }
                    }
                }
                if !landed.is_empty() {
                    // Monsters near where the bullets struck go to look
                    // where they came from.
                    ai.shot_landed(ax, origin64, landed);
                }
            });
        for (id, damage) in wounded {
            let Some(place) = cx.parts.players.place(id) else {
                continue;
            };
            let had = cx.parts.players[place].vitals.health;
            crate::hits::hurt_player(
                cx.parts.world,
                cx.parts.players,
                place,
                damage as f64,
                &blow,
                &mut cx.gameplay.state,
                &mut cx.monsters.combat.rng,
            );
            let left = cx.parts.players[place].vitals.health;
            if (weapon.mode == Mode::Melee || hitscan) && left < had {
                let heavy = weapon.pellets > 1 || weapon.damage >= BLOOD_HEAVY_DAMAGE;
                cx.monsters.combat.hurt.push(Hurt {
                    by: hitscan.then_some(if heavy { HEAVY_ARM } else { "" }),
                    at: cx.parts.players[place].pos(),
                    from: origin64,
                    monster: None,
                    dead: left <= 0.0,
                });
            }
        }
        for (target, at) in bitten {
            cx.monsters.combat.hurt.push(Hurt {
                by: None,
                at,
                from: origin64,
                monster: Some(target),
                dead: killed.contains(&target),
            });
        }
        // Project decals only after the monster/AI lock has been released.
        if gore != 0 && !bleeding.is_empty() {
            spawn_blood(
                blood,
                blood_version,
                blood_serial,
                weapon,
                &bleeding,
                &walls!(cx),
                now,
                gore,
            );
            if gore >= VERHOEVEN {
                verhoeven(
                    blood,
                    blood_version,
                    blood_serial,
                    spurts,
                    &bleeding,
                    &burst,
                    &walls!(cx),
                    now,
                );
            }
        }
        // The fire a barrel the shot set burning catches (`_ignite`).
        let (barrels, mut ecx) = cx.blast();
        barrels.light_fires(&mut ecx);
        any_miss
    }

    /// At gore level [`VERHOEVEN`], a monster a blast kills bursts.
    pub fn bleed_blasted(&mut self, cx: &mut Cx<'_>) {
        let burst: Vec<_> = cx
            .explosions
            .gibbed
            .drain(..)
            .map(|at| (at, Vec3::new(0.0, 0.0, 0.0)))
            .collect();
        if burst.is_empty() || self.gore_level < VERHOEVEN {
            return;
        }
        verhoeven(
            &mut self.blood,
            &mut self.blood_version,
            &mut self.blood_serial,
            &mut self.spurts,
            &burst,
            &burst,
            &walls!(cx),
            cx.now,
        );
    }

    /// Somebody is blown to pieces at `at`: far more blood than of any other
    /// death, on all around, at any gore level but none.
    pub fn bleed_gibbed(&mut self, cx: &mut Cx<'_>, at: [f64; 3]) {
        if self.gore_level == 0 {
            return;
        }
        for up in [0.0, 24.0] {
            let burst = [([at[0], at[1] + up, at[2]], Vec3::new(0.0, 0.0, 0.0))];
            verhoeven(
                &mut self.blood,
                &mut self.blood_version,
                &mut self.blood_serial,
                &mut self.spurts,
                &burst,
                &burst,
                &walls!(cx),
                cx.now,
            );
        }
    }

    /// Somebody comes at `at`, on the floor, in light of the colour `tint`.
    pub fn arrive(&mut self, who: Comer, at: [f64; 3], tint: [u8; 3], size: f64, now: f64) {
        let stays = |a: &Arrival| now - a.born < Arrival::LASTS && (a.who != who || who == Comer::Place);
        self.arrivals.retain(stays);
        if self.arrivals.len() >= Arrival::MOST {
            self.arrivals.remove(0);
        }
        self.arrival_serial = self.arrival_serial.wrapping_add(1) % 1000;
        self.arrivals.push(Arrival {
            who,
            at,
            tint,
            size,
            seed: self.arrival_serial,
            born: now,
        });
    }

    /// How much of player `id` is to be seen at `now`: less than 1 while they
    /// have only just come.
    pub fn there(&self, id: u32, now: f64) -> f64 {
        let own = self.arrivals.iter().find(|a| a.who == Comer::Player(id));
        own.map_or(1.0, |a| a.there(now))
    }

    /// Whoever was hurt bleeds, whoever did it: on what is behind them, and of
    /// a bite in the air between too (owner). (Monsters a player shoots bleed
    /// as they are hit.)
    pub fn bleed_hurt(&mut self, cx: &mut Cx<'_>) {
        let now = cx.now;
        self.spurts
            .retain(|s| now - s.born < s.lasts + BloodSpurt::AIR);
        let hurt = std::mem::take(&mut cx.monsters.combat.hurt);
        if hurt.is_empty() || self.gore_level == 0 {
            return;
        }
        let teeth = items::bite();
        // (Of a shot only how heavy it is counts.)
        let shot = |heavy: bool| WeaponSpec {
            mode: Mode::Hitscan,
            damage: if heavy { BLOOD_HEAVY_DAMAGE } else { 1 },
            pellets: 1,
            ..teeth.clone()
        };
        let weapons = [teeth.clone(), shot(false), shot(true)];
        let (mut bleeding, mut burst) = ([Vec::new(), Vec::new(), Vec::new()], Vec::new());
        for bite in hurt {
            let by = bite.by.map_or(0, |arm| 1 + usize::from(arm == HEAVY_ARM));
            if let Some(monster) = bite.monster {
                // (Written down, so that Stop takes the blood off again.)
                let (world, writes) = (&mut *cx.parts.world, &mut *cx.parts.writes);
                writes.begin(world, ObjectRef::Thing(monster), false);
                wound(world, &weapons[by], monster, self.gore_level);
                writes.flush_one(world, ObjectRef::Thing(monster));
            }
            let away: [f32; 3] = std::array::from_fn(|k| (bite.at[k] - bite.from[k]) as f32);
            let away = Vec3::new(away[0], away[1], away[2]);
            let away = if glm_length(away) > 1e-3 {
                glm_normalize(away)
            } else {
                Vec3::new(1.0, 0.0, 0.0)
            };
            bleeding[by].push((bite.at, away));
            if bite.dead {
                burst.push((bite.at, away));
            }
            if by == 0 && self.gore_level < VERHOEVEN {
                // From where the teeth are, up and to all sides.
                let d = [away.x, away.y, away.z].map(f64::from);
                self.blood_serial = self.blood_serial.wrapping_add(1);
                self.spurts.push(BloodSpurt {
                    from: std::array::from_fn(|k| bite.at[k] - d[k] * BITE_DEPTH),
                    dir: [d[0] * 0.3, 0.55, d[2] * 0.3],
                    speed: 240.0,
                    spread: 0.8,
                    drops: if bite.dead { 160 } else { 70 },
                    lasts: 0.08,
                    seed: self.blood_serial,
                    born: now,
                });
            }
        }
        for (weapon, bleeding) in weapons.iter().zip(&bleeding) {
            spawn_blood(
                &mut self.blood,
                &mut self.blood_version,
                &mut self.blood_serial,
                weapon,
                bleeding,
                &walls!(cx),
                now,
                self.gore_level,
            );
        }
        let bleeding = bleeding.concat();
        if self.gore_level >= VERHOEVEN {
            verhoeven(
                &mut self.blood,
                &mut self.blood_version,
                &mut self.blood_serial,
                &mut self.spurts,
                &bleeding,
                &burst,
                &walls!(cx),
                now,
            );
        }
    }

    /// Set the gore level (0..3). Disabling it clears existing marks.
    pub fn set_gore_level(&mut self, level: usize) {
        let level = level.min(3);
        if self.gore_level == level {
            return;
        }
        self.gore_level = level;
        if level == 0 && !self.blood.is_empty() {
            self.blood.clear();
            self.spurts.clear();
            self.blood_version = self.blood_version.wrapping_add(1);
        }
    }

    /// Spit that flew from `prev` to `at`, which is in a wall: it lies on the
    /// face it hit as blood does, but large, and at any gore level.
    fn splat(&mut self, walls: &Walls<'_>, prev: [f64; 3], at: [f64; 3], now: f64) {
        let v = |p: [f64; 3]| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        let (from, flew) = (v(prev), v(at) - v(prev));
        let step = glm_length(flew);
        if step < 1e-3 {
            return;
        }
        let way = glm_normalize(flew);
        // (A little farther back: the last step may have begun in the wall.)
        let from = from - way * 8.0;
        let Some(on) = walls.surface(from, way, f64::from(step) + 16.0) else {
            return;
        };
        let (point, forward) = (on.at, on.inward());
        self.spit_serial = self.spit_serial.wrapping_add(1);
        let n = self.spit_serial as f64;
        let [a, b, c] =
            [0.618_033_988_75, 0.754_877_666_25, 0.569_840_290_99].map(|s| (n * s).fract());
        let width = SPIT_WIDTH.0 + (SPIT_WIDTH.1 - SPIT_WIDTH.0) * b;
        self.spit
            .retain(|s| now - s.born < SPIT_LIFETIME + SPIT_DISSOLVES);
        if self.spit.len() >= MAX_SPIT_DECALS {
            self.spit.remove(0);
        }
        self.spit.push(BloodDecal {
            centre: [point.x, point.y, point.z].map(f64::from),
            forward: [forward.x, forward.y, forward.z].map(f64::from),
            width,
            depth: on.depth(SPIT_DEPTH),
            height: width * (0.85 + 0.3 * c),
            roll: a * std::f64::consts::TAU,
            variant: (self.spit_serial % 500) as u32,
            kind: BloodKind::Wall,
            mirrored: c > 0.5,
            born: now,
            on: on.brush,
        });
        self.blood_version = self.blood_version.wrapping_add(1);
    }

    /// The armed rows of the projectile store, by row: shorter than the
    /// store where the last rows are plain (`projectiles.armed`).
    pub fn armed(&self) -> &[Option<Armed>] {
        &self.blasts
    }

    /// The armed rows of a store a saved game put back.
    pub(crate) fn set_armed(&mut self, rows: Vec<Option<Armed>>) {
        self.blasts = rows;
    }

    /// `_update_bullet_marks()`.
    pub fn update_bullet_marks(&mut self, now: f64) {
        let Some(oldest) = self.marks.first() else {
            return;
        };
        // Oldest first: nothing has expired while the oldest has not.
        if (now - oldest.time) < BULLET_FADE_TIME {
            return;
        }
        self.marks.retain(|m| (now - m.time) < BULLET_FADE_TIME);
        self.marks_version += 1;
    }

    /// `_update_monster_projectiles(delta)` (the scalar path).
    pub fn update_projectiles(&mut self, cx: &mut Cx<'_>, delta: f64) {
        let count = cx.monsters.combat.projectiles.len();
        if count == 0 {
            self.blasts.clear();
            cx.monsters.combat.armed.clear();
            return;
        }
        for (row, armed) in cx.monsters.combat.armed.drain(..) {
            self.blasts.resize(row, None);
            self.blasts.push(Some(armed));
        }
        // The players as they stand now: where each is, and who it is.
        // (A flyer is as easy to hit as a flying monster.)
        let mut targets = [([0.0; 3], 0u32, 0.0); crate::players::MAX_PLAYERS];
        let mut n_targets = 0;
        for p in cx.parts.players.iter() {
            if !p.vitals.god_mode && !p.vitals.dead {
                targets[n_targets] = match p.arms.is_mouth() {
                    true => (flyer_middle(p), p.id, PROJECTILE_MONSTER_RADIUS),
                    false => (p.pos(), p.id, PROJECTILE_PLAYER_RADIUS),
                };
                n_targets += 1;
            }
        }
        let targets = &targets[..n_targets];
        let radius_sq = PROJECTILE_MONSTER_RADIUS * PROJECTILE_MONSTER_RADIUS;
        let sweep_sq = if delta > 0.0 {
            (PROJECTILE_SWEEP_STEP / delta) * (PROJECTILE_SWEEP_STEP / delta)
        } else {
            f64::INFINITY
        };
        let delta32 = delta as f32;
        // `has_portals`: the pairs as they stand now (an output fired this
        // tick may have opened or closed one).
        let has_portals = !cx.portals.rows.is_empty();
        if has_portals {
            cx.portals.sync(cx.parts.world);
        }
        self.survivors.clear();
        self.through.clear();
        for i in 0..count {
            let mut through = false;
            let (prev, fast, owner_id, damage);
            {
                let store = &mut cx.monsters.combat.projectiles;
                let vel = store.vel[i];
                let v = [vel[0] as f64, vel[1] as f64, vel[2] as f64];
                fast = v[0] * v[0] + v[1] * v[1] + v[2] * v[2] > sweep_sq;
                let pos = &mut store.pos[i];
                prev = [pos[0] as f64, pos[1] as f64, pos[2] as f64];
                pos[0] += vel[0] * delta32;
                pos[1] += vel[1] * delta32;
                pos[2] += vel[2] * delta32;
                owner_id = store.owner_id[i];
                damage = store.damage[i] as f64;
                if has_portals {
                    if let Some((p, v)) =
                        cx.portals
                            .transit_projectile(prev, store.pos[i], store.vel[i])
                    {
                        store.pos[i] = p;
                        store.vel[i] = v;
                        through = true;
                    }
                }
            }
            if fast {
                self.sweep_projectile(cx, i, prev, delta, targets);
            }
            let (at, stopped);
            {
                let store = &mut cx.monsters.combat.projectiles;
                let vel = store.vel[i];
                let v = [vel[0] as f64, vel[1] as f64, vel[2] as f64];
                let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                let distance = store.distance[i] as f64 + speed * delta;
                let lifetime = store.lifetime[i] as f64 - delta;
                store.distance[i] = distance as f32;
                store.lifetime[i] = lifetime as f32;
                stopped = distance >= MONSTER_PROJECTILE_MAX_DIST || lifetime <= 0.0;
                let pos = store.pos[i];
                at = [pos[0] as f64, pos[1] as f64, pos[2] as f64];
            }
            if stopped {
                continue;
            }
            let friendly = self.friendly_fire;
            let weapon = cx.monsters.combat.projectiles.weapon[i];
            let blow = Blow::new("projectile", shooter_of(owner_id))
                .with(weapon)
                .from(at);
            let own = side_of(&cx.monsters.ai, cx.parts.world, owner_id);
            let struck = targets.iter().find(|(p, id, radius)| {
                let d = [at[0] - p[0], at[1] - p[1], at[2] - p[2]];
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < radius * radius
                    && hits_player(own, owner_id, *id, friendly)
            });
            if let Some(place) = struck.and_then(|&(_, id, _)| cx.parts.players.place(id)) {
                // `damage_source = at`: the side the hit came from.
                crate::hits::hurt_player(
                    cx.parts.world,
                    cx.parts.players,
                    place,
                    damage,
                    &blow,
                    &mut cx.gameplay.state,
                    &mut cx.monsters.combat.rng,
                );
                continue;
            }
            // The first live monster, in things order, the point is
            // inside: not the owner, not the owner's team.
            let owner = owner_handle(owner_id);
            let hit = {
                let ai = &mut cx.monsters.ai;
                let (x, z, r) = (at[0], at[2], PROJECTILE_MONSTER_RADIUS);
                let near = ai.bodies_in(cx.parts.world, [x - r, z - r], [x + r, z + r]);
                let met = near.into_iter().find(|b| {
                    let c = b.pos;
                    let d = [at[0] - c[0], at[1] - c[1], at[2] - c[2]];
                    Some(b.monster) != owner
                        && !(own != NO_SIDE && b.side == own)
                        && d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < radius_sq
                });
                met.map(|b| b.monster)
            };
            if let Some(victim) = hit {
                // `_projectile_damage(victim, damage, owner_id)`.
                cx.monsters.combat.projectile_owner = owner;
                let parts = Parts {
                    world: &mut *cx.parts.world,
                    index: &mut *cx.parts.index,
                    writes: &mut *cx.parts.writes,
                    players: &mut *cx.parts.players,
                    solver: cx.parts.solver,
                    cutscene: &mut *cx.parts.cutscene,
                    root: cx.parts.root,
                    grid: cx.parts.grid,
                };
                cx.monsters
                    .with_ai(parts, cx.gameplay, cx.grid, cx.now, |ai, ax| {
                        ai.apply_monster_damage(ax, victim, damage as i64, None, None, blow);
                    });
                cx.monsters.combat.projectile_owner = None;
                continue;
            }
            if cx.explosions.any_standing(cx.parts.world) {
                let world = &*cx.parts.world;
                if let Some(barrel) = cx.explosions.point_hit(world, cx.parts.root, at) {
                    let source = blame(world, owner_id);
                    let hits = &mut cx.gameplay.state.hits;
                    let players = &*cx.parts.players;
                    cx.explosions
                        .hit_prop(world, barrel, damage, 0.0, cx.now, source, |left| {
                            hits.ask_thing(world, players, barrel, || left, damage, &blow)
                        });
                    let (barrels, mut ecx) = cx.blast();
                    barrels.light_fires(&mut ecx);
                    continue;
                }
            }
            let past = cx.explosions.explosives(cx.parts.world);
            if walls!(cx).stop(prev, at) {
                // (A rocket is armed, and a gun's shot has its name.)
                let armed = matches!(self.blasts.get(i), Some(Some(_)));
                if weapon.is_empty() && !armed {
                    self.splat(&walls!(cx), prev, at, cx.now);
                }
                continue;
            }
            if cx.physics.stops_shot_at(cx.parts.world, at, past) {
                let armed = matches!(self.blasts.get(i), Some(Some(_)));
                if weapon.is_empty() && !armed {
                    self.splat(&walls!(cx), prev, at, cx.now);
                }
                continue;
            }
            if through {
                self.through.push(self.survivors.len());
            }
            self.survivors.push(i);
        }
        // `_spend_armed`: the blasts of the armed rows that stopped.
        if !self.blasts.is_empty() {
            let mut kept: Vec<Option<Armed>> = Vec::with_capacity(self.survivors.len());
            let mut next = 0;
            for i in 0..count.min(self.blasts.len()) {
                if self.survivors.get(next) == Some(&i) {
                    kept.push(self.blasts[i]);
                    next += 1;
                } else if let Some(armed) = self.blasts[i] {
                    let centre = self.blast_centre(cx, i, delta);
                    let [damage, radius, force] = armed.blast.map(|v| v as f64);
                    let store = &cx.monsters.combat.projectiles;
                    let (owner, weapon) = (store.owner_id[i], store.weapon[i]);
                    self.queued
                        .push((centre, damage, radius, force, owner, weapon));
                }
            }
            while kept.last() == Some(&None) {
                kept.pop();
            }
            self.blasts = kept;
        }
        let store = &mut cx.monsters.combat.projectiles;
        if self.survivors.is_empty() {
            store.clear();
        } else if self.survivors.len() != count {
            store.compact(&self.survivors);
        }
        if !self.queued.is_empty() {
            self.set_off_blasts(cx);
        }
    }

    /// `_spend_armed`'s centre of row `i`'s blast: where it stopped, or
    /// `BLAST_STANDOFF` in front of the wall its last step met.
    fn blast_centre(&self, cx: &mut Cx<'_>, i: usize, delta: f64) -> [f64; 3] {
        let store = &cx.monsters.combat.projectiles;
        let (pos, vel) = (store.pos[i], store.vel[i]);
        let [ex, ey, ez] = pos.map(|v| v as f64);
        let [vx, vy, vz] = vel.map(|v| v as f64);
        let speed = (vx * vx + vy * vy + vz * vz).sqrt();
        if !(speed > 0.0 && delta > 0.0) {
            return [ex, ey, ez];
        }
        // Where its last step met a wall, if it did: from where it was
        // (outside every wall) toward where it got to.
        let (ux, uy, uz) = (vx / speed, vy / speed, vz / speed);
        let step = speed * delta + 1.0;
        let (sx, sy, sz) = (ex - ux * step, ey - uy * step, ez - uz * step);
        match first_wall(cx, [sx, sy, sz], [ux, uy, uz], step) {
            Some(dist) => {
                let back = (dist - BLAST_STANDOFF).max(0.0);
                [sx + ux * back, sy + uy * back, sz + uz * back]
            }
            None => [ex, ey, ez],
        }
    }

    /// `_set_off_blasts()`: the blasts queued this pass go off, each blamed
    /// on whoever fired it.
    fn set_off_blasts(&mut self, cx: &mut Cx<'_>) {
        for (centre, damage, radius, force, owner_id, weapon) in std::mem::take(&mut self.queued) {
            if radius <= 0.0 {
                continue;
            }
            self.projectile_blasts += 1;
            let previous = cx.monsters.combat.projectile_owner;
            cx.monsters.combat.projectile_owner = owner_handle(owner_id);
            let source = explosions::Origin {
                blame: blame(cx.parts.world, owner_id),
                by: shooter_of(owner_id),
                weapon,
            };
            // A player's own blast hurts that player; the others only where
            // players hurt each other.
            let only = owner_player(owner_id).filter(|_| !self.friendly_fire);
            let (barrels, mut ecx) = cx.blast();
            barrels.only_player = only;
            barrels.explode_at(&mut ecx, centre, damage, radius, force, source);
            barrels.only_player = None;
            cx.monsters.combat.projectile_owner = previous;
        }
    }

    /// `_sweep_projectile(projectiles, i, prev, delta, ...)`: stop row `i`
    /// at the first thing its path from `prev` meets this tick.
    fn sweep_projectile(
        &mut self,
        cx: &mut Cx<'_>,
        i: usize,
        prev: [f64; 3],
        delta: f64,
        targets: &[([f64; 3], u32, f64)],
    ) -> bool {
        let store = &cx.monsters.combat.projectiles;
        let pos = store.pos[i];
        let vel = store.vel[i];
        let [sx, sy, sz] = prev;
        let (ex, ey, ez) = (pos[0] as f64, pos[1] as f64, pos[2] as f64);
        let (dx, dy, dz) = (ex - sx, ey - sy, ez - sz);
        let length = (dx * dx + dy * dy + dz * dz).sqrt();
        if !(PROJECTILE_SWEEP_STEP < length && length < f64::INFINITY) {
            return false;
        }
        // A portal moved it: the straight path is not the one it took.
        let tol = 1.0 + 1.0e-4 * length;
        if (dx - vel[0] as f64 * delta).abs() > tol
            || (dy - vel[1] as f64 * delta).abs() > tol
            || (dz - vel[2] as f64 * delta).abs() > tol
        {
            return false;
        }
        let u = [dx / length, dy / length, dz / length];
        self.projectile_sweeps += 1;
        let mut best = length;
        if let Some(dist) = first_wall(cx, prev, u, best) {
            best = best.min(dist);
        }
        let store = &cx.monsters.combat.projectiles;
        let owner_id = store.owner_id[i];
        let own = side_of(&cx.monsters.ai, cx.parts.world, owner_id);
        for &(at, id, radius) in targets {
            if !hits_player(own, owner_id, id, self.friendly_fire) {
                continue;
            }
            if let Some(t) = ray_sphere(prev, u, at, radius) {
                if t < best {
                    best = t;
                }
            }
        }
        let owner = owner_handle(owner_id);
        let radius = PROJECTILE_MONSTER_RADIUS;
        let (lo_x, hi_x) = (sx.min(ex) - radius, sx.max(ex) + radius);
        let (lo_z, hi_z) = (sz.min(ez) - radius, sz.max(ez) + radius);
        let ai = &mut cx.monsters.ai;
        for b in ai.bodies_in(cx.parts.world, [lo_x, lo_z], [hi_x, hi_z]) {
            let [x, _, z] = b.pos;
            let along = lo_x <= x && x <= hi_x && lo_z <= z && z <= hi_z;
            if Some(b.monster) == owner || !along || (own != NO_SIDE && b.side == own) {
                continue;
            }
            if let Some(hit) = ray_sphere(prev, u, b.pos, radius) {
                if hit < best {
                    best = hit;
                }
            }
        }
        if cx.explosions.any_standing(cx.parts.world) {
            let hit = cx
                .explosions
                .trace(cx.parts.world, cx.parts.root, prev, u, best);
            if let Some((_, at)) = hit.filter(|h| h.1 < best) {
                best = at;
            }
        }
        if best >= length {
            return false;
        }
        let at = (best + PROJECTILE_SWEEP_BITE).min(length);
        let store = &mut cx.monsters.combat.projectiles;
        store.pos[i] = [
            (sx + u[0] * at) as f32,
            (sy + u[1] * at) as f32,
            (sz + u[2] * at) as f32,
        ];
        true
    }
}

/// Whoever shot a projectile of `owner_id`'s.
fn shooter_of(owner_id: i64) -> By {
    match owner_player(owner_id) {
        Some(id) => By::Player(id),
        None => owner_handle(owner_id).map_or(By::Nobody, By::from),
    }
}

/// The side of whoever a projectile belongs to; a player's own is that of
/// the player's team (Rust only).
fn side_of(ai: &fio_ai::MonsterAi, world: &World, owner_id: i64) -> u32 {
    if owner_player(owner_id).is_some() {
        return ALLY;
    }
    let owner = owner_handle(owner_id).filter(|&h| world.things.row(h).is_some());
    owner.map_or(NO_SIDE, |h| ai.side_of(world, h))
}

/// Whether a projectile of `owner_id`'s, on `side`, hurts player `id`: never its own
/// shooter, another player only where they hurt each other, nor an ally's.
fn hits_player(side: u32, owner_id: i64, id: u32, friendly_fire: bool) -> bool {
    match owner_player(owner_id) {
        Some(by) => by != id && friendly_fire,
        None => side != ALLY,
    }
}

/// `_jolt(prop, direction, damage)`: a shot's push on the `prop_physics`
/// it hit, along the shot, through the blast seam.
fn jolt(world: &World, physics: &mut dyn BlastPush, prop: Handle, direction: Vec3, damage: f64) {
    let Some(r) = world.things.row(prop) else {
        return;
    };
    if world.things.kinds[r] != Kind::PropPhysics {
        return;
    }
    let push = SHOT_PUSH * damage.max(0.0);
    let [dx, dy, dz] = [direction.x as f64, direction.y as f64, direction.z as f64];
    if push > 0.0 {
        physics.impulse(prop, [dx * push, dy * push, dz * push], None);
    }
}

/// `_first_wall(start, direction, reach, rows, brushes)`: the distance
/// along the unit ray to the first wall that stops shots within `reach`.
fn first_wall(cx: &mut Cx<'_>, start: [f64; 3], u: [f64; 3], reach: f64) -> Option<f64> {
    let wall = walls!(cx).first(start, u, reach);
    let past = cx.explosions.explosives(cx.parts.world);
    let body = cx.physics.stops_shot(cx.parts.world, start, u, reach, past);
    match (wall, body) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// A mesh proxy's `world_bounds`: `_mesh_box`'s centre -/+ half.
fn mesh_bounds64(bounds: ([f64; 3], [f64; 3])) -> ([f64; 3], [f64; 3]) {
    let (lo, hi) = bounds;
    let mut out = ([0.0; 3], [0.0; 3]);
    for k in 0..3 {
        let (c, h) = ((lo[k] + hi[k]) * 0.5, (hi[k] - lo[k]) * 0.5);
        out.0[k] = c - h;
        out.1[k] = c + h;
    }
    out
}

/// `_aim()`: the ray a shot leaves along, from the eye, along the view --
/// in the player's gravity frame, or while rolling back out of one, as the
/// view is drawn.
pub fn aim(player: &fio_physics::Player) -> (Vec3, Vec3) {
    // `is_overhead()`: top-down aiming is planar, whatever the gravity.
    let (eye, ahead) = if player.aim_level {
        crate::pickups::world_view_of(player, 0.0)
    } else {
        crate::pickups::view_of(player)
    };
    (
        v3(eye[0], eye[1], eye[2]),
        glm_normalize(v3(ahead[0], ahead[1], ahead[2])),
    )
}

/// `glm.cross(a, b)` in `f32`.
fn glm_cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(
        a.y * b.z - b.y * a.z,
        a.z * b.x - b.z * a.x,
        a.x * b.y - b.x * a.y,
    )
}

/// `_scatter(direction, spread, pellet)`: a sunflower pattern across the cone,
/// `turn` (in radians) round its middle; unchanged at spread 0.
pub fn scatter(direction: Vec3, spread: f64, [pellet, of]: [usize; 2], turn: f64) -> Vec3 {
    if spread <= 0.0 {
        return direction;
    }
    let golden = 2.399963229728653;
    let radius = radians(spread) * ((pellet as f64 + 0.5) / of.max(8) as f64).sqrt();
    let angle = pellet as f64 * golden + turn;
    let mut right = glm_cross(direction, Vec3::new(0.0, 1.0, 0.0));
    if (glm_length(right) as f64) < 1e-6 {
        right = Vec3::new(1.0, 0.0, 0.0);
    }
    let right = glm_normalize(right);
    let up = glm_normalize(glm_cross(right, direction));
    let a = vmul(right, det::cos(angle) * radius);
    let b = vmul(up, det::sin(angle) * radius);
    let offset = Vec3::new(a.x + b.x, a.y + b.y, a.z + b.z);
    glm_normalize(Vec3::new(
        direction.x + offset.x,
        direction.y + offset.y,
        direction.z + offset.z,
    ))
}

/// `intersect_ray_aabb(origin, direction, box_min, box_max, max_dist)`:
/// the slab test in `f64`; the entry distance of a hit.
pub fn intersect_ray_aabb(
    origin: [f64; 3],
    direction: [f64; 3],
    b: &[f64; 6],
    max_dist: f64,
) -> Option<f64> {
    let mut t_min: f64 = 0.0;
    let mut t_max = max_dist;
    for i in 0..3 {
        let (lo, hi) = (b[i], b[i + 3]);
        if direction[i].abs() < 1e-6 {
            if origin[i] < lo || origin[i] > hi {
                return None;
            }
        } else {
            let inv_d = 1.0 / direction[i];
            let t1 = (lo - origin[i]) * inv_d;
            let t2 = (hi - origin[i]) * inv_d;
            let (t_near, t_far) = if t2 < t1 { (t2, t1) } else { (t1, t2) };
            if t_near > t_min {
                t_min = t_near;
            }
            if t_far < t_max {
                t_max = t_far;
            }
            if t_min > t_max {
                return None;
            }
        }
    }
    Some(t_min)
}

/// `_ray_mesh(brush, ray_origin, ray_dir, reach)`: distance along the ray
/// to a mesh proxy's nearest triangle (either side), or infinity:
/// Moller-Trumbore in `f64`.
pub fn ray_mesh(
    triangles: &[fio_physics::mesh::Tri],
    origin: [f64; 3],
    dir: [f64; 3],
    reach: f64,
) -> f64 {
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let mut best = f64::INFINITY;
    for (v, _) in triangles {
        let e1 = sub(v[1], v[0]);
        let e2 = sub(v[2], v[0]);
        let p = cross(dir, e2);
        let det = dot(e1, p);
        if !(det.abs() > 1e-12) {
            continue;
        }
        let inv = 1.0 / det;
        let t_vec = sub(origin, v[0]);
        let u = dot(t_vec, p) * inv;
        let q = cross(t_vec, e1);
        let w = dot(q, dir) * inv;
        let t = dot(e2, q) * inv;
        if u >= 0.0 && w >= 0.0 && u + w <= 1.0 && t >= 0.0 && t <= reach && t < best {
            best = t;
        }
    }
    best
}

/// Deterministically scatter blood away from the shooter and project each
/// mark onto the nearest blocking surface. The sequence varies scale, aspect,
/// orientation and texture without touching shared random state.
fn spawn_blood(
    blood: &mut Vec<BloodDecal>,
    version: &mut u64,
    serial: &mut u64,
    weapon: &WeaponSpec,
    bleeding: &[([f64; 3], Vec3)],
    walls: &Walls<'_>,
    now: f64,
    gore_level: usize,
) {
    const COUNTS: [usize; 4] = [0, 1, 2, 5];
    const SCALES: [f64; 4] = [0.0, 1.0, 1.3, 1.8];
    const SEQUENCE: [f64; 4] = [
        0.618_033_988_75,
        0.754_877_666_25,
        0.569_840_290_99,
        0.819_172_513_39,
    ];
    let level = gore_level.min(3);
    let count = COUNTS[level];
    if count == 0 || bleeding.is_empty() {
        return;
    }

    let heavy = weapon.pellets > 1 || weapon.damage >= BLOOD_HEAVY_DAMAGE;
    let (per_hit, small, large, reach, cone) = if heavy {
        (4usize, 44.0, 100.0, 340.0, 0.40)
    } else {
        (1usize, 18.0, 44.0, 200.0, 0.22)
    };
    let scale = SCALES[level];
    let down = Vec3::new(0.0, -1.0, 0.0);
    let mut changed = false;

    for index in 0..per_hit * count {
        let (centre, direction) = bleeding[index % bleeding.len()];
        let origin = Vec3::new(centre[0] as f32, centre[1] as f32, centre[2] as f32);
        let side_raw = Vec3::new(-direction.z, 0.0, direction.x);
        let side = if glm_length(side_raw) > 1e-6 {
            glm_normalize(side_raw)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let lift_raw = Vec3::new(
            side.y * direction.z - side.z * direction.y,
            side.z * direction.x - side.x * direction.z,
            side.x * direction.y - side.y * direction.x,
        );
        let lift = if glm_length(lift_raw) > 1e-6 {
            glm_normalize(lift_raw)
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };

        *serial = serial.wrapping_add(1);
        let n = *serial;
        let a = (n as f64 * SEQUENCE[0]).fract();
        let b = (n as f64 * SEQUENCE[1]).fract();
        let c = (n as f64 * SEQUENCE[2]).fract();
        let e = (n as f64 * SEQUENCE[3]).fract();
        let angle = a * std::f64::consts::TAU;
        let spread = cone * b.sqrt();
        let sx = det::cos(angle) * spread;
        let sy = det::sin(angle) * spread;
        let gravity_bias = 0.12 + 0.20 * c;
        let thrown = glm_normalize(Vec3::new(
            direction.x + side.x * sx as f32 + lift.x * sy as f32,
            direction.y + side.y * sx as f32 + lift.y * sy as f32 - gravity_bias as f32,
            direction.z + side.z * sx as f32 + lift.z * sy as f32,
        ));
        let width = (small + (large - small) * c) * scale;
        let depth = (width * 0.60).max(28.0);
        let height = width * (0.70 + 0.70 * e);

        let decal = if let Some(on) = walls.surface(origin, thrown, reach) {
            // Flat on the face it hit, so that it meets the next one evenly.
            let (point, forward, on_wall) = (on.at, on.inward(), on.is_wall());
            let depth = on.depth(depth);
            Some(BloodDecal {
                centre: [point.x as f64, point.y as f64, point.z as f64],
                forward: [forward.x as f64, forward.y as f64, forward.z as f64],
                width,
                depth,
                height,
                roll: if on_wall { (e - 0.5) * 0.5 } else { angle },
                variant: n as u32,
                kind: if on_wall {
                    BloodKind::Wall
                } else {
                    BloodKind::Floor
                },
                mirrored: b > 0.5,
                born: now,
                on: on.brush,
            })
        } else {
            let fall = reach * (0.45 + 0.50 * a);
            let above = Vec3::new(
                origin.x + thrown.x * fall as f32,
                origin.y + thrown.y * fall as f32,
                origin.z + thrown.z * fall as f32,
            );
            walls.surface(above, down, 2048.0).map(|on| BloodDecal {
                centre: [on.at.x as f64, on.at.y as f64, on.at.z as f64],
                forward: [
                    on.inward().x as f64,
                    on.inward().y as f64,
                    on.inward().z as f64,
                ],
                width,
                depth: on.depth(depth),
                height,
                roll: angle,
                variant: n as u32,
                kind: BloodKind::Floor,
                mirrored: b > 0.5,
                born: now,
                on: on.brush,
            })
        };

        if let Some(decal) = decal {
            let most = if level >= VERHOEVEN {
                MAX_VERHOEVEN_DECALS
            } else {
                MAX_BLOOD_DECALS
            };
            if blood.len() >= most {
                blood.remove(0);
            }
            blood.push(decal);
            changed = true;
        }
    }
    if changed {
        *version = version.wrapping_add(1);
    }
}

/// What gore level [`VERHOEVEN`] adds to [`spawn_blood`]'s marks: blood
/// thrown every way, back at the shooter and up at the ceiling too, a pool
/// under the victim, squibs that burst from each side of it; and at a kill
/// far more of all of it. No fountains (owner).
#[allow(clippy::too_many_arguments)]
fn verhoeven(
    blood: &mut Vec<BloodDecal>,
    version: &mut u64,
    serial: &mut u64,
    spurts: &mut Vec<BloodSpurt>,
    bleeding: &[([f64; 3], Vec3)],
    burst: &[([f64; 3], Vec3)],
    walls: &Walls<'_>,
    now: f64,
) {
    spurts.retain(|s| now - s.born < s.lasts + BloodSpurt::AIR);
    // The pellets of one shot in one victim are one wound.
    let mut wounds: Vec<([f64; 3], Vec3)> = Vec::new();
    for &(at, d) in bleeding {
        if !wounds.iter().any(|w| w.0 == at) {
            wounds.push((at, d));
        }
    }
    for (at, d) in wounds {
        let dead = burst.iter().any(|b| b.0 == at);
        let origin = Vec3::new(at[0] as f32, at[1] as f32, at[2] as f32);
        let (thrown, pools) = if dead { (56, 7) } else { (16, 2) };
        for k in 0..thrown + pools {
            *serial = serial.wrapping_add(1);
            let n = *serial;
            let r = |s: f64| (n as f64 * s).fract();
            let (a, b, c, e) = (
                r(0.618_033_988_75),
                r(0.754_877_666_25),
                r(0.569_840_290_99),
                r(0.819_172_513_39),
            );
            let turn = a * std::f64::consts::TAU;
            let pool = k >= thrown;
            let dir = if pool {
                Vec3::new(
                    det::cos(turn) as f32 * 0.35,
                    -1.0,
                    det::sin(turn) as f32 * 0.35,
                )
            } else {
                // Every way, more of it onward than back.
                let y = 0.95 - 1.7 * b;
                let flat = (1.0 - y * y).max(0.0).sqrt();
                Vec3::new(
                    (det::cos(turn) * flat) as f32 + d.x * 0.6,
                    y as f32,
                    (det::sin(turn) * flat) as f32 + d.z * 0.6,
                )
            };
            let dir = glm_normalize(dir);
            let reach = if dead { 900.0 } else { 600.0 };
            let Some(on) = walls.surface(origin, dir, reach) else {
                continue;
            };
            let p = on.at;
            let width = if pool {
                110.0 + 130.0 * c
            } else {
                40.0 + 150.0 * c * c
            };
            let (on_wall, into) = (on.is_wall(), on.inward());
            if blood.len() >= MAX_VERHOEVEN_DECALS {
                blood.remove(0);
            }
            blood.push(BloodDecal {
                centre: [p.x as f64, p.y as f64, p.z as f64],
                forward: [into.x as f64, into.y as f64, into.z as f64],
                width,
                depth: on.depth((width * 0.6).max(28.0)),
                height: width * (0.7 + 0.8 * e),
                roll: if on_wall { (e - 0.5) * 0.9 } else { turn },
                variant: n as u32,
                kind: if on_wall {
                    BloodKind::Wall
                } else {
                    BloodKind::Floor
                },
                mirrored: b > 0.5,
                born: now,
                on: on.brush,
            });
        }
        *version = version.wrapping_add(1);
        let mut spurt = |dir: [f64; 3], speed, spread, drops, lasts| {
            *serial = serial.wrapping_add(1);
            spurts.push(BloodSpurt {
                from: at,
                dir,
                speed,
                spread,
                drops,
                lasts,
                seed: *serial,
                born: now,
            });
        };
        let d = [d.x as f64, d.y as f64, d.z as f64];
        // Out behind it, and back at the shooter.
        spurt([d[0], d[1] + 0.35, d[2]], 420.0, 0.45, 140, 0.08);
        spurt([-d[0], -d[1] + 0.45, -d[2]], 260.0, 0.5, 90, 0.08);
        if dead {
            spurt([0.0, 0.5, 0.0], 400.0, 1.0, 600, 0.05);
        }
    }
}

/// Where a ray first is within all of the planes `n . x <= d`, and the plane
/// it came in by (against its way, from within).
fn meet_planes(
    normals: &[DVec3],
    offsets: &[f64],
    o: DVec3,
    d: DVec3,
    reach: f64,
) -> Option<(f64, [f64; 3])> {
    let (mut enter, mut leave) = (0.0f64, reach);
    let mut by = -d;
    for (n, k) in normals.iter().zip(offsets) {
        let out = n.x * o.x + n.y * o.y + n.z * o.z - k;
        let go = n.x * d.x + n.y * d.y + n.z * d.z;
        if go.abs() < 1e-12 {
            if out > 0.0 {
                return None;
            }
            continue;
        }
        let t = -out / go;
        if go > 0.0 {
            leave = leave.min(t);
        } else if t > enter {
            (enter, by) = (t, *n);
        }
    }
    (enter <= leave).then_some((enter, by.into()))
}

/// [`meet_planes`] of a box (centre and half).
fn meet_box(b: &[f64; 6], o: DVec3, d: DVec3, reach: f64) -> Option<(f64, [f64; 3])> {
    let side = |x, y, z| DVec3::new(x, y, z);
    let normals = [
        side(1.0, 0.0, 0.0),
        side(-1.0, 0.0, 0.0),
        side(0.0, 1.0, 0.0),
        side(0.0, -1.0, 0.0),
        side(0.0, 0.0, 1.0),
        side(0.0, 0.0, -1.0),
    ];
    let offsets = [
        b[0] + b[3],
        b[3] - b[0],
        b[1] + b[4],
        b[4] - b[1],
        b[2] + b[5],
        b[5] - b[2],
    ];
    meet_planes(&normals, &offsets, o, d, reach)
}

/// What stops shots and projectiles but the physics Props: the world's
/// brushes, the mesh proxies of curves and Props, and the Props that
/// collide as a box (`_collision_brushes_cache`).
pub struct Walls<'a> {
    pub world: &'a World,
    pub solver: &'a GeoCache,
    /// Where movers and physics brushes are.
    pub runtime: crate::brush_bodies::PlayRuntime<'a>,
    pub meshes: &'a MeshWorld,
    pub grid: &'a SpatialGrid,
    /// The physics Props: shots are stopped by them elsewhere, marks lie on
    /// them as on all else ([`surface`](Self::surface)).
    pub props: &'a PropPhysics,
}

/// Where a mark lies.
struct Surface {
    at: Vec3,
    /// Out of the surface.
    normal: Vec3,
    /// Its shape is only known roughly (a model that collides as a box):
    /// what is seen of it may lie deeper.
    rough: bool,
    brush: Option<LiesOn>,
}

/// What a line meets first: how far off, out of its surface, whether its
/// shape is only known roughly, and the brush, if it is one.
type FirstMet = (f64, [f64; 3], bool, Option<Handle>);

impl Surface {
    /// How deep a mark reaches that is `depth` deep on a surface known well.
    fn depth(&self, depth: f64) -> f64 {
        if self.rough {
            depth.max(ROUGH_DEPTH)
        } else {
            depth
        }
    }
    /// The way into the surface.
    fn inward(&self) -> Vec3 {
        Vec3::new(-self.normal.x, -self.normal.y, -self.normal.z)
    }
    fn is_wall(&self) -> bool {
        self.normal.y.abs() < 0.6
    }
}

impl Walls<'_> {
    /// The nearest thing that stops `what` (a [`shots`] bit) along the ray:
    /// how far it is, out of its surface, and whether its shape is only
    /// known roughly. By the shapes as they are (a slope, a curve, a model's
    /// triangles), not by the boxes round them. From within a solid, 0.
    fn meet(
        &self,
        what: u8,
        o: [f64; 3],
        d: [f64; 3],
        reach: f64,
    ) -> Option<FirstMet> {
        let (lo, ld) = (DVec3::from(o), DVec3::from(d));
        let mut best = reach;
        let mut found: Option<([f64; 3], bool, Option<Handle>)> = None;
        let store = &self.world.brushes;
        for a in self.that_stop(what, o, d, reach) {
            if let Some(row) = a.filed {
                if intersect_ray_aabb(o, d, self.grid.row_bounds(row), best).is_none() {
                    continue;
                }
            }
            let runtime = self.runtime.runtime(store.handle(a.row));
            let record = &store.records[a.row];
            let (p, u, convex, b) =
                placement::ray_to_shape_parts(record, self.solver, runtime.as_ref(), lo, ld);
            let hit = match &convex {
                Some(c) => meet_planes(&c.normals, &c.offsets, p, u, best),
                None => meet_box(&b, p, u, best),
            };
            let Some((t, mut n)) = hit.filter(|h| h.0 < best || found.is_none()) else {
                continue;
            };
            let turn = runtime.filter(|r| r.angle != 0.0);
            if let Some(r) = turn.and_then(|r| placement::rotation_matrix(r.axis, r.angle)) {
                n = [0, 1, 2].map(|k| r[k][0] * n[0] + r[k][1] * n[1] + r[k][2] * n[2]);
            }
            (best, found) = (t, Some((n, false, Some(store.handle(a.row)))));
        }
        for proxy in self.meshes.there() {
            let (lo, hi) = mesh_bounds64(proxy.bounds);
            let round = [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]];
            if intersect_ray_aabb(o, d, &round, best).is_none() {
                continue;
            }
            for tri in proxy.triangles.iter() {
                let t = ray_mesh(std::slice::from_ref(tri), o, d, best);
                if t < best || (t <= best && found.is_none()) {
                    let [a, b, c] = tri.0;
                    let (e, f) = (
                        DVec3::from(b) - DVec3::from(a),
                        DVec3::from(c) - DVec3::from(a),
                    );
                    let n = DVec3::new(
                        e.y * f.z - e.z * f.y,
                        e.z * f.x - e.x * f.z,
                        e.x * f.y - e.y * f.x,
                    );
                    // (A model's few pieces are not all of what is seen.)
                    let of = Some(proxy.source).filter(|&h| self.world.brushes.row(h).is_some());
                    (best, found) = (t, Some((<[f64; 3]>::from(n), of.is_none(), of)));
                }
            }
        }
        for row in self.grid.scenery_along(o, d, best) {
            let b = self.grid.row_bounds(row);
            let mid = |k: usize| (b[k] + b[k + 3]) * 0.5;
            let half = |k: usize| (b[k + 3] - b[k]) * 0.5;
            let round = [mid(0), mid(1), mid(2), half(0), half(1), half(2)];
            let hit = meet_box(&round, lo, ld, best);
            if let Some((t, n)) = hit.filter(|h| h.0 < best || found.is_none()) {
                (best, found) = (t, Some((n, true, None)));
            }
        }
        let (n, rough, of) = found?;
        Some((best, n, rough, of))
    }

    /// Where something thrown along the ray leaves its mark: on whatever is
    /// there, loose Props too.
    fn surface(&self, origin: Vec3, dir: Vec3, reach: f64) -> Option<Surface> {
        let o = [
            f64::from(origin.x),
            f64::from(origin.y),
            f64::from(origin.z),
        ];
        let d = [f64::from(dir.x), f64::from(dir.y), f64::from(dir.z)];
        let mut met = self.meet(shots::RAY, o, d, reach);
        let near = met.map_or(reach, |m| m.0);
        if let Some(t) = self.props.stops_shot(self.world, o, d, near, &[]) {
            if t < near {
                met = Some((t, d.map(|v| -v), true, None));
            }
        }
        let (at, n, rough, of) = met?;
        // (A triangle has two sides: out is toward where it came from.)
        let toward = n[0] * d[0] + n[1] * d[1] + n[2] * d[2];
        let n = if toward > 0.0 { n.map(|v| -v) } else { n };
        let n = Vec3::new(n[0] as f32, n[1] as f32, n[2] as f32);
        (glm_length(n) > 1e-9).then(|| Surface {
            at: origin + vmul(dir, at),
            normal: glm_normalize(n),
            rough,
            brush: of.and_then(|h| {
                let record = &self.world.brushes.records[self.world.brushes.row(h)?];
                let b = placement::world_box(record, self.solver, None);
                Some(LiesOn::new(h, [b[0], b[1], b[2]], self.runtime.runtime(h)))
            }),
        })
    }

    /// The brushes that stop `what` (a [`shots`] bit) of those the line may
    /// meet, in order: from the grid's columns, and from the records where
    /// it cannot say.
    fn that_stop(
        &self,
        what: u8,
        o: [f64; 3],
        d: [f64; 3],
        reach: f64,
    ) -> impl Iterator<Item = Along> + '_ {
        let movers = self.runtime.movers.generation();
        let store = &self.world.brushes;
        let read = |row| Along { row, filed: None };
        self.grid
            .brushes_along(self.world, movers, o, d, reach)
            .unwrap_or_else(|| (0..store.len()).map(read).collect())
            .into_iter()
            .filter(move |a| {
                let is = || match a.filed {
                    Some(row) => self.grid.row_shots(row),
                    None => classify::shots(&store.records[a.row]),
                };
                !store.hidden(a.row) && is() & what != 0
            })
    }
    /// Whether a projectile meets a wall on its way from one point to the next.
    pub(crate) fn stop(&self, from: [f64; 3], to: [f64; 3]) -> bool {
        let way = [0, 1, 2].map(|k| to[k] - from[k]);
        let long = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt();
        let way = if long > 0.0 {
            way.map(|v| v / long)
        } else {
            way
        };
        self.first(from, way, long).is_some()
    }

    /// `_first_wall(start, direction, reach, rows, brushes)`: the distance
    /// along the unit ray to the first of them within `reach`.
    pub(crate) fn first(&self, start: [f64; 3], u: [f64; 3], reach: f64) -> Option<f64> {
        self.meet(shots::PROJECTILE, start, u, reach).map(|m| m.0)
    }

    /// `_trace_brushes(rows, ray_origin, ray_dir, reach)`: `(distance,
    /// point)` of the nearest blocking brush, or `(inf, None)`. The world's
    /// brushes in order, then the mesh proxies and the Props' boxes; the
    /// first at the least distance wins.
    pub fn trace(&self, origin: Vec3, dir: Vec3, reach: f64) -> (f64, Option<Vec3>) {
        let o = [
            f64::from(origin.x),
            f64::from(origin.y),
            f64::from(origin.z),
        ];
        let d = [f64::from(dir.x), f64::from(dir.y), f64::from(dir.z)];
        match self.meet(shots::RAY, o, d, reach) {
            Some((at, ..)) => (at, Some(origin + vmul(dir, at))),
            None => (f64::INFINITY, None),
        }
    }
}

/// How far along a ray a player is hit: their hull, or for a flyer the same
/// sphere as a flying monster of that size has.
pub(crate) fn ray_player(o: [f64; 3], d: [f64; 3], p: &crate::players::PlayerSlot) -> Option<f64> {
    let half = crate::portals::Portals::player_half(&p.body);
    if p.arms.is_mouth() {
        let (centre, radius) = crate::targets::Sphere::FLYER.at(flyer_middle(p));
        return ray_sphere(o, d, centre, radius);
    }
    let at = p.pos();
    let lo = std::array::from_fn(|k| at[k] - half[k]);
    let hi = std::array::from_fn(|k| at[k] + half[k]);
    ray_box(o, d, lo, hi)
}

/// The middle of a player who is a flyer, as it is seen: it is higher than
/// its hull, and both have their feet in one place.
fn flyer_middle(p: &crate::players::PlayerSlot) -> [f64; 3] {
    let more = (crate::play_camera::FLYER * 0.5 - f64::from(p.body.half.y)).max(0.0);
    let (at, up) = (p.pos(), p.body.view_up.unwrap_or([0.0, 1.0, 0.0]));
    std::array::from_fn(|k| at[k] + up[k] * more)
}

/// `hit_sphere(pos, props)`: the sphere player shots and melee test for a
/// monster at `pos` (the centre of its billboard).
pub fn hit_sphere(pos: [f64; 3], props: &Map) -> ([f64; 3], f64) {
    crate::targets::Sphere::of(props).at(pos)
}

/// `_trace_monsters` for one ray: the monster rows it meets before its
/// wall, nearest first (ties to the first in things order), into `out` as
/// `(t, row)`.
pub fn trace_monsters(
    origin: Vec3,
    dir: Vec3,
    reach: f64,
    wall: f64,
    centres: &[[f32; 3]],
    radii: &[f64],
    out: &mut Vec<(f64, usize)>,
) {
    out.clear();
    let a = ((dir.x * dir.x + dir.y * dir.y) + dir.z * dir.z) as f64;
    for (row, (c, &radius)) in centres.iter().zip(radii).enumerate() {
        let oc = [origin.x - c[0], origin.y - c[1], origin.z - c[2]];
        let b = 2.0 * (((oc[0] * dir.x + oc[1] * dir.y) + oc[2] * dir.z) as f64);
        let c = ((oc[0] * oc[0] + oc[1] * oc[1]) + oc[2] * oc[2]) as f64 - radius * radius;
        let disc = b * b - 4.0 * a * c;
        let real = disc >= 0.0;
        let root = if real { disc } else { 0.0 }.sqrt();
        let mut t = (-b - root) / (2.0 * a);
        // A point-blank shot can start inside the sphere: the hit is here.
        let far_t = (-b + root) / (2.0 * a);
        if c <= 0.0 && far_t >= 0.0 {
            t = 0.0;
        }
        if real && 0.0 <= t && t <= reach && t < wall {
            out.push((t, row));
        }
    }
    out.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap().then(x.1.cmp(&y.1)));
}

/// Whether a pellet that meets a monster's sphere meets what is seen of it
/// too, and does not pass beside: the sphere is half as wide again as its
/// picture, which is kind to a single bullet and would catch a whole cone.
fn meets_body(origin: Vec3, dir: Vec3, centre: [f32; 3], radius: f64) -> bool {
    let along = (dir.x * dir.x + dir.z * dir.z).sqrt();
    let (x, z) = (centre[0] - origin.x, centre[2] - origin.z);
    // (From straight above or below there is no beside.)
    along < 0.2 || (x * dir.z - z * dir.x).abs() / along <= radius as f32 * (2.0 / 3.0)
}

/// Whom a pellet meets: a monster by its row in the snapshot.
#[derive(Clone, Copy, PartialEq)]
enum Met {
    Monster(usize),
    Player(u32),
    Barrel(Handle),
}

/// `_wound(weapon, monster)`: more blood on its sprite per hit.
fn wound(world: &mut World, weapon: &WeaponSpec, monster: Handle, gore: usize) {
    let (light, heavy) = WOUND_PER_HIT[gore.min(WOUND_PER_HIT.len() - 1)];
    let is_heavy = weapon.pellets > 1 || weapon.damage >= BLOOD_HEAVY_DAMAGE;
    let before = world
        .things
        .row(monster)
        .and_then(|r| world.things.props[r].get("_wounds"))
        .and_then(py_int)
        .unwrap_or(0);
    let after = WOUND_STEPS.min(before + if is_heavy { heavy } else { light });
    if after != before {
        world.set_thing_property(monster, "_wounds", Value::Int(after));
    }
}

/// `_ray_sphere(...)`: distance along the unit ray to where it enters the
/// sphere (0 when it starts inside), or `None`.
pub fn ray_sphere(start: [f64; 3], u: [f64; 3], centre: [f64; 3], radius: f64) -> Option<f64> {
    let o = [
        start[0] - centre[0],
        start[1] - centre[1],
        start[2] - centre[2],
    ];
    let b = o[0] * u[0] + o[1] * u[1] + o[2] * u[2];
    let c = o[0] * o[0] + o[1] * o[1] + o[2] * o[2] - radius * radius;
    if c <= 0.0 {
        return Some(0.0);
    }
    if b >= 0.0 {
        return None;
    }
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    Some(-b - disc.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::TickInput;
    use crate::session::{PlaySession, TICK_DT};

    fn armed(slot: usize) -> Arms {
        let mut a = Arms::default();
        a.give_weapon(slot, false);
        a
    }

    /// tests/engine/test_rocket_launcher.py::test_a_switch_lowers_the_old_weapon_then_raises_the_new_one,
    /// test_no_shot_goes_off_while_weapons_are_switched: the first weapon comes up from
    /// out of sight; a switch lowers the one in hand, then raises the new
    /// one, in `SWITCH_TIME` seconds; no shot goes off meanwhile.
    #[test]
    fn switch_lowers_then_raises() {
        let mut a = Arms::default();
        a.give_weapon(0, true);
        assert_eq!((a.switch, a.weapon_offset), (Some(Phase::Raise), 1.0));
        assert_eq!(a.shown_weapon(), (Some(0), 1.0));
        assert!(!a.shot_ready(10.0));
        // The first tick of the raise: the oracle's weapon_offset on
        // BigWorld_streaming_test at tick 1.
        a.advance_switch(TICK_DT);
        assert_eq!(a.weapon_offset, 0.8567265447845805);
        for _ in 0..12 {
            a.advance_switch(TICK_DT);
        }
        assert_eq!(a.weapon_offset, 0.0010717828798186156);
        a.advance_switch(TICK_DT);
        assert_eq!((a.switch, a.hud_weapon, a.weapon_offset), (None, None, 0.0));
        assert!(a.shot_ready(10.0));

        a.give_weapon(1, true);
        assert_eq!(a.active, Some(1));
        assert_eq!((a.switch, a.hud_weapon), (Some(Phase::Lower), Some(0)));
        let mut ticks = 0;
        let mut raised = false;
        while a.switching() {
            a.advance_switch(TICK_DT);
            raised |= a.switch == Some(Phase::Raise);
            if raised && a.switching() {
                assert_eq!(a.hud_weapon, Some(1));
            }
            ticks += 1;
        }
        assert!((23..=25).contains(&ticks), "{ticks} ticks for 0.4 s");
    }

    /// tests/engine/test_rocket_launcher.py::test_choosing_again_mid_switch_retargets_it,
    /// test_choosing_the_weapon_in_hand_switches_nothing, and
    /// tests/engine/test_item_runtime.py::test_slot_keys_switch_only_to_weapons_the_player_has. The weapon going
    /// down chosen again comes back up from where it is; another chosen
    /// while one comes up sends it back down.
    #[test]
    fn switch_retargets_from_where_it_is() {
        let mut a = armed(0);
        a.give_weapon(1, false);
        a.active = Some(0);
        a.select_slot(2);
        for _ in 0..5 {
            a.advance_switch(TICK_DT);
        }
        let offset = a.weapon_offset;
        assert!(offset > 0.0 && offset < 1.0);
        a.select_slot(1); // the one going down: back up
        assert_eq!((a.switch, a.active), (Some(Phase::Raise), Some(0)));
        a.advance_switch(TICK_DT);
        assert!(a.weapon_offset < offset);
        a.select_slot(2); // down again, from where it is
        assert_eq!(a.switch, Some(Phase::Lower));
        assert_eq!(a.weapon_switch_serial, 3);
        // A slot the player does not have does nothing.
        a.select_slot(3);
        assert_eq!(a.weapon_switch_serial, 3);
        // In hand and at rest: no switch.
        let mut b = armed(0);
        b.select_slot(1);
        assert_eq!((b.switch, b.weapon_switch_serial), (None, 1));
    }

    /// tests/engine/test_item_runtime.py::test_a_second_shotgun_pickup_adds_no_ammo,
    /// test_a_weapon_with_no_ammo_does_not_fire,
    /// test_default_custom_items_are_held_but_never_fire: ammunition is granted the first
    /// time a weapon is picked up; a cooldown and an empty pool hold fire.
    #[test]
    fn ammo_and_cooldown() {
        let mut a = armed(1);
        assert_eq!(a.ammo, 8);
        a.ammo = 3;
        a.give_weapon(1, false);
        assert_eq!(a.ammo, 3, "picking it up again grants nothing");
        assert!(a.shot_ready(100.0));
        a.last_shot = 100.0;
        assert!(!a.shot_ready(100.3));
        assert!(a.shot_ready(100.45));
        a.ammo = 0;
        assert!(!a.shot_ready(200.0));
        // The pistol never runs out.
        let p = armed(0);
        assert_eq!(p.ammo, 0);
        assert!(p.shot_ready(0.0));
        // A display-only item never fires.
        assert!(!armed(3).shot_ready(0.0));
    }

    /// tests/engine/test_weapon_lowers_for_screens.py::test_the_weapon_lowers_for_a_focused_screen_and_comes_back_up: lowered over
    /// the down time of a switch, raised over the up time; no shot while
    /// lowered.
    #[test]
    fn gui_lower_goes_down_and_up() {
        let mut a = armed(0);
        a.advance_gui_lower(TICK_DT, true);
        assert_eq!(a.gui_lower, TICK_DT / (0.4 * 0.44));
        assert!(!a.shot_ready(5.0));
        for _ in 0..20 {
            a.advance_gui_lower(TICK_DT, true);
        }
        assert_eq!(a.gui_lower, 1.0);
        assert_eq!(a.shown_weapon(), (Some(0), 1.0));
        for _ in 0..20 {
            a.advance_gui_lower(TICK_DT, false);
        }
        assert_eq!(a.gui_lower, 0.0);
        assert!(a.shot_ready(5.0));
    }

    /// `_scatter` (no Python test of its own): unchanged at spread
    /// 0, a unit vector inside the cone otherwise, the same every shot.
    #[test]
    fn scatter_is_a_fixed_cone() {
        let d = glm_normalize(Vec3::new(0.3, 0.1, -0.9));
        assert_eq!(scatter(d, 0.0, [3, 8], 1.0), d);
        for pellet in 0..8 {
            let s = scatter(d, 4.0, [pellet, 8], 0.0);
            assert!((glm_length(s) - 1.0).abs() < 1e-6);
            let cos = s.x * d.x + s.y * d.y + s.z * d.z;
            assert!(
                cos > det::cos((4.0f32).to_radians()) - 1e-4,
                "pellet {pellet}"
            );
            assert_eq!(s, scatter(d, 4.0, [pellet, 5], 0.0));
        }
        // Straight up: the cone's frame falls back to +x.
        let up = scatter(Vec3::new(0.0, 1.0, 0.0), 4.0, [1, 8], 0.0);
        assert!(up.y > 0.99);
    }

    /// `intersect_ray_aabb` (no Python test of its own).
    #[test]
    fn slab_test() {
        let b = [-1.0, -1.0, 4.0, 1.0, 1.0, 6.0];
        assert_eq!(
            intersect_ray_aabb([0.0; 3], [0.0, 0.0, 1.0], &b, 100.0),
            Some(4.0)
        );
        assert_eq!(intersect_ray_aabb([0.0; 3], [0.0, 0.0, 1.0], &b, 3.0), None);
        assert_eq!(
            intersect_ray_aabb([2.0, 0.0, 0.0], [0.0, 0.0, 1.0], &b, 100.0),
            None
        );
        // Starting inside: distance 0.
        assert_eq!(
            intersect_ray_aabb([0.0, 0.0, 5.0], [0.0, 0.0, 1.0], &b, 100.0),
            Some(0.0)
        );
    }

    /// tests/engine/test_monster_hit_volume.py::test_the_hit_sphere_sits_on_the_drawn_sprite
    /// (`hit_sphere`, `_trace_monsters`):
    /// the sphere sits just under the middle of the sprite; nearest first,
    /// a wall in front hides a monster, point blank counts.
    #[test]
    fn monster_spheres() {
        let mut p = Map::new();
        p.insert("sprite_width", Value::Float(128.0));
        p.insert("sprite_height", Value::Float(192.0));
        let (centre, radius) = hit_sphere([0.0, 96.0, 0.0], &p);
        assert_eq!(centre, [0.0, 86.4, 0.0]);
        assert_eq!(radius, 96.0);
        assert_eq!(hit_sphere([0.0; 3], &Map::new()).1, 51.2);

        let centres = [[0.0f32, 0.0, 300.0], [0.0, 0.0, 100.0], [500.0, 0.0, 0.0]];
        let radii = [50.0, 50.0, 50.0];
        let mut out = Vec::new();
        let o = Vec3::new(0.0, 0.0, 0.0);
        let d = Vec3::new(0.0, 0.0, 1.0);
        trace_monsters(o, d, 1000.0, f64::INFINITY, &centres, &radii, &mut out);
        assert_eq!(out, [(50.0, 1), (250.0, 0)]);
        trace_monsters(o, d, 1000.0, 200.0, &centres, &radii, &mut out);
        assert_eq!(out, [(50.0, 1)]);
        trace_monsters(o, d, 40.0, f64::INFINITY, &centres, &radii, &mut out);
        assert!(out.is_empty());
        let inside = Vec3::new(0.0, 0.0, 90.0);
        trace_monsters(inside, d, 1000.0, f64::INFINITY, &centres, &radii, &mut out);
        assert_eq!(out[0], (0.0, 1));
    }

    #[test]
    fn ray_sphere_and_mesh() {
        assert_eq!(
            ray_sphere([0.0; 3], [0.0, 0.0, 1.0], [0.0, 0.0, 10.0], 2.0),
            Some(8.0)
        );
        assert_eq!(
            ray_sphere([0.0; 3], [0.0, 0.0, -1.0], [0.0, 0.0, 10.0], 2.0),
            None
        );
        assert_eq!(
            ray_sphere([0.0, 0.0, 9.0], [1.0, 0.0, 0.0], [0.0, 0.0, 10.0], 2.0),
            Some(0.0)
        );
        let tri: fio_physics::mesh::Tri = (
            [[-1.0, -1.0, 5.0], [1.0, -1.0, 5.0], [0.0, 1.0, 5.0]],
            [0.0, 0.0, -1.0],
        );
        assert_eq!(ray_mesh(&[tri], [0.0; 3], [0.0, 0.0, 1.0], 100.0), 5.0);
        assert_eq!(
            ray_mesh(&[tri], [0.0; 3], [0.0, 0.0, 1.0], 4.0),
            f64::INFINITY
        );
        assert_eq!(
            ray_mesh(&[tri], [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], 100.0),
            f64::INFINITY
        );
    }

    fn arena(things: &str, start_extra: &str) -> World {
        let doc = fio_json::parse(&format!(
            r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[4096,16,4096],"id":"floor"}},{{"pos":[0,128,-1000],"size":[4096,512,16],"id":"wall"}}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"PlayerStart","primary":true,"creation_index":0,"angle":90{start_extra}}}}},{things}]}}"#
        ))
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    fn shoot(s: &mut PlaySession, w: &mut World) {
        s.step(
            w,
            &TickInput {
                shoot: true,
                ..Default::default()
            },
        );
    }

    /// tests/engine/test_item_runtime.py::test_play_starts_unarmed_with_the_maps_registry,
    /// test_hitscan_marks_the_wall_it_misses_onto, and
    /// tests/engine/test_starting_weapon.py::test_each_gun_is_awarded_in_hand_with_its_ammunition: unarmed, the
    /// fire button does nothing; with the pistol a shot at a wall leaves a
    /// mark where the ray struck and a noise at the eye, kept 3 seconds.
    #[test]
    fn a_shot_at_a_wall_marks_it_and_is_heard() {
        let mut w = arena(r#"{"type":"light","pos":[0,200,0],"properties":{}}"#, "");
        let mut s = PlaySession::start(&mut w).unwrap();
        shoot(&mut s, &mut w);
        assert_eq!((s.players.arms.shots, s.gunfire.marks.len()), (0, 0));
        s.stop(&mut w);

        let mut w = arena(
            r#"{"type":"light","pos":[0,200,0],"properties":{}}"#,
            r#","starting_weapon":"gun1""#,
        );
        let mut s = PlaySession::start(&mut w).unwrap();
        assert_eq!(s.players.arms.active_id(), Some("gun1"));
        for _ in 0..30 {
            s.step(&mut w, &TickInput::default());
        }
        shoot(&mut s, &mut w);
        assert_eq!(s.players.arms.shots, 1);
        let mark = s.gunfire.marks[0];
        // The start faces -z: the wall's near face is at z = -992.
        assert_eq!(mark.pos.z, -992.0);
        assert!((mark.pos.x - s.players.body.pos.x).abs() < 1e-6);
        let noise = &s.monsters.combat.noise.events;
        assert_eq!(noise.len(), 1);
        assert_eq!(noise[0].source, "gunfire");
        assert_eq!(noise[0].pos[1], s.eye_now().pos[1] as f32 as f64);
        // Kept 3 seconds: on the session clock (see the module's note) 180
        // ticks is a hair under that, so it goes on the 181st.
        for _ in 0..180 {
            s.step(&mut w, &TickInput::default());
        }
        assert_eq!(s.monsters.combat.noise.events.len(), 1);
        s.step(&mut w, &TickInput::default());
        assert!(s.monsters.combat.noise.events.is_empty());
        // The mark fades after 20 seconds, likewise on the 1201st tick.
        for _ in 0..(20 * 60 - 181) {
            s.step(&mut w, &TickInput::default());
        }
        assert_eq!(s.gunfire.marks.len(), 1);
        s.step(&mut w, &TickInput::default());
        assert!(s.gunfire.marks.is_empty());
        s.stop(&mut w);
    }

    const MONSTER: &str = r#"{"type":"monster","pos":[0,96,-400],"properties":{"name":"M","health":60,"sprite_width":128,"sprite_height":192,"wake_on_sight":false,"triggered":true}}"#;

    /// tests/engine/test_monster_hit_volume.py::test_a_pistol_shot_at_the_body_hurts_bleeds_and_kills,
    /// tests/engine/test_hitscan_snapshot.py::test_a_monster_dead_before_the_shot_is_not_in_the_snapshot: each pistol
    /// shot takes 25 health and wounds the sprite; the third kills, the
    /// body is passed over by later shots (which mark the wall behind), and
    /// a shot that hits makes no noise.
    #[test]
    fn disabling_gore_clears_existing_decals() {
        let mut arms = Gunfire::default();
        arms.blood.push(BloodDecal {
            centre: [0.0; 3],
            forward: [0.0, -1.0, 0.0],
            width: 24.0,
            depth: 28.0,
            height: 32.0,
            roll: 0.0,
            variant: 0,
            kind: BloodKind::Floor,
            mirrored: false,
            on: None,
            born: 0.0,
        });
        let before = arms.blood_version;
        arms.set_gore_level(0);
        assert!(arms.blood.is_empty());
        assert_eq!(arms.blood_version, before + 1);
    }

    /// Blood lies flat on the face it hit, whatever way it flew.
    #[test]
    fn blood_lies_square_on_what_it_hits() {
        let mut w = arena(MONSTER, r#","starting_weapon":"gun2""#);
        let mut s = PlaySession::start(&mut w).unwrap();
        s.gunfire.set_gore_level(3);
        for _ in 0..30 {
            s.step(&mut w, &TickInput::default());
        }
        shoot(&mut s, &mut w);
        assert!(!s.gunfire.blood.is_empty());
        for m in &s.gunfire.blood {
            let along = m.forward.iter().filter(|v| v.abs() == 1.0).count();
            assert_eq!(along, 1, "{:?}", m.forward);
            assert_eq!(m.kind == BloodKind::Wall, m.forward[1] == 0.0);
        }
        s.stop(&mut w);
    }

    /// Level 3 throws blood behind the victim, in front of it and on the
    /// floor, and into the air; level 2 does not.
    #[test]
    fn verhoeven_spares_nothing() {
        let blood = |level: usize| {
            let mut w = arena(MONSTER, r#","starting_weapon":"gun2""#);
            let mut s = PlaySession::start(&mut w).unwrap();
            s.gunfire.set_gore_level(level);
            for _ in 0..30 {
                s.step(&mut w, &TickInput::default());
            }
            shoot(&mut s, &mut w);
            assert_eq!(w.things.props[1].get("dead"), Some(&Value::Bool(true)));
            let made = (s.gunfire.blood.clone(), s.gunfire.spurts.clone());
            s.stop(&mut w);
            made
        };
        let (marks, spurts) = blood(VERHOEVEN);
        assert!(marks.len() > 40, "{}", marks.len());
        assert!(marks.len() <= MAX_VERHOEVEN_DECALS);
        assert!(
            marks.iter().any(|m| m.centre[2] > -350.0),
            "back at the shooter"
        );
        assert!(marks.iter().any(|m| m.centre[2] < -450.0), "behind it");
        // (No fountain: whatever flies is soon down.)
        assert_eq!(spurts.len(), 3);
        let s = spurts[2];
        let up = (0..s.drops).filter_map(|k| s.drop_at(k, s.born + 0.2));
        assert!(up.count() > 300);
        assert!((0..s.drops).all(|k| s.drop_at(k, s.born + 3.0).is_none()));
        let (fewer, none) = blood(2);
        assert!(fewer.len() * 3 < marks.len() && none.is_empty());
    }

    /// A mark on a brush that turns and travels stays where it is on it, and
    /// comes home with it.
    #[test]
    fn a_mark_goes_along_with_its_brush() {
        let (home, axis) = ([100.0, 50.0, -20.0], [0.0, 0.0, 1.0]);
        let at = |c: Carried, p: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|i| {
                c.2[i] + (0..3).map(|k| c.0[i][k] * (p[k] - c.1[k])).sum::<f64>()
            })
        };
        let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9);
        let brush = fio_world::Handle { slot: 0, gen: 0 };
        let spun = |c, angle| Some(placement::Runtime::spun(c, axis, angle));
        // Left while it stood a quarter round, thirty beyond its middle.
        let on = LiesOn::new(brush, home, spun(home, 90.0));
        assert!(on.carried(spun(home, 90.0)).is_none());
        let mark = [100.0, 80.0, -20.0];
        let half = on.carried(spun([100.0, 60.0, -20.0], 180.0)).unwrap();
        assert!(near(at(half, mark), [70.0, 60.0, -20.0]), "{:?}", at(half, mark));
        assert!(near(at(on.carried(None).unwrap(), mark), [130.0, 50.0, -20.0]));
        // In a match: on the wall behind whom it hit, and on the floor.
        let mut w = arena(MONSTER, r#","starting_weapon":"gun2""#);
        let mut s = PlaySession::start(&mut w).unwrap();
        s.gunfire.set_gore_level(VERHOEVEN);
        for _ in 0..30 {
            s.step(&mut w, &TickInput::default());
        }
        shoot(&mut s, &mut w);
        let on: std::collections::BTreeSet<u32> =
            s.gunfire.blood.iter().filter_map(|m| Some(m.on?.brush.slot)).collect();
        assert!(!on.is_empty() && s.gunfire.blood.iter().any(|m| m.on.is_some()));
        assert!(on.iter().all(|&b| w.brushes.slot_row(b).is_some()));
    }

    /// A monster a blast kills bursts too, at that level only.
    #[test]
    fn a_blasted_monster_bursts() {
        for (level, spurts) in [(2, 0), (VERHOEVEN, 3)] {
            let mut w = arena(MONSTER, r#","starting_weapon":"gun3""#);
            let mut s = PlaySession::start(&mut w).unwrap();
            s.gunfire.set_gore_level(level);
            for _ in 0..30 {
                s.step(&mut w, &TickInput::default());
            }
            shoot(&mut s, &mut w);
            for _ in 0..60 {
                s.step(&mut w, &TickInput::default());
            }
            assert_eq!(w.things.props[1].get("dead"), Some(&Value::Bool(true)));
            assert_eq!(s.gunfire.spurts.len(), spurts);
            assert!(s.explosions.gibbed.is_empty());
            s.stop(&mut w);
        }
    }

    #[test]
    fn shots_hurt_then_kill_a_monster() {
        let mut w = arena(MONSTER, r#","starting_weapon":"gun1""#);
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..30 {
            s.step(&mut w, &TickInput::default());
        }
        let health = |w: &World| w.things.props[1].get("health").and_then(Value::as_i64);
        shoot(&mut s, &mut w);
        assert_eq!(health(&w), Some(43));
        assert_eq!(
            w.things.props[1].get("_wounds").and_then(Value::as_i64),
            Some(2)
        );
        assert!(
            !s.gunfire.blood.is_empty(),
            "a hit should project blood onto nearby world geometry"
        );
        assert!(s.gunfire.marks.is_empty());
        assert!(s.monsters.combat.noise.events.is_empty());
        for _ in 0..3 {
            shoot(&mut s, &mut w);
        }
        assert_eq!(health(&w), Some(-8));
        assert_eq!(w.things.props[1].get("dead"), Some(&Value::Bool(true)));
        shoot(&mut s, &mut w);
        assert_eq!(health(&w), Some(-8));
        assert_eq!(s.gunfire.marks.len(), 1);
        assert_eq!(s.monsters.combat.noise.events.len(), 1);
        s.stop(&mut w);
        assert_eq!(health(&w), Some(60), "Stop puts the monster back");
    }

    /// tests/engine/test_item_runtime.py::test_the_shotgun_gives_eight_shells_spends_one_and_cools_down: one shot spends one
    /// shell, and the cooldown holds the next for a second.
    #[test]
    fn the_shotgun_spends_ammo_and_cools_down() {
        let mut w = arena(MONSTER, r#","starting_weapon":"gun2""#);
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..30 {
            s.step(&mut w, &TickInput::default());
        }
        shoot(&mut s, &mut w);
        assert_eq!((s.players.arms.shots, s.players.arms.ammo), (1, 7));
        assert_eq!(w.things.props[1].get("dead"), Some(&Value::Bool(true)));
        assert_eq!(
            w.things.props[1].get("_wounds").and_then(Value::as_i64),
            Some(5)
        );
        // 0.4 seconds: 24 ticks, or one more by the session clock.
        for _ in 0..23 {
            shoot(&mut s, &mut w);
        }
        assert_eq!(s.players.arms.shots, 1);
        for _ in 0..2 {
            shoot(&mut s, &mut w);
        }
        assert_eq!((s.players.arms.shots, s.players.arms.ammo), (2, 6));
        s.stop(&mut w);
    }

    /// tests/engine/test_rocket_launcher.py::test_firing_launches_one_rocket_at_950_units_a_second,
    /// tests/engine/test_projectile_sweep.py::test_a_shot_at_the_default_speed_is_never_swept: a rocket flies from the eye at 950
    /// units a second, is swept (15.8 a tick is under the step: not), and
    /// stops in the wall; the shot is heard at once.
    #[test]
    fn a_rocket_flies_to_the_wall() {
        let mut w = arena(
            r#"{"type":"light","pos":[0,200,0],"properties":{}}"#,
            r#","starting_weapon":"gun3""#,
        );
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..30 {
            s.step(&mut w, &TickInput::default());
        }
        shoot(&mut s, &mut w);
        assert_eq!((s.players.arms.rockets, s.players.arms.ammo), (9, 0));
        let store = &s.monsters.combat.projectiles;
        assert_eq!(store.len(), 1);
        assert_eq!(
            store.owner_id[0],
            fio_ai::projectile::PLAYER_PROJECTILE_OWNER
        );
        assert_eq!(store.vel[0][2], -950.0);
        // Launched and stepped once in the same tick.
        assert_eq!(
            store.pos[0][2],
            s.players.body.pos.z + -950.0f32 * (TICK_DT as f32)
        );
        assert_eq!(s.monsters.combat.noise.events.len(), 1);
        let mut ticks = 0;
        while !s.monsters.combat.projectiles.is_empty() {
            s.step(&mut w, &TickInput::default());
            ticks += 1;
            assert!(ticks < 200);
        }
        // 992 units at 15.83 a tick.
        assert_eq!(ticks, 62);
        // It explodes where it stopped: a fireball, heard by the monsters.
        assert_eq!(s.gunfire.projectile_blasts, 1);
        assert_eq!(s.explosions.transient.len(), 1);
        assert_eq!(
            s.monsters.combat.noise.events.last().unwrap().source,
            "explosion"
        );
        s.stop(&mut w);
    }
}

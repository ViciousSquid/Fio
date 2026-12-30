//! Monsters that take health and ammo pickups, and ones with only so much
//! ammunition (Rust only; owner, 2026-12-22; PARITY.md, "Monsters and
//! pickups"). All of it is off unless the monster's properties ask for it,
//! and what a monster has left stands in its own record, so it is saved,
//! streamed and put back by Stop as its health is.
//!
//! What it walks over it takes in the session's pickup tick
//! (`fio_sim::pickups`); here are its shots, and its errands: walking to the
//! nearest pickup it needs, in a clear line, breaking off a fight for it.

use std::sync::Arc;

use fio_json::{Map, Value};
use fio_math::Vec3;
use fio_world::{Handle, World};

use crate::ai::{gdot, pos32, set_pos_v, v3, Cx, MonsterAi};
use crate::constants::*;
use crate::debug::name_of;
use crate::inventory;
use crate::props::{get_str, py_int, truthy};
use crate::roll::Fact;

/// A monster looks for health at half of what it began with,
const LOW_HEALTH: f64 = 0.5;
/// and for ammo (and says `OnLowAmmo`) at a quarter.
const LOW_AMMO: f64 = 0.25;
/// Between two looks round for a pickup.
const LOOK_SECONDS: f64 = 0.5;
/// Before it looks again after giving one up.
const GIVE_UP_SECONDS: f64 = 5.0;
/// No nearer for this long: out of reach.
const STUCK_SECONDS: f64 = 1.0;
/// Its body keeps [`MONSTER_WALL_MARGIN`] clear of walls: a pickup against
/// one it reaches out for from there.
const ARM: f64 = MONSTER_WALL_MARGIN + 40.0;
/// With nothing left to shoot, a walker backs away to this.
const BACK_OFF_DISTANCE: f64 = 768.0;

/// A walk to a pickup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Errand {
    pub pickup: Handle,
    pub best: f64,
    pub stuck: f64,
}

/// Whether the monster has only so many shots.
pub fn limited(p: &Map) -> bool {
    truthy(p, "limited_ammo")
}

/// The shots it has (or began with, by an authored record).
pub fn ammo(p: &Map) -> i64 {
    p.get("ammo")
        .map_or(Some(DEFAULT_AMMO), py_int)
        .unwrap_or(DEFAULT_AMMO)
        .max(0)
}

/// `Ammo` of a monster that does not say.
pub const DEFAULT_AMMO: i64 = 20;

/// The property, and the item's name.
pub const AMMO: &str = "ammo";

/// The item's name of what a rocket launcher shoots, which is counted in the
/// inventory, as the launcher itself is.
pub const ROCKETS: &str = "rockets";
/// The launcher, and what it comes loaded with.
pub const LAUNCHER: &str = "gun3";
pub const LOADED_ROCKETS: i64 = 10;
/// A monster that counts its shots takes rockets up to this many.
pub const MOST_ROCKETS: i64 = 20;
/// Of so few it looks for more.
const LOW_ROCKETS: i64 = 3;

pub fn health(p: &Map) -> i64 {
    p.get("health").map_or(Some(100), py_int).unwrap_or(100)
}

/// What a monster's record says in words, and what it carries: the rest of
/// what the AI goes by ([`crate::roll`]), read when that is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kit {
    pub(crate) patrol_target: String,
    /// [`crate::patrol::WALK_TO`].
    pub(crate) walk_to: String,
    pub(crate) target_name: String,
    pub(crate) projectile_sprite: String,
    in_hand: String,
    /// Its inventory, if it is on: what it has some of.
    held: Vec<(String, i64)>,
}

impl Kit {
    pub(crate) fn of(p: &Map) -> Kit {
        let word = |key: &str| get_str(p, key).to_string();
        Kit {
            patrol_target: word("patrol_target"),
            walk_to: word(crate::patrol::WALK_TO),
            target_name: word("target_name"),
            projectile_sprite: word("projectile_sprite"),
            in_hand: word("weapon_in_hand"),
            held: inventory::contents(p),
        }
    }
}

/// What a monster carries, by name.
#[derive(Clone, Copy, Debug)]
pub struct Carried<'a> {
    held: &'a [(String, i64)],
    /// Its shots, if it counts them (and carries things at all).
    shots: Option<i64>,
}

impl Carried<'_> {
    /// How many of `name` ([`inventory::count`]).
    pub fn count(&self, name: &str) -> i64 {
        if let Some(shots) = self.shots.filter(|_| name == AMMO) {
            return shots;
        }
        let held = self.held.iter().find(|h| h.0 == name);
        held.map_or(0, |h| h.1)
    }
    /// The names of what there is some of.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.held.iter().filter(|h| h.1 > 0).map(|h| &*h.0)
    }
}

/// What a monster has and takes, as its record was last read.
#[derive(Clone, Debug)]
pub struct Stock {
    is: Fact,
    kit: Arc<Kit>,
    no_blast: bool,
}

impl Stock {
    pub fn health(&self) -> i64 {
        self.is.health
    }
    pub fn ammo(&self) -> i64 {
        self.is.ammo
    }
    /// It is set to take health.
    pub fn takes_health(&self) -> bool {
        self.is.takes_health
    }
    /// Seconds from shot to shot at the least.
    pub fn shoots_every(&self) -> f64 {
        self.is.shoots_every
    }
    /// Whether it has only so many shots.
    pub fn limited(&self) -> bool {
        self.is.limited
    }
    /// What each of its own shots does.
    pub fn damage(&self) -> i64 {
        self.is.damage
    }
    /// Nothing that blasts is to be shot now: somebody is in the way of it.
    pub fn no_blast(&self) -> bool {
        self.no_blast
    }
    pub(crate) fn without_blast(self) -> Stock {
        Stock {
            no_blast: true,
            ..self
        }
    }
    /// How tall it is.
    pub fn tall(&self) -> f64 {
        self.is.sprite_height
    }
    /// The weapon in its hand.
    pub fn in_hand(&self) -> &str {
        &self.kit.in_hand
    }
    pub fn carried(&self) -> Carried<'_> {
        Carried {
            held: &self.kit.held,
            shots: (self.is.carries && self.is.limited).then_some(self.is.ammo),
        }
    }
    /// Whether it has the key called `key` (doors: `door_key_name`).
    pub fn has_key(&self, key: &str) -> bool {
        !key.is_empty() && self.carried().count(key) > 0
    }

    /// What it can use now: it takes that kind, and has less than it began
    /// with (`full`, which is asked for if it matters: health, ammo); and
    /// weapons and keys.
    pub fn needs(&self, full: impl FnOnce() -> (i64, i64)) -> Want<'_> {
        let f = &self.is;
        let ammo = f.takes_ammo && f.limited;
        let full = match f.takes_health || ammo {
            true => full(),
            false => (0, 0),
        };
        Want {
            health: f.takes_health && f.health < full.0,
            ammo: ammo && f.ammo < full.1,
            full,
            rockets: ammo && f.carries && self.carried().count(ROCKETS) < MOST_ROCKETS,
            weapons: f.armed().then(|| self.carried()),
            keys: (f.takes_keys && f.carries).then(|| self.carried()),
        }
    }
}

/// What a monster can use now, of what lies about.
#[derive(Clone, Copy, Debug, Default)]
pub struct Want<'a> {
    pub health: bool,
    pub ammo: bool,
    pub rockets: bool,
    /// The health and ammo it began with, if it takes either.
    pub full: (i64, i64),
    /// What it has, if it takes the weapons (the keys) it has not got.
    pub weapons: Option<Carried<'a>>,
    pub keys: Option<Carried<'a>>,
}

impl Want<'_> {
    pub fn any(&self) -> bool {
        self.health || self.ammo || self.rockets || self.weapons.is_some() || self.keys.is_some()
    }
}

impl Fact {
    /// It counts its shots, chooses its weapon or fetches pickups.
    pub(crate) fn is_supplied(&self) -> bool {
        self.limited || self.seeks || self.uses_weapons
    }
    /// It picks up weapons and chooses among them.
    pub(crate) fn armed(&self) -> bool {
        self.uses_weapons && self.carries
    }
    /// Nothing left to shoot, with what it was born with.
    pub(crate) fn dry(&self) -> bool {
        self.limited && self.ammo == 0
    }
}

/// What `monster` can use now of what it goes out of its way for, and which of
/// that it needs badly enough to set out.
fn sought<'a>(cx: &Cx, monster: Handle, stock: &'a Stock) -> (Want<'a>, Want<'a>) {
    let f = &stock.is;
    // (Keys it only takes in passing, and weapons if it has none.)
    let unarmed = f.armed() && cx.host.weapon_shot(stock, 0.0).is_none();
    let all = stock.needs(|| cx.host.began_with(monster, (f.health, f.ammo)));
    let carried = stock.carried();
    let needed = Want {
        keys: None,
        rockets: all.rockets && f.armed() && carried.count(LAUNCHER) > 0,
        weapons: all.weapons.filter(|_| unarmed),
        ..all
    };
    let want = Want {
        health: needed.health && f.health as f64 <= all.full.0 as f64 * LOW_HEALTH,
        ammo: needed.ammo && f.ammo as f64 <= all.full.1 as f64 * LOW_AMMO,
        rockets: needed.rockets && carried.count(ROCKETS) <= LOW_ROCKETS,
        ..needed
    };
    (needed, want)
}

impl MonsterAi {
    /// What `monster` has and takes.
    pub fn stock(&self, world: &World, monster: Handle) -> Stock {
        Stock {
            is: self.fact(world, monster),
            kit: self.kit(world, monster),
            no_blast: false,
        }
    }

    /// The monster that `monster` is after, if it is one.
    pub fn after(&self, world: &World, monster: Handle) -> Option<Handle> {
        match self.fact(world, monster).aggro {
            crate::roll::Aggro::On(foe) => Some(foe),
            _ => None,
        }
    }

    /// Up, dressed and about: able to take anything.
    pub fn about(&self, world: &World, monster: Handle) -> bool {
        let t = &world.things;
        t.row(monster).is_some_and(|r| !t.is_off(r)) && {
            let f = self.fact(world, monster);
            f.awake && !f.dead
        }
    }

    /// Whether it has nothing to shoot with at `distance`.
    pub(crate) fn is_dry(&self, cx: &Cx, monster: Handle, distance: f64) -> bool {
        let f = self.fact(cx.world, monster);
        let has_shot = || {
            let stock = self.stock(cx.world, monster);
            cx.host.weapon_shot(&stock, distance).is_some()
        };
        // (A flyer that uses weapons always has its mouth.)
        f.dry() && !(f.armed() && (f.flying || has_shot()))
    }

    /// So many rockets gone, of one that counts its shots.
    pub(crate) fn spend_rockets(&mut self, cx: &mut Cx, monster: Handle, cost: i64) {
        if !self.fact(cx.world, monster).limited || cost <= 0 {
            return;
        }
        let Some(row) = cx.world.things.row(monster) else {
            return;
        };
        let p = &cx.world.things.props[row];
        let left = inventory::count(p, ROCKETS) - cost;
        let (key, value) = inventory::with(p, ROCKETS, left);
        cx.world.set_thing_property(monster, key, value);
    }

    /// One shot gone, which cost `cost`.
    pub(crate) fn spend_shot(&mut self, cx: &mut Cx, monster: Handle, cost: i64) {
        let f = self.fact(cx.world, monster);
        if !f.limited || cost <= 0 {
            return;
        }
        let had = f.ammo;
        let full = cx.host.began_with(monster, (f.health, had)).1;
        let left = (had - cost).max(0);
        cx.host.about_to_change(monster, (f.health, had));
        self.set_key(cx.world, monster, AMMO, Value::Int(left), |f| f.ammo = left);
        let low = |n: i64| n as f64 <= full as f64 * LOW_AMMO;
        if left == 0 && had > 0 {
            cx.host.fire_output(cx.world, monster, "OnOutOfAmmo");
        } else if low(left) && !low(had) {
            cx.host.fire_output(cx.world, monster, "OnLowAmmo");
        }
    }

    /// Its tick when it is off to fetch something it needs: true if it is.
    pub(crate) fn errand(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        flying: bool,
        delta: f64,
    ) -> bool {
        let f = self.fact(cx.world, monster);
        if !f.seeks && self.states[&monster].errand.is_none() {
            return false;
        }
        let stock = self.stock(cx.world, monster);
        let (needed, want) = sought(cx, monster, &stock);
        let st = self.states.get_mut(&monster).expect("state");
        if !needed.any() {
            st.errand = None;
            return false;
        }
        let here = pos32(cx.world, monster);
        let mut errand = match st.errand {
            Some(e) => e,
            None => {
                if !want.any() {
                    return false;
                }
                st.errand_wait -= delta;
                if st.errand_wait > 0.0 {
                    return false;
                }
                st.errand_wait = LOOK_SECONDS;
                let shunned = st.errand_shunned.take();
                let grid = cx.grid;
                let clear = |at: [f64; 3]| {
                    grid.has_line_of_sight(here, v3(at[0], at[1] + 8.0, at[2]), true)
                };
                let Some(pickup) = cx.host.find_supply(
                    cx.world,
                    here.to_array(),
                    MONSTER_SIGHT_RANGE,
                    want,
                    shunned,
                    &clear,
                ) else {
                    return false;
                };
                self.note(|| {
                    format!(
                        "{} goes for {}",
                        name_of(cx.world, monster),
                        name_of(cx.world, pickup)
                    )
                });
                Errand {
                    pickup,
                    best: f64::INFINITY,
                    stuck: 0.0,
                }
            }
        };
        // Taken by somebody else, carried off or no use any more.
        let Some(at) = cx.host.supply_at(cx.world, errand.pickup, needed) else {
            self.states.get_mut(&monster).expect("state").errand = None;
            return false;
        };
        let target = v3(at[0], at[1], at[2]);
        self.chase_stuck_pop(monster);
        self.shoots(cx.world, monster, false);
        let moved = self.walk(cx, monster, target, here, flying, delta);
        let now = pos32(cx.world, monster);
        let left = if flying {
            target - now
        } else {
            self.ground_vec(target, now)
        };
        let far = (gdot(left, left) as f64).sqrt();
        if far < errand.best - INVESTIGATE_PROGRESS {
            errand.best = far;
            errand.stuck = 0.0;
        } else if moved.is_some() {
            // (None: waiting at a door)
            errand.stuck += delta;
        }
        let st = self.states.get_mut(&monster).expect("state");
        st.anim_timer = 0.0;
        st.errand = Some(errand);
        // As near as its body gets: it reaches for it.
        let within = (at[0] - now.x as f64).abs() <= ARM && (at[2] - now.z as f64).abs() <= ARM;
        if within && (errand.stuck > 0.0) {
            self.reaching.push((monster, errand.pickup));
        }
        if errand.stuck >= STUCK_SECONDS {
            st.errand = None;
            st.errand_shunned = Some(errand.pickup);
            st.errand_wait = GIVE_UP_SECONDS;
        }
        true
    }

    /// A walker with nothing to shoot gives ground, still facing its enemy.
    pub(crate) fn back_off(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        here: Vec3,
        enemy: Vec3,
        delta: f64,
    ) {
        self.chase_stuck_pop(monster);
        let away = self.ground_vec(here, enemy);
        let far = (gdot(away, away) as f64).sqrt();
        if !(0.001..BACK_OFF_DISTANCE).contains(&far) {
            return;
        }
        let pace = self.fact(cx.world, monster).speed;
        let step = away / far as f32 * (MONSTER_MOVE_SPEED * pace) as f32 * delta as f32;
        if let Some(moved) = self.try_step(cx, monster, here, step) {
            let moved = self.landed(cx, monster, false, here, moved);
            set_pos_v(cx.world, monster, moved);
        }
    }
}

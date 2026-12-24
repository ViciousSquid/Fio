//! Monsters that take health and ammo pickups, and ones with only so much
//! ammunition (Rust only; owner, 2026-12-22; PARITY.md, "Monsters and
//! pickups"). All of it is off unless the monster's properties ask for it,
//! and what a monster has left stands in its own record, so it is saved,
//! streamed and put back by Stop as its health is.
//!
//! What it walks over it takes in the session's pickup tick
//! (`fio_sim::pickups`); here are its shots, and its errands: walking to the
//! nearest pickup it needs, in a clear line, breaking off a fight for it.

use fio_json::{Map, Value};
use fio_math::Vec3;
use fio_world::{Handle, World};

use crate::ai::{gdot, pos32, props, set_pos_v, set_render_flag, v3, Cx, MonsterAi};
use crate::constants::*;
use crate::debug::name_of;
use crate::inventory;
use crate::props::{py_int, truthy};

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

/// What a monster can use now, of what lies about.
#[derive(Clone, Copy, Debug, Default)]
pub struct Want<'a> {
    pub health: bool,
    pub ammo: bool,
    /// Its record, if it takes the weapons (the keys) it has not got.
    pub weapons: Option<&'a Map>,
    pub keys: Option<&'a Map>,
}

impl Want<'_> {
    pub fn any(&self) -> bool {
        self.health || self.ammo || self.weapons.is_some() || self.keys.is_some()
    }
}

/// Nothing left to shoot.
pub fn dry(p: &Map) -> bool {
    limited(p) && ammo(p) == 0
}

pub fn health(p: &Map) -> i64 {
    p.get("health").map_or(Some(100), py_int).unwrap_or(100)
}

/// Whether it can use health and ammo now: takes that kind, and has less
/// than it began with (`full`: health, ammo); and weapons and keys.
pub fn needs(p: &Map, full: (i64, i64)) -> Want<'_> {
    Want {
        health: truthy(p, "takes_health") && health(p) < full.0,
        ammo: truthy(p, "takes_ammo") && limited(p) && ammo(p) < full.1,
        weapons: inventory::armed(p).then_some(p),
        keys: inventory::takes_keys(p).then_some(p),
    }
}

/// Up, dressed and about: able to take anything.
pub fn about(world: &World, monster: Handle) -> bool {
    let Some(r) = world.things.row(monster) else {
        return false;
    };
    let t = &world.things;
    !(t.hidden(r) || t.disabled(r)) && truthy(&t.props[r], "awake") && !truthy(&t.props[r], "dead")
}

impl MonsterAi {
    /// One shot gone, which cost `cost`.
    pub(crate) fn spend_shot(&mut self, cx: &mut Cx, monster: Handle, cost: i64) {
        let p = props(cx.world, monster);
        if !limited(p) || cost <= 0 {
            return;
        }
        let (had, full) = (ammo(p), cx.host.began_with(cx.world, monster).1);
        let left = (had - cost).max(0);
        set_ammo(cx.world, monster, left);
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
        let p = props(cx.world, monster);
        if !truthy(p, "seeks_pickups") {
            return false;
        }
        let full = cx.host.began_with(cx.world, monster);
        // (Keys it only takes in passing, and weapons if it has none.)
        let unarmed = inventory::armed(p) && cx.host.weapon_shot(cx.world, monster, 0.0).is_none();
        let needed = needs(p, full);
        let needed = Want {
            keys: None,
            weapons: needed.weapons.filter(|_| unarmed),
            ..needed
        };
        let st = self.states.get_mut(&monster).expect("state");
        if !needed.any() {
            st.errand = None;
            return false;
        }
        let here = pos32(cx.world, monster);
        let mut errand = match st.errand {
            Some(e) => e,
            None => {
                let want = Want {
                    health: needed.health && health(p) as f64 <= full.0 as f64 * LOW_HEALTH,
                    ammo: needed.ammo && ammo(p) as f64 <= full.1 as f64 * LOW_AMMO,
                    ..needed
                };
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
        set_render_flag(cx.world, monster, "is_shooting", Value::Bool(false));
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
        let pace = crate::props::pace(crate::ai::props(cx.world, monster));
        let step = away / far as f32 * (MONSTER_MOVE_SPEED * pace) as f32 * delta as f32;
        if let Some(moved) = self.try_step(cx, monster, here, step) {
            let moved = self.landed(cx, monster, false, here, moved);
            set_pos_v(cx.world, monster, moved);
        }
    }
}

/// Where a monster's count is kept: the one place that writes it.
fn set_ammo(world: &mut World, monster: Handle, left: i64) {
    world.set_thing_property(monster, "ammo", Value::Int(left));
}

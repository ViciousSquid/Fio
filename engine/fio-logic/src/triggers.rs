//! The trigger state machine of `engine/logic_triggers.py`: the poll
//! scheduler, activator filters, enter/exit bookkeeping per activator, Once
//! triggers (fired set, the one open pass, `Reset`), use triggers (the use
//! key generation, the sphere test, facing), hurt cadence and the use
//! prompt.
//!
//! Geometry and everything the trigger *does* to the world is the host's
//! ([`TriggerHost`]): the trigger's box, where a use trigger is now, where
//! the player and the physics props and monsters are, teleporting, damage,
//! the dolly zoom, the HUD and the plugin bus. The overlap test itself is
//! here, in `f32` with inclusive bounds exactly as the NumPy pass has it.
//!
//! **A trigger that is not a box** (Rust only; Python takes the box round
//! it): one with planes of its own is entered through them
//! ([`TriggerHost::trigger_planes`]), so that one at an angle does not go off
//! beside it. They are looked at only for who is in its box.
//!
//! What a poll asks of the triggers is kept in rows
//! (`trigger_table.rs`), so that a tick reads no record but that of a
//! trigger somebody sets off.
//!
//! **Order.** The Python iterates Python `set`s of contacts and of polled
//! trigger ids, so the order in which simultaneous enters/exits fire is not
//! defined there (it depends on hashing and object addresses). Here it is
//! fixed: triggers in level order; within a trigger, the entered contacts in
//! the order the broad phase found them (player, then props, then monsters,
//! each by increasing x, ties in list order) and the exited ones in the order
//! they were recorded.

use fio_math::det;
use std::collections::BTreeSet;

use fio_json::{Map, Value};

use crate::manager::{EntityRef, IoHost, IoManager};
use crate::pystr::{py_float_of, py_int_of, py_lower, py_str, py_strip, PyInt};
use crate::trigger_table::{Rule, Slot, Table, LONGEST};

/// How a trigger is keyed: its `id`, else its place in the brush list (as
/// in the Python, an integer id stays an integer).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TriggerKey {
    Int(i64),
    Str(String),
    /// `id(brush)`: a brush that is not in the trigger index.
    Entity(u32),
}

impl TriggerKey {
    /// `brush.get("id") or index`.
    pub fn of(props: &Map, index: usize) -> TriggerKey {
        match props.get("id") {
            Some(v) if v.truthy() => Self::from_value(v),
            _ => TriggerKey::Int(index as i64),
        }
    }
    /// The key a brush's `id`, or a save's entry, names.
    pub fn from_value(v: &Value) -> TriggerKey {
        match v {
            Value::Int(i) => TriggerKey::Int(*i),
            Value::Bool(b) => TriggerKey::Int(*b as i64),
            other => TriggerKey::Str(py_str(other)),
        }
    }
    /// The savegame form.
    pub fn to_json(&self) -> Value {
        match self {
            TriggerKey::Int(i) => Value::Int(*i),
            TriggerKey::Str(s) => Value::Str(s.clone()),
            TriggerKey::Entity(e) => Value::Int(*e as i64),
        }
    }
    /// `str(key)`, the savegame's sort key.
    pub fn py_str(&self) -> String {
        match self {
            TriggerKey::Int(i) => i.to_string(),
            TriggerKey::Str(s) => s.clone(),
            TriggerKey::Entity(e) => e.to_string(),
        }
    }
}

/// The three kinds of activator (`engine.actor_filters`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ActorCategory {
    Player,
    Props,
    Monsters,
}

impl ActorCategory {
    pub fn token(self) -> &'static str {
        match self {
            ActorCategory::Player => "player",
            ActorCategory::Props => "props",
            ActorCategory::Monsters => "monsters",
        }
    }
    fn bit(self) -> u8 {
        match self {
            ActorCategory::Player => 1,
            ActorCategory::Props => 2,
            ActorCategory::Monsters => 4,
        }
    }
}

/// One activator in a trigger: a player, or a prop/monster entity.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Contact {
    pub category: ActorCategory,
    /// `None` for a player.
    pub entity: Option<EntityRef>,
    /// Which player ([`PlayerView::id`]); 0 for anything else.
    pub player: u32,
}

impl Contact {
    pub fn player(id: u32) -> Contact {
        Contact {
            category: ActorCategory::Player,
            entity: None,
            player: id,
        }
    }
    fn thing(category: ActorCategory, e: EntityRef) -> Contact {
        Contact {
            category,
            entity: Some(e),
            player: 0,
        }
    }
}

/// The first player's [`PlayerView::id`], who is written in a save as Python
/// writes the player.
pub const FIRST_PLAYER: u32 = 1;

/// `engine.actor_filters.parse(value, default=('player',))` as a bit mask.
pub fn parse_actor_filters(value: Option<&Value>) -> u8 {
    let names: Vec<String> = match value {
        None | Some(Value::Null) => return 1,
        Some(Value::Str(s)) => s
            .replace(',', " ")
            .split_whitespace()
            .map(str::to_string)
            .collect(),
        Some(Value::Array(a)) => a.iter().map(py_str).collect(),
        Some(_) => return 1,
    };
    let mut mask = 0;
    for n in names {
        mask |= match py_lower(py_strip(&n)).as_str() {
            "player" | "players" => 1,
            "props" | "prop" | "prop_physics" | "physics" | "physics_props" | "physics props" => 2,
            "monsters" | "monster" => 4,
            _ => 0,
        };
    }
    mask
}

/// `_trigger_is_once(brush)`: `trigger_type` 'Once' (any case), the default.
pub fn trigger_is_once(props: &Map) -> bool {
    let v = props
        .get("trigger_type")
        .map(py_str)
        .unwrap_or_else(|| "Once".into());
    py_lower(py_strip(&v)) == "once"
}

/// `_trigger_activation(brush)`: `'touch'` or `'use'`.
pub fn trigger_activation(props: &Map) -> String {
    let v = match props.get("trigger_activation") {
        Some(v) if v.truthy() => py_str(v),
        _ => "touch".into(),
    };
    py_lower(py_strip(&v))
}

/// `_trigger_damage(brush)`: `hurt_amount`, else `damage`, else 10.
pub fn trigger_damage(props: &Map) -> i64 {
    let v = props.get("hurt_amount").or_else(|| props.get("damage"));
    let Some(v) = v else { return 10 };
    match py_int_of(v) {
        Ok(PyInt::Small(i)) => i.clamp(0, i64::MAX as i128) as i64,
        Ok(PyInt::Huge(neg)) => {
            if neg {
                0
            } else {
                i64::MAX
            }
        }
        Err(_) => 10,
    }
}

/// `_trigger_save(brush)`: the console command a checkpoint trigger runs.
pub fn trigger_save(props: &Map) -> Option<&'static str> {
    let v = match props.get("trigger_save") {
        Some(v) if v.truthy() => py_str(v),
        _ => "none".into(),
    };
    match py_lower(py_strip(&v)).as_str() {
        "quicksave" => Some("quicksave"),
        "quickload" => Some("quickload"),
        _ => None,
    }
}

/// `_trigger_poll_interval(brush)`: 1.0, 0.5 or 0.25, the nearest.
pub fn trigger_poll_interval(props: &Map) -> f64 {
    let value = match props.get("trigger_poll_interval") {
        None => 1.0,
        Some(v) => match py_float_of(v) {
            Some(f) => f,
            None => return 1.0,
        },
    };
    if !value.is_finite() || value <= 0.0 {
        return 1.0;
    }
    let mut best = 1.0;
    let mut best_d = (1.0f64 - value).abs();
    for cand in [0.5, 0.25] {
        let d = (cand - value).abs();
        if d < best_d {
            best = cand;
            best_d = d;
        }
    }
    best
}

pub(crate) fn use_radius(props: &Map) -> f64 {
    props
        .get("use_radius")
        .and_then(py_float_of)
        .unwrap_or(96.0)
}

pub(crate) fn truthy(props: &Map, key: &str) -> bool {
    props.get(key).map(Value::truthy).unwrap_or(false)
}

/// `LogicTriggers.use_trigger_contains(distance_sq, use_radius)`.
pub fn use_trigger_contains(distance_sq: f64, use_radius: f64) -> bool {
    distance_sq < use_radius * use_radius
}

/// What the trigger runtime asks of a player.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerView {
    /// Which player, for as long as the session goes on (from 1).
    pub id: u32,
    /// The use key went down this tick.
    pub used: bool,
    /// The player as an entity, when the host models it as one (its id is
    /// the activator id); `None` like the Python player object, which has
    /// no `properties`.
    pub entity: Option<EntityRef>,
    pub pos: [f64; 3],
    /// Yaw in radians; forward is `(sin, 0, cos)`.
    pub angle: f64,
    /// `gravity_frame.flat_forward(player)` when the player has a gravity
    /// frame.
    pub flat_forward: Option<[f64; 3]>,
}

/// A plugin event the trigger runtime raises (`trigger_enter`/`trigger_exit`).
#[derive(Clone, Debug, PartialEq)]
pub enum TriggerEvent {
    Enter {
        trigger: EntityRef,
        key: TriggerKey,
        action: String,
        activator: ActorCategory,
    },
    Exit {
        trigger: EntityRef,
        key: TriggerKey,
        activator: ActorCategory,
    },
}

/// Where the triggers of a poll are: what is in none of them need not be
/// told of. Their boxes by increasing low x, each with the furthest high x of
/// it and those before it.
#[derive(Clone, Debug, Default)]
pub struct Reach {
    boxes: Vec<([f32; 6], f32)>,
}

impl Reach {
    fn of(bounds: impl Iterator<Item = [f32; 6]>) -> Reach {
        let mut boxes: Vec<_> = bounds.map(|b| (b, b[3])).collect();
        boxes.sort_unstable_by(|(a, _), (b, _)| a[0].total_cmp(&b[0]));
        let mut furthest = f32::NEG_INFINITY;
        for (b, far) in &mut boxes {
            furthest = furthest.max(b[3]);
            *far = furthest;
        }
        Reach { boxes }
    }
    /// The overlap test of a poll: in `f32`, the bounds included.
    pub fn has(&self, pos: [f64; 3]) -> bool {
        let p = pos.map(|x| x as f32);
        let before = self.boxes.partition_point(|(b, _)| b[0] <= p[0]);
        let near = self.boxes[..before].iter().rev();
        let mut near = near.take_while(|(_, far)| *far >= p[0]);
        near.any(|(b, _)| inside(b, p))
    }
}

fn inside(b: &[f32; 6], p: [f32; 3]) -> bool {
    (0..3).all(|i| p[i] >= b[i] && p[i] <= b[i + 3])
}

/// Whether `p` is within `planes` (or on one, as near as `f32` tells).
pub fn within(planes: &[[f32; 4]], p: [f32; 3]) -> bool {
    planes
        .iter()
        .all(|[x, y, z, d]| x * p[0] + y * p[1] + z * p[2] <= d + 1e-3)
}

/// What a trigger needs from the world.
pub trait TriggerHost: IoHost {
    /// The player who acts: the first, unless [`IoHost::act_as_player`] says
    /// another.
    fn player(&self) -> Option<PlayerView>;
    /// The ids of the players, in order, into `ids`.
    fn player_ids(&self, ids: &mut Vec<u32>) {
        ids.extend(self.player().map(|p| p.id));
    }
    /// The physics props (`is_physics_prop`) or the monsters that may
    /// activate a trigger (not disabled) and are in `reach`, with their
    /// places, in the order of the World's rows.
    fn actors(&self, _who: ActorCategory, _reach: &Reach) -> Vec<(EntityRef, [f64; 3])> {
        Vec::new()
    }
    /// The brushes whose records have changed since the last call, into
    /// `changed`; true when that is not known, and any may have.
    fn changed_brushes(&mut self, _changed: &mut Vec<EntityRef>) -> bool {
        true
    }
    /// Whether what [`TriggerHost::trigger_bounds`] and
    /// [`TriggerHost::use_centre`] say of a brush can change without its
    /// record: a mover's.
    fn trigger_moves(&self, _e: EntityRef) -> bool {
        true
    }
    /// `brush_aabb_bounds(brush)`: `(lo_x, lo_y, lo_z, hi_x, hi_y, hi_z)`.
    fn trigger_bounds(&self, e: EntityRef) -> [f64; 6];
    /// The planes of a trigger that has some, where it is now, into `planes`:
    /// `n.p <= d` in it, `[n, d]`. None: it is its box.
    fn trigger_planes(&self, _e: EntityRef, _planes: &mut Vec<[f32; 4]>) {}
    /// `_use_centre(brush)`.
    fn use_centre(&self, e: EntityRef) -> [f64; 3];
    /// `_going_its_way(brush)` (a dolly trigger with a set direction).
    fn going_its_way(&self, _e: EntityRef) -> bool {
        true
    }
    /// The teleport action: move the activator to path node `node`; `true`
    /// when it happened (then `OnTeleport` fires).
    fn teleport(&mut self, _trigger: EntityRef, _node: &str, _activator: Contact) -> bool {
        false
    }
    fn apply_player_damage(&mut self, _damage: i64) {}
    /// A `hurt` trigger's damage to a monster in it.
    fn apply_monster_damage(&mut self, _monster: EntityRef, _damage: i64) {}
    fn begin_dolly(&mut self, _key: &TriggerKey, _trigger: EntityRef) {}
    fn end_dolly(&mut self, _key: &TriggerKey) {}
    fn reset_dolly(&mut self) {}
    /// Advance the dolly zoom (when one is active).
    fn dolly_tick(&mut self, _step: f64) {}
    fn trigger_event(&mut self, _event: TriggerEvent) {}
    /// The use prompt the player is facing this tick (`is_default`: the
    /// generic "[RMB] Activate" hint rather than an authored label).
    fn show_use_prompt(&mut self, _prompt: &str, _is_default: bool) {}
}

/// `LogicTriggers.TRIGGER_POLL_TICK` etc.
pub const TRIGGER_POLL_TICK: f64 = 0.25;
pub const TRIGGER_POLL_EPSILON: f64 = 1.0e-9;
pub const HURT_INTERVAL: f64 = 0.5;
pub const DEFAULT_USE_LABEL: &str = "Activate";
pub const DEFAULT_USE_PROMPT: &str = "[RMB] Activate";

/// The trigger runtime's state.
#[derive(Clone, Debug, Default)]
pub struct TriggerRuntime {
    /// `fired_once_triggers` (saved with the game).
    pub fired_once: BTreeSet<TriggerKey>,
    once_open: BTreeSet<TriggerKey>,
    /// Who went into a dolly trigger against its way.
    wrong_way: BTreeSet<(TriggerKey, u32)>,
    /// `hurt_trigger_timers`, each of a player in it.
    pub hurt_timers: Vec<((TriggerKey, u32), f64)>,
    /// The same of a monster in it.
    monster_timers: Vec<((TriggerKey, EntityRef), f64)>,
    /// Who is in which trigger, by its place in `Table::slots`.
    contacts: Vec<(u32, Vec<Contact>)>,
    /// `player_in_triggers`: those any player is in.
    pub player_in_triggers: BTreeSet<TriggerKey>,
    poll_elapsed: f64,
    /// How often each player has pressed the use key.
    use_generation: Vec<(u32, u64)>,
    /// The frame's use prompt (the first player's).
    pub use_prompt: String,
    table: Table,
    /// The players' ids (kept for its room).
    ids: Vec<u32>,
    /// They, a tick ago.
    ids_were: Vec<u32>,
    /// When `Some`, every scheduled poll's due set is appended (for tests and
    /// profiling: what `_poll_triggers` was asked to sample).
    pub poll_history: Option<Vec<Vec<TriggerKey>>>,
}

fn get_kv<'a, K: PartialEq, V>(v: &'a [(K, V)], k: &K) -> Option<&'a V> {
    v.iter().find(|(x, _)| x == k).map(|(_, v)| v)
}
fn set_kv<K: PartialEq + Clone, V>(v: &mut Vec<(K, V)>, k: &K, val: V) {
    match v.iter_mut().find(|(x, _)| x == k) {
        Some(slot) => slot.1 = val,
        None => v.push((k.clone(), val)),
    }
}

impl TriggerRuntime {
    /// How often player `id` has pressed the use key.
    fn generation(&self, id: u32) -> u64 {
        get_kv(&self.use_generation, &id).copied().unwrap_or(0)
    }
    fn pressed_use(&mut self, id: u32) {
        self.table.unseen = LONGEST;
        let now = self.generation(id) + 1;
        set_kv(&mut self.use_generation, &id, now);
    }
    /// `rebuild_trigger_index(brushes)`: the live triggers, in level order.
    pub fn rebuild_trigger_index<'a>(
        &mut self,
        brushes: impl IntoIterator<Item = (EntityRef, &'a Map)>,
    ) {
        let brushes = brushes.into_iter().enumerate();
        self.list_triggers(
            brushes
                .filter(|(_, (_, p))| truthy(p, "is_trigger"))
                .map(|(i, (e, p))| (TriggerKey::of(p, i), e)),
        );
    }
    /// [`TriggerRuntime::rebuild_trigger_index`] with the triggers found.
    pub fn list_triggers(&mut self, triggers: impl IntoIterator<Item = (TriggerKey, EntityRef)>) {
        self.table.list(triggers);
    }
    pub fn clear_trigger_index(&mut self) {
        self.table.clear();
    }
    /// Whether a brush may have become a trigger, or stopped being one, since
    /// the triggers were listed.
    pub fn index_is_stale<H: TriggerHost>(&mut self, host: &mut H) -> bool {
        self.table.note(host);
        self.table.is_stale()
    }
    /// The list is to be made again as soon as may be.
    pub fn mark_index_stale(&mut self) {
        self.table.mark_stale();
    }
    pub fn trigger_brushes(&self) -> impl Iterator<Item = (&TriggerKey, EntityRef)> {
        let key = |slot: u32| &self.table.slots[slot as usize].key;
        self.table.rows.iter().map(move |r| (key(r.slot), r.brush))
    }
    fn brush_of(&self, key: &TriggerKey) -> Option<EntityRef> {
        self.table.brush_of(key)
    }

    /// The activators currently recorded in a trigger.
    pub fn contacts(&self, key: &TriggerKey) -> &[Contact] {
        let slot = self.table.slot_of(key);
        slot.map_or(&[], |s| contacts_in(&self.contacts, s))
    }

    /// `_reset_trigger_state()` (the fired set and hurt cadence survive;
    /// the dolly zoom is the host's: see [`IoManager::reset_trigger_state`]).
    pub fn reset_state(&mut self) {
        self.contacts.clear();
        self.player_in_triggers.clear();
        self.poll_elapsed = 0.0;
        self.table.forget();
        self.once_open.clear();
        self.wrong_way.clear();
        self.use_generation.clear();
        self.use_prompt.clear();
    }

    /// `fired_once_triggers` from a save: these and no others, and whatever
    /// pass was open closed with the game it was saved in.
    pub fn restore_fired_once(&mut self, fired: impl IntoIterator<Item = TriggerKey>) {
        self.fired_once = fired.into_iter().collect();
        self.once_open.clear();
    }

    /// Who is in which trigger and how far each poll has got, for a save
    /// (Rust-only: Python forgets them, so that whoever stands in a trigger
    /// sets it off again with every load). `id` names a thing.
    pub fn to_saved(&self, id: impl Fn(EntityRef) -> String) -> Map {
        let pairs = |rows: &[(TriggerKey, f64)]| {
            let row =
                |(k, v): &(TriggerKey, f64)| Value::Array(vec![k.to_json(), Value::Float(*v)]);
            Value::Array(rows.iter().map(row).collect())
        };
        let keys = |set: &BTreeSet<TriggerKey>| {
            Value::Array(set.iter().map(TriggerKey::to_json).collect())
        };
        let mut contacts = Vec::new();
        for (slot, who) in &self.contacts {
            let mut row = vec![self.key(*slot).to_json()];
            // The first player is null, another its number, a thing its id.
            row.extend(who.iter().filter_map(|c| match c.entity {
                None if c.player == FIRST_PLAYER => Some(Value::Null),
                None => Some(Value::Int(c.player.into())),
                Some(e) => Some(id(e)).filter(|id| !id.is_empty()).map(Value::Str),
            }));
            if row.len() > 1 {
                contacts.push(Value::Array(row));
            }
        }
        // A player's: the first's as Python has one, another's with its id.
        let theirs = |rows: &[((TriggerKey, u32), f64)]| {
            let row = |((k, id), v): &((TriggerKey, u32), f64)| {
                let mut row = vec![k.to_json(), Value::Float(*v)];
                row.extend((*id != FIRST_PLAYER).then(|| Value::Int((*id).into())));
                Value::Array(row)
            };
            Value::Array(rows.iter().map(row).collect())
        };
        let wrong_way = self.wrong_way.iter().map(|(k, id)| match *id {
            FIRST_PLAYER => k.to_json(),
            id => Value::Array(vec![k.to_json(), Value::Int(id.into())]),
        });
        let monsters = self.monster_timers.iter().filter_map(|((k, e), v)| {
            let who = Some(id(*e)).filter(|id| !id.is_empty())?;
            Some(Value::Array(vec![
                k.to_json(),
                Value::Float(*v),
                Value::Str(who),
            ]))
        });
        let monsters: Vec<Value> = monsters.collect();
        let used = self.table.seen().into_iter().map(|(k, g)| {
            let age = self.generation(k.1) - g;
            (k, age as f64)
        });
        let used: Vec<_> = used.filter(|(_, age)| *age < 2.0).collect();
        let mut m = Map::new();
        for (key, v) in [
            ("contacts", Value::Array(contacts)),
            ("once_open", keys(&self.once_open)),
            ("wrong_way", Value::Array(wrong_way.collect())),
            ("hurt", theirs(&self.hurt_timers)),
            ("hurt_monsters", Value::Array(monsters)),
            ("poll", Value::Float(self.poll_elapsed)),
            ("polls", pairs(&self.table.polls())),
            ("used", theirs(&used)),
        ] {
            if v.truthy() {
                m.insert(key, v);
            }
        }
        m
    }

    /// [`Self::to_saved`]'s, after [`Self::restore_fired_once`]. `find`
    /// finds a named thing and what it counts as; one that is gone is out.
    pub fn restore_saved(&mut self, saved: &Map, find: impl Fn(&str) -> Option<Contact>) {
        let list = |key: &str| {
            saved
                .get(key)
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice)
        };
        let key = |v: &Value| match v {
            Value::Int(_) | Value::Str(_) => Some(TriggerKey::from_value(v)),
            _ => None,
        };
        let time = |v: &Value| v.as_f64().filter(|v| v.is_finite());
        let pairs = |name: &str| -> Vec<(TriggerKey, f64)> {
            let row = |v: &Value| {
                let row = v.as_array()?;
                Some((key(row.first()?)?, time(row.get(1)?)?))
            };
            list(name).iter().filter_map(row).collect()
        };
        let player_of = |v: Option<&Value>| match v {
            Some(Value::Int(id)) => u32::try_from(*id).unwrap_or(FIRST_PLAYER),
            _ => FIRST_PLAYER,
        };
        let theirs = |name: &str| -> Vec<((TriggerKey, u32), f64)> {
            let row = |v: &Value| {
                let row = v.as_array()?;
                Some((
                    (key(row.first()?)?, player_of(row.get(2))),
                    time(row.get(1)?)?,
                ))
            };
            list(name).iter().filter_map(row).collect()
        };
        let contacts = list("contacts").iter().filter_map(|row| {
            let (trigger, who) = row.as_array()?.split_first()?;
            let who = who.iter().filter_map(|w| match w {
                Value::Null | Value::Int(_) => Some(Contact::player(player_of(Some(w)))),
                w => find(w.as_str()?),
            });
            let row = (self.table.slot(&key(trigger)?), who.collect::<Vec<_>>());
            Some(row).filter(|(_, who)| !who.is_empty())
        });
        self.contacts = contacts.collect();
        self.refresh_player_mirror();
        self.once_open = list("once_open").iter().filter_map(key).collect();
        let wrong = |v: &Value| match v.as_array() {
            Some(row) => Some((key(row.first()?)?, player_of(row.get(1)))),
            None => Some((key(v)?, FIRST_PLAYER)),
        };
        self.wrong_way = list("wrong_way").iter().filter_map(wrong).collect();
        self.hurt_timers = theirs("hurt");
        let monster = |v: &Value| {
            let row = v.as_array()?;
            let who = find(row.get(2)?.as_str()?)?.entity?;
            Some(((key(row.first()?)?, who), time(row.get(1)?)?))
        };
        self.monster_timers = list("hurt_monsters").iter().filter_map(monster).collect();
        self.poll_elapsed = saved
            .get("poll")
            .and_then(time)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        self.table.restore_polls(pairs("polls"));
        let used = theirs("used");
        let mut seen = Vec::with_capacity(used.len());
        for (k, age) in used {
            let now = self.generation(k.1).max(2);
            set_kv(&mut self.use_generation, &k.1, now);
            seen.push((k, now - (age.clamp(0.0, 2.0) as u64)));
        }
        self.table.restore_seen(seen);
    }

    /// `trigger_id_of(brush)`.
    pub fn trigger_id_of(&self, e: EntityRef, props: &Map) -> Option<TriggerKey> {
        if let Some(v) = props.get("id") {
            if !v.is_null() {
                let k = TriggerKey::from_value(v);
                if self.brush_of(&k).is_some() {
                    return Some(k);
                }
            }
        }
        self.table.key_of(e).cloned()
    }

    fn key(&self, slot: u32) -> &TriggerKey {
        &self.table.slots[slot as usize].key
    }

    /// `claim_once(brush)`: may it fire now (TouchTest)? A Once trigger
    /// only once, and this is that once.
    pub fn claim_once(&mut self, e: EntityRef, props: &Map) -> bool {
        if !trigger_is_once(props) {
            return true;
        }
        let key = self
            .trigger_id_of(e, props)
            .unwrap_or_else(|| match props.get("id") {
                Some(v) if v.truthy() => TriggerKey::from_value(v),
                _ => TriggerKey::Entity(e.0),
            });
        self.fired_once.insert(key)
    }

    /// `rearm(brush)`: the Reset input.
    pub fn rearm(&mut self, e: EntityRef, props: &Map) {
        if !trigger_is_once(props) {
            return;
        }
        let mut keys = Vec::new();
        if let Some(k) = self.trigger_id_of(e, props) {
            keys.push(k);
        }
        if let Some(v) = props.get("id") {
            if !v.is_null() {
                keys.push(TriggerKey::from_value(v));
            }
        }
        for k in keys {
            self.fired_once.remove(&k);
            self.once_open.remove(&k);
        }
    }

    fn refresh_player_mirror(&mut self) {
        let mut players = std::mem::take(&mut self.player_in_triggers);
        players.clear();
        let theirs = self.contacts.iter().filter(|(_, c)| has_player(c));
        players.extend(theirs.map(|(slot, _)| self.key(*slot).clone()));
        self.player_in_triggers = players;
    }

    /// Whether a monster or a Prop is in this trigger, one that it is for.
    pub fn touched_by_thing(&self, e: EntityRef) -> bool {
        let Some(key) = self.table.key_of(e) else {
            return false;
        };
        let theirs = self.contacts.iter().filter(|(slot, _)| self.key(*slot) == key);
        theirs.flat_map(|(_, who)| who).any(|c| c.category != ActorCategory::Player)
    }

    /// The non-player contacts per trigger (`_nonplayer_trigger_contacts`).
    pub fn nonplayer_contacts(&self) -> Vec<(TriggerKey, Vec<Contact>)> {
        self.contacts
            .iter()
            .filter_map(|(slot, c)| {
                let v: Vec<Contact> = c
                    .iter()
                    .copied()
                    .filter(|c| c.category != ActorCategory::Player)
                    .collect();
                if v.is_empty() {
                    None
                } else {
                    Some((self.key(*slot).clone(), v))
                }
            })
            .collect()
    }
}

fn contacts_in(contacts: &[(u32, Vec<Contact>)], slot: u32) -> &[Contact] {
    let found = contacts.iter().find(|(s, _)| *s == slot);
    found.map_or(&[], |(_, who)| who)
}

fn has_player(who: &[Contact]) -> bool {
    who.iter().any(|c| c.category == ActorCategory::Player)
}

/// By increasing x; what is nowhere is in no trigger.
fn sort_by_x(rows: &mut Vec<(Contact, [f32; 3])>) {
    rows.retain(|(_, p)| !p[0].is_nan());
    rows.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
}

/// A trigger polled now that a prop, a monster or a press of the use key may
/// set off, where it is now.
struct Entry {
    row: u32,
    slot: u32,
    brush: EntityRef,
    mask: u8,
    uses: bool,
    moves: bool,
    bounds: [f32; 6],
}

fn forward_of(p: &PlayerView) -> [f64; 3] {
    p.flat_forward
        .unwrap_or([det::sin(p.angle), 0.0, det::cos(p.angle)])
}

impl IoManager {
    /// `_reset_trigger_state()`, the dolly zoom included.
    pub fn reset_trigger_state<H: TriggerHost>(&mut self, host: &mut H) {
        self.triggers.reset_state();
        host.reset_dolly();
    }

    /// `_sample_use_prompt()`: the "[RMB] ..." line for the use trigger the
    /// player is facing now ("" for none).
    fn sample_use_prompt<H: TriggerHost>(&self, host: &H, player: &PlayerView) -> &str {
        let t = &self.triggers;
        for &r in t.table.near_rows(player.id) {
            let row = &t.table.rows[r as usize];
            let rule = &row.rule;
            let centre = if rule.moves {
                host.use_centre(row.brush)
            } else {
                rule.centre
            };
            let off = [
                centre[0] - player.pos[0],
                centre[1] - player.pos[1],
                centre[2] - player.pos[2],
            ];
            let dsq = off[0] * off[0] + off[1] * off[1] + off[2] * off[2];
            if !use_trigger_contains(dsq, rule.radius) {
                continue;
            }
            if rule.once && t.fired_once.contains(t.key(row.slot)) {
                continue;
            }
            let forward = forward_of(player);
            let coincident = dsq <= 1.0e-8;
            let facing =
                (off[0] * forward[0] + off[1] * forward[1] + off[2] * forward[2]) / dsq.sqrt();
            if coincident || facing > 0.5 {
                return &row.prompt;
            }
        }
        ""
    }

    /// `_handle_triggers(use_key_pressed, delta)`: the per-tick entry point.
    pub fn handle_triggers<H: TriggerHost>(
        &mut self,
        host: &mut H,
        use_key_pressed: bool,
        delta: f64,
    ) {
        self.triggers.table.refresh(host);
        let mut first = std::mem::take(&mut self.triggers.use_prompt);
        first.clear();
        let mut ids = std::mem::take(&mut self.triggers.ids);
        ids.clear();
        host.player_ids(&mut ids);
        if ids != self.triggers.ids_were {
            self.triggers.ids_were.clone_from(&ids);
            self.triggers.table.unseen = LONGEST;
        }
        for (place, &id) in ids.iter().enumerate() {
            host.act_as_player(id);
            let player = host.player();
            if (use_key_pressed && place == 0) || player.as_ref().is_some_and(|p| p.used) {
                self.triggers.pressed_use(id);
            }
            let prompt = match &player {
                Some(p) if !self.triggers.table.uses.is_empty() => {
                    self.triggers.table.find_near(p.id, p.pos);
                    self.sample_use_prompt(host, p)
                }
                _ => "",
            };
            if !prompt.is_empty() {
                host.show_use_prompt(prompt, prompt == DEFAULT_USE_PROMPT);
            }
            if place == 0 {
                first.push_str(prompt);
            }
        }
        host.act_as_player(0);
        self.triggers.use_prompt = first;
        let step = delta;
        self.triggers.poll_elapsed += if step > 0.0 { step } else { 0.0 };
        while self.triggers.poll_elapsed + TRIGGER_POLL_EPSILON >= TRIGGER_POLL_TICK {
            let e = self.triggers.poll_elapsed - TRIGGER_POLL_TICK;
            self.triggers.poll_elapsed = if e > 0.0 { e } else { 0.0 };
            // (The poll before this one may have set something off.)
            self.triggers.table.refresh(host);
            let mut history = self.triggers.poll_history.is_some().then(Vec::new);
            if self.triggers.table.advance(history.as_mut()) {
                if let Some(h) = self.triggers.poll_history.as_mut() {
                    h.extend(history);
                }
                self.poll_due(host, false);
            }
        }
        for &id in &ids {
            if host.act_as_player(id) {
                host.dolly_tick(step);
            }
        }
        host.act_as_player(0);
        self.triggers.ids = ids;
    }

    /// `_poll_triggers(use_key_pressed, trigger_ids)`: one occupancy poll of
    /// the given triggers (all when `None`).
    pub fn poll_triggers<H: TriggerHost>(
        &mut self,
        host: &mut H,
        use_key_pressed: bool,
        trigger_ids: Option<&[TriggerKey]>,
    ) {
        let table = &mut self.triggers.table;
        table.refresh(host);
        let slots = &table.slots;
        let rows = table.rows.iter().enumerate();
        let asked = rows.filter(|(_, row)| {
            trigger_ids.is_none_or(|ids| ids.contains(&slots[row.slot as usize].key))
        });
        table.due.clear();
        table.due.extend(asked.map(|(r, _)| r as u32));
        self.poll_due(host, use_key_pressed);
    }

    /// The poll of the triggers that are due, their rows just refreshed.
    fn poll_due<H: TriggerHost>(&mut self, host: &mut H, use_key_pressed: bool) {
        let due = std::mem::take(&mut self.triggers.table.due);
        self.poll_rows(host, &due, use_key_pressed);
        self.triggers.table.due = due;
    }

    /// The poll of the triggers in the rows `due`, in level order.
    fn poll_rows<H: TriggerHost>(&mut self, host: &mut H, due: &[u32], use_key_pressed: bool) {
        // The players, in their order: the first rows of the pass.
        let mut ids = Vec::new();
        host.player_ids(&mut ids);
        let mut players: Vec<PlayerView> = Vec::with_capacity(ids.len());
        for &id in &ids {
            if host.act_as_player(id) {
                players.extend(host.player());
            }
        }
        host.act_as_player(0);
        if players.len() != ids.len() || players.is_empty() {
            // (Who is away now sees the use key when it is back.)
            self.triggers.table.unseen = LONGEST;
        }
        let Some(first) = players.first() else {
            return;
        };
        if use_key_pressed {
            self.triggers.pressed_use(first.id);
        }
        if due.is_empty() {
            return;
        }

        // Who is in which, by kind of activator, then by trigger, then by
        // increasing x: the players at once, the things in `add_things`.
        let row = |p: &PlayerView| (Contact::player(p.id), p.pos.map(|x| x as f32));
        let mut by_x: Vec<(Contact, [f32; 3])> = players.iter().map(row).collect();
        sort_by_x(&mut by_x);
        let mut hits: Vec<(u32, Contact)> = Vec::new();
        let mut entries: Vec<Entry> = Vec::new();
        let table = &self.triggers.table;
        let pressed = table.unseen >= 0;
        let mut any_on = false;
        for &r in due {
            let row = &table.rows[r as usize];
            let rule = &row.rule;
            if !rule.on {
                continue;
            }
            any_on = true;
            let bounds = if rule.moves {
                rule.placed(host, row.brush).bounds
            } else {
                rule.bounds
            };
            let entry = Entry {
                row: r,
                slot: row.slot,
                brush: row.brush,
                mask: rule.mask,
                uses: rule.uses && pressed,
                moves: rule.moves,
                bounds,
            };
            if rule.mask & ActorCategory::Player.bit() != 0 {
                self.add_those_in(host, &entry, &by_x, &mut hits);
            }
            if entry.uses || rule.mask & !ActorCategory::Player.bit() != 0 {
                entries.push(entry);
            }
        }
        if !any_on {
            let there = self.triggers.contacts.len();
            let table = &self.triggers.table;
            let contacts = &mut self.triggers.contacts;
            contacts.retain(|(slot, _)| table.is_among(*slot, due).is_none());
            if self.triggers.contacts.len() != there {
                self.triggers.refresh_player_mirror();
            }
            return;
        }
        self.add_things(host, &entries, &mut hits);
        if !(hits.is_empty() && self.triggers.contacts.is_empty()) {
            self.tell_contacts(host, due, hits);
        }

        // Use triggers: the queued use-key generation, the sphere, facing;
        // each player's own.
        let uses = entries.iter().filter(|e| e.uses);
        let uses = uses.flat_map(|e| players.iter().map(move |p| (e, p)));
        for (entry, player) in uses {
            let player_pos = player.pos.map(|x| x as f32);
            let generation = self.triggers.generation(player.id);
            let table = &mut self.triggers.table;
            let slot = &mut table.slots[entry.slot as usize];
            let last_seen = slot.sees(&mut table.turns, player.id, generation);
            let use_edge = last_seen.is_some_and(|seen| seen < generation);
            if !use_edge || entry.mask & 1 == 0 || !inside(&entry.bounds, player_pos) {
                continue;
            }
            let Some(props) = host.props(entry.brush) else {
                continue;
            };
            let radius = use_radius(props);
            let once = trigger_is_once(props);
            let centre = host.use_centre(entry.brush).map(|x| x as f32);
            let off = [
                centre[0] - player_pos[0],
                centre[1] - player_pos[1],
                centre[2] - player_pos[2],
            ];
            let dsq = (off[0] * off[0] + off[1] * off[1] + off[2] * off[2]) as f64;
            if !use_trigger_contains(dsq, radius) {
                continue;
            }
            if dsq > 1.0e-8 {
                let len = dsq.sqrt() as f32;
                let to = [off[0] / len, off[1] / len, off[2] / len];
                let f = forward_of(player).map(|x| x as f32);
                if f[0] * to[0] + f[1] * to[1] + f[2] * to[2] <= 0.5 {
                    continue;
                }
            }
            let key = self.triggers.key(entry.slot).clone();
            if once && self.triggers.fired_once.contains(&key) {
                continue;
            }
            self.on_trigger_enter(host, entry.brush, &key, Contact::player(player.id));
        }

        self.hurt_monsters(host, due);
        // Persistent hurt triggers, for the triggers sampled now.
        if self.triggers.player_in_triggers.is_empty() {
            return;
        }
        let table = &self.triggers.table;
        let theirs = self.triggers.contacts.iter();
        let theirs = theirs.filter(|(_, who)| has_player(who));
        let occupied = theirs.filter_map(|&(slot, _)| Some((table.is_among(slot, due)?, slot)));
        let mut occupied: Vec<(u32, u32)> = occupied.collect();
        occupied.sort_unstable();
        for (_, slot) in occupied {
            let Some(brush) = self.triggers.table.slots[slot as usize].brush else {
                continue;
            };
            // (Who came in, or was hurt, may have set something off.)
            self.triggers.table.refresh(host);
            let rule = self.triggers.table.rule_of(brush);
            if let Some(&Rule {
                interval, damage, ..
            }) = rule.filter(|rule| rule.hurts)
            {
                let key = &self.triggers.table.slots[slot as usize].key;
                for ((_, id), left) in self
                    .triggers
                    .hurt_timers
                    .iter_mut()
                    .filter(|((k, _), _)| k == key)
                {
                    *left -= interval;
                    if *left <= 0.0 && host.act_as_player(*id) {
                        *left = HURT_INTERVAL;
                        host.apply_player_damage(damage);
                    }
                }
                host.act_as_player(0);
            }
        }
    }

    /// The monsters that stay in a `hurt` trigger sampled now are hurt again,
    /// as a player is.
    fn hurt_monsters<H: TriggerHost>(&mut self, host: &mut H, due: &[u32]) {
        if self.triggers.monster_timers.is_empty() {
            return;
        }
        let mut struck = Vec::new();
        let table = &self.triggers.table;
        for ((key, who), left) in &mut self.triggers.monster_timers {
            let slot = table.slot_of(key);
            let Some(slot) = slot.filter(|s| table.is_among(*s, due).is_some()) else {
                continue;
            };
            let brush = table.slots[slot as usize].brush;
            let rule = brush.and_then(|b| table.rule_of(b)).filter(|r| r.hurts);
            let Some(rule) = rule else { continue };
            *left -= rule.interval;
            if *left <= 0.0 {
                *left = HURT_INTERVAL;
                struck.push((*who, rule.damage));
            }
        }
        for (who, damage) in struck {
            host.apply_monster_damage(who, damage);
        }
    }

    /// Those of `who`, who go by x, that are in the trigger.
    fn add_those_in<H: TriggerHost>(
        &self,
        host: &H,
        e: &Entry,
        who: &[(Contact, [f32; 3])],
        hits: &mut Vec<(u32, Contact)>,
    ) {
        let from = who.partition_point(|(_, p)| p[0] < e.bounds[0]);
        let of = who[from..].iter();
        let of = of.take_while(|(_, p)| p[0] <= e.bounds[3]);
        let mut of = of.filter(|(_, p)| inside(&e.bounds, *p)).peekable();
        if of.peek().is_none() {
            return;
        }
        let mut planes = &self.triggers.table.rows[e.row as usize].planes;
        let mut now = Vec::new();
        if e.moves && !planes.is_empty() {
            host.trigger_planes(e.brush, &mut now);
            planes = &now;
        }
        let of = of.filter(|(_, p)| within(planes, *p));
        hits.extend(of.map(|(contact, _)| (e.slot, *contact)));
    }

    /// The props, then the monsters, that are in one of `entries`.
    fn add_things<H: TriggerHost>(
        &self,
        host: &H,
        entries: &[Entry],
        hits: &mut Vec<(u32, Contact)>,
    ) {
        for cat in [ActorCategory::Props, ActorCategory::Monsters] {
            let theirs = || entries.iter().filter(|e| e.mask & cat.bit() != 0);
            if theirs().next().is_none() {
                continue;
            }
            let reach = Reach::of(theirs().map(|e| e.bounds));
            let row = |(e, p): (EntityRef, [f64; 3])| (Contact::thing(cat, e), p.map(|x| x as f32));
            let mut rows: Vec<_> = host.actors(cat, &reach).into_iter().map(row).collect();
            sort_by_x(&mut rows);
            for e in theirs() {
                self.add_those_in(host, e, &rows, hits);
            }
        }
    }

    /// `hits` are who is in the triggers of the rows `due` now: what came in
    /// and what went out is told, trigger by trigger in level order.
    fn tell_contacts<H: TriggerHost>(
        &mut self,
        host: &mut H,
        due: &[u32],
        hits: Vec<(u32, Contact)>,
    ) {
        let was = std::mem::take(&mut self.triggers.contacts);
        let table = &self.triggers.table;
        let (old, mut new): (Vec<_>, Vec<_>) = was
            .into_iter()
            .partition(|(slot, _)| table.is_among(*slot, due).is_some());
        let mut at = 0;
        for (slot, contact) in hits {
            if new.get(at).is_none_or(|(s, _)| *s != slot) {
                let there = new.iter().position(|(s, _)| *s == slot);
                at = there.unwrap_or_else(|| {
                    new.push((slot, Vec::new()));
                    new.len() - 1
                });
            }
            let list = &mut new[at].1;
            if !(table.slots[slot as usize].shared && list.contains(&contact)) {
                list.push(contact);
            }
        }
        // Those somebody was in, or is.
        let touched = old.iter().chain(&new);
        let touched = touched.filter_map(|&(slot, _)| Some((table.is_among(slot, due)?, slot)));
        let mut touched: Vec<(u32, u32)> = touched.collect();
        touched.sort_unstable();
        touched.dedup();
        let mut moved = false;
        for (_, slot) in touched {
            let (was, is) = (contacts_in(&old, slot), contacts_in(&new, slot));
            if was == is {
                continue;
            }
            let Slot { key, brush, .. } = &self.triggers.table.slots[slot as usize];
            let (key, Some(brush)) = (key.clone(), *brush) else {
                continue;
            };
            moved = true;
            let is_use = |host: &H| {
                let props = host.props(brush);
                props.is_some_and(|p| trigger_activation(p) == "use")
            };
            for c in is.iter().filter(|c| !was.contains(c)) {
                if !is_use(host) {
                    self.on_trigger_enter(host, brush, &key, *c);
                }
            }
            let exited = |c: &Contact| was.contains(c) && !is.contains(c);
            for c in was.iter().filter(|c| exited(c)) {
                if !is_use(host) {
                    self.on_trigger_exit(host, brush, &key, *c);
                }
            }
            let timers = &mut self.triggers.hurt_timers;
            timers.retain(|((k, id), _)| *k != key || !exited(&Contact::player(*id)));
            let monsters = &mut self.triggers.monster_timers;
            monsters.retain(|((k, e), _)| {
                *k != key || !exited(&Contact::thing(ActorCategory::Monsters, *e))
            });
        }
        self.triggers.contacts = new;
        if moved {
            self.triggers.refresh_player_mirror();
        }
    }

    fn activator_entity<H: TriggerHost>(host: &H, c: Contact) -> Option<EntityRef> {
        match c.category {
            ActorCategory::Player => host.player().and_then(|p| p.entity),
            _ => c.entity,
        }
    }

    /// `explain`: who went into or out of a trigger.
    fn tell_touch<H: TriggerHost>(&self, host: &mut H, brush: EntityRef, what: &str, c: Contact) {
        if !self.explain {
            return;
        }
        let who = match (c.category, c.entity) {
            (ActorCategory::Player, _) | (_, None) => "the player".to_string(),
            (_, Some(e)) => Self::entity_name(host, e),
        };
        let name = Self::entity_name(host, brush);
        host.log("IO", &format!("{name} {what} {who}"));
    }

    /// `_on_trigger_enter(brush, trigger_id, activator_type, activator)`.
    pub fn on_trigger_enter<H: TriggerHost>(
        &mut self,
        host: &mut H,
        brush: EntityRef,
        key: &TriggerKey,
        c: Contact,
    ) {
        // What it does, and what its outputs do, is done to who set it off;
        // to the first player when no player did.
        host.act_as_player(c.player);
        self.enter(host, brush, key, c);
        host.act_as_player(0);
    }

    fn enter<H: TriggerHost>(
        &mut self,
        host: &mut H,
        brush: EntityRef,
        key: &TriggerKey,
        c: Contact,
    ) {
        let Some(props) = host.props(brush) else {
            return;
        };
        let once = trigger_is_once(props);
        if once && self.triggers.fired_once.contains(key) {
            return;
        }
        if c.category == ActorCategory::Player && !host.going_its_way(brush) {
            self.triggers.wrong_way.insert((key.clone(), c.player));
            return;
        }
        let action_value = props
            .get("trigger_action")
            .cloned()
            .unwrap_or(Value::Str("target".into()));
        let action = match &action_value {
            Value::Str(s) => s.clone(),
            other => py_str(other),
        };
        let activator = Self::activator_entity(host, c);
        self.tell_touch(host, brush, "entered by", c);
        match action_value {
            Value::Str(ref s) if s == "teleport" => {
                let node = host
                    .props(brush)
                    .and_then(|p| p.get("target_node"))
                    .cloned();
                match node {
                    Some(n) if n.truthy() => {
                        let node = py_str(&n);
                        if host.teleport(brush, &node, c) {
                            self.fire_output(host, brush, "OnTeleport", None, activator);
                        }
                    }
                    _ => host.log(
                        "Warning",
                        "Trigger action 'teleport' used but no target_node set.",
                    ),
                }
            }
            Value::Str(ref s) if s == "hurt" => {
                if c.category == ActorCategory::Player {
                    let damage = host.props(brush).map(trigger_damage).unwrap_or(10);
                    host.apply_player_damage(damage);
                    if !once {
                        set_kv(
                            &mut self.triggers.hurt_timers,
                            &(key.clone(), c.player),
                            HURT_INTERVAL,
                        );
                    }
                }
                if let (ActorCategory::Monsters, Some(who)) = (c.category, c.entity) {
                    let damage = host.props(brush).map(trigger_damage).unwrap_or(10);
                    host.apply_monster_damage(who, damage);
                    if !once {
                        set_kv(
                            &mut self.triggers.monster_timers,
                            &(key.clone(), who),
                            HURT_INTERVAL,
                        );
                    }
                }
            }
            Value::Str(ref s) if s == "target" => {
                self.fire_output(host, brush, "OnStartTouch", None, activator);
                self.fire_output(host, brush, "OnTrigger", None, activator);
            }
            _ => {}
        }
        let (dolly, save) = match host.props(brush) {
            Some(p) => (truthy(p, "dolly_zoom"), trigger_save(p)),
            None => (false, None),
        };
        if c.category == ActorCategory::Player && dolly {
            host.begin_dolly(key, brush);
        }
        if let Some(cmd) = save {
            host.queue_console_command(cmd);
        }
        host.trigger_event(TriggerEvent::Enter {
            trigger: brush,
            key: key.clone(),
            action,
            activator: c.category,
        });
        if once {
            self.triggers.fired_once.insert(key.clone());
            self.triggers.once_open.insert(key.clone());
        }
    }

    /// `_on_trigger_exit(brush, trigger_id, activator_type, activator)`.
    pub fn on_trigger_exit<H: TriggerHost>(
        &mut self,
        host: &mut H,
        brush: EntityRef,
        key: &TriggerKey,
        c: Contact,
    ) {
        // (A player who left the session leaves its triggers too.)
        let here = host.act_as_player(c.player);
        self.exit(host, brush, key, c, here);
        host.act_as_player(0);
    }

    fn exit<H: TriggerHost>(
        &mut self,
        host: &mut H,
        brush: EntityRef,
        key: &TriggerKey,
        c: Contact,
        here: bool,
    ) {
        if c.category == ActorCategory::Player {
            if here {
                host.end_dolly(key);
            }
            if self.triggers.wrong_way.remove(&(key.clone(), c.player)) {
                return;
            }
        }
        let once = host.props(brush).map(trigger_is_once).unwrap_or(true);
        // A Once trigger's one OnEndTouch closes the pass it fired on.
        if once && !self.triggers.once_open.remove(key) {
            return;
        }
        let activator = Self::activator_entity(host, c);
        self.tell_touch(host, brush, "left by", c);
        self.fire_output(host, brush, "OnEndTouch", None, activator);
        host.trigger_event(TriggerEvent::Exit {
            trigger: brush,
            key: key.clone(),
            activator: c.category,
        });
    }
}

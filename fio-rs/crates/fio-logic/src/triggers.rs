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
        Contact { category: ActorCategory::Player, entity: None, player: id }
    }
    fn thing(category: ActorCategory, e: EntityRef) -> Contact {
        Contact { category, entity: Some(e), player: 0 }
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

fn use_radius(props: &Map) -> f64 {
    props
        .get("use_radius")
        .and_then(py_float_of)
        .unwrap_or(96.0)
}

fn truthy(props: &Map, key: &str) -> bool {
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

/// What a trigger needs from the world.
pub trait TriggerHost: IoHost {
    /// The player who acts: the first, unless [`IoHost::act_as_player`] says
    /// another.
    fn player(&self) -> Option<PlayerView>;
    /// The ids of the players, in order.
    fn player_ids(&self) -> Vec<u32> {
        self.player().map(|p| p.id).into_iter().collect()
    }
    /// The physics props that may activate a trigger (`is_physics_prop`,
    /// not disabled), with positions, in the prop runtime's order.
    fn physics_props(&self) -> Vec<(EntityRef, [f64; 3])> {
        Vec::new()
    }
    /// The monsters that may activate a trigger (not disabled).
    fn monsters(&self) -> Vec<(EntityRef, [f64; 3])> {
        Vec::new()
    }
    /// `brush_aabb_bounds(brush)`: `(lo_x, lo_y, lo_z, hi_x, hi_y, hi_z)`.
    fn trigger_bounds(&self, e: EntityRef) -> [f64; 6];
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
    fn begin_dolly(&mut self, _key: &TriggerKey, _trigger: EntityRef) {}
    fn end_dolly(&mut self, _key: &TriggerKey) {}
    fn reset_dolly(&mut self) {}
    /// Advance the dolly zoom (when one is active).
    fn dolly_tick(&mut self, _step: f64) {}
    fn trigger_event(&mut self, _event: TriggerEvent) {}
    /// The use prompt the player is facing this tick (`is_default`: the
    /// generic "[E] Activate" hint rather than an authored label).
    fn show_use_prompt(&mut self, _prompt: &str, _is_default: bool) {}
}

/// `LogicTriggers.TRIGGER_POLL_TICK` etc.
pub const TRIGGER_POLL_TICK: f64 = 0.25;
pub const TRIGGER_POLL_EPSILON: f64 = 1.0e-9;
pub const HURT_INTERVAL: f64 = 0.5;
pub const DEFAULT_USE_LABEL: &str = "Activate";
pub const DEFAULT_USE_PROMPT: &str = "[E] Activate";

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
    contacts: Vec<(TriggerKey, Vec<Contact>)>,
    /// `player_in_triggers`: those any player is in.
    pub player_in_triggers: BTreeSet<TriggerKey>,
    poll_elapsed: f64,
    poll_elapsed_by_key: Vec<(TriggerKey, f64)>,
    /// Broad-phase candidates tested (a work count).
    pub pairs_tested: u64,
    /// How often each player has pressed the use key.
    use_generation: Vec<(u32, u64)>,
    use_seen: Vec<((TriggerKey, u32), u64)>,
    /// The frame's use prompt (the first player's).
    pub use_prompt: String,
    brushes: Vec<(TriggerKey, EntityRef)>,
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
        let now = self.generation(id) + 1;
        set_kv(&mut self.use_generation, &id, now);
    }
    /// `rebuild_trigger_index(brushes)`: the live triggers, in level order.
    pub fn rebuild_trigger_index<'a>(
        &mut self,
        brushes: impl IntoIterator<Item = (EntityRef, &'a Map)>,
    ) {
        self.brushes = brushes
            .into_iter()
            .enumerate()
            .filter(|(_, (_, p))| truthy(p, "is_trigger"))
            .map(|(i, (e, p))| (TriggerKey::of(p, i), e))
            .collect();
    }
    pub fn clear_trigger_index(&mut self) {
        self.brushes.clear();
    }
    pub fn trigger_brushes(&self) -> &[(TriggerKey, EntityRef)] {
        &self.brushes
    }
    fn brush_of(&self, key: &TriggerKey) -> Option<EntityRef> {
        get_kv(&self.brushes, key).copied()
    }

    /// The activators currently recorded in a trigger.
    pub fn contacts(&self, key: &TriggerKey) -> &[Contact] {
        get_kv(&self.contacts, key)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// `_reset_trigger_state()` (the fired set and hurt cadence survive;
    /// the dolly zoom is the host's: see [`IoManager::reset_trigger_state`]).
    pub fn reset_state(&mut self) {
        self.contacts.clear();
        self.player_in_triggers.clear();
        self.poll_elapsed = 0.0;
        self.poll_elapsed_by_key.clear();
        self.once_open.clear();
        self.wrong_way.clear();
        self.use_generation.clear();
        self.use_seen.clear();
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
        for (key, who) in &self.contacts {
            let mut row = vec![key.to_json()];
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
        let used = self
            .use_seen
            .iter()
            .map(|(k, g)| (k.clone(), (self.generation(k.1) - g) as f64));
        let used: Vec<_> = used.filter(|(_, age)| *age < 2.0).collect();
        let mut m = Map::new();
        for (key, v) in [
            ("contacts", Value::Array(contacts)),
            ("once_open", keys(&self.once_open)),
            ("wrong_way", Value::Array(wrong_way.collect())),
            ("hurt", theirs(&self.hurt_timers)),
            ("poll", Value::Float(self.poll_elapsed)),
            ("polls", pairs(&self.poll_elapsed_by_key)),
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
                Some(((key(row.first()?)?, player_of(row.get(2))), time(row.get(1)?)?))
            };
            list(name).iter().filter_map(row).collect()
        };
        self.contacts = list("contacts")
            .iter()
            .filter_map(|row| {
                let (trigger, who) = row.as_array()?.split_first()?;
                let who = who.iter().filter_map(|w| match w {
                    Value::Null | Value::Int(_) => Some(Contact::player(player_of(Some(w)))),
                    w => find(w.as_str()?),
                });
                Some((key(trigger)?, who.collect::<Vec<_>>())).filter(|(_, who)| !who.is_empty())
            })
            .collect();
        self.refresh_player_mirror();
        self.once_open = list("once_open").iter().filter_map(key).collect();
        let wrong = |v: &Value| match v.as_array() {
            Some(row) => Some((key(row.first()?)?, player_of(row.get(1)))),
            None => Some((key(v)?, FIRST_PLAYER)),
        };
        self.wrong_way = list("wrong_way").iter().filter_map(wrong).collect();
        self.hurt_timers = theirs("hurt");
        self.poll_elapsed = saved
            .get("poll")
            .and_then(time)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        self.poll_elapsed_by_key = pairs("polls");
        self.use_seen.clear();
        for (k, age) in theirs("used") {
            let now = self.generation(k.1).max(2);
            set_kv(&mut self.use_generation, &k.1, now);
            self.use_seen.push((k, now - (age.clamp(0.0, 2.0) as u64)));
        }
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
        self.brushes
            .iter()
            .find(|(_, b)| *b == e)
            .map(|(k, _)| k.clone())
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
        self.player_in_triggers = self
            .contacts
            .iter()
            .filter(|(_, c)| c.iter().any(|c| c.category == ActorCategory::Player))
            .map(|(k, _)| k.clone())
            .collect();
    }

    /// The non-player contacts per trigger (`_nonplayer_trigger_contacts`).
    pub fn nonplayer_contacts(&self) -> Vec<(TriggerKey, Vec<Contact>)> {
        self.contacts
            .iter()
            .filter_map(|(k, c)| {
                let v: Vec<Contact> = c
                    .iter()
                    .copied()
                    .filter(|c| c.category != ActorCategory::Player)
                    .collect();
                if v.is_empty() {
                    None
                } else {
                    Some((k.clone(), v))
                }
            })
            .collect()
    }
}

struct Entry {
    key: TriggerKey,
    brush: EntityRef,
    bounds: [f32; 6],
    mask: u8,
    activation: String,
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

    /// `_sample_use_prompt()`: the "[E] ..." line for the use trigger the
    /// player is facing now ("" for none).
    pub fn sample_use_prompt<H: TriggerHost>(&self, host: &H) -> String {
        let Some(player) = host.player() else {
            return String::new();
        };
        let t = &self.triggers;
        let forward = forward_of(&player);
        for (key, e) in &t.brushes {
            let Some(props) = host.props(*e) else {
                continue;
            };
            if trigger_activation(props) != "use" {
                continue;
            }
            if truthy(props, "disabled") {
                continue;
            }
            if parse_actor_filters(props.get("trigger_filters")) & 1 == 0 {
                continue;
            }
            if trigger_is_once(props) && t.fired_once.contains(key) {
                continue;
            }
            let centre = host.use_centre(*e);
            let radius = use_radius(props);
            let off = [
                centre[0] - player.pos[0],
                centre[1] - player.pos[1],
                centre[2] - player.pos[2],
            ];
            let dsq = off[0] * off[0] + off[1] * off[1] + off[2] * off[2];
            if !use_trigger_contains(dsq, radius) {
                continue;
            }
            let coincident = dsq <= 1.0e-8;
            let facing =
                (off[0] * forward[0] + off[1] * forward[1] + off[2] * forward[2]) / dsq.sqrt();
            if coincident || facing > 0.5 {
                let label = match props.get("use_label") {
                    Some(v) if v.truthy() => py_str(v),
                    _ => DEFAULT_USE_LABEL.to_string(),
                };
                return format!("[E] {}", label);
            }
        }
        String::new()
    }

    /// `_handle_triggers(use_key_pressed, delta)`: the per-tick entry point.
    pub fn handle_triggers<H: TriggerHost>(
        &mut self,
        host: &mut H,
        use_key_pressed: bool,
        delta: f64,
    ) {
        self.triggers.use_prompt.clear();
        let ids = host.player_ids();
        for (place, &id) in ids.iter().enumerate() {
            host.act_as_player(id);
            if (use_key_pressed && place == 0) || host.player().is_some_and(|p| p.used) {
                self.triggers.pressed_use(id);
            }
            let prompt = self.sample_use_prompt(host);
            if !prompt.is_empty() {
                host.show_use_prompt(&prompt, prompt == DEFAULT_USE_PROMPT);
            }
            if place == 0 {
                self.triggers.use_prompt = prompt;
            }
        }
        host.act_as_player(0);
        let step = delta;
        self.triggers.poll_elapsed += if step > 0.0 { step } else { 0.0 };
        while self.triggers.poll_elapsed + TRIGGER_POLL_EPSILON >= TRIGGER_POLL_TICK {
            let e = self.triggers.poll_elapsed - TRIGGER_POLL_TICK;
            self.triggers.poll_elapsed = if e > 0.0 { e } else { 0.0 };
            let mut due = Vec::new();
            let brushes = self.triggers.brushes.clone();
            for (slot, (key, b)) in brushes.iter().enumerate() {
                let interval = host.props(*b).map(trigger_poll_interval).unwrap_or(1.0);
                let mut elapsed = match get_kv(&self.triggers.poll_elapsed_by_key, key) {
                    Some(v) => *v,
                    None => {
                        let steps =
                            ((interval / TRIGGER_POLL_TICK).round_ties_even() as i64).max(1);
                        (slot as i64 % steps) as f64 * TRIGGER_POLL_TICK
                    }
                };
                elapsed += TRIGGER_POLL_TICK;
                if elapsed + TRIGGER_POLL_EPSILON >= interval {
                    due.push(key.clone());
                    elapsed %= interval;
                }
                set_kv(&mut self.triggers.poll_elapsed_by_key, key, elapsed);
            }
            if !due.is_empty() {
                if let Some(h) = self.triggers.poll_history.as_mut() {
                    h.push(due.clone());
                }
                self.poll_triggers(host, false, Some(&due));
            }
        }
        for id in ids {
            if host.act_as_player(id) {
                host.dolly_tick(step);
            }
        }
        host.act_as_player(0);
    }

    /// `_poll_triggers(use_key_pressed, trigger_ids)`: one occupancy poll of
    /// the given triggers (all when `None`).
    pub fn poll_triggers<H: TriggerHost>(
        &mut self,
        host: &mut H,
        use_key_pressed: bool,
        trigger_ids: Option<&[TriggerKey]>,
    ) {
        // The players, in their order: the first rows of the pass.
        let mut players: Vec<PlayerView> = Vec::new();
        for id in host.player_ids() {
            if host.act_as_player(id) {
                players.extend(host.player());
            }
        }
        host.act_as_player(0);
        let Some(first) = players.first() else { return };
        if use_key_pressed {
            self.triggers.pressed_use(first.id);
        }
        let ids: Vec<TriggerKey> = match trigger_ids {
            Some(ids) => ids.to_vec(),
            None => self
                .triggers
                .brushes
                .iter()
                .map(|(k, _)| k.clone())
                .collect(),
        };
        if ids.is_empty() {
            return;
        }

        let mut entries: Vec<Entry> = Vec::new();
        let mut polled: Vec<TriggerKey> = Vec::new();
        for (key, b) in self.triggers.brushes.clone() {
            if !ids.contains(&key) {
                continue;
            }
            if !polled.contains(&key) {
                polled.push(key.clone());
            }
            let Some(props) = host.props(b) else { continue };
            if truthy(props, "disabled") {
                continue;
            }
            let activation = trigger_activation(props);
            let bounds = if activation == "use" {
                let c = host.use_centre(b);
                let r = use_radius(props);
                [c[0] - r, c[1] - r, c[2] - r, c[0] + r, c[1] + r, c[2] + r]
            } else {
                host.trigger_bounds(b)
            };
            let mask = parse_actor_filters(props.get("trigger_filters"));
            if mask != 0 {
                entries.push(Entry {
                    key,
                    brush: b,
                    bounds: bounds.map(|x| x as f32),
                    mask,
                    activation,
                });
            }
        }

        let mut new_contacts: Vec<(TriggerKey, Vec<Contact>)> = self
            .triggers
            .contacts
            .iter()
            .filter(|(k, _)| !polled.contains(k))
            .cloned()
            .collect();

        if entries.is_empty() {
            self.triggers.contacts = new_contacts;
            self.triggers.refresh_player_mirror();
            return;
        }

        let wanted = entries.iter().fold(0u8, |m, e| m | e.mask);
        let mut rows: Vec<(Contact, [f32; 3])> = players
            .iter()
            .map(|p| (Contact::player(p.id), p.pos.map(|x| x as f32)))
            .collect();
        if wanted & 2 != 0 {
            for (e, p) in host.physics_props() {
                rows.push((Contact::thing(ActorCategory::Props, e), p.map(|x| x as f32)));
            }
        }
        if wanted & 4 != 0 {
            for (e, p) in host.monsters() {
                rows.push((Contact::thing(ActorCategory::Monsters, e), p.map(|x| x as f32)));
            }
        }

        // The sorted-axis sweep, per category, per trigger.
        let mut pairs: Vec<(usize, usize)> = Vec::new(); // (row, entry)
        for cat in [
            ActorCategory::Player,
            ActorCategory::Props,
            ActorCategory::Monsters,
        ] {
            let mut cat_rows: Vec<usize> = (0..rows.len())
                .filter(|&i| rows[i].0.category == cat)
                .collect();
            if cat_rows.is_empty() {
                continue;
            }
            cat_rows.sort_by(|&a, &b| {
                rows[a].1[0]
                    .partial_cmp(&rows[b].1[0])
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for (ti, entry) in entries.iter().enumerate() {
                if entry.mask & cat.bit() == 0 {
                    continue;
                }
                let b = entry.bounds;
                for &r in &cat_rows {
                    let p = rows[r].1;
                    if p[0] < b[0] || p[0] > b[3] {
                        continue;
                    }
                    self.triggers.pairs_tested += 1;
                    if p[1] >= b[1] && p[1] <= b[4] && p[2] >= b[2] && p[2] <= b[5] {
                        pairs.push((r, ti));
                    }
                }
            }
        }
        // (row, entry) of the players: their rows are the first.
        let player_inside: BTreeSet<(usize, usize)> = pairs
            .iter()
            .copied()
            .filter(|(r, _)| *r < players.len())
            .collect();
        for &(r, ti) in &pairs {
            let key = &entries[ti].key;
            let contact = rows[r].0;
            match new_contacts.iter_mut().find(|(k, _)| k == key) {
                Some((_, list)) => {
                    if !list.contains(&contact) {
                        list.push(contact);
                    }
                }
                None => new_contacts.push((key.clone(), vec![contact])),
            }
        }

        let old_contacts = std::mem::take(&mut self.triggers.contacts);
        for key in &polled {
            let old = get_kv(&old_contacts, key).cloned().unwrap_or_default();
            let new = get_kv(&new_contacts, key).cloned().unwrap_or_default();
            let entered: Vec<Contact> = new.iter().copied().filter(|c| !old.contains(c)).collect();
            let exited: Vec<Contact> = old.iter().copied().filter(|c| !new.contains(c)).collect();
            let Some(brush) = self.triggers.brush_of(key) else {
                continue;
            };
            for c in &entered {
                let is_use = host
                    .props(brush)
                    .map(|p| trigger_activation(p) == "use")
                    .unwrap_or(false);
                if !is_use {
                    self.on_trigger_enter(host, brush, key, *c);
                }
            }
            if !exited.is_empty() {
                for c in &exited {
                    let is_use = host
                        .props(brush)
                        .map(|p| trigger_activation(p) == "use")
                        .unwrap_or(false);
                    if !is_use {
                        self.on_trigger_exit(host, brush, key, *c);
                    }
                }
                self.triggers.hurt_timers.retain(|((k, id), _)| {
                    k != key || !exited.contains(&Contact::player(*id))
                });
            }
        }
        self.triggers.contacts = new_contacts;
        self.triggers.refresh_player_mirror();

        // Use triggers: the queued use-key generation, the sphere, facing;
        // each player's own.
        let uses = entries.iter().enumerate().filter(|(_, e)| e.activation == "use");
        let uses = uses.flat_map(|e| players.iter().enumerate().map(move |p| (e, p)));
        for ((ti, entry), (row, player)) in uses {
            let player_pos = player.pos.map(|x| x as f32);
            let generation = self.triggers.generation(player.id);
            let seen = (entry.key.clone(), player.id);
            let last_seen = get_kv(&self.triggers.use_seen, &seen)
                .copied()
                .unwrap_or(generation);
            let use_edge = last_seen < generation;
            set_kv(&mut self.triggers.use_seen, &seen, generation);
            if !player_inside.contains(&(row, ti)) || !use_edge {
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
            if once && self.triggers.fired_once.contains(&entry.key) {
                continue;
            }
            self.on_trigger_enter(
                host,
                entry.brush,
                &entry.key.clone(),
                Contact::player(player.id),
            );
        }

        // Persistent hurt triggers, for the triggers sampled now.
        for key in &polled {
            if !self.triggers.player_in_triggers.contains(key) {
                continue;
            }
            let Some(brush) = self.triggers.brush_of(key) else {
                continue;
            };
            let Some(props) = host.props(brush) else {
                continue;
            };
            let is_hurt = matches!(props.get("trigger_action"), Some(Value::Str(s)) if s == "hurt");
            if is_hurt && trigger_activation(props) != "use" {
                let interval = trigger_poll_interval(props);
                let damage = trigger_damage(props);
                for ((_, id), left) in
                    self.triggers.hurt_timers.iter_mut().filter(|((k, _), _)| k == key)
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

    fn enter<H: TriggerHost>(&mut self, host: &mut H, brush: EntityRef, key: &TriggerKey, c: Contact) {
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
                        set_kv(&mut self.triggers.hurt_timers, &(key.clone(), c.player), HURT_INTERVAL);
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

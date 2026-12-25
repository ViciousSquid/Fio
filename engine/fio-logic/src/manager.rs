//! `IOManager` (editor/io_system.py): firing outputs, resolving targets,
//! delivering inputs now or after a delay, and the zero-delay loop guard.
//!
//! The manager knows nothing about how the world stores entities. It sees
//! them through [`IoHost`], which the simulation (or a test) implements:
//! lookups by id / name / group, an entity's property bag and connection
//! list, its LogicState store, and the side effects that belong to other
//! systems (render touch, collision rebuild, physics wake, logging, the
//! handlers for doors/movers/sounds/... that live in the simulation).
//!
//! Ordering is exactly the Python's:
//!
//! * an output's connections are delivered in storage order, a zero-delay
//!   one in place (nested inside the handler that fired it);
//! * delayed events are queued in the order they were fired; each
//!   [`IoManager::update`] advances the clock and delivers, **in queue
//!   order**, every event whose time has come -- including events queued
//!   by those deliveries if they are already due. (A queue position, not
//!   the due time, orders events that fall due in the same update.)

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::hash::BuildHasher;
use std::sync::Arc;

use fio_json::{Map, Value};

use crate::connection::{OutputConnection, VALUE_TOKEN};
use crate::due::Due;
use crate::pystr::{py_int_parse, py_str, PyInt};
use crate::registry::{io_type, IoRegistry, SOLID_TOOL_INPUTS, SOLID_TOOL_TYPES};
use crate::store::{LogicStateMut, StoreRegistry};
use crate::timing::LogicTiming;
use crate::triggers::TriggerRuntime;
use crate::values::StateValue;

/// A handle the host gives to one of its entities (a brush or a Thing).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntityRef(pub u32);

/// The two entity shapes Fio has: a brush (a dict in Python) or a Thing.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EntityKind {
    Brush,
    Thing,
}

/// An input the host implements (doors, movers, lights' paths, sounds,
/// props, portals, ...): see [`crate::handlers`] for which ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostInput<'a> {
    pub target: EntityRef,
    /// The target's I/O type (`IOManager._get_entity_type`).
    pub entity_type: &'a str,
    /// The input name, lowercased.
    pub input: &'a str,
    pub parameter: &'a str,
}

/// Events the logic code raises for the plugin bus.
#[derive(Clone, Debug, PartialEq)]
pub enum HostEvent {
    /// `state_changed(store, key, value, entity)`.
    StateChanged {
        store: String,
        key: String,
        value: StateValue,
        entity: Option<EntityRef>,
    },
}

/// What the logic code needs from the world it runs in.
///
/// Only the first group is required; everything else has a default that
/// does nothing, which is what a bare Python `IOManager` with no logic
/// thread does.
pub trait IoHost {
    // -- resolution (the manager's finders) --------------------------------

    /// `_find_entity(name)`.
    fn find_by_name(&self, name: &str) -> Option<EntityRef>;
    /// `_find_entity_by_id(id)` (`None` when no id finder is set).
    fn find_by_id(&self, id: &str) -> Option<EntityRef>;
    /// `_find_group(name, group_id)`: the members of the group (possibly
    /// empty), or `None` when there is no such group. See
    /// [`crate::groups`] for the Python's membership rules.
    fn find_group(&self, _name: &str, _group_id: &str) -> Option<Vec<EntityRef>> {
        None
    }
    /// Whether an entity finder is set at all (`I/O: No entity finder set!`).
    fn has_entity_finder(&self) -> bool {
        true
    }

    // -- entity data ---------------------------------------------------------

    /// Brush, Thing, or `None` for anything else (type `unknown`).
    fn kind(&self, e: EntityRef) -> Option<EntityKind>;
    /// The property bag: a brush's dict, a Thing's `properties`.
    fn props(&self, e: EntityRef) -> Option<&Map>;
    fn props_mut(&mut self, e: EntityRef) -> Option<&mut Map>;
    /// What the streaming, having parked it, makes of it whatever its record
    /// says: hidden, disabled.
    fn parked(&self, _e: EntityRef) -> (bool, bool) {
        (false, false)
    }
    /// `engine.brush_faces.solid_tool_kind(brush)`: `"clip"` / `"nodraw"`
    /// when every face is that tool texture (needs the faces, so the world
    /// answers).
    fn solid_tool_kind(&self, _e: EntityRef) -> Option<&'static str> {
        None
    }
    /// The entity's `_io_connections`, in storage order.
    fn connections(&self, e: EntityRef) -> &[OutputConnection];
    fn connections_mut(&mut self, e: EntityRef) -> Option<&mut Vec<OutputConnection>>;
    /// The entity's LogicState view, when it is one.
    fn logic_state(&mut self, _e: EntityRef) -> Option<LogicStateMut<'_>> {
        None
    }
    /// The process-wide store registry (for `query_keyvalue` fallback).
    fn store_registry(&mut self) -> Option<&mut StoreRegistry> {
        None
    }
    /// Names of the outputs this entity has of its own (`ENTITY_IO_PROVIDERS`,
    /// e.g. a GUI face's buttons).
    fn entity_extra_outputs(&self, _e: EntityRef) -> Vec<String> {
        Vec::new()
    }

    // -- side effects --------------------------------------------------------

    /// Called at the top of every [`IoManager::fire_output`] (before the
    /// `io_enabled` check), as the Python tests' recording wrapper sees it;
    /// a tracing hook for the host.
    fn on_output(&mut self, _source: EntityRef, _output_name: &str, _value: Option<&str>) {}
    /// Whether anyone but the wires hears this output (lower case) of the
    /// object with that UUID: a game's own code (Rust only).
    fn hears(&self, _source_id: &str, _output: &str) -> bool {
        false
    }
    /// It fired, set off by `activator` (as [`IoManager::activator_word`]).
    fn heard(
        &mut self,
        _source_id: &str,
        _output_name: &str,
        _value: Option<&str>,
        _activator: String,
    ) {
    }
    /// `engine.change_journal.touch(entity)`.
    fn touch(&mut self, _e: EntityRef) {}
    /// The logic_timers written since the last call, into `out`. False: it
    /// is not known which, and every one is to be read again.
    fn written_timers(&mut self, _out: &mut Vec<EntityRef>) -> bool {
        false
    }
    /// `engine.brush_placement.settle(brush)` before an input on a brush.
    fn settle_parked(&mut self, _e: EntityRef) {}
    /// `logic.collision_runtime.mark_dirty()`.
    fn mark_collision_dirty(&mut self) {}
    /// A Light's colour was `had` (0 to 1) and is another now, by an input
    /// (Rust only: it is drawn fading).
    fn light_colour_was(&mut self, _e: EntityRef, _had: [f32; 3]) {}
    /// `_wake_physics_body(logic, entity)`.
    fn wake_physics_body(&mut self, _e: EntityRef) {}
    /// `debug_log(category, message)`.
    fn log(&mut self, _category: &str, _message: &str) {}
    /// The plugin event bus (`logic._plugin_emit`).
    fn emit(&mut self, _event: HostEvent) {}
    /// An input for something with a UUID that is no entity (Rust only: a
    /// link of the map's navigation): whether there is such a thing.
    fn other_input(&mut self, _target_name: &str, _target_id: &str, _input: &str) -> bool {
        false
    }
    /// `game_state.queue_console_command(cmd)`.
    fn queue_console_command(&mut self, _command: &str) {}
    /// How many connections call `input_name` on the entity named /
    /// identified so (the reverse index; see [`crate::index`]).
    fn count_incoming_connections(
        &self,
        _target_name: &str,
        _target_id: &str,
        _input_name: &str,
    ) -> usize {
        0
    }
    /// Whether the player is inside this trigger's derived bounds
    /// (`TouchTest`); `None` when there is no player.
    fn player_inside_trigger(&self, _e: EntityRef) -> Option<bool> {
        None
    }
    /// The player whose doing the chain in progress is (its id, from 1; what
    /// is done to "the player" is done to that one), or 0 for the first.
    fn acting_player(&self) -> u32 {
        0
    }
    /// From now on it is player `id` (0: the first). False, and the first
    /// acts, when there is no such player.
    fn act_as_player(&mut self, _id: u32) -> bool {
        true
    }
    /// `world_runtime.monster_spawn_health[id]` (`Respawn`).
    fn monster_spawn_health(&self, _entity_id: &str) -> Option<i64> {
        None
    }

    /// The health and ammo a monster began with (`GiveHealth`, `GiveAmmo`,
    /// `Respawn`; Rust only).
    fn monster_began_with(&self, _e: EntityRef) -> Option<(i64, i64)> {
        None
    }

    /// `name`'s count in a monster's inventory after `change` (0: just
    /// looking); `None` for one without an inventory (Rust only).
    fn monster_item(&mut self, _e: EntityRef, _name: &str, _change: i64) -> Option<i64> {
        None
    }
    /// The inventory the map gave a monster.
    fn monster_began_carrying(&self, _e: EntityRef) -> Option<Value> {
        None
    }

    /// A LogicState key worked out when it is asked, never stored
    /// (`distance:player`, `ground`...; Rust only), about `who`: a player's
    /// word or an object's UUID. `None`: there is no such key, or no answer.
    fn live_value(&self, _who: &str, _key: &str) -> Option<StateValue> {
        None
    }

    // -- inputs the host implements -----------------------------------------

    /// Run an input registered as [`Handler::Host`]. An `Err` is logged as a
    /// failed handler (the Python's caught exception).
    fn handle_input(&mut self, _io: &mut IoManager, call: &HostInput<'_>) -> Result<(), String> {
        Err(format!(
            "no host implementation for {}.{}",
            call.entity_type, call.input
        ))
    }
    /// `ENTITY_INPUT_HANDLERS`: an input the entity has of its own, tried
    /// before the generic inputs. `Ok(true)` when it was one.
    fn entity_input(
        &mut self,
        _io: &mut IoManager,
        _e: EntityRef,
        _input_lower: &str,
        _parameter: &str,
    ) -> Result<bool, String> {
        Ok(false)
    }
}

/// A native handler: `handler(entity, parameter, logic)`.
pub type NativeHandler = fn(&mut IoManager, &mut dyn IoHost, EntityRef, &str) -> Result<(), String>;
/// A handler supplied at run time (plugins, tests).
pub type CustomHandler = Arc<
    dyn Fn(&mut IoManager, &mut dyn IoHost, EntityRef, &str) -> Result<(), String> + Send + Sync,
>;

/// What a `(type, input)` pair runs.
#[derive(Clone)]
pub enum Handler {
    /// Implemented in this crate.
    Native(NativeHandler),
    /// Implemented by the host ([`IoHost::handle_input`]).
    Host,
    Custom(CustomHandler),
}

/// `PendingEvent`: a delayed delivery.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingEvent {
    pub fire_time: f64,
    pub target_name: String,
    pub input_name: String,
    pub parameter: String,
    pub source_name: String,
    pub target_id: String,
    pub source_id: String,
    pub activator_id: String,
    /// [`IoHost::acting_player`] when it was sent.
    pub player: u32,
}

/// An output fired off the tick thread, delivered at the next update.
#[derive(Clone, Debug)]
pub struct ForeignOutput {
    pub source: EntityRef,
    pub output_name: String,
    pub value: Option<String>,
    pub activator: Option<EntityRef>,
}

/// Where a chain of connections is: what [`IoManager`] knows about the
/// delivery in progress. An interrupted chain is taken up again with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChainContext {
    source_entity: Option<EntityRef>,
    source_id: String,
    activator_entity: Option<EntityRef>,
    activator_id: String,
    depth: usize,
    trail: Vec<String>,
    /// Set by the host's side of it: whose doing the chain is.
    player: u32,
}

impl ChainContext {
    /// [`IoHost::acting_player`] of the chain.
    pub fn player(&self) -> u32 {
        self.player
    }
}

/// The rest of an interrupted chain: see [`IoManager::interrupt`].
#[derive(Clone, Debug)]
pub struct Deferred {
    context: ChainContext,
    work: Work,
}

#[derive(Clone, Debug)]
enum Work {
    /// A `fire_output` call not begun.
    Output {
        source: EntityRef,
        output: String,
        value: Option<String>,
        activator: Option<EntityRef>,
    },
    /// The connections of a `fire_output` from its `i`th on.
    Connections(Firing),
    /// An `_execute_input` call.
    Input {
        target_name: String,
        input: String,
        parameter: String,
        source_name: String,
        target_id: String,
        source_entity: Option<EntityRef>,
        source_id: String,
        activator_id: String,
    },
    /// A `_deliver_input` call (one member of a group).
    Deliver {
        target: EntityRef,
        target_name: String,
        input: String,
        parameter: String,
        source_entity: Option<EntityRef>,
        source_id: String,
        activator_id: String,
    },
}

/// A `fire_output` part way through its source's connections.
#[derive(Clone, Debug)]
struct Firing {
    source: EntityRef,
    output: String,
    lower: String,
    value: Option<String>,
    source_name: String,
    source_id: String,
    activator_id: String,
    i: usize,
    matching: usize,
}

/// `IOManager.MAX_CHAIN_DEPTH`.
pub const MAX_CHAIN_DEPTH: usize = 64;

// Rust only: what one map may ask of the machine, far above what any needs.
// A chain that fans out reaches no great depth and never ends (two wires on
// each of forty relays are 2^40 deliveries), and a value sent round a loop as
// `{value}{value}` doubles until the memory is gone.

/// Inputs delivered in one tick.
pub const MAX_DELIVERIES: usize = 100_000;
/// Delayed deliveries waiting.
pub const MAX_PENDING: usize = 100_000;
/// Bytes of one value sent along a wire.
pub const MAX_VALUE: usize = 64 * 1024;

/// `text` with at most `most` bytes kept, cut between two characters.
fn cut(text: &mut String, most: usize) {
    if text.len() > most {
        let at = (0..=most)
            .rev()
            .find(|&i| text.is_char_boundary(i))
            .unwrap_or(0);
        text.truncate(at);
    }
}

/// The outputs whose value only a wire that says `{value}` gets, in small
/// letters (Rust only: Python fires them without one).
const TOLD_IF_ASKED: [&str; 4] = ["onspawn", "ondeath", "ondamaged", "onplayerdeath"];

/// `engine.spatial.authored_flag(obj, flag)`: what the record says, parked or
/// not ([`IoHost::parked`] is no part of a record).
pub fn authored_flag(props: Option<&Map>, flag: &str, default: bool) -> bool {
    props
        .and_then(|p| p.get(flag))
        .map_or(default, Value::truthy)
}

/// `engine.spatial.set_authored_flag(obj, flag, value)` (and its `touch`).
pub fn set_authored_flag(host: &mut dyn IoHost, e: EntityRef, flag: &str, value: bool) -> bool {
    let Some(props) = host.props_mut(e) else {
        return false;
    };
    props.insert(flag, Value::Bool(value));
    host.touch(e);
    true
}

/// `io_enabled(obj)`.
pub fn io_enabled(props: Option<&Map>) -> bool {
    match props {
        Some(p) => p.get("io_enabled").map(Value::truthy).unwrap_or(true),
        None => true,
    }
}

fn text_of(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_str(v),
    }
}

/// `IOManager._get_entity_type(entity)`.
pub fn manager_entity_type(
    kind: Option<EntityKind>,
    props: Option<&Map>,
    solid_tool: Option<&str>,
) -> String {
    match (kind, props) {
        (Some(EntityKind::Brush), Some(p)) => {
            if let Some(k) = solid_tool {
                return k.to_string();
            }
            let flag = |k: &str| p.get(k).map(Value::truthy).unwrap_or(false);
            if flag("is_section") {
                "section"
            } else if flag("is_gravity_volume") {
                "gravity"
            } else if flag("is_trigger") {
                "trigger"
            } else if flag("is_door") {
                "door"
            } else if flag("is_mover") {
                "mover"
            } else if flag("is_water") {
                "water"
            } else if flag("is_fog") {
                "fog"
            } else {
                "brush"
            }
            .to_string()
        }
        (Some(EntityKind::Thing), Some(p)) => io_type(
            &p.get("type")
                .map(py_str)
                .unwrap_or_else(|| "thing".to_string()),
        ),
        _ => "unknown".to_string(),
    }
}

/// `get_entity_type_for_io(entity)` (the module function the editor and
/// validation use: like the manager's, without `water`/`fog`).
pub fn entity_type_for_io(
    kind: Option<EntityKind>,
    props: Option<&Map>,
    solid_tool: Option<&str>,
) -> String {
    match (kind, props) {
        (Some(EntityKind::Brush), Some(p)) => {
            if let Some(k) = solid_tool {
                return k.to_string();
            }
            let flag = |k: &str| p.get(k).map(Value::truthy).unwrap_or(false);
            if flag("is_section") {
                "section"
            } else if flag("is_gravity_volume") {
                "gravity"
            } else if flag("is_trigger") {
                "trigger"
            } else if flag("is_door") {
                "door"
            } else if flag("is_mover") {
                "mover"
            } else {
                "brush"
            }
            .to_string()
        }
        (Some(EntityKind::Thing), Some(p)) => {
            let etype = p
                .get("type")
                .map(py_str)
                .unwrap_or_else(|| "thing".to_string());
            if etype == "portal" {
                return "portal".into();
            }
            io_type(&etype)
        }
        _ => "unknown".to_string(),
    }
}

/// `pending_events`: the delayed inputs, by the order they were sent in, and
/// when each is due. Only those whose time has come are looked at.
#[derive(Clone, Debug, Default)]
struct Pending {
    events: BTreeMap<u64, PendingEvent>,
    due: Due,
    sent: u64,
}

impl Pending {
    fn push(&mut self, event: PendingEvent) {
        self.due.push(event.fire_time, self.sent);
        self.events.insert(self.sent, event);
        self.sent += 1;
    }

    fn len(&self) -> usize {
        self.events.len()
    }

    /// One that is gone is passed over when it is due; but they are not left
    /// to pile up until then.
    fn forget_gone(&mut self) {
        if self.due.len() > 2 * self.events.len() + 64 {
            self.due.clear();
            for (&n, e) in &self.events {
                self.due.push(e.fire_time, n);
            }
        }
    }
}

impl FromIterator<PendingEvent> for Pending {
    fn from_iter<T: IntoIterator<Item = PendingEvent>>(events: T) -> Self {
        let mut out = Pending::default();
        events.into_iter().for_each(|e| out.push(e));
        out
    }
}

/// The dispatcher.
pub struct IoManager {
    pending: Pending,
    /// The list an `update` is iterating, once a handler rebound
    /// `pending_events` underneath it (Python keeps iterating the old list).
    detached: Option<Pending>,
    updating: bool,
    /// Scratch: the events an `update` delivers.
    due: Vec<u64>,
    /// How many delayed inputs [`IoManager::update`] has looked at.
    pub looked: u64,
    pub current_time: f64,
    handlers: HashMap<(String, String), Handler>,
    source_entity: Option<EntityRef>,
    source_id: String,
    activator_entity: Option<EntityRef>,
    activator_id: String,
    foreign_outputs: VecDeque<ForeignOutput>,
    /// LogicGate signal state: gate key -> asserted signal names.
    pub gate_inputs: HashMap<String, BTreeSet<String>>,
    chain_depth: usize,
    chain_aborted: bool,
    /// Inputs delivered since the last [`IoManager::update`] began.
    deliveries: usize,
    /// What went over a limit is told of once in a tick.
    told_of_limit: bool,
    chain_trail: Vec<String>,
    /// [`IoHost::acting_player`] as the last delivery found it (what
    /// [`ChainContext`] takes, which is made without the host).
    player: u32,
    /// An input that cannot run inside the manager waits for its host, and
    /// what follows it waits in `deferred`: see [`IoManager::interrupt`].
    interrupted: bool,
    deferred: Vec<Deferred>,
    /// The I/O declarations (`IO_REGISTRY`).
    pub registry: IoRegistry,
    /// `logic.timing_runtime`.
    pub timing: LogicTiming,
    /// What a LogicState's `Random` draws from (Rust only).
    chance: u64,
    /// `logic.trigger_runtime`'s state machine.
    pub triggers: TriggerRuntime,
    /// `IO_DEBUG_ENABLED`.
    pub debug_enabled: bool,
    /// Rust only: the I/O lines also say the value carried, who began the
    /// chain, and why a wire did nothing (its I/O off, no such input).
    pub explain: bool,
}

impl Default for IoManager {
    fn default() -> Self {
        Self::new()
    }
}

impl IoManager {
    /// A manager with the default declarations and no handlers (a bare
    /// Python `IOManager()`); see [`crate::handlers::register_all_input_handlers`].
    pub fn new() -> Self {
        IoManager {
            pending: Pending::default(),
            detached: None,
            updating: false,
            due: Vec::new(),
            looked: 0,
            current_time: 0.0,
            handlers: HashMap::new(),
            source_entity: None,
            source_id: String::new(),
            activator_entity: None,
            activator_id: String::new(),
            foreign_outputs: VecDeque::new(),
            gate_inputs: HashMap::new(),
            chain_depth: 0,
            chain_aborted: false,
            deliveries: 0,
            told_of_limit: false,
            chain_trail: Vec::new(),
            player: 0,
            interrupted: false,
            deferred: Vec::new(),
            registry: IoRegistry::with_defaults(),
            timing: LogicTiming::default(),
            chance: RandomState::new().hash_one(0u8),
            triggers: TriggerRuntime::default(),
            debug_enabled: true,
            explain: false,
        }
    }

    /// `Random` draws the same numbers again after the same `seed`: a session
    /// begins at one of its own.
    pub fn seed_chance(&mut self, seed: u64) {
        self.chance = seed;
    }

    /// A whole number from `low` to `high`, both among them (SplitMix64).
    pub(crate) fn pick(&mut self, low: i64, high: i64) -> i64 {
        let (low, high) = (low.min(high), low.max(high));
        self.chance = self.chance.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.chance;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let how_many = high.abs_diff(low) as u128 + 1;
        low.wrapping_add(((z as u128 * how_many) >> 64) as u64 as i64)
    }

    // -- the pending queue -----------------------------------------------------

    /// `pending_events`, in queue order (a list made for the asking).
    pub fn pending_events(&self) -> Vec<&PendingEvent> {
        self.pending.events.values().collect()
    }
    /// `pending_events = events` (rebinding: an update in progress goes on
    /// iterating the list it started with).
    pub fn set_pending_events(&mut self, events: Vec<PendingEvent>) {
        let old = std::mem::replace(&mut self.pending, events.into_iter().collect());
        if self.updating && self.detached.is_none() {
            self.detached = Some(old);
        }
    }
    /// Take the events that are `own` out of the queue (`CancelPending`: a
    /// new list bound); how many they were.
    pub fn cancel_pending(&mut self, own: impl Fn(&PendingEvent) -> bool) -> usize {
        let before = self.pending.len();
        if self.updating && self.detached.is_none() {
            let events = self.pending.events.values();
            let kept = events.filter(|e| !own(e)).cloned().collect();
            self.set_pending_events(kept);
        } else {
            self.pending.events.retain(|_, e| !own(e));
            self.pending.forget_gone();
        }
        before - self.pending.len()
    }
    /// `pending_events.append(event)`.
    pub fn push_pending(&mut self, event: PendingEvent) {
        self.pending.push(event);
    }

    // -- context -------------------------------------------------------------

    pub fn current_source(&self) -> Option<EntityRef> {
        self.source_entity
    }
    pub fn current_source_id(&self) -> &str {
        &self.source_id
    }
    pub fn current_activator(&self) -> Option<EntityRef> {
        self.activator_entity
    }
    /// [`ACTIVATOR_TOKEN`](crate::ACTIVATOR_TOKEN) in the input being
    /// delivered, as a word a command understands: the activator's UUID, or
    /// the player's word. A player has no UUID: a chain they begin is the
    /// trigger's or the Player Start's own, where a Prop or a Monster that
    /// begins one is always named.
    pub fn activator_word(&self, host: &dyn IoHost) -> String {
        self.word_of(host, self.activator_entity, &self.activator_id)
    }

    fn word_of(&self, host: &dyn IoHost, entity: Option<EntityRef>, id: &str) -> String {
        let of_the_player = entity.is_some_and(|e| {
            let is = |k: &str| {
                host.props(e)
                    .and_then(|p| p.get(k))
                    .is_some_and(Value::truthy)
            };
            match host.kind(e) {
                Some(EntityKind::Brush) => is("is_trigger"),
                _ => Self::entity_type(host, e) == "playerstart",
            }
        });
        match (of_the_player, self.player) {
            (false, _) => id.to_string(),
            (true, 0) => crate::PLAYER_TOKEN.to_string(),
            (true, n) => format!("{}{n}", crate::PLAYER_TOKEN),
        }
    }
    pub fn current_activator_id(&self) -> &str {
        &self.activator_id
    }
    pub fn chain_depth(&self) -> usize {
        self.chain_depth
    }
    pub fn chain_aborted(&self) -> bool {
        self.chain_aborted
    }

    // -- interrupted chains ----------------------------------------------------

    /// Called by a host's input handler that cannot do its work here (it
    /// needs what the host has not borrowed: an explosion needs the physics
    /// world and the monsters). Python does such work inside the handler, so
    /// everything after it -- the rest of the output's connections, of the
    /// connections above it, the outputs fired after it -- comes later.
    /// Until the host has [`resume`](IoManager::resume)d, every delivery and
    /// output is therefore kept instead of made. Returns the chain's context,
    /// to do the work in ([`swap_context`](IoManager::swap_context)): the
    /// activator of the outputs it fires, and the depth of a loop through it.
    pub fn interrupt(&mut self) -> ChainContext {
        self.interrupted = true;
        self.context()
    }

    fn context(&self) -> ChainContext {
        ChainContext {
            source_entity: self.source_entity,
            source_id: self.source_id.clone(),
            activator_entity: self.activator_entity,
            activator_id: self.activator_id.clone(),
            depth: self.chain_depth,
            trail: self.chain_trail.clone(),
            player: self.player,
        }
    }

    /// Make `context` the chain in progress; returns the one before.
    pub fn swap_context(&mut self, context: ChainContext) -> ChainContext {
        let before = ChainContext {
            source_entity: std::mem::replace(&mut self.source_entity, context.source_entity),
            source_id: std::mem::replace(&mut self.source_id, context.source_id),
            activator_entity: std::mem::replace(
                &mut self.activator_entity,
                context.activator_entity,
            ),
            activator_id: std::mem::replace(&mut self.activator_id, context.activator_id),
            depth: std::mem::replace(&mut self.chain_depth, context.depth),
            trail: std::mem::replace(&mut self.chain_trail, context.trail),
            player: std::mem::replace(&mut self.player, context.player),
        };
        before
    }

    /// The interrupted chain is over, with all that was kept of it: one
    /// stopped as a loop holds up nothing further.
    pub fn end_chain(&mut self) {
        if self.chain_depth == 0 {
            self.chain_aborted = false;
        }
    }

    /// The interruption is dealt with: deliveries are made again. Returns
    /// what was kept, to be [`replay`](IoManager::replay)ed in order once
    /// the interrupting work is done.
    #[must_use]
    pub fn resume(&mut self) -> Vec<Deferred> {
        self.interrupted = false;
        std::mem::take(&mut self.deferred)
    }

    /// Carry on with one kept piece of an interrupted chain. It may
    /// interrupt again.
    pub fn replay(&mut self, host: &mut dyn IoHost, rest: Deferred) {
        let acting = host.acting_player();
        host.act_as_player(rest.context.player);
        let before = self.swap_context(rest.context);
        // Back at the top: whatever loop was stopped has unwound.
        self.end_chain();
        match rest.work {
            Work::Output {
                source,
                output,
                value,
                activator,
            } => self.fire_output(host, source, &output, value.as_deref(), activator),
            Work::Connections(firing) => self.fire_connections(host, firing),
            Work::Input {
                target_name,
                input,
                parameter,
                source_name,
                target_id,
                source_entity,
                source_id,
                activator_id,
            } => self.execute_input(
                host,
                &target_name,
                &input,
                &parameter,
                &source_name,
                &target_id,
                source_entity,
                &source_id,
                &activator_id,
            ),
            Work::Deliver {
                target,
                target_name,
                input,
                parameter,
                source_entity,
                source_id,
                activator_id,
            } => self.deliver_input(
                host,
                target,
                &target_name,
                &input,
                &parameter,
                source_entity,
                &source_id,
                &activator_id,
            ),
        }
        self.swap_context(before);
        host.act_as_player(acting);
    }

    fn defer(&mut self, work: Work) {
        let context = self.context();
        self.deferred.push(Deferred { context, work });
    }

    // -- handlers --------------------------------------------------------------

    /// `register_input_handler(entity_type, input_name, handler)`.
    pub fn register_input_handler(
        &mut self,
        entity_type: &str,
        input_name: &str,
        handler: Handler,
    ) {
        let key = (
            io_type(entity_type).to_lowercase(),
            input_name.to_lowercase(),
        );
        self.handlers.insert(key, handler);
    }
    /// Register a closure handler.
    pub fn register_custom<F>(&mut self, entity_type: &str, input_name: &str, f: F)
    where
        F: Fn(&mut IoManager, &mut dyn IoHost, EntityRef, &str) -> Result<(), String>
            + Send
            + Sync
            + 'static,
    {
        self.register_input_handler(entity_type, input_name, Handler::Custom(Arc::new(f)));
    }
    pub fn handler(&self, entity_type: &str, input_name: &str) -> Option<&Handler> {
        self.handlers
            .get(&(entity_type.to_lowercase(), input_name.to_lowercase()))
    }
    /// Every registered `(type, input)` key (lowercased).
    pub fn handler_keys(&self) -> impl Iterator<Item = (&str, &str)> {
        self.handlers.keys().map(|(a, b)| (a.as_str(), b.as_str()))
    }
    pub fn handler_count(&self) -> usize {
        self.handlers.len()
    }
    /// `audit_io_coverage(self)`.
    pub fn audit_io_coverage(&self) -> crate::registry::IoAudit {
        self.registry.audit_io_coverage(self.handler_keys())
    }

    /// `reset()`: a new play session.
    pub fn reset(&mut self) {
        self.pending = Pending::default();
        self.foreign_outputs.clear();
        self.gate_inputs.clear();
        self.interrupted = false;
        self.deferred.clear();
        self.current_time = 0.0;
        self.source_entity = None;
        self.source_id.clear();
        self.activator_entity = None;
        self.activator_id.clear();
        self.chain_depth = 0;
        self.chain_aborted = false;
        self.deliveries = 0;
        self.told_of_limit = false;
        self.chain_trail.clear();
        self.player = 0;
    }

    fn io_log(&self, host: &mut dyn IoHost, message: &str) {
        if self.debug_enabled {
            host.log("IO", message);
        }
    }

    /// [`IoManager::explain`]'s words after a wire's: ` = value`, ` by who`.
    fn explained(
        &self,
        host: &dyn IoHost,
        value: &str,
        source_id: &str,
        activator_id: &str,
    ) -> String {
        if !self.explain {
            return String::new();
        }
        let mut s = String::new();
        if !value.is_empty() {
            s.push_str(" = ");
            s.push_str(value);
        }
        if !activator_id.is_empty() && activator_id != source_id {
            if let Some(name) = host
                .find_by_id(activator_id)
                .map(|e| Self::entity_name(host, e))
                .filter(|n| !n.is_empty())
            {
                s.push_str(" by ");
                s.push_str(&name);
            }
        }
        s
    }

    /// `_get_entity_name(entity)`.
    pub fn entity_name(host: &dyn IoHost, e: EntityRef) -> String {
        match host.kind(e) {
            Some(_) => text_of(host.props(e).and_then(|p| p.get("name"))),
            None => String::new(),
        }
    }
    /// `_get_entity_id(entity)`.
    pub fn entity_id(host: &dyn IoHost, e: EntityRef) -> String {
        match host.props(e).and_then(|p| p.get("id")) {
            Some(v) if v.truthy() => py_str(v),
            _ => String::new(),
        }
    }
    /// `_get_entity_type(entity)`.
    pub fn entity_type(host: &dyn IoHost, e: EntityRef) -> String {
        manager_entity_type(host.kind(e), host.props(e), host.solid_tool_kind(e))
    }

    fn abort_chain(&mut self, host: &mut dyn IoHost, target_name: &str, input_name: &str) {
        self.chain_aborted = true;
        let start = self.chain_trail.len().saturating_sub(16);
        let mut seen: Vec<String> = Vec::new();
        let last = format!("{}.{}", target_name, input_name);
        for hop in self.chain_trail[start..]
            .iter()
            .chain(std::iter::once(&last))
        {
            if !seen.contains(hop) {
                seen.push(hop.clone());
            }
        }
        host.log(
            "Error",
            &format!(
                "I/O: zero-delay loop — a chain of connections nested more than {} deliveries deep and was stopped. Involved: {}. Give one connection in the loop a delay, or break the cycle.",
                MAX_CHAIN_DEPTH,
                seen.join(" -> ")
            ),
        );
    }

    fn over_limit(&mut self, host: &mut dyn IoHost, what: &str) {
        if !std::mem::replace(&mut self.told_of_limit, true) {
            host.log(
                "Error",
                &format!("I/O: {what}: is there a loop, or a chain that branches at every step?"),
            );
        }
    }

    /// Queue an output fired from another thread; it is delivered, in
    /// order, at the start of the next [`IoManager::update`].
    pub fn queue_foreign_output(&mut self, out: ForeignOutput) {
        self.foreign_outputs.push_back(out);
    }

    /// `fire_output(source, output_name, value, activator_entity)`.
    pub fn fire_output(
        &mut self,
        host: &mut dyn IoHost,
        source: EntityRef,
        output_name: &str,
        value: Option<&str>,
        activator: Option<EntityRef>,
    ) {
        self.player = host.acting_player();
        if self.interrupted {
            self.defer(Work::Output {
                source,
                output: output_name.to_string(),
                value: value.map(str::to_string),
                activator,
            });
            return;
        }
        host.on_output(source, output_name, value);
        if !io_enabled(host.props(source)) {
            if self.explain {
                let name = Self::entity_name(host, source);
                self.io_log(
                    host,
                    &format!("{name}.{output_name}: nothing sent, its I/O is switched off"),
                );
            }
            return;
        }
        let source_name = Self::entity_name(host, source);
        let source_id = Self::entity_id(host, source);
        let explicit_activator_id = activator
            .map(|a| Self::entity_id(host, a))
            .unwrap_or_default();
        let activator_id = if !explicit_activator_id.is_empty() {
            explicit_activator_id
        } else if !self.activator_id.is_empty() {
            self.activator_id.clone()
        } else {
            source_id.clone()
        };
        let lower = output_name.to_lowercase();
        if host.hears(&source_id, &lower) {
            let by = match activator {
                Some(a) if !Self::entity_id(host, a).is_empty() => Some(a),
                _ if !self.activator_id.is_empty() => self.activator_entity,
                _ => Some(source),
            };
            let by = self.word_of(host, by, &activator_id);
            host.heard(&source_id, output_name, value, by);
        }

        if self.debug_enabled {
            let source_type = Self::entity_type(host, source);
            if self.registry.is_registered_type(&source_type)
                && !self
                    .registry
                    .declared_outputs(&source_type)
                    .contains(&lower)
                && !host
                    .entity_extra_outputs(source)
                    .iter()
                    .any(|o| o.to_lowercase() == lower)
            {
                host.log(
                    "Error",
                    &format!(
                        "I/O: {} fired '{}', which {} entities do not declare — no designer can wire it",
                        if source_name.is_empty() { "<unnamed>" } else { &source_name },
                        output_name,
                        source_type
                    ),
                );
            }
        }

        self.fire_connections(
            host,
            Firing {
                source,
                output: output_name.to_string(),
                lower,
                value: value.map(str::to_string),
                source_name,
                source_id,
                activator_id,
                i: 0,
                matching: 0,
            },
        );
    }

    /// The loop of `fire_output` over the source's connections, from
    /// `firing.i` on.
    fn fire_connections(&mut self, host: &mut dyn IoHost, firing: Firing) {
        let Firing {
            source,
            output,
            lower,
            value,
            source_name,
            source_id,
            activator_id,
            mut i,
            mut matching,
        } = firing;
        let (output_name, value) = (output.as_str(), value.as_deref());
        // By index against the live list, as Python's list iterator does.
        while let Some(conn) = host.connections(source).get(i).cloned() {
            i += 1;
            if conn.output_name.to_lowercase() != lower {
                continue;
            }
            if self.chain_aborted {
                return;
            }
            if self.interrupted {
                self.defer(Work::Connections(Firing {
                    source,
                    output: output_name.to_string(),
                    lower,
                    value: value.map(str::to_string),
                    source_name,
                    source_id,
                    activator_id,
                    i: i - 1,
                    matching,
                }));
                return;
            }
            matching += 1;
            if conn.fire_once && conn.fired {
                self.io_log(
                    host,
                    &format!(
                        "{}.{} -> {}.{} SKIPPED (fire_once)",
                        source_name, output_name, conn.target_name, conn.input_name
                    ),
                );
                continue;
            }
            if let Some(list) = host.connections_mut(source) {
                if let Some(live) = list.get_mut(i - 1) {
                    live.fired = true;
                }
            }
            let mut effective = conn.parameter.clone();
            // (What a spawner made, and who did a blow, are told only to a wire
            // that asks for it by `{value}`: a blank one runs its target's own
            // command, as ever.)
            let told = value.filter(|_| !TOLD_IF_ASKED.contains(&lower.as_str()));
            if let (true, Some(v)) = (effective.is_empty(), told) {
                effective = v.to_string();
            } else if effective.contains(VALUE_TOKEN) {
                // (Room is made for the value a bounded number of times.)
                let v = value.unwrap_or("");
                let times = MAX_VALUE
                    .checked_div(v.len())
                    .unwrap_or(usize::MAX)
                    .saturating_add(1);
                effective = effective.replacen(VALUE_TOKEN, v, times);
            }
            if effective.len() > MAX_VALUE {
                cut(&mut effective, MAX_VALUE);
                self.over_limit(host, &format!("the value {source_name}.{output_name} sends is longer than {MAX_VALUE} bytes and was cut short"));
            }
            let delay_str = if conn.delay > 0.0 {
                format!(" (delay {}s)", fio_json::py_float_repr(conn.delay))
            } else {
                String::new()
            };
            let more = self.explained(host, &effective, &source_id, &activator_id);
            self.io_log(
                host,
                &format!(
                    "{}.{} -> {}.{}{}{}",
                    source_name, output_name, conn.target_name, conn.input_name, delay_str, more
                ),
            );
            // A delay the clock cannot tell from none is none: due at once, a
            // loop of such wires would keep `update` going for ever. As a
            // zero delay it meets the loop guard (Rust only).
            let fire_time = self.current_time + conn.delay;
            if fire_time > self.current_time && self.pending.len() >= MAX_PENDING {
                self.over_limit(
                    host,
                    &format!(
                        "{MAX_PENDING} delayed inputs are waiting already; {} was not sent {}",
                        conn.target_name, conn.input_name
                    ),
                );
            } else if fire_time > self.current_time {
                self.pending.push(PendingEvent {
                    fire_time,
                    target_name: conn.target_name.clone(),
                    input_name: conn.input_name.clone(),
                    parameter: effective,
                    source_name: source_name.clone(),
                    target_id: conn.target_id.clone(),
                    source_id: source_id.clone(),
                    activator_id: activator_id.clone(),
                    player: host.acting_player(),
                });
            } else {
                self.execute_input(
                    host,
                    &conn.target_name,
                    &conn.input_name,
                    &effective,
                    &source_name,
                    &conn.target_id,
                    Some(source),
                    &source_id,
                    &activator_id,
                );
            }
        }
        if matching == 0 {
            self.io_log(
                host,
                &format!("{}.{} (no connections)", source_name, output_name),
            );
        }
    }

    /// `update(delta)`: deliver foreign outputs, advance the clock, deliver
    /// every due event in queue order.
    pub fn update(&mut self, host: &mut dyn IoHost, delta: f64) {
        self.deliveries = 0;
        self.told_of_limit = false;
        while let Some(f) = self.foreign_outputs.pop_front() {
            self.fire_output(
                host,
                f.source,
                &f.output_name,
                f.value.as_deref(),
                f.activator,
            );
        }
        self.current_time += delta;

        let mut due = std::mem::take(&mut self.due);
        if self.pending.due.take(self.current_time, &mut due) {
            self.updating = true;
            self.looked += due.len() as u64;
            fio_prof::tally::rows(due.len());
            for n in &due {
                // (They stay in the list until the last is delivered, as
                // Python's do.)
                let list = self.detached.as_ref().unwrap_or(&self.pending);
                if let Some(event) = list.events.get(n).cloned() {
                    self.deliver_delayed(host, event);
                }
            }
            self.updating = false;
            if let Some(list) = self.detached.take() {
                self.pending = list;
            }
            for n in &due {
                self.pending.events.remove(n);
            }
        }
        self.due = due;
    }

    fn deliver_delayed(&mut self, host: &mut dyn IoHost, event: PendingEvent) {
        let more = self.explained(
            host,
            &event.parameter,
            &event.source_id,
            &event.activator_id,
        );
        self.io_log(
            host,
            &format!(
                "[Delayed] {}.{} (from {}){}",
                event.target_name, event.input_name, event.source_name, more
            ),
        );
        host.act_as_player(event.player);
        self.execute_input(
            host,
            &event.target_name,
            &event.input_name,
            &event.parameter,
            &event.source_name,
            &event.target_id,
            None,
            &event.source_id,
            &event.activator_id,
        );
        host.act_as_player(0);
    }

    /// `_execute_input(...)`: resolve the target now (id, group id, name,
    /// group name) and deliver.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_input(
        &mut self,
        host: &mut dyn IoHost,
        target_name: &str,
        input_name: &str,
        parameter: &str,
        source_name: &str,
        target_id: &str,
        source_entity: Option<EntityRef>,
        source_id: &str,
        activator_id: &str,
    ) {
        self.player = host.acting_player();
        if self.interrupted {
            self.defer(Work::Input {
                target_name: target_name.to_string(),
                input: input_name.to_string(),
                parameter: parameter.to_string(),
                source_name: source_name.to_string(),
                target_id: target_id.to_string(),
                source_entity,
                source_id: source_id.to_string(),
                activator_id: activator_id.to_string(),
            });
            return;
        }
        if !host.has_entity_finder() {
            host.log("Error", "I/O: No entity finder set!");
            return;
        }
        let mut target = None;
        if !target_id.is_empty() {
            target = host.find_by_id(target_id);
        }
        if target.is_none() && !target_id.is_empty() {
            if let Some(members) = host.find_group("", target_id) {
                self.deliver_to_group(
                    host,
                    &members,
                    input_name,
                    parameter,
                    source_entity,
                    source_id,
                    activator_id,
                );
                return;
            }
        }
        if target.is_none() {
            target = host.find_by_name(target_name);
        }
        if target.is_none() && !target_name.is_empty() {
            if let Some(members) = host.find_group(target_name, "") {
                self.deliver_to_group(
                    host,
                    &members,
                    input_name,
                    parameter,
                    source_entity,
                    source_id,
                    activator_id,
                );
                return;
            }
        }
        let Some(target) = target else {
            if host.other_input(target_name, target_id, input_name) {
                return;
            }
            host.log(
                "Error",
                &format!(
                    "I/O: Target '{}' (id={}) not found!",
                    target_name, target_id
                ),
            );
            return;
        };
        self.deliver_input(
            host,
            target,
            target_name,
            input_name,
            parameter,
            source_entity,
            source_id,
            activator_id,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn deliver_to_group(
        &mut self,
        host: &mut dyn IoHost,
        members: &[EntityRef],
        input_name: &str,
        parameter: &str,
        source_entity: Option<EntityRef>,
        source_id: &str,
        activator_id: &str,
    ) {
        for &m in members {
            self.deliver_input(
                host,
                m,
                "",
                input_name,
                parameter,
                source_entity,
                source_id,
                activator_id,
            );
        }
    }

    /// `_deliver_input(...)`: run one input on a resolved entity.
    #[allow(clippy::too_many_arguments)]
    pub fn deliver_input(
        &mut self,
        host: &mut dyn IoHost,
        target: EntityRef,
        target_name: &str,
        input_name: &str,
        parameter: &str,
        source_entity: Option<EntityRef>,
        source_id: &str,
        activator_id: &str,
    ) {
        self.player = host.acting_player();
        if self.interrupted {
            self.defer(Work::Deliver {
                target,
                target_name: target_name.to_string(),
                input: input_name.to_string(),
                parameter: parameter.to_string(),
                source_entity,
                source_id: source_id.to_string(),
                activator_id: activator_id.to_string(),
            });
            return;
        }
        if !io_enabled(host.props(target)) {
            if self.explain {
                let name = Self::entity_name(host, target);
                self.io_log(
                    host,
                    &format!("{name}.{input_name}: ignored, its I/O is switched off"),
                );
            }
            return;
        }
        if self.chain_aborted {
            if self.chain_depth > 0 {
                return;
            }
            self.chain_aborted = false;
        }
        let shown_name = if target_name.is_empty() {
            Self::entity_name(host, target)
        } else {
            target_name.to_string()
        };
        if self.chain_depth >= MAX_CHAIN_DEPTH {
            self.abort_chain(host, &shown_name, input_name);
            return;
        }
        if self.deliveries >= MAX_DELIVERIES {
            // The whole chain unwinds, as a loop's does.
            self.chain_aborted = self.chain_depth > 0;
            self.over_limit(host, &format!("more than {MAX_DELIVERIES} inputs were sent in one tick, and the rest of them were not (the last: {shown_name}.{input_name})"));
            return;
        }
        self.deliveries += 1;
        let entity_type = Self::entity_type(host, target);
        let input_lower = input_name.to_lowercase();
        if SOLID_TOOL_TYPES.contains(&entity_type.as_str())
            && !SOLID_TOOL_INPUTS.contains(&input_lower.as_str())
        {
            host.log(
                "IO",
                &format!(
                    "A {} brush accepts only Hide and Show, not {}: ignored",
                    entity_type, input_name
                ),
            );
            return;
        }
        let handler = self
            .handlers
            .get(&(entity_type.to_lowercase(), input_lower.clone()))
            .cloned();

        let source_entity = match source_entity {
            None if !source_id.is_empty() => host.find_by_id(source_id),
            other => other,
        };
        let previous = (
            self.source_entity,
            std::mem::take(&mut self.source_id),
            self.activator_entity,
            std::mem::take(&mut self.activator_id),
        );
        self.source_entity = source_entity;
        self.source_id = if !source_id.is_empty() {
            source_id.to_string()
        } else {
            source_entity
                .map(|s| Self::entity_id(host, s))
                .unwrap_or_default()
        };
        self.activator_id = if !activator_id.is_empty() {
            activator_id.to_string()
        } else {
            self.source_id.clone()
        };
        self.activator_entity = source_entity;
        if !self.activator_id.is_empty() && self.activator_id != self.source_id {
            self.activator_entity = host.find_by_id(&self.activator_id);
        }

        let was_hidden = if host.kind(target) == Some(EntityKind::Brush) {
            Some(authored_flag(host.props(target), "hidden", false))
        } else {
            None
        };
        if was_hidden.is_some() {
            host.settle_parked(target);
        }
        self.chain_depth += 1;
        self.chain_trail
            .push(format!("{}.{}", shown_name, input_name));

        match handler {
            Some(h) => {
                let result = match h {
                    Handler::Native(f) => f(self, host, target, parameter),
                    Handler::Custom(f) => f(self, host, target, parameter),
                    Handler::Host => {
                        let call = HostInput {
                            target,
                            entity_type: &entity_type,
                            input: &input_lower,
                            parameter,
                        };
                        host.handle_input(self, &call)
                    }
                };
                if let Err(e) = result {
                    host.log(
                        "Error",
                        &format!("{}.{} handler failed: {}", entity_type, input_name, e),
                    );
                }
            }
            // A group's members ignore what they do not know: not told.
            None => {
                if !self.try_generic_input(host, target, input_name, parameter)
                    && self.explain
                    && !target_name.is_empty()
                {
                    self.io_log(host, &format!("{shown_name}.{input_name}: nothing done, a {entity_type} has no such input"));
                }
            }
        }

        host.touch(target);
        if let Some(wh) = was_hidden {
            if authored_flag(host.props(target), "hidden", false) != wh {
                host.mark_collision_dirty();
            }
        }
        self.source_entity = previous.0;
        self.source_id = previous.1;
        self.activator_entity = previous.2;
        self.activator_id = previous.3;
        self.chain_trail.pop();
        self.chain_depth -= 1;
        if self.chain_depth == 0 {
            self.chain_aborted = false;
        }
    }

    /// `_try_generic_input(entity, input_name, parameter)`.
    /// `false`: no entity has an input of this name.
    pub fn try_generic_input(
        &mut self,
        host: &mut dyn IoHost,
        e: EntityRef,
        input_name: &str,
        parameter: &str,
    ) -> bool {
        let lower = input_name.to_lowercase();
        match host.entity_input(self, e, &lower, parameter) {
            Ok(true) => return true,
            Ok(false) => {}
            Err(err) => {
                host.log("Error", &format!("{} handler failed: {}", input_name, err));
                return true;
            }
        }
        match lower.as_str() {
            "enable" => {
                set_authored_flag(host, e, "disabled", false);
            }
            "disable" => {
                set_authored_flag(host, e, "disabled", true);
            }
            "kill" => {
                set_authored_flag(host, e, "hidden", true);
                set_authored_flag(host, e, "disabled", true);
            }
            "hide" => {
                set_authored_flag(host, e, "hidden", true);
            }
            "show" => {
                let was_hidden = authored_flag(host.props(e), "hidden", false);
                set_authored_flag(host, e, "hidden", false);
                if was_hidden {
                    host.wake_physics_body(e);
                }
            }
            "togglevisibility" => {
                let was_hidden = authored_flag(host.props(e), "hidden", false);
                set_authored_flag(host, e, "hidden", !was_hidden);
                if was_hidden {
                    host.wake_physics_body(e);
                }
            }
            "settint" => {
                if let Some(tint) = parse_tint(parameter) {
                    if let Some(p) = host.props_mut(e) {
                        p.insert("tint", tint);
                    }
                }
            }
            "cleartint" => {
                if let Some(p) = host.props_mut(e) {
                    p.remove("tint");
                }
            }
            _ => return false,
        }
        true
    }

    /// `query_keyvalue(store_name, key)`: the entity's value when a store
    /// entity of that name is in the scene, else the registry's; `None`
    /// where the Python returns its default.
    pub fn query_keyvalue(
        &self,
        host: &mut dyn IoHost,
        store_name: &str,
        key: &str,
    ) -> Option<StateValue> {
        if let Some(e) = host.find_by_name(store_name) {
            if let Some(s) = host.logic_state(e) {
                return s.get_value(key).cloned();
            }
        }
        host.store_registry()
            .and_then(|r| r.get(store_name))
            .and_then(|d| d.get(key).cloned())
    }

    /// `set_keyvalue(store_name, key, value)`.
    pub fn set_keyvalue(
        &self,
        host: &mut dyn IoHost,
        store_name: &str,
        key: &str,
        value: &StateValue,
    ) -> bool {
        if let Some(e) = host.find_by_name(store_name) {
            if let Some(mut s) = host.logic_state(e) {
                return s.apply_value(key, value, None).ok;
            }
        }
        false
    }
}

/// `int(part)` clamped to 0..=255 (a huge integer clamps too).
fn clamp_channel(part: &str) -> Option<i64> {
    Some(match py_int_parse(part)? {
        PyInt::Small(v) => v.clamp(0, 255) as i64,
        PyInt::Huge(neg) => {
            if neg {
                0
            } else {
                255
            }
        }
    })
}

/// `IOManager._apply_tint`: `'R G B'` (0-255, clamped) as a tint list.
pub fn parse_tint(parameter: &str) -> Option<Value> {
    let parts: Vec<&str> = parameter
        .split(crate::pystr::py_isspace)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() < 3 {
        return None;
    }
    let r = clamp_channel(parts[0])?;
    let g = clamp_channel(parts[1])?;
    let b = clamp_channel(parts[2])?;
    Some(Value::Array(vec![
        Value::Int(r),
        Value::Int(g),
        Value::Int(b),
    ]))
}

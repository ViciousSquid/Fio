//! The live session as the Entity I/O system and the triggers see it:
//! [`Host`] implements `fio_logic::IoHost` and `fio_logic::TriggerHost`
//! over the authoritative `World`, the session's entity index, the write
//! log, the player and the gameplay state.
//!
//! Python reference: the `logic` object the handlers of
//! `editor/io_handlers.py` receive (`door_open` ... `door_toggle`,
//! `mover_open` ... `mover_stop_path`, `trigger_teleport`,
//! `trigger_touch_test`, `levelchanger_changelevel`), `editor/io_system.py`'s
//! finders, and the world-facing half of `engine/logic_triggers.py`
//! (`_use_centre`, `brush_aabb_bounds`, `_going_its_way`, the teleport
//! action, the activator lists).
//!
//! Every runtime write to an authored record goes through
//! [`Host::props_mut`], which opens a write-log transaction; `touch`
//! commits it (columns, journal), so Stop restores the authored world and
//! the collision grid and mover table hear of the change through the brush
//! journal.
//!
//! Speakers' inputs queue sound requests (`io_sounds`); those of portals,
//! gravity volumes, spawners, lights' paths, Effects, Props, Shakes and
//! decals are in `io_world_inputs`. What an input asks of a system the
//! host does not hold (explosions, the Effects' clock, collecting) is queued
//! and run by the session as soon as the phase that delivered it ends.
//! Every input a class registers is handled: one that is not would be
//! counted in [`GameState::unported_inputs`]
//! (`fio-diff/tests/io_table.rs` goes through them all).

use fio_math::det;
use std::path::Path;

use fio_geometry::placement::{
    authored_box, collision_shape_at, is_dynamic, world_bounds, world_box,
};
use fio_geometry::py::{py_float, py_str};
use fio_geometry::GeoCache;

use fio_ai::blow::{Blow, By};

use crate::cutscene::{self, CutsceneIo, CutsceneRuntime};
use fio_json::{Map, Value};
use fio_logic::index::{SceneEntity, TargetIndex};
use fio_logic::manager::{HostInput, IoHost, IoManager};
use fio_logic::store::LogicStateMut;
use fio_logic::triggers::{ActorCategory, Contact, PlayerView, Reach, TriggerHost, TriggerKey};
use fio_logic::{EntityKind, EntityRef, OutputConnection, StoreRegistry};
use fio_math::DVec3;
use fio_physics::MoverRuntime;
use fio_world::fasthash::FastSet;
use fio_world::journal::{Cursor, Drained};
use fio_world::{Handle, Kind, ObjectRef, World};

use crate::index::EntityIndex;
use crate::movers::{
    self, MoverCtx, MoverTable, PathNodeView, CLOSED, CLOSING, OPEN, OPENING, STOPPED,
};
use crate::players::Players;
use crate::writes::WriteLog;

/// A level change the session asked for (`LevelChanger.change_level` /
/// `logic.request_level_change`): the embedding application carries it out.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelChange {
    /// `maps/...json`, or `None` for a generated level.
    pub target_map: Option<String>,
    pub destination_spawn: String,
    pub generate: bool,
    /// `generator_params`: the generator's settings for a generated level.
    pub generator_params: Option<Map>,
}

// What a map's logic (or a game's code) may pile up, so that Fio is never too
// busy or too full for the user to press Stop. (Rust only: Python has no end.)

/// Things made in one Play, counting those still there.
pub const MOST_MADE: usize = 20_000;
/// Why there is no other.
pub const NO_ROOM: &str = "this Play has made 20000 things already, and may not make more";
/// Console commands waiting for the frame that runs them.
pub const MOST_COMMANDS: usize = 4096;
/// Log lines waiting for the console, and the length of one.
const MOST_LOG_LINES: usize = 10_000;
const MOST_LOG_CHARS: usize = 4000;

impl GameState {
    /// Whether the session may have another thing made in it.
    pub fn room_for_another(&self) -> bool {
        self.session_things.len() < MOST_MADE
    }
}

/// Every wire by what it points at, as a LogicGate counts those to it.
#[derive(Debug)]
pub(crate) struct Wired {
    /// `io_revision()` and `World::brush_epoch` it was made at.
    key: (u64, u64),
    thing_epoch: u64,
    /// The things with wires, or that a wire names by UUID.
    things: FastSet<Handle>,
    index: TargetIndex,
}

/// Whether a wire names the object of these `props` by its UUID.
fn aimed_at(index: &TargetIndex, props: &Map) -> bool {
    let id = props.get("id").and_then(Value::as_str).unwrap_or("");
    !id.is_empty() && index.contains_key(id)
}

impl Wired {
    /// Whether none of the things that came or went since has to do with a
    /// wire (a blast's debris, a shot's light).
    fn still(&mut self, world: &World, index: &EntityIndex) -> bool {
        let Some(passed) = world.things_since(self.thing_epoch) else {
            return false;
        };
        let still = passed.iter().all(|&(h, came)| match world.things.row(h) {
            Some(r) if came => {
                let e = index.lookup(ObjectRef::Thing(h));
                let wires = e.map_or(&[][..], |e| index.connections(e));
                wires.is_empty() && !aimed_at(&self.index, &world.things.props[r])
            }
            _ => !self.things.contains(&h),
        });
        if still {
            self.thing_epoch = world.thing_epoch;
        }
        still
    }
}

/// Gameplay state owned by the session besides the player and the grid.
#[derive(Debug, Default)]
pub struct GameState {
    /// Movers and doors (`logic.mover_runtime`).
    pub movers: MoverTable,
    /// Brush groups: what each mover or door carries (`mover_runtime.groups`).
    pub groups: crate::groups::Groups,
    /// The LevelChangers the use key reaches (`logic.interaction_runtime`).
    pub changers: crate::interact::LevelChangers,
    /// How light it is anywhere: lamps, fires, the sun.
    pub how_light: crate::how_light::HowLight,
    /// `level_complete_ui`: while set, the players' input is frozen.
    pub level_complete_ui: Option<crate::interact::LevelCompleteUi>,
    /// The table's cursor on the brush journal.
    pub(crate) brush_cursor: Option<Cursor>,
    /// The things the stages keep rows for, and which were written.
    pub watch: crate::watch::Watch,
    /// The triggers' cursor on the same journal, and the brushes' epoch when
    /// it was last read.
    pub(crate) trigger_cursor: Option<Cursor>,
    pub(crate) trigger_epoch: u64,
    /// `collision_runtime._dirty`.
    pub collision_dirty: bool,
    /// The latest level change asked for, until the application takes it.
    pub level_change: Option<LevelChange>,
    /// `game_state.queue_console_command`.
    pub console_commands: Vec<String>,
    /// How many of them, the first, have yet to be run before the next tick:
    /// there were too many for one frame.
    pub commands_due: usize,
    /// How many of them, those next, were asked for by commands run after
    /// the tick of that number: they wait until the next is over.
    pub commands_held: (u64, usize),
    /// How many inputs no system took: always 0.
    pub unported_inputs: u64,
    /// Props told to `Drop` since the hands last looked.
    pub drop_requested: Vec<Handle>,
    /// Bodies to wake before the next physics step (`_wake_physics_body`,
    /// the `Wake` input).
    pub bodies_woken: Vec<Handle>,
    /// The props a LogicSwap has given another model, and the one each had:
    /// what they collide as follows (`PlaySession::swap_models`).
    pub(crate) swapped: Vec<(Handle, Option<Value>)>,
    /// The LogicSwaps that wait for nobody to look, each with which of its
    /// changes was seen last.
    pub(crate) swaps_waiting: Vec<(Handle, usize)>,
    /// The Lights on their way to another colour, as they are drawn.
    pub colour_fades: crate::colour_fades::ColourFades,
    /// The Rotate animations of the session's model Props
    /// (`prop_runtime.rotations`).
    pub rotations: crate::model_rotate::Rotations,
    /// The lights that travel along PathNodes (`logic.light_path_runtime`).
    pub light_paths: crate::light_paths::LightPaths,
    /// The lights and decals parented to movers (`logic.parenting_runtime`).
    pub parenting: crate::parenting::Parenting,
    /// The explosions' inputs delivered (Effect `Explode`, Prop `Explode`
    /// and `Damage`), run by the session's explosions as soon as the phase
    /// that delivered them ends (`crate::explosions::Explosions::run_requests`).
    pub explosion_requests: Vec<crate::explosions::Request>,
    /// `debug_log` lines, when a caller wants them (`Some`).
    pub log: Option<Vec<(String, String)>>,
    /// Every output fired (`io_manager.fire_output`), as `(source name,
    /// output, value)`, when a caller wants them (`Some`): a trace, as
    /// Python's tests wrap `fire_output` to see them.
    pub outputs: Option<Vec<(String, String, Option<String>)>>,
    /// The outputs the game's own code listens to, and those it has yet to
    /// be told of; `None` while it listens to none (`crate::game_host`).
    pub(crate) heard: Option<Box<crate::game_host::Heard>>,
    /// The Player Start the session began at: as an activator it stands for
    /// whichever player acts.
    pub start: Option<Handle>,
    /// The achievements given that the application has yet to take.
    pub achievements: Vec<crate::goals::Achievement>,
    /// The game's code, while it is lent to be asked about hits.
    pub hits: crate::hits::Hits,
    /// An input wrote a thing since the physics world last looked
    /// (`_refresh_flags`: a hidden or disabled body sleeps).
    pub things_touched: bool,
    /// Things a trigger teleported, for the physics world
    /// (`physics_world.sync_entity_position(activator, wake=True)`).
    pub bodies_moved: Vec<Handle>,
    /// The monsters `hurt` triggers struck this tick, and how hard.
    pub monsters_struck: Vec<(Handle, i64)>,
    /// The reverse I/O index a LogicGate counts its expected inputs from
    /// `world_runtime.monster_spawn_health`: each monster's authored health
    /// at Play start, by UUID, for a `Respawn` without a parameter.
    pub monster_spawn_health: std::collections::HashMap<String, i64>,
    /// Things a LogicSpawner added this session (`session_things`): Stop
    /// takes them out of the world again.
    pub session_things: Vec<Handle>,
    /// The entity classes spawned things are built with, made on the
    /// first spawn.
    pub spawn_factory: Option<Box<crate::io_world_inputs::SpawnFactory>>,
    /// A portal's target changed (`SetTarget`): the portal runtime
    /// resolves its pairs again before its next update.
    pub portal_relink: bool,
    /// Gravity volumes' live state (`logic.gravity_runtime`).
    pub gravity: fio_physics::GravityVolumes,
    /// The map's sections, and which are on; `None`: it has none.
    pub sections: Option<crate::sections::Sections>,
    /// `game_state.sound_queue`: the sounds asked for, in order, until the
    /// application takes them (`PlaySession::take_sounds`).
    pub sounds: Vec<crate::sounds::SoundRequest>,
    /// The navigation's nodes and links, as wires reach them (`crate::nav`).
    pub nav: Option<Box<crate::nav::Wires>>,
    /// The doors' state codes at the end of the last door tick
    /// (`_door_codes`, for `_door_sounds`).
    pub(crate) door_codes: Option<Vec<u8>>,
    /// Scratch: the doors whose state was written since then.
    pub(crate) recoded: Vec<u32>,
    pub(crate) target_index: std::cell::RefCell<Option<Wired>>,
}

/// Everything the I/O handlers and triggers may touch, borrowed for one
/// phase of a tick.
pub struct Host<'a> {
    pub world: &'a mut World,
    pub index: &'a mut EntityIndex,
    pub writes: &'a mut WriteLog,
    pub players: &'a mut Players,
    pub state: &'a mut GameState,
    pub solver: &'a GeoCache,
    /// The cinematic camera: LogicCamera inputs go to it.
    pub cutscene: &'a mut CutsceneRuntime,
    /// The project folder (`cutscenes/`).
    pub root: &'a Path,
    /// What is solid (LogicState's live values ask it).
    pub grid: &'a fio_physics::SpatialGrid,
}

/// The session's own fields a [`Host`] borrows (everything but the
/// gameplay state, which `Gameplay` adds).
pub struct Parts<'a> {
    pub world: &'a mut World,
    pub index: &'a mut EntityIndex,
    pub writes: &'a mut WriteLog,
    pub players: &'a mut Players,
    pub solver: &'a GeoCache,
    pub cutscene: &'a mut CutsceneRuntime,
    pub root: &'a Path,
    pub grid: &'a fio_physics::SpatialGrid,
}

impl Parts<'_> {
    /// The same parts for a shorter borrow (one call of several).
    pub fn reborrow(&mut self) -> Parts<'_> {
        Parts {
            world: &mut *self.world,
            index: &mut *self.index,
            writes: &mut *self.writes,
            players: &mut *self.players,
            solver: self.solver,
            cutscene: &mut *self.cutscene,
            root: self.root,
            grid: self.grid,
        }
    }
}

/// The cinematic's way into the I/O system (`logic.io_manager`): its
/// outputs (`OnFinished`, `OnReachNode`) and a cutscene file's `io` events
/// are dispatched by the session's manager, synchronously.
pub struct CutsceneBridge<'b> {
    pub io: &'b mut IoManager,
    pub players: &'b mut Players,
    pub state: &'b mut GameState,
    pub solver: &'b GeoCache,
    pub grid: &'b fio_physics::SpatialGrid,
}

impl CutsceneIo for CutsceneBridge<'_> {
    fn spawn_actor(
        &mut self,
        cx: &mut cutscene::Cx<'_>,
        type_name: &str,
        pos: [f64; 3],
        props: fio_json::Map,
    ) -> Option<Handle> {
        let id = props.get("id").map(py_str).unwrap_or_default();
        let factory = self
            .state
            .spawn_factory
            .get_or_insert_with(|| Box::new(crate::io_world_inputs::SpawnFactory::new(cx.root)));
        match factory.build(type_name, pos, props) {
            Ok(Some(rec)) => {
                let h = cx.world.add_thing_record(&rec);
                self.state.session_things.push(h);
                self.state.things_touched = true;
                Some(h)
            }
            Ok(None) => {
                self.log(
                    "IO",
                    &format!("LogicCamera: cannot spawn unknown cutscene actor type '{type_name}'"),
                );
                None
            }
            Err(e) => {
                self.log(
                    "IO",
                    &format!("LogicCamera: failed to spawn cutscene actor '{id}': {e}"),
                );
                None
            }
        }
    }
    fn remove_actors(&mut self, cx: &mut cutscene::Cx<'_>, actors: &[Handle]) {
        // What was written to them goes in before they go.
        cx.log.flush(cx.world);
        let things = &cx.world.things;
        // (One that streaming put away goes at Stop.)
        let here = |h: &Handle| things.row(*h).is_some_and(|r| !things.is_away(r));
        let gone: Vec<Handle> = actors.iter().copied().filter(here).collect();
        self.state.session_things.retain(|t| !gone.contains(t));
        self.state.things_touched = true;
        cx.index.remove_things(cx.world, cx.log, &gone);
    }
    fn log(&mut self, category: &str, message: &str) {
        if let Some(log) = self.state.log.as_mut() {
            log.push((category.to_string(), message.to_string()));
        }
    }
    fn fire_output(
        &mut self,
        cutscene: &mut CutsceneRuntime,
        cx: &mut cutscene::Cx<'_>,
        source: Handle,
        output: &str,
        parameter: Option<&Value>,
    ) {
        let mut host = Host {
            world: &mut *cx.world,
            index: &mut *cx.index,
            writes: &mut *cx.log,
            players: &mut *self.players,
            state: &mut *self.state,
            solver: self.solver,
            cutscene,
            root: cx.root,
            grid: self.grid,
        };
        let e = host.thing_ref(source);
        let value = parameter.map(py_str);
        self.io
            .fire_output(&mut host, e, output, value.as_deref(), None);
        host.flush();
    }
    fn fire_entity_output(
        &mut self,
        cutscene: &mut CutsceneRuntime,
        cx: &mut cutscene::Cx<'_>,
        source: EntityRef,
        output: &str,
        parameter: Option<&Value>,
    ) {
        let mut host = Host {
            world: &mut *cx.world,
            index: &mut *cx.index,
            writes: &mut *cx.log,
            players: &mut *self.players,
            state: &mut *self.state,
            solver: self.solver,
            cutscene,
            root: cx.root,
            grid: self.grid,
        };
        let value = parameter.map(py_str);
        self.io
            .fire_output(&mut host, source, output, value.as_deref(), None);
        host.flush();
    }
    fn execute_input(
        &mut self,
        cutscene: &mut CutsceneRuntime,
        cx: &mut cutscene::Cx<'_>,
        target_name: &str,
        input: &str,
        parameter: Option<&Value>,
        target_id: &str,
    ) {
        let mut host = Host {
            world: &mut *cx.world,
            index: &mut *cx.index,
            writes: &mut *cx.log,
            players: &mut *self.players,
            state: &mut *self.state,
            solver: self.solver,
            cutscene,
            root: cx.root,
            grid: self.grid,
        };
        let value = parameter.map(py_str).unwrap_or_default();
        self.io.execute_input(
            &mut host,
            target_name,
            input,
            &value,
            "Cutscene",
            target_id,
            None,
            "",
            "",
        );
        host.flush();
    }
}

fn truthy(m: &Map, k: &str) -> bool {
    m.get(k).is_some_and(Value::truthy)
}

impl<'a> Host<'a> {
    /// Leave the explosions something to do, before anything that comes
    /// after it in this chain (`IoManager::interrupt`).
    pub(crate) fn ask_explosions(
        &mut self,
        io: &mut fio_logic::manager::IoManager,
        what: crate::explosions::Asked,
    ) {
        let context = io.interrupt();
        self.state
            .explosion_requests
            .push(crate::explosions::Request { what, context });
    }

    pub fn new(parts: Parts<'a>, state: &'a mut GameState) -> Host<'a> {
        Host {
            world: parts.world,
            index: parts.index,
            writes: parts.writes,
            players: parts.players,
            state,
            solver: parts.solver,
            cutscene: parts.cutscene,
            root: parts.root,
            grid: parts.grid,
        }
    }
    pub fn brush_ref(&mut self, h: Handle) -> EntityRef {
        self.index.brush(h)
    }
    pub fn thing_ref(&mut self, h: Handle) -> EntityRef {
        self.index.thing(h)
    }
    fn brush_rec(&self, h: Handle) -> Option<&Map> {
        self.world.brushes.record(h)
    }

    /// `brush_placement.world_bounds(brush)` now.
    pub fn brush_world_bounds(&self, h: Handle) -> [f64; 6] {
        movers::brush_world_bounds(self.world, self.solver, &self.state.movers, h)
    }

    /// `MoverTable.position_of(brush)`: its row's position, or its authored
    /// centre.
    pub fn position_of(&self, h: Handle) -> [f64; 3] {
        if let Some(p) = self.state.movers.position_of(h) {
            return p;
        }
        match self.brush_rec(h) {
            Some(rec) => {
                let b = authored_box(rec, self.solver);
                [b[0], b[1], b[2]]
            }
            None => [0.0; 3],
        }
    }

    /// `table.sync()`: the rows of every brush the journal names re-read
    /// their brush.
    pub fn sync_movers(&mut self) {
        let Some(cursor) = self.state.brush_cursor else {
            return;
        };
        match self.world.drain_brushes(cursor) {
            Drained::Rows(rows) => {
                for (slot, _) in rows {
                    let Some(r) = self.world.brushes.slot_row(slot) else {
                        continue;
                    };
                    let h = self.world.brushes.handle(r);
                    self.state.movers.resync(self.world, self.solver, h);
                }
            }
            Drained::Overflow => {
                for r in 0..self.world.brushes.len() {
                    let h = self.world.brushes.handle(r);
                    self.state.movers.resync(self.world, self.solver, h);
                }
            }
        }
    }

    /// Whether the mover table's rows are their brushes as they are now.
    pub(crate) fn brushes_told(&self) -> bool {
        let caught_up = |c| self.world.brush_cursor_caught_up(c);
        !self.writes.has_pending() && self.state.brush_cursor.is_some_and(caught_up)
    }

    /// Commit every write still open (a phase of the tick is over).
    pub fn flush(&mut self) {
        if self.writes.has_pending() {
            self.writes.flush(self.world);
        }
    }

    pub(crate) fn path_node_view(&self, name: &str) -> Option<PathNodeView> {
        let h = self.index.find_path_node(self.world, name)?;
        let r = self.world.things.row(h)?;
        let p = &self.world.things.props[r];
        let speed = match p.get("speed") {
            None => 1.0,
            Some(v) => py_float(v).map(|s| f64::max(0.01, s)).unwrap_or(1.0),
        };
        let wait_time = match p.get("wait_time") {
            None => 0.0,
            Some(v) => py_float(v).map(|s| f64::max(0.0, s)).unwrap_or(0.0),
        };
        Some(PathNodeView {
            thing: h,
            pos: self.world.things.pos[r].to_array(),
            speed,
            wait_time,
        })
    }

    /// What [`Host::path_node_view`] answers stands while this does; `None`
    /// while a chain has written something the World is not told of yet.
    pub(crate) fn nodes_version(&mut self) -> Option<u64> {
        if self.writes.has_pending() {
            return None;
        }
        self.state.watch.sync(self.world);
        // (Both only ever move on.)
        Some(self.state.watch.nodes.wrapping_add(self.index.epoch))
    }

    pub(crate) fn path_next(&self, node: Handle) -> String {
        let props = self
            .world
            .things
            .row(node)
            .map(|r| &self.world.things.props[r]);
        match props.and_then(|p| p.get("next_node")) {
            Some(v) if v.truthy() => py_str(v).trim().to_string(),
            _ => String::new(),
        }
    }

    fn set_brush(&mut self, h: Handle, key: &str, v: Value) {
        self.writes.begin(self.world, ObjectRef::Brush(h), false);
        if let Some(rec) = self.world.brush_record_mut(h) {
            rec.insert(key, v);
        }
    }

    /// Put the player at a PathNode (`trigger_teleport`, the teleport
    /// action): `pos = glm.vec3(node.pos)`, velocity zeroed.
    fn teleport_player(&mut self, node: &str) -> bool {
        let Some(n) = self.path_node_view(node) else {
            return false;
        };
        self.players.body.pos.x = n.pos[0] as f32;
        self.players.body.pos.y = n.pos[1] as f32;
        self.players.body.pos.z = n.pos[2] as f32;
        self.players.body.velocity.x = 0.0;
        self.players.body.velocity.y = 0.0;
        self.players.body.velocity.z = 0.0;
        self.players.teleported = true;
        true
    }
}

impl<'a> IoHost for Host<'a> {
    fn find_by_name(&self, name: &str) -> Option<EntityRef> {
        self.index.find_by_name(name)
    }
    fn find_by_id(&self, id: &str) -> Option<EntityRef> {
        self.index.find_by_id(self.world, id)
    }
    fn find_group(&self, name: &str, group_id: &str) -> Option<Vec<EntityRef>> {
        self.index.find_group(self.world, name, group_id)
    }
    fn kind(&self, e: EntityRef) -> Option<EntityKind> {
        self.index.kind(self.world, e)
    }
    fn props(&self, e: EntityRef) -> Option<&Map> {
        self.index.props(self.world, e)
    }
    fn props_mut(&mut self, e: EntityRef) -> Option<&mut Map> {
        let o = self.index.object(e)?;
        self.writes.begin(self.world, o, false);
        match o {
            ObjectRef::Brush(h) => self.world.brush_record_mut(h),
            ObjectRef::Thing(h) => self.world.thing_props_mut(h),
        }
    }
    fn parked(&self, e: EntityRef) -> (bool, bool) {
        let (b, t) = (&self.world.brushes, &self.world.things);
        match self.index.object(e) {
            Some(ObjectRef::Brush(h)) => (b.row(h).is_some_and(|r| b.is_parked(r)), false),
            Some(ObjectRef::Thing(h)) => t.row(h).map_or((false, false), |r| t.parked(r)),
            None => (false, false),
        }
    }
    fn solid_tool_kind(&self, e: EntityRef) -> Option<&'static str> {
        let h = self.index.brush_handle(e)?;
        fio_geometry::kinds::solid_tool_kind(self.world.brushes.record(h)?)
    }
    fn connections(&self, e: EntityRef) -> &[OutputConnection] {
        self.index.connections(e)
    }
    fn connections_mut(&mut self, e: EntityRef) -> Option<&mut Vec<OutputConnection>> {
        self.index.connections_mut(e)
    }
    fn logic_state(&mut self, e: EntityRef) -> Option<LogicStateMut<'_>> {
        self.index.logic_state(self.world, e)
    }
    fn store_registry(&mut self) -> Option<&mut StoreRegistry> {
        Some(&mut self.index.registry)
    }
    fn touch(&mut self, e: EntityRef) {
        if let Some(o) = self.index.object(e) {
            if matches!(o, ObjectRef::Thing(_)) {
                self.state.things_touched = true;
            }
            self.writes.flush_one(self.world, o);
        }
    }
    fn written_timers(&mut self, out: &mut Vec<EntityRef>) -> bool {
        let watch = &mut self.state.watch;
        watch.timers(self.world, self.index, self.writes, out)
    }
    fn light_colour_was(&mut self, e: EntityRef, had: [f32; 3]) {
        if let Some(h) = self.index.thing_handle(e) {
            self.state.colour_fades.begin(h, had);
        }
    }
    fn wake_physics_body(&mut self, e: EntityRef) {
        if let Some(h) = self.index.thing_handle(e) {
            self.state.bodies_woken.push(h);
        }
    }
    fn mark_collision_dirty(&mut self) {
        self.state.collision_dirty = true;
    }
    fn on_output(&mut self, source: EntityRef, output_name: &str, value: Option<&str>) {
        if self.state.outputs.is_some() {
            let name = self
                .props(source)
                .and_then(|p| p.get("name"))
                .filter(|v| v.truthy())
                .map(py_str)
                .unwrap_or_default();
            if let Some(log) = self.state.outputs.as_mut() {
                log.push((name, output_name.to_string(), value.map(str::to_string)));
            }
        }
    }
    fn hears(&self, source_id: &str, output: &str) -> bool {
        self.state
            .heard
            .as_ref()
            .is_some_and(|h| h.wants(source_id, output))
    }
    fn heard(
        &mut self,
        source_id: &str,
        output_name: &str,
        value: Option<&str>,
        activator: String,
    ) {
        if let Some(h) = self.state.heard.as_mut() {
            h.push(source_id, output_name, value, activator);
        }
    }
    fn log(&mut self, category: &str, message: &str) {
        if let Some(log) = self.state.log.as_mut().filter(|l| l.len() < MOST_LOG_LINES) {
            log.push((
                category.to_string(),
                message.chars().take(MOST_LOG_CHARS).collect(),
            ));
            if log.len() == MOST_LOG_LINES {
                log.push((
                    "Warning".into(),
                    "the map's logic says more than can be shown".into(),
                ));
            }
        }
    }
    fn other_input(&mut self, name: &str, id: &str, input: &str) -> bool {
        let Some(known) = self
            .state
            .nav
            .as_mut()
            .and_then(|n| n.input(name, id, input))
        else {
            return false;
        };
        if !known {
            self.log("Error", &format!("I/O: a navigation node or link has Enable, Disable and Toggle, not {input}: ignored"));
        }
        true
    }
    fn queue_console_command(&mut self, command: &str) {
        if self.state.console_commands.len() < MOST_COMMANDS {
            self.state.console_commands.push(command.to_string());
        } else {
            self.log("Error", &format!("The map's logic asked for more than {MOST_COMMANDS} console commands at once; the rest were not run."));
        }
    }
    fn monster_spawn_health(&self, entity_id: &str) -> Option<i64> {
        self.state.monster_spawn_health.get(entity_id).copied()
    }
    fn monster_item(&mut self, e: EntityRef, name: &str, change: i64) -> Option<i64> {
        use fio_ai::{inventory, supplies};
        let h = self.index.thing_handle(e)?;
        let p = &self.world.things.props[self.world.things.row(h)?];
        if !inventory::on(p) {
            return None;
        }
        let has = inventory::count(p, name);
        if change == 0 {
            return Some(has);
        }
        let mut now = has.saturating_add(change).max(0);
        if change > 0 && name == supplies::AMMO && supplies::limited(p) {
            now = now.min(self.writes.began_with(self.world, h).1.max(has));
        }
        if change > 0 && name == supplies::ROCKETS && supplies::limited(p) {
            now = now.min(supplies::MOST_ROCKETS.max(has));
        }
        let (key, value) = inventory::with(p, name, now);
        self.props_mut(e)?.insert(key, value);
        Some(now)
    }
    fn monster_began_carrying(&self, e: EntityRef) -> Option<Value> {
        self.writes
            .authored_value(self.world, self.index.object(e)?, "inventory")
            .cloned()
    }
    fn monster_began_with(&self, e: EntityRef) -> Option<(i64, i64)> {
        match self.index.object(e)? {
            ObjectRef::Thing(h) => Some(self.writes.began_with(self.world, h)),
            ObjectRef::Brush(_) => None,
        }
    }
    fn count_incoming_connections(
        &self,
        target_name: &str,
        target_id: &str,
        input_name: &str,
    ) -> usize {
        // A LogicGate's expected inputs: the reverse index is built when
        // first asked and kept until a connection or the scene changes.
        let key = (
            fio_logic::connection::io_revision(),
            self.world.brush_epoch(),
        );
        if let Some(wired) = self.state.target_index.borrow_mut().as_mut() {
            if wired.key == key && wired.still(self.world, self.index) {
                let idx = &wired.index;
                return idx.count_incoming_connections(target_name, target_id, input_name);
            }
        }
        let brushes: Vec<SceneEntity<'_>> = self
            .index
            .brush_list(self.world)
            .into_iter()
            .map(|(e, props)| SceneEntity {
                entity: e,
                kind: EntityKind::Brush,
                props,
                connections: self.index.connections(e),
                solid_tool: fio_geometry::kinds::solid_tool_kind(props),
            })
            .collect();
        let things: Vec<SceneEntity<'_>> = self
            .index
            .thing_list(self.world)
            .into_iter()
            .map(|(e, props)| SceneEntity {
                entity: e,
                kind: EntityKind::Thing,
                props,
                connections: self.index.connections(e),
                solid_tool: None,
            })
            .collect();
        let idx = TargetIndex::build(&brushes, &things);
        let n = idx.count_incoming_connections(target_name, target_id, input_name);
        let wires = |s: &&SceneEntity<'_>| !s.connections.is_empty() || aimed_at(&idx, s.props);
        let things = things.iter().filter(wires);
        let things = things.filter_map(|s| self.index.thing_handle(s.entity));
        *self.state.target_index.borrow_mut() = Some(Wired {
            key,
            thing_epoch: self.world.thing_epoch,
            things: things.collect(),
            index: idx,
        });
        n
    }
    fn player_inside_trigger(&self, e: EntityRef) -> Option<bool> {
        let h = self.index.brush_handle(e)?;
        let b = self.brush_world_bounds(h);
        Some(self.players.iter().any(|p| {
            let [x, y, z] = p.pos();
            let mut planes = Vec::new();
            (b[0] <= x && x <= b[3] && b[1] <= y && y <= b[4] && b[2] <= z && z <= b[5]) && {
                self.trigger_planes(e, &mut planes);
                fio_logic::triggers::within(&planes, [x, y, z].map(|v| v as f32))
            }
        }))
    }
    fn live_value(&self, who: &str, key: &str) -> Option<fio_logic::values::StateValue> {
        self.live(who, key)
    }
    fn acting_player(&self) -> u32 {
        self.players.acting_id()
    }
    fn act_as_player(&mut self, id: u32) -> bool {
        self.players.act_as_id(id)
    }

    /// `_gui_entity_io`'s outputs: one per button and list of the GUIs. And
    /// a Player Start's, one per key of its `game_keys`; a LogicDice's, one
    /// per total; a LogicSwap's, one per look.
    fn entity_extra_outputs(&self, e: EntityRef) -> Vec<String> {
        let Some(rec) = self.props(e) else {
            return Vec::new();
        };
        let keys = crate::game_keys::outputs_of(rec);
        if !keys.is_empty() {
            return keys;
        }
        let totals = fio_logic::dice::outputs_of(rec);
        if !totals.is_empty() {
            return totals;
        }
        let looks = fio_logic::swap::outputs_of(rec);
        if !looks.is_empty() {
            return looks;
        }
        let faces = gui_layouts_of(self.index.object(e), rec);
        let held: Vec<&Map> = faces
            .iter()
            .filter_map(|f| crate::gui::layout_for(rec, f))
            .collect();
        crate::gui::outputs_of(&held)
    }

    /// `_gui_entity_input`: a GUI input on a brush with GUI faces or a Prop
    /// with GUI screens (`apply_input`; `PressElement` presses and fires
    /// what the press fires, in this chain).
    fn entity_input(
        &mut self,
        io: &mut IoManager,
        e: EntityRef,
        input_lower: &str,
        parameter: &str,
    ) -> Result<bool, String> {
        if !crate::gui::is_gui_input(input_lower) {
            return Ok(false);
        }
        let Some(rec) = self.props(e) else {
            return Ok(false);
        };
        if !crate::gui::carries_layouts(rec) {
            return Ok(false);
        }
        let faces = gui_layouts_of(self.index.object(e), rec);
        let mut layouts: Vec<(String, Map)> = faces
            .into_iter()
            .filter_map(|f| crate::gui::layout_for(rec, &f).cloned().map(|l| (f, l)))
            .collect();
        let before: Vec<Map> = layouts.iter().map(|(_, l)| l.clone()).collect();
        let mut fired = Vec::new();
        if input_lower == "presselement" {
            let live = crate::gui_runtime::Live {
                movers: &self.state.movers,
                portals: None,
                player: None,
                rolls: None,
            };
            let lookup = crate::gui::WorldLookup {
                world: &*self.world,
                stores: Some(&self.index.registry),
                names: Some(&*self.index),
                live: &live,
                solver: self.solver,
            };
            for (_, layout) in layouts.iter_mut() {
                fired.extend(crate::gui::press_named(layout, parameter, &lookup));
            }
        } else {
            use crate::gui_on_screen as flat;
            let shows = matches!(input_lower, "guion" | "guioff" | "togglegui");
            for (_, layout) in layouts.iter_mut() {
                if shows && flat::is_on_screen(layout) {
                    let (me, all) = (self.players.acting_id(), flat::everyone(self.players));
                    let output = flat::show_input(layout, input_lower, me, &all);
                    fired.extend(output.map(|o| (o.to_string(), None)));
                    continue;
                }
                match crate::gui::whose_input(parameter).filter(|_| flat::is_on_screen(layout)) {
                    Some((id, rest)) => drop(crate::gui::apply_for(layout, id, input_lower, rest)),
                    None if input_lower == "guifor" => flat::keep_to(layout, parameter),
                    None => drop(crate::gui::apply_input(layout, input_lower, parameter)),
                }
            }
        }
        if layouts.iter().zip(&before).any(|((_, a), b)| a != b) {
            if let Some(held) = self
                .props_mut(e)
                .and_then(|r| r.get_mut(crate::gui::LAYOUTS_KEY))
                .and_then(Value::as_object_mut)
            {
                for (face, layout) in layouts {
                    held.insert(face.as_str(), Value::Object(layout));
                }
            }
            self.touch(e);
        }
        for (output, value) in fired {
            if !output.is_empty() {
                io.fire_output(self, e, &output, value.as_deref(), None);
            }
        }
        Ok(true)
    }

    fn handle_input(&mut self, io: &mut IoManager, call: &HostInput<'_>) -> Result<(), String> {
        let target = call.target;
        match (call.entity_type, call.input) {
            ("door", input) => {
                let Some(h) = self.index.brush_handle(target) else {
                    return Ok(());
                };
                let mut cx = Cx { io, host: self };
                match input {
                    "open" => door_open(&mut cx, h),
                    "close" => door_close(&mut cx, h),
                    "toggle" => door_toggle(&mut cx, h),
                    "stop" => {
                        if let Some(row) = cx.host.state.movers.door_row(h) {
                            let d = &cx.host.state.movers.doors[row];
                            if d.has_state && (d.code == OPENING || d.code == CLOSING) {
                                cx.host.state.movers.set_door_code(row, STOPPED);
                            }
                        }
                    }
                    "reverse" => door_reverse(&mut cx, h),
                    _ => {}
                }
                Ok(())
            }
            ("mover", input) => {
                let Some(h) = self.index.brush_handle(target) else {
                    return Ok(());
                };
                self.mover_input(h, input, call.parameter);
                Ok(())
            }
            ("trigger", "teleport") => {
                let node = if !call.parameter.is_empty() {
                    call.parameter.to_string()
                } else {
                    match self.props(target).and_then(|p| p.get("target_node")) {
                        Some(v) => py_str(v),
                        None => String::new(),
                    }
                };
                if self.teleport_player(&node) {
                    io.fire_output(self, target, "OnTeleport", None, None);
                }
                Ok(())
            }
            ("levelchanger", "changelevel") | ("levelchanger", "trigger") => {
                if let Some(p) = self.props(target) {
                    let change = level_change(p, call.parameter);
                    if change.generate || change.target_map.is_some() {
                        self.state.level_change = Some(change);
                    }
                }
                Ok(())
            }
            ("logic_camera", input) => {
                let Some(h) = self.index.thing_handle(target) else {
                    return Ok(());
                };
                let mut cx = cutscene::Cx {
                    world: &mut *self.world,
                    index: &mut *self.index,
                    log: &mut *self.writes,
                    root: self.root,
                };
                let mut bridge = CutsceneBridge {
                    io,
                    players: &mut *self.players,
                    state: &mut *self.state,
                    solver: self.solver,
                    grid: self.grid,
                };
                if !self
                    .cutscene
                    .handle_input(&mut cx, &mut bridge, h, input, call.parameter)
                {
                    self.state.unported_inputs += 1;
                }
                Ok(())
            }
            ("portal", input) => {
                self.portal_input(io, target, input, call.parameter);
                Ok(())
            }
            ("gravity", input) => {
                self.gravity_input(io, target, input, call.parameter);
                Ok(())
            }
            ("section", input) => {
                self.section_input(io, target, input);
                Ok(())
            }
            ("logic_spawner", input) => {
                self.spawner_input(io, target, input, call.parameter);
                Ok(())
            }
            ("speaker", input) => self.speaker_input(io, target, input, call.parameter),
            ("light", input) => {
                if let Some(h) = self.index.thing_handle(target) {
                    let paths = &mut self.state.light_paths;
                    match input {
                        "startpath" => paths.start_path(h),
                        "stoppath" => paths.stop_path(h),
                        "togglepath" => paths.toggle_path(h),
                        _ => self.state.unported_inputs += 1,
                    }
                }
                Ok(())
            }
            // `effect_explode`, `prop_explode`, `prop_damage`
            // (`editor/io_handlers.py`).
            ("effect", "explode") | ("prop", "explode") | ("prop", "damage") => {
                use crate::explosions::Asked;
                let Some(h) = self.index.thing_handle(target) else {
                    return Ok(());
                };
                let what = match call.input {
                    "explode" if call.entity_type == "effect" => Asked::ExplodeEffect(h),
                    "explode" => Asked::ExplodeProp(h),
                    _ => {
                        // `float(param) if str(param or '').strip() else 10.0`.
                        let amount = if call.parameter.trim().is_empty() {
                            10.0
                        } else {
                            match fio_logic::pystr::py_float_parse(call.parameter) {
                                Some(v) => v,
                                None => return Ok(()),
                            }
                        };
                        Asked::DamageProp(h, amount)
                    }
                };
                self.ask_explosions(io, what);
                Ok(())
            }
            ("effect", input) => {
                self.effect_input(io, target, input, call.parameter);
                Ok(())
            }
            ("prop", input) => {
                self.prop_input(io, target, input, call.parameter);
                Ok(())
            }
            (fio_logic::swap::SWAP, input) => self.swap_input(io, target, input, call.parameter),
            ("receptacle", input @ ("enable" | "disable")) => {
                fio_logic::manager::set_authored_flag(self, target, "disabled", input == "disable");
                Ok(())
            }
            ("receptacle", "reset") => {
                if let Some(h) = self.index.thing_handle(target) {
                    self.ask_explosions(io, crate::explosions::Asked::EmptyReceptacle(h));
                }
                Ok(())
            }
            ("goal", input) => {
                use crate::goals::GoalAsk;
                let ask = match input {
                    "enable" | "disable" => {
                        fio_logic::manager::set_authored_flag(
                            self,
                            target,
                            "disabled",
                            input == "disable",
                        );
                        Some(GoalAsk::Look)
                    }
                    _ => GoalAsk::of(input, call.parameter),
                };
                if let (Some(h), Some(ask)) = (self.index.thing_handle(target), ask) {
                    self.ask_explosions(io, crate::explosions::Asked::Goal(h, ask));
                }
                Ok(())
            }
            ("shake", input) => {
                self.shake_input(io, target, input, call.parameter);
                Ok(())
            }
            ("decal", input) => {
                self.decal_input(target, input, call.parameter);
                Ok(())
            }
            _ => {
                self.state.unported_inputs += 1;
                Ok(())
            }
        }
    }
}

/// `gui_faces(entity)`'s keys for I/O: a brush's faces painted with the
/// GUI texture; for a Prop every material it holds a layout for (the I/O
/// host has no model reader: a layout kept for a material the model no
/// longer has is written too, harmlessly, as it is never shown).
fn gui_layouts_of(o: Option<ObjectRef>, rec: &Map) -> Vec<String> {
    match o {
        Some(ObjectRef::Brush(_)) => crate::gui::brush_gui_faces(rec),
        Some(ObjectRef::Thing(_)) => crate::gui::layouts(rec)
            .map(|held| {
                held.iter()
                    .filter(|(_, l)| l.as_object().is_some())
                    .map(|(k, _)| k.to_string())
                    .collect()
            })
            .unwrap_or_default(),
        None => Vec::new(),
    }
}

/// `LevelChanger.map_path(target)`.
pub fn map_path(target: &str) -> Option<String> {
    let mut t = target.trim().replace('\\', "/");
    if t.is_empty() {
        return None;
    }
    if !t.to_lowercase().ends_with(".json") {
        t.push_str(".json");
    }
    if !t.starts_with("maps/") {
        t = format!("maps/{t}");
    }
    // posixpath.normpath
    let absolute = t.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in t.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            p => parts.push(p),
        }
    }
    let mut norm = parts.join("/");
    if absolute {
        norm.insert(0, '/');
    }
    if norm.is_empty() {
        norm.push('.');
    }
    norm.starts_with("maps/").then_some(norm)
}

/// `LevelChanger.destination(parameter)` / `generates_level(parameter)`.
pub fn level_change(props: &Map, parameter: &str) -> LevelChange {
    let generate = truthy(props, "generate_level") && parameter.trim().is_empty();
    let authored = map_path(&props.get("target_map").map(py_str).unwrap_or_default());
    let target = if !parameter.trim().is_empty() {
        map_path(parameter)
    } else {
        authored.clone()
    };
    let mut spawn = String::new();
    if target.is_some() && target == authored {
        if let Some(v) = props.get("destination_spawn").filter(|v| v.truthy()) {
            spawn = py_str(v);
        }
    }
    if generate {
        return LevelChange {
            target_map: None,
            destination_spawn: String::new(),
            generate: true,
            generator_params: props
                .get("generator_params")
                .and_then(Value::as_object)
                .cloned(),
        };
    }
    LevelChange {
        target_map: target,
        destination_spawn: spawn,
        generate: false,
        generator_params: None,
    }
}

impl<'a> Host<'a> {
    /// The mover inputs of `editor/io_handlers.py` that reach the table.
    fn mover_input(&mut self, h: Handle, input: &str, parameter: &str) {
        let row = self.state.movers.mover_row(h);
        let state_row = row.filter(|&r| self.state.movers.movers[r].has_state);
        match input {
            "open" | "close" => {
                self.set_brush(h, "start_on", Value::Bool(true));
                if let Some(r) = state_row {
                    self.state.movers.movers[r].forward = input == "open";
                    self.state.movers.wake_mover(r);
                }
            }
            "setposition" => {
                if let (Some(v), Some(r)) = (fio_logic::handlers::finite(parameter), state_row) {
                    self.state.movers.movers[r].progress = f64::max(0.0, f64::min(1.0, v));
                    self.state.movers.wake_mover(r);
                }
            }
            "reverse" => {
                if let Some(r) = state_row {
                    let m = &mut self.state.movers.movers[r];
                    m.forward = !m.forward;
                    self.state.movers.wake_mover(r);
                }
                // One that turns, turns the other way from where it is.
                if row.is_some_and(|r| self.state.movers.movers[r].rotate) {
                    // (Its group turns with it, each about the same axis.)
                    let mut all = self.state.groups.followers_of(h);
                    all.push(h);
                    for h in all {
                        let Some(r) = self.state.movers.mover_row(h) else {
                            continue;
                        };
                        let m = &mut self.state.movers.movers[r];
                        m.rot_angle = (360.0 - m.rot_angle) % 360.0;
                        m.rot_axis = m.rot_axis.map(|a| 0.0 - a);
                        let axis = m.rot_axis.map(Value::Float).to_vec();
                        self.set_brush(h, "rot_axis", Value::Array(axis));
                        self.state.movers.wake_mover(r);
                    }
                }
            }
            "followpath" => {
                let target = if !parameter.is_empty() {
                    parameter.to_string()
                } else {
                    match self.brush_rec(h).and_then(|r| r.get("path_target")) {
                        Some(v) if v.truthy() => py_str(v),
                        _ => return,
                    }
                };
                self.set_brush(h, "path_target", Value::Str(target.clone()));
                self.set_brush(h, "start_on", Value::Bool(true));
                if self.state.movers.path_state(h).is_none() {
                    let origin = self.position_of(h);
                    self.state.movers.start_path(h, target, origin, false);
                }
                self.state.movers.drop_mover_state(h);
            }
            "movetopathnode" => {
                let target = if !parameter.is_empty() {
                    parameter.to_string()
                } else {
                    match self.brush_rec(h).and_then(|r| r.get("path_target")) {
                        Some(v) if v.truthy() => py_str(v),
                        _ => return,
                    }
                };
                if self.index.find_path_node(self.world, &target).is_none() {
                    let name = self
                        .brush_rec(h)
                        .and_then(|r| r.get("name"))
                        .map_or_else(String::new, py_str);
                    IoHost::log(
                        self,
                        "IO",
                        &format!("Mover '{name}': no PathNode '{target}'"),
                    );
                    return;
                }
                self.set_brush(h, "start_on", Value::Bool(true));
                self.writes.flush_one(self.world, ObjectRef::Brush(h));
                let origin = self.position_of(h);
                self.state.movers.start_path(h, target, origin, true);
                self.state.movers.drop_mover_state(h);
            }
            "stoppath" => self.state.movers.stop_path(h),
            _ => {}
        }
    }
}

// -- door inputs (they fire outputs, so they run over the I/O pair) -----------

fn door_state_code(cx: &mut Cx<'_, '_>, h: Handle, create: bool) -> Option<u8> {
    let t = &mut cx.host.state.movers;
    match t.door_row(h) {
        Some(row) => {
            let d = &mut t.doors[row];
            if !d.has_state {
                if !create {
                    return None;
                }
                // A state deleted and made again: the plain dict's values.
                d.has_state = true;
                d.progress = 0.0;
                d.code = CLOSED;
                d.open_timer = 0.0;
                d.speed = 128.0;
                d.distance = 128.0;
                d.raw_direction = None;
                d.dir_valid = false;
                d.swing_side = 0.0;
                d.swing_now = 0.0;
                t.set_door_code(row, CLOSED);
            }
            Some(t.doors[row].code)
        }
        None => {
            if create {
                t.fallback_doors.entry(h).or_insert(movers::FallbackDoor {
                    progress: 0.0,
                    code: CLOSED,
                    open_timer: 0.0,
                });
            }
            t.fallback_doors.get(&h).map(|f| f.code)
        }
    }
}

fn set_door_state(cx: &mut Cx<'_, '_>, h: Handle, code: u8) {
    let t = &mut cx.host.state.movers;
    match t.door_row(h) {
        Some(row) => t.set_door_code(row, code),
        None => {
            if let Some(f) = t.fallback_doors.get_mut(&h) {
                f.code = code;
            }
        }
    }
}

fn door_open(cx: &mut Cx<'_, '_>, h: Handle) {
    let Some(code) = door_state_code(cx, h, true) else {
        return;
    };
    if code == CLOSED || code == CLOSING || code == STOPPED {
        if let Some(row) = cx.host.state.movers.door_row(h) {
            movers::aim_door_swing(cx, row, None);
        }
        set_door_state(cx, h, OPENING);
        cx.fire_brush(h, "OnOpen", None);
    }
}

fn door_close(cx: &mut Cx<'_, '_>, h: Handle) {
    let Some(code) = door_state_code(cx, h, false) else {
        return;
    };
    if code == OPEN || code == OPENING || code == STOPPED {
        set_door_state(cx, h, CLOSING);
        cx.fire_brush(h, "OnClose", None);
    }
}

fn door_toggle(cx: &mut Cx<'_, '_>, h: Handle) {
    match door_state_code(cx, h, false) {
        Some(CLOSED) => door_open(cx, h),
        Some(OPEN) => door_close(cx, h),
        Some(_) => {}
        None => door_open(cx, h),
    }
}

fn door_reverse(cx: &mut Cx<'_, '_>, h: Handle) {
    let Some(code) = door_state_code(cx, h, false) else {
        return;
    };
    match code {
        OPENING => door_close(cx, h),
        CLOSING => door_open(cx, h),
        STOPPED => {
            let t = &cx.host.state.movers;
            let progress = match t.door_row(h) {
                Some(row) => t.doors[row].progress,
                None => t.fallback_doors.get(&h).map(|f| f.progress).unwrap_or(0.0),
            };
            if progress >= 0.5 {
                door_close(cx, h)
            } else {
                door_open(cx, h)
            }
        }
        _ => door_toggle(cx, h),
    }
}

// -- triggers ---------------------------------------------------------------

impl<'a> TriggerHost for Host<'a> {
    fn player(&self) -> Option<PlayerView> {
        let p = &self.players.body;
        Some(PlayerView {
            id: self.players.id,
            used: self.players.use_key,
            entity: None,
            pos: [p.pos.x as f64, p.pos.y as f64, p.pos.z as f64],
            angle: p.angle,
            flat_forward: p
                .gravity_frame
                .is_some()
                .then(|| fio_physics::gravity_frame::flat_forward(p)),
        })
    }
    fn player_ids(&self, ids: &mut Vec<u32>) {
        ids.extend(self.players.iter().map(|p| p.id));
    }
    fn actors(&self, who: ActorCategory, reach: &Reach) -> Vec<(EntityRef, [f64; 3])> {
        let kind = match who {
            ActorCategory::Player => return Vec::new(),
            ActorCategory::Props => Kind::PropPhysics,
            ActorCategory::Monsters => Kind::Monster,
        };
        let t = &self.world.things;
        t.of_kind(kind)
            .filter(|&r| !t.disabled(r))
            .map(|r| (r, t.pos[r].to_array()))
            .filter(|&(_, pos)| reach.has(pos))
            .filter_map(|(r, pos)| {
                let e = self.index.lookup(ObjectRef::Thing(t.handle(r)))?;
                Some((e, pos))
            })
            .collect()
    }
    /// By the triggers' own cursor of the brush journal. (Parking a brush
    /// writes no record.)
    fn changed_brushes(&mut self, changed: &mut Vec<EntityRef>) -> bool {
        self.flush();
        let Some(cursor) = self.state.trigger_cursor else {
            return true;
        };
        let epoch = self.world.brush_epoch();
        if std::mem::replace(&mut self.state.trigger_epoch, epoch) != epoch {
            self.world.drain_brushes(cursor);
            return true;
        }
        if self.world.brush_cursor_caught_up(cursor) {
            return false;
        }
        let Drained::Rows(rows) = self.world.drain_brushes(cursor) else {
            return true;
        };
        let b = &self.world.brushes;
        let brushes = rows.iter().filter_map(|&(slot, _)| b.slot_row(slot));
        changed.extend(brushes.filter_map(|r| self.index.lookup(ObjectRef::Brush(b.handle(r)))));
        false
    }
    fn trigger_moves(&self, e: EntityRef) -> bool {
        self.props(e).is_some_and(is_dynamic)
    }
    fn trigger_bounds(&self, e: EntityRef) -> [f64; 6] {
        let Some(h) = self.index.brush_handle(e) else {
            return [0.0; 6];
        };
        let Some(rec) = self.brush_rec(h) else {
            return [0.0; 6];
        };
        let rt = self.state.movers.runtime(h);
        fio_physics::grid::aabb_of(&world_box(rec, self.solver, rt.as_ref()))
    }
    fn trigger_planes(&self, e: EntityRef, planes: &mut Vec<[f32; 4]>) {
        let h = self.index.brush_handle(e);
        let Some((h, rec)) = h.and_then(|h| Some((h, self.brush_rec(h)?))) else {
            return;
        };
        if !fio_geometry::brush::brush_has_geometry(rec) {
            return;
        }
        let rt = self.state.movers.runtime(h);
        let solid = collision_shape_at(rec, self.solver, rt.as_ref());
        let Some((shape, frame)) = solid
            .as_ref()
            .and_then(|s| Some((s.convex_shape()?, s.frame())))
        else {
            return;
        };
        planes.extend(shape.planes.iter().map(|&[x, y, z, d]| {
            let n = frame.to_world_dir(x, y, z);
            let to = |n: [f64; 3], p: [f64; 3]| n[0] * p[0] + n[1] * p[1] + n[2] * p[2];
            let d = d - to([x, y, z], frame.a) + to(n, frame.p);
            [n[0], n[1], n[2], d].map(|v| v as f32)
        }));
    }
    fn use_centre(&self, e: EntityRef) -> [f64; 3] {
        let Some(h) = self.index.brush_handle(e) else {
            return [0.0; 3];
        };
        let Some(rec) = self.brush_rec(h) else {
            return [0.0; 3];
        };
        if is_dynamic(rec) {
            let b = world_bounds(rec, self.solver, self.state.movers.runtime(h).as_ref());
            return [
                (b[0] + b[3]) * 0.5,
                (b[1] + b[4]) * 0.5,
                (b[2] + b[5]) * 0.5,
            ];
        }
        match rec.get("pos").and_then(Value::as_array) {
            Some(a) if a.len() >= 3 => [
                py_float(&a[0]).unwrap_or(0.0),
                py_float(&a[1]).unwrap_or(0.0),
                py_float(&a[2]).unwrap_or(0.0),
            ],
            _ => [0.0; 3],
        }
    }
    /// `dolly_zoom.heads_its_way(brush, velocity, angle)`.
    fn going_its_way(&self, e: EntityRef) -> bool {
        let Some(rec) = self.props(e) else {
            return true;
        };
        if !truthy(rec, "dolly_zoom") {
            return true;
        }
        let word = match rec.get("dolly_direction") {
            Some(v) if v.truthy() => py_str(v).trim().to_lowercase(),
            _ => "auto".to_string(),
        };
        let (axis, sign) = match word.as_str() {
            "east" => (0, 1.0),
            "west" => (0, -1.0),
            "north" => (2, 1.0),
            "south" => (2, -1.0),
            _ => return true,
        };
        let v = self.players.body.velocity;
        let moving = [v.x as f64, v.y as f64, v.z as f64][axis] * sign;
        if moving.abs() >= 20.0 {
            return moving > 0.0;
        }
        let angle = self.players.body.angle;
        let facing = [det::sin(angle), 0.0, det::cos(angle)][axis] * sign;
        facing > 0.0
    }
    fn teleport(&mut self, _trigger: EntityRef, node: &str, activator: Contact) -> bool {
        match (activator.category, activator.entity) {
            (ActorCategory::Player, _) | (_, None) => self.teleport_player(node),
            (_, Some(e)) => {
                let Some(n) = self.path_node_view(node) else {
                    return false;
                };
                let Some(h) = self.index.thing_handle(e) else {
                    return false;
                };
                // `activator.pos = [dest.x, dest.y, dest.z]`: through glm.vec3.
                let dest = DVec3::new(
                    n.pos[0] as f32 as f64,
                    n.pos[1] as f32 as f64,
                    n.pos[2] as f32 as f64,
                );
                self.writes.set_thing_pos(self.world, h, dest, false);
                self.state.bodies_moved.push(h);
                true
            }
        }
    }
    fn apply_player_damage(&mut self, damage: i64) {
        self.players
            .pending_damage
            .push((damage, Blow::new("trigger", By::Nobody)));
    }
    fn apply_monster_damage(&mut self, monster: EntityRef, damage: i64) {
        if let Some(h) = self.index.thing_handle(monster) {
            self.state.monsters_struck.push((h, damage));
        }
    }
    fn show_use_prompt(&mut self, prompt: &str, is_default: bool) {
        if is_default {
            self.players
                .hud
                .hint(crate::interact::Hint::Trigger, prompt, None);
        } else {
            self.players.hud.set_message(prompt);
        }
    }
    /// `_begin_dolly(brush, trigger_id)`.
    fn begin_dolly(&mut self, key: &TriggerKey, trigger: EntityRef) {
        let Some(h) = self
            .index
            .brush_handle(trigger)
            .filter(|_| self.players.camera.mode() != crate::play_camera::CameraMode::Overhead)
        else {
            return;
        };
        let p = &self.players.body;
        let eye = [
            p.pos.x as f64,
            p.pos.y as f64 + p.view_height(),
            p.pos.z as f64,
        ];
        let look = (p.angle, p.pitch);
        self.players
            .dolly
            .begin(self.world, self.solver, key, h, eye, look);
    }
    fn end_dolly(&mut self, key: &TriggerKey) {
        self.players.dolly.end(key);
    }
    fn reset_dolly(&mut self) {
        self.players.dolly.reset();
    }
    fn dolly_tick(&mut self, step: f64) {
        if self.players.dolly.at_rest() {
            return;
        }
        let p = &self.players.body;
        let at = [p.pos.x as f64, p.pos.y as f64, p.pos.z as f64];
        let forward = crate::dolly_zoom::forward(p.angle, p.pitch);
        self.players
            .dolly
            .update(step, at, crate::dolly_zoom::PLAYER_FOV, forward);
    }
}

// -- the I/O pair -------------------------------------------------------------

/// The I/O manager and its host together: what a system that fires outputs
/// while it works needs (the mover table's tick, interaction).
pub struct Cx<'c, 'a> {
    pub io: &'c mut IoManager,
    pub host: &'c mut Host<'a>,
}

impl<'c, 'a> MoverCtx for Cx<'c, 'a> {
    fn table(&mut self) -> &mut MoverTable {
        &mut self.host.state.movers
    }
    fn fire_brush(&mut self, brush: Handle, output: &'static str, value: Option<&str>) {
        let e = self.host.index.brush(brush);
        self.io.fire_output(self.host, e, output, value, None);
    }
    fn fire_thing(&mut self, thing: Handle, output: &'static str, value: Option<&str>) {
        let e = self.host.index.thing(thing);
        self.io.fire_output(self.host, e, output, value, None);
    }
    fn sync_table(&mut self) {
        self.host.sync_movers();
    }
    fn grounds(&self) -> movers::Grounds {
        self.host.players.grounds()
    }
    fn carry_player(&mut self, place: usize, d: [f64; 3]) {
        self.host.players[place].carry(d);
    }
    fn player_boxes(&self, out: &mut Vec<([f64; 3], [f64; 3], Option<Handle>)>) {
        let players = self.host.players.iter().filter(|p| p.body.physics_enabled);
        out.extend(players.map(|p| {
            let (pos, half) = (p.body.pos, p.body.half);
            // `float(pos.x - half.x)`: f32 arithmetic.
            (
                [
                    (pos.x - half.x) as f64,
                    (pos.y - half.y) as f64,
                    (pos.z - half.z) as f64,
                ],
                [
                    (pos.x + half.x) as f64,
                    (pos.y + half.y) as f64,
                    (pos.z + half.z) as f64,
                ],
                p.ground(),
            )
        }));
    }
    fn player_pos(&self) -> Option<[f64; 3]> {
        Some(self.host.players.pos())
    }
    fn path_node(&self, name: &str) -> Option<PathNodeView> {
        self.host.path_node_view(name)
    }
    fn nodes_version(&mut self) -> Option<u64> {
        self.host.nodes_version()
    }
    fn path_next(&self, node: Handle) -> String {
        self.host.path_next(node)
    }
    fn brush_direction(&self, brush: Handle) -> [f64; 3] {
        self.host
            .brush_rec(brush)
            .map(movers::authored_direction)
            .unwrap_or([0.0, 1.0, 0.0])
    }
    fn brush_speed(&self, brush: Handle) -> f64 {
        self.host
            .brush_rec(brush)
            .and_then(|r| r.get("speed"))
            .and_then(py_float)
            .unwrap_or(64.0)
    }
    fn brush_name(&self, brush: Handle) -> String {
        self.host
            .brush_rec(brush)
            .and_then(|r| r.get("name"))
            .map(py_str)
            .unwrap_or_default()
    }
    fn world_bounds(&self, brush: Handle) -> [f64; 6] {
        self.host.brush_world_bounds(brush)
    }
    fn clear_start_on(&mut self, brush: Handle) {
        self.host.set_brush(brush, "start_on", Value::Bool(false));
        self.host
            .writes
            .flush_one(self.host.world, ObjectRef::Brush(brush));
    }
    // (A monster asks at a key door only with its key: `fio_ai::doors`.)
    fn door_barred(&self, brush: Handle) -> bool {
        self.host
            .brush_rec(brush)
            .is_some_and(|r| truthy(r, "door_locked"))
    }
    fn log(&mut self, category: &str, message: &str) {
        IoHost::log(self.host, category, message);
    }
}

#[cfg(test)]
mod tests {
    //! `LevelChanger.map_path` / `destination` (`editor/things.py`), as
    //! `tests/logic/test_levelchanger_interaction.py` reads them.
    use super::*;

    fn props(text: &str) -> Map {
        match fio_json::parse(text).unwrap() {
            Value::Object(m) => m,
            _ => panic!("not an object"),
        }
    }

    #[test]
    fn a_map_name_resolves_under_maps_and_nowhere_else() {
        assert_eq!(map_path("NextMap").as_deref(), Some("maps/NextMap.json"));
        assert_eq!(
            map_path(" maps\\Sub\\A.JSON ").as_deref(),
            Some("maps/Sub/A.JSON")
        );
        assert_eq!(map_path("maps/./a/../b").as_deref(), Some("maps/b.json"));
        assert_eq!(map_path(""), None);
        assert_eq!(map_path("../secrets"), None);
        // normpath("maps//etc/passwd.json") stays inside the folder.
        assert_eq!(
            map_path("/etc/passwd").as_deref(),
            Some("maps/etc/passwd.json")
        );
        assert_eq!(map_path("maps/../../x"), None);
    }

    #[test]
    fn a_level_change_goes_to_the_authored_map_and_its_spawn() {
        let p = props(r#"{"target_map":"NextMap","destination_spawn":"Lobby"}"#);
        let c = level_change(&p, "");
        assert_eq!(c.target_map.as_deref(), Some("maps/NextMap.json"));
        assert_eq!(c.destination_spawn, "Lobby");
        assert!(!c.generate);
        // A parameter names another map: the authored spawn is not that map's.
        let c = level_change(&p, "Other");
        assert_eq!(c.target_map.as_deref(), Some("maps/Other.json"));
        assert_eq!(c.destination_spawn, "");
    }

    #[test]
    fn a_generating_levelchanger_has_no_target_unless_a_parameter_names_one() {
        let p = props(r#"{"target_map":"NextMap","generate_level":true}"#);
        let c = level_change(&p, " ");
        assert!(c.generate && c.target_map.is_none());
        let c = level_change(&p, "Other");
        assert!(!c.generate);
        assert_eq!(c.target_map.as_deref(), Some("maps/Other.json"));
    }
}

//! Cutscene playback: the cinematic camera that freezes the player.
//!
//! Python reference: `engine/cutscene_runtime.py::CutsceneRuntime` (JSON
//! cutscenes: `_load_cutscene_file`, `_start_json_cutscene`,
//! `_cutscene_sample`, `_update_json_cutscene`, `_finish_json_cutscene`,
//! `_fire_cinematic_io_events`, `_update_cinematic_camera`) and the
//! LogicCamera input handlers of `editor/io_handlers.py` (`camera_start`,
//! `camera_stop`, `camera_pause`, `camera_resume`, `camera_set_speed`,
//! `camera_look_at`).
//!
//! While [`CutsceneRuntime::active`] holds, `_tick_play_mode` consumes the
//! tick's mouse / use / shot / weapon input and returns before the player,
//! props, physics, triggers and combat run: the player neither falls nor
//! turns. The camera itself only feeds the view (render publication); it
//! never writes the player.
//!
//! # Layout
//!
//! A cutscene's tracks are parsed **once**, at start, into typed keyframes
//! ([`Key`]) sorted by time; a tick samples them without allocating or
//! touching JSON. Actors are thing handles resolved at start, or made then
//! (`"spawn": true` with a `definition`, [`CutsceneIo::spawn_actor`]) and
//! taken away at the end. `fight` events hand their attackers to the
//! monster AI for their time (`cutscene/fights.rs`).
//!
//! # Deviations
//!
//! * a Monster actor turns by its track (`angle`); Python writes a `yaw`
//!   property nothing reads, so its monsters never turn;
//! * a spawned actor is marked `_cutscene_temporary`, so a game saved while
//!   it is on stage does not keep it (Python's save does, for good).
//!
//! # Not ported (documented deviations)
//!
//! * a played package's cutscenes (`logic.package`).

use fio_math::det;
use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use fio_json::{Map, Value};
use fio_logic::pystr::py_float_of;
use fio_math::DVec3;
use fio_world::journal::{STATE, VISIBILITY};
use fio_world::{Handle, ObjectRef, World};

use crate::cutscene_images::{filter_image_events, ImageEvent};
use crate::index::EntityIndex;
use crate::session::Eye;
use crate::writes::WriteLog;

mod fights;

use fights::Fight;

/// What the cutscene asks of the session's I/O system. Calls are
/// synchronous, as in Python: an input or output may stop or replace the
/// running cutscene through the `cutscene` it is handed.
pub trait CutsceneIo {
    /// `io_manager.fire_output(source, output, parameter)`.
    fn fire_output(
        &mut self,
        cutscene: &mut CutsceneRuntime,
        cx: &mut Cx<'_>,
        source: Handle,
        output: &str,
        parameter: Option<&Value>,
    );
    /// `io_manager.fire_output(source, ...)` for any entity, brush or thing
    /// (a legacy cutscene event's source, found by its UUID or name).
    fn fire_entity_output(
        &mut self,
        cutscene: &mut CutsceneRuntime,
        cx: &mut Cx<'_>,
        source: fio_logic::EntityRef,
        output: &str,
        parameter: Option<&Value>,
    );
    /// `io_manager._execute_input(target_name, input, parameter, "Cutscene", target_id=...)`.
    fn execute_input(
        &mut self,
        cutscene: &mut CutsceneRuntime,
        cx: &mut Cx<'_>,
        target_name: &str,
        input: &str,
        parameter: Option<&Value>,
        target_id: &str,
    );
    /// An actor the cutscene brings with it: a thing of the class
    /// `type_name` names (`ENTITY_TYPES`, exactly or ignoring case) made at
    /// `pos` with `props` and added to the world for this session, not yet
    /// indexed. `None`, said on the console, when it cannot be made.
    fn spawn_actor(
        &mut self,
        _: &mut Cx<'_>,
        _type_name: &str,
        _pos: [f64; 3],
        _props: Map,
    ) -> Option<Handle> {
        None
    }
    /// The actors [`CutsceneIo::spawn_actor`] made, taken away again.
    fn remove_actors(&mut self, cx: &mut Cx<'_>, actors: &[Handle]) {
        for &h in actors {
            cx.world.remove_thing(h);
        }
        cx.index.rebuild(cx.world);
    }
    /// `debug_log(category, message)`.
    fn log(&mut self, _category: &str, _message: &str) {}
}

/// An I/O sink that drops everything (a session without an I/O manager:
/// Python's `if self.logic.io_manager:` false branch).
pub struct NoIo;

impl CutsceneIo for NoIo {
    fn fire_output(
        &mut self,
        _: &mut CutsceneRuntime,
        _: &mut Cx<'_>,
        _: Handle,
        _: &str,
        _: Option<&Value>,
    ) {
    }
    fn fire_entity_output(
        &mut self,
        _: &mut CutsceneRuntime,
        _: &mut Cx<'_>,
        _: fio_logic::EntityRef,
        _: &str,
        _: Option<&Value>,
    ) {
    }
    fn execute_input(
        &mut self,
        _: &mut CutsceneRuntime,
        _: &mut Cx<'_>,
        _: &str,
        _: &str,
        _: Option<&Value>,
        _: &str,
    ) {
    }
}

/// The world as the cutscene touches it.
pub struct Cx<'a> {
    pub world: &'a mut World,
    pub index: &'a mut EntityIndex,
    pub log: &'a mut WriteLog,
    /// The project folder (`logic.root_dir`): `cutscenes/` lives under it.
    pub root: &'a Path,
}

/// `CutsceneRuntime._cutscene_number`.
pub fn number(value: Option<&Value>, default: f64) -> f64 {
    match value.and_then(py_float_of) {
        Some(v) if v.is_finite() => v,
        _ => default,
    }
}

/// `CutsceneRuntime._cutscene_vec3` without its default: `None` where
/// Python falls back.
pub fn vec3(value: Option<&Value>) -> Option<[f64; 3]> {
    let a = value?.as_array()?;
    if a.len() != 3 {
        return None;
    }
    let r = [
        py_float_of(&a[0])?,
        py_float_of(&a[1])?,
        py_float_of(&a[2])?,
    ];
    r.iter().all(|v| v.is_finite()).then_some(r)
}

/// Python's float `%` (the result takes the divisor's sign).
fn py_mod(x: f64, y: f64) -> f64 {
    let r = x % y;
    if r != 0.0 && (r < 0.0) != (y < 0.0) {
        r + y
    } else {
        r
    }
}

/// `_cutscene_lerp_angle`.
pub fn lerp_angle(a: f64, b: f64, t: f64) -> f64 {
    let delta = py_mod(b - a + PI, 2.0 * PI) - PI;
    a + delta * t
}

/// `np.linalg.norm` of a 3-vector: NumPy's 1-D path is `sqrt(dot(x, x))`
/// through BLAS, whose kernel accumulates with fused multiply-adds
/// (measured against the reference machine's OpenBLAS: this order matches
/// 20000/20000 random vectors, the plain sum 89%).
pub fn norm3(v: [f64; 3]) -> f64 {
    v[2].mul_add(v[2], v[1].mul_add(v[1], v[0] * v[0])).sqrt()
}

/// One keyframe of a camera or actor track, parsed once.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub time: f64,
    /// `None`: missing or malformed (Python's default applies).
    pub pos: Option<[f64; 3]>,
    pub yaw: f64,
    pub pitch: f64,
    pub fov: f64,
    pub teleport: bool,
    /// `look_at.actor` when `look_at` is a dict.
    pub look_at: Option<String>,
}

impl Key {
    fn parse(row: &Map, radians: bool) -> Key {
        let angle = |k: &str| {
            let v = number(row.get(k), 0.0);
            if radians {
                v.to_radians()
            } else {
                v
            }
        };
        Key {
            time: number(row.get("time"), 0.0),
            pos: vec3(row.get("pos")),
            yaw: angle("yaw"),
            pitch: angle("pitch"),
            fov: number(row.get("fov"), 90.0),
            teleport: row.get("teleport").is_some_and(Value::truthy),
            look_at: row
                .get("look_at")
                .and_then(Value::as_object)
                .map(|m| match m.get("actor") {
                    Some(v) if v.truthy() => fio_logic::pystr::py_str(v),
                    _ => String::new(),
                }),
        }
    }
}

/// A sampled track position (`_cutscene_sample`'s result).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample<'a> {
    pub pos: Option<[f64; 3]>,
    pub yaw: f64,
    pub pitch: f64,
    pub fov: f64,
    pub look_at: Option<&'a str>,
    /// Before an actor's first keyframe (`"_before"`).
    pub before: bool,
}

impl<'a> Sample<'a> {
    fn raw(k: &'a Key) -> Self {
        Sample {
            pos: k.pos,
            yaw: k.yaw,
            pitch: k.pitch,
            fov: k.fov,
            look_at: k.look_at.as_deref(),
            before: false,
        }
    }
}

/// `_cutscene_sample(rows, elapsed, initial_pos, initial_yaw)`: linear
/// interpolation between the two bracketing keyframes (the last equal-time
/// left frame, the first equal-time right frame), cuts at teleports. The rows
/// are by time; only those two are looked at.
pub fn sample<'a>(
    rows: &'a [Key],
    elapsed: f64,
    initial: Option<([f64; 3], f64)>,
) -> Option<Sample<'a>> {
    debug_assert!(rows.windows(2).all(|w| w[0].time <= w[1].time));
    let (before, after) = rows.split_at(rows.partition_point(|k| k.time < elapsed));
    let (left, right) = (before.last(), after.first());
    let Some(right) = right else {
        return left.map(Sample::raw);
    };
    let Some(left) = left else {
        if let (true, Some((pos, yaw))) = (elapsed < right.time, initial) {
            return Some(Sample {
                pos: Some(pos),
                yaw,
                pitch: 0.0,
                fov: 90.0,
                look_at: None,
                before: true,
            });
        }
        return Some(Sample::raw(right));
    };
    let span = right.time - left.time;
    let t = if span <= 1e-9 {
        1.0
    } else {
        ((elapsed - left.time) / span).min(1.0).max(0.0)
    };
    let lp = left.pos.unwrap_or([0.0; 3]);
    let rp = right.pos.unwrap_or(lp);
    if right.teleport {
        let k = if elapsed < right.time {
            (left, lp)
        } else {
            (right, rp)
        };
        return Some(Sample {
            pos: Some(k.1),
            yaw: k.0.yaw,
            pitch: k.0.pitch,
            fov: k.0.fov,
            look_at: k.0.look_at.as_deref(),
            before: false,
        });
    }
    Some(Sample {
        pos: Some([
            lp[0] + (rp[0] - lp[0]) * t,
            lp[1] + (rp[1] - lp[1]) * t,
            lp[2] + (rp[2] - lp[2]) * t,
        ]),
        yaw: lerp_angle(left.yaw, right.yaw, t),
        pitch: left.pitch + (right.pitch - left.pitch) * t,
        fov: left.fov + (right.fov - left.fov) * t,
        look_at: left.look_at.as_deref(),
        before: false,
    })
}

/// A timed I/O event, either authored schema.
#[derive(Clone, Debug, PartialEq)]
pub struct IoEvent {
    pub time: f64,
    pub parameter: Option<Value>,
    pub target_id: String,
    pub target_name: String,
    pub input: String,
    pub source_id: String,
    pub source_name: String,
    pub output: String,
}

fn text(m: &Map, k: &str) -> String {
    match m.get(k) {
        Some(v) if v.truthy() => fio_logic::pystr::py_str(v),
        _ => String::new(),
    }
}

impl IoEvent {
    fn parse(e: &Map) -> IoEvent {
        IoEvent {
            // `float(event.get('time', 0.0))` at fire time.
            time: e.get("time").and_then(py_float_of).unwrap_or(0.0),
            parameter: e.get("parameter").cloned(),
            target_id: text(e, "target_id"),
            target_name: text(e, "target_name"),
            input: text(e, "input").trim().to_string(),
            source_id: text(e, "source_id"),
            source_name: text(e, "source_name"),
            output: text(e, "output").trim().to_string(),
        }
    }
}

/// An actor's state before the cutscene took it.
#[derive(Clone, Debug)]
struct Actor {
    id: String,
    thing: Handle,
    pos: [f64; 3],
    yaw: f64,
    /// `Some(value)` when the actor had a `disabled` key.
    disabled: Option<Value>,
    track: Vec<Key>,
}

/// A JSON cutscene's tracks.
#[derive(Clone, Debug, Default)]
pub struct JsonCutscene {
    pub file: String,
    pub camera: Vec<Key>,
    actors: Vec<Actor>,
    restore_actors: bool,
    pub duration: f64,
    /// `(time, line, text)`, text already stripped and cut to 50 chars.
    messages: Vec<(f64, String, String)>,
    next_message: usize,
    /// The actors made for this cutscene, taken away at its end.
    spawned: Vec<Handle>,
    /// `fight_events`, by time.
    fights: Vec<Fight>,
    /// Those from here on have not come yet; those that have, and neither
    /// begun (nobody to fight was there) nor passed.
    next_fight: usize,
    waiting: Vec<usize>,
    /// `active_fights`: the fights going on, in the order they began, as
    /// `(index in fights, what each attacker was)`.
    fighting: Vec<(usize, Vec<(Handle, fights::Before)>)>,
    /// `image_events`, by time.
    pub images: Vec<ImageEvent>,
}

/// A legacy PathNode camera run (`camera_start` without a cutscene file).
#[derive(Clone, Debug)]
pub struct PathCutscene {
    pub current_node: String,
    pub lerp_t: f64,
    pub origin: [f64; 3],
    pub speed: f64,
    pub look_ahead: bool,
    pub lookat_target: Option<ObjectRef>,
    pub lookat_return_remaining: Option<f64>,
    look_initialized: bool,
    /// The node it goes to as it was read, and [`CutsceneRuntime::nodes`]
    /// then.
    seen: Option<(u64, Leg)>,
}

/// What a tick on a path needs of the PathNodes.
#[derive(Clone, Debug)]
struct Leg {
    node: Handle,
    target: [f64; 3],
    /// Its `next_node`, and where that is.
    next: String,
    next_pos: Option<[f64; 3]>,
}

#[derive(Clone, Debug)]
pub enum Track {
    Json(JsonCutscene),
    Path(PathCutscene),
}

/// A LogicCamera's property: the players stand in its cutscene (Rust only).
pub const SHOW_PLAYER: &str = "show_player";

/// `CutsceneRuntime.state`.
#[derive(Clone, Debug)]
pub struct CutsceneState {
    /// Identity of this run (`self.state is not cs`).
    serial: u64,
    pub paused: bool,
    /// The LogicCamera playing.
    pub entity: Handle,
    pub track: Track,
    pub elapsed: f64,
    pub cam_pos: Option<[f64; 3]>,
    pub cam_angle: Option<f64>,
    pub cam_pitch: Option<f64>,
    pub fov: Option<f64>,
    /// `cam_angle` is towards something (a path, a "look at"), measured from
    /// Z as a player's is; a keyframe's own is measured from X.
    aimed: bool,
    /// [`CutsceneState::shot`] a tick ago.
    was: Option<Eye>,
    io_events: Vec<IoEvent>,
    next_io_event: usize,
}

impl CutsceneState {
    /// Where the camera is at the latest tick; `None` until it is anywhere.
    ///
    /// Deviation: Python draws both kinds of `cam_angle` as a keyframe's, so
    /// a camera on a path looks along the path with X and Z changed over.
    fn shot(&self) -> Option<Eye> {
        let angle = self.cam_angle.unwrap_or(0.0);
        Some(Eye {
            pos: self.cam_pos?,
            angle: if self.aimed { angle } else { PI / 2.0 - angle },
            pitch: self.cam_pitch.unwrap_or(0.0),
            basis: None,
        })
    }

    /// Where it is `t` of the way (0 to 1) from the last tick to the next.
    pub fn eye(&self, t: f64) -> Option<Eye> {
        let mut now = self.shot()?;
        // A cut goes there at once.
        let near =
            |was: &Eye| (0..3).all(|i| (now.pos[i] - was.pos[i]).abs() < crate::session::PUT_THERE);
        if let Some(was) = self.was.filter(near) {
            now.pos = std::array::from_fn(|i| was.pos[i] + (now.pos[i] - was.pos[i]) * t);
            now.angle = lerp_angle(was.angle, now.angle, t);
            now.pitch = was.pitch + (now.pitch - was.pitch) * t;
        }
        Some(now)
    }
}

/// Owns the cutscene state machine; the session stays the orchestrator.
#[derive(Debug, Default)]
pub struct CutsceneRuntime {
    /// Moves on whenever a PathNode may have changed (`crate::watch`), as the
    /// tick that updates the cutscene finds it; `None`: not known.
    pub nodes: Option<u64>,
    pub state: Option<CutsceneState>,
    serial: u64,
    /// The still LogicCamera whose view is shown (Rust only).
    pub views: crate::views::Views,
    /// Queued HUD messages `(line, text)` for the presentation layer.
    messages: Vec<(String, String)>,
    /// The actors an actor track moved this update, for the physics world
    /// (`physics_world.sync_entity_position(actor, wake=True)`): the
    /// session hands them over when the update is done.
    pub moved_actors: Vec<Handle>,
}

fn thing_props(world: &World, h: Handle) -> Option<&Map> {
    world.things.row(h).map(|r| &world.things.props[r])
}

fn is_monster(world: &World, h: Handle) -> bool {
    world
        .things
        .row(h)
        .is_some_and(|r| &*world.things.kind[r] == "monster")
}

/// `_cutscene_yaw(entity)`: a Monster's `angle`, else `properties['yaw']`.
fn actor_yaw(world: &World, h: Handle) -> f64 {
    let key = if is_monster(world, h) { "angle" } else { "yaw" };
    thing_props(world, h)
        .and_then(|p| p.get(key))
        .and_then(py_float_of)
        .unwrap_or(0.0)
}

fn set_prop(cx: &mut Cx<'_>, h: Handle, key: &str, value: Option<Value>, flags: u8) {
    let o = ObjectRef::Thing(h);
    cx.log.begin(cx.world, o, true);
    if let Some(p) = cx.world.thing_props_mut(h) {
        match value {
            Some(v) => {
                p.insert(key, v);
            }
            None => {
                p.remove(key);
            }
        }
    }
    if cx.log.flush_one(cx.world, o) && flags != 0 {
        cx.world.commit_thing(h, flags);
    }
}

fn set_actor_yaw(cx: &mut Cx<'_>, h: Handle, yaw: f64) {
    let key = if is_monster(cx.world, h) {
        "angle"
    } else {
        "yaw"
    };
    set_prop(cx, h, key, Some(Value::Float(yaw)), 0);
}

fn find_thing(index: &EntityIndex, world: &World, id: &str) -> Option<Handle> {
    index
        .find_by_id(world, id)
        .and_then(|e| index.thing_handle(e))
}

fn entity_pos(cx: &Cx<'_>, o: ObjectRef) -> Option<[f64; 3]> {
    match o {
        ObjectRef::Thing(h) => cx
            .world
            .things
            .row(h)
            .map(|r| cx.world.things.pos[r].to_array()),
        ObjectRef::Brush(h) => cx
            .world
            .brushes
            .row(h)
            .map(|r| cx.world.brushes.pos[r].to_array()),
    }
}

/// `_cutscene_file_path`: the authored path inside `<root>/cutscenes/`, or
/// `None` (outside it, or not a file).
pub fn cutscene_file_path(root: &Path, filename: &str) -> Option<PathBuf> {
    let raw = filename.trim().replace('\\', "/");
    if raw.is_empty() || !fio_format::user_files::inside(&raw) {
        return None;
    }
    let root = std::fs::canonicalize(root).ok()?;
    // The user's own (`user_files`), then the project's.
    let user = fio_format::user_files::dir(&root);
    user.into_iter().chain([root]).find_map(|root| {
        let dir = std::fs::canonicalize(root.join("cutscenes"))
            .unwrap_or_else(|_| root.join("cutscenes"));
        let candidate =
            std::fs::canonicalize(fio_format::user_files::in_project(&root, &raw)).ok()?;
        (candidate.starts_with(&dir) && candidate.is_file()).then_some(candidate)
    })
}

/// `_load_cutscene_file`: the document, when it is a dict with a `camera`
/// list. The played package's cutscenes come before the project's.
pub fn load_cutscene_file(root: &Path, filename: &str) -> Option<Map> {
    read_cutscene_file(root, filename).ok()
}

/// [`load_cutscene_file`], or what the console says is wrong with it.
fn read_cutscene_file(root: &Path, filename: &str) -> Result<Map, String> {
    let bad = |e: String| format!("FAILED: '{filename}' could not be loaded: {e}");
    let doc = match fio_format::package_session::cutscene(root, filename) {
        Some(doc) => doc,
        None => {
            let path = cutscene_file_path(root, filename)
                .ok_or_else(|| format!("FAILED: '{filename}' not found or outside cutscenes/"))?;
            let bytes = std::fs::read(path).map_err(|e| bad(e.to_string()))?;
            fio_json::parse_bytes(&bytes).map_err(|e| bad(e.to_string()))?
        }
    };
    match doc {
        Value::Object(m) if m.get("camera").is_some_and(|c| c.as_array().is_some()) => Ok(m),
        _ => Err(format!(
            "FAILED: '{filename}' is invalid (camera keyframes missing)"
        )),
    }
}

fn sorted_keys(rows: Option<&Value>, radians: bool) -> Vec<Key> {
    let mut keys: Vec<Key> = rows
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_object)
                .map(|m| Key::parse(m, radians))
                .collect()
        })
        .unwrap_or_default();
    // Python's list.sort is stable, as is this.
    keys.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    keys
}

/// `_start_json_cutscene`'s spawning of the actor `aid` from its
/// `definition` (`type`, `pos`, `yaw`, `properties`).
fn spawn_actor(
    cx: &mut Cx<'_>,
    io: &mut dyn CutsceneIo,
    aid: &str,
    definition: &Map,
) -> Option<Handle> {
    let mut type_name = text(definition, "type");
    if type_name.is_empty() {
        type_name = "monster".to_string();
    }
    let mut props = definition
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    props.insert("id", Value::Str(aid.into()));
    props.insert("_cutscene_runtime", Value::Bool(true));
    props.insert("_cutscene_temporary", Value::Bool(true));
    let pos = vec3(definition.get("pos")).unwrap_or([0.0; 3]);
    let h = io.spawn_actor(cx, &type_name, pos, props)?;
    set_actor_yaw(cx, h, number(definition.get("yaw"), 0.0));
    Some(h)
}

impl CutsceneRuntime {
    /// `bool(cutscene_runtime.state)`: player input and gameplay are frozen.
    /// Whether the players are seen in the cutscene playing: its LogicCamera's
    /// [`SHOW_PLAYER`], on unless it is turned off.
    pub fn shows_players(&self, world: &World) -> bool {
        let camera = self.state.as_ref().map(|s| s.entity).or(self.views.camera());
        let camera = camera.and_then(|c| world.things.row(c));
        camera.is_none_or(|r| crate::hud::switched_on(&world.things.props[r], SHOW_PLAYER))
    }

    pub fn active(&self) -> bool {
        self.state.is_some()
    }

    /// The players see through a LogicCamera, playing or still.
    pub fn takes_view(&self) -> bool {
        self.active() || self.views.camera().is_some()
    }

    /// Where that LogicCamera is.
    pub fn camera_at(&self) -> Option<[f64; 3]> {
        match &self.state {
            Some(s) => s.cam_pos,
            None => self.views.at,
        }
    }

    /// `consume_cinematic_messages()`.
    pub fn consume_messages(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.messages)
    }

    /// `visible_images`: `(event, opacity)` of the images that show now, for
    /// the Play view. (It asks for an image's file as the cutscene starts,
    /// and leaves out one it cannot read.)
    pub fn visible_images(&self) -> impl Iterator<Item = (&ImageEvent, f64)> {
        let running = self.state.as_ref().and_then(|s| match &s.track {
            Track::Json(j) => Some((j, s.elapsed)),
            Track::Path(_) => None,
        });
        running.into_iter().flat_map(|(j, elapsed)| {
            j.images
                .iter()
                .map(move |e| (e, fio_geometry::py::py_round(e.opacity(elapsed), 4)))
                .filter(|(_, alpha)| *alpha > 0.0)
        })
    }

    /// Which run of a cutscene is on, and the images it will show.
    pub fn images(&self) -> Option<(u64, &[ImageEvent])> {
        let s = self.state.as_ref()?;
        match &s.track {
            Track::Json(j) => Some((s.serial, &j.images)),
            Track::Path(_) => None,
        }
    }

    fn is_current(&self, serial: u64) -> bool {
        self.state.as_ref().is_some_and(|s| s.serial == serial)
    }

    /// The LogicCamera inputs (`register_input_handler('logic_camera', ...)`),
    /// by lower-case input name. Returns whether the input is one of them.
    pub fn handle_input(
        &mut self,
        cx: &mut Cx<'_>,
        io: &mut dyn CutsceneIo,
        entity: Handle,
        input_lower: &str,
        param: &str,
    ) -> bool {
        match input_lower {
            "start" => self.camera_start(cx, io, entity),
            "stop" => self.camera_stop(cx, io),
            "pause" => {
                if let Some(s) = self.state.as_mut() {
                    s.paused = true;
                }
            }
            "resume" => {
                if let Some(s) = self.state.as_mut() {
                    s.paused = false;
                }
            }
            "setspeed" => {
                // `max(1.0, _finite(param))`; a JSON cutscene's state takes
                // the key too, unused.
                if let Some(CutsceneState {
                    track: Track::Path(p),
                    ..
                }) = self.state.as_mut()
                {
                    if let Some(v) =
                        fio_logic::pystr::py_float_parse(param).filter(|v| v.is_finite())
                    {
                        p.speed = v.max(1.0);
                    }
                }
            }
            "lookat" => self.camera_look_at(cx, io, entity, param),
            "showview" => {
                let seconds = fio_logic::pystr::py_float_parse(param);
                self.views.show(entity, seconds);
            }
            // (Another camera's view stays.)
            "endview" if self.views.camera() == Some(entity) => self.views.hide(),
            "endview" => {}
            _ => return false,
        }
        true
    }

    /// `camera_stop`.
    pub fn camera_stop(&mut self, cx: &mut Cx<'_>, io: &mut dyn CutsceneIo) {
        if matches!(
            self.state,
            Some(CutsceneState {
                track: Track::Json(_),
                ..
            })
        ) {
            self.finish_json(cx, io, false);
        } else {
            self.state = None;
        }
    }

    /// `camera_look_at`.
    fn camera_look_at(
        &mut self,
        cx: &mut Cx<'_>,
        io: &mut dyn CutsceneIo,
        entity: Handle,
        param: &str,
    ) {
        let name = thing_props(cx.world, entity).map_or_else(String::new, |p| text(p, "name"));
        let mut say = |what: &str| io.log("IO", &format!("LogicCamera '{name}': {what}"));
        let Some(cs) = self.state.as_mut().filter(|s| s.entity == entity) else {
            return say("LookAt ignored because the camera is not active.");
        };
        let target_ref = param.trim();
        if target_ref.is_empty() {
            return say("LookAt requires a target name or UUID.");
        }
        let Some(target) = cx
            .index
            .find_by_id(cx.world, target_ref)
            .or_else(|| cx.index.find_by_name(target_ref))
            .and_then(|e| cx.index.object(e))
            .filter(|&o| entity_pos(cx, o).is_some())
        else {
            return say(&format!(
                "LookAt target '{target_ref}' not found or has no position."
            ));
        };
        let return_time =
            match thing_props(cx.world, entity).and_then(|p| p.get("lookat_return_time")) {
                None => 5.0,
                Some(v) => py_float_of(v).map_or(5.0, |f| f.max(0.0)),
            };
        if let Track::Path(p) = &mut cs.track {
            p.lookat_target = Some(target);
            p.lookat_return_remaining = (return_time != 0.0).then_some(return_time);
        }
        let long = match return_time {
            0.0 => "indefinitely".to_string(),
            t => format!("for {}s", crate::sky_cycle::py_g(t)),
        };
        say(&format!("focusing on '{target_ref}' {long}"));
    }

    /// `camera_start(entity, param, logic)`.
    pub fn camera_start(&mut self, cx: &mut Cx<'_>, io: &mut dyn CutsceneIo, entity: Handle) {
        if matches!(
            self.state,
            Some(CutsceneState {
                track: Track::Json(_),
                ..
            })
        ) {
            self.finish_json(cx, io, false);
        }
        let Some(props) = thing_props(cx.world, entity) else {
            return;
        };
        let file = text(props, "cutscene_file").trim().to_string();
        if !file.is_empty() {
            let mut data = match read_cutscene_file(cx.root, &file) {
                Ok(data) => data,
                Err(why) => return io.log("Cutscene", &why),
            };
            // Images only from the project's assets/ folder: the rest are
            // dropped here, at load.
            if let Some(Value::Array(events)) = data.get("events") {
                let is_image = |e: &Value| e.get("type").and_then(Value::as_str) == Some("image");
                if events.iter().any(is_image) {
                    let rows: Vec<Map> = events
                        .iter()
                        .filter_map(Value::as_object)
                        .cloned()
                        .collect();
                    let mut assets = crate::assets::Assets::new(cx.root);
                    let warn = &mut |m: String| io.log("Cutscene", &format!("WARNING: {m}"));
                    let kept =
                        filter_image_events(&rows, cx.root, &mut |p| assets.exists(p), &file, warn);
                    let kept = kept.into_iter().map(Value::Object).collect();
                    data.insert("events", Value::Array(kept));
                }
            }
            self.start_json(cx, io, entity, &file, &data);
        } else {
            let target = props
                .get("path_target")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let Some(node) = cx.index.find_path_node(cx.world, &target) else {
                let name = text(props, "name");
                return io.log(
                    "IO",
                    &format!(
                        "LogicCamera '{name}': path_target '{target}' not found — aborting start."
                    ),
                );
            };
            let origin = cx
                .world
                .things
                .row(node)
                .map(|r| cx.world.things.pos[r].to_array())
                .unwrap_or([0.0; 3]);
            let speed = props.get("speed").and_then(py_float_of).unwrap_or(200.0);
            let fov = props
                .get("fov_override")
                .and_then(py_float_of)
                .unwrap_or(0.0);
            let look_ahead = props.get("look_ahead").is_none_or(Value::truthy);
            let mut io_events: Vec<IoEvent> = props
                .get("cutscene_io_events")
                .and_then(Value::as_array)
                .map(|a| a.as_slice())
                .unwrap_or(&[])
                .iter()
                .filter_map(Value::as_object)
                .filter(|e| e.get("type").and_then(Value::as_str) == Some("io"))
                .filter_map(|e| {
                    let time = py_float_of(e.get("time").unwrap_or(&Value::Float(0.0)))?.max(0.0);
                    let mut ev = IoEvent::parse(e);
                    ev.time = time;
                    let direct = (!ev.target_id.is_empty() || !ev.target_name.is_empty())
                        && !ev.input.is_empty();
                    let legacy = (!ev.source_id.is_empty() || !ev.source_name.is_empty())
                        && !ev.output.is_empty();
                    if direct {
                        ev.source_id.clear();
                        ev.source_name.clear();
                        ev.output.clear();
                    } else if legacy {
                        ev.target_id.clear();
                        ev.target_name.clear();
                        ev.input.clear();
                    }
                    (direct || legacy).then_some(ev)
                })
                .collect();
            io_events.sort_by(|a, b| {
                a.time
                    .partial_cmp(&b.time)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            self.serial += 1;
            self.state = Some(CutsceneState {
                serial: self.serial,
                paused: false,
                entity,
                track: Track::Path(PathCutscene {
                    current_node: target,
                    lerp_t: 0.0,
                    origin,
                    speed,
                    look_ahead,
                    lookat_target: None,
                    lookat_return_remaining: None,
                    look_initialized: false,
                    seen: None,
                }),
                elapsed: 0.0,
                cam_pos: None,
                cam_angle: None,
                cam_pitch: None,
                fov: (fov > 0.0).then_some(fov),
                aimed: true,
                was: None,
                io_events,
                next_io_event: 0,
            });
        }
        io.fire_output(self, cx, entity, "OnStart", None);
        self.fire_io_events(cx, io);
    }

    /// `_start_json_cutscene(entity, filename, data)`.
    pub fn start_json(
        &mut self,
        cx: &mut Cx<'_>,
        io: &mut dyn CutsceneIo,
        entity: Handle,
        filename: &str,
        data: &Map,
    ) {
        match self.state {
            Some(CutsceneState {
                track: Track::Json(_),
                ..
            }) => self.finish_json(cx, io, false),
            _ => self.state = None,
        }
        let tracks = data.get("actor_tracks").and_then(Value::as_object);
        let mut actors: Vec<Actor> = Vec::new();
        let mut spawned: Vec<Handle> = Vec::new();
        for row in data
            .get("actors")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or(&[])
        {
            let Some(row) = row.as_object() else { continue };
            let aid = text(row, "id");
            if aid.is_empty() {
                continue;
            }
            let thing = match find_thing(cx.index, cx.world, &aid) {
                Some(thing) => thing,
                None => {
                    let definition = row
                        .get("definition")
                        .and_then(Value::as_object)
                        .filter(|_| row.get("spawn").is_some_and(Value::truthy));
                    let Some(definition) = definition else {
                        io.log(
                            "IO",
                            &format!(
                                "LogicCamera: actor '{aid}' is not present; its track will be ignored"
                            ),
                        );
                        continue;
                    };
                    let Some(thing) = spawn_actor(cx, io, &aid, definition) else {
                        continue;
                    };
                    spawned.push(thing);
                    thing
                }
            };
            let r = cx.world.things.row(thing).expect("indexed thing");
            let snapshot = Actor {
                thing,
                pos: cx.world.things.pos[r].to_array(),
                yaw: actor_yaw(cx.world, thing),
                disabled: cx.world.things.props[r].get("disabled").cloned(),
                track: tracks
                    .and_then(|t| t.get(&aid))
                    .filter(|rows| rows.as_array().is_some())
                    .map(|rows| sorted_keys(Some(rows), false))
                    .unwrap_or_default(),
                id: aid,
            };
            set_prop(cx, thing, "_cutscene_runtime", Some(Value::Bool(true)), 0);
            set_prop(
                cx,
                thing,
                "disabled",
                Some(Value::Bool(true)),
                STATE | VISIBILITY,
            );
            // A dict: a repeated id replaces the earlier entry in place.
            match actors.iter_mut().find(|a| a.id == snapshot.id) {
                Some(slot) => *slot = snapshot,
                None => actors.push(snapshot),
            }
        }
        if !spawned.is_empty() {
            cx.index.rebuild(cx.world);
        }
        let camera = sorted_keys(data.get("camera"), true);
        let mut events: Vec<&Map> = data
            .get("events")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_object).collect())
            .unwrap_or_default();
        let when = |e: &Map| number(e.get("time"), 0.0);
        events.sort_by(|a, b| {
            when(a)
                .partial_cmp(&when(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut duration = 0.0f64;
        for k in &camera {
            duration = duration.max(k.time);
        }
        // Python walks every authored track, an absent actor's included.
        for rows in tracks
            .map(|t| t.values().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            for k in sorted_keys(Some(rows), false) {
                duration = duration.max(k.time);
            }
        }
        let kind = |e: &Map| {
            e.get("type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        for e in &events {
            duration = duration.max(when(e));
            if matches!(kind(e).as_str(), "fight" | "image") {
                duration = duration.max(when(e) + number(e.get("duration"), 0.0).max(0.0));
            }
        }
        if !camera.is_empty() && duration <= 0.0 {
            duration = 1e-6;
        }
        let settings = data.get("settings").and_then(Value::as_object);
        let restore_actors = match settings.and_then(|s| s.get("restore_actors")) {
            Some(v) => v.truthy(),
            None => thing_props(cx.world, entity)
                .and_then(|p| p.get("cutscene_restore_actors"))
                .is_none_or(Value::truthy),
        };
        let first = camera.first().cloned();
        self.serial += 1;
        self.state = Some(CutsceneState {
            serial: self.serial,
            paused: false,
            entity,
            elapsed: 0.0,
            cam_pos: first.as_ref().map(|k| k.pos.unwrap_or([0.0; 3])),
            cam_angle: first.as_ref().map(|k| k.yaw),
            cam_pitch: first.as_ref().map(|k| k.pitch),
            fov: first.as_ref().map(|k| k.fov.min(179.0).max(1.0)),
            aimed: false,
            was: None,
            io_events: events
                .iter()
                .filter(|e| kind(e) == "io")
                .map(|e| IoEvent::parse(e))
                .collect(),
            next_io_event: 0,
            track: Track::Json(JsonCutscene {
                file: filename.to_string(),
                camera,
                actors,
                restore_actors,
                duration,
                messages: events
                    .iter()
                    .filter(|e| kind(e) == "message")
                    .map(|e| {
                        let body: String = text(e, "text").trim().chars().take(50).collect();
                        let line = match e.get("line") {
                            Some(v) if v.truthy() => fio_logic::pystr::py_str(v),
                            _ => "message".to_string(),
                        }
                        .trim()
                        .to_lowercase();
                        let line = if matches!(line.as_str(), "message" | "message2" | "message3") {
                            line
                        } else {
                            "message".into()
                        };
                        (
                            e.get("time").and_then(py_float_of).unwrap_or(0.0),
                            line,
                            body,
                        )
                    })
                    .collect(),
                next_message: 0,
                spawned,
                images: events
                    .iter()
                    .filter(|e| kind(e) == "image")
                    .map(|e| ImageEvent::of(e))
                    .collect(),
                fights: events
                    .iter()
                    .filter(|e| kind(e) == "fight")
                    .map(|e| Fight::parse(e))
                    .collect(),
                next_fight: 0,
                waiting: Vec::new(),
                fighting: Vec::new(),
            }),
        });
    }

    /// `_finish_json_cutscene(cs, fire_finished)`.
    fn finish_json(&mut self, cx: &mut Cx<'_>, io: &mut dyn CutsceneIo, fire_finished: bool) {
        let Some(mut cs) = self.state.take() else {
            return;
        };
        if let Track::Json(json) = &mut cs.track {
            fights::restore_all(cx, json);
            for a in &json.actors {
                if cx.world.things.row(a.thing).is_none() {
                    continue;
                }
                if json.restore_actors {
                    cx.log
                        .set_thing_pos(cx.world, a.thing, DVec3::from_array(a.pos), true);
                    set_actor_yaw(cx, a.thing, a.yaw);
                }
                set_prop(
                    cx,
                    a.thing,
                    "disabled",
                    a.disabled.clone(),
                    STATE | VISIBILITY,
                );
                set_prop(cx, a.thing, "_cutscene_runtime", None, 0);
            }
            if !json.spawned.is_empty() {
                io.remove_actors(cx, &json.spawned);
            }
        }
        if fire_finished {
            io.fire_output(self, cx, cs.entity, "OnFinished", None);
        }
    }

    /// `_fire_cinematic_io_events()`: `false` when an event stopped or
    /// replaced this cutscene.
    fn fire_io_events(&mut self, cx: &mut Cx<'_>, io: &mut dyn CutsceneIo) -> bool {
        let Some(serial) = self.state.as_ref().map(|s| s.serial) else {
            return false;
        };
        loop {
            let cs = self.state.as_mut().expect("current");
            let Some(event) = cs
                .io_events
                .get(cs.next_io_event)
                .filter(|e| e.time <= cs.elapsed + 1e-9)
                .cloned()
            else {
                return true;
            };
            cs.next_io_event += 1;
            self.nodes = None;
            if !event.target_name.is_empty()
                || !event.target_id.is_empty()
                || !event.input.is_empty()
            {
                let mut name = event.target_name.clone();
                if name.is_empty() && !event.target_id.is_empty() {
                    // `find_entity_by_id`: a brush or a thing.
                    name = cx
                        .index
                        .find_by_id(cx.world, &event.target_id)
                        .and_then(|e| cx.index.props(cx.world, e))
                        .map(|p| text(p, "name"))
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| event.target_id.clone());
                }
                if !name.is_empty() && !event.input.is_empty() {
                    io.execute_input(
                        self,
                        cx,
                        &name,
                        &event.input,
                        event.parameter.as_ref(),
                        &event.target_id,
                    );
                }
            } else {
                let source = (!event.source_id.is_empty())
                    .then(|| cx.index.find_by_id(cx.world, &event.source_id))
                    .flatten()
                    .or_else(|| cx.index.find_by_name(&event.source_name));
                if let (Some(source), false) = (source, event.output.is_empty()) {
                    io.fire_entity_output(
                        self,
                        cx,
                        source,
                        &event.output,
                        event.parameter.as_ref(),
                    );
                }
            }
            if !self.is_current(serial) {
                return false;
            }
        }
    }

    /// `_update_cinematic_camera(delta)`: one tick of the running cutscene.
    pub fn update(&mut self, cx: &mut Cx<'_>, io: &mut dyn CutsceneIo, delta: f64) {
        if let Some(cs) = &mut self.state {
            cs.was = cs.shot();
        }
        let Some(cs) = self.state.as_mut().filter(|s| !s.paused) else {
            return;
        };
        cs.elapsed += delta.max(0.0);
        match cs.track {
            Track::Json(_) => self.update_json(cx, io),
            Track::Path(_) => self.update_path(cx, io, delta),
        }
    }

    /// `_update_json_cutscene`.
    fn update_json(&mut self, cx: &mut Cx<'_>, io: &mut dyn CutsceneIo) {
        let cs = self.state.as_mut().expect("running");
        let elapsed = cs.elapsed;
        let Track::Json(json) = &mut cs.track else {
            return;
        };
        if let Some(frame) = sample(&json.camera, elapsed, None) {
            let pos = frame.pos.unwrap_or([0.0; 3]);
            cs.cam_pos = Some(pos);
            cs.cam_angle = Some(frame.yaw);
            cs.aimed = false;
            cs.cam_pitch = Some(frame.pitch);
            cs.fov = Some(frame.fov.min(179.0).max(1.0));
            if let Some(target_id) = frame.look_at {
                let target = json
                    .actors
                    .iter()
                    .find(|a| a.id == target_id)
                    .map(|a| a.thing)
                    .or_else(|| find_thing(cx.index, cx.world, target_id));
                if let Some(t) = target
                    .and_then(|h| cx.world.things.row(h))
                    .map(|r| cx.world.things.pos[r])
                {
                    let diff = [t.x - pos[0], t.y - pos[1], t.z - pos[2]];
                    let dist = norm3(diff);
                    if dist > 0.01 {
                        cs.cam_angle = Some(det::atan2(diff[0], diff[2]));
                        cs.aimed = true;
                        cs.cam_pitch = Some(det::asin((diff[1] / dist).clamp(-1.0, 1.0)));
                    }
                }
            }
        }
        fights::update(cx, json, elapsed);
        for k in 0..json.actors.len() {
            let a = &json.actors[k];
            let thing = a.thing;
            let Some(frame) = sample(&a.track, elapsed, Some((a.pos, a.yaw))).filter(|f| !f.before)
            else {
                continue;
            };
            let yaw = frame.yaw;
            if let Some(pos) = frame.pos {
                cx.log
                    .set_thing_pos(cx.world, thing, DVec3::from_array(pos), true);
            }
            set_actor_yaw(cx, thing, yaw);
            self.moved_actors.push(thing);
        }
        while let Some((_, line, body)) = json
            .messages
            .get(json.next_message)
            .filter(|m| m.0 <= elapsed + 1e-9)
        {
            if !body.is_empty() {
                self.messages.push((line.clone(), body.clone()));
            }
            json.next_message += 1;
        }
        let duration = json.duration;
        if !self.fire_io_events(cx, io) {
            return;
        }
        if elapsed >= duration {
            self.finish_json(cx, io, true);
        }
    }

    /// `_update_cinematic_camera`'s legacy PathNode branch.
    fn update_path(&mut self, cx: &mut Cx<'_>, io: &mut dyn CutsceneIo, delta: f64) {
        if !self.fire_io_events(cx, io) {
            return;
        }
        let cs = self.state.as_mut().expect("running");
        let (serial, entity) = (cs.serial, cs.entity);
        let Track::Path(p) = &mut cs.track else {
            return;
        };
        let node_pos = |cx: &Cx<'_>, h: Handle| {
            cx.world
                .things
                .row(h)
                .map(|r| cx.world.things.pos[r].to_array())
        };
        let next_of = |cx: &Cx<'_>, h: Handle| {
            thing_props(cx.world, h)
                .map(|p| text(p, "next_node").trim().to_string())
                .unwrap_or_default()
        };
        // (Looked up again when a PathNode may have changed.)
        let read = || {
            let node = cx.index.find_path_node(cx.world, &p.current_node)?;
            let next = next_of(cx, node);
            let found = cx.index.find_path_node(cx.world, &next);
            Some(Leg {
                node,
                target: node_pos(cx, node).unwrap_or([0.0; 3]),
                next_pos: found.and_then(|h| node_pos(cx, h)),
                next,
            })
        };
        let kept = p.seen.take().filter(|(v, _)| Some(*v) == self.nodes);
        let Some(leg) = kept.map(|(_, leg)| leg).or_else(read) else {
            io.log(
                "IO",
                &format!(
                    "CinematicCamera: node '{}' not found — aborting",
                    p.current_node
                ),
            );
            self.state = None;
            io.fire_output(self, cx, entity, "OnFinished", None);
            return;
        };
        p.seen = self.nodes.map(|v| (v, leg.clone()));
        let (node, target) = (leg.node, leg.target);
        let origin = p.origin;
        let seg = [
            target[0] - origin[0],
            target[1] - origin[1],
            target[2] - origin[2],
        ];
        let seg_len = norm3(seg);
        if seg_len < 1.0 {
            p.lerp_t = 1.0;
        } else {
            p.lerp_t += (p.speed * delta) / seg_len;
        }
        let t = p.lerp_t.min(1.0);
        let current = [
            origin[0] + seg[0] * t,
            origin[1] + seg[1] * t,
            origin[2] + seg[2] * t,
        ];
        cs.cam_pos = Some(current);
        let next_name = leg.next;
        let ahead = leg.next_pos.filter(|_| p.look_ahead);
        let path_look = ahead.unwrap_or(target);
        let mut look = path_look;
        if let Some(focus) = p.lookat_target {
            match entity_pos(cx, focus) {
                Some(pos) => look = pos,
                None => {
                    p.lookat_target = None;
                    p.lookat_return_remaining = None;
                }
            }
        }
        if p.lookat_target.is_some() {
            if let Some(remaining) = p.lookat_return_remaining {
                let remaining = remaining - delta.max(0.0);
                if remaining <= 0.0 {
                    p.lookat_target = None;
                    p.lookat_return_remaining = None;
                    look = path_look;
                } else {
                    p.lookat_return_remaining = Some(remaining);
                }
            }
        }
        let diff = [
            look[0] - current[0],
            look[1] - current[1],
            look[2] - current[2],
        ];
        let dist = norm3(diff);
        if dist > 0.01 {
            let desired_angle = det::atan2(diff[0], diff[2]);
            let desired_pitch = det::asin((diff[1] / dist).clamp(-1.0, 1.0));
            if !p.look_initialized {
                cs.cam_angle = Some(desired_angle);
                cs.cam_pitch = Some(desired_pitch);
                p.look_initialized = true;
            } else {
                let alpha = 1.0 - det::exp(-8.0 * delta.max(0.0));
                let angle = cs.cam_angle.unwrap_or(desired_angle);
                let step = py_mod(desired_angle - angle + PI, 2.0 * PI) - PI;
                cs.cam_angle = Some(angle + step * alpha);
                let pitch = cs.cam_pitch.unwrap_or(desired_pitch);
                cs.cam_pitch = Some(pitch + (desired_pitch - pitch) * alpha);
            }
        }
        if p.lerp_t >= 1.0 {
            io.fire_output(self, cx, node, "OnCameraArrived", None);
            io.fire_output(self, cx, entity, "OnReachNode", None);
            if !self.is_current(serial) {
                return;
            }
            let cs = self.state.as_mut().expect("current");
            let Track::Path(p) = &mut cs.track else {
                return;
            };
            if !next_name.is_empty() {
                p.origin = target;
                p.current_node = next_name;
                p.seen = None;
                p.lerp_t = 0.0;
            } else {
                self.state = None;
                io.fire_output(self, cx, entity, "OnFinished", None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(time: f64, x: f64, yaw: f64) -> Key {
        Key {
            time,
            pos: Some([x, 0.0, 0.0]),
            yaw,
            pitch: 0.0,
            fov: 90.0,
            teleport: false,
            look_at: None,
        }
    }

    /// tests/engine/test_cutscene_runtime.py: sampling between keyframes is
    /// linear, clamps at the ends and cuts at a teleport.
    #[test]
    fn sample_interpolates_clamps_and_teleports() {
        let rows = [key(0.0, 0.0, 0.0), key(2.0, 10.0, 1.0)];
        let s = sample(&rows, 1.0, None).unwrap();
        assert_eq!((s.pos, s.yaw), (Some([5.0, 0.0, 0.0]), 0.5));
        assert_eq!(
            sample(&rows, 5.0, None).unwrap().pos,
            Some([10.0, 0.0, 0.0])
        );
        // At or before the first key with no left frame: the right frame.
        assert_eq!(sample(&rows, 0.0, None).unwrap().pos, Some([0.0, 0.0, 0.0]));
        // An actor before its first key holds its initial pose.
        let late = [key(1.0, 4.0, 0.0)];
        let s = sample(&late, 0.5, Some(([7.0, 8.0, 9.0], 0.25))).unwrap();
        assert!(s.before && s.pos == Some([7.0, 8.0, 9.0]) && s.yaw == 0.25);
        let mut cut = [key(0.0, 0.0, 0.0), key(2.0, 10.0, 1.0)];
        cut[1].teleport = true;
        assert_eq!(sample(&cut, 1.9, None).unwrap().pos, Some([0.0, 0.0, 0.0]));
        assert_eq!(sample(&cut, 2.0, None).unwrap().pos, Some([10.0, 0.0, 0.0]));
        assert!(sample(&[], 1.0, None).is_none());
    }

    #[test]
    fn lerp_angle_takes_the_short_way() {
        let a = lerp_angle(3.0, -3.0, 0.5);
        assert!((a - PI).abs() < 0.2, "{a}");
        assert_eq!(py_mod(-1.0, 3.0), 2.0);
        assert_eq!(py_mod(4.0, 3.0), 1.0);
    }

    #[test]
    fn number_and_vec3_fall_back_like_python() {
        assert_eq!(number(Some(&Value::Str("2.5".into())), 0.0), 2.5);
        assert_eq!(number(Some(&Value::Str("x".into())), 7.0), 7.0);
        assert_eq!(number(Some(&Value::Float(f64::NAN)), 7.0), 7.0);
        assert_eq!(number(None, 90.0), 90.0);
        assert!(vec3(Some(&Value::Array(vec![Value::Int(1), Value::Int(2)]))).is_none());
        assert_eq!(
            vec3(Some(&Value::vec3([1.0, 2.0, 3.0]))),
            Some([1.0, 2.0, 3.0])
        );
    }

    /// Stop, and a save, in the middle of a cutscene with spawned actors and
    /// a fight on (the scene `fio-diff` plays against Python): the world is
    /// the authored one again, and the save has no actor of the cutscene's.
    #[test]
    fn stop_and_a_save_during_a_fight_keep_no_actor() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/diff");
        let bytes = std::fs::read(root.join("maps/monsters_cutscene.json")).unwrap();
        let doc = fio_json::parse_bytes(&bytes).unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let before = world.to_level();
        let mut s = crate::PlaySession::start_in(&mut world, &root).unwrap();
        s.fire_input(&mut world, "Cam", "Start", "");
        for _ in 0..150 {
            s.step(&mut world, &Default::default());
            s.step_monster_ai(&mut world);
        }
        let things = |level: &Value| level.get("things").unwrap().as_array().unwrap().len();
        assert_eq!(world.things.len(), things(&before) + 2);
        let Track::Json(json) = &s.cutscene.state.as_ref().unwrap().track else {
            panic!("a JSON cutscene");
        };
        assert_eq!(json.fighting.len(), 2);
        let save = s.capture_save(&world, "maps/monsters_cutscene.json", "now");
        let save = fio_json::dumps_compact(&Value::Object(save));
        assert!(save.contains("Bystander") && !save.contains("Extra") && !save.contains("Spot"));
        s.stop(&mut world);
        assert_eq!(world.to_level(), before);
    }

    /// The shipped showcase cutscene: 20 seconds, 1200 ticks of 1/60.
    #[test]
    fn showcase_cutscene_runs_twenty_seconds() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Some(data) = load_cutscene_file(&root, "cutscenes/showcase.json") else {
            return;
        };
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[],"things":[{"type":"logic_camera","pos":[0,0,0],"properties":{"name":"cam","id":"c"}}]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let mut index = EntityIndex::default();
        index.rebuild(&world);
        let mut log = WriteLog::default();
        let cam = world.things.handle(0);
        let mut rt = CutsceneRuntime::default();
        let mut cx = Cx {
            world: &mut world,
            index: &mut index,
            log: &mut log,
            root: &root,
        };
        rt.start_json(&mut cx, &mut NoIo, cam, "cutscenes/showcase.json", &data);
        let mut ticks = 0;
        while rt.active() {
            rt.update(&mut cx, &mut NoIo, 1.0 / 60.0);
            ticks += 1;
            assert!(ticks < 5000);
        }
        // Python: sum of 1200 deltas of 1/60 first reaches >= 20.0 here.
        let mut e = 0.0f64;
        let mut want = 0;
        while e < 20.0 {
            e += 1.0 / 60.0;
            want += 1;
        }
        assert_eq!(ticks, want);
        assert_eq!(rt.consume_messages().len(), 3);
        // Outside cutscenes/ is refused.
        assert!(load_cutscene_file(&root, "maps/_SHOWCASE.json").is_none());
    }
}

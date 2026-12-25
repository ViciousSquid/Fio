//! Movers and doors in Play: their runtime state, advanced per tick.
//!
//! Python reference: `engine/mover_table.py` (`MoverTable`, `LinearMovers`,
//! `Doors`: `_one`, `_walk_rows`, `give_way`, `_swing_pose`, `_publish_row`,
//! `sync`, `position_of`, `move_to`, `restore_placement`) and
//! `engine/logic_movers.py` (`LogicMovers`: `_init_movers`, `_init_doors`,
//! `_trigger_door_open`, `aim_door_swing`, `_open_for_monsters`,
//! `_update_mover_path`).
//!
//! # What is reproduced
//!
//! Python advances the rows with a vectorised *plan* that it documents (and
//! tests) as bit-identical to its own per-row walk, `_one`, taken in list
//! order with I/O fired synchronously. This module implements that walk:
//! one row at a time, in brush order, each output delivered in place, so an
//! input it reaches changes a later row on this tick and an earlier row on
//! the next. Arithmetic is the walk's, in its order, in `f64`.
//!
//! # Where a moving brush's placement lives (for readers)
//!
//! Nothing is written into the brush record: `pos` stays the authored
//! placement, exactly as in Python's unified brush model. The runtime
//! transform of a displaced or turned brush is published by this table:
//!
//! * [`MoverTable::runtime`] (the [`fio_physics::MoverRuntime`] impl) is
//!   Python's `MoverTable.runtime_of(brush)`: `(centre, axis, angle°)`, or
//!   `None` for a row standing where it was authored, unturned. This is
//!   what Python's render table derives a mover's `bounds` and `rot` from
//!   (`_aabb_runtime` -> `constants.mover_box`), and what collision reads.
//! * [`MoverTable::generation`] moves on with every publication
//!   (`brush_placement.runtime_generation`).
//! * [`MoverTable::take_moved`] lists the brushes whose transform was
//!   published since the last call (Python's `_marked_rows`), so a render
//!   table rewrites only those rows.
//! * [`MoverTable::position_of`] is the centre now (`position_of`); a
//!   mover's spin is [`MoverRow::rot_angle`] about [`MoverRow::rot_axis`], a
//!   swinging door's turn is [`DoorRow::swing_now`] degrees about +Y.
//!
//! # Cost
//!
//! Only rows that can move cost anything in a tick: the table keeps sorted
//! lists of the *live* doors (not closed-at-rest) and the *active* movers
//! (`start_on`, not `move_once`), maintained where state changes, so a map
//! of thousands of idle doors walks none of them. A row whose tick left it as
//! it was leaves its list too (a stopped door, a mover with nowhere to go),
//! until something writes it. The walk allocates nothing. Brush parameters
//! are copied into the rows at Play start and re-read only for rows the brush
//! journal names ([`MoverTable::resync`]). Who goes with a mover (groups,
//! parented lights and decals) is told when it has moved
//! ([`MoverTable::take_moved_since`]), the
//! door sounds are of the doors whose state changed
//! ([`MoverTable::take_recoded`]), and the use key's doors are found by cell
//! ([`MoverTable::doors_near`]).
//!
//! # Rust only: doors at an angle
//!
//! * `door_direction` may be a way of its own, `[x, y, z]`, as well as a name.
//! * A door whose brush has planes that stand at an angle is measured by its
//!   own sides, not by the world box round it ([`hang_of`]): a swinging one
//!   hangs on its true edge (`door_hinge` `min` is the end of its length with
//!   the lower x, or the lower z where it runs more along z), and either kind
//!   waits only for a player who is in the way of the leaf itself.
//!
//! # Not ported
//!
//! * Parked rows (`PARKED_HIDDEN_KEY`; the BigWorld streaming plugin's
//!   closed-form catch-up `_after`/`settle`) -- every row is walked.
//! * `resync` briefly resetting a swung door's `turned` half-extents until
//!   its next tick (a Python cache artefact between an input and the next
//!   door tick): readers here derive the turned box from the transform.

use fio_math::det;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use fio_geometry::brush::Solver;
use fio_geometry::placement::{authored_box, shape_convex, turned_half_now, world_bounds, Runtime};
use fio_geometry::py::{py_float, py_str};
use fio_json::{Map, Value};
use fio_physics::MoverRuntime;
use fio_world::{Handle, World};

/// Door state codes (`mover_table.CLOSED` ...).
pub const CLOSED: u8 = 0;
pub const OPENING: u8 = 1;
pub const OPEN: u8 = 2;
pub const CLOSING: u8 = 3;
pub const STOPPED: u8 = 4;
/// Any unrecognised state string.
pub const OTHER: u8 = 5;

/// `Doors.TOUCH`.
pub const TOUCH: f64 = 0.01;
/// `MONSTER_DOOR_REQUESTS`.
pub const MONSTER_DOOR_REQUESTS: usize = 256;
/// `SWING_ANGLE_RANGE`.
pub const SWING_ANGLE_RANGE: (f64, f64) = (1.0, 180.0);

/// `_DOOR_CODES[name]`, `OTHER` for anything else.
pub fn door_code(name: &str) -> u8 {
    match name {
        "closed" => CLOSED,
        "opening" => OPENING,
        "open" => OPEN,
        "closing" => CLOSING,
        "stopped" => STOPPED,
        _ => OTHER,
    }
}

/// `_DOOR_NAMES[code]`.
pub fn door_state_name(code: u8) -> &'static str {
    match code {
        CLOSED => "closed",
        OPENING => "opening",
        OPEN => "open",
        CLOSING => "closing",
        STOPPED => "stopped",
        _ => "other",
    }
}

/// `np.linalg.norm` of a 3-vector: `sqrt(x.dot(x))`, where the BLAS dot
/// accumulates with fused multiply-adds (verified against NumPy 2.5 /
/// OpenBLAS: 200k random vectors agree with this form and ~12% disagree
/// with the plain sum of squares).
pub fn norm3(d: [f64; 3]) -> f64 {
    d[2].mul_add(d[2], d[1].mul_add(d[1], d[0] * d[0])).sqrt()
}

/// `_unit_direction(raw)`.
pub fn unit_direction(d: [f64; 3]) -> [f64; 3] {
    let length = norm3(d);
    if length > 0.0 {
        [d[0] / length, d[1] / length, d[2] / length]
    } else {
        d
    }
}

fn vec3_of(v: Option<&Value>, default: [f64; 3]) -> [f64; 3] {
    match v.and_then(Value::as_array) {
        Some(a) if a.len() >= 3 => [
            py_float(&a[0]).unwrap_or(0.0),
            py_float(&a[1]).unwrap_or(0.0),
            py_float(&a[2]).unwrap_or(0.0),
        ],
        _ => default,
    }
}

fn num(rec: &Map, key: &str, default: f64) -> f64 {
    rec.get(key).and_then(py_float).unwrap_or(default)
}

fn flag(rec: &Map, key: &str) -> bool {
    rec.get(key).is_some_and(Value::truthy)
}

/// Whether a place is in the world: a speed or a distance out of all sense
/// takes nothing further, nor to a place that is no number.
fn in_world(at: [f64; 3]) -> bool {
    at.iter()
        .all(|c| c.abs() <= fio_format::validation::WORLD_COORDINATE_LIMIT)
}

/// Python's float `%` (the result takes the divisor's sign).
fn py_mod(a: f64, b: f64) -> f64 {
    let r = a % b;
    if r != 0.0 && ((r < 0.0) != (b < 0.0)) {
        r + b
    } else {
        r
    }
}

/// The movers' ease-in-out: `4*t*t*t if t < 0.5 else 1 - pow(-2*t + 2, 3) / 2`
/// (libm `pow`, which is not `x*x*x`).
#[inline]
pub fn eased(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        // black_box: keep the call to libm's pow whatever the optimiser
        // thinks of a constant exponent.
        1.0 - det::powf(-2.0 * t + 2.0, std::hint::black_box(3.0)) / 2.0
    }
}

/// `swing_settings(brush)`: `(angle, hinge end, side)`, `None` for a door
/// that slides.
pub fn swing_settings(rec: &Map) -> Option<(f64, f64, i8)> {
    let mode = match rec.get("door_mode") {
        Some(v) if v.truthy() => py_str(v),
        _ => "slide".to_string(),
    };
    if mode.trim().to_lowercase() != "swing" {
        return None;
    }
    let mut angle = match rec.get("door_swing_angle") {
        None => 90.0,
        Some(v) => py_float(v).unwrap_or(90.0),
    };
    if !angle.is_finite() {
        angle = 90.0;
    }
    // min(max(angle, lo), hi)
    let angle = if angle < SWING_ANGLE_RANGE.0 {
        SWING_ANGLE_RANGE.0
    } else {
        angle
    };
    let angle = if angle > SWING_ANGLE_RANGE.1 {
        SWING_ANGLE_RANGE.1
    } else {
        angle
    };
    let hinge = match rec.get("door_hinge") {
        None => -1.0,
        Some(v) if py_str(v).trim().to_lowercase() == "min" => -1.0,
        Some(_) => 1.0,
    };
    let side = match rec.get("door_swing_side") {
        None => 0,
        Some(v) => match py_str(v).trim().to_lowercase().as_str() {
            "positive" => 1,
            "negative" => -1,
            _ => 0,
        },
    };
    Some((angle, hinge, side))
}

/// How a door's leaf stands, and where it hangs ([`hang_of`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hang {
    /// From its centre to its hinge's end, along it.
    pub long: [f64; 3],
    /// The level way through it, and half of what it measures that way.
    pub thin: [f64; 3],
    pub half_thin: f64,
    /// Its half extents, and what those are turned by, degrees about +Y: 0
    /// for one that stands along the world's axes.
    pub half: [f64; 3],
    pub yaw: f64,
}

/// `_swing_setup`: the leaf of door `rec`, whose shape covers `half` of the
/// world each way, with its hinge at the lower (-1) or the higher (1) `end`.
/// One with a slab's own sides at an angle is measured along those (Rust
/// only); its length runs to the higher x, or the higher z if more that way.
pub fn hang_of(rec: &Map, half: [f64; 3], end: f64, solver: &dyn Solver) -> Hang {
    if let Some(hang) = angled_hang(rec, half, end, solver) {
        return hang;
    }
    let [hx, _, hz] = half;
    let (long_axis, thin_axis) = if hx >= hz { (0, 2) } else { (2, 0) };
    let mut hang = Hang {
        half,
        ..Hang::default()
    };
    hang.long[long_axis] = end * if long_axis == 0 { hx } else { hz };
    hang.thin[thin_axis] = 1.0;
    hang.half_thin = if thin_axis == 2 { hz } else { hx };
    hang
}

fn angled_hang(rec: &Map, half: [f64; 3], end: f64, solver: &dyn Solver) -> Option<Hang> {
    if !fio_geometry::brush::brush_has_geometry(rec) {
        return None;
    }
    let shape = shape_convex(rec, solver)?;
    let [cx, _, cz, ..] = shape.shape_box();
    let reach = |x: f64, z: f64| {
        let along = shape
            .mesh
            .verts
            .iter()
            .map(|v| (v.x - cx) * x + (v.z - cz) * z);
        along.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        })
    };
    // The upright side it is thinnest across.
    let mut thinnest: Option<([f64; 2], (f64, f64))> = None;
    for n in &shape.normals {
        let long = det::hypot(n.x, n.z);
        if long < 1e-9 || n.y.abs() > 1e-4 * long {
            continue;
        }
        let across = reach(n.x / long, n.z / long);
        if thinnest.is_none_or(|(_, t)| across.1 - across.0 < t.1 - t.0 - 1e-6) {
            thinnest = Some(([n.x / long, n.z / long], across));
        }
    }
    let ([x, z], _) = thinnest?;
    if x.abs().min(z.abs()) < 1e-6 {
        return None; // along the world's axes
    }
    // Both ways as the world's axes go: a leaf turned a little from one keeps
    // its ends and its sides.
    let onward = |x: f64, z: f64| {
        let ahead = if x.abs() >= z.abs() { x } else { z };
        if ahead > 0.0 {
            (x, z)
        } else {
            (-x, -z)
        }
    };
    let ((tx, tz), (lx, lz)) = (onward(x, z), onward(z, -x));
    let (thin, long) = (reach(tx, tz), reach(lx, lz));
    let (at, off) = (
        if end < 0.0 { long.0 } else { long.1 },
        (thin.0 + thin.1) / 2.0,
    );
    let most = |(lo, hi): (f64, f64)| f64::max(-lo, hi);
    Some(Hang {
        long: [lx * at + tx * off, 0.0, lz * at + tz * off],
        thin: [tx, 0.0, tz],
        half_thin: (thin.1 - thin.0) / 2.0,
        half: [most(long), half[1], most(thin)],
        yaw: det::atan2(-lz, lx).to_degrees(),
    })
}

impl Hang {
    /// How long it is, from its hinge to its free edge.
    pub fn width(&self) -> f64 {
        2.0 * f64::max(self.half[0], self.half[2])
    }

    /// `Doors._swing_pose`: `(centre, angle°)` of the leaf that stands round
    /// `original`, opened to `side` as far as `angle`.
    pub fn pose(&self, original: [f64; 3], side: f64, angle: f64) -> ([f64; 3], f64) {
        let reach = self.half_thin * side;
        let mut hinge = [0.0; 3];
        let mut v = [0.0; 3];
        for k in 0..3 {
            hinge[k] = original[k] + self.long[k] + self.thin[k] * reach;
            v[k] = original[k] - hinge[k];
        }
        let push = (v[2] * self.thin[0] - v[0] * self.thin[2]) * side;
        let theta = (if push >= 0.0 { 1.0 } else { -1.0 }) * angle;
        let r = theta.to_radians();
        let (c, sn) = (det::cos(r), det::sin(r));
        let turned = [v[0] * c + v[2] * sn, v[1], -v[0] * sn + v[2] * c];
        (
            [
                hinge[0] + turned[0],
                hinge[1] + turned[1],
                hinge[2] + turned[2],
            ],
            theta,
        )
    }
}

/// One linear mover (`LinearMovers`' columns for a row).
#[derive(Clone, Debug)]
pub struct MoverRow {
    pub handle: Handle,
    /// Where it is now (its centre) and its authored centre.
    pub pos: [f64; 3],
    pub original: [f64; 3],
    pub half: [f64; 3],
    pub has_state: bool,
    pub progress: f64,
    pub forward: bool,
    pub direction: [f64; 3],
    pub dir_valid: bool,
    pub move_once: bool,
    pub start_on: bool,
    pub rotate: bool,
    pub speed: f64,
    pub spin_speed: f64,
    pub distance: f64,
    /// The spin now, degrees about `rot_axis`.
    pub rot_angle: f64,
    pub rot_axis: [f64; 3],
    /// The door row holding the same brush, if it is both.
    pub twin: Option<u32>,
    /// On a path (`mover_path_states` has it).
    pub on_path: bool,
}

/// One door (`Doors`' columns for a row).
#[derive(Clone, Debug)]
pub struct DoorRow {
    pub handle: Handle,
    pub pos: [f64; 3],
    pub original: [f64; 3],
    pub half: [f64; 3],
    pub has_state: bool,
    pub progress: f64,
    pub code: u8,
    pub open_timer: f64,
    pub speed: f64,
    pub distance: f64,
    pub direction: [f64; 3],
    pub dir_valid: bool,
    /// The state's `direction` (as authored), when it has one.
    pub raw_direction: Option<[f64; 3]>,
    pub open_time: f64,
    /// The widest it opens, degrees; 0: it slides.
    pub swing_max: f64,
    pub swing_cfg: i8,
    /// The way this opening goes (+1 / -1); 0: not chosen (closed).
    pub swing_side: f64,
    pub hang: Hang,
    /// How far it has turned now, degrees about +Y.
    pub swing_now: f64,
    pub twin: Option<u32>,
    /// Stopped for a player in its way (`Doors.waiting`).
    pub waiting: bool,
    /// The authored `pos` / `size` the use-key reach test reads
    /// (`LogicInteraction.handle`), refreshed with the row.
    pub reach_pos: [f64; 3],
    pub reach_size: [f64; 3],
    /// `door_auto_open`, `door_locked`, `door_needs_key` and
    /// `door_key_name`, refreshed with the row.
    pub auto_open: bool,
    pub locked: bool,
    pub needs_key: bool,
    pub key_name: Box<str>,
    /// Open, and standing where that puts it: until something writes the row
    /// only its timer changes.
    settled: bool,
    /// `door_link`, stripped (empty: none).
    pub link: Box<str>,
}

/// A path follower's state (`mover_path_states[i]`).
#[derive(Clone, Debug, PartialEq)]
pub struct PathState {
    /// Shared: the step takes a copy of the state every tick.
    pub current_node: Arc<str>,
    pub lerp_t: f64,
    pub origin: [f64; 3],
    pub waiting: bool,
    pub wait_remaining: f64,
    pub stop_here: bool,
    /// The node as it was read, and [`MoverCtx::nodes_version`] then.
    seen: Option<(u64, PathNodeView)>,
    /// Identity of this state object (a handler that replaces the state
    /// while the step that fired it is running gets a new one).
    serial: u64,
}

/// A PathNode as a path step reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct PathNodeView {
    pub thing: Handle,
    pub pos: [f64; 3],
    /// `get_speed()`.
    pub speed: f64,
    /// `get_wait_time()`.
    pub wait_time: f64,
}

/// A door state for a brush that has no row (`_Group.fallback`: a door
/// opened by I/O that was not a door when Play started). Never ticked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallbackDoor {
    pub progress: f64,
    pub code: u8,
    pub open_timer: f64,
}

/// What each player stands on, by place ([`MoverCtx::grounds`]).
pub type Grounds = [Option<Handle>; crate::players::MAX_PLAYERS];

/// Every player `on` says stands on `brush` moves with it.
fn carry_riders<C: MoverCtx>(cx: &mut C, on: &Grounds, brush: Handle, d: [f64; 3]) {
    for (place, ground) in on.iter().enumerate() {
        if *ground == Some(brush) {
            cx.carry_player(place, d);
        }
    }
}

/// What a tick of the table needs from the session.
pub trait MoverCtx {
    fn table(&mut self) -> &mut MoverTable;
    /// Whether there is an I/O manager (`logic.io_manager`).
    fn has_io(&self) -> bool {
        true
    }
    /// `io_manager.fire_output(brush, output, value=value)`.
    fn fire_brush(&mut self, brush: Handle, output: &'static str, value: Option<&str>);
    /// `io_manager.fire_output(node, output, value=value)` on a PathNode.
    fn fire_thing(&mut self, thing: Handle, output: &'static str, value: Option<&str>);
    /// `table.sync()`: re-read the rows the brush journal names.
    fn sync_table(&mut self);
    /// The brush each player stands on (`player.ground_object`), by place in
    /// the players' list.
    fn grounds(&self) -> Grounds;
    /// `player.pos += glm.vec3(dx, dy, dz)` for the player at `place`.
    fn carry_player(&mut self, place: usize, d: [f64; 3]);
    /// The players a door must not move into: `(lo, hi, ground)` of each
    /// with physics on.
    fn player_boxes(&self, out: &mut Vec<([f64; 3], [f64; 3], Option<Handle>)>);
    /// The player's position (`aim_door_swing`'s default `at`).
    fn player_pos(&self) -> Option<[f64; 3]>;
    /// `world_runtime.find_path_node_by_name(name)`.
    fn path_node(&self, name: &str) -> Option<PathNodeView>;
    /// Moves on whenever a PathNode may have changed: what
    /// [`MoverCtx::path_node`] answered stands while it does. `None`: just
    /// now it is not known, nor whether a mover's brush is as its row has it.
    fn nodes_version(&mut self) -> Option<u64> {
        None
    }
    /// A PathNode's `get_next_node_name()` (read when a mover arrives).
    fn path_next(&self, node: Handle) -> String;
    /// `_unit_direction(brush.get('direction', [0, 1, 0]))`.
    fn brush_direction(&self, brush: Handle) -> [f64; 3];
    /// `brush.get("speed", 64.0)` read live (a path step).
    fn brush_speed(&self, brush: Handle) -> f64;
    /// `brush.get("name", "")`.
    fn brush_name(&self, brush: Handle) -> String;
    /// `brush_placement.world_bounds(brush)` now.
    fn world_bounds(&self, brush: Handle) -> [f64; 6];
    /// `brush["start_on"] = False; touch(brush)`.
    fn clear_start_on(&mut self, brush: Handle);
    /// `brush.get("door_locked") or brush.get("door_needs_key")`.
    fn door_barred(&self, brush: Handle) -> bool;
    /// `logic._plugin_emit("door_open", ...)`.
    fn door_opened(&mut self, _brush: Handle) {}
    fn log(&mut self, _category: &str, _message: &str) {}
}

/// Every mover and door in play.
#[derive(Debug, Default)]
pub struct MoverTable {
    pub movers: Vec<MoverRow>,
    pub doors: Vec<DoorRow>,
    /// A leaf that swings stops for whoever is in the box round it, as
    /// Python had it: only to compare with its recordings.
    pub leaves_are_boxes: bool,
    mover_of: HashMap<Handle, u32>,
    door_of: HashMap<Handle, u32>,
    /// Rows that take part in a tick, ascending (see the module docs).
    active_movers: Vec<u32>,
    live_doors: Vec<u32>,
    /// Doors waiting for a player to clear, in the order they stopped.
    waiting: Vec<u32>,
    /// `mover_path_states`.
    paths: HashMap<Handle, PathState>,
    path_serial: u64,
    /// `reached_nodes`: the PathNode each mover last reached.
    pub reached_nodes: HashMap<Handle, Arc<str>>,
    /// `runtime_entries`.
    runtime: HashMap<Handle, Runtime>,
    generation: u64,
    moved: Vec<Handle>,
    /// Who moved the last generations on, one each.
    movings: VecDeque<Handle>,
    /// The generation of the last change those do not tell.
    untold: u64,
    /// `moved` had no room for more: any row may have.
    moved_over: bool,
    any_swing: bool,
    any_twin: bool,
    /// `Doors.fallback`.
    pub fallback_doors: HashMap<Handle, FallbackDoor>,
    /// `monster_door_requests`: `(door brush, at, hold seconds)`.
    monster_requests: VecDeque<(Handle, [f64; 3], f64)>,
    /// Ticks walked (`_Group.ticks`).
    pub ticks: u64,
    /// The doors a player may reach, by cell.
    reach: crate::reach::Reach,
    /// Doors whose state code was written since [`MoverTable::take_recoded`].
    recoded: Vec<u32>,
    scratch_rows: Vec<u32>,
    scratch_players: Vec<([f64; 3], [f64; 3], Option<Handle>)>,
    /// The carried or turning models' collision proxies, by scenery handle
    /// (`logic_groups.CarriedModels.runtime_entries`: another runtime source
    /// the readers ask after this table).
    carried: std::collections::HashMap<Handle, Runtime>,
}

impl MoverRuntime for MoverTable {
    fn runtime(&self, brush: Handle) -> Option<Runtime> {
        self.runtime
            .get(&brush)
            .or_else(|| self.carried.get(&brush))
            .copied()
    }
    fn generation(&self) -> u64 {
        self.generation
    }
    fn moved_since(&self, generation: u64) -> Option<Vec<Handle>> {
        if generation < self.untold {
            return None;
        }
        let n = usize::try_from(self.generation.checked_sub(generation)?).ok()?;
        let from = self.movings.len().checked_sub(n)?;
        Some(self.movings.range(from..).copied().collect())
    }
}

/// How many publications [`MoverTable::moved_since`] can tell.
const MOVINGS_KEPT: usize = 1024;

fn floats(v: [f64; 3]) -> Value {
    Value::Array(v.map(Value::Float).to_vec())
}

fn insert_sorted(list: &mut Vec<u32>, row: u32) {
    if let Err(at) = list.binary_search(&row) {
        list.insert(at, row);
    }
}

fn remove_sorted(list: &mut Vec<u32>, row: u32) {
    if let Ok(at) = list.binary_search(&row) {
        list.remove(at);
    }
}

/// The next listed row at or after `cursor`.
fn next_from(list: &[u32], cursor: u32) -> Option<u32> {
    let at = list.partition_point(|&r| r < cursor);
    list.get(at).copied()
}

impl MoverTable {
    // -- building ------------------------------------------------------------

    /// `_init_movers()` + `_init_doors()` + the table's first `_link`: rows
    /// for every `is_mover` / `is_door` brush, in brush order, with their
    /// initial states.
    pub fn init(&mut self, world: &World, solver: &dyn Solver) {
        *self = MoverTable::default();
        let store = &world.brushes;
        for r in 0..store.len() {
            let rec = &store.records[r];
            let h = store.handle(r);
            if flag(rec, "is_mover") {
                self.add_mover(h, rec, solver);
            }
            if flag(rec, "is_door") {
                self.add_door(h, rec, solver);
            }
        }
        self.link_twins();
        // `_adopt`: every row published (a row at rest publishes nothing).
        for row in 0..self.movers.len() {
            self.publish_mover(row);
        }
        for row in 0..self.doors.len() {
            self.publish_door(row);
        }
    }

    fn add_mover(&mut self, h: Handle, rec: &Map, solver: &dyn Solver) {
        let row = self.movers.len() as u32;
        let mut m = MoverRow {
            handle: h,
            pos: [0.0; 3],
            original: [0.0; 3],
            half: [0.0; 3],
            has_state: false,
            progress: 0.0,
            forward: true,
            direction: [0.0; 3],
            dir_valid: false,
            move_once: false,
            start_on: false,
            rotate: false,
            speed: 0.0,
            spin_speed: 0.0,
            distance: 0.0,
            rot_angle: 0.0,
            rot_axis: [0.0; 3],
            twin: None,
            on_path: false,
        };
        resync_mover(&mut m, rec, solver);
        // _init_movers: a path follower, else a linear state unless it
        // moves once.
        let path_target = rec.get("path_target").filter(|v| v.truthy()).map(py_str);
        if let (Some(target), true) = (path_target, flag(rec, "start_on")) {
            self.path_serial += 1;
            self.paths.insert(
                h,
                PathState {
                    current_node: target.into(),
                    lerp_t: 0.0,
                    origin: m.pos,
                    waiting: false,
                    wait_remaining: 0.0,
                    stop_here: false,
                    seen: None,
                    serial: self.path_serial,
                },
            );
            m.on_path = true;
        } else if !flag(rec, "move_once") {
            m.has_state = true;
        }
        if m.start_on && !m.move_once {
            self.active_movers.push(row);
        }
        self.mover_of.insert(h, row);
        self.movers.push(m);
    }

    fn add_door(&mut self, h: Handle, rec: &Map, solver: &dyn Solver) {
        let row = self.doors.len() as u32;
        let mut d = DoorRow {
            handle: h,
            pos: [0.0; 3],
            original: [0.0; 3],
            half: [0.0; 3],
            has_state: true,
            progress: 0.0,
            code: CLOSED,
            open_timer: 0.0,
            speed: 128.0,
            distance: 128.0,
            direction: [0.0; 3],
            dir_valid: false,
            raw_direction: None,
            open_time: 0.0,
            swing_max: 0.0,
            swing_cfg: 0,
            swing_side: 0.0,
            hang: Hang::default(),
            swing_now: 0.0,
            twin: None,
            waiting: false,
            reach_pos: [0.0; 3],
            reach_size: [0.0; 3],
            auto_open: false,
            locked: false,
            needs_key: false,
            key_name: "".into(),
            settled: false,
            link: "".into(),
        };
        resync_door(&mut d, rec, solver);
        if d.swing_max > 0.0 {
            self.any_swing = true;
        }
        // _init_doors' state.
        let speed = rec
            .get("door_speed")
            .or_else(|| rec.get("speed"))
            .and_then(py_float)
            .unwrap_or(128.0);
        let mut distance = rec
            .get("door_distance")
            .or_else(|| rec.get("distance"))
            .and_then(py_float)
            .unwrap_or(128.0);
        let direction = fio_physics::travel::door_way(rec);
        if let Some(lip) = rec.get("door_lip") {
            let lip = py_float(lip).unwrap_or(0.0);
            distance = f64::max(1.0, distance - lip);
        }
        if let Some((angle, _, _)) = swing_settings(rec) {
            // The arc its free edge travels.
            distance = f64::max(1.0, d.hang.width() * angle.to_radians());
        }
        d.speed = speed;
        d.distance = distance;
        d.raw_direction = Some(direction);
        d.direction = direction;
        d.dir_valid = true;
        self.door_of.insert(h, row);
        self.doors.push(d);
        self.file_reach(row);
    }

    /// `_link_twins()`: a brush that is both a mover and a door.
    fn link_twins(&mut self) {
        self.any_twin = false;
        for d in &mut self.doors {
            d.twin = None;
        }
        for (row, m) in self.movers.iter_mut().enumerate() {
            m.twin = self.door_of.get(&m.handle).copied();
            if let Some(other) = m.twin {
                self.doors[other as usize].twin = Some(row as u32);
                self.any_twin = true;
            }
        }
    }

    fn file_reach(&mut self, row: u32) {
        let d = &self.doors[row as usize];
        let half = [0, 2].map(|k| d.reach_size[k] / 2.0 + crate::interact::REACH_DISTANCE);
        self.reach.file(row, [d.reach_pos[0], d.reach_pos[2]], half);
    }

    /// The doors that may be in reach from `(x, z)`, in door order.
    pub fn doors_near(&mut self, x: f64, z: f64) -> impl Iterator<Item = (usize, &DoorRow)> {
        let doors = &self.doors;
        let near = self.reach.at(x, z).iter();
        near.map(|&r| (r as usize, &doors[r as usize]))
    }

    /// The movers and doors that have moved or turned since the caller last
    /// asked, into `out`, some more than once. False: it has not asked yet,
    /// or they were too many to tell; any may have.
    pub fn take_moved_since(&self, asked: &mut Option<u64>, out: &mut Vec<Handle>) -> bool {
        out.clear();
        let from = asked.replace(self.generation);
        match from.and_then(|g| self.moved_since(g)) {
            Some(moved) => out.extend(moved),
            None => return false,
        }
        true
    }

    /// The doors whose state may have changed since the last call, ascending.
    pub fn take_recoded(&mut self, out: &mut Vec<u32>) {
        out.clear();
        out.append(&mut self.recoded);
        out.sort_unstable();
        out.dedup();
    }

    /// Something has written mover `row`: it is walked again, if it may be.
    pub fn wake_mover(&mut self, row: usize) {
        let m = &self.movers[row];
        if m.start_on && !m.move_once {
            insert_sorted(&mut self.active_movers, row as u32);
        }
    }

    /// A carried model's collision proxy is now at `entry` (`None`: where it
    /// was built): `CarriedModels.follow`'s `runtime_entries`, stamped.
    pub fn set_carried(&mut self, proxy: Handle, entry: Option<Runtime>) {
        match entry {
            Some(rt) => {
                self.carried.insert(proxy, rt);
            }
            None => {
                self.carried.remove(&proxy);
            }
        }
        self.announce(proxy);
    }

    fn announce(&mut self, h: Handle) {
        self.generation += 1;
        if self.movings.len() == MOVINGS_KEPT {
            self.movings.pop_front();
        }
        self.movings.push_back(h);
    }

    /// `reset()` at Stop: no row is displaced or turned any more.
    pub fn reset(&mut self) {
        let generation = self.generation + 1;
        *self = MoverTable::default();
        self.generation = generation;
        self.untold = generation;
    }

    // -- lookups -------------------------------------------------------------

    pub fn mover_row(&self, brush: Handle) -> Option<usize> {
        self.mover_of.get(&brush).map(|&r| r as usize)
    }
    pub fn door_row(&self, brush: Handle) -> Option<usize> {
        self.door_of.get(&brush).map(|&r| r as usize)
    }
    pub fn is_swing(&self, row: usize) -> bool {
        self.any_swing && self.doors[row].swing_max > 0.0
    }
    pub fn path_state(&self, brush: Handle) -> Option<&PathState> {
        self.paths.get(&brush)
    }
    /// The rows that will be walked next tick (for tests and profiling).
    pub fn live_door_rows(&self) -> &[u32] {
        &self.live_doors
    }
    pub fn active_mover_rows(&self) -> &[u32] {
        &self.active_movers
    }

    /// A mover as one that would ride it sees it: it goes unless it has not
    /// been started, has been stopped, or its path has ended.
    pub fn mover_view(&self, brush: Handle) -> Option<fio_ai::host::MoverView> {
        let row = *self.mover_of.get(&brush)?;
        let m = &self.movers[row as usize];
        let goes = m.on_path || (m.distance > 0.0 && m.speed != 0.0);
        let running = goes && m.start_on && !m.move_once;
        Some(fio_ai::host::MoverView {
            pos: m.pos,
            original: m.original,
            half: m.half,
            running,
        })
    }

    /// `position_of(brush)`: its row's position (a door row first), `None`
    /// when it has no row (the caller answers its authored centre).
    pub fn position_of(&self, brush: Handle) -> Option<[f64; 3]> {
        if let Some(&r) = self.door_of.get(&brush) {
            return Some(self.doors[r as usize].pos);
        }
        self.mover_of
            .get(&brush)
            .map(|&r| self.movers[r as usize].pos)
    }

    /// Every brush of the table; one that is a mover and a door comes twice.
    pub(crate) fn brushes(&self) -> impl Iterator<Item = Handle> + '_ {
        let doors = self.doors.iter().map(|d| d.handle);
        self.movers.iter().map(|m| m.handle).chain(doors)
    }
    /// Of a brush of the table: where it was made, where it is, and its half
    /// extents unturned.
    pub(crate) fn rest_of(&self, brush: Handle) -> Option<[[f64; 3]; 3]> {
        if let Some(&r) = self.door_of.get(&brush) {
            let d = &self.doors[r as usize];
            return Some([d.original, d.pos, d.half]);
        }
        let m = &self.movers[*self.mover_of.get(&brush)? as usize];
        Some([m.original, m.pos, m.half])
    }

    /// The box a mover or a door is in now, by its row alone.
    pub fn bounds_now(&self, brush: Handle) -> Option<[f64; 6]> {
        let (rest, half) = match self.door_of.get(&brush) {
            Some(&r) => (self.doors[r as usize].original, self.doors[r as usize].half),
            None => {
                let m = &self.movers[*self.mover_of.get(&brush)? as usize];
                (m.original, m.half)
            }
        };
        let (c, h) = match self.runtime.get(&brush) {
            None => (rest, half),
            Some(p) => {
                let ([hx, hy, hz], [ax, ay, az]) = (half, p.axis);
                (p.centre, turned_half_now(hx, hy, hz, ax, ay, az, p.angle))
            }
        };
        Some([
            c[0] - h[0],
            c[1] - h[1],
            c[2] - h[2],
            c[0] + h[0],
            c[1] + h[1],
            c[2] + h[2],
        ])
    }

    /// The brushes whose runtime transform was published since the last
    /// call (a brush may repeat), for a render table's incremental write.
    pub fn take_moved(&mut self, out: &mut Vec<Handle>) {
        out.clear();
        out.append(&mut self.moved);
        if std::mem::take(&mut self.moved_over) {
            out.clear();
            out.extend(self.movers.iter().map(|m| m.handle));
            out.extend(self.doors.iter().map(|d| d.handle));
        }
    }

    // -- publication ---------------------------------------------------------

    fn set_runtime(&mut self, h: Handle, entry: Option<Runtime>) {
        // Python stamps every publication; the stamp only tells readers to
        // look again, so an unchanged transform is not announced.
        match entry {
            Some(rt) => {
                let old = self.runtime.insert(h, rt);
                if old == Some(rt) && old.map(|o| o.angle.to_bits()) == Some(rt.angle.to_bits()) {
                    return;
                }
            }
            None => {
                if self.runtime.remove(&h).is_none() {
                    return;
                }
            }
        }
        // Bounded between drains: a headless run never takes them.
        if self.moved.len() < 4096 {
            self.moved.push(h);
        } else {
            self.moved_over = true;
        }
        self.announce(h);
    }

    /// `_publish_row(movers, row, ...)`.
    fn publish_mover(&mut self, row: usize) {
        let m = &self.movers[row];
        let (h, c, rest) = (m.handle, m.pos, m.original);
        let angle = m.rot_angle;
        let entry = if angle != 0.0 {
            Some(Runtime {
                centre: c,
                axis: m.rot_axis,
                angle,
            })
        } else if c == rest {
            None
        } else {
            Some(Runtime {
                centre: c,
                axis: [0.0, 1.0, 0.0],
                angle: 0.0,
            })
        };
        self.set_runtime(h, entry);
    }

    /// `_publish_row(doors, row, ...)`.
    fn publish_door(&mut self, row: usize) {
        let d = &self.doors[row];
        let (h, c, rest) = (d.handle, d.pos, d.original);
        let (mut angle, mut axis) = (0.0, [0.0, 1.0, 0.0]);
        if let Some(t) = d.twin {
            let m = &self.movers[t as usize];
            angle = m.rot_angle;
            if angle != 0.0 {
                axis = m.rot_axis;
            }
        }
        let swing = if self.any_swing { d.swing_now } else { 0.0 };
        if swing != 0.0 {
            angle = swing;
            axis = [0.0, 1.0, 0.0];
        }
        // `publish` stores a swinging leaf's `swing_now` in the render
        // table's angle column as it is, so a leaf that swung back shut on
        // its negative side reads `-0.0` there: the signed zero is handed on.
        let shut_negative = self.any_swing
            && d.swing_max > 0.0
            && angle == 0.0
            && d.swing_now == 0.0
            && d.swing_now.is_sign_negative();
        let entry = if shut_negative {
            Some(Runtime {
                centre: c,
                axis,
                angle: d.swing_now,
            })
        } else if angle != 0.0 || c != rest {
            Some(Runtime {
                centre: c,
                axis,
                angle,
            })
        } else {
            None
        };
        self.set_runtime(h, entry);
    }

    /// `_store_one` for a mover row.
    fn store_mover(&mut self, row: usize, new: [f64; 3]) {
        if !in_world(new) {
            return;
        }
        self.movers[row].pos = new;
        if let Some(t) = self.movers[row].twin {
            self.doors[t as usize].pos = new;
        }
        self.publish_mover(row);
    }

    /// `_store_one` for a door row.
    fn store_door(&mut self, row: usize, new: [f64; 3]) {
        if !in_world(new) {
            return;
        }
        self.doors[row].pos = new;
        if let Some(t) = self.doors[row].twin {
            self.movers[t as usize].pos = new;
        }
        self.publish_door(row);
    }

    // -- brush parameters (the journal) --------------------------------------

    /// `sync()` for one journalled brush: its rows re-read their brush
    /// parameters and are republished.
    pub fn resync(&mut self, world: &World, solver: &dyn Solver, brush: Handle) {
        let Some(rec) = world.brushes.record(brush) else {
            return;
        };
        let (stood, told) = (self.position_of(brush), self.generation);
        if let Some(&r) = self.mover_of.get(&brush) {
            let m = &mut self.movers[r as usize];
            resync_mover(m, rec, solver);
            if m.start_on && !m.move_once {
                insert_sorted(&mut self.active_movers, r);
            } else {
                remove_sorted(&mut self.active_movers, r);
            }
            self.publish_mover(r as usize);
        }
        if let Some(&r) = self.door_of.get(&brush) {
            let d = &mut self.doors[r as usize];
            resync_door(d, rec, solver);
            if d.swing_max > 0.0 {
                self.any_swing = true;
            }
            self.file_reach(r);
            self.note_door(r as usize);
            self.publish_door(r as usize);
        }
        if told == self.generation && self.position_of(brush) != stood {
            // Put elsewhere by its author, and its transform none still.
            self.generation += 1;
            self.announce(brush);
        }
    }

    // -- door state ----------------------------------------------------------

    fn door_is_live(d: &DoorRow) -> bool {
        d.has_state && !(d.code == CLOSED && d.progress == 0.0)
    }

    /// Something has written door `row`.
    fn note_door(&mut self, row: usize) {
        self.doors[row].settled = false;
        if Self::door_is_live(&self.doors[row]) {
            insert_sorted(&mut self.live_doors, row as u32);
        }
        // A row gone idle is dropped by the walk when it reaches it.
    }

    /// `door_states[i]["state"] = code`.
    pub fn set_door_code(&mut self, row: usize, code: u8) {
        self.doors[row].code = code;
        self.recoded.push(row as u32);
        self.note_door(row);
    }

    /// `door_states[i]["progress"] = value`.
    pub fn set_door_progress(&mut self, row: usize, progress: f64) {
        self.doors[row].progress = progress;
        self.note_door(row);
    }

    /// `Doors.aim_swing(row, at)`.
    pub fn aim_swing(&mut self, row: usize, at: Option<[f64; 3]>) {
        if !self.is_swing(row) {
            return;
        }
        let d = &mut self.doors[row];
        if d.progress > 0.0 {
            return;
        }
        if d.swing_cfg != 0 {
            d.swing_side = d.swing_cfg as f64;
            return;
        }
        let Some(at) = at else {
            d.swing_side = 1.0;
            return;
        };
        // sum(...) over the three axes, starting from int 0.
        let mut offset = 0.0;
        for k in 0..3 {
            offset += (d.original[k] - at[k]) * d.hang.thin[k];
        }
        d.swing_side = if offset >= 0.0 { 1.0 } else { -1.0 };
    }

    /// `Doors._swing_pose(row, progress)`: `(centre, angle°)`.
    pub fn swing_pose(&self, row: usize, progress: f64) -> ([f64; 3], f64) {
        let d = &self.doors[row];
        let side = if d.swing_side != 0.0 {
            d.swing_side
        } else if d.swing_cfg != 0 {
            d.swing_cfg as f64
        } else {
            1.0
        };
        d.hang.pose(d.original, side, d.swing_max * progress)
    }

    /// `Doors._swing_store(row, theta, progress)`.
    fn swing_store(&mut self, row: usize, theta: f64, progress: f64) {
        let d = &mut self.doors[row];
        d.swing_now = theta;
        if progress <= 0.0 {
            d.swing_side = 0.0;
        }
    }

    /// The half-extents of a door's box as it is turned now (`turned`).
    pub fn door_turned_half(&self, row: usize) -> [f64; 3] {
        let d = &self.doors[row];
        turned_half_now(d.half[0], d.half[1], d.half[2], 0.0, 1.0, 0.0, d.swing_now)
    }

    /// `_reindex_moving_brushes()`: the rows of brushes that left the world
    /// go; every other row keeps its state.
    pub fn forget(&mut self, gone: &std::collections::HashSet<Handle>) {
        // Each list's old rows to its new ones.
        fn keep<T>(rows: &mut Vec<T>, stays: impl Fn(&T) -> bool) -> Vec<Option<u32>> {
            let mut n = 0;
            let map = rows
                .iter()
                .map(|r| {
                    stays(r).then(|| {
                        n += 1;
                        n - 1
                    })
                })
                .collect();
            rows.retain(stays);
            map
        }
        let movers = keep(&mut self.movers, |m| !gone.contains(&m.handle));
        let doors = keep(&mut self.doors, |d| !gone.contains(&d.handle));
        let renumber = |list: &mut Vec<u32>, map: &[Option<u32>]| {
            *list = list.iter().filter_map(|&r| map[r as usize]).collect();
        };
        renumber(&mut self.active_movers, &movers);
        renumber(&mut self.live_doors, &doors);
        renumber(&mut self.waiting, &doors);
        renumber(&mut self.recoded, &doors);
        for m in &mut self.movers {
            m.twin = m.twin.and_then(|t| doors[t as usize]);
        }
        for d in &mut self.doors {
            d.twin = d.twin.and_then(|t| movers[t as usize]);
        }
        self.mover_of = self
            .movers
            .iter()
            .enumerate()
            .map(|(r, m)| (m.handle, r as u32))
            .collect();
        self.door_of = self
            .doors
            .iter()
            .enumerate()
            .map(|(r, d)| (d.handle, r as u32))
            .collect();
        self.reach = Default::default();
        (0..self.doors.len() as u32).for_each(|r| self.file_reach(r));
        self.monster_requests.retain(|(h, ..)| !gone.contains(h));
        self.moved.retain(|h| !gone.contains(h));
        for h in gone {
            self.paths.remove(h);
            self.reached_nodes.remove(h);
            self.fallback_doors.remove(h);
            self.runtime.remove(h);
        }
        self.generation += 1;
        self.untold = self.generation;
    }

    // -- path followers ------------------------------------------------------

    /// `mover_path_states[i] = {...}` (FollowPath / MoveToPathNode): from
    /// where the mover is now.
    pub fn start_path(&mut self, brush: Handle, node: String, origin: [f64; 3], stop_here: bool) {
        self.path_serial += 1;
        self.paths.insert(
            brush,
            PathState {
                current_node: node.into(),
                lerp_t: 0.0,
                origin,
                waiting: false,
                wait_remaining: 0.0,
                stop_here,
                seen: None,
                serial: self.path_serial,
            },
        );
        if let Some(&r) = self.mover_of.get(&brush) {
            self.movers[r as usize].on_path = true;
            self.wake_mover(r as usize);
        }
    }

    /// `mover_path_states.pop(i, None)`.
    pub fn stop_path(&mut self, brush: Handle) {
        if self.paths.remove(&brush).is_some() {
            if let Some(&r) = self.mover_of.get(&brush) {
                self.movers[r as usize].on_path = false;
                self.wake_mover(r as usize);
            }
        }
    }

    /// `mover_states.pop(i, None)`.
    pub fn drop_mover_state(&mut self, brush: Handle) {
        if let Some(&r) = self.mover_of.get(&brush) {
            self.movers[r as usize].has_state = false;
            self.wake_mover(r as usize);
        }
    }

    /// `move_to(brush, position)`.
    pub fn move_to(&mut self, brush: Handle, position: [f64; 3]) -> bool {
        match self.mover_of.get(&brush) {
            Some(&r) => {
                self.wake_mover(r as usize);
                self.store_mover(r as usize, position);
                true
            }
            None => false,
        }
    }

    /// `restore_placement(brush, position, angle)` (a saved game, a group's
    /// follower): its centre and spin, on every row it has.
    pub fn restore_placement(&mut self, brush: Handle, position: [f64; 3], angle: f64) -> bool {
        let mut found = false;
        if let Some(&r) = self.mover_of.get(&brush) {
            found = true;
            self.movers[r as usize].rot_angle = angle;
            self.wake_mover(r as usize);
            self.store_mover(r as usize, position);
        }
        if let Some(&r) = self.door_of.get(&brush) {
            found = true;
            self.note_door(r as usize);
            self.store_door(r as usize, position);
        }
        found
    }

    // -- saved games ---------------------------------------------------------

    /// `door_states` as a save keeps them: by the brush's index in the
    /// level (`index`), the rows first, then the doors without one. A door
    /// stopped for a player in its way is saved as opening, which is what it
    /// does once the way is clear (Rust-only: Python saves `stopped`, and
    /// nothing ever moves that door again).
    pub fn capture_doors(&self, index: impl Fn(Handle) -> Option<usize>) -> Map {
        let mut out = Map::new();
        for d in self.doors.iter().filter(|d| d.has_state) {
            let Some(i) = index(d.handle) else { continue };
            let code = if d.waiting && d.code == STOPPED {
                OPENING
            } else {
                d.code
            };
            let mut state = Map::new();
            state.insert("progress", Value::Float(d.progress));
            state.insert("state", Value::Str(door_state_name(code).into()));
            state.insert("open_timer", Value::Float(d.open_timer));
            state.insert("speed", Value::Float(d.speed));
            state.insert("distance", Value::Float(d.distance));
            if let Some(direction) = d.raw_direction {
                state.insert("direction", floats(direction));
            }
            if d.swing_side != 0.0 {
                state.insert("swing_side", Value::Float(d.swing_side));
            }
            out.insert(i.to_string(), Value::Object(state));
        }
        let mut loose: Vec<(usize, &FallbackDoor)> = self
            .fallback_doors
            .iter()
            .filter_map(|(h, d)| Some((index(*h)?, d)))
            .collect();
        loose.sort_by_key(|(i, _)| *i);
        for (i, d) in loose {
            let mut state = Map::new();
            state.insert("progress", Value::Float(d.progress));
            state.insert("state", Value::Str(door_state_name(d.code).into()));
            state.insert("open_timer", Value::Float(d.open_timer));
            out.insert(i.to_string(), Value::Object(state));
        }
        out
    }

    /// `mover_states` as a save keeps them.
    pub fn capture_movers(&self, index: impl Fn(Handle) -> Option<usize>) -> Map {
        let mut out = Map::new();
        for m in self.movers.iter().filter(|m| m.has_state) {
            let Some(i) = index(m.handle) else { continue };
            let mut state = Map::new();
            state.insert("progress", Value::Float(m.progress));
            state.insert("forward", Value::Bool(m.forward));
            out.insert(i.to_string(), Value::Object(state));
        }
        out
    }

    /// `mover_path_states` as a save keeps them.
    pub fn capture_paths(&self, index: impl Fn(Handle) -> Option<usize>) -> Map {
        let mut rows: Vec<(usize, &PathState)> = self
            .paths
            .iter()
            .filter_map(|(h, p)| Some((index(*h)?, p)))
            .collect();
        rows.sort_by_key(|(i, _)| *i);
        let mut out = Map::new();
        for (i, p) in rows {
            let mut state = Map::new();
            state.insert("current_node", Value::Str(p.current_node.to_string()));
            state.insert("lerp_t", Value::Float(p.lerp_t));
            state.insert("origin", floats(p.origin));
            state.insert("waiting", Value::Bool(p.waiting));
            state.insert("wait_remaining", Value::Float(p.wait_remaining));
            if p.stop_here {
                state.insert("stop_here", Value::Bool(true));
            }
            out.insert(i.to_string(), Value::Object(state));
        }
        out
    }

    /// `door_states = {...}` from a save: `brush` finds the brush a saved
    /// key names, `placed` says whether the save also held where the door
    /// is. A door the save does not know is shut (Rust-only: Python leaves
    /// one without a state, dead for the rest of the session). Every leaf is
    /// then published at the turn its progress gives.
    pub fn restore_doors(
        &mut self,
        saved: &Map,
        brush: impl Fn(&str) -> Option<Handle>,
        placed: impl Fn(Handle) -> bool,
    ) {
        for d in &mut self.doors {
            d.waiting = false;
            d.progress = 0.0;
            d.code = CLOSED;
            d.open_timer = 0.0;
            d.swing_side = 0.0;
            d.swing_now = 0.0;
        }
        self.waiting.clear();
        self.monster_requests.clear();
        self.fallback_doors.clear();
        for (key, state) in saved.iter() {
            let (Some(h), Some(state)) = (brush(key), state.as_object()) else {
                continue;
            };
            let number = |k: &str, default: f64| {
                state
                    .get(k)
                    .and_then(py_float)
                    .filter(|v| v.is_finite())
                    .unwrap_or(default)
            };
            let code = door_code(
                state
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("closed"),
            );
            let Some(&r) = self.door_of.get(&h) else {
                let loose = FallbackDoor {
                    progress: number("progress", 0.0),
                    code,
                    open_timer: number("open_timer", 0.0),
                };
                self.fallback_doors.insert(h, loose);
                continue;
            };
            let d = &mut self.doors[r as usize];
            d.has_state = true;
            d.progress = number("progress", 0.0);
            d.code = code;
            d.open_timer = number("open_timer", 0.0);
            d.speed = number("speed", 128.0);
            d.distance = number("distance", 128.0);
            d.raw_direction = state.get("direction").and_then(Value::as_vec3);
            // Known at once, so a door the player stands in front of gives
            // way on the first tick (Python's moves one tick into them).
            d.direction = unit_direction(d.raw_direction.unwrap_or([0.0, 1.0, 0.0]));
            d.dir_valid = true;
            d.swing_side = number("swing_side", 0.0);
        }
        self.live_doors.clear();
        for row in 0..self.doors.len() {
            self.note_door(row);
            let progress = self.doors[row].progress;
            if self.is_swing(row) {
                let (centre, turn) = self.swing_pose(row, progress);
                self.doors[row].swing_now = turn;
                if !placed(self.doors[row].handle) {
                    self.doors[row].pos = centre;
                }
            } else if !placed(self.doors[row].handle) {
                let d = &mut self.doors[row];
                let way = unit_direction(d.raw_direction.unwrap_or([0.0, 1.0, 0.0]));
                d.pos = std::array::from_fn(|k| d.original[k] + (way[k] * d.distance) * progress);
            }
            let pos = self.doors[row].pos;
            self.store_door(row, pos);
        }
    }

    /// `mover_states = {...}` from a save. Without a state a mover that
    /// moved once is done; one the save does not know at all (`known`) keeps
    /// the state it has (Rust-only: Python takes it, and it never moves).
    pub fn restore_movers(
        &mut self,
        saved: &Map,
        brush: impl Fn(&str) -> Option<Handle>,
        known: impl Fn(Handle) -> bool,
    ) {
        for m in &mut self.movers {
            if known(m.handle) {
                m.has_state = false;
            }
        }
        for (key, state) in saved.iter() {
            let row = brush(key).and_then(|h| self.mover_of.get(&h).copied());
            let (Some(r), Some(state)) = (row, state.as_object()) else {
                continue;
            };
            let m = &mut self.movers[r as usize];
            m.has_state = true;
            m.dir_valid = false;
            m.progress = state
                .get("progress")
                .and_then(py_float)
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
            m.forward = state.get("forward").is_none_or(Value::truthy);
        }
        (0..self.movers.len()).for_each(|r| self.wake_mover(r));
    }

    /// `mover_path_states = {...}` from a save.
    pub fn restore_paths(&mut self, saved: &Map, brush: impl Fn(&str) -> Option<Handle>) {
        self.paths.clear();
        for r in 0..self.movers.len() {
            self.movers[r].on_path = false;
            self.wake_mover(r);
        }
        for (key, state) in saved.iter() {
            let (Some(h), Some(state)) = (brush(key), state.as_object()) else {
                continue;
            };
            let Some(origin) = state.get("origin").and_then(Value::as_vec3) else {
                continue;
            };
            let node = state.get("current_node").map(py_str).unwrap_or_default();
            let number = |k: &str| {
                state
                    .get(k)
                    .and_then(py_float)
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0)
            };
            let stop_here = state.get("stop_here").is_some_and(Value::truthy);
            let (lerp_t, wait_remaining) = (number("lerp_t"), number("wait_remaining"));
            self.start_path(h, node, origin, stop_here);
            if let Some(p) = self.paths.get_mut(&h) {
                p.lerp_t = lerp_t;
                p.waiting = state.get("waiting").is_some_and(Value::truthy);
                p.wait_remaining = wait_remaining;
            }
        }
    }

    // -- monsters ------------------------------------------------------------

    /// `request_monster_open(door_idx, brush, at, hold)`.
    pub fn request_monster_open(&mut self, brush: Handle, at: [f64; 3], hold: f64) {
        if self.monster_requests.len() == MONSTER_DOOR_REQUESTS {
            self.monster_requests.pop_front();
        }
        self.monster_requests.push_back((brush, at, hold));
    }
}

impl MoverRow {
    /// All of it that a tick changes, bit for bit.
    fn stands(&self) -> (bool, bool, u64, u64, [u64; 3]) {
        (
            self.has_state && self.dir_valid,
            self.forward,
            self.progress.to_bits(),
            self.rot_angle.to_bits(),
            self.pos.map(f64::to_bits),
        )
    }
}

/// `_Group.resync` + `LinearMovers.resync`.
fn resync_mover(m: &mut MoverRow, rec: &Map, solver: &dyn Solver) {
    let b = authored_box(rec, solver);
    rebase(&mut m.pos, &mut m.original, [b[0], b[1], b[2]]);
    m.half = [b[3], b[4], b[5]];
    m.move_once = flag(rec, "move_once");
    m.start_on = flag(rec, "start_on");
    m.rotate = flag(rec, "rotate");
    m.speed = num(rec, "speed", 64.0);
    m.spin_speed = num(rec, "speed", 45.0);
    m.distance = num(rec, "distance", 128.0);
    m.rot_axis = match rec.get("rot_axis") {
        Some(v) if v.truthy() => vec3_of(Some(v), [0.0, 1.0, 0.0]),
        _ => [0.0, 1.0, 0.0],
    };
}

impl DoorRow {
    /// What the use key asks of a door, as its brush says it.
    fn use_as(&mut self, rec: &Map) {
        self.auto_open = flag(rec, "door_auto_open");
        self.locked = flag(rec, "door_locked");
        self.needs_key = flag(rec, "door_needs_key");
        self.key_name = rec
            .get("door_key_name")
            .map(py_str)
            .unwrap_or_default()
            .into();
    }

    /// The row with that read from `rec` now.
    pub(crate) fn as_used(&self, rec: &Map) -> DoorRow {
        let mut d = self.clone();
        d.use_as(rec);
        d
    }
}

/// `_Group.resync` + `Doors.resync` (`_swing_setup`).
fn resync_door(d: &mut DoorRow, rec: &Map, solver: &dyn Solver) {
    let b = authored_box(rec, solver);
    rebase(&mut d.pos, &mut d.original, [b[0], b[1], b[2]]);
    d.half = [b[3], b[4], b[5]];
    d.open_time = num(rec, "open_time", 3.0);
    d.reach_pos = vec3_of(rec.get("pos"), [0.0; 3]);
    d.reach_size = vec3_of(rec.get("size"), [0.0; 3]);
    d.use_as(rec);
    d.link = match rec.get("door_link") {
        Some(v) if v.truthy() => py_str(v).trim().into(),
        _ => "".into(),
    };
    let swing = swing_settings(rec);
    d.hang = hang_of(rec, d.half, swing.map_or(1.0, |s| s.1), solver);
    d.swing_max = 0.0;
    if let Some((angle, _, side)) = swing {
        d.swing_max = angle;
        d.swing_cfg = side;
    }
}

/// Only an authored centre that changed rebases a row, keeping the
/// displacement it has travelled.
fn rebase(pos: &mut [f64; 3], original: &mut [f64; 3], authored: [f64; 3]) {
    if *original != authored {
        let travelled = [
            pos[0] - original[0],
            pos[1] - original[1],
            pos[2] - original[2],
        ];
        *original = authored;
        for k in 0..3 {
            pos[k] = original[k] + travelled[k];
        }
    }
}

// ===========================================================================
// The tick
// ===========================================================================

/// `MoverTable.tick_movers(logic, delta)`.
pub fn tick_movers<C: MoverCtx>(cx: &mut C, delta: f64) {
    cx.sync_table();
    cx.table().ticks += 1;
    if cx.table().active_movers.is_empty() {
        return;
    }
    // `_ride`: what the players stand on, decided once for the pass.
    let ride = cx.grounds();
    let mut cursor = 0u32;
    while let Some(row) = next_from(&cx.table().active_movers, cursor) {
        cursor = row + 1;
        fio_prof::tally::rows(1);
        if mover_one(cx, row as usize, delta, &ride) {
            cx.sync_table();
        }
    }
}

/// `LinearMovers._one`. Returns whether it ran code that could have changed
/// another row.
fn mover_one<C: MoverCtx>(cx: &mut C, row: usize, delta: f64, ride: &Grounds) -> bool {
    let io = cx.has_io();
    let t = cx.table();
    let brush = t.movers[row].handle;
    if t.movers[row].on_path {
        if t.paths
            .get(&brush)
            .is_some_and(|p| p.current_node.is_empty())
        {
            // Bound for nowhere, until it is sent somewhere.
            remove_sorted(&mut t.active_movers, row as u32);
            return false;
        }
        update_mover_path(cx, brush, delta);
        return true;
    }
    let was = t.movers[row].stands();
    // Resolved on first use (and with a state created lazily), from the
    // brush as it is then.
    if !t.movers[row].has_state || !t.movers[row].dir_valid {
        let d = cx.brush_direction(brush);
        let m = &mut cx.table().movers[row];
        if !m.has_state {
            m.has_state = true;
            m.progress = 0.0;
            m.forward = true;
        }
        m.direction = d;
        m.dir_valid = true;
    }
    let m = &mut cx.table().movers[row];
    let mut spun = false;
    if m.rotate {
        m.rot_angle = py_mod(m.rot_angle + m.spin_speed * delta, 360.0);
        spun = true;
    }
    let distance = m.distance;
    let step = if distance > 0.0 {
        (m.speed * delta) / distance
    } else {
        0.0
    };
    let was_end = m.progress >= 1.0;
    let was_start = m.progress <= 0.0;
    let mut event: Option<&'static str> = None;
    if m.forward {
        m.progress += step;
        if m.progress >= 1.0 {
            m.progress = 1.0;
            m.forward = false;
            if !was_end && io {
                event = Some("OnFullyOpen");
            }
        }
    } else {
        m.progress -= step;
        if m.progress <= 0.0 {
            m.progress = 0.0;
            m.forward = true;
            if !was_start && io {
                event = Some("OnFullyClosed");
            }
        }
    }
    // The direction is read before the output fires.
    let direction = m.direction;
    if let Some(output) = event {
        if spun {
            cx.table().publish_mover(row);
        }
        cx.fire_brush(brush, output, None);
    }
    let t = cx.table();
    let Some(m) = t.movers.get(row).filter(|m| m.handle == brush) else {
        return event.is_some(); // an input rebuilt the rows
    };
    let e = eased(m.progress);
    let original = m.original;
    let new = [
        original[0] + (direction[0] * distance) * e,
        original[1] + (direction[1] * distance) * e,
        original[2] + (direction[2] * distance) * e,
    ];
    let cur = m.pos;
    carry_riders(
        cx,
        ride,
        brush,
        [new[0] - cur[0], new[1] - cur[1], new[2] - cur[2]],
    );
    let t = cx.table();
    t.store_mover(row, new);
    // Left as it was: so will every tick leave it, until it is written. (A
    // door of the same brush moves it.)
    if event.is_none() && t.movers[row].twin.is_none() && t.movers[row].stands() == was {
        remove_sorted(&mut t.active_movers, row as u32);
    }
    event.is_some()
}

/// `LogicMovers._update_mover_path(idx, brush, delta)`.
fn update_mover_path<C: MoverCtx>(cx: &mut C, brush: Handle, delta: f64) {
    let Some(mut state) = cx.table().paths.get(&brush).cloned() else {
        return;
    };
    if state.current_node.is_empty() {
        return;
    }
    let version = cx.nodes_version();
    let seen = state.seen.take().filter(|(v, _)| Some(*v) == version);
    let node = seen
        .map(|(_, n)| n)
        .or_else(|| cx.path_node(&state.current_node));
    let Some(node) = node else {
        let message = format!(
            "Mover path: node '{}' not found — stopping",
            state.current_node
        );
        cx.log("IO", &message);
        cx.table().stop_path(brush);
        return;
    };
    state.seen = version.map(|v| (v, node.clone()));
    // Writes go to the state object the step started with: one a handler
    // replaced meanwhile keeps its own values.
    fn write_back<C: MoverCtx>(cx: &mut C, brush: Handle, state: &PathState) {
        if let Some(live) = cx.table().paths.get_mut(&brush) {
            if live.serial == state.serial {
                *live = state.clone();
            }
        }
    }
    let position = |cx: &mut C| cx.table().position_of(brush).unwrap_or([0.0; 3]);

    if state.waiting {
        state.wait_remaining -= delta;
        if state.wait_remaining <= 0.0 {
            state.waiting = false;
            let next = cx.path_next(node.thing);
            if !next.is_empty() {
                state.origin = position(cx);
                state.current_node = next.into();
                state.seen = None;
                state.lerp_t = 0.0;
                write_back(cx, brush, &state);
            } else {
                write_back(cx, brush, &state);
                cx.clear_start_on(brush);
                if cx.has_io() {
                    cx.fire_brush(brush, "OnFullyClosed", None);
                }
                cx.table().stop_path(brush);
            }
        } else {
            write_back(cx, brush, &state);
        }
        return;
    }

    let origin = state.origin;
    let target = node.pos;
    let segment = [
        target[0] - origin[0],
        target[1] - origin[1],
        target[2] - origin[2],
    ];
    let segment_len = norm3(segment);
    if segment_len < 1.0 {
        state.lerp_t = 1.0;
    } else {
        let row = version.and_then(|_| cx.table().mover_row(brush));
        let own = row.map(|r| cx.table().movers[r].speed);
        let speed = own.unwrap_or_else(|| cx.brush_speed(brush)) * node.speed;
        state.lerp_t += (speed * delta) / segment_len;
    }
    let riding = cx.grounds();
    if state.lerp_t >= 1.0 {
        state.lerp_t = 1.0;
        write_back(cx, brush, &state);
        let cur = position(cx);
        let move_delta = [target[0] - cur[0], target[1] - cur[1], target[2] - cur[2]];
        cx.table().move_to(brush, target);
        carry_riders(cx, &riding, brush, move_delta);
        let node_name = state.current_node.clone();
        cx.table().reached_nodes.insert(brush, node_name.clone());
        if cx.has_io() {
            cx.fire_brush(brush, "OnPathNodeReached", Some(&node_name));
            cx.fire_brush(brush, "OnFullyOpen", None);
            let name = cx.brush_name(brush);
            cx.fire_thing(node.thing, "OnMoverArrived", Some(&name));
        }
        if state.stop_here {
            cx.clear_start_on(brush);
            cx.table().stop_path(brush);
            return;
        }
        if node.wait_time > 0.0 {
            state.waiting = true;
            state.wait_remaining = node.wait_time;
            write_back(cx, brush, &state);
        } else if let Some(next) = Some(cx.path_next(node.thing)).filter(|n| !n.is_empty()) {
            state.origin = position(cx);
            state.current_node = next.into();
            state.seen = None;
            state.lerp_t = 0.0;
            write_back(cx, brush, &state);
        } else {
            if cx.has_io() {
                cx.fire_brush(brush, "OnFullyClosed", None);
            }
            cx.table().stop_path(brush);
        }
    } else {
        let e = eased(state.lerp_t);
        write_back(cx, brush, &state);
        let new = [
            origin[0] + segment[0] * e,
            origin[1] + segment[1] * e,
            origin[2] + segment[2] * e,
        ];
        let cur = position(cx);
        let move_delta = [new[0] - cur[0], new[1] - cur[1], new[2] - cur[2]];
        cx.table().move_to(brush, new);
        carry_riders(cx, &riding, brush, move_delta);
    }
}

/// `LogicMovers._update_doors` up to the groups: monsters' requests, then
/// `MoverTable.tick_doors(logic, delta)`.
pub fn tick_doors<C: MoverCtx>(cx: &mut C, delta: f64) {
    if !cx.table().monster_requests.is_empty() {
        open_for_monsters(cx);
    }
    cx.sync_table();
    give_way(cx, delta);
    if cx.table().live_doors.is_empty() {
        return;
    }
    let ride = cx.grounds();
    let mut cursor = 0u32;
    while let Some(row) = next_from(&cx.table().live_doors, cursor) {
        cursor = row + 1;
        fio_prof::tally::rows(1);
        if !MoverTable::door_is_live(&cx.table().doors[row as usize]) {
            // Shut and at rest since it was listed.
            remove_sorted(&mut cx.table().live_doors, row);
            continue;
        }
        if door_one(cx, row as usize, delta, &ride) {
            cx.sync_table();
        }
    }
}

/// `Doors._one`.
fn door_one<C: MoverCtx>(cx: &mut C, row: usize, delta: f64, ride: &Grounds) -> bool {
    let io = cx.has_io();
    let t = cx.table();
    let d = &mut t.doors[row];
    let brush = d.handle;
    let distance = d.distance;
    if !d.dir_valid {
        d.direction = unit_direction(d.raw_direction.unwrap_or([0.0, 1.0, 0.0]));
        d.dir_valid = true;
    }
    let direction = d.direction;
    let step = if distance > 0.0 {
        (d.speed * delta) / distance
    } else {
        0.0
    };
    let was = (d.pos.map(f64::to_bits), d.swing_now.to_bits());
    let code = d.code;
    let mut event: Option<&'static str> = None;
    match d.code {
        OPENING => {
            d.progress += step;
            if d.progress >= 1.0 {
                d.progress = 1.0;
                d.code = OPEN;
                d.open_timer = d.open_time;
                event = Some("OnFullyOpen");
            }
        }
        OPEN => {
            d.open_timer -= delta;
            if d.open_timer <= 0.0 {
                d.code = CLOSING;
                event = Some("OnClose");
            } else if d.settled {
                return false;
            }
        }
        CLOSING => {
            d.progress -= step;
            if d.progress <= 0.0 {
                d.progress = 0.0;
                d.code = CLOSED;
                event = Some("OnFullyClosed");
            }
        }
        _ => {}
    }
    if d.code != code {
        t.recoded.push(row as u32);
        t.doors[row].settled = false;
    }
    let fired = event.is_some() && io;
    if fired {
        cx.fire_brush(brush, event.unwrap(), None);
    }
    let t = cx.table();
    let Some(d) = t.doors.get(row).filter(|d| d.handle == brush) else {
        return fired;
    };
    let progress = d.progress;
    let original = d.original;
    let mut new = [
        original[0] + (direction[0] * distance) * progress,
        original[1] + (direction[1] * distance) * progress,
        original[2] + (direction[2] * distance) * progress,
    ];
    if t.is_swing(row) {
        let (centre, angle) = t.swing_pose(row, progress);
        new = centre;
        t.swing_store(row, angle, progress);
    }
    let cur = t.doors[row].pos;
    carry_riders(
        cx,
        ride,
        brush,
        [new[0] - cur[0], new[1] - cur[1], new[2] - cur[2]],
    );
    let t = cx.table();
    t.store_door(row, new);
    let d = &mut t.doors[row];
    let stood = event.is_none()
        && d.twin.is_none()
        && was == (d.pos.map(f64::to_bits), d.swing_now.to_bits());
    if stood && d.code == OPEN {
        d.settled = true;
    } else if stood && !matches!(d.code, OPENING | CLOSING) {
        // Stopped: nothing more happens until something writes it.
        remove_sorted(&mut t.live_doors, row as u32);
    }
    fired
}

/// `Doors.give_way(logic, delta)`: doors do not move into a player.
fn give_way<C: MoverCtx>(cx: &mut C, delta: f64) {
    let t = cx.table();
    if t.doors.is_empty() {
        t.waiting.clear();
        return;
    }
    let mut rows = std::mem::take(&mut t.scratch_rows);
    rows.clear();
    // The moving rows are among the live ones.
    fio_prof::tally::rows(t.live_doors.len());
    for &r in &t.live_doors {
        let c = t.doors[r as usize].code;
        if c == OPENING || c == CLOSING {
            rows.push(r);
        }
    }
    if rows.is_empty() && t.waiting.is_empty() {
        t.scratch_rows = rows;
        return; // the usual tick
    }
    let mut players = std::mem::take(&mut t.scratch_players);
    players.clear();
    cx.player_boxes(&mut players);
    let t = cx.table();
    // Waiting rows that moved on (Open, Close) are forgotten; the rest are
    // looked at after the moving ones.
    let mut k = 0;
    while k < t.waiting.len() {
        let r = t.waiting[k];
        if t.doors[r as usize].code != STOPPED {
            t.doors[r as usize].waiting = false;
            t.waiting.remove(k);
        } else {
            rows.push(r);
            k += 1;
        }
    }
    if players.is_empty() {
        for k in 0..t.waiting.len() {
            let r = t.waiting[k] as usize;
            t.doors[r].waiting = false;
            t.set_door_code(r, OPENING);
        }
        t.waiting.clear();
    } else {
        for &r in &rows {
            let row = r as usize;
            let t = cx.table();
            let d = &t.doors[row];
            if !d.has_state || !d.dir_valid {
                continue; // the walk resolves these first
            }
            let brush = d.handle;
            let opening = d.code != CLOSING;
            let is_waiting = d.waiting;
            let blocked = in_the_way(cx, row, opening, delta, &players);
            let t = cx.table();
            if is_waiting {
                if !blocked {
                    t.doors[row].waiting = false;
                    t.waiting.retain(|&w| w != r);
                    t.set_door_code(row, OPENING);
                }
            } else if blocked && opening {
                t.doors[row].waiting = true;
                t.waiting.push(r);
                t.set_door_code(row, STOPPED);
            } else if blocked {
                // A closing door turns back, with the leaves linked to it.
                // (The linked leaves are listed before any turns: rare.)
                let mut linked: Vec<(usize, Handle)> = Vec::new();
                if !t.doors[row].link.is_empty() {
                    let link = &t.doors[row].link;
                    // (One that closes is among the live.)
                    for &other in &t.live_doors {
                        let other = other as usize;
                        let o = &t.doors[other];
                        if other != row && o.code == CLOSING && o.link == *link {
                            linked.push((other, o.handle));
                        }
                    }
                }
                turn_back(cx, row, brush);
                for (other, leaf) in linked {
                    turn_back(cx, other, leaf);
                }
            }
        }
    }
    let t = cx.table();
    t.scratch_rows = rows;
    t.scratch_players = players;
}

fn turn_back<C: MoverCtx>(cx: &mut C, row: usize, leaf: Handle) {
    cx.table().set_door_code(row, OPENING);
    if cx.has_io() {
        cx.fire_brush(leaf, "OnOpen", None);
    }
    cx.door_opened(leaf);
}

/// `Doors._in_the_way(row, brush, opening, delta, players)`.
fn in_the_way<C: MoverCtx>(
    cx: &mut C,
    row: usize,
    opening: bool,
    delta: f64,
    players: &[([f64; 3], [f64; 3], Option<Handle>)],
) -> bool {
    let t = cx.table();
    let d = &t.doors[row];
    let brush = d.handle;
    let distance = d.distance;
    if distance <= 0.0 {
        return false;
    }
    let progress = d.progress;
    let step = d.speed * delta / distance;
    let after = if opening {
        f64::min(1.0, progress + step)
    } else {
        f64::max(0.0, progress - step)
    };
    if after == progress {
        return false;
    }
    let hang = d.hang;
    if !t.leaves_are_boxes && !t.is_swing(row) && hang.yaw != 0.0 {
        // A leaf at an angle, slid: against itself, as below.
        let (at, mv) = (d.pos, distance * (after - progress));
        let next = std::array::from_fn(|k| at[k] + d.direction[k] * mv);
        return players.iter().any(|(p_lo, p_hi, ground)| {
            let into = |at| leaf_into((at, 0.0), &hang, p_lo, p_hi);
            *ground != Some(brush) && into(next) > TOUCH.max(into(at))
        });
    }
    if t.is_swing(row) && after > 0.0 && !t.leaves_are_boxes {
        // The leaf as it is turned, against the round the player is to what
        // is turned: one that swings away from them is not stopped, however
        // near they are, and neither is one that takes itself off them.
        let (now, next) = (t.swing_pose(row, progress), t.swing_pose(row, after));
        return players.iter().any(|(p_lo, p_hi, ground)| {
            let into = |pose| leaf_into(pose, &hang, p_lo, p_hi);
            *ground != Some(brush) && into(next) > TOUCH.max(into(now))
        });
    }
    let (lo, hi) = if t.is_swing(row) {
        let (c, angle) = t.swing_pose(row, after);
        let h = turned_half_now(d.half[0], d.half[1], d.half[2], 0.0, 1.0, 0.0, angle);
        (
            [c[0] - h[0], c[1] - h[1], c[2] - h[2]],
            [c[0] + h[0], c[1] + h[1], c[2] + h[2]],
        )
    } else {
        let mv = distance * (after - progress);
        let dir = d.direction;
        let shift = [dir[0] * mv, dir[1] * mv, dir[2] * mv];
        let b = cx.world_bounds(brush);
        (
            [b[0] + shift[0], b[1] + shift[1], b[2] + shift[2]],
            [b[3] + shift[0], b[4] + shift[1], b[5] + shift[2]],
        )
    };
    for (p_lo, p_hi, ground) in players {
        if *ground == Some(brush) {
            continue; // riding it
        }
        if (0..3).all(|k| lo[k] < p_hi[k] - TOUCH && hi[k] > p_lo[k] + TOUCH) {
            return true;
        }
    }
    false
}

/// How far a leaf turned to `(centre, angle°)` is into a player: as round as they
/// are wide, to what is turned. Below 0: apart.
fn leaf_into((c, angle): ([f64; 3], f64), hang: &Hang, p_lo: &[f64; 3], p_hi: &[f64; 3]) -> f64 {
    let half = hang.half;
    let up = f64::min(p_hi[1] - (c[1] - half[1]), c[1] + half[1] - p_lo[1]);
    let radius = f64::min(p_hi[0] - p_lo[0], p_hi[2] - p_lo[2]) / 2.0;
    let r = (angle + hang.yaw).to_radians();
    let (cs, sn) = (det::cos(r), det::sin(r));
    let (dx, dz) = (
        (p_lo[0] + p_hi[0]) / 2.0 - c[0],
        (p_lo[2] + p_hi[2]) / 2.0 - c[2],
    );
    // Turned back, as `swing_pose` turns.
    let (x, z) = (
        (dx * cs - dz * sn).abs() - half[0],
        (dx * sn + dz * cs).abs() - half[2],
    );
    let apart = if x > 0.0 && z > 0.0 {
        det::hypot(x, z)
    } else {
        f64::max(x, z)
    };
    f64::min(up, radius - apart)
}

/// `LogicMovers._trigger_door_open(door_idx, brush, at)`.
pub fn trigger_door_open<C: MoverCtx>(cx: &mut C, brush: Handle, at: Option<[f64; 3]>) {
    let Some(row) = cx.table().door_row(brush) else {
        // A stray state (no row): opened, never walked.
        if let Some(f) = cx.table().fallback_doors.get_mut(&brush) {
            if f.code == CLOSED || f.code == CLOSING {
                f.code = OPENING;
                if cx.has_io() {
                    cx.fire_brush(brush, "OnOpen", None);
                }
                cx.door_opened(brush);
            }
        }
        return;
    };
    let d = &cx.table().doors[row];
    if !d.has_state {
        return;
    }
    if d.code == CLOSED || d.code == CLOSING {
        aim_door_swing(cx, row, at);
        cx.table().set_door_code(row, OPENING);
        if cx.has_io() {
            cx.fire_brush(brush, "OnOpen", None);
        }
        cx.door_opened(brush);
    }
}

/// `LogicMovers.aim_door_swing(door_idx, at)`: away from `at`, by default
/// the player.
pub fn aim_door_swing<C: MoverCtx>(cx: &mut C, row: usize, at: Option<[f64; 3]>) {
    if !cx.table().is_swing(row) {
        return;
    }
    let at = at.or_else(|| cx.player_pos());
    cx.table().aim_swing(row, at);
}

/// `LogicMovers._open_for_monsters()`.
fn open_for_monsters<C: MoverCtx>(cx: &mut C) {
    // Rows whose open timer was topped up this pass (`held`): few.
    let mut held: [u32; 8] = [u32::MAX; 8];
    let mut n_held = 0;
    while let Some((brush, at, hold)) = cx.table().monster_requests.pop_front() {
        let Some(row) = cx.table().door_row(brush) else {
            continue;
        };
        if cx.door_barred(brush) {
            continue;
        }
        let code = cx.table().doors[row].code;
        if code == CLOSED || code == CLOSING {
            trigger_door_open(cx, brush, Some(at));
        } else if code == OPEN && hold > 0.0 && !held[..n_held].contains(&(row as u32)) {
            if n_held < held.len() {
                held[n_held] = row as u32;
                n_held += 1;
            }
            let d = &mut cx.table().doors[row];
            if d.open_timer < hold {
                d.open_timer = hold;
            }
        }
    }
}

/// The default [`MoverCtx::world_bounds`]: the brush's derived bounds with
/// the table's transform.
pub fn brush_world_bounds(
    world: &World,
    solver: &dyn Solver,
    table: &MoverTable,
    brush: Handle,
) -> [f64; 6] {
    match world.brushes.record(brush) {
        Some(rec) => world_bounds(rec, solver, table.runtime(brush).as_ref()),
        None => [0.0; 6],
    }
}

/// `_unit_direction(brush.get('direction', [0, 1, 0]))`.
pub fn authored_direction(rec: &Map) -> [f64; 3] {
    unit_direction(vec3_of(rec.get("direction"), [0.0, 1.0, 0.0]))
}

#[cfg(test)]
mod tests {
    //! Ported from `tests/logic/test_logic_movers.py` and the settings cases
    //! of `tests/logic/test_swing_doors.py`.
    use super::*;
    use fio_geometry::GeoCache;

    fn table(brushes: &str) -> (World, MoverTable) {
        let text = format!(r#"{{"version":5,"brushes":[{brushes}],"things":[]}}"#);
        let world = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
        let mut t = MoverTable::default();
        t.init(&world, &GeoCache::new());
        (world, t)
    }

    fn rec(text: &str) -> Map {
        match fio_json::parse(text).unwrap() {
            Value::Object(m) => m,
            _ => panic!("not an object"),
        }
    }

    #[test]
    fn a_repeating_mover_gets_a_state_and_a_move_once_mover_does_not() {
        let (_, t) = table(
            r#"{"name":"lift","is_mover":true,"pos":[0,10,0],"size":[8,8,8]},
               {"name":"once","is_mover":true,"move_once":true,"pos":[0,0,0],"size":[8,8,8]},
               {"name":"wall","pos":[50,0,0],"size":[8,8,8]}"#,
        );
        assert_eq!(t.movers.len(), 2);
        assert!(t.movers[0].has_state && t.movers[0].forward);
        assert_eq!(t.movers[0].progress, 0.0);
        assert!(!t.movers[1].has_state);
        assert!(t.doors.is_empty());
    }

    #[test]
    fn a_door_takes_its_direction_speed_and_distance_less_its_lip() {
        let (_, t) = table(
            r#"{"name":"gate","is_door":true,"pos":[0,0,0],"size":[8,8,8],"door_direction":"east","door_speed":64,"door_distance":128,"door_lip":8},
               {"is_door":true,"pos":[40,0,0],"size":[8,8,8],"door_direction":"nonsense"}"#,
        );
        let d = &t.doors[0];
        assert_eq!(d.code, CLOSED);
        assert_eq!(d.speed, 64.0);
        assert_eq!(d.distance, 120.0);
        assert_eq!(d.raw_direction, Some([1.0, 0.0, 0.0]));
        assert_eq!(t.doors[1].raw_direction, Some([0.0, 1.0, 0.0]));
    }

    /// `brush` turned about the middle of the world, as the editor turns it.
    fn turned(brush: &str, angle: f64) -> String {
        let mut r = rec(brush);
        let (up, middle) = (fio_math::DVec3::Y, fio_math::DVec3::ZERO);
        assert!(fio_geometry::brush::rotate_brush(
            &mut r,
            angle,
            up,
            Some(middle)
        ));
        fio_json::dumps_compact(&Value::Object(r))
    }

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6)
    }

    #[test]
    fn a_door_slides_a_way_of_its_own() {
        let (_, t) = table(
            r#"{"is_door":true,"pos":[0,0,0],"size":[8,8,8],"door_direction":[3,0,-4],"door_distance":50}"#,
        );
        let d = &t.doors[0];
        assert_eq!((d.direction, d.distance), ([0.6, 0.0, -0.8], 50.0));
        assert_eq!(d.raw_direction, Some([0.6, 0.0, -0.8]));
    }

    /// A leaf at an angle does what the straight one does, turned: its hinge
    /// is at the same edge, it opens the same way, and what is in its way is.
    #[test]
    fn a_leaf_at_an_angle_hangs_on_its_own_edge() {
        let (sn, cs) = det::sin_cos(35f64.to_radians());
        let turn = |p: [f64; 3]| [p[0] * cs + p[2] * sn, p[1], p[2] * cs - p[0] * sn];
        for size in ["[110,208,6]", "[6,208,110]"] {
            for hinge in ["min", "max"] {
                for side in ["positive", "negative"] {
                    let leaf = format!(
                        r#"{{"is_door":true,"door_mode":"swing","door_swing_angle":95,"door_hinge":"{hinge}","door_swing_side":"{side}","pos":[100,104,-40],"size":{size}}}"#
                    );
                    let (_, was) = table(&leaf);
                    let (_, now) = table(&turned(&leaf, 35.0));
                    assert_eq!(was.doors[0].hang.yaw, 0.0);
                    assert!((now.doors[0].distance - was.doors[0].distance).abs() < 1e-6);
                    for progress in [0.0, 0.3, 1.0] {
                        let ((a, spun), (b, spins)) =
                            (was.swing_pose(0, progress), now.swing_pose(0, progress));
                        assert_eq!(spun, spins, "{size} {hinge} {side}");
                        assert!(near(turn(a), b), "{size} {hinge} {side}: {a:?} {b:?}");
                        for x in [0.0, 60.0, 100.0, 140.0, 200.0] {
                            for z in [-140.0, -70.0, -40.0, 10.0, 60.0] {
                                let into = |t: &MoverTable, pose, p: [f64; 3]| {
                                    let (lo, hi) = (p.map(|v| v - 16.0), p.map(|v| v + 16.0));
                                    leaf_into(pose, &t.doors[0].hang, &lo, &hi)
                                };
                                let p = [x, 80.0, z];
                                let (a, b) =
                                    (into(&was, (a, spun), p), into(&now, (b, spins), turn(p)));
                                assert!((a - b).abs() < 1e-6, "{size} {p:?}: {a} {b}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_moved_row_is_placed_by_its_runtime_and_reset_puts_it_back() {
        let (world, mut t) = table(
            r#"{"is_mover":true,"pos":[10,20,30],"size":[8,8,8]},
               {"is_door":true,"pos":[1,2,3],"size":[8,8,8]}"#,
        );
        let (m, d) = (world.brushes.handle(0), world.brushes.handle(1));
        assert!(t.runtime(m).is_none());
        let g0 = t.generation();
        assert!(t.move_to(m, [100.0, 200.0, 300.0]));
        assert_eq!(t.runtime(m).unwrap().centre, [100.0, 200.0, 300.0]);
        assert_eq!(t.position_of(m), Some([100.0, 200.0, 300.0]));
        let g1 = t.generation();
        assert_ne!(g0, g1);
        // The same place again is not a new pose.
        assert!(t.move_to(m, [100.0, 200.0, 300.0]));
        assert_eq!(t.generation(), g1);
        assert!(t.restore_placement(d, [50.0, 60.0, 70.0], 0.0));
        assert_eq!(t.runtime(d).unwrap().centre, [50.0, 60.0, 70.0]);
        let mut moved = Vec::new();
        t.take_moved(&mut moved);
        assert_eq!(moved, vec![m, d]);
        // A brush with no row is nobody's to move.
        assert!(!t.move_to(d, [0.0; 3]));
        t.reset();
        assert!(t.runtime(m).is_none() && t.runtime(d).is_none());
        assert!(t.movers.is_empty() && t.doors.is_empty());
        assert_ne!(t.generation(), g1);
    }

    #[test]
    fn a_spinning_mover_hands_over_its_axis_and_angle() {
        let (world, mut t) = table(r#"{"is_mover":true,"pos":[0,0,0],"size":[8,8,8]}"#);
        let m = world.brushes.handle(0);
        t.movers[0].rot_axis = [0.0, 0.0, 1.0];
        assert!(t.restore_placement(m, [0.0, 0.0, 0.0], 45.0));
        let rt = t.runtime(m).unwrap();
        assert_eq!(
            (rt.centre, rt.axis, rt.angle),
            ([0.0; 3], [0.0, 0.0, 1.0], 45.0)
        );
    }

    #[test]
    fn door_codes_and_names_agree() {
        for name in ["closed", "opening", "open", "closing", "stopped"] {
            assert_eq!(door_state_name(door_code(name)), name);
        }
        assert_eq!(door_code("ajar"), OTHER);
    }

    #[test]
    fn the_ease_is_pythons() {
        assert_eq!(eased(0.0), 0.0);
        assert_eq!(eased(0.25), 0.0625);
        assert_eq!(eased(0.5), 0.5);
        assert_eq!(eased(1.0), 1.0);
        // 1 - pow(-2*0.7 + 2, 3) / 2 with libm's pow (CPython: 0.8919999999999999).
        assert_eq!(eased(0.7).to_bits(), 0.8919999999999999f64.to_bits());
    }

    #[test]
    fn the_norm_is_the_fused_dot() {
        assert_eq!(norm3([3.0, 4.0, 0.0]), 5.0);
        assert_eq!(unit_direction([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
        assert_eq!(unit_direction([0.0, 0.0, -2.0]), [0.0, 0.0, -1.0]);
        let d = [0.1, 0.7, -0.3];
        assert_eq!(
            norm3(d),
            d[2].mul_add(d[2], d[1].mul_add(d[1], d[0] * d[0])).sqrt()
        );
    }

    #[test]
    fn swing_settings_read_the_mode_the_clamped_angle_the_hinge_and_the_side() {
        assert_eq!(swing_settings(&rec(r#"{"is_door":true}"#)), None);
        assert_eq!(swing_settings(&rec(r#"{"door_mode":"slide"}"#)), None);
        assert_eq!(
            swing_settings(&rec(r#"{"door_mode":" Swing "}"#)),
            Some((90.0, -1.0, 0))
        );
        assert_eq!(
            swing_settings(&rec(
                r#"{"door_mode":"swing","door_swing_angle":400,"door_hinge":"max","door_swing_side":"Negative"}"#
            )),
            Some((180.0, 1.0, -1))
        );
        assert_eq!(
            swing_settings(&rec(
                r#"{"door_mode":"swing","door_swing_angle":0,"door_swing_side":"positive"}"#
            )),
            Some((1.0, -1.0, 1))
        );
    }

    #[test]
    fn the_sorted_row_lists_keep_order_and_resume_after_a_cursor() {
        let mut l = Vec::new();
        for r in [5, 1, 3, 3] {
            insert_sorted(&mut l, r);
        }
        assert_eq!(l, [1, 3, 5]);
        assert_eq!(next_from(&l, 0), Some(1));
        assert_eq!(next_from(&l, 4), Some(5));
        assert_eq!(next_from(&l, 6), None);
        remove_sorted(&mut l, 3);
        remove_sorted(&mut l, 9);
        assert_eq!(l, [1, 5]);
    }

    #[test]
    fn a_swing_door_shut_from_its_negative_side_keeps_the_signed_zero() {
        // `publish` writes `swing_now` as it is: -0.0 after swinging back.
        let (world, mut t) =
            table(r#"{"is_door":true,"door_mode":"swing","pos":[0,0,0],"size":[64,64,4]}"#);
        let d = world.brushes.handle(0);
        t.doors[0].swing_now = -0.0;
        let at = t.doors[0].original;
        t.store_door(0, at);
        let rt = t.runtime(d).unwrap();
        assert!(rt.angle == 0.0 && rt.angle.is_sign_negative());
        assert_eq!(rt.centre, at);
        t.doors[0].swing_now = 0.0;
        t.store_door(0, at);
        assert!(t.runtime(d).is_none());
    }
}

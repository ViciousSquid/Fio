//! World streaming: a large map kept live only around the player.
//!
//! Streaming is a core system of the engine, switched on by one thing in the
//! map: a `BigWorld` entity (saved by Python as `BigWorldSettings`). No such
//! entity, no streaming, and nothing here runs. Its fields are the
//! configuration ([`Config`]).
//!
//! Behavioural reference (the Python engine ships this as a plugin):
//!
//! * `plugins/bigworld/config.py` -- `FIELDS`, `coerce`,
//!   `config_from_properties`, `effective_streaming_radii`;
//! * `plugins/bigworld/manager.py::BigWorldManager` -- the cell index, the
//!   active set with hysteresis, reference-counted activation, re-filing of
//!   things that walked into another cell ([`Cells`]);
//! * `plugins/bigworld/tiers.py::TierClassifier` -- the simulation tier
//!   stamped on each resident thing ([`Tiers`]);
//! * `plugins/bigworld/runtime.py::BigWorldSession` -- Play: everything is
//!   parked (hidden and disabled), then the cells round the player are
//!   switched on, and from then on only what a cell crossing brings in or
//!   drops is touched ([`Streaming`]). Python writes that into the records
//!   and keeps what it overwrote beside it; here it is a flag of each
//!   object's column (`World::park_brushes`, `World::park_things`), and the
//!   tier a column of its own: a record says what the map says, parked or
//!   not, and Stop has nothing of the streaming's to put back;
//! * `plugins/bigworld/editor_streaming.py::EditorCellStream.local_data` --
//!   Edit: the editor holds only the records resident around the
//!   PlayerStart ([`edit_view`], for what Python recorded). Fio's own
//!   editor holds the whole map and streams it as Play does, round its
//!   camera ([`editor`]).
//!
//! While a player is seen from overhead, the radii round them, the tiers and
//! how far they see are fitted to their screen ([`fit`]).
//!
//! # Layout and cost
//!
//! Brushes and things are indexed by their store slot; a cell is a dense id
//! with three slot lists. Activation is reference counted in flat arrays.
//! A tick costs one cell-of-point compare until the player crosses a cell
//! edge; a crossing costs the candidate cells of the two radii plus the
//! objects that entered or left -- never the size of the world. The one
//! pass over the whole world is at Play start (index, park everything), as
//! in Python.
//!
//! What comes and goes during Play (a spawner's things, debris, a pickup) is
//! filed and forgotten as the world's epoch moves ([`Cells::sync_things`],
//! `sync_world`): one pass over the handles then, a compare on any other
//! tick. A cutscene's own actors are left alone (Python parks those far from
//! the player, out of the cutscene's sight).
//!
//! # Not ported
//!
//! * The renderer's visual horizon widening residency
//!   (`effective_streaming_radii`): the view is bounded to the activation
//!   radius ([`Streaming::view_limit`]), so there is never anything to widen.
//! * Monsters off an overhead screen thinking five times a second
//!   (`MonsterAI._offscreen_rows`): here all that are live think as ever.
//! * The debug overlay. Python's deferred model collision
//!   (`on_play_prepare`, `_queue_builds`, `_drain_builds`) is
//!   `crate::approach`, which makes the bodies as players come near too; its
//!   disk session (`streaming.py`) is replaced by [`paging`], and its cell
//!   delta registry (`persistence.py`, `commit_cell`) by the write log each
//!   record takes with it; savegames have Python's per-cell shape
//!   (`crate::savegame`).
//! * Terrain chunk streaming (`terrain_stream`, `terrain_stream_radius`):
//!   chunks are a renderer's; `terrain_fill` re-bounds the terrain
//!   ([`Streaming::terrain_extent`]), which is what collision sees.
//! * Two things of one `id` were one object to Python's index. Here no two
//!   have one: the World gives the second an id of its own as it comes.

pub mod bubble;
pub mod editor;
pub mod fit;
pub mod page_store;
pub mod paging;
mod play;

use fio_world::fasthash::{FastMap as HashMap, FastSet as HashSet};

use fio_geometry::placement;
use fio_geometry::Solver;
use fio_json::{Map, Value};
use fio_world::journal::{Cursor, Drained, ALL, FACING, MOVED, SHAPE, TURNED};
use fio_world::spatial::{
    cell_distance_sq, cell_of_point, cell_range, cells_in, cells_within, Cell, Range, CELL_SIZE,
    MOST_CELLS, NO_TIER, TIER_ACTIVE, TIER_DISTANT, TIER_DORMANT, TIER_NEAR,
};
use fio_world::store::Parked;
use fio_world::{Handle, ObjectRef, World};

use crate::writes::WriteLog;

/// The entity type that switches streaming on, and the name Python saves it
/// under (both normalised: lower case, no underscores).
pub const SWITCH_TYPE: &str = "bigworld";
pub const LEGACY_SWITCH_TYPE: &str = "bigworldsettings";

/// `DEFAULT_PERSISTENT_TYPES`: things that are never parked.
pub const PERSISTENT_TYPES: [&str; 10] = [
    "worldmanager",
    "gamestate",
    "globalscript",
    "questcontroller",
    "logicstate",
    "logickeyvaluestore",
    "logicrelay",
    "logicdice",
    "logicswap",
    // What a player is to do is so wherever it was placed.
    "goal",
];

/// `tiers.TIER_HYSTERESIS`.
pub const TIER_HYSTERESIS: f64 = 0.125;

/// `BigWorldSession.INFINITE_HALF_EXTENT`.
pub const INFINITE_HALF_EXTENT: f64 = 1.0e7;

/// Rows from which the index reads the records on every core.
const INDEX_PARALLEL_MIN: usize = 512;

const NONE: u32 = u32::MAX;

/// Whether `t` is the type `normal`: `_normalise_type` (lower case,
/// underscores dropped) and compare.
fn is_type(t: &str, normal: &str) -> bool {
    if !t.is_ascii() {
        return t.replace('_', "").to_lowercase() == normal;
    }
    let mut letters = normal.bytes();
    let of = |b: &u8| b.to_ascii_lowercase();
    let alike = t.as_bytes().iter().filter(|&&b| b != b'_').map(of);
    alike.into_iter().all(|b| letters.next() == Some(b)) && letters.next().is_none()
}

fn is_switch_type(t: &str) -> bool {
    is_type(t, SWITCH_TYPE) || is_type(t, LEGACY_SWITCH_TYPE)
}

/// A thing's type as the index reads it: `properties["type"]`, else the
/// record's own.
fn type_of<'a>(world: &'a World, row: usize) -> &'a str {
    match world.things.props[row].get("type").and_then(Value::as_str) {
        Some(t) if !t.is_empty() => t,
        _ => &world.things.kind[row],
    }
}

/// The rows of the map's `BigWorld` entities, as far as row `last`.
fn switch_rows(world: &World, last: usize) -> impl Iterator<Item = usize> + '_ {
    let end = last.saturating_add(1).min(world.things.len());
    (0..end).filter(|&r| is_switch_type(type_of(world, r)))
}

/// The row of the map's streaming switch (`find_settings_thing`): of its
/// `BigWorld` entities the first that is enabled, else the first. (Python
/// takes the first, and streams nothing when that one is switched off.)
pub fn switch_row(world: &World) -> Option<usize> {
    let mut rows = switch_rows(world, usize::MAX).peekable();
    let first = rows.peek().copied()?;
    let enabled = |&r: &usize| Config::from_props(&world.things.props[r]).enabled;
    Some(rows.find(enabled).unwrap_or(first))
}

/// `str(value)` for the scalars a property can hold, as `_as_bool` reads it.
fn py_str(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Int(i) => i.to_string(),
        Value::BigInt(s) => s.to_string(),
        Value::Float(f) if f.fract() == 0.0 && f.is_finite() && f.abs() < 1e16 => format!("{f:.1}"),
        Value::Float(f) => f.to_string(),
        _ => String::new(),
    }
}

/// `config._as_bool`.
fn as_bool(v: Option<&Value>, default: bool) -> bool {
    match v {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(v) => matches!(
            py_str(v).trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
    }
}

/// `config._as_float`: `float(value)`, the default when that raises.
fn as_float(v: Option<&Value>, default: f64) -> f64 {
    match v {
        None => default,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Int(i)) => *i as f64,
        Some(Value::Float(f)) => *f,
        Some(Value::BigInt(s)) => s.parse().unwrap_or(default),
        Some(Value::Str(s)) => {
            let t = s.trim().replace('_', "");
            match t.to_lowercase().as_str() {
                "inf" | "+inf" | "infinity" | "+infinity" => f64::INFINITY,
                "-inf" | "-infinity" => f64::NEG_INFINITY,
                "nan" | "+nan" | "-nan" => f64::NAN,
                _ => t.parse().unwrap_or(default),
            }
        }
        Some(_) => default,
    }
}

/// A map's streaming configuration (`config.FIELDS`, in their order), read
/// from the switch entity's properties with each field's own default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub editor_streaming: bool,
    pub activation_radius: f64,
    pub deactivation_radius: f64,
    pub sim_near_radius: f64,
    pub show_cell_debug: bool,
    pub terrain_fill: bool,
    pub terrain_infinite: bool,
    pub terrain_stream_radius: f64,
    pub terrain_stream: bool,
    /// Python's switch for its experimental disk session. Every map Python
    /// saves carries its default (`false`), so it says nothing about what
    /// the map wants, and is read by nothing here.
    pub disk_streaming: bool,
    /// Rust-only: keep the whole world in memory in Play. Without it what
    /// is far from the player is on the disk ([`paging`]).
    pub keep_in_memory: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: true,
            editor_streaming: true,
            activation_radius: 2048.0,
            deactivation_radius: 2304.0,
            sim_near_radius: 1024.0,
            show_cell_debug: false,
            terrain_fill: false,
            terrain_infinite: false,
            terrain_stream_radius: 0.0,
            terrain_stream: false,
            disk_streaming: false,
            keep_in_memory: false,
        }
    }
}

impl Config {
    /// `config_from_properties(props)`.
    pub fn from_props(props: &Map) -> Config {
        let d = Config::default();
        let b = |k: &str, default: bool| as_bool(props.get(k), default);
        let f = |k: &str, default: f64| as_float(props.get(k), default);
        // One that is no radius (0, negative, no number) is the default's:
        // Python's 0 leaves the player one live cell in an empty world that
        // is drawn as far as if it were all there.
        let radius = |k: &str, default: f64| Some(f(k, default)).filter(|v| *v > 0.0);
        let activation_radius =
            radius("activation_radius", d.activation_radius).unwrap_or(d.activation_radius);
        let deactivation = radius("deactivation_radius", d.deactivation_radius).unwrap_or(0.0);
        Config {
            enabled: b("enabled", d.enabled),
            editor_streaming: b("editor_streaming", d.editor_streaming),
            activation_radius,
            // max(deactivation, activation), as Python's max orders it.
            deactivation_radius: if activation_radius > deactivation {
                activation_radius
            } else {
                deactivation
            },
            sim_near_radius: f("sim_near_radius", d.sim_near_radius),
            show_cell_debug: b("show_cell_debug", d.show_cell_debug),
            terrain_fill: b("terrain_fill", d.terrain_fill),
            terrain_infinite: b("terrain_infinite", d.terrain_infinite),
            terrain_stream_radius: f("terrain_stream_radius", d.terrain_stream_radius),
            terrain_stream: b("terrain_stream", d.terrain_stream),
            disk_streaming: b("disk_streaming", d.disk_streaming),
            keep_in_memory: b("keep_in_memory", d.keep_in_memory),
        }
    }

    /// The configuration of `world`, when it has a switch entity.
    pub fn of(world: &World) -> Option<Config> {
        switch_row(world).map(|r| Config::from_props(&world.things.props[r]))
    }
}

/// A light whose radius is more cells than this is a global.
const GLOBAL_LIGHT_CELLS: f64 = 128.0;

/// A light volume's type, and how far past its box it still lights (the
/// renderer's `VOLUME_EDGE`).
const LIGHT_VOLUME: &str = "lightvolume";
const LIGHT_VOLUME_EDGE: f64 = 16.0;

/// The cells of nothing.
const NOWHERE: Range = (0, 0, -1, -1);

/// The slot of a brush, and where it is now: `None` when it is gone.
type Refiled = (u32, Option<(Handle, Range)>);

/// Whether `c` is one of [`cells_in`]`(range)`.
fn in_range((x0, z0, x1, z1): Range, c: Cell) -> bool {
    let (x, z) = (c.0 - x0, c.1 - z0);
    let nth = x.saturating_mul(z1 - z0 + 1).saturating_add(z);
    x >= 0 && z >= 0 && c.0 <= x1 && c.1 <= z1 && nth < MOST_CELLS as i64
}

/// How a thing is filed (`BigWorldManager.add_thing`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filing {
    /// Not in the index (a free slot).
    None,
    /// A global: always live.
    Persistent,
    /// A light: filed in every cell its radius reaches.
    Light,
    /// A point entity: filed in the one cell it stands in.
    Point,
}

/// The slots switched on, each knowing its place, so that switching one off
/// is no search (thousands leave in one crossing).
#[derive(Clone, Debug, Default)]
struct Live {
    slots: Vec<u32>,
    /// By slot, its place in `slots`; [`NONE`]: not in it.
    at: Vec<u32>,
}

impl Live {
    fn push(&mut self, slot: u32) {
        grow(&mut self.at, slot as usize, NONE);
        self.at[slot as usize] = self.slots.len() as u32;
        self.slots.push(slot);
    }

    /// Take `slot`'s place out of the index.
    fn take(&mut self, slot: u32) -> Option<usize> {
        let at = self.at.get_mut(slot as usize)?;
        let i = std::mem::replace(at, NONE);
        (i != NONE).then_some(i as usize)
    }

    /// Out, the last one in its place.
    fn swap_remove(&mut self, slot: u32) {
        if let Some(i) = self.take(slot) {
            self.slots.swap_remove(i);
            if let Some(&moved) = self.slots.get(i) {
                self.at[moved as usize] = i as u32;
            }
        }
    }

    /// Out, the others in their order.
    fn remove(&mut self, slot: u32) {
        if let Some(i) = self.take(slot) {
            self.slots.remove(i);
            for (n, &later) in self.slots.iter().enumerate().skip(i) {
                self.at[later as usize] = n as u32;
            }
        }
    }
}

/// What one update switched on and off (`ActivationDelta`). Slots.
#[derive(Clone, Debug, Default)]
pub struct Delta {
    pub changed: bool,
    pub entering_cells: Vec<Cell>,
    pub leaving_cells: Vec<Cell>,
    pub brushes_entering: Vec<u32>,
    pub brushes_leaving: Vec<u32>,
    pub things_entering: Vec<u32>,
    pub things_leaving: Vec<u32>,
    pub lights_entering: Vec<u32>,
    pub lights_leaving: Vec<u32>,
    pub things_refiled: Vec<u32>,
}

impl Delta {
    fn clear(&mut self) {
        self.changed = false;
        self.entering_cells.clear();
        self.leaving_cells.clear();
        self.brushes_entering.clear();
        self.brushes_leaving.clear();
        self.things_entering.clear();
        self.things_leaving.clear();
        self.lights_entering.clear();
        self.lights_leaving.clear();
        self.things_refiled.clear();
    }
}

/// What is live: `(active, all)` of each kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub player_cell: Option<Cell>,
    pub loaded_cells: usize,
    pub brushes: (usize, usize),
    pub entities: (usize, usize),
    pub lights: (usize, usize),
}

/// The cell index and the active set (`BigWorldManager`).
#[derive(Clone, Debug)]
pub struct Cells {
    pub cell_size: f64,
    /// The map's own radii; a player seen from overhead has theirs in
    /// `fitted` ([`Cells::radii`]).
    pub activation_radius: f64,
    pub deactivation_radius: f64,
    /// By player, activation and deactivation; empty while nobody's differ.
    fitted: Vec<(f64, f64)>,
    /// Cell coordinate -> dense cell id.
    ids: HashMap<Cell, u32>,
    coords: Vec<Cell>,
    /// By slot, whatever was filed first: a brush filed again leaves no trace.
    cell_brushes: Vec<Vec<u32>>,
    cell_things: Vec<Vec<u32>>,
    cell_lights: Vec<Vec<u32>>,
    active: HashSet<Cell>,
    /// Active reference counts, by store slot.
    brush_ref: Vec<u32>,
    thing_ref: Vec<u32>,
    light_ref: Vec<u32>,
    /// Slots with a non-zero count (`_active_thing_ids`, `_active_light_ids`),
    /// for the re-filing walk over what is resident.
    active_things: Live,
    active_lights: Live,
    filing: Vec<Filing>,
    /// A point thing's cell id (`_thing_cell`).
    thing_cell: Vec<u32>,
    /// A light's cells, anchor cell and radius.
    light_cells: HashMap<u32, (Vec<Cell>, Cell, f64)>,
    brush_handles: Vec<Option<Handle>>,
    /// The cells each brush is filed in.
    brush_range: Vec<Range>,
    thing_handles: Vec<Option<Handle>>,
    /// Persistent things' slots, in index order.
    pub persistent: Vec<u32>,
    /// The cell each player was in when the active set was last worked out.
    player_cells: Vec<Cell>,
    /// `World::thing_epoch` when the things were last filed (`None`: any of
    /// them may have been taken out since).
    thing_epoch: Option<u64>,
    /// The cutscene's own, passed over then.
    unfiled: Vec<Handle>,
    /// Counts what changes which objects are in which live cells.
    filed: u64,
}

/// Where the players are, in order.
pub type Players<'a> = &'a [[f64; 3]];

/// `brush_cells(brush, cell_size)`: the cell range of a brush's authored
/// footprint.
fn brush_cell_range(rec: &Map, solver: &dyn Solver, cell_size: f64) -> Range {
    if rec.contains_key("geometry") || rec.contains_key("_mesh_bounds") {
        let b = placement::authored_bounds(rec, solver);
        return cell_range(b[0], b[2], b[3], b[5], cell_size);
    }
    // A plain box: `brush.get("pos", (0, 0, 0))`, `brush.get("size", (0, 0, 0))`.
    let v = |k: &str| rec.get(k).and_then(Value::as_vec3).unwrap_or([0.0; 3]);
    let (pos, size) = (v("pos"), v("size"));
    let (hx, hz) = (size[0] * 0.5, size[2] * 0.5);
    cell_range(
        pos[0] - hx,
        pos[2] - hz,
        pos[0] + hx,
        pos[2] + hz,
        cell_size,
    )
}

/// How far the light in row `r` reaches: nowhere past its own cell when its
/// radius is negative or no number. A light volume's is the circle round its
/// box and the edge it fades over, whichever way the box is turned.
fn light_radius(world: &World, r: usize, cs: f64) -> f64 {
    let props = &world.things.props[r];
    if is_type(type_of(world, r), LIGHT_VOLUME) {
        // As the renderer reads its box (`volume_size`: 256 where it has
        // none, 8 at least).
        let size = props.get("volume_size").and_then(Value::as_vec3);
        let half = |v: f64| {
            if v.is_finite() {
                v.abs().max(8.0) * 0.5
            } else {
                128.0
            }
        };
        let [x, _, z] = size.unwrap_or([256.0; 3]);
        return fio_math::det::hypot(half(x), half(z)) + LIGHT_VOLUME_EDGE;
    }
    let given = props.get("radius").and_then(Value::as_f64);
    given.map_or(cs, |v| if v > 0.0 { v } else { 0.0 })
}

fn grow<T: Clone>(v: &mut Vec<T>, slot: usize, fill: T) {
    if v.len() <= slot {
        v.resize(slot + 1, fill);
    }
}

impl Cells {
    pub fn new(activation_radius: f64, deactivation_radius: f64) -> Cells {
        Cells {
            cell_size: CELL_SIZE,
            activation_radius,
            deactivation_radius: if activation_radius > deactivation_radius {
                activation_radius
            } else {
                deactivation_radius
            },
            fitted: Vec::new(),
            ids: HashMap::default(),
            coords: Vec::new(),
            cell_brushes: Vec::new(),
            cell_things: Vec::new(),
            cell_lights: Vec::new(),
            active: HashSet::default(),
            brush_ref: Vec::new(),
            thing_ref: Vec::new(),
            light_ref: Vec::new(),
            active_things: Live::default(),
            active_lights: Live::default(),
            filing: Vec::new(),
            thing_cell: Vec::new(),
            light_cells: HashMap::default(),
            brush_handles: Vec::new(),
            brush_range: Vec::new(),
            thing_handles: Vec::new(),
            persistent: Vec::new(),
            player_cells: Vec::new(),
            thing_epoch: None,
            unfiled: Vec::new(),
            filed: 0,
        }
    }

    /// The activation and deactivation radius round the player at `place`.
    pub fn radii(&self, place: usize) -> (f64, f64) {
        self.fitted.get(place).copied().unwrap_or(self.map_radii())
    }

    /// Those round anybody but a player.
    fn map_radii(&self) -> (f64, f64) {
        (self.activation_radius, self.deactivation_radius)
    }

    /// Whether a cell is within the activation radius of any of `players`.
    fn in_reach(&self, cell: Cell, players: Players) -> bool {
        players.iter().enumerate().any(|(i, p)| {
            let r = self.radii(i).0;
            cell_distance_sq(cell.0, cell.1, p[0], p[2], self.cell_size) <= r * r
        })
    }

    fn cell(&mut self, coord: Cell) -> u32 {
        if let Some(&id) = self.ids.get(&coord) {
            return id;
        }
        let id = self.coords.len() as u32;
        self.ids.insert(coord, id);
        self.coords.push(coord);
        self.cell_brushes.push(Vec::new());
        self.cell_things.push(Vec::new());
        self.cell_lights.push(Vec::new());
        id
    }

    /// `index_world(brushes, things)`: one pass over the world.
    /// `persistent_types` are the normalised types that are always live.
    pub fn index_world(&mut self, world: &World, solver: &dyn Solver, persistent_types: &[&str]) {
        fio_prof::scope!("cell index");
        let (activation, deactivation) = (self.activation_radius, self.deactivation_radius);
        *self = Cells::new(activation, deactivation);
        let cs = self.cell_size;
        // Each row on its own, on every core; then filed in row order.
        let ranges = fio_par::map(&world.brushes.records, INDEX_PARALLEL_MIN, |rec| {
            brush_cell_range(rec, solver, cs)
        });
        for (r, range) in ranges.into_iter().enumerate() {
            self.file_brush(world.brushes.handle(r), range);
        }
        let filed = fio_par::map_range(world.things.len(), INDEX_PARALLEL_MIN, |r| {
            Self::filing_of(world, r, persistent_types, cs)
        });
        for (r, filed) in filed.into_iter().enumerate() {
            self.file(world, r, filed);
        }
        self.thing_epoch = Some(world.thing_epoch);
    }

    /// A brush into the cells of `range`.
    fn file_brush(&mut self, h: Handle, range: Range) {
        self.filed += 1;
        let slot = h.slot as usize;
        grow(&mut self.brush_handles, slot, None);
        grow(&mut self.brush_range, slot, NOWHERE);
        grow(&mut self.brush_ref, slot, 0);
        self.brush_handles[slot] = Some(h);
        self.brush_range[slot] = range;
        for c in cells_in(range) {
            let id = self.cell(c) as usize;
            Self::insert_brush(&mut self.cell_brushes[id], h.slot);
        }
    }

    fn insert_brush(list: &mut Vec<u32>, slot: u32) {
        if list.last().is_none_or(|&last| last < slot) {
            list.push(slot);
        } else if let Err(i) = list.binary_search(&slot) {
            list.insert(i, slot);
        }
    }

    /// The brush of `slot` into the cells of `now` (`None`: it is gone) and
    /// out of those it was in, each with the reference an active cell holds
    /// for it; an empty cell in reach is activated. Costs those cells.
    fn refile_brush(
        &mut self,
        slot: u32,
        now: Option<(Handle, Range)>,
        players: Players,
        delta: &mut Delta,
    ) {
        let s = slot as usize;
        grow(&mut self.brush_handles, s, None);
        grow(&mut self.brush_range, s, NOWHERE);
        grow(&mut self.brush_ref, s, 0);
        let (h, new) = now.unzip();
        let new = new.unwrap_or(NOWHERE);
        let old = std::mem::replace(&mut self.brush_range[s], new);
        let was = std::mem::replace(&mut self.brush_handles[s], h);
        let changed = old != new || was != h;
        delta.changed |= changed;
        self.filed += u64::from(changed);
        // The new cells' references before the old ones' are released: one
        // that goes from an active cell to another is never parked.
        for c in cells_in(new).filter(|&c| !in_range(old, c)) {
            let id = self.cell(c) as usize;
            Self::insert_brush(&mut self.cell_brushes[id], slot);
            if self.active.contains(&c) {
                Self::ref_up(
                    &[slot],
                    &mut self.brush_ref,
                    None,
                    &mut delta.brushes_entering,
                );
            } else if self.in_reach(c, players) {
                self.activate_cell(c, delta);
                delta.entering_cells.push(c);
            }
        }
        for c in cells_in(old).filter(|&c| !in_range(new, c)) {
            let list = &mut self.cell_brushes[self.ids[&c] as usize];
            if let Ok(i) = list.binary_search(&slot) {
                list.remove(i);
            }
            if self.active.contains(&c) {
                Self::ref_down(
                    &[slot],
                    &mut self.brush_ref,
                    None,
                    &mut delta.brushes_leaving,
                );
            }
        }
    }

    /// The thing at `r`'s filing, and a light's radius.
    fn filing_of(world: &World, r: usize, persistent_types: &[&str], cs: f64) -> (Filing, f64) {
        let props = &world.things.props[r];
        let kind = type_of(world, r);
        if props.get("bw_persistent").is_some_and(Value::truthy)
            || persistent_types.iter().any(|t| is_type(kind, t))
        {
            (Filing::Persistent, 0.0)
        } else if is_type(kind, "light") || is_type(kind, LIGHT_VOLUME) {
            // A light volume is filed as a light is (Rust only: Python files
            // it in the one cell of its middle, so a hall its box lights went
            // dark while the hall was still live and in view).
            let radius = light_radius(world, r, cs);
            // One that reaches most of any world is always live (Rust only):
            // filed in every cell it covers, it took all the memory there is.
            if radius > GLOBAL_LIGHT_CELLS * cs {
                return (Filing::Persistent, 0.0);
            }
            (Filing::Light, radius)
        } else {
            (Filing::Point, 0.0)
        }
    }

    /// Whether the thing in `slot` is filed as [`index_world`] would file it
    /// now.
    ///
    /// [`index_world`]: Self::index_world
    fn is_filed_there(&self, world: &World, slot: u32) -> bool {
        let Some(row) = world.things.slot_row(slot) else {
            return false;
        };
        if self.thing_handle(slot) != Some(world.things.handle(row)) {
            return false;
        }
        let (filing, radius) = Self::filing_of(world, row, &PERSISTENT_TYPES, self.cell_size);
        let pos = world.things.pos[row];
        let cell = cell_of_point(pos.x, pos.z, self.cell_size);
        self.filing[slot as usize] == filing
            && match filing {
                Filing::Persistent | Filing::None => true,
                Filing::Point => self.coords[self.thing_cell[slot as usize] as usize] == cell,
                Filing::Light => {
                    let coords = self.light_coords(pos.x, pos.z, radius);
                    let l = &self.light_cells[&slot];
                    l.0 == coords && l.1 == cell && l.2 == radius
                }
            }
    }

    /// `add_thing(thing)`: the thing at `r` into its cells.
    fn file(&mut self, world: &World, r: usize, (filing, radius): (Filing, f64)) {
        self.filed += 1;
        let cs = self.cell_size;
        let h = world.things.handle(r);
        let slot = h.slot as usize;
        grow(&mut self.thing_handles, slot, None);
        grow(&mut self.thing_ref, slot, 0);
        grow(&mut self.light_ref, slot, 0);
        grow(&mut self.filing, slot, Filing::None);
        grow(&mut self.thing_cell, slot, NONE);
        self.thing_handles[slot] = Some(h);
        self.filing[slot] = filing;
        let pos = world.things.pos[r];
        match filing {
            Filing::Persistent => self.persistent.push(h.slot),
            Filing::Light => {
                let cells = self.light_coords(pos.x, pos.z, radius);
                for &c in &cells {
                    let id = self.cell(c) as usize;
                    self.cell_lights[id].push(h.slot);
                }
                let anchor = cell_of_point(pos.x, pos.z, cs);
                self.light_cells.insert(h.slot, (cells, anchor, radius));
            }
            Filing::Point | Filing::None => {
                let id = self.cell(cell_of_point(pos.x, pos.z, cs));
                self.thing_cell[slot] = id;
                self.cell_things[id as usize].push(h.slot);
            }
        }
    }

    /// `_unfile(uuid, thing, delta)`: a thing no longer in the world.
    fn unfile(&mut self, slot: u32) {
        self.filed += 1;
        let s = slot as usize;
        let drop_from = |list: &mut Vec<u32>| {
            if let Some(i) = list.iter().position(|&o| o == slot) {
                list.remove(i);
            }
        };
        match self.filing[s] {
            Filing::Persistent => drop_from(&mut self.persistent),
            Filing::Light => {
                for c in self.light_cells.remove(&slot).into_iter().flat_map(|l| l.0) {
                    if let Some(&id) = self.ids.get(&c) {
                        drop_from(&mut self.cell_lights[id as usize]);
                    }
                }
                self.active_lights.remove(slot);
            }
            Filing::Point => {
                let id = std::mem::replace(&mut self.thing_cell[s], NONE);
                if id != NONE {
                    drop_from(&mut self.cell_things[id as usize]);
                }
                self.active_things.remove(slot);
            }
            Filing::None => {}
        }
        self.thing_ref[s] = 0;
        self.light_ref[s] = 0;
        self.filing[s] = Filing::None;
        self.thing_handles[s] = None;
    }

    /// `sync_things(things, player_pos)`: the things no longer in `world`
    /// unfiled, and those not filed yet filed, each with the references its
    /// cells hold for it (an empty cell in reach is activated). Returns the
    /// slots filed; what they switched on is in `delta`.
    pub fn sync_things(
        &mut self,
        world: &World,
        persistent_types: &[&str],
        players: Players,
        delta: &mut Delta,
    ) -> Vec<u32> {
        delta.clear();
        // Those that came or went, where they are few: else every one.
        let passed = self.thing_epoch.and_then(|e| world.things_since(e));
        self.thing_epoch = Some(world.thing_epoch);
        let (mut slots, mut rows): (Vec<u32>, Vec<usize>) = match passed {
            Some(passed) => {
                let (came, went): (Vec<_>, Vec<_>) = passed.into_iter().partition(|p| p.1);
                let came = came.into_iter().map(|p| p.0).chain(self.unfiled.drain(..));
                let rows = came.filter_map(|h| world.things.row(h)).collect();
                (went.into_iter().map(|p| p.0.slot).collect(), rows)
            }
            None => (
                (0..self.thing_handles.len() as u32).collect(),
                (0..world.things.len()).collect(),
            ),
        };
        self.unfiled.clear();
        slots.sort_unstable();
        rows.sort_unstable();
        for s in slots {
            let filed = self.thing_handle(s);
            if filed.is_some_and(|h| world.things.row(h).is_none()) {
                self.unfile(s);
                delta.changed = true;
            }
        }
        let cs = self.cell_size;
        let mut registered = Vec::new();
        for r in rows {
            let h = world.things.handle(r);
            let slot = h.slot;
            if self.thing_handle(slot) == Some(h) {
                continue;
            }
            let own = world.things.props[r].get("_cutscene_runtime");
            if own.is_some_and(Value::truthy) {
                self.unfiled.push(h);
                continue;
            }
            let filed = Self::filing_of(world, r, persistent_types, cs);
            self.file(world, r, filed);
            registered.push(slot);
            delta.changed = true;
            // `_admit`.
            let coords = match filed.0 {
                Filing::Persistent => continue,
                Filing::Light => self.light_cells[&slot].0.clone(),
                _ => vec![self.coords[self.thing_cell[slot as usize] as usize]],
            };
            for c in coords {
                if self.active.contains(&c) {
                    let (refs, live, entering) = match filed.0 {
                        Filing::Light => (
                            &mut self.light_ref,
                            &mut self.active_lights,
                            &mut delta.lights_entering,
                        ),
                        _ => (
                            &mut self.thing_ref,
                            &mut self.active_things,
                            &mut delta.things_entering,
                        ),
                    };
                    Self::ref_up(&[slot], refs, Some(live), entering);
                } else if self.in_reach(c, players) {
                    self.activate_cell(c, delta);
                    delta.entering_cells.push(c);
                }
            }
        }
        registered
    }

    /// `_light_coords(pos, radius)`.
    fn light_coords(&self, x: f64, z: f64, radius: f64) -> Vec<Cell> {
        fio_world::spatial::cells_for_aabb(
            x - radius,
            z - radius,
            x + radius,
            z + radius,
            self.cell_size,
        )
    }

    pub fn brush_handle(&self, slot: u32) -> Option<Handle> {
        self.brush_handles.get(slot as usize).copied().flatten()
    }

    pub fn thing_handle(&self, slot: u32) -> Option<Handle> {
        self.thing_handles.get(slot as usize).copied().flatten()
    }

    /// `BigWorldManager.stats()`, for the debug overlay.
    pub fn stats(&self) -> Stats {
        let live = |refs: &[u32]| refs.iter().filter(|&&c| c > 0).count();
        let filed = |f: Filing| self.filing.iter().filter(|x| **x == f).count();
        Stats {
            player_cell: self.player_cells.first().copied(),
            loaded_cells: self.coords.len(),
            brushes: (
                live(&self.brush_ref),
                self.brush_handles.iter().flatten().count(),
            ),
            entities: (live(&self.thing_ref), filed(Filing::Point)),
            lights: (live(&self.light_ref), filed(Filing::Light)),
        }
    }

    /// Whether anything is filed in cell `c`.
    pub fn has_cell(&self, c: Cell) -> bool {
        self.ids.contains_key(&c)
    }

    pub fn active_cells(&self) -> &HashSet<Cell> {
        &self.active
    }

    pub fn is_brush_active(&self, slot: u32) -> bool {
        self.brush_ref.get(slot as usize).is_some_and(|&c| c > 0)
    }

    /// `is_thing_active(thing)`: persistent things always are.
    pub fn is_thing_active(&self, slot: u32) -> bool {
        let s = slot as usize;
        match self.filing.get(s) {
            Some(Filing::Persistent) => true,
            Some(Filing::Point) => self.thing_ref[s] > 0,
            Some(Filing::Light) => self.light_ref[s] > 0,
            _ => false,
        }
    }

    fn ref_up(objects: &[u32], refs: &mut [u32], live: Option<&mut Live>, newly: &mut Vec<u32>) {
        let mut live = live;
        for &slot in objects {
            let c = &mut refs[slot as usize];
            if *c == 0 {
                newly.push(slot);
                if let Some(l) = live.as_deref_mut() {
                    l.push(slot);
                }
            }
            *c += 1;
        }
    }

    fn ref_down(objects: &[u32], refs: &mut [u32], live: Option<&mut Live>, gone: &mut Vec<u32>) {
        let mut live = live;
        for &slot in objects {
            let c = &mut refs[slot as usize];
            if *c <= 1 {
                *c = 0;
                gone.push(slot);
                if let Some(l) = live.as_deref_mut() {
                    l.swap_remove(slot);
                }
            } else {
                *c -= 1;
            }
        }
    }

    /// `activate_cell`: what rose from no reference to one goes to `delta`.
    fn activate_cell(&mut self, coord: Cell, delta: &mut Delta) {
        let Some(&id) = self.ids.get(&coord) else {
            return;
        };
        if !self.active.insert(coord) {
            return;
        }
        self.filed += 1;
        let id = id as usize;
        Self::ref_up(
            &self.cell_brushes[id],
            &mut self.brush_ref,
            None,
            &mut delta.brushes_entering,
        );
        Self::ref_up(
            &self.cell_things[id],
            &mut self.thing_ref,
            Some(&mut self.active_things),
            &mut delta.things_entering,
        );
        Self::ref_up(
            &self.cell_lights[id],
            &mut self.light_ref,
            Some(&mut self.active_lights),
            &mut delta.lights_entering,
        );
    }

    /// `deactivate_cell`: what fell to no reference goes to `delta`.
    fn deactivate_cell(&mut self, coord: Cell, delta: &mut Delta) {
        let Some(&id) = self.ids.get(&coord) else {
            return;
        };
        if !self.active.remove(&coord) {
            return;
        }
        self.filed += 1;
        let id = id as usize;
        Self::ref_down(
            &self.cell_brushes[id],
            &mut self.brush_ref,
            None,
            &mut delta.brushes_leaving,
        );
        Self::ref_down(
            &self.cell_things[id],
            &mut self.thing_ref,
            Some(&mut self.active_things),
            &mut delta.things_leaving,
        );
        Self::ref_down(
            &self.cell_lights[id],
            &mut self.light_ref,
            Some(&mut self.active_lights),
            &mut delta.lights_leaving,
        );
    }

    /// `update(player_pos, force)`: recompute the active set when the player
    /// has crossed into another cell (or `force`), with hysteresis.
    /// Active is what is near any of the players.
    pub fn update(&mut self, players: Players, force: bool, delta: &mut Delta) {
        delta.clear();
        if !force && !self.crossed(players) {
            return;
        }
        let cs = self.cell_size;
        self.player_cells.clear();
        self.player_cells
            .extend(players.iter().map(|p| cell_of_point(p[0], p[2], cs)));
        // `_compute_active_with_hysteresis`.
        let mut new_active = HashSet::default();
        for (i, p) in players.iter().enumerate() {
            let (activation, deactivation) = self.radii(i);
            let near = cells_within(&self.ids, p[0], p[2], activation, cs);
            match new_active.is_empty() {
                true => new_active = near,
                false => new_active.extend(near),
            }
            for c in cells_within(&self.ids, p[0], p[2], deactivation, cs) {
                if self.active.contains(&c) {
                    new_active.insert(c);
                }
            }
        }
        delta
            .entering_cells
            .extend(new_active.difference(&self.active).copied());
        delta
            .leaving_cells
            .extend(self.active.difference(&new_active).copied());
        if delta.entering_cells.is_empty() && delta.leaving_cells.is_empty() {
            return;
        }
        delta.changed = true;
        delta.entering_cells.sort_unstable();
        delta.leaving_cells.sort_unstable();
        for i in 0..delta.entering_cells.len() {
            let c = delta.entering_cells[i];
            self.activate_cell(c, delta);
        }
        for i in 0..delta.leaving_cells.len() {
            let c = delta.leaving_cells[i];
            self.deactivate_cell(c, delta);
        }
    }

    /// Whether a player was put somewhere else since the last update, past
    /// the cells beside theirs or where nothing is live yet, or there are
    /// more or fewer of them. (One who only walked over an edge has the next
    /// cells live already.)
    pub fn put_elsewhere(&self, players: Players) -> bool {
        let cell = |p: &[f64; 3]| cell_of_point(p[0], p[2], self.cell_size);
        players.len() != self.player_cells.len()
            || players.iter().zip(&self.player_cells).any(|(p, was)| {
                let c = cell(p);
                (c.0 - was.0).abs().max((c.1 - was.1).abs()) > 1
                    || self.ids.contains_key(&c) && !self.active.contains(&c)
            })
    }

    /// Whether a player is in another cell than at the last update, or
    /// there are more or fewer of them.
    pub fn crossed(&self, players: Players) -> bool {
        let now = players
            .iter()
            .map(|p| cell_of_point(p[0], p[2], self.cell_size));
        !now.eq(self.player_cells.iter().copied())
    }

    /// `_refile(uuid, thing, delta, px, pz, r2)`: one point thing's filing
    /// moved to the cell it now stands in. One that was parked comes in
    /// when that cell is active.
    fn refile(&mut self, world: &World, slot: u32, players: Players, delta: &mut Delta) {
        let cs = self.cell_size;
        let Some(row) = self.thing_handle(slot).and_then(|h| world.things.row(h)) else {
            return;
        };
        let pos = world.things.pos[row];
        let new_coord = cell_of_point(pos.x, pos.z, cs);
        let old_id = self.thing_cell[slot as usize];
        let old_coord = (old_id != NONE).then(|| self.coords[old_id as usize]);
        if old_coord == Some(new_coord) {
            return;
        }
        self.filed += 1;
        if old_id != NONE {
            let list = &mut self.cell_things[old_id as usize];
            if let Some(i) = list.iter().position(|&s| s == slot) {
                list.remove(i);
            }
        }
        let new_id = self.cell(new_coord);
        self.cell_things[new_id as usize].push(slot);
        self.thing_cell[slot as usize] = new_id;
        delta.changed = true;
        delta.things_refiled.push(slot);
        // The destination's reference before the origin's is released, so
        // a thing crossing between two active cells never blinks out.
        if self.active.contains(&new_coord) {
            Self::ref_up(
                &[slot],
                &mut self.thing_ref,
                Some(&mut self.active_things),
                &mut delta.things_entering,
            );
        } else if self.in_reach(new_coord, players) {
            self.activate_cell(new_coord, delta);
            delta.entering_cells.push(new_coord);
        }
        if old_coord.is_some_and(|c| self.active.contains(&c)) {
            Self::ref_down(
                &[slot],
                &mut self.thing_ref,
                Some(&mut self.active_things),
                &mut delta.things_leaving,
            );
        }
    }

    /// `refile_things(things, player_pos)`: [`Cells::refile_moved_things`]
    /// for a list somebody else drew up (the physics bodies that crossed a
    /// cell on a step, what a save put elsewhere, what was moved while it
    /// was parked). A global, and what is not filed, is skipped. Costs what
    /// moved.
    ///
    /// Python skips a parked thing too: one that is put beside the player,
    /// or walked there before the save, stays switched off.
    pub fn refile_things(
        &mut self,
        world: &World,
        things: &[Handle],
        players: Players,
        delta: &mut Delta,
    ) {
        delta.clear();
        for &h in things {
            if self.thing_handle(h.slot) != Some(h) {
                continue;
            }
            match self.filing[h.slot as usize] {
                Filing::Point => self.refile(world, h.slot, players, delta),
                Filing::Light => {
                    // (A stand-in does not say how far: nobody changed it.)
                    let row = world.things.row(h).filter(|&r| !world.things.is_away(r));
                    let reach = row.map(|r| light_radius(world, r, self.cell_size));
                    self.refile_light(world, h.slot, reach, players, delta);
                }
                Filing::Persistent | Filing::None => {}
            }
        }
    }

    /// `refile_moved_things(player_pos)`: resident things that have walked
    /// into a different cell are filed there (and parked or brought in with
    /// it); a resident light that moved is filed in the cells it now
    /// reaches. Costs what is resident.
    pub fn refile_moved_things(&mut self, world: &World, players: Players, delta: &mut Delta) {
        delta.clear();
        // `list(self._active_thing_ids)`: a snapshot, as the walk changes it.
        let resident: Vec<u32> = self.active_things.slots.clone();
        for slot in resident {
            self.refile(world, slot, players, delta);
        }
        let resident: Vec<u32> = self.active_lights.slots.clone();
        for slot in resident {
            self.refile_light(world, slot, None, players, delta);
        }
    }

    /// A light that stands in another cell, or whose `reach` (where it may
    /// have changed) is further than it was filed for, filed in the cells it
    /// reaches now. (Never for less: one that flickers would be filed again
    /// and again. Python keeps the first radius for good, and one made larger
    /// by I/O stays dark.)
    fn refile_light(
        &mut self,
        world: &World,
        slot: u32,
        reach: Option<f64>,
        players: Players,
        delta: &mut Delta,
    ) {
        let cs = self.cell_size;
        let Some(row) = self.thing_handle(slot).and_then(|h| world.things.row(h)) else {
            return;
        };
        let pos = world.things.pos[row];
        let anchor = cell_of_point(pos.x, pos.z, cs);
        let Some(&(_, old_anchor, filed)) = self.light_cells.get(&slot) else {
            return;
        };
        let radius = reach.map_or(filed, |r| filed.max(r));
        if anchor == old_anchor && radius == filed {
            return;
        }
        self.filed += 1;
        if radius > GLOBAL_LIGHT_CELLS * cs {
            self.unfile(slot);
            self.file(world, row, (Filing::Persistent, 0.0));
            delta.lights_entering.push(slot);
            delta.changed = true;
            return;
        }
        let new = self.light_coords(pos.x, pos.z, radius);
        let (old, ..) = self
            .light_cells
            .insert(slot, (new.clone(), anchor, radius))
            .expect("looked at above");
        let gained: Vec<Cell> = new.iter().filter(|c| !old.contains(c)).copied().collect();
        let lost: Vec<Cell> = old.iter().filter(|c| !new.contains(c)).copied().collect();
        if gained.is_empty() && lost.is_empty() {
            return;
        }
        delta.changed = true;
        for coord in gained {
            let id = self.cell(coord) as usize;
            self.cell_lights[id].push(slot);
            if self.active.contains(&coord) {
                Self::ref_up(
                    &[slot],
                    &mut self.light_ref,
                    Some(&mut self.active_lights),
                    &mut delta.lights_entering,
                );
            } else if self.in_reach(coord, players) {
                self.activate_cell(coord, delta);
                delta.entering_cells.push(coord);
            }
        }
        for coord in lost {
            if let Some(&id) = self.ids.get(&coord) {
                let list = &mut self.cell_lights[id as usize];
                if let Some(i) = list.iter().position(|&s| s == slot) {
                    list.remove(i);
                }
            }
            if self.active.contains(&coord) {
                Self::ref_down(
                    &[slot],
                    &mut self.light_ref,
                    Some(&mut self.active_lights),
                    &mut delta.lights_leaving,
                );
            }
        }
    }
}

/// Where one player's tiers end.
#[derive(Clone, Copy, Debug)]
pub struct Bands {
    pub near_radius: f64,
    pub active_radius: f64,
    /// `near_rect`: with one, near is the cells that meet this box round the
    /// player (the screen of an overhead camera), not the near circle.
    pub near_rect: Option<[f64; 2]>,
    near2: f64,
    act2: f64,
    near_out2: f64,
    act_out2: f64,
}

impl Bands {
    /// `set_radii(near_radius, active_radius)`.
    pub fn new(near_radius: f64, active_radius: f64) -> Bands {
        let active = if active_radius > 0.0 {
            active_radius
        } else {
            0.0
        };
        let near = if near_radius > 0.0 { near_radius } else { 0.0 };
        let near = if active < near { active } else { near };
        let h = 1.0 + TIER_HYSTERESIS;
        let (near2, act2) = (near * near, active * active);
        Bands {
            near_radius: near,
            active_radius: active,
            near_rect: None,
            near2,
            act2,
            near_out2: near2 * h * h,
            act_out2: act2 * h * h,
        }
    }

    /// `tier_for_distance_sq(d2, previous)`.
    pub fn tier_for_distance_sq(&self, d2: f64, previous: Option<u8>) -> u8 {
        let near_limit = if previous.is_some_and(|p| p > TIER_NEAR) {
            self.near2
        } else {
            self.near_out2
        };
        if d2 <= near_limit {
            return TIER_NEAR;
        }
        self.beyond_near(d2, previous)
    }

    fn beyond_near(&self, d2: f64, previous: Option<u8>) -> u8 {
        let act_limit = if previous.is_some_and(|p| p > TIER_ACTIVE) {
            self.act2
        } else {
            self.act_out2
        };
        if d2 <= act_limit {
            TIER_ACTIVE
        } else {
            TIER_DISTANT
        }
    }

    /// The tier of a cell for the player at `p`.
    fn tier_of(&self, cell: Cell, p: &[f64; 3], previous: Option<u8>, cs: f64) -> u8 {
        let d2 = cell_distance_sq(cell.0, cell.1, p[0], p[2], cs);
        let Some([hx, hz]) = self.near_rect else {
            return self.tier_for_distance_sq(d2, previous);
        };
        let (x0, z0) = (cell.0 as f64 * cs, cell.1 as f64 * cs);
        let dx = (x0 - p[0]).max(0.0).max(p[0] - (x0 + cs));
        let dz = (z0 - p[2]).max(0.0).max(p[2] - (z0 + cs));
        if dx <= hx && dz <= hz {
            TIER_NEAR
        } else {
            self.beyond_near(d2, previous)
        }
    }
}

/// The simulation tier of each resident cell (`TierClassifier`), stamped on
/// the things filed in it as `_sim_tier`: with several players, the nearest
/// of theirs.
#[derive(Clone, Debug)]
pub struct Tiers {
    /// The map's own.
    bands: Bands,
    /// By player; empty while nobody's differ.
    fitted: Vec<Bands>,
    /// By cell id; `NO_TIER` when the cell is not resident.
    cell_tier: Vec<u8>,
    /// The cell ids that hold a tier (what `_cell_tier` has keys for).
    tiered: Vec<u32>,
    /// What an update restamped: `(thing slot, tier)`.
    stamps: Vec<(u32, u8)>,
}

impl Tiers {
    pub fn new(near_radius: f64, active_radius: f64) -> Tiers {
        Tiers {
            bands: Bands::new(near_radius, active_radius),
            fitted: Vec::new(),
            cell_tier: Vec::new(),
            tiered: Vec::new(),
            stamps: Vec::new(),
        }
    }

    /// The tiers round the player at `place`.
    pub fn bands(&self, place: usize) -> &Bands {
        self.fitted.get(place).unwrap_or(&self.bands)
    }

    /// The bands have moved: every cell's tier is worked out afresh.
    fn forget(&mut self) {
        for &id in &self.tiered {
            self.cell_tier[id as usize] = NO_TIER;
        }
        self.tiered.clear();
    }

    pub fn cell_tier(&self, id: u32) -> Option<u8> {
        self.cell_tier
            .get(id as usize)
            .copied()
            .filter(|&t| t != NO_TIER)
    }

    /// `update(manager, px, pz)`: re-tier the resident cells; the things of
    /// a cell whose tier changed are queued in `stamps`.
    fn update(&mut self, cells: &Cells, players: Players) {
        self.stamps.clear();
        if self.cell_tier.len() < cells.coords.len() {
            self.cell_tier.resize(cells.coords.len(), NO_TIER);
        }
        let mut k = 0;
        while k < self.tiered.len() {
            let id = self.tiered[k];
            if cells.active.contains(&cells.coords[id as usize]) {
                k += 1;
            } else {
                self.cell_tier[id as usize] = NO_TIER;
                self.tiered.swap_remove(k);
            }
        }
        for &coord in &cells.active {
            let id = cells.ids[&coord];
            let prev = self.cell_tier(id);
            let of = |(i, p)| self.bands(i).tier_of(coord, p, prev, cells.cell_size);
            let tier = players
                .iter()
                .enumerate()
                .map(of)
                .min()
                .unwrap_or(TIER_DISTANT);
            if prev == Some(tier) {
                continue;
            }
            if prev.is_none() {
                self.tiered.push(id);
            }
            self.cell_tier[id as usize] = tier;
            for &slot in &cells.cell_things[id as usize] {
                self.stamps.push((slot, tier));
            }
        }
    }
}

/// The rows of `world` resident around the PlayerStart while editing
/// (`EditorCellStream.for_level(level).local_data()`), brushes and things,
/// each in file order. `None` when the map does not stream (no switch
/// entity, or `enabled` / `editor_streaming` off): the editor then holds
/// the whole world.
pub fn resident_rows(world: &World, solver: &dyn Solver) -> Option<(Vec<usize>, Vec<usize>)> {
    let config = Config::of(world)?;
    if !config.enabled || !config.editor_streaming {
        return None;
    }
    // `resolve_start_record(level)`'s place, else `[0, 150, 400]`.
    let position = crate::session::pick_start(world).map_or([0.0, 150.0, 400.0], |s| s.pos);
    let mut cells = Cells::new(config.activation_radius, config.deactivation_radius);
    let mut persistent: Vec<&str> = PERSISTENT_TYPES.to_vec();
    persistent.extend(["playerstart", SWITCH_TYPE, LEGACY_SWITCH_TYPE]);
    cells.index_world(world, solver, &persistent);
    let mut delta = Delta::default();
    cells.update(&[position], true, &mut delta);
    let brushes = (0..world.brushes.len())
        .filter(|&r| cells.is_brush_active(world.brushes.handle(r).slot))
        .collect();
    let things = (0..world.things.len())
        .filter(|&r| {
            cells.is_thing_active(world.things.handle(r).slot)
                || world.things.props[r]
                    .get("_cutscene_temporary")
                    .is_some_and(Value::truthy)
        })
        .collect();
    Some((brushes, things))
}

/// The world the editor works in for a streamed map: only the records
/// resident around the PlayerStart. `None` when the map does not stream.
pub fn edit_view(world: &World) -> Option<World> {
    let (brushes, things) = resident_rows(world, &fio_geometry::GeoCache::new())?;
    Some(world.subset(&brushes, &things))
}

/// Play-time streaming (`BigWorldSession`).
#[derive(Debug)]
pub struct Streaming {
    pub config: Config,
    pub cells: Cells,
    pub tiers: Tiers,
    delta: Delta,
    moved: Delta,
    /// The world's epoch when what is in it was last filed.
    epoch: u64,
    /// By player, what their overhead screen asks for.
    fits: Vec<fit::Fit>,
    /// A radius has changed since the last tick.
    resized: bool,
    /// What is parked far away is on the disk ([`paging`]).
    pub(crate) paging: Option<paging::Paging>,
    /// Where the brush and the thing journal have been read to. From
    /// [`plan`](Self::plan) to [`park`](Self::park): what is written between
    /// them. In Play after that: what was moved without the streaming being
    /// told ([`play`]).
    watch: Option<(Cursor, Cursor)>,
    posed: Vec<Handle>,
    /// A match's bots, round whom the world is live too ([`play`]).
    bots: Vec<Handle>,
    /// The things switched on since [`take_entered`](Self::take_entered)
    /// was last asked, while someone asks. Slots.
    entered: Option<Vec<u32>>,
}

impl Streaming {
    /// `BigWorldPlugin.on_play_start` + `BigWorldSession.start()`: `None`
    /// when the map has no switch entity or it is not `enabled`. Indexes
    /// the world, parks everything, then switches on the cells round the
    /// player. The one pass over the whole world.
    pub fn start(world: &mut World, solver: &dyn Solver, players: Players) -> Option<Streaming> {
        let mut s = Self::plan(world, solver, players)?;
        s.park(world, solver, players);
        Some(s)
    }

    /// The first half of [`start`](Self::start): everything filed in its
    /// cell and the cells round `players` found, nothing parked yet. Whoever
    /// makes something of the world's objects asks it which of them are to
    /// be live ([`Cells::is_thing_active`]) and leaves the others until
    /// their cells come in.
    pub fn plan(world: &mut World, solver: &dyn Solver, players: Players) -> Option<Streaming> {
        let config = Config::of(world)?;
        if !config.enabled {
            return None;
        }
        let authored = if config.activation_radius > 0.0 {
            config.activation_radius
        } else {
            0.0
        };
        let cells = Cells::new(authored, config.deactivation_radius);
        let tiers = Tiers::new(config.sim_near_radius, cells.activation_radius);
        let mut s = Streaming {
            config,
            cells,
            tiers,
            delta: Delta::default(),
            moved: Delta::default(),
            epoch: world.epoch,
            fits: Vec::new(),
            resized: false,
            paging: None,
            watch: None,
            posed: Vec::new(),
            bots: Vec::new(),
            entered: None,
        };
        s.file(world, solver, players);
        // (Hidden or shown is nothing to where a thing is filed.)
        let watch = ALL & !(FACING | TURNED);
        s.watch = Some((
            world.subscribe_brushes(MOVED | SHAPE),
            world.subscribe_things(watch),
        ));
        Some(s)
    }

    /// The whole world filed, and what is live round `players`.
    fn file(&mut self, world: &World, solver: &dyn Solver, players: Players) {
        self.epoch = world.epoch;
        self.cells.index_world(world, solver, &PERSISTENT_TYPES);
        self.tiers = Tiers::new(self.config.sim_near_radius, self.cells.activation_radius);
        self.cells.update(players, true, &mut self.delta);
        self.tiers.update(&self.cells, players);
    }

    /// The second half of [`start`](Self::start): what is not live parked,
    /// what is given its tier. What came, went or moved since
    /// [`plan`](Self::plan) (an output fired as Play starts) has the world
    /// filed again first, as if it had been so then.
    pub fn park(&mut self, world: &mut World, solver: &dyn Solver, players: Players) {
        if let Some((brushes, things)) = self.watch.take() {
            let moved = !matches!(world.drain_brushes(brushes), Drained::Rows(r) if r.is_empty());
            let written = world.drain_things(things);
            world.unsubscribe_brushes(brushes);
            world.unsubscribe_things(things);
            let filed_there = match written {
                Drained::Overflow => false,
                Drained::Rows(rows) => rows
                    .iter()
                    .all(|&(slot, _)| self.cells.is_filed_there(world, slot)),
            };
            if moved || !filed_there || self.epoch != world.epoch || self.cells.crossed(players) {
                self.file(world, solver, players);
                if let Some(entered) = self.entered.as_mut() {
                    entered.clone_from(&self.delta.things_entering);
                }
            }
        }
        // Python parks everything, switches on the cells round the player,
        // then stamps their tiers. Each object is given what that comes to.
        for r in 0..world.brushes.len() {
            let live = self.cells.is_brush_active(world.brushes.handle(r).slot);
            world.park_brushes([r], !live);
        }
        for r in 0..world.things.len() {
            self.place(world, r);
        }
    }

    /// `_setup_terrain()` / `_world_extent()`: the world rectangle
    /// `(min_x, min_z, max_x, max_z)` the map's terrain is to cover, when
    /// `terrain_fill` asks for one: endless with `terrain_infinite`, else
    /// the box of every cell anything is filed in.
    pub fn terrain_extent(&self) -> Option<[f64; 4]> {
        if !self.config.terrain_fill {
            return None;
        }
        if self.config.terrain_infinite {
            let h = INFINITE_HALF_EXTENT;
            return Some([-h, -h, h, h]);
        }
        let cs = self.cells.cell_size;
        let mut it = self.cells.coords.iter();
        let first = *it.next()?;
        let (mut lo, mut hi) = (first, first);
        for c in it {
            lo = (lo.0.min(c.0), lo.1.min(c.1));
            hi = (hi.0.max(c.0), hi.1.max(c.1));
        }
        Some([
            lo.0 as f64 * cs,
            lo.1 as f64 * cs,
            (hi.0 + 1) as f64 * cs,
            (hi.1 + 1) as f64 * cs,
        ])
    }

    /// The things switched on since the last call: whoever makes them as
    /// they come in has no other to look at.
    pub(crate) fn take_entered(&mut self) -> Vec<u32> {
        self.entered
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// Whether someone will ask ([`take_entered`](Self::take_entered)).
    pub(crate) fn note_entered(&mut self, on: bool) {
        self.entered = on.then(Vec::new);
    }

    /// [`Streaming::place`], for a brush too.
    fn park_as_filed(&self, world: &mut World, o: ObjectRef) {
        match o {
            ObjectRef::Brush(h) => {
                if self.cells.brush_handle(h.slot) == Some(h) {
                    let live = self.cells.is_brush_active(h.slot);
                    world.park_brushes(world.brushes.row(h), !live);
                }
            }
            ObjectRef::Thing(h) => {
                let row = world.things.row(h);
                let filed = self.cells.thing_handle(h.slot) == Some(h);
                if let Some(r) = row.filter(|_| filed) {
                    self.place(world, r);
                }
            }
        }
    }

    /// Park the thing in row `r` or bring it in, and give it its tier, as its
    /// cell stands now.
    fn place(&self, world: &mut World, r: usize) {
        let slot = world.things.handle(r).slot;
        let live = self.cells.is_thing_active(slot);
        let (parked, tier) = match self.cells.filing[slot as usize] {
            // `bw_active = True`, then `tiers.pin`.
            Filing::Persistent => (Parked::No, TIER_NEAR),
            Filing::Light if live => (Parked::No, NO_TIER),
            Filing::Light => (Parked::Light, NO_TIER),
            _ if live => {
                let cell = self.cells.thing_cell[slot as usize];
                (Parked::No, self.tiers.cell_tier(cell).unwrap_or(NO_TIER))
            }
            _ => (Parked::Thing, TIER_DORMANT),
        };
        world.park_things([r], parked);
        world.set_tier(r, tier);
    }

    /// `_apply_delta(delta)`: switch the world on and off for one delta.
    fn apply(&mut self, world: &mut World, log: &mut WriteLog, delta: &Delta) {
        fio_prof::scope!("cells switched");
        if let Some(entered) = self.entered.as_mut() {
            entered.extend_from_slice(&delta.things_entering);
        }
        // What is switched on is back in memory first.
        if let Some(paging) = self.paging.as_mut() {
            let cells = &self.cells;
            let brushes = delta
                .brushes_entering
                .iter()
                .filter_map(|&s| cells.brush_handle(s));
            let things = delta.things_entering.iter().chain(&delta.lights_entering);
            let things = things.filter_map(|&s| cells.thing_handle(s));
            let coming: Vec<ObjectRef> = brushes
                .map(ObjectRef::Brush)
                .chain(things.map(ObjectRef::Thing))
                .collect();
            paging.bring(world, log, cells, &coming);
        }
        for (slots, parked) in [
            (&delta.brushes_leaving, true),
            (&delta.brushes_entering, false),
        ] {
            for &slot in slots {
                let h = self.cells.brush_handle(slot);
                let row = h.and_then(|h| world.brushes.row(h));
                world.park_brushes(row, parked);
            }
        }
        for (slots, parked, tier) in [
            (&delta.things_leaving, Parked::Thing, Some(TIER_DORMANT)),
            // (Its cell's tier follows: `retier`, `place_refiled`.)
            (&delta.things_entering, Parked::No, Some(NO_TIER)),
            (&delta.lights_leaving, Parked::Light, None),
            (&delta.lights_entering, Parked::No, None),
        ] {
            for &slot in slots {
                let h = self.cells.thing_handle(slot);
                let Some(row) = h.and_then(|h| world.things.row(h)) else {
                    continue;
                };
                world.park_things([row], parked);
                if let Some(tier) = tier {
                    world.set_tier(row, tier);
                }
            }
        }
        if let Some(paging) = self.paging.as_mut() {
            for &slot in &delta.brushes_leaving {
                if let Some(h) = self.cells.brush_handle(slot) {
                    paging.parked(&self.cells, ObjectRef::Brush(h));
                }
            }
            for &slot in delta.things_leaving.iter().chain(&delta.lights_leaving) {
                if let Some(h) = self.cells.thing_handle(slot) {
                    paging.parked(&self.cells, ObjectRef::Thing(h));
                }
            }
        }
    }

    /// `tiers.update(manager, px, pz)`, the stamps written.
    fn retier(&mut self, world: &mut World, players: Players) {
        fio_prof::scope!("tiers");
        self.tiers.update(&self.cells, players);
        for &(slot, tier) in &self.tiers.stamps {
            self.stamp(world, slot, tier);
        }
    }

    /// `_stamp(obj, tier)`.
    fn stamp(&self, world: &mut World, slot: u32, tier: u8) {
        let h = self.cells.thing_handle(slot);
        if let Some(r) = h.and_then(|h| world.things.row(h)) {
            world.set_tier(r, tier);
        }
    }

    /// `refile_things(things)` (the `physics.crossed_cell` handler): the
    /// bodies that crossed a cell on the step just taken re-filed, parked
    /// when they left the live region and given the tier of the resident
    /// cell they rolled into. Returns whether any filing changed.
    pub fn refile_things(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        things: &[Handle],
        players: Players,
    ) -> bool {
        if things.is_empty() {
            return false;
        }
        let mut moved = std::mem::take(&mut self.moved);
        self.cells.refile_things(world, things, players, &mut moved);
        let changed = moved.changed;
        if changed {
            self.apply(world, log, &moved);
            if !moved.entering_cells.is_empty() {
                // An empty cell in range was activated for it.
                self.retier(world, players);
            }
            self.place_refiled(world, &moved);
            self.may_go(&moved);
        }
        self.moved = moved;
        changed
    }

    /// Disk streaming is told of what was filed again while parked.
    fn may_go(&mut self, moved: &Delta) {
        if let Some(paging) = self.paging.as_mut() {
            for &slot in &moved.things_refiled {
                if let Some(h) = self.cells.thing_handle(slot) {
                    paging.parked(&self.cells, ObjectRef::Thing(h));
                }
            }
        }
    }

    /// The brushes of these slots moved, were made or taken away (`None`):
    /// each is filed in the cells it is given, and parked or brought in as
    /// they have it. Returns whether any filing changed.
    fn refile_brushes(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        mut brushes: Vec<Refiled>,
        players: Players,
    ) -> bool {
        if brushes.is_empty() {
            return false;
        }
        // (In one order, whoever told of them first.)
        brushes.sort_unstable_by_key(|b| b.0);
        brushes.dedup_by_key(|b| b.0);
        let mut delta = std::mem::take(&mut self.moved);
        delta.clear();
        for &(slot, now) in &brushes {
            self.cells.refile_brush(slot, now, players, &mut delta);
        }
        let changed = delta.changed;
        if changed {
            self.apply(world, log, &delta);
            if !delta.entering_cells.is_empty() {
                self.retier(world, players);
            }
            // (One that is new was in no cell before, to be parked with.)
            for (slot, _) in brushes {
                if let Some(r) = world.brushes.slot_row(slot) {
                    world.park_brushes([r], !self.cells.is_brush_active(slot));
                }
            }
        }
        self.moved = delta;
        changed
    }

    /// The brush of a slot the journal names, by its record.
    fn written_brush(&self, world: &World, solver: &dyn Solver, slot: u32) -> Refiled {
        let now = world.brushes.slot_row(slot).map(|r| {
            let rec = &world.brushes.records[r];
            let range = match world.brushes.is_away(r) {
                // (Nobody writes to one whose record is away.)
                true => self.cells.brush_range[slot as usize],
                false => brush_cell_range(rec, solver, self.cells.cell_size),
            };
            (world.brushes.handle(r), range)
        });
        (slot, now)
    }

    /// `_place_refiled(moved)`: a thing re-filed into a resident cell takes
    /// that cell's tier.
    fn place_refiled(&self, world: &mut World, moved: &Delta) {
        for i in 0..moved.things_refiled.len() {
            let slot = moved.things_refiled[i];
            if !self.cells.is_thing_active(slot) {
                continue;
            }
            let id = self.cells.thing_cell[slot as usize];
            if let Some(tier) = (id != NONE).then(|| self.tiers.cell_tier(id)).flatten() {
                self.stamp(world, slot, tier);
            }
        }
    }

    /// `sync_world()`: what came into the world since the last look is parked
    /// or kept live by its cell and stamped with its tier, as if it had been
    /// there from the start; what left it is forgotten. Returns whether
    /// anything changed.
    fn sync_world(&mut self, world: &mut World, log: &mut WriteLog, players: Players) -> bool {
        if self.epoch == world.epoch {
            return false;
        }
        self.sync_all(world, log, players)
    }

    /// [`Streaming::sync_world`], whether or not anything came or went.
    fn sync_all(&mut self, world: &mut World, log: &mut WriteLog, players: Players) -> bool {
        self.epoch = world.epoch;
        let mut delta = std::mem::take(&mut self.moved);
        let registered = self
            .cells
            .sync_things(world, &PERSISTENT_TYPES, players, &mut delta);
        let changed = delta.changed;
        for &slot in &registered {
            let Some(h) = self.cells.thing_handle(slot) else {
                continue;
            };
            // (A live one is switched on with its cell, below.)
            let live = self.cells.is_thing_active(slot);
            let pinned = self.cells.filing[slot as usize] == Filing::Persistent;
            if let Some(r) = world.things.row(h).filter(|_| pinned || !live) {
                self.place(world, r);
            }
        }
        if changed {
            self.apply(world, log, &delta);
            if !delta.entering_cells.is_empty() {
                self.retier(world, players);
            }
            // `tiers.place(manager, entities)`.
            delta.things_refiled = registered;
            self.place_refiled(world, &delta);
        }
        self.moved = delta;
        changed
    }

    /// The objects in these slots were edited, made or taken away in the
    /// editor (`editor`): each is filed as it is now, and parked or brought
    /// in as its cells have it. A slot may be named more than once. Returns
    /// whether there were any.
    fn edited(
        &mut self,
        world: &mut World,
        solver: &dyn Solver,
        log: &mut WriteLog,
        (brushes, things): (&[u32], &[u32]),
        players: Players,
    ) -> bool {
        let any = !(brushes.is_empty() && things.is_empty());
        let written = |&s: &u32| self.written_brush(world, solver, s);
        let brushes: Vec<Refiled> = brushes.iter().map(written).collect();
        self.refile_brushes(world, log, brushes, players);
        if !things.is_empty() {
            for &s in things {
                if self.cells.thing_handle(s).is_some() {
                    self.cells.unfile(s);
                }
            }
            // (These to be filed again, and no others looked at.)
            let rows = things.iter().filter_map(|&s| world.things.slot_row(s));
            let edited = rows.map(|r| world.things.handle(r));
            self.cells.unfiled.extend(edited);
            self.sync_all(world, log, players);
        }
        any
    }

    /// `_sync_visual_horizon()`, `_sync_fit(fit)`: the radii and tiers from
    /// now on, `seen` being the ground each player's overhead camera shows
    /// (`None`: another camera, the map's own radii). The next tick acts on
    /// them. A few compares when nothing changed.
    pub fn look(&mut self, seen: &[Option<fit::Footprint>]) {
        if self.fits.is_empty() && seen.iter().all(Option::is_none) {
            return;
        }
        let own = (self.cells.activation_radius, self.cells.deactivation_radius);
        let mut resized = self
            .fits
            .iter()
            .skip(seen.len())
            .any(|f| f.residency.is_some());
        let mut reshaped = resized;
        self.fits.resize(seen.len(), fit::Fit::default());
        for (f, seen) in self.fits.iter_mut().zip(seen) {
            let (residency, near) = seen.and_then(|s| fit::fitted(own.0, own.1, &s)).unzip();
            if residency != f.residency {
                resized = true;
                f.residency = residency;
                if residency.is_none() {
                    f.refreshed = None;
                }
            } else if near == f.near {
                continue;
            }
            reshaped = true;
            f.near = near;
            f.tiered = None;
        }
        if resized {
            let radii = |f: &fit::Fit| f.residency.map_or(own, |r| (r.activation, r.deactivation));
            self.cells.fitted = self.fits.iter().map(radii).collect();
            self.resized = true;
        }
        if reshaped {
            let own = self.tiers.bands;
            let bands = |f: &fit::Fit| {
                f.residency.map_or(own, |r| Bands {
                    near_rect: f.near,
                    ..Bands::new(r.activation, r.activation)
                })
            };
            self.tiers.fitted = self.fits.iter().map(bands).collect();
            self.tiers.forget();
        }
        if self.fits.iter().all(|f| f.residency.is_none()) {
            self.fits.clear();
            self.cells.fitted.clear();
            self.tiers.fitted.clear();
        }
    }

    /// `bound_view_horizon`: how far the player at `place` can see, which is
    /// as far as the world round them is live.
    pub fn view_limit(&self, place: usize) -> f64 {
        let fit = self.fits.get(place).and_then(|f| f.residency);
        fit.map_or(self.cells.activation_radius, |r| r.limit)
    }

    /// `tick()`: one compare until the player crosses a cell edge; then the
    /// resident things that walked into another cell are re-filed, the
    /// active set is recomputed and only what entered or left is touched.
    /// Seen from overhead, a player's own movement does so too, and the
    /// tiers' at a shorter step. Returns whether anything was switched.
    pub fn tick(&mut self, world: &mut World, log: &mut WriteLog, players: Players) -> bool {
        if let Some(paging) = self.paging.as_mut() {
            if paging.failed() {
                paging.bring_all(world, log, &self.cells);
            }
            paging.look(&self.cells, players);
        }
        let synced = self.sync_world(world, log, players);
        let crossed = self.cells.crossed(players);
        let fitted = || {
            self.fits
                .iter()
                .zip(players)
                .filter(|(f, _)| f.residency.is_some())
        };
        let refresh = fitted().any(|(f, p)| fit::moved(p, f.refreshed, fit::FIT_REFRESH));
        let retier = fitted().any(|(f, p)| fit::moved(p, f.tiered, fit::FIT_RETIER));
        if !(crossed || refresh || retier || self.resized) {
            return synced;
        }
        for (f, p) in self.fits.iter_mut().zip(players) {
            f.tiered = Some(*p);
            if refresh {
                f.refreshed = Some(*p);
            }
        }
        let resized = std::mem::take(&mut self.resized) || refresh;
        let mut moved = std::mem::take(&mut self.moved);
        moved.clear();
        if crossed || refresh {
            self.cells.refile_moved_things(world, players, &mut moved);
        }
        if moved.changed {
            self.apply(world, log, &moved);
        }
        let mut delta = std::mem::take(&mut self.delta);
        self.cells.update(players, resized, &mut delta);
        if delta.changed {
            self.apply(world, log, &delta);
        }
        self.retier(world, players);
        self.place_refiled(world, &moved);
        let changed = synced || delta.changed || moved.changed;
        // One that leaves may have been made to reach further while it was
        // live, and reach the player still: it is asked now, and at no
        // crossing before.
        let gone = moved.lights_leaving.iter().chain(&delta.lights_leaving);
        let gone: Vec<Handle> = gone.filter_map(|&s| self.cells.thing_handle(s)).collect();
        self.delta = delta;
        self.moved = moved;
        self.refile_things(world, log, &gone, players);
        changed
    }
}

#[cfg(test)]
mod tests {
    //! The cell index and parking, after `plugins/bigworld/tests`
    //! (`test_manager.py`, `test_runtime.py`, `test_tiers.py`,
    //! `test_editor_streaming.py`) in what they assert about residency.
    //! The whole system is held against the oracle tick by tick in
    //! `fio-diff` (`tests/trace.rs`, `tests/streaming.rs`).
    use super::*;
    use fio_geometry::GeoCache;

    fn obj(pairs: &[(&str, Value)]) -> Map {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    fn v3(p: [f64; 3]) -> Value {
        Value::Array(p.iter().map(|&f| Value::Float(f)).collect())
    }

    fn brush(id: &str, x: f64, z: f64) -> Map {
        obj(&[
            ("pos", v3([x, 0.0, z])),
            ("size", v3([64.0, 64.0, 64.0])),
            ("id", id.into()),
        ])
    }

    fn thing(kind: &str, name: &str, pos: [f64; 3], extra: &[(&str, Value)]) -> Map {
        let mut props = obj(&[
            ("type", kind.into()),
            ("name", name.into()),
            ("id", name.into()),
        ]);
        for (k, v) in extra {
            props.insert(*k, v.clone());
        }
        obj(&[
            ("type", kind.into()),
            ("pos", v3(pos)),
            ("properties", Value::Object(props)),
        ])
    }

    /// A strip of world along +x: a brush and a monster every 512 units,
    /// a light near the start, the switch entity (radii 1024 / 1280).
    fn world(switch_type: &str) -> World {
        let mut w = World::new();
        for i in 0..12 {
            w.add_brush(brush(&format!("b{i}"), 256.0 + 512.0 * i as f64, 0.0));
        }
        w.add_thing_record(&thing(
            switch_type,
            "Switch",
            [9000.0, 0.0, 0.0],
            &[
                ("activation_radius", 1024.0.into()),
                ("deactivation_radius", 1280.0.into()),
            ],
        ));
        w.add_thing_record(&thing("playerstart", "Start", [100.0, 50.0, 0.0], &[]));
        w.add_thing_record(&thing(
            "light",
            "Lamp",
            [300.0, 50.0, 0.0],
            &[("radius", 100.0.into())],
        ));
        for i in 0..12 {
            w.add_thing_record(&thing(
                "monster",
                &format!("m{i}"),
                [300.0 + 512.0 * i as f64, 0.0, 10.0],
                &[],
            ));
        }
        w.add_thing_record(&thing("logic_relay", "Relay", [8000.0, 0.0, 0.0], &[]));
        w
    }

    fn hidden_brushes(w: &World) -> Vec<bool> {
        w.brushes
            .records
            .iter()
            .enumerate()
            .map(|(r, _)| w.brushes.hidden(r))
            .collect()
    }

    /// Hidden, disabled, and its tier.
    fn live(w: &World, name: &str) -> (bool, bool, u8) {
        let r = (0..w.things.len())
            .find(|&r| &*w.things.names[r] == name)
            .unwrap();
        (w.things.hidden(r), w.things.disabled(r), w.things.tier[r])
    }

    const PARKED: (bool, bool, u8) = (true, true, TIER_DORMANT);
    const NEAR: (bool, bool, u8) = (false, false, TIER_NEAR);

    /// Slots come and go in the order a plain list searched for each gives.
    #[test]
    fn the_live_list_keeps_the_order_of_a_searched_one() {
        let (mut live, mut plain) = (Live::default(), Vec::new());
        let mut seed = 7u64;
        for _ in 0..4000 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let slot = (seed >> 33) as u32 % 60;
            let at = plain.iter().position(|&s| s == slot);
            match (at, (seed >> 50) % 4) {
                (None, 0) => live.remove(slot),
                (None, 1) => live.swap_remove(slot),
                (None, _) => {
                    live.push(slot);
                    plain.push(slot);
                }
                (Some(i), 0) => {
                    live.remove(slot);
                    plain.remove(i);
                }
                (Some(i), _) => {
                    live.swap_remove(slot);
                    plain.swap_remove(i);
                }
            }
            assert_eq!(live.slots, plain);
        }
    }

    #[test]
    fn config_reads_each_field_with_its_own_default() {
        assert_eq!(Config::from_props(&Map::new()), Config::default());
        let c = Config::from_props(&obj(&[
            ("enabled", "no".into()),
            ("editor_streaming", "ON".into()),
            ("terrain_fill", Value::Int(1)),
            ("terrain_infinite", Value::Float(1.0)),
            ("activation_radius", "4096".into()),
            ("deactivation_radius", Value::Int(1000)),
            ("sim_near_radius", "far".into()),
            ("disk_streaming", Value::Null),
        ]));
        assert!(!c.enabled && c.editor_streaming && c.terrain_fill);
        assert!(!c.terrain_infinite, "str(1.0) is '1.0', which is not a yes");
        assert_eq!(c.activation_radius, 4096.0);
        assert_eq!(
            c.deactivation_radius, 4096.0,
            "never inside the activation radius"
        );
        assert_eq!(c.sim_near_radius, 1024.0, "not a number: the default");
        assert!(!c.disk_streaming);
    }

    #[test]
    fn no_switch_entity_means_no_streaming() {
        let mut w = World::new();
        w.add_brush(brush("b", 0.0, 0.0));
        w.add_thing_record(&thing("playerstart", "Start", [0.0; 3], &[]));
        assert!(Config::of(&w).is_none());
        assert!(edit_view(&w).is_none());
        let before = fio_json::dumps_compact(&w.to_level());
        let log = WriteLog::default();
        assert!(Streaming::start(&mut w, &GeoCache::new(), &[[0.0; 3]]).is_none());
        assert_eq!(
            fio_json::dumps_compact(&w.to_level()),
            before,
            "nothing was touched"
        );
        assert!(log.is_empty());
    }

    #[test]
    fn a_switch_that_is_not_enabled_streams_nothing() {
        let mut w = world("bigworld");
        let h = w.things.handle(0);
        w.set_thing_property(h, "enabled", Value::Bool(false));
        assert!(edit_view(&w).is_none());
        assert!(Streaming::start(&mut w, &GeoCache::new(), &[[0.0; 3]]).is_none());
    }

    #[test]
    fn a_light_volume_is_live_while_its_box_reaches_a_live_cell() {
        // Round x = 100 with 1,024 to go by, the cells from x = 0 to 1,536
        // are live and the one from 1,536 is not. All three stand in that.
        let doc = r#"{"version":5,"brushes":[{"id":"b0","pos":[0,0,0],"size":[64,64,64]}],"things":[
            {"type":"BigWorldSettings","pos":[0,0,0],"properties":{"id":"s","name":"s",
                "activation_radius":1024,"deactivation_radius":1024,"sim_near_radius":512}},
            {"type":"light_volume","pos":[1700,64,40],"properties":{"id":"wide","name":"wide",
                "volume_size":[600,128,64]}},
            {"type":"light_volume","pos":[1700,64,40],"properties":{"id":"small","name":"small",
                "volume_size":[64,128,64]}},
            {"type":"light","pos":[1700,64,40],"properties":{"id":"lamp","name":"lamp","radius":300}}]}"#;
        let mut w = World::from_level(&fio_json::parse(doc).unwrap()).unwrap();
        Streaming::start(&mut w, &GeoCache::new(), &[[100.0, 50.0, 0.0]]).expect("it streams");
        let lit = |name: &str| {
            let (hidden, disabled, _) = live(&w, name);
            (hidden, disabled)
        };
        // The wide one's box comes to x = 1,400, as the lamp's radius does.
        assert_eq!(lit("lamp"), (false, false));
        assert_eq!(lit("wide"), (false, false), "it lights what is live");
        // The small one reaches no live cell: parked as a light is, hidden
        // and not disabled.
        assert_eq!(lit("small"), (true, false));
    }

    #[test]
    fn the_legacy_type_name_switches_streaming_on_too() {
        for name in [
            "bigworld",
            "bigworldsettings",
            "BigWorld",
            "big_world_settings",
        ] {
            let mut w = world(name);
            assert_eq!(switch_row(&w), Some(0), "{name}");
            let s = Streaming::start(&mut w, &GeoCache::new(), &[[100.0, 50.0, 0.0]]);
            assert!(s.is_some(), "{name}");
            assert!(
                hidden_brushes(&w).iter().any(|&h| h),
                "{name}: far brushes are parked"
            );
        }
    }

    #[test]
    fn play_parks_what_is_far_and_brings_in_what_the_player_nears() {
        let mut w = world("bigworld");
        let authored = fio_json::dumps_compact(&w.to_level());
        let mut log = WriteLog::default();
        let solver = GeoCache::new();
        let mut s = Streaming::start(&mut w, &solver, &[[100.0, 50.0, 0.0]]).unwrap();
        // Cells whose nearest edge is within 1024 of x=100: columns 0..=2
        // (cell 2 starts at 1024: 924 away; cell 3 at 1536: 1436 away).
        let h = hidden_brushes(&w);
        assert_eq!(&h[..4], [false, false, false, true]);
        assert!(h[4..].iter().all(|&x| x));
        assert_eq!(live(&w, "m0"), NEAR);
        assert_eq!(live(&w, "m5"), PARKED);
        // Globals are never parked, wherever they stand; a light is hidden
        // but not disabled.
        assert_eq!(live(&w, "Relay"), NEAR);
        assert_eq!(live(&w, "Lamp"), (false, false, NO_TIER));
        // The switch entity and the start are ordinary things in Play.
        assert_eq!(live(&w, "Switch"), PARKED);

        // Within the cell: nothing is recomputed.
        assert!(!s.tick(&mut w, &mut log, &[[400.0, 50.0, 0.0]]));
        // Into cell 1 (x = 600): cell 3 (starts 1536, 936 away) comes in.
        assert!(s.tick(&mut w, &mut log, &[[600.0, 50.0, 0.0]]));
        assert_eq!(&hidden_brushes(&w)[..5], [false, false, false, false, true]);
        assert_eq!(live(&w, "m3"), NEAR);
        // Back into cell 0 at x = 500: cell 3 is 1036 away, past the
        // activation radius but inside the deactivation radius: kept.
        s.tick(&mut w, &mut log, &[[500.0, 50.0, 0.0]]);
        assert!(!hidden_brushes(&w)[3], "hysteresis keeps the cell");
        // Far along: the start's cells are dropped, the far end is live.
        assert!(s.tick(&mut w, &mut log, &[[5000.0, 50.0, 0.0]]));
        let h = hidden_brushes(&w);
        assert!(h[0] && h[1] && !h[9] && !h[10]);
        assert_eq!(live(&w, "m0"), PARKED);
        assert_eq!(live(&w, "Lamp"), (true, false, NO_TIER));

        // No record was written; Stop makes everything live again.
        assert_eq!(fio_json::dumps_compact(&w.to_level()), authored);
        assert!(log.is_empty());
        w.unpark_all();
        assert!(hidden_brushes(&w).iter().all(|&h| !h));
        for name in ["m0", "m5", "Relay", "Lamp"] {
            assert_eq!(live(&w, name), (false, false, NO_TIER), "{name}");
        }
    }

    #[test]
    fn a_thing_that_walks_out_of_the_live_region_is_parked_on_the_next_crossing() {
        let mut w = world("bigworld");
        let mut log = WriteLog::default();
        let mut s = Streaming::start(&mut w, &GeoCache::new(), &[[100.0, 50.0, 0.0]]).unwrap();
        let m1 = (0..w.things.len())
            .find(|&r| &*w.things.names[r] == "m1")
            .unwrap();
        let h = w.things.handle(m1);
        // m1 wanders far off, and m2 into the player's cell.
        w.set_thing_pos(h, fio_math::DVec3::new(4000.0, 0.0, 0.0));
        let m2 = w.things.handle(m1 + 1);
        w.set_thing_pos(m2, fio_math::DVec3::new(200.0, 0.0, 0.0));
        assert!(!live(&w, "m1").0, "not until a crossing");
        s.tick(&mut w, &mut log, &[[600.0, 50.0, 0.0]]);
        assert_eq!(live(&w, "m1"), PARKED);
        assert_eq!(live(&w, "m2"), NEAR);
    }

    /// `test_bigworld_soma_bodies.py`: the bodies a step reports as having
    /// crossed a cell are re-filed at once, with no player crossing: one
    /// that left the live region is parked, one that stays takes its new
    /// cell's tier; what the index does not hold resident is skipped.
    #[test]
    fn bodies_that_crossed_a_cell_are_refiled_without_a_player_crossing() {
        let mut w = world("bigworld");
        let mut log = WriteLog::default();
        let mut s = Streaming::start(&mut w, &GeoCache::new(), &[[100.0, 50.0, 0.0]]).unwrap();
        let row = |w: &World, n: &str| {
            (0..w.things.len())
                .find(|&r| &*w.things.names[r] == n)
                .unwrap()
        };
        let (m0, m1, m5) = (row(&w, "m0"), row(&w, "m1"), row(&w, "m5"));
        let (h0, h1, h5) = (
            w.things.handle(m0),
            w.things.handle(m1),
            w.things.handle(m5),
        );
        w.set_thing_pos(h0, fio_math::DVec3::new(4000.0, 0.0, 0.0));
        w.set_thing_pos(h1, fio_math::DVec3::new(1100.0, 0.0, 10.0));
        let before = s.cells.thing_cell.clone();
        // Not crossed: nothing to do; the player stands where it stood.
        assert!(!s.refile_things(&mut w, &mut log, &[], &[[100.0, 50.0, 0.0]]));
        assert!(s.refile_things(&mut w, &mut log, &[h0, h1, h5], &[[100.0, 50.0, 0.0]]));
        assert_eq!(live(&w, "m0"), PARKED, "rolled out of the live region");
        assert_ne!(
            s.cells.thing_cell[h1.slot as usize],
            before[h1.slot as usize]
        );
        let cell = s.cells.thing_cell[h1.slot as usize];
        let tier = s.tiers.cell_tier(cell).unwrap();
        assert_eq!(live(&w, "m1"), (false, false, tier));
        // m5 is parked, so not resident: skipped, filed where it was.
        assert_eq!(
            s.cells.thing_cell[h5.slot as usize],
            before[h5.slot as usize]
        );
        // Asked again with nothing moved since: no change.
        assert!(!s.refile_things(&mut w, &mut log, &[h1], &[[100.0, 50.0, 0.0]]));
    }

    #[test]
    fn the_editor_holds_only_what_is_resident_around_the_start_in_file_order() {
        let w = world("bigworldsettings");
        let (brushes, things) = resident_rows(&w, &GeoCache::new()).unwrap();
        assert_eq!(brushes, [0, 1, 2]);
        let names: Vec<&str> = things.iter().map(|&r| &*w.things.names[r]).collect();
        // The switch, the start and globals are always held; the lamp and
        // the monsters of the live cells with them; in file order.
        assert_eq!(
            names,
            ["Switch", "Start", "Lamp", "m0", "m1", "m2", "Relay"]
        );
        let view = edit_view(&w).unwrap();
        assert_eq!((view.brushes.len(), view.things.len()), (3, 7));
        assert_eq!(&*view.things.names[3], "m0");
        // The window is authored records only: nothing is parked in it.
        assert!(view
            .brushes
            .records
            .iter()
            .all(|b| !b.contains_key("hidden")));
    }

    #[test]
    fn tiers_have_hysteresis_on_the_way_out() {
        let t = Bands::new(1024.0, 2048.0);
        let d = |x: f64| x * x;
        assert_eq!(t.tier_for_distance_sq(d(1000.0), None), TIER_NEAR);
        // Just past the near radius: NEAR is kept (1.125x on the way out),
        // but a cell coming in from ACTIVE must reach the radius itself.
        assert_eq!(
            t.tier_for_distance_sq(d(1100.0), Some(TIER_NEAR)),
            TIER_NEAR
        );
        assert_eq!(
            t.tier_for_distance_sq(d(1100.0), Some(TIER_ACTIVE)),
            TIER_ACTIVE
        );
        assert_eq!(
            t.tier_for_distance_sq(d(2100.0), Some(TIER_ACTIVE)),
            TIER_ACTIVE
        );
        assert_eq!(
            t.tier_for_distance_sq(d(2100.0), Some(TIER_DISTANT)),
            TIER_DISTANT
        );
        assert_eq!(t.tier_for_distance_sq(d(2400.0), None), TIER_DISTANT);
        let t = Bands::new(4096.0, 2048.0);
        assert_eq!(t.near_radius, 2048.0, "clamped to the active radius");
    }

    #[test]
    fn terrain_fill_asks_for_the_world_or_for_ever() {
        let mut w = world("bigworld");
        let h = w.things.handle(0);
        let s = Streaming::start(&mut w, &GeoCache::new(), &[[0.0; 3]]).unwrap();
        assert_eq!(s.terrain_extent(), None);
        w.set_thing_property(h, "terrain_fill", Value::Bool(true));
        let s = Streaming::start(&mut w, &GeoCache::new(), &[[0.0; 3]]).unwrap();
        // Cells 0..=17 in x (the switch at 9000), -1..=0 in z (the lamp's reach).
        assert_eq!(s.terrain_extent(), Some([0.0, -512.0, 9216.0, 512.0]));
        w.set_thing_property(h, "terrain_infinite", Value::Bool(true));
        let s = Streaming::start(&mut w, &GeoCache::new(), &[[0.0; 3]]).unwrap();
        assert_eq!(s.terrain_extent(), Some([-1.0e7, -1.0e7, 1.0e7, 1.0e7]));
    }

    const PARKED_HIDDEN_KEY: &str = "_bw_parked_hidden";
    const PARKED_DISABLED_KEY: &str = "_bw_parked_disabled";
    const SIM_TIER_KEY: &str = "_sim_tier";

    fn truthy(m: &Map, k: &str) -> Value {
        m.get(k).cloned().unwrap_or(Value::Bool(false))
    }

    /// `_set_brush_active(brush, False)`.
    fn park_brush(b: &mut Map) {
        if !b.contains_key(PARKED_HIDDEN_KEY) {
            let was = truthy(b, "hidden");
            b.insert(PARKED_HIDDEN_KEY, was);
        }
        b.insert("hidden", Value::Bool(true));
        b.insert("bw_active", Value::Bool(false));
    }

    /// `_set_brush_active(brush, True)`.
    fn unpark_brush(b: &mut Map) {
        if let Some(was) = b.remove(PARKED_HIDDEN_KEY) {
            b.insert("hidden", was);
        }
        b.insert("bw_active", Value::Bool(true));
    }

    /// `_restore_thing(thing)`: also a light switched on.
    fn restore_thing(p: &mut Map) {
        if let Some(was) = p.remove(PARKED_HIDDEN_KEY) {
            p.insert("hidden", was);
        }
        if let Some(was) = p.remove(PARKED_DISABLED_KEY) {
            p.insert("disabled", was);
        }
        p.insert("bw_active", Value::Bool(true));
    }

    /// `_set_thing_active(thing, False)`, its DORMANT stamp included.
    fn park_thing(p: &mut Map) {
        p.insert(SIM_TIER_KEY, Value::Int(i64::from(TIER_DORMANT)));
        if !p.contains_key(PARKED_HIDDEN_KEY) {
            let was = truthy(p, "hidden");
            p.insert(PARKED_HIDDEN_KEY, was);
        }
        if !p.contains_key(PARKED_DISABLED_KEY) {
            let was = truthy(p, "disabled");
            p.insert(PARKED_DISABLED_KEY, was);
        }
        p.insert("hidden", Value::Bool(true));
        p.insert("disabled", Value::Bool(true));
        p.insert("bw_active", Value::Bool(false));
    }

    /// `_set_thing_active(thing, True)`.
    fn unpark_thing(p: &mut Map) {
        restore_thing(p);
        p.remove(SIM_TIER_KEY);
    }

    /// `_set_light_active(light, False)`.
    fn park_light(p: &mut Map) {
        if !p.contains_key(PARKED_HIDDEN_KEY) {
            let was = truthy(p, "hidden");
            p.insert(PARKED_HIDDEN_KEY, was);
        }
        p.insert("hidden", Value::Bool(true));
        p.insert("bw_active", Value::Bool(false));
    }

    /// What Python's streaming makes of the records, object by object: what it
    /// parks is hidden and disabled in them, what it brings in is as it was.
    struct Python {
        brushes: Vec<(bool, Map)>,
        things: Vec<(bool, Map)>,
    }

    impl Python {
        /// `BigWorldSession.start()`: everything parked, the globals pinned.
        fn new(w: &World, cells: &Cells) -> Python {
            let mut p = Python {
                brushes: w
                    .brushes
                    .records
                    .iter()
                    .map(|b| (false, b.clone()))
                    .collect(),
                things: w.things.props.iter().map(|p| (false, p.clone())).collect(),
            };
            p.brushes.iter_mut().for_each(|(_, b)| park_brush(b));
            for (r, (_, t)) in p.things.iter_mut().enumerate() {
                match cells.filing[w.things.handle(r).slot as usize] {
                    Filing::Persistent => {
                        t.insert("bw_active", Value::Bool(true));
                        t.insert(SIM_TIER_KEY, Value::Int(i64::from(TIER_NEAR)));
                    }
                    Filing::Light => park_light(t),
                    _ => park_thing(t),
                }
            }
            p
        }

        /// What has come in or gone, one after another, and the tiers.
        fn follow(&mut self, w: &World, s: &Streaming) {
            for (r, (was, b)) in self.brushes.iter_mut().enumerate() {
                let now = s.cells.is_brush_active(w.brushes.handle(r).slot);
                if std::mem::replace(was, now) != now {
                    if now {
                        unpark_brush(b)
                    } else {
                        park_brush(b)
                    }
                }
            }
            for (r, (was, t)) in self.things.iter_mut().enumerate() {
                let slot = w.things.handle(r).slot;
                let now = s.cells.is_thing_active(slot);
                let turned = std::mem::replace(was, now) != now;
                match s.cells.filing[slot as usize] {
                    Filing::Persistent => {}
                    Filing::Light if turned && now => restore_thing(t),
                    Filing::Light if turned => park_light(t),
                    Filing::Light => {}
                    _ => {
                        if turned {
                            if now {
                                unpark_thing(t)
                            } else {
                                park_thing(t)
                            }
                        }
                        let cell = s.cells.thing_cell[slot as usize];
                        if let Some(tier) = s.tiers.cell_tier(cell).filter(|_| now) {
                            t.insert(SIM_TIER_KEY, Value::Int(i64::from(tier)));
                        }
                    }
                }
            }
        }

        /// The World's columns say what these records say, and its own
        /// records what they said before.
        fn same(&self, w: &World, authored: &Value, what: &str) {
            let on = |m: &Map, k: &str| m.get(k).is_some_and(Value::truthy);
            for (r, (live, b)) in self.brushes.iter().enumerate() {
                assert_eq!(w.brushes.hidden(r), on(b, "hidden"), "{what}: brush {r}");
                assert_eq!(w.brushes.is_parked(r), !live, "{what}: brush {r}");
            }
            for (r, (_, t)) in self.things.iter().enumerate() {
                let tier = t.get(SIM_TIER_KEY).and_then(Value::as_i64);
                assert_eq!(
                    (w.things.hidden(r), w.things.disabled(r), w.things.tier[r]),
                    (
                        on(t, "hidden"),
                        on(t, "disabled"),
                        tier.map_or(NO_TIER, |t| t as u8)
                    ),
                    "{what}: thing {r}"
                );
                assert_eq!(
                    w.things.is_parked(r),
                    !on(t, "bw_active"),
                    "{what}: thing {r}"
                );
                for key in ["hidden", "disabled"] {
                    let live = w.things.live_value(r, key).is_some_and(Value::truthy);
                    assert_eq!(live, on(t, key), "{what}: thing {r} {key}");
                }
            }
            assert!(w.to_level() == *authored, "{what}: no record was written");
        }
    }

    /// Objects with `hidden` / `disabled` authored either way, lights, globals.
    fn made() -> World {
        let mut w = world("bigworld");
        for i in 0..1400i64 {
            let at = [(i * 37 % 9000) as f64, 0.0, (i * 91 % 5000) as f64 - 2500.0];
            let mut b = brush(&format!("x{i}"), at[0], at[2]);
            let kind = ["monster", "light", "logic_relay", "speaker"][(i % 4) as usize];
            let mut extra: Vec<(&str, Value)> = vec![("radius", Value::Int(i % 700))];
            if i % 3 == 0 {
                b.insert("hidden", Value::Bool(i % 2 == 0));
                extra.push(("hidden", Value::Bool(i % 2 == 0)));
            }
            if i % 5 == 0 {
                extra.push(("disabled", Value::Bool(i % 2 == 1)));
            }
            b.insert("last", Value::Int(i));
            w.add_brush(b);
            w.add_thing_record(&thing(kind, &format!("y{i}"), at, &extra));
        }
        w
    }

    /// Play start, a walk across cells and Stop leave every object as
    /// Python's writes into its record do, with no record written.
    #[test]
    fn columns_say_what_python_writes_into_the_records() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps/Office_1970s.json");
        let doc = fio_json::parse_bytes(&fio_format::pack_maps::read(&path).unwrap()).unwrap();
        for (name, mut w) in [
            ("made", made()),
            ("Office_1970s", World::from_level_owned(doc).unwrap()),
        ] {
            let at = crate::session::pick_start(&w).unwrap().pos;
            let authored = w.to_level();
            let before = (w.brushes.flags.clone(), w.things.flags.clone());
            let written = (w.brushes.revision.clone(), w.things.revision.clone());
            let mut log = WriteLog::default();
            let mut s = Streaming::start(&mut w, &GeoCache::new(), &[at]).unwrap();
            let mut python = Python::new(&w, &s.cells);
            python.follow(&w, &s);
            python.same(&w, &authored, name);
            // The journals name what was hidden or shown, and what was given
            // a tier.
            let all = fio_world::journal::ALL | fio_world::journal::TIER;
            let (b, t) = (w.subscribe_brushes(all), w.subscribe_things(all));
            for x in [600.0, 2500.0, 6000.0, 100.0] {
                let was: Vec<_> = (w.things.flags.iter().copied())
                    .zip(w.things.tier.iter().copied())
                    .collect();
                let hid: Vec<bool> = (0..w.brushes.len()).map(|r| w.brushes.hidden(r)).collect();
                s.tick(&mut w, &mut log, &[[x, 0.0, at[2]]]);
                python.follow(&w, &s);
                python.same(&w, &authored, &format!("{name} at {x}"));
                let told = |d| match d {
                    fio_world::journal::Drained::Rows(rows) => rows
                        .into_iter()
                        .map(|(slot, _)| slot)
                        .collect::<std::collections::HashSet<u32>>(),
                    _ => panic!("{name}: too much for the journal"),
                };
                let (b, t) = (told(w.drain_brushes(b)), told(w.drain_things(t)));
                for (r, was) in hid.into_iter().enumerate() {
                    let h = w.brushes.handle(r);
                    assert!(was == w.brushes.hidden(r) || b.contains(&h.slot));
                }
                for (r, was) in was.into_iter().enumerate() {
                    let h = w.things.handle(r);
                    let live = |f: u16| {
                        use fio_world::store::thing_flags::{DISABLED, HIDDEN};
                        f & (HIDDEN | DISABLED)
                    };
                    let same = live(was.0) == live(w.things.flags[r]) && was.1 == w.things.tier[r];
                    assert!(same || t.contains(&h.slot));
                }
            }
            assert!(log.is_empty(), "{name}");
            w.unpark_all();
            assert!(
                (&w.brushes.flags, &w.things.flags) == (&before.0, &before.1),
                "{name}"
            );
            assert!((&w.brushes.revision, &w.things.revision) == (&written.0, &written.1));
        }
    }
}

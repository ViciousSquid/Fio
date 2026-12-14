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
//!   parked (`hidden`, `disabled`), then the cells round the player are
//!   switched on, and from then on only what a cell crossing brings in or
//!   drops is touched ([`Streaming`]);
//! * `plugins/bigworld/editor_streaming.py::EditorCellStream.local_data` --
//!   Edit: the editor holds only the records resident around the
//!   PlayerStart ([`edit_view`]).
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
//! # Not ported
//!
//! * The overhead-camera fit (`_fitted_view`, `_sync_fit`, the near
//!   rectangle) and the renderer's visual horizon widening residency
//!   (`_sync_visual_horizon`): a session bounds the view distance to the
//!   activation radius (`bound_view_horizon`), so with a first-person camera
//!   the authored radii stand, which is what is used here.
//! * Deferred model collision (`on_play_prepare`, `_queue_builds`,
//!   `_drain_builds`), disk streaming (`streaming.py`), the cell delta
//!   registry / savegames (`persistence.py`, `commit_cell`), `sync_world`
//!   for things spawned during Play, and the debug overlay.
//! * Terrain chunk streaming (`terrain_stream`, `terrain_stream_radius`):
//!   chunks are a renderer's; `terrain_fill` re-bounds the terrain
//!   ([`Streaming::terrain_extent`]), which is what collision sees.
//! * Two things sharing one `id` are one object to Python's index and two
//!   here (objects are identified by store slot).

use std::collections::{HashMap, HashSet};

use fio_geometry::placement;
use fio_geometry::Solver;
use fio_json::{Map, Value};
use fio_world::spatial::{
    cell_distance_sq, cell_of_point, cell_range, cells_within, Cell, CELL_SIZE,
    PARKED_DISABLED_KEY, PARKED_HIDDEN_KEY, SIM_TIER_KEY, TIER_ACTIVE, TIER_DISTANT, TIER_DORMANT,
    TIER_NEAR,
};
use fio_world::{Handle, ObjectRef, World};

use crate::writes::WriteLog;

/// The entity type that switches streaming on, and the name Python saves it
/// under (both normalised: lower case, no underscores).
pub const SWITCH_TYPE: &str = "bigworld";
pub const LEGACY_SWITCH_TYPE: &str = "bigworldsettings";

/// `DEFAULT_PERSISTENT_TYPES`: things that are never parked.
pub const PERSISTENT_TYPES: [&str; 7] = [
    "worldmanager",
    "gamestate",
    "globalscript",
    "questcontroller",
    "logicstate",
    "logickeyvaluestore",
    "logicrelay",
];

/// `tiers.TIER_HYSTERESIS`.
pub const TIER_HYSTERESIS: f64 = 0.125;

/// `BigWorldSession.INFINITE_HALF_EXTENT`.
pub const INFINITE_HALF_EXTENT: f64 = 1.0e7;

const NONE: u32 = u32::MAX;
const NO_TIER: u8 = u8::MAX;

/// `_normalise_type`: lower case, underscores dropped.
fn normalise_type(t: &str) -> String {
    t.replace('_', "").to_lowercase()
}

fn is_switch_type(t: &str) -> bool {
    let t = normalise_type(t);
    t == SWITCH_TYPE || t == LEGACY_SWITCH_TYPE
}

/// A thing's type as the index reads it: `properties["type"]`, else the
/// record's own.
fn type_of<'a>(world: &'a World, row: usize) -> &'a str {
    match world.things.props[row].get("type").and_then(Value::as_str) {
        Some(t) if !t.is_empty() => t,
        _ => &world.things.kind[row],
    }
}

/// The row of the map's streaming switch (`find_settings_thing`): the first
/// `BigWorld` entity, if any.
pub fn switch_row(world: &World) -> Option<usize> {
    (0..world.things.len()).find(|&r| is_switch_type(type_of(world, r)))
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
        Some(v) => matches!(py_str(v).trim().to_lowercase().as_str(), "1" | "true" | "yes" | "on"),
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
    pub disk_streaming: bool,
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
        }
    }
}

impl Config {
    /// `config_from_properties(props)`.
    pub fn from_props(props: &Map) -> Config {
        let d = Config::default();
        let b = |k: &str, default: bool| as_bool(props.get(k), default);
        let f = |k: &str, default: f64| as_float(props.get(k), default);
        let activation_radius = f("activation_radius", d.activation_radius);
        let deactivation = f("deactivation_radius", d.deactivation_radius);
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
        }
    }

    /// The configuration of `world`, when it has a switch entity.
    pub fn of(world: &World) -> Option<Config> {
        switch_row(world).map(|r| Config::from_props(&world.things.props[r]))
    }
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

/// The cell index and the active set (`BigWorldManager`).
#[derive(Clone, Debug)]
pub struct Cells {
    pub cell_size: f64,
    pub activation_radius: f64,
    pub deactivation_radius: f64,
    /// Cell coordinate -> dense cell id.
    ids: HashMap<Cell, u32>,
    coords: Vec<Cell>,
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
    active_things: Vec<u32>,
    active_lights: Vec<u32>,
    filing: Vec<Filing>,
    /// A point thing's cell id (`_thing_cell`).
    thing_cell: Vec<u32>,
    /// A light's cells, anchor cell and radius.
    light_cells: HashMap<u32, (Vec<Cell>, Cell, f64)>,
    brush_handles: Vec<Option<Handle>>,
    thing_handles: Vec<Option<Handle>>,
    /// Persistent things' slots, in index order.
    pub persistent: Vec<u32>,
    last_player_cell: Option<Cell>,
}

/// `brush_cells(brush, cell_size)`: the cell range of a brush's authored
/// footprint.
fn brush_cell_range(rec: &Map, solver: &dyn Solver, cell_size: f64) -> (i64, i64, i64, i64) {
    if rec.contains_key("geometry") || rec.contains_key("_mesh_bounds") {
        let b = placement::authored_bounds(rec, solver);
        return cell_range(b[0], b[2], b[3], b[5], cell_size);
    }
    // A plain box: `brush.get("pos", (0, 0, 0))`, `brush.get("size", (0, 0, 0))`.
    let v = |k: &str| rec.get(k).and_then(Value::as_vec3).unwrap_or([0.0; 3]);
    let (pos, size) = (v("pos"), v("size"));
    let (hx, hz) = (size[0] * 0.5, size[2] * 0.5);
    cell_range(pos[0] - hx, pos[2] - hz, pos[0] + hx, pos[2] + hz, cell_size)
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
            ids: HashMap::new(),
            coords: Vec::new(),
            cell_brushes: Vec::new(),
            cell_things: Vec::new(),
            cell_lights: Vec::new(),
            active: HashSet::new(),
            brush_ref: Vec::new(),
            thing_ref: Vec::new(),
            light_ref: Vec::new(),
            active_things: Vec::new(),
            active_lights: Vec::new(),
            filing: Vec::new(),
            thing_cell: Vec::new(),
            light_cells: HashMap::new(),
            brush_handles: Vec::new(),
            thing_handles: Vec::new(),
            persistent: Vec::new(),
            last_player_cell: None,
        }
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
        let (activation, deactivation) = (self.activation_radius, self.deactivation_radius);
        *self = Cells::new(activation, deactivation);
        let cs = self.cell_size;
        for r in 0..world.brushes.len() {
            let h = world.brushes.handle(r);
            let slot = h.slot as usize;
            grow(&mut self.brush_handles, slot, None);
            grow(&mut self.brush_ref, slot, 0);
            self.brush_handles[slot] = Some(h);
            let (cx0, cz0, cx1, cz1) = brush_cell_range(&world.brushes.records[r], solver, cs);
            for cx in cx0..=cx1 {
                for cz in cz0..=cz1 {
                    let id = self.cell((cx, cz)) as usize;
                    self.cell_brushes[id].push(h.slot);
                }
            }
        }
        for r in 0..world.things.len() {
            let h = world.things.handle(r);
            let slot = h.slot as usize;
            grow(&mut self.thing_handles, slot, None);
            grow(&mut self.thing_ref, slot, 0);
            grow(&mut self.light_ref, slot, 0);
            grow(&mut self.filing, slot, Filing::None);
            grow(&mut self.thing_cell, slot, NONE);
            self.thing_handles[slot] = Some(h);
            let props = &world.things.props[r];
            let kind = normalise_type(type_of(world, r));
            let pos = world.things.pos[r];
            if props.get("bw_persistent").is_some_and(Value::truthy)
                || persistent_types.contains(&kind.as_str())
            {
                self.filing[slot] = Filing::Persistent;
                self.persistent.push(h.slot);
            } else if kind == "light" {
                self.filing[slot] = Filing::Light;
                let radius = props.get("radius").and_then(Value::as_f64).unwrap_or(cs);
                let cells = self.light_coords(pos.x, pos.z, radius);
                for &c in &cells {
                    let id = self.cell(c) as usize;
                    self.cell_lights[id].push(h.slot);
                }
                let anchor = cell_of_point(pos.x, pos.z, cs);
                self.light_cells.insert(h.slot, (cells, anchor, radius));
            } else {
                self.filing[slot] = Filing::Point;
                let id = self.cell(cell_of_point(pos.x, pos.z, cs));
                self.thing_cell[slot] = id;
                self.cell_things[id as usize].push(h.slot);
            }
        }
    }

    /// `_light_coords(pos, radius)`.
    fn light_coords(&self, x: f64, z: f64, radius: f64) -> Vec<Cell> {
        fio_world::spatial::cells_for_aabb(x - radius, z - radius, x + radius, z + radius, self.cell_size)
    }

    pub fn brush_handle(&self, slot: u32) -> Option<Handle> {
        self.brush_handles.get(slot as usize).copied().flatten()
    }

    pub fn thing_handle(&self, slot: u32) -> Option<Handle> {
        self.thing_handles.get(slot as usize).copied().flatten()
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

    fn ref_up(objects: &[u32], refs: &mut [u32], live: Option<&mut Vec<u32>>, newly: &mut Vec<u32>) {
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

    fn ref_down(objects: &[u32], refs: &mut [u32], live: Option<&mut Vec<u32>>, gone: &mut Vec<u32>) {
        let mut live = live;
        for &slot in objects {
            let c = &mut refs[slot as usize];
            if *c <= 1 {
                *c = 0;
                gone.push(slot);
                if let Some(l) = live.as_deref_mut() {
                    if let Some(i) = l.iter().position(|&s| s == slot) {
                        l.swap_remove(i);
                    }
                }
            } else {
                *c -= 1;
            }
        }
    }

    /// `activate_cell`: what rose from no reference to one goes to `delta`.
    fn activate_cell(&mut self, coord: Cell, delta: &mut Delta) {
        let Some(&id) = self.ids.get(&coord) else { return };
        if !self.active.insert(coord) {
            return;
        }
        let id = id as usize;
        Self::ref_up(&self.cell_brushes[id], &mut self.brush_ref, None, &mut delta.brushes_entering);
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
        let Some(&id) = self.ids.get(&coord) else { return };
        if !self.active.remove(&coord) {
            return;
        }
        let id = id as usize;
        Self::ref_down(&self.cell_brushes[id], &mut self.brush_ref, None, &mut delta.brushes_leaving);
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
    pub fn update(&mut self, px: f64, pz: f64, force: bool, delta: &mut Delta) {
        delta.clear();
        let player_cell = cell_of_point(px, pz, self.cell_size);
        if !force && Some(player_cell) == self.last_player_cell {
            return;
        }
        self.last_player_cell = Some(player_cell);
        // `_compute_active_with_hysteresis`.
        let mut new_active = cells_within(&self.ids, px, pz, self.activation_radius, self.cell_size);
        for c in cells_within(&self.ids, px, pz, self.deactivation_radius, self.cell_size) {
            if self.active.contains(&c) {
                new_active.insert(c);
            }
        }
        delta.entering_cells.extend(new_active.difference(&self.active).copied());
        delta.leaving_cells.extend(self.active.difference(&new_active).copied());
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

    pub fn crossed(&self, px: f64, pz: f64) -> bool {
        Some(cell_of_point(px, pz, self.cell_size)) != self.last_player_cell
    }

    /// `refile_moved_things(player_pos)`: resident things that have walked
    /// into a different cell are filed there (and parked or brought in with
    /// it); a resident light that moved is filed in the cells it now
    /// reaches. Costs what is resident.
    pub fn refile_moved_things(&mut self, world: &World, px: f64, pz: f64, delta: &mut Delta) {
        delta.clear();
        let r2 = self.activation_radius * self.activation_radius;
        let cs = self.cell_size;
        // `list(self._active_thing_ids)`: a snapshot, as the walk changes it.
        let resident: Vec<u32> = self.active_things.clone();
        for slot in resident {
            let Some(row) = self.thing_handle(slot).and_then(|h| world.things.row(h)) else {
                continue;
            };
            let pos = world.things.pos[row];
            let new_coord = cell_of_point(pos.x, pos.z, cs);
            let old_id = self.thing_cell[slot as usize];
            let old_coord = (old_id != NONE).then(|| self.coords[old_id as usize]);
            if old_coord == Some(new_coord) {
                continue;
            }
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
            if self.active.contains(&new_coord) {
                let mut newly = Vec::new();
                Self::ref_up(&[slot], &mut self.thing_ref, Some(&mut self.active_things), &mut newly);
            } else if cell_distance_sq(new_coord.0, new_coord.1, px, pz, cs) <= r2 {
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
        let resident: Vec<u32> = self.active_lights.clone();
        for slot in resident {
            let Some(row) = self.thing_handle(slot).and_then(|h| world.things.row(h)) else {
                continue;
            };
            let pos = world.things.pos[row];
            let anchor = cell_of_point(pos.x, pos.z, cs);
            let Some((old, old_anchor, radius)) = self.light_cells.get(&slot).cloned() else {
                continue;
            };
            if anchor == old_anchor {
                continue;
            }
            let new = self.light_coords(pos.x, pos.z, radius);
            self.light_cells.insert(slot, (new.clone(), anchor, radius));
            let gained: Vec<Cell> = new.iter().filter(|c| !old.contains(c)).copied().collect();
            let lost: Vec<Cell> = old.iter().filter(|c| !new.contains(c)).copied().collect();
            if gained.is_empty() && lost.is_empty() {
                continue;
            }
            delta.changed = true;
            for coord in gained {
                let id = self.cell(coord) as usize;
                self.cell_lights[id].push(slot);
                if self.active.contains(&coord) {
                    let mut newly = Vec::new();
                    Self::ref_up(&[slot], &mut self.light_ref, Some(&mut self.active_lights), &mut newly);
                } else if cell_distance_sq(coord.0, coord.1, px, pz, cs) <= r2 {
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
}

/// The simulation tier of each resident cell (`TierClassifier`), stamped on
/// the things filed in it as `_sim_tier`.
#[derive(Clone, Debug)]
pub struct Tiers {
    pub near_radius: f64,
    pub active_radius: f64,
    near2: f64,
    act2: f64,
    near_out2: f64,
    act_out2: f64,
    /// By cell id; `NO_TIER` when the cell is not resident.
    cell_tier: Vec<u8>,
    /// The cell ids that hold a tier (what `_cell_tier` has keys for).
    tiered: Vec<u32>,
    /// What an update restamped: `(thing slot, tier)`.
    stamps: Vec<(u32, u8)>,
}

impl Tiers {
    pub fn new(near_radius: f64, active_radius: f64) -> Tiers {
        let mut t = Tiers {
            near_radius: 0.0,
            active_radius: 0.0,
            near2: 0.0,
            act2: 0.0,
            near_out2: 0.0,
            act_out2: 0.0,
            cell_tier: Vec::new(),
            tiered: Vec::new(),
            stamps: Vec::new(),
        };
        t.set_radii(near_radius, active_radius);
        t
    }

    /// `set_radii(near_radius, active_radius)`.
    pub fn set_radii(&mut self, near_radius: f64, active_radius: f64) {
        let active = if active_radius > 0.0 { active_radius } else { 0.0 };
        self.active_radius = active;
        let near = if near_radius > 0.0 { near_radius } else { 0.0 };
        self.near_radius = if active < near { active } else { near };
        let h = 1.0 + TIER_HYSTERESIS;
        self.near2 = self.near_radius * self.near_radius;
        self.act2 = self.active_radius * self.active_radius;
        self.near_out2 = self.near2 * h * h;
        self.act_out2 = self.act2 * h * h;
        for &id in &self.tiered {
            self.cell_tier[id as usize] = NO_TIER;
        }
        self.tiered.clear();
    }

    /// `tier_for_distance_sq(d2, previous)`.
    pub fn tier_for_distance_sq(&self, d2: f64, previous: Option<u8>) -> u8 {
        let near_limit = if previous.is_some_and(|p| p > TIER_NEAR) { self.near2 } else { self.near_out2 };
        if d2 <= near_limit {
            return TIER_NEAR;
        }
        let act_limit = if previous.is_some_and(|p| p > TIER_ACTIVE) { self.act2 } else { self.act_out2 };
        if d2 <= act_limit {
            TIER_ACTIVE
        } else {
            TIER_DISTANT
        }
    }

    pub fn cell_tier(&self, id: u32) -> Option<u8> {
        self.cell_tier.get(id as usize).copied().filter(|&t| t != NO_TIER)
    }

    /// `update(manager, px, pz)`: re-tier the resident cells; the things of
    /// a cell whose tier changed are queued in `stamps`.
    fn update(&mut self, cells: &Cells, px: f64, pz: f64) {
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
            let d2 = cell_distance_sq(coord.0, coord.1, px, pz, cells.cell_size);
            let tier = self.tier_for_distance_sq(d2, prev);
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
    cells.update(position[0], position[2], true, &mut delta);
    let brushes = (0..world.brushes.len())
        .filter(|&r| cells.is_brush_active(world.brushes.handle(r).slot))
        .collect();
    let things = (0..world.things.len())
        .filter(|&r| {
            cells.is_thing_active(world.things.handle(r).slot)
                || world.things.props[r].get("_cutscene_temporary").is_some_and(Value::truthy)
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
#[derive(Clone, Debug)]
pub struct Streaming {
    pub config: Config,
    pub cells: Cells,
    pub tiers: Tiers,
    delta: Delta,
    moved: Delta,
}

fn truthy(m: &Map, k: &str) -> Value {
    m.get(k).cloned().unwrap_or(Value::Bool(false))
}

impl Streaming {
    /// `BigWorldPlugin.on_play_start` + `BigWorldSession.start()`: `None`
    /// when the map has no switch entity or it is not `enabled`. Indexes
    /// the world, parks everything, then switches on the cells round the
    /// player. The one pass over the whole world.
    pub fn start(
        world: &mut World,
        log: &mut WriteLog,
        solver: &dyn Solver,
        player: [f64; 3],
    ) -> Option<Streaming> {
        let config = Config::of(world)?;
        if !config.enabled {
            return None;
        }
        let authored = if config.activation_radius > 0.0 { config.activation_radius } else { 0.0 };
        let mut cells = Cells::new(authored, config.deactivation_radius);
        cells.index_world(world, solver, &PERSISTENT_TYPES);
        let tiers = Tiers::new(config.sim_near_radius, cells.activation_radius);
        let mut s = Streaming { config, cells, tiers, delta: Delta::default(), moved: Delta::default() };
        for r in 0..world.brushes.len() {
            let h = world.brushes.handle(r);
            s.set_brush_active(world, log, h, false);
        }
        for r in 0..world.things.len() {
            let h = world.things.handle(r);
            match s.cells.filing[h.slot as usize] {
                Filing::Persistent => {
                    // `bw_active = True`, then `tiers.pin`.
                    Self::write_thing(world, log, h, |p| {
                        p.insert("bw_active", Value::Bool(true));
                    });
                }
                Filing::Light => s.set_light_active(world, log, h, false),
                _ => s.set_thing_active(world, log, h, false),
            }
        }
        for i in 0..s.cells.persistent.len() {
            if let Some(h) = s.cells.thing_handle(s.cells.persistent[i]) {
                Self::write_thing(world, log, h, |p| {
                    p.insert(SIM_TIER_KEY, Value::Int(i64::from(TIER_NEAR)));
                });
            }
        }
        let mut delta = std::mem::take(&mut s.delta);
        s.cells.update(player[0], player[2], true, &mut delta);
        // `_apply_active_snapshot()`.
        for i in 0..delta.brushes_entering.len() {
            if let Some(h) = s.cells.brush_handle(delta.brushes_entering[i]) {
                s.set_brush_active(world, log, h, true);
            }
        }
        for i in 0..delta.things_entering.len() {
            if let Some(h) = s.cells.thing_handle(delta.things_entering[i]) {
                s.set_thing_active(world, log, h, true);
            }
        }
        for i in 0..delta.lights_entering.len() {
            if let Some(h) = s.cells.thing_handle(delta.lights_entering[i]) {
                s.set_light_active(world, log, h, true);
            }
        }
        s.delta = delta;
        s.retier(world, log, player[0], player[2]);
        Some(s)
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
        Some([lo.0 as f64 * cs, lo.1 as f64 * cs, (hi.0 + 1) as f64 * cs, (hi.1 + 1) as f64 * cs])
    }

    fn write_brush(world: &mut World, log: &mut WriteLog, h: Handle, f: impl FnOnce(&mut Map)) {
        let o = ObjectRef::Brush(h);
        log.begin(world, o, false);
        if let Some(rec) = world.brush_record_mut(h) {
            f(rec);
        }
        log.flush_one(world, o);
    }

    fn write_thing(world: &mut World, log: &mut WriteLog, h: Handle, f: impl FnOnce(&mut Map)) {
        let o = ObjectRef::Thing(h);
        log.begin(world, o, false);
        if let Some(props) = world.thing_props_mut(h) {
            f(props);
        }
        log.flush_one(world, o);
    }

    /// `_set_brush_active(brush, active)`.
    fn set_brush_active(&mut self, world: &mut World, log: &mut WriteLog, h: Handle, active: bool) {
        Self::write_brush(world, log, h, |b| {
            if active {
                if let Some(was) = b.remove(PARKED_HIDDEN_KEY) {
                    b.insert("hidden", was);
                }
                b.insert("bw_active", Value::Bool(true));
            } else {
                if !b.contains_key(PARKED_HIDDEN_KEY) {
                    let was = truthy(b, "hidden");
                    b.insert(PARKED_HIDDEN_KEY, was);
                }
                b.insert("hidden", Value::Bool(true));
                b.insert("bw_active", Value::Bool(false));
            }
        });
    }

    /// `_restore_thing(thing)`.
    fn restore_thing(p: &mut Map) {
        if let Some(was) = p.remove(PARKED_HIDDEN_KEY) {
            p.insert("hidden", was);
        }
        if let Some(was) = p.remove(PARKED_DISABLED_KEY) {
            p.insert("disabled", was);
        }
        p.insert("bw_active", Value::Bool(true));
    }

    /// `_set_thing_active(thing, active)`: park or unpark one entity, its
    /// DORMANT stamp included.
    fn set_thing_active(&mut self, world: &mut World, log: &mut WriteLog, h: Handle, active: bool) {
        Self::write_thing(world, log, h, |p| {
            if active {
                Self::restore_thing(p);
                p.remove(SIM_TIER_KEY);
            } else {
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
        });
    }

    /// `_set_light_active(light, active)`.
    fn set_light_active(&mut self, world: &mut World, log: &mut WriteLog, h: Handle, active: bool) {
        Self::write_thing(world, log, h, |p| {
            if active {
                Self::restore_thing(p);
            } else {
                if !p.contains_key(PARKED_HIDDEN_KEY) {
                    let was = truthy(p, "hidden");
                    p.insert(PARKED_HIDDEN_KEY, was);
                }
                p.insert("hidden", Value::Bool(true));
                p.insert("bw_active", Value::Bool(false));
            }
        });
    }

    /// `_apply_delta(delta)`: switch the world on and off for one delta.
    fn apply(&mut self, world: &mut World, log: &mut WriteLog, delta: &Delta) {
        for &slot in &delta.brushes_leaving {
            if let Some(h) = self.cells.brush_handle(slot) {
                self.set_brush_active(world, log, h, false);
            }
        }
        for &slot in &delta.brushes_entering {
            if let Some(h) = self.cells.brush_handle(slot) {
                self.set_brush_active(world, log, h, true);
            }
        }
        for &slot in &delta.things_leaving {
            if let Some(h) = self.cells.thing_handle(slot) {
                self.set_thing_active(world, log, h, false);
            }
        }
        for &slot in &delta.things_entering {
            if let Some(h) = self.cells.thing_handle(slot) {
                self.set_thing_active(world, log, h, true);
            }
        }
        for &slot in &delta.lights_leaving {
            if let Some(h) = self.cells.thing_handle(slot) {
                self.set_light_active(world, log, h, false);
            }
        }
        for &slot in &delta.lights_entering {
            if let Some(h) = self.cells.thing_handle(slot) {
                self.set_light_active(world, log, h, true);
            }
        }
    }

    /// `tiers.update(manager, px, pz)`, the stamps written.
    fn retier(&mut self, world: &mut World, log: &mut WriteLog, px: f64, pz: f64) {
        self.tiers.update(&self.cells, px, pz);
        for i in 0..self.tiers.stamps.len() {
            let (slot, tier) = self.tiers.stamps[i];
            self.stamp(world, log, slot, tier);
        }
    }

    /// `_stamp(obj, tier)`.
    fn stamp(&mut self, world: &mut World, log: &mut WriteLog, slot: u32, tier: u8) {
        let Some(h) = self.cells.thing_handle(slot) else { return };
        let tier = Value::Int(i64::from(tier));
        let same = world
            .things
            .row(h)
            .is_some_and(|r| world.things.props[r].get(SIM_TIER_KEY) == Some(&tier));
        if !same {
            Self::write_thing(world, log, h, |p| {
                p.insert(SIM_TIER_KEY, tier);
            });
        }
    }

    /// `tick()`: one compare until the player crosses a cell edge; then the
    /// resident things that walked into another cell are re-filed, the
    /// active set is recomputed and only what entered or left is touched.
    /// Returns whether anything was switched.
    pub fn tick(&mut self, world: &mut World, log: &mut WriteLog, player: [f64; 3]) -> bool {
        let (px, pz) = (player[0], player[2]);
        if !self.cells.crossed(px, pz) {
            return false;
        }
        let mut moved = std::mem::take(&mut self.moved);
        self.cells.refile_moved_things(world, px, pz, &mut moved);
        if moved.changed {
            self.apply(world, log, &moved);
        }
        let mut delta = std::mem::take(&mut self.delta);
        self.cells.update(px, pz, false, &mut delta);
        if delta.changed {
            self.apply(world, log, &delta);
        }
        self.retier(world, log, px, pz);
        // `_place_refiled(moved)`: a thing re-filed into a resident cell
        // takes that cell's tier.
        for i in 0..moved.things_refiled.len() {
            let slot = moved.things_refiled[i];
            if !self.cells.is_thing_active(slot) {
                continue;
            }
            let id = self.cells.thing_cell[slot as usize];
            if let Some(tier) = (id != NONE).then(|| self.tiers.cell_tier(id)).flatten() {
                self.stamp(world, log, slot, tier);
            }
        }
        let changed = delta.changed || moved.changed;
        self.delta = delta;
        self.moved = moved;
        changed
    }
}

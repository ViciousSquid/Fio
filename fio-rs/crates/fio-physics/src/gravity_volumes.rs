//! Gravity volumes while the game runs (`engine/gravity_volumes.py`).
//!
//! A gravity volume is a brush flagged `is_gravity_volume`: inside it
//! gravity pulls along one of the six world axes at `gravity_strength`
//! times the world's (0 is zero-g). [`GravityVolumes`] holds what each
//! volume is doing now -- enabled, direction, strength and the blend
//! between two settings -- by brush; *where* the volumes are is the spatial
//! grid's to say, as in Python: [`GravityVolumes::sync`] re-reads the
//! volumes the grid filed ([`SpatialGrid::gravity_volumes`]) whenever its
//! `gravity_epoch` moves, and every lookup asks the grid for the point's
//! bucket ([`SpatialGrid::gravity_bucket_at`]). Nothing here copies a brush
//! list or a cell index; a volume's record is read through its handle.
//!
//! Cost: a map with no gravity volume pays one integer compare a tick
//! ([`GravityVolumes::update`]) and every consumer tests
//! [`GravityVolumes::active`] first.
//!
//! The runtime never writes the world: an I/O input
//! ([`GravityVolumes::handle_input`]) answers what to fire and the host
//! writes [`GravityVolumes::write_back`]'s values through its write log
//! (so Stop restores the authored map), and the player's enter/leave
//! outputs come back from [`GravityVolumes::player_gravity`].
//!
//! # For other movers
//!
//! * a point: [`GravityVolumes::gravity_at`] (`who` is one of the
//!   `AFFECTS_*` bits: the kind of mover asking);
//! * a point and the box its answer holds in: [`GravityVolumes::lookup_box`];
//! * many points (a table of bodies, `Soma._ask_gravity`):
//!   [`GravityVolumes::gravity_boxes`] into a caller-owned [`GravityBoxes`]
//!   (no allocation once it has grown); a row asks again only once it
//!   leaves its box or [`GravityVolumes::version`] moves;
//! * which volumes changed this tick (bodies resting in them wake,
//!   `Soma._wake_in_volumes`): [`GravityVolumes::changed`] with each
//!   volume's bounds from [`GravityVolumes::volume`].
//!
//! Not ported: `start_session` / `end_session` (the session's write log
//! restores the authored settings at Stop, and a world cannot enter Play
//! twice), `reload` (savegames), and the NumPy crossover of
//! `gravity_boxes` (`VECTORISE_FROM`): both Python paths give the same
//! answers, and the one here is the per-point one.

use fio_geometry::brush::Solver;
use fio_geometry::gravity::{self, MAX_BLEND_TIME, MAX_STRENGTH};
use fio_geometry::placement;
use fio_json::{Map, Value};
use fio_world::fasthash::FastMap as HashMap;
use fio_world::spatial::cell_of_point;
use fio_world::{Handle, World};

use crate::grid::{aabb_of, SpatialGrid};

/// What a volume pulls (its `gravity_affects_*` flags), as bits.
pub const AFFECTS_PLAYER: u8 = 1;
pub const AFFECTS_MONSTERS: u8 = 2;
pub const AFFECTS_PHYSICS: u8 = 4;
pub const AFFECTS_ALL: u8 = AFFECTS_PLAYER | AFFECTS_MONSTERS | AFFECTS_PHYSICS;
const AFFECTS_KEYS: [(&str, u8); 3] = [
    ("gravity_affects_player", AFFECTS_PLAYER),
    ("gravity_affects_monsters", AFFECTS_MONSTERS),
    ("gravity_affects_physics", AFFECTS_PHYSICS),
];

/// World gravity's direction (`DEFAULT_DOWN`).
pub const DEFAULT_DOWN: [f64; 3] = [0.0, -1.0, 0.0];
/// How long gravity outlasts leaving a volume unless another takes over.
pub const GRACE_TIME: f64 = 0.2;
/// Below this share of world gravity a volume counts as zero-g.
pub const ZERO_G: f64 = 1e-3;
/// How many ulps a lookup box stops short of the nearest volume outside.
const GAP_ULPS: f64 = 2.0;

/// `math.nextafter(x, -inf)`.
#[inline]
fn next_down(x: f64) -> f64 {
    x.next_down()
}

/// `math.ulp(x)`.
#[inline]
fn ulp(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    let x = x.abs();
    if x.is_infinite() {
        return x;
    }
    let up = x.next_up();
    if up.is_infinite() {
        return x - x.next_down();
    }
    up - x
}

/// A blend's phase (`Volume._phase`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Fading to nothing before the new direction.
    Out,
    /// Fading back in along the new direction.
    In,
    /// A new strength ramping in.
    Ramp,
}

/// One gravity volume while the game runs (`Volume`).
#[derive(Clone, Debug)]
pub struct Volume {
    pub brush: Handle,
    pub name: String,
    /// `brush_aabb_bounds`: the `f32` box, as Python floats.
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    pub size: f64,
    pub enabled: bool,
    /// The way it pulls now.
    pub down: [f64; 3],
    /// The authored (or set) strength.
    pub strength: f64,
    /// The share of world gravity pulling now (strength, blended).
    pub scale: f64,
    pub blend_time: f64,
    pub reorient: bool,
    /// `AFFECTS_*` bits.
    pub affects: u8,
    target_down: [f64; 3],
    from: f64,
    to: f64,
    t: f64,
    span: f64,
    phase: Option<Phase>,
}

/// `brush_aabb_bounds(brush)` of a gravity volume (never a mover).
pub fn volume_bounds(rec: &Map, solver: &dyn Solver) -> [f64; 6] {
    aabb_of(&placement::world_box(rec, solver, None))
}

impl Volume {
    /// `Volume(brush)`: its settings as the record says, settled.
    pub fn new(brush: Handle, rec: &Map, bounds: [f64; 6]) -> Volume {
        let strength = gravity::finite(rec.get("gravity_strength"), 1.0, 0.0, MAX_STRENGTH);
        let down = gravity::parse_direction(Some(rec.get("gravity_direction").unwrap_or(&Value::Str("down".into()))))
            .unwrap_or(DEFAULT_DOWN);
        let mut affects = 0;
        for (key, bit) in AFFECTS_KEYS {
            if gravity::flag(Some(rec.get(key).unwrap_or(&Value::Bool(true))), true) {
                affects |= bit;
            }
        }
        let mut v = Volume {
            brush,
            name: rec.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            lo: [0.0; 3],
            hi: [0.0; 3],
            size: 0.0,
            enabled: gravity::flag(Some(rec.get("gravity_enabled").unwrap_or(&Value::Bool(true))), true),
            down,
            strength,
            scale: strength,
            blend_time: gravity::finite(rec.get("gravity_blend_time"), 0.5, 0.0, MAX_BLEND_TIME),
            reorient: gravity::flag(Some(rec.get("gravity_reorient").unwrap_or(&Value::Bool(true))), true),
            affects,
            target_down: down,
            from: strength,
            to: strength,
            t: 0.0,
            span: 0.0,
            phase: None,
        };
        v.measure(bounds);
        v
    }

    /// `measure()`: the bounds as the brush stands now.
    pub fn measure(&mut self, b: [f64; 6]) {
        self.lo = [b[0], b[1], b[2]];
        self.hi = [b[3], b[4], b[5]];
        self.size = (self.hi[0] - self.lo[0]) * (self.hi[1] - self.lo[1]) * (self.hi[2] - self.lo[2]);
    }

    #[inline]
    pub fn contains(&self, x: f64, y: f64, z: f64) -> bool {
        let (lo, hi) = (&self.lo, &self.hi);
        lo[0] <= x && x <= hi[0] && lo[1] <= y && y <= hi[1] && lo[2] <= z && z <= hi[2]
    }

    pub fn blending(&self) -> bool {
        self.phase.is_some()
    }

    pub fn phase(&self) -> Option<Phase> {
        self.phase
    }

    /// The direction it is on its way to (`_target_down`).
    pub fn target_down(&self) -> [f64; 3] {
        self.target_down
    }

    /// `set_direction(down)`: out to nothing and back in over the blend.
    pub fn set_direction(&mut self, down: [f64; 3]) -> bool {
        if down == self.target_down
            && (matches!(self.phase, Some(Phase::Out | Phase::In)) || down == self.down)
        {
            return false;
        }
        self.target_down = down;
        if self.blend_time <= 0.0 {
            self.down = down;
            self.scale = self.strength;
            self.phase = None;
            return true;
        }
        if down == self.down && self.phase == Some(Phase::Out) {
            self.phase = Some(Phase::In);
            self.from = self.scale;
            self.to = self.strength;
            self.t = 0.0;
            self.span = self.blend_time * 0.5;
            return true;
        }
        self.phase = Some(Phase::Out);
        self.from = self.scale;
        self.to = 0.0;
        self.t = 0.0;
        self.span = self.blend_time * 0.5;
        true
    }

    /// `set_strength(strength)` (`strength` as the I/O parameter gives it).
    pub fn set_strength(&mut self, strength: &Value) -> bool {
        let strength = gravity::finite(Some(strength), self.strength, 0.0, MAX_STRENGTH);
        if strength == self.strength && self.phase.is_none() && self.scale == strength {
            return false;
        }
        self.strength = strength;
        if self.phase == Some(Phase::Out) {
            return true;
        }
        if self.blend_time <= 0.0 {
            self.scale = strength;
            self.phase = None;
            return true;
        }
        self.phase = Some(Phase::Ramp);
        self.from = self.scale;
        self.to = strength;
        self.t = 0.0;
        self.span = self.blend_time;
        true
    }

    /// `advance(delta)`: the blend moved on; true if gravity changed.
    pub fn advance(&mut self, delta: f64) -> bool {
        let Some(phase) = self.phase else { return false };
        self.t += delta;
        let f = if self.span <= 0.0 { 1.0 } else { 1.0f64.min(self.t / self.span) };
        self.scale = self.from + (self.to - self.from) * f;
        if f < 1.0 {
            return true;
        }
        if phase == Phase::Out {
            self.down = self.target_down;
            self.phase = Some(Phase::In);
            self.from = 0.0;
            self.to = self.strength;
            self.t = 0.0;
            self.span = self.blend_time * 0.5;
            if self.span <= 0.0 {
                self.scale = self.strength;
                self.phase = None;
            }
            return true;
        }
        self.scale = self.to;
        self.phase = None;
        true
    }

    /// `write_back()`: the four keys the live state keeps on the brush.
    pub fn write_back(&self) -> [(&'static str, Value); 4] {
        [
            ("gravity_enabled", Value::Bool(self.enabled)),
            ("gravity_direction", Value::Str(gravity::direction_name(self.target_down).into())),
            ("gravity_strength", Value::Float(self.strength)),
            ("gravity_blend_time", Value::Float(self.blend_time)),
        ]
    }
}

/// What gravity does at a point (`GravityState`): its direction, its share
/// of world gravity (0 is zero-g) and the volume it comes from.
#[derive(Clone, Copy, Debug)]
pub struct GravityState {
    pub down: [f64; 3],
    pub scale: f64,
    pub volume: Option<Handle>,
    /// The volume's `gravity_reorient` (true outside every volume).
    pub reorient: bool,
}

impl PartialEq for GravityState {
    fn eq(&self, o: &Self) -> bool {
        self.down == o.down && self.scale == o.scale && self.volume == o.volume
    }
}

impl GravityState {
    /// Gravity outside every volume (`WORLD`).
    pub const WORLD: GravityState = GravityState { down: DEFAULT_DOWN, scale: 1.0, volume: None, reorient: true };

    fn of(v: &Volume) -> GravityState {
        GravityState { down: v.down, scale: v.scale, volume: Some(v.brush), reorient: v.reorient }
    }

    #[inline]
    pub fn zero_g(&self) -> bool {
        self.scale < ZERO_G
    }
}

/// Where one mover gets gravity from, with the grace a volume outlasts it
/// by (`_Tracked`).
#[derive(Clone, Debug, Default)]
pub struct Tracked {
    /// The mover tracked (0: whichever asks).
    owner: u64,
    volume: Option<Handle>,
    grace: f64,
    lo: [f64; 3],
    hi: [f64; 3],
    version: Option<u64>,
    state: Option<GravityState>,
}

impl Tracked {
    pub fn new(owner: u64) -> Tracked {
        Tracked { owner, ..Default::default() }
    }
}

/// What an I/O input did ([`GravityVolumes::handle_input`]).
#[derive(Clone, Debug, PartialEq)]
pub enum InputOutcome {
    /// No live volume for the brush: `_edit_brush` writes this key (or
    /// `None`: an input it does not know).
    EditBrush(Option<(&'static str, Value)>),
    /// A volume's input that does nothing (an unreadable direction).
    Ignored,
    /// Taken: fire `fire` (output and value) on the brush, then write
    /// [`GravityVolumes::write_back`] onto it.
    Taken { fire: Option<(&'static str, Option<&'static str>)> },
    /// Not a gravity input.
    Unknown,
}

/// Every point's answer from [`GravityVolumes::gravity_boxes`], as columns
/// (kept by the caller and reused).
#[derive(Clone, Debug, Default)]
pub struct GravityBoxes {
    pub inside: Vec<bool>,
    pub down: Vec<[f64; 3]>,
    pub scale: Vec<f64>,
    pub lo: Vec<[f64; 3]>,
    pub hi: Vec<[f64; 3]>,
}

impl GravityBoxes {
    fn reset(&mut self, n: usize) {
        self.inside.clear();
        self.inside.resize(n, false);
        self.down.clear();
        self.down.resize(n, DEFAULT_DOWN);
        self.scale.clear();
        self.scale.resize(n, 1.0);
        self.lo.clear();
        self.lo.resize(n, [0.0; 3]);
        self.hi.clear();
        self.hi.resize(n, [0.0; 3]);
    }
}

/// Every gravity volume of the play session: their live state only
/// (`GravityVolumes`).
#[derive(Clone, Debug, Default)]
pub struct GravityVolumes {
    pub volumes: Vec<Volume>,
    by_brush: HashMap<Handle, u32>,
    /// Any volume at all.
    pub active: bool,
    /// The union of every volume's `affects`.
    pub affects: u8,
    /// Bumped whenever any volume's gravity changes.
    pub version: u64,
    /// The grid epoch the volumes were read at.
    epoch: Option<u64>,
    player: Tracked,
    player2: Tracked,
    /// Volumes whose gravity changed this tick.
    pub changed: Vec<Handle>,
    touched: Vec<Handle>,
    /// Bumped each time the volumes are read anew ([`sync`](Self::sync),
    /// [`clear`](Self::clear)): Python's new `volumes` list, whose `id` is
    /// the token `Soma._gravity_live` asks every body anew on.
    pub reads: u64,
}

impl GravityVolumes {
    pub fn new() -> Self {
        Self::default()
    }

    /// `sync(grid)`: re-read the volumes the grid filed, if it has
    /// populated since; a volume already known keeps its live state (its
    /// bounds are measured again).
    pub fn sync(&mut self, grid: &SpatialGrid, world: &World, solver: &dyn Solver) {
        if self.epoch == Some(grid.gravity_epoch) {
            return;
        }
        self.epoch = Some(grid.gravity_epoch);
        let mut old: HashMap<Handle, Volume> = HashMap::default();
        for v in self.volumes.drain(..) {
            old.insert(v.brush, v);
        }
        for &h in grid.gravity_volumes() {
            let Some(rec) = world.brushes.record(h) else { continue };
            let bounds = volume_bounds(rec, solver);
            let v = match old.remove(&h) {
                Some(mut v) => {
                    v.measure(bounds);
                    v
                }
                None => Volume::new(h, rec, bounds),
            };
            self.volumes.push(v);
        }
        self.reindex();
        self.version += 1;
        self.reads += 1;
    }

    fn reindex(&mut self) {
        self.by_brush.clear();
        for (i, v) in self.volumes.iter().enumerate() {
            self.by_brush.insert(v.brush, i as u32);
        }
        self.active = !self.volumes.is_empty();
        self.affects = self.volumes.iter().fold(0, |a, v| a | v.affects);
    }

    /// `reload()`: a saved game was put back. Each volume as its brush now
    /// says (the live state is written onto the brush, so it is in the
    /// save), blends finished, and the players' tracking started again.
    pub fn reload(&mut self, world: &World, solver: &dyn Solver) {
        let old = std::mem::take(&mut self.volumes);
        for v in old {
            if let Some(rec) = world.brushes.record(v.brush) {
                self.volumes.push(Volume::new(v.brush, rec, volume_bounds(rec, solver)));
            }
        }
        self.reindex();
        self.player = Tracked::default();
        self.player2 = Tracked::default();
        self.changed = self.volumes.iter().map(|v| v.brush).collect();
        self.version += 1;
        self.reads += 1;
    }

    /// `clear()`.
    pub fn clear(&mut self) {
        *self = GravityVolumes { version: self.version, reads: self.reads + 1, ..Default::default() };
    }

    /// `volume_of(brush)`.
    pub fn volume_of(&self, brush: Handle) -> Option<&Volume> {
        self.by_brush.get(&brush).map(|&i| &self.volumes[i as usize])
    }

    fn index_of(&self, brush: Handle) -> Option<usize> {
        self.by_brush.get(&brush).map(|&i| i as usize)
    }

    /// The live volume of `brush` (`volume_of`), mutable.
    pub fn volume_mut(&mut self, brush: Handle) -> Option<&mut Volume> {
        let i = self.index_of(brush)?;
        Some(&mut self.volumes[i])
    }

    /// `update(delta)`: re-read the grid's volumes if it repopulated, then
    /// move the blends on (once a logic tick, after the I/O that changes
    /// them, before anything takes gravity). With no volume this is one
    /// integer compare.
    pub fn update(&mut self, delta: f64, grid: &SpatialGrid, world: &World, solver: &dyn Solver) {
        if self.epoch != Some(grid.gravity_epoch) {
            self.sync(grid, world, solver);
        }
        if !self.active {
            self.changed.clear();
            self.touched.clear();
            return;
        }
        self.changed.clear();
        for v in &mut self.volumes {
            if v.advance(delta) {
                self.changed.push(v.brush);
            }
        }
        for i in 0..self.touched.len() {
            let h = self.touched[i];
            if !self.changed.contains(&h) {
                self.changed.push(h);
            }
        }
        self.touched.clear();
        if !self.changed.is_empty() {
            self.version += 1;
        }
    }

    // -- lookups -----------------------------------------------------------

    /// `volume_at(x, y, z, who)`: the smallest enabled volume holding the
    /// point that pulls `who`.
    pub fn volume_at(&self, grid: &SpatialGrid, x: f64, y: f64, z: f64, who: u8) -> Option<&Volume> {
        let handles = grid.gravity_volumes();
        let mut best: Option<&Volume> = None;
        for &i in grid.gravity_bucket_at(x, z) {
            let Some(v) = self.volume_of(handles[i as usize]) else { continue };
            if !v.enabled || v.affects & who == 0 || !v.contains(x, y, z) {
                continue;
            }
            if best.map_or(true, |b| v.size < b.size) {
                best = Some(v);
            }
        }
        best
    }

    /// `gravity_at(x, y, z, who)`.
    pub fn gravity_at(&self, grid: &SpatialGrid, x: f64, y: f64, z: f64, who: u8) -> GravityState {
        if !self.active || self.affects & who == 0 {
            return GravityState::WORLD;
        }
        self.volume_at(grid, x, y, z, who).map_or(GravityState::WORLD, GravityState::of)
    }

    /// `lookup_box(x, y, z, who)`: the smallest enabled volume holding the
    /// point (its index in [`volumes`](Self::volumes)), and the box the
    /// answer holds in -- the point's grid cell, cut to that volume and to
    /// the point's distance from every other enabled volume in the cell.
    pub fn lookup_box(&self, grid: &SpatialGrid, x: f64, y: f64, z: f64, who: u8) -> (Option<usize>, [f64; 3], [f64; 3]) {
        let size = grid.cell_size;
        let (kx, kz) = cell_of_point(x, z, size);
        let mut lo = [kx as f64 * size, f64::NEG_INFINITY, kz as f64 * size];
        let mut hi = [next_down((kx + 1) as f64 * size), f64::INFINITY, next_down((kz + 1) as f64 * size)];
        let mut best: Option<usize> = None;
        let mut gap = f64::INFINITY;
        let handles = grid.gravity_volumes();
        for &i in grid.gravity_bucket_at(x, z) {
            let Some(k) = self.index_of(handles[i as usize]) else { continue };
            let v = &self.volumes[k];
            if !v.enabled || v.affects & who == 0 {
                continue;
            }
            let (vl, vh) = (&v.lo, &v.hi);
            if vl[0] <= x && x <= vh[0] && vl[1] <= y && y <= vh[1] && vl[2] <= z && z <= vh[2] {
                if best.map_or(true, |b| v.size < self.volumes[b].size) {
                    best = Some(k);
                }
            } else {
                let g = py_max6([vl[0] - x, x - vh[0], vl[1] - y, y - vh[1], vl[2] - z, z - vh[2]]);
                if g < gap {
                    gap = g;
                }
            }
        }
        let p = [x, y, z];
        for a in 0..3 {
            if gap < f64::INFINITY {
                let g = gap - GAP_ULPS * ulp(p[a].abs() + gap);
                lo[a] = py_max(lo[a], p[a] - g);
                hi[a] = py_min(hi[a], p[a] + g);
            }
            if let Some(b) = best {
                let v = &self.volumes[b];
                lo[a] = py_max(lo[a], v.lo[a]);
                hi[a] = py_min(hi[a], v.hi[a]);
            }
        }
        (best, lo, hi)
    }

    /// `gravity_boxes(positions, who)`: for each point, whether a volume
    /// holds it, the pull's direction and share of world gravity (the
    /// world's where none does) and the box the answer holds in, written
    /// into `out` (its columns are reused: no allocation once grown).
    pub fn gravity_boxes(&self, grid: &SpatialGrid, positions: &[[f64; 3]], who: u8, out: &mut GravityBoxes) {
        let n = positions.len();
        out.reset(n);
        if n == 0 {
            return;
        }
        if !self.active || self.affects & who == 0 {
            // Nothing to hold: the world's, and an empty box (asked again).
            out.lo.fill([f64::INFINITY; 3]);
            out.hi.fill([f64::NEG_INFINITY; 3]);
            return;
        }
        for (i, p) in positions.iter().enumerate() {
            let (v, l, h) = self.lookup_box(grid, p[0], p[1], p[2], who);
            out.lo[i] = l;
            out.hi[i] = h;
            if let Some(k) = v {
                let v = &self.volumes[k];
                out.inside[i] = true;
                out.down[i] = v.down;
                out.scale[i] = v.scale;
            }
        }
    }

    /// `tracked_gravity(tracked, x, y, z, delta, who)`: gravity for a mover
    /// tracked across ticks; a volume left behind keeps pulling for
    /// [`GRACE_TIME`] unless another holds the point. Returns `(state,
    /// entered, left)`.
    pub fn tracked_gravity(
        &self,
        grid: &SpatialGrid,
        tracked: &mut Tracked,
        x: f64,
        y: f64,
        z: f64,
        delta: f64,
        who: u8,
    ) -> (GravityState, Option<Handle>, Option<Handle>) {
        let v: Option<Handle>;
        if !self.active {
            v = None;
        } else if let (Some(state), true) = (tracked.state, tracked.version == Some(self.version)) {
            if tracked.lo[0] <= x
                && x <= tracked.hi[0]
                && tracked.lo[1] <= y
                && y <= tracked.hi[1]
                && tracked.lo[2] <= z
                && z <= tracked.hi[2]
            {
                return (state, None, None);
            }
            let (k, lo, hi) = self.lookup_box(grid, x, y, z, who);
            v = k.map(|k| self.volumes[k].brush);
            tracked.lo = lo;
            tracked.hi = hi;
            tracked.version = Some(self.version);
        } else {
            let (k, lo, hi) = self.lookup_box(grid, x, y, z, who);
            v = k.map(|k| self.volumes[k].brush);
            tracked.lo = lo;
            tracked.hi = hi;
            tracked.version = Some(self.version);
        }
        let before = tracked.volume;
        let (mut entered, mut left) = (None, None);
        if let Some(v) = v {
            tracked.grace = GRACE_TIME;
            if Some(v) != before {
                entered = Some(v);
                left = before;
            }
            tracked.volume = Some(v);
        } else if let Some(b) = before {
            if let Some(bv) = self.volume_of(b).filter(|bv| bv.enabled) {
                tracked.grace -= delta;
                if tracked.grace > 0.0 {
                    // Counting down: asked again each tick until it is over.
                    tracked.state = None;
                    return (GravityState::of(bv), None, None);
                }
            }
            left = Some(b);
            tracked.volume = None;
        }
        let state = match tracked.volume.and_then(|h| self.volume_of(h)) {
            Some(tv) => GravityState::of(tv),
            None => GravityState::WORLD,
        };
        tracked.state = Some(state);
        (state, entered, left)
    }

    /// `player_gravity(pos, delta)`: the primary player's gravity this
    /// tick, with the volume it went out of and the one it came into (the
    /// caller fires OnPlayerLeave, then OnPlayerEnter).
    pub fn player_gravity(&mut self, grid: &SpatialGrid, pos: [f64; 3], delta: f64) -> (GravityState, Option<Handle>, Option<Handle>) {
        if !self.active {
            return (GravityState::WORLD, None, None);
        }
        let mut tracked = std::mem::take(&mut self.player);
        let (state, entered, left) = self.tracked_gravity(grid, &mut tracked, pos[0], pos[1], pos[2], delta, AFFECTS_PLAYER);
        self.player = tracked;
        (state, left, entered)
    }

    /// `player2_gravity(pos, delta, player)`: split-screen Player 2's,
    /// tracked on its own; `owner` names the Player 2 asking (a new one is
    /// tracked afresh).
    pub fn player2_gravity(&mut self, grid: &SpatialGrid, pos: [f64; 3], delta: f64, owner: u64) -> GravityState {
        if !self.active {
            return GravityState::WORLD;
        }
        if self.player2.owner != owner {
            self.player2 = Tracked::new(owner);
        }
        let mut tracked = std::mem::take(&mut self.player2);
        let (state, _, _) = self.tracked_gravity(grid, &mut tracked, pos[0], pos[1], pos[2], delta, AFFECTS_PLAYER);
        self.player2 = tracked;
        state
    }

    /// Player 1's tracking and Player 2's change places (Player 2 does
    /// what is written for "the player").
    pub fn swap_players(&mut self) {
        std::mem::swap(&mut self.player, &mut self.player2);
    }

    /// `take_player(volume)`: the player was put into `volume` (a portal
    /// transit): its gravity from now on, no grace from where it came from.
    pub fn take_player(&mut self, volume: Option<Handle>) {
        self.player.volume = volume;
        self.player.grace = if volume.is_some() { GRACE_TIME } else { 0.0 };
        self.player.state = None;
    }

    // -- I/O -------------------------------------------------------------

    /// `handle_input(brush, name, param)`. The caller fires what
    /// [`InputOutcome::Taken`] names on the brush and then writes
    /// [`write_back`](Self::write_back) onto it, in Python's order.
    pub fn handle_input(&mut self, brush: Handle, name: &str, param: &str, rec: Option<&Map>) -> InputOutcome {
        let key = name.trim().to_lowercase();
        let Some(i) = self.index_of(brush) else {
            return InputOutcome::EditBrush(rec.and_then(|r| edit_brush(r, &key, param)));
        };
        let v = &mut self.volumes[i];
        let key = match key.as_str() {
            "toggle" => if v.enabled { "disable" } else { "enable" }.to_string(),
            _ => key,
        };
        let mut fire = None;
        let changed = match key.as_str() {
            "enable" => {
                let c = !v.enabled;
                if c {
                    v.enabled = true;
                    fire = Some(("OnEnabled", None));
                }
                c
            }
            "disable" => {
                let c = v.enabled;
                if c {
                    v.enabled = false;
                    fire = Some(("OnDisabled", None));
                }
                c
            }
            "setgravity" => {
                let Some(down) = gravity::parse_direction(Some(&Value::Str(param.into()))) else {
                    return InputOutcome::Ignored;
                };
                let c = v.set_direction(down);
                if c {
                    fire = Some(("OnGravityChanged", Some(gravity::direction_name(down))));
                }
                c
            }
            "flipgravity" => {
                let t = v.target_down;
                let c = v.set_direction([-t[0], -t[1], -t[2]]);
                if c {
                    fire = Some(("OnGravityChanged", Some(gravity::direction_name(v.target_down))));
                }
                c
            }
            "setstrength" => {
                let s = if param.trim().is_empty() { Value::Float(1.0) } else { Value::Str(param.into()) };
                let c = v.set_strength(&s);
                if c {
                    fire = Some(("OnGravityChanged", Some(gravity::direction_name(v.target_down))));
                }
                c
            }
            "setblendtime" => {
                v.blend_time = gravity::finite(Some(&Value::Str(param.into())), v.blend_time, 0.0, MAX_BLEND_TIME);
                false
            }
            _ => return InputOutcome::Unknown,
        };
        if changed {
            // Taken into this tick's `changed` by the next update.
            self.touched.push(brush);
            self.version += 1;
        }
        InputOutcome::Taken { fire }
    }

    /// `Volume.write_back()` of `brush`'s live volume: the keys to write.
    pub fn write_back(&self, brush: Handle) -> Option<[(&'static str, Value); 4]> {
        self.volume_of(brush).map(Volume::write_back)
    }
}

/// `GravityVolumes._edit_brush(brush, key, param)`: no live volume, the
/// setting is kept on the brush. The key to write, or `None` for an input
/// it does not know.
pub fn edit_brush(rec: &Map, key: &str, param: &str) -> Option<(&'static str, Value)> {
    let p = Value::Str(param.into());
    match key {
        "enable" => Some(("gravity_enabled", Value::Bool(true))),
        "disable" => Some(("gravity_enabled", Value::Bool(false))),
        "toggle" => Some((
            "gravity_enabled",
            Value::Bool(!gravity::flag(Some(rec.get("gravity_enabled").unwrap_or(&Value::Bool(true))), true)),
        )),
        "setgravity" => gravity::parse_direction(Some(&p)).map(|d| ("gravity_direction", Value::Str(gravity::direction_name(d).into()))),
        "flipgravity" => {
            let d = gravity::parse_direction(Some(rec.get("gravity_direction").unwrap_or(&Value::Str("down".into()))))
                .unwrap_or(DEFAULT_DOWN);
            Some(("gravity_direction", Value::Str(gravity::direction_name([-d[0], -d[1], -d[2]]).into())))
        }
        "setstrength" => Some(("gravity_strength", Value::Float(gravity::finite(Some(&p), 1.0, 0.0, MAX_STRENGTH)))),
        "setblendtime" => Some(("gravity_blend_time", Value::Float(gravity::finite(Some(&p), 0.5, 0.0, MAX_BLEND_TIME)))),
        _ => None,
    }
}

/// Python's `max(a, b)`: the first unless the second is greater.
#[inline]
fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

#[inline]
fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

#[inline]
fn py_max6(v: [f64; 6]) -> f64 {
    let mut m = v[0];
    for &x in &v[1..] {
        if x > m {
            m = x;
        }
    }
    m
}

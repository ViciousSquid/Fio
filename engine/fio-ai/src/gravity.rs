//! `engine/monster_gravity.py`: monsters in gravity volumes, over the AI's
//! dense monster table.
//!
//! Outside every volume a monster is what it always was: the dense pass (or
//! the per-monster path) moves it, its ground is the grid's, its up is +y.
//! This module is for the few monsters a volume holds; what it knows about
//! every monster is the table's `g_*` row ([`GRow`]):
//!
//! * `volume` / `grace`: the volume the row is in (an index into this
//!   module's volume arrays, -1 none) and how long a volume it left keeps
//!   pulling (`GravityVolumes.tracked_gravity`'s rule, per row);
//! * `cell` / `cellvol`: the grid cell the row was last placed in and
//!   whether the grid filed any volume there;
//! * `active`, `axis`, `scale`: under a volume's gravity this tick, its up
//!   (an index into [`SPRITE_UPS`]) and the share of world gravity pulling
//!   it; `vel` its velocity;
//! * `floor` / `probe` / `probe_ver` / `floor_moving`: the floor a walker
//!   last found under it, where and for which gravity, and whether that
//!   floor can move.
//!
//! Gravity rows sit the dense pass out (they stay in its table, so others
//! still see them as targets) and run the per-monster tick with
//! [`MonsterGravity::current`] naming the row, so the questions whose answer
//! depends on which way is down are answered here: a walker falls along its
//! down onto whatever is floor for it, walks in its floor plane, drifts in
//! zero-g and holds off a target it cannot reach; a flyer never falls and
//! hovers above its target along its up. Floors and walls are the grid's
//! own boxes (statics, then movers and doors where they are now).
//!
//! A sprite's up reaches the renderer as the monster's `_sprite_up`,
//! written only when it changes (`fio-sim`'s entity table turns it into
//! [`sprite_up_code`]).
//!
//! Python's NumPy arrays become plain loops over the rows in row order; each
//! row's answer is its own, so the results are the same. Not ported (no Rust
//! system owns it): the grid-less editor fallback of `_boxes`.

use fio_geometry::kinds::PASS_MONSTERS;
use fio_json::{Map, Value};
use fio_math::Vec3;
use fio_physics::gravity_volumes::{GravityVolumes, AFFECTS_MONSTERS, GRACE_TIME, ZERO_G};
use fio_physics::grid::kind;
use fio_physics::num::{floor_i, py_floordiv};
use fio_physics::SpatialGrid;
use fio_world::fasthash::FastSet as HashSet;
use fio_world::spatial::filed_in;
use fio_world::{Handle, World};

use crate::ai::{glen, pop_prop, pos32, pos64, set_pos, v3, Cx, MonsterAi};
use crate::constants::{MONSTER_TERMINAL_VEL, MONSTER_WALL_MARGIN};
use crate::portal_sight::Mouths;
use crate::portals::{portal_point, Wall};
use crate::table::MonsterTable;

/// The six ups a monster can stand along (`GRow::axis` and `_sprite_up`
/// index it; 0 is the world's).
pub const SPRITE_UPS: [[f64; 3]; 6] = [
    [0.0, 1.0, 0.0],
    [0.0, -1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.0, 0.0, -1.0],
    [1.0, 0.0, 0.0],
    [-1.0, 0.0, 0.0],
];
/// The renderer's fixed-yaw column carries `SPRITE_UP_CODE - index`.
pub const SPRITE_UP_CODE: f64 = -20001.0;
/// For each up: the world axis it lies along and its sign (`_AXIS`).
pub const AXIS: [(usize, f64); 6] = [
    (1, 1.0),
    (1, -1.0),
    (2, 1.0),
    (2, -1.0),
    (0, 1.0),
    (0, -1.0),
];

/// A walker steps over this much without calling it a wall.
pub const STEP: f64 = 18.0;
/// Share of its speed a drifting (zero-g) monster loses a second.
pub const DRIFT_DRAG: f64 = 0.4;
/// How far above its target, along its up, a flyer in a volume hovers.
pub const FLYER_HOVER: f64 = 96.0;
/// A target this much above a walker's floor, beyond its own height, is out
/// of its reach.
pub const REACH_ABOVE: f64 = 32.0;
/// Surfaces this far above a walker's centre still count as under it.
pub const PROBE_ABOVE: f64 = 10.0;

/// `_up_index(down)`: the [`SPRITE_UPS`] index of the up opposite `down`
/// (0 when it is none of them, e.g. mid-blend).
pub fn up_index(down: [f64; 3]) -> u8 {
    let up = [-down[0] + 0.0, -down[1] + 0.0, -down[2] + 0.0];
    SPRITE_UPS.iter().position(|u| *u == up).unwrap_or(0) as u8
}

/// `sprite_up_code(props)`: the fixed-yaw column's value for a monster
/// stood along `_sprite_up`, or `None` for an upright one.
pub fn sprite_up_code(props: &Map) -> Option<f64> {
    match props.get("_sprite_up") {
        Some(Value::Int(i)) if *i > 0 && (*i as usize) < SPRITE_UPS.len() => {
            Some(SPRITE_UP_CODE - *i as f64)
        }
        _ => None,
    }
}

/// `glm.vec3` component `i`.
#[inline]
fn at(v: Vec3, i: usize) -> f32 {
    match i {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

#[inline]
fn set_at(v: &mut Vec3, i: usize, x: f32) {
    match i {
        0 => v.x = x,
        1 => v.y = x,
        _ => v.z = x,
    }
}

/// Python's `min(a, b)` / `max(a, b)` (the first unless the second wins).
#[inline]
fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}
#[inline]
fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// A NumPy float64 cell index cast to int64 (`x // size` then
/// `astype(int64)`; out of range: `INT64_MIN`, as x86 gives).
#[inline]
fn cell_index(x: f64, size: f64) -> i64 {
    let f = py_floordiv(x, size);
    if f.is_finite() && f > -9.2e18 && f < 9.2e18 {
        f as i64
    } else {
        i64::MIN
    }
}

/// Every solid box that may meet the world box `lo..hi`, in the order
/// Python's `_boxes` yields them: per cell (x, then z) its static boxes,
/// then its movers and doors where they are now; then the movers off their
/// filed travel. Brushes monsters pass through are left out. `f` gets each
/// row, its box and whether it can move, and returns true to stop; the result is
/// whether it stopped.
pub(crate) fn each_box(
    grid: &SpatialGrid,
    lo: &[f64; 3],
    hi: &[f64; 3],
    mut f: impl FnMut(u32, &[f64; 6], bool) -> bool,
) -> bool {
    let size = grid.cell_size;
    let (cx0, cx1) = (floor_i(lo[0] / size), floor_i(hi[0] / size));
    let (cz0, cz1) = (floor_i(lo[2] / size), floor_i(hi[2] / size));
    let one = cx0 == cx1 && cz0 == cz1;
    let mut seen: HashSet<u32> = HashSet::default();
    let passes = |row: u32| grid.row_passes(row) & PASS_MONSTERS != 0;
    let cells = grid.cells();
    for (cx, cz) in filed_in((cx0, cz0, cx1, cz1), cells) {
        let Some(bucket) = cells.get(&(cx, cz)) else {
            continue;
        };
        for moving in [false, true] {
            for &row in bucket {
                if (grid.row_kind(row) & kind::MOVING != 0) != moving || passes(row) {
                    continue;
                }
                if !one && !seen.insert(row) {
                    continue;
                }
                if f(row, grid.row_bounds(row), moving) {
                    return true;
                }
            }
        }
    }
    for &row in grid.off_range() {
        if passes(row) || (!seen.is_empty() && seen.contains(&row)) {
            continue;
        }
        if one && cells.get(&(cx0, cz0)).is_some_and(|b| b.contains(&row)) {
            continue; // yielded with its cell
        }
        if f(row, grid.row_bounds(row), true) {
            return true;
        }
    }
    false
}

/// The AI's gravity rows' bookkeeping (`MonsterGravity`): the volumes as
/// arrays, read once per `GravityVolumes.version`.
#[derive(Clone, Debug)]
pub struct MonsterGravity {
    /// The row the AI's per-monster tick is running, or `None`.
    pub current: Option<usize>,
    /// Any row under a volume's gravity as of the last tick.
    any_active: bool,
    version: Option<u64>,
    /// The volume list they were read from (`GravityVolumes::reads`).
    list: Option<u64>,
    enabled: Option<Vec<bool>>,
    /// Every row is to be placed again.
    fresh: bool,
    /// The rows in a volume, or in a cell that holds one.
    about: Vec<u32>,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    size: Vec<f64>,
    axis: Vec<u8>,
    scale: Vec<f64>,
    on: Vec<bool>,
    nested: Vec<bool>,
    cells: HashSet<(i64, i64)>,
    cell_size: f64,
}

impl Default for MonsterGravity {
    fn default() -> Self {
        MonsterGravity {
            current: None,
            any_active: false,
            version: None,
            list: None,
            enabled: None,
            fresh: true,
            about: Vec::new(),
            lo: Vec::new(),
            hi: Vec::new(),
            size: Vec::new(),
            axis: Vec::new(),
            scale: Vec::new(),
            on: Vec::new(),
            nested: Vec::new(),
            cells: HashSet::default(),
            cell_size: 512.0,
        }
    }
}

impl MonsterGravity {
    /// `forget()`: nothing known; the next tick looks at everything afresh.
    pub fn forget(&mut self) {
        *self = MonsterGravity::default();
    }

    /// `rows_active()`: any monster under a volume's gravity now.
    pub fn rows_active(&self) -> bool {
        self.any_active
    }

    /// `wanted()`: a volume pulling monsters exists, or a row is still to be
    /// let go of.
    pub fn wanted(&self, volumes: Option<&GravityVolumes>) -> bool {
        volumes.is_some_and(|v| v.active && v.affects & AFFECTS_MONSTERS != 0) || self.any_active
    }

    /// Nothing pulls anybody: should something again, all are asked about.
    pub(crate) fn idle(&mut self, table: &mut MonsterTable) {
        self.fresh = true;
        table.gathered.clear();
    }

    /// `_read_volumes(runtime)`.
    fn read_volumes(
        &mut self,
        vols: &GravityVolumes,
        grid: &SpatialGrid,
        table: &mut MonsterTable,
    ) {
        if self.list != Some(vols.reads) {
            self.list = Some(vols.reads);
            self.lo = vols.volumes.iter().map(|v| v.lo).collect();
            self.hi = vols.volumes.iter().map(|v| v.hi).collect();
            self.size = vols.volumes.iter().map(|v| v.size).collect();
            self.cell_size = grid.cell_size;
            self.cells = grid.gravity_volume_cells().into_keys().collect();
            self.enabled = None;
            self.fresh = true;
            // Every row's volume indexed the old list.
            for g in table.g.iter_mut() {
                g.volume = -1;
            }
        }
        let enabled: Vec<bool> = vols
            .volumes
            .iter()
            .map(|v| v.enabled && v.affects & AFFECTS_MONSTERS != 0)
            .collect();
        if self.enabled.as_ref() != Some(&enabled) {
            // A volume another overlaps and would lose to (smaller, or as
            // small and earlier): rows in it are tested every tick.
            let n = enabled.len();
            self.nested = (0..n)
                .map(|i| {
                    (0..n).any(|j| {
                        let meets = (0..3).all(|a| {
                            self.lo[i][a] <= self.hi[j][a] && self.hi[i][a] >= self.lo[j][a]
                        });
                        let wins =
                            self.size[j] < self.size[i] || (self.size[j] == self.size[i] && j < i);
                        meets && wins && enabled[j]
                    })
                })
                .collect();
            self.on = enabled.clone();
            self.enabled = Some(enabled);
            self.fresh = true;
        }
        self.axis = vols.volumes.iter().map(|v| up_index(v.down)).collect();
        self.scale = vols.volumes.iter().map(|v| v.scale).collect();
        self.version = Some(vols.version);
    }

    /// `_smallest(points)` for one point: the smallest enabled volume
    /// holding it (the first of equal ones), or -1.
    fn smallest(&self, p: [f64; 3]) -> i32 {
        let mut best = -1i32;
        let mut best_size = f64::INFINITY;
        for v in 0..self.size.len() {
            let inside =
                self.on[v] && (0..3).all(|a| p[a] >= self.lo[v][a] && p[a] <= self.hi[v][a]);
            if inside && (best < 0 || self.size[v] < best_size) {
                best = v as i32;
                best_size = self.size[v];
            }
        }
        best
    }
}

impl MonsterAi {
    // -- which rows ------------------------------------------------------------

    /// `MonsterGravity.select(delta)`: this tick's gravity rows of the
    /// (already gathered) table, or `None`.
    pub(crate) fn gravity_select(&mut self, cx: &mut Cx, delta: f64) -> Option<Vec<usize>> {
        let n = self.table.count;
        let live_state = cx
            .host
            .gravity_volumes()
            .filter(|v| v.active && v.affects & AFFECTS_MONSTERS != 0)
            .map(|v| (v.version, v.reads));
        let Some((version, reads)) = live_state else {
            if self.gravity.any_active {
                let rows: Vec<usize> = (0..n).filter(|&r| self.table.g[r].active).collect();
                self.gravity_release(cx.world, &rows);
                for &row in &rows {
                    self.table.g[row].active = false;
                }
                self.gravity.any_active = false;
            }
            self.gravity.forget();
            return None;
        };
        if self.gravity.version != Some(version) || self.gravity.list != Some(reads) {
            let vols = cx.host.gravity_volumes().expect("gravity volumes");
            self.gravity.read_volumes(vols, cx.grid, &mut self.table);
        }
        if n == 0 {
            return None;
        }
        // Those the last tick left in a volume, or in a cell with one, and those
        // written to since (or walked, which may be off): nothing pulls the
        // others. All of them, when it is the volumes that changed.
        let fresh = self.gravity.fresh;
        let mut rows = std::mem::take(&mut self.gravity.about);
        rows.append(&mut self.table.gathered);
        rows.extend(
            self.walked
                .iter()
                .filter_map(|&h| self.roll.row(h))
                .map(|r| r as u32),
        );
        if fresh {
            rows.clear();
            rows.extend(0..n as u32);
        }
        rows.sort_unstable();
        rows.dedup();
        let gv = &self.gravity;
        let t = &mut self.table;
        for &row in &rows {
            let row = row as usize;
            // (One that is off, and a game's code walks, is pulled too.)
            let walked = || self.walked.contains(&t.monsters[row]);
            let live = !(t.parked[row] || t.hidden[row] || (t.disabled[row] && !walked()));
            let pos = t.pos[row];
            let g = &mut t.g[row];
            let (cx_, cz_) = (
                cell_index(pos[0], gv.cell_size),
                cell_index(pos[2], gv.cell_size),
            );
            if fresh || cx_ != g.cell.0 || cz_ != g.cell.1 {
                g.cell = (cx_, cz_);
                g.cellvol = gv.cells.contains(&(cx_, cz_));
            }
            let inside = g.volume >= 0;
            let mut held = false;
            if inside {
                let v = g.volume as usize;
                let within =
                    (0..3).all(|a| pos[a] >= gv.lo[v][a] && pos[a] <= gv.hi[v][a]) && gv.on[v];
                held = within && !gv.nested[v];
            }
            // Left its box (or in a volume that holds a smaller one), or in
            // a cell a volume is filed in (it may have walked into one).
            if live && !held && (inside || g.cellvol) {
                let found = gv.smallest(pos);
                if found >= 0 {
                    g.volume = found;
                    g.grace = GRACE_TIME;
                } else if g.volume >= 0 {
                    // Grace: a volume left behind keeps pulling a moment, if on.
                    g.grace -= delta;
                    if g.grace <= 0.0 || !gv.on[g.volume as usize] {
                        g.volume = -1;
                    }
                }
            }
            if held {
                g.grace = GRACE_TIME;
            }
            if !live {
                g.volume = -1;
            }
        }
        self.gravity.fresh = false;
        // Under a volume's gravity, unless it pulls just as the world does.
        let mut active = Vec::new();
        let mut started = Vec::new();
        let mut stopped = Vec::new();
        for &row in &rows {
            let row = row as usize;
            let g = &mut self.table.g[row];
            let mut pulled = false;
            if g.volume >= 0 {
                let v = g.volume as usize;
                g.axis = self.gravity.axis[v];
                g.scale = self.gravity.scale[v];
                pulled = g.axis != 0 || g.scale != 1.0;
            }
            if pulled && !g.active {
                started.push(row);
            } else if g.active && !pulled {
                stopped.push(row);
            }
            if pulled {
                active.push(row);
            }
        }
        if !stopped.is_empty() {
            self.gravity_release(cx.world, &stopped);
        }
        if !started.is_empty() {
            self.gravity_take(&started);
        }
        for &row in &stopped {
            self.table.g[row].active = false;
        }
        for &row in &active {
            self.table.g[row].active = true;
        }
        // (One it lets go of, or takes, is at rest no more.)
        for &row in stopped.iter().chain(&started) {
            self.pace.stir(row);
        }
        self.gravity.any_active = !active.is_empty();
        rows.retain(|&row| {
            let g = &self.table.g[row as usize];
            g.volume >= 0 || g.cellvol
        });
        self.gravity.about = rows;
        (!active.is_empty()).then_some(active)
    }

    /// `_take(rows)`: rows come under a volume's gravity; their fall so far
    /// goes on.
    fn gravity_take(&mut self, rows: &[usize]) {
        for &row in rows {
            let h = self.table.monsters[row];
            let st = self.states.get(&h);
            // A saved game's own velocity, else the fall so far.
            let saved = st.and_then(|s| s.gravity_vel);
            let vy = st.map_or(0.0, |s| s.vel_y);
            let g = &mut self.table.g[row];
            g.vel = saved.unwrap_or([0.0, vy, 0.0]);
            g.floor = f64::NAN;
            g.probe_ver = -1;
        }
    }

    /// `_release(rows)`: rows back to the world's gravity: their fall goes
    /// on in the AI's own path, their sprite upright again.
    fn gravity_release(&mut self, world: &mut World, rows: &[usize]) {
        for &row in rows {
            if row >= self.table.monsters.len() {
                continue;
            }
            let h = self.table.monsters[row];
            let vy = self.table.g[row].vel[1];
            if let Some(st) = self.states.get_mut(&h) {
                st.vel_y = py_max(MONSTER_TERMINAL_VEL, py_min(-MONSTER_TERMINAL_VEL, vy));
                st.gravity_vel = None;
            }
            let g = &mut self.table.g[row];
            g.vel = [0.0; 3];
            if g.sprite != 0 {
                g.sprite = 0;
                pop_prop(world, h, "_sprite_up");
            }
        }
    }

    /// `drop_sprites()`: every monster the rows turned stood upright again
    /// (the rows are about to be forgotten).
    pub fn gravity_drop_sprites(&mut self, world: &mut World) {
        let n = self.table.monsters.len();
        for row in 0..n {
            if self.table.g[row].sprite != 0 {
                self.table.g[row].sprite = 0;
                pop_prop(world, self.table.monsters[row], "_sprite_up");
            }
        }
    }

    /// `reset()`: a saved game was put back. Every row is placed and set
    /// moving again, its sprite upright until its next tick says otherwise.
    pub(crate) fn gravity_reset(&mut self, world: &mut World) {
        self.gravity_drop_sprites(world);
        self.stir_all();
        for g in &mut self.table.g {
            g.volume = -1;
            g.grace = 0.0;
            g.active = false;
            g.vel = [0.0; 3];
            g.floor = f64::NAN;
            g.probe_ver = -1;
        }
        self.gravity.any_active = false;
        self.gravity.fresh = true;
        self.gravity.version = None;
    }

    // -- a row, as the AI's tick asks ------------------------------------------

    /// `up(row)`.
    #[inline]
    pub fn g_up(&self, row: usize) -> [f64; 3] {
        SPRITE_UPS[self.table.g[row].axis as usize]
    }

    /// `up_of(monster)`: its up if it is a gravity row now, else +y.
    pub fn g_up_of(&self, monster: Handle) -> [f64; 3] {
        match self.table.row_of.get(&monster) {
            Some(&row) if row < self.table.count && self.table.g[row].active => self.g_up(row),
            _ => SPRITE_UPS[0],
        }
    }

    /// `zero_g(row)`.
    #[inline]
    fn g_zero(&self, row: usize) -> bool {
        self.table.g[row].scale < ZERO_G
    }

    /// `may_walk(row)`.
    #[inline]
    pub fn g_may_walk(&self, row: usize) -> bool {
        self.table.flying[row] || !self.g_zero(row)
    }

    /// `planar(row, v)`: `v` with its part along the row's up taken out.
    pub(crate) fn g_planar(&self, row: usize, v: Vec3) -> Vec3 {
        let [ux, uy, uz] = self.g_up(row);
        let along = v.x as f64 * ux + v.y as f64 * uy + v.z as f64 * uz;
        v3(
            v.x as f64 - ux * along,
            v.y as f64 - uy * along,
            v.z as f64 - uz * along,
        )
    }

    /// `flatten(row, direction)`: a unit direction in the row's floor plane.
    pub(crate) fn g_flatten(&self, row: usize, direction: Vec3) -> Option<Vec3> {
        let flat = self.g_planar(row, direction);
        let length = glen(flat);
        if (length as f64) < 1e-6 {
            return None;
        }
        Some(flat / length)
    }

    // -- one row's tick --------------------------------------------------------

    /// `update_row(row, delta, player_pos)`: the row's gravity, then the AI's
    /// own tick for it with `current` naming it.
    pub(crate) fn gravity_update_row(&mut self, cx: &mut Cx, row: usize, delta: f64) {
        let h = self.table.monsters[row];
        self.gravity_turn(cx, row);
        if self.table.dead[row] {
            self.holds_fire(cx.world, h);
            self.gravity_fall(cx, row, delta, true);
            return;
        }
        self.gravity_fall(cx, row, delta, false);
        self.gravity.current = Some(row);
        self.update_monster(cx, h, delta);
        self.gravity.current = None;
    }

    /// The row's gravity alone, for one walked by a game's code.
    pub(crate) fn gravity_stand(&mut self, cx: &mut Cx, row: usize, delta: f64) {
        self.gravity_turn(cx, row);
        self.gravity_fall(cx, row, delta, false);
    }

    /// Its sprite stood along its up.
    fn gravity_turn(&mut self, cx: &mut Cx, row: usize) {
        let h = self.table.monsters[row];
        let axis = self.table.g[row].axis;
        if self.table.g[row].sprite != axis {
            // The renderer is told which way is up only when it changes.
            self.table.g[row].sprite = axis;
            if axis != 0 {
                cx.world
                    .set_thing_property(h, "_sprite_up", Value::Int(axis as i64));
            } else {
                pop_prop(cx.world, h, "_sprite_up");
            }
        }
    }

    // -- the world, as the grid already holds it -------------------------------

    /// `_box(row, pos, bottom, top)`: the world box of the row's body from
    /// `bottom` to `top` along its up, a margin wide across it.
    fn g_box(&self, row: usize, pos: [f64; 3], bottom: f64, top: f64) -> ([f64; 3], [f64; 3]) {
        let (k, s) = AXIS[self.table.g[row].axis as usize];
        let m = MONSTER_WALL_MARGIN;
        let mut lo = [pos[0] - m, pos[1] - m, pos[2] - m];
        let mut hi = [pos[0] + m, pos[1] + m, pos[2] + m];
        let (a, b) = (pos[k] + s * bottom, pos[k] + s * top);
        lo[k] = py_min(a, b);
        hi[k] = py_max(a, b);
        (lo, hi)
    }

    /// `_blocked(row, x, y, z)`: the row's body, stood up along its up with
    /// its centre at the point, meets anything solid (a walker's feet clear
    /// a step).
    pub fn gravity_blocked(&self, grid: &SpatialGrid, row: usize, p: [f64; 3]) -> bool {
        self.gravity_wall(grid, row, p).blocked
    }

    /// [`Self::gravity_blocked`], and whether an open portal's mouth refused
    /// the body. A mouth is a way through the wall it stands in, as
    /// `portals::mouth_clear` has it for the upright box, asked at the point
    /// the transit carries through an aperture: a body that would not be
    /// taken through finds the wall solid.
    pub(crate) fn gravity_wall(&self, grid: &SpatialGrid, row: usize, p: [f64; 3]) -> Wall {
        let t = &self.table;
        let half = t.sprite_height[row] * 0.5;
        let bottom = -half + if t.flying[row] { 0.0 } else { STEP };
        let (lo, hi) = self.g_box(row, p, bottom, half - 0.5);
        let sight = &self.portal_sight;
        let mut mouths = Mouths::default();
        if !sight.is_empty() {
            let point = portal_point(p);
            let mut depth = (0..3).fold(f64::MIN, |d, i| py_max(d, (hi[i] - lo[i]) * 0.5));
            let (k, s) = AXIS[t.g[row].axis as usize];
            if k != 1 || s < 0.0 {
                // Not stood up along world up: the portal point is off the
                // body's middle, so the depth is the whole body's reach
                // from the point.
                for i in 0..3 {
                    depth = py_max(depth, py_max(hi[i] - point[i], point[i] - lo[i]));
                }
            }
            mouths = sight.mouths(point, depth);
        }
        let blocked = each_box(grid, &lo, &hi, |row, b, _| {
            hi[0] > b[0]
                && lo[0] < b[3]
                && hi[1] > b[1]
                && lo[1] < b[4]
                && hi[2] > b[2]
                && lo[2] < b[5]
                && mouths
                    .pairs
                    .iter()
                    .all(|&k| sight.in_front(k as usize, grid, row, b, &lo, &hi))
        });
        Wall {
            blocked,
            // In the mouth and not let through, or refused for its size.
            refused: mouths.refused || (blocked && !mouths.pairs.is_empty()),
        }
    }

    /// Whether the row's body gets through the open portal's mouth it is in;
    /// `None`: it is in none.
    pub(crate) fn gravity_mouth(&self, grid: &SpatialGrid, row: usize, p: [f64; 3]) -> Option<bool> {
        if self.portal_sight.is_empty() {
            return None;
        }
        let half = self.table.sprite_height[row] * 0.5;
        let mouths = self.portal_sight.mouths(portal_point(p), half);
        (!mouths.pairs.is_empty()).then(|| !self.gravity_wall(grid, row, p).blocked)
    }

    /// `blocked(row, pos)` at a PyGLM point.
    #[inline]
    pub(crate) fn gravity_wall_v(&self, grid: &SpatialGrid, row: usize, p: Vec3) -> Wall {
        self.gravity_wall(grid, row, [p.x as f64, p.y as f64, p.z as f64])
    }

    /// `_ground(row, pos, reach, above)`: `(height, moving)` of the highest
    /// floor under the row's centre within `reach` below its feet (and no
    /// more than `above` over its centre), heights along its up.
    fn gravity_ground(
        &self,
        grid: &SpatialGrid,
        row: usize,
        pos: [f64; 3],
        reach: f64,
        above: f64,
    ) -> (Option<f64>, bool) {
        let (k, s) = AXIS[self.table.g[row].axis as usize];
        let half = self.table.sprite_height[row] * 0.5;
        let here = s * pos[k];
        let (top, low) = (here + above, here - half - reach);
        let mut lo = [pos[0] - 0.5, pos[1] - 0.5, pos[2] - 0.5];
        let mut hi = [pos[0] + 0.5, pos[1] + 0.5, pos[2] + 0.5];
        lo[k] = py_min(s * top, s * low);
        hi[k] = py_max(s * top, s * low);
        let (i, j) = match k {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let mut best: Option<f64> = None;
        let mut moving = false;
        each_box(grid, &lo, &hi, |_, b, live| {
            if !(b[i] <= pos[i] && pos[i] <= b[3 + i] && b[j] <= pos[j] && pos[j] <= b[3 + j]) {
                return false;
            }
            let height = if s > 0.0 { b[3 + k] } else { -b[k] };
            if low <= height && height <= top && best.is_none_or(|x| height > x) {
                best = Some(height);
                moving = live;
            }
            false
        });
        // The terrain, for one stood upright: never above it.
        if self.table.g[row].axis == 0 {
            let hill = crate::terrain::surface(grid, pos[0], pos[2]).filter(|h| low <= *h);
            if let Some(h) = hill.filter(|h| best.is_none_or(|b| *h > b)) {
                (best, moving) = (Some(h), false);
            }
        }
        (best, moving)
    }

    /// `_drift(row, pos, vel, delta)`: move by `vel`, axis by axis, stopping
    /// at what it meets.
    fn gravity_drift(
        &self,
        grid: &SpatialGrid,
        row: usize,
        pos: [f64; 3],
        vel: &mut [f64; 3],
        delta: f64,
    ) -> [f64; 3] {
        let mut p = pos;
        for axis in 0..3 {
            let step = vel[axis] * delta;
            if step.abs() < 1e-9 {
                continue;
            }
            let mut moved = p;
            moved[axis] += step;
            if self.gravity_blocked(grid, row, moved) {
                vel[axis] = 0.0;
            } else {
                p = moved;
            }
        }
        p
    }

    /// `fall(row, delta, corpse)`: the row's gravity for one tick (a living
    /// flyer only floats).
    fn gravity_fall(&mut self, cx: &mut Cx, row: usize, delta: f64, corpse: bool) {
        let h = self.table.monsters[row];
        if self.table.flying[row] && !corpse {
            self.table.g[row].vel = [0.0; 3];
            return;
        }
        let pos = pos64(cx.world, h);
        if self.g_zero(row) {
            let mut vel = self.table.g[row].vel;
            let drag = py_max(0.0, 1.0 - DRIFT_DRAG * delta);
            for v in &mut vel {
                *v *= drag;
            }
            let moved = self.gravity_drift(cx.grid, row, pos, &mut vel, delta);
            let moved = match self.table.g[row].axis {
                0 => self.gravity_floor_out(cx.grid, row, moved),
                _ => moved,
            };
            let g = &mut self.table.g[row];
            g.vel = vel;
            g.floor = f64::NAN;
            if moved != pos {
                set_pos(cx.world, h, moved);
            }
            return;
        }
        let g = self.table.g[row];
        let (k, s) = AXIS[g.axis as usize];
        let half = self.table.sprite_height[row] * 0.5;
        let mut vy = g.vel[k] * s; // along up
        let version = self.gravity.version.map_or(-1, |v| v as i64);
        let standing = vy == 0.0
            && !g.floor.is_nan()
            && self.gravity.version.is_some()
            && g.probe_ver == version
            && !g.floor_moving
            && g.probe == pos;
        if standing {
            // Still, on a floor that cannot move, under the same gravity.
            return;
        }
        let pull = cx.gravity * g.scale;
        let reach = py_max(0.0, -vy) * delta + pull.abs() * delta * delta + 2.0;
        let (ground, floor_moves) = self.gravity_ground(cx.grid, row, pos, reach, PROBE_ABOVE);
        let mut here = s * pos[k];
        let foot = here - half;
        let mut across = [0.0; 3];
        for (a, c) in across.iter_mut().enumerate() {
            if a != k {
                *c = g.vel[a];
            }
        }
        match ground {
            Some(gh) if foot <= gh + 1.0 => {
                // Standing: on the floor exactly, and still.
                vy = 0.0;
                across = [0.0; 3];
                if (here - (gh + half)).abs() > 1.0 {
                    here = gh + half;
                }
            }
            _ => {
                vy = py_max(vy + pull * delta, MONSTER_TERMINAL_VEL);
                let mut new_foot = foot + vy * delta;
                if let Some(gh) = ground {
                    if new_foot <= gh {
                        new_foot = gh;
                        vy = 0.0;
                    }
                }
                here = new_foot + half;
            }
        }
        let mut new = pos;
        new[k] = s * here;
        let mut probed = true; // `ground` was found under `new`
        if across.iter().any(|v| v.abs() > 1e-6) {
            // What drift it had carries on across its floor.
            new = self.gravity_drift(cx.grid, row, new, &mut across, delta);
            probed = (0..3).filter(|&a| a != k).all(|a| new[a] == pos[a]);
        }
        let g = &mut self.table.g[row];
        g.vel = across;
        g.vel[k] = s * vy;
        match ground {
            Some(gh) if vy == 0.0 && probed => {
                g.floor = gh;
                g.probe = new;
                g.probe_ver = version;
                g.floor_moving = floor_moves;
            }
            _ => g.floor = f64::NAN,
        }
        if new != pos {
            set_pos(cx.world, h, new);
        }
    }

    /// Out of the terrain, for one that drifted into it.
    fn gravity_floor_out(&self, grid: &SpatialGrid, row: usize, mut p: [f64; 3]) -> [f64; 3] {
        let half = self.table.sprite_height[row] * 0.5;
        if let Some(h) = crate::terrain::surface(grid, p[0], p[2]).filter(|h| p[1] - half < *h) {
            p[1] = h + half;
        }
        p
    }

    /// `floor_clamp(row, pos)`: the row's living flyer moved up along its up
    /// so its sprite's lowest point is not below the floor under it.
    pub fn gravity_floor_clamp(&self, grid: &SpatialGrid, row: usize, pos: Vec3) -> Vec3 {
        let p = self.gravity_floor_clamp64(grid, row, [pos.x as f64, pos.y as f64, pos.z as f64]);
        v3(p[0], p[1], p[2])
    }

    /// [`MonsterAi::gravity_floor_clamp`] at a point of Python floats (its
    /// own answer, before a caller makes a PyGLM vector of it).
    pub fn gravity_floor_clamp64(&self, grid: &SpatialGrid, row: usize, pos: [f64; 3]) -> [f64; 3] {
        let (k, s) = AXIS[self.table.g[row].axis as usize];
        let half = self.table.sprite_height[row] * 0.5;
        let mut p = pos;
        let here = s * p[k];
        let ground = match self.gravity_ground(grid, row, p, 0.0, half).0 {
            // (A ceiling its head is in: [`crate::terrain::floor_under`].)
            Some(top) if top > here => self.gravity_ground(grid, row, p, 0.0, 0.0).0,
            floor => floor,
        };
        if let Some(gh) = ground {
            if here - half < gh {
                p[k] = s * (gh + half);
            }
        }
        p
    }

    // -- what the AI's tick asks -----------------------------------------------

    /// `try_step(row, pos, step)`: where a step puts the row's monster,
    /// sliding along what blocks it in its floor plane.
    pub fn gravity_try_step(
        &self,
        grid: &SpatialGrid,
        row: usize,
        pos: Vec3,
        step: Vec3,
    ) -> Option<Vec3> {
        self.gravity_try_step_at(grid, row, pos, step).0
    }

    /// [`Self::gravity_try_step`], and whether a portal's mouth refused the
    /// step itself (`_way_refused`).
    pub(crate) fn gravity_try_step_at(
        &self,
        grid: &SpatialGrid,
        row: usize,
        pos: Vec3,
        step: Vec3,
    ) -> (Option<Vec3>, bool) {
        if !self.g_may_walk(row) {
            return (None, false);
        }
        let new = pos + step;
        let wall = self.gravity_wall_v(grid, row, new);
        let half = self.table.sprite_height[row] * 0.5;
        let hill = |to: Vec3| {
            self.table.g[row].axis == 0 && crate::terrain::too_steep(grid, half, pos, to)
        };
        if !wall.blocked && !hill(new) {
            return (Some(new), false);
        }
        let k = AXIS[self.table.g[row].axis as usize].0;
        let flying = self.table.flying[row];
        for axis in 0..3 {
            if (axis == k && !flying) || (at(step, axis) as f64).abs() < 1e-9 {
                continue; // never along gravity
            }
            let mut slide = pos;
            set_at(&mut slide, axis, at(pos, axis) + at(step, axis));
            if !self.gravity_wall_v(grid, row, slide).blocked && !hill(slide) {
                return (Some(slide), wall.refused);
            }
        }
        (None, wall.refused)
    }

    /// The player's up for a gravity row (its gravity frame's, or +y).
    #[inline]
    fn player_up(cx: &Cx) -> [f64; 3] {
        cx.player.up.unwrap_or(SPRITE_UPS[0])
    }

    /// `eyes(row, thing, target_pos, aggro_monster, player_pos)`: the
    /// monster's eye and the target's, each along its own up.
    pub(crate) fn gravity_eyes(
        &self,
        cx: &Cx,
        row: usize,
        thing: Handle,
        target_pos: Vec3,
        aggro: Option<Handle>,
    ) -> (Vec3, Vec3) {
        let [ux, uy, uz] = self.g_up(row);
        let pos = pos32(cx.world, thing);
        let rise = self.fact(cx.world, thing).eye_rise;
        let eye = v3(
            pos.x as f64 + ux * rise,
            pos.y as f64 + uy * rise,
            pos.z as f64 + uz * rise,
        );
        let target = match aggro {
            Some(a) => {
                let [ax, ay, az] = self.g_up_of(a);
                let r = self.fact(cx.world, a).eye_rise;
                v3(
                    target_pos.x as f64 + ax * r,
                    target_pos.y as f64 + ay * r,
                    target_pos.z as f64 + az * r,
                )
            }
            None => {
                let [px, py, pz] = Self::player_up(cx);
                let h = cx.player.camera_height;
                let p = cx.player.pos;
                v3(
                    p.x as f64 + px * h,
                    p.y as f64 + py * h,
                    p.z as f64 + pz * h,
                )
            }
        };
        (eye, target)
    }

    /// `aim(row, thing_pos, target_pos)`: where the row's monster closes on
    /// the target (a flyer: a hover above it along its up).
    pub(crate) fn gravity_aim(&self, row: usize, target_pos: Vec3) -> Vec3 {
        if !self.table.flying[row] {
            return target_pos;
        }
        let [ux, uy, uz] = self.g_up(row);
        v3(
            target_pos.x as f64 + ux * FLYER_HOVER,
            target_pos.y as f64 + uy * FLYER_HOVER,
            target_pos.z as f64 + uz * FLYER_HOVER,
        )
    }

    /// `unreachable(row, thing_pos, target_pos, aggro_monster, named)`: a
    /// walker cannot get to the target -- it stands under other gravity, or
    /// well above the walker's floor. `named`: `Some(entity)` when a
    /// `settarget` names the target (a thing; the player is `None` with no
    /// aggro monster).
    pub(crate) fn gravity_unreachable(
        &self,
        cx: &Cx,
        row: usize,
        thing_pos: Vec3,
        target_pos: Vec3,
        aggro: Option<Handle>,
        named: Option<Handle>,
    ) -> bool {
        if self.table.flying[row] {
            return false;
        }
        let up = self.g_up(row);
        let other = match (named, aggro) {
            (Some(n), _) => {
                if self.tabled(n).is_some() {
                    self.g_up_of(n)
                } else {
                    up
                }
            }
            (None, Some(a)) => self.g_up_of(a),
            (None, None) => Self::player_up(cx),
        };
        if other != up {
            return true;
        }
        let [ux, uy, uz] = up;
        let d = target_pos - thing_pos;
        let above = d.x as f64 * ux + d.y as f64 * uy + d.z as f64 * uz;
        above > self.table.sprite_height[row] + REACH_ABOVE
    }

    /// The gravity row a non-ticking monster is (`_floor_clamp`'s look up
    /// when no row is current): its row while it is under a volume.
    pub fn gravity_row_of(&self, monster: Handle) -> Option<usize> {
        if !self.gravity.rows_active() {
            return None;
        }
        let &row = self.table.row_of.get(&monster)?;
        (row < self.table.count && self.table.g[row].active).then_some(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_index_is_the_opposite_of_down() {
        assert_eq!(up_index([0.0, -1.0, 0.0]), 0);
        assert_eq!(up_index([0.0, 1.0, 0.0]), 1);
        assert_eq!(up_index([0.0, 0.0, -1.0]), 2);
        assert_eq!(up_index([0.0, 0.0, 1.0]), 3);
        assert_eq!(up_index([-1.0, 0.0, 0.0]), 4);
        assert_eq!(up_index([1.0, 0.0, 0.0]), 5);
        // Mid-blend: none of the six.
        assert_eq!(up_index([0.6, -0.8, 0.0]), 0);
    }

    #[test]
    fn sprite_up_code_reads_only_a_turned_int() {
        let mut m = Map::new();
        assert_eq!(sprite_up_code(&m), None);
        m.insert("_sprite_up", Value::Int(0));
        assert_eq!(sprite_up_code(&m), None);
        m.insert("_sprite_up", Value::Int(3));
        assert_eq!(sprite_up_code(&m), Some(-20004.0));
        m.insert("_sprite_up", Value::Int(6));
        assert_eq!(sprite_up_code(&m), None);
        m.insert("_sprite_up", Value::Bool(true));
        assert_eq!(sprite_up_code(&m), None);
        m.insert("_sprite_up", Value::Float(2.0));
        assert_eq!(sprite_up_code(&m), None);
    }

    #[test]
    fn the_smallest_volume_holds_a_point_and_nested_ones_are_known() {
        let mut g = MonsterGravity::default();
        g.lo = vec![[0.0; 3], [10.0; 3], [10.0; 3]];
        g.hi = vec![[100.0; 3], [20.0; 3], [20.0; 3]];
        g.size = vec![100.0, 10.0, 10.0];
        g.on = vec![true, true, true];
        assert_eq!(g.smallest([15.0; 3]), 1); // the first of two as small
        assert_eq!(g.smallest([50.0; 3]), 0);
        assert_eq!(g.smallest([100.0; 3]), 0); // bounds count
        assert_eq!(g.smallest([150.0; 3]), -1);
        g.on[1] = false;
        assert_eq!(g.smallest([15.0; 3]), 2);
    }
}

//! `engine/monster_table.py`: the dense monster projection the AI computes
//! over, as columns.
//!
//! A standing table: a row a monster of the map, in thing order, so "first in
//! order" means the same monster everywhere. Python reads it afresh every
//! tick. Here a row is written when its monster changed
//! ([`crate::roll`] says which did), at the tick's own time for it
//! ([`crate::MonsterAi::gather`]), so the columns say what the monsters were as
//! the tick's pass began, and what the pass itself has moved since. The
//! columns that are a tick's own are put back for the rows that had one.
//!
//! Ported: every column (the gravity-volume ones, `g_*`, as one
//! [`GRow`] per row, written by `crate::gravity`), `gather`,
//! `gather_states`, `_reconcile` (which carries a monster's `g_*` row to its
//! new row) and `crossfire`, which asks [`crate::crowd`] who stands along the
//! line and measures them as Python does.

use fio_world::fasthash::FastMap as HashMap;

use fio_world::{Handle, World};

use crate::constants::{FLYER_MASS, MONSTER_BODY_RISE, MONSTER_MASS};
use crate::roll::{Fact, Queue, NO_SIDE};
use crate::MonsterAi;

pub const MODE_SKIPPED: u8 = 0;
pub const MODE_DEAD: u8 = 1;
pub const MODE_ASLEEP: u8 = 2;
pub const MODE_CHASE: u8 = 3;
pub const MODE_SEARCH: u8 = 4;
pub const MODE_SCALAR: u8 = 5;
pub const MODE_WAITING: u8 = 6;
pub const MODE_NAMES: [&str; 7] = [
    "skipped", "dead", "asleep", "chase", "search", "scalar", "waiting",
];

/// A monster's gravity-volume columns (`g_*`, `engine.monster_gravity`):
/// kept from tick to tick by monster (`_reconcile` carries them over), never
/// gathered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GRow {
    /// `g_volume`: an index into the gravity module's volume arrays, -1 none.
    pub volume: i32,
    /// `g_grace`: how long a volume it left keeps pulling.
    pub grace: f64,
    /// `g_cell`: the grid cell it was last placed in.
    pub cell: (i64, i64),
    /// `g_cellvol`: whether that cell holds any volume.
    pub cellvol: bool,
    /// `g_active`: under a volume's gravity this tick.
    pub active: bool,
    /// `g_axis`: its up, an index into `gravity::SPRITE_UPS`.
    pub axis: u8,
    /// `g_scale`: the share of world gravity pulling it.
    pub scale: f64,
    /// `g_sprite`: the up last published as `_sprite_up`.
    pub sprite: u8,
    /// `g_vel`: its velocity (world).
    pub vel: [f64; 3],
    /// `g_floor`: the floor last found under it (NaN: none).
    pub floor: f64,
    /// `g_probe`: where it stood when it found that floor.
    pub probe: [f64; 3],
    /// `g_probe_ver`: under which `GravityVolumes.version` (-1: none).
    pub probe_ver: i64,
    /// `g_floor_moving`: that floor can move.
    pub floor_moving: bool,
}

impl Default for GRow {
    fn default() -> Self {
        GRow {
            volume: -1,
            grace: 0.0,
            cell: (i64::MIN, i64::MIN),
            cellvol: false,
            active: false,
            axis: 0,
            scale: 1.0,
            sprite: 0,
            vel: [0.0; 3],
            floor: f64::NAN,
            probe: [f64::NAN; 3],
            probe_ver: -1,
            floor_moving: false,
        }
    }
}

/// A row's `team` before there was one to code.
const UNCODED: i32 = i32::MIN;
pub const TARGET_NONE: i32 = -2;
pub const TARGET_PLAYER: i32 = -1;

/// The ground last found under a monster.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Floor {
    /// Where it stood then, and the grid's [`fio_physics::SpatialGrid::ground_stamp`]:
    /// while neither has changed it is what it was.
    pub at: [f32; 3],
    pub still: u64,
    /// NaN: none.
    pub ground: f64,
    /// It is the terrain's.
    pub hill: bool,
}

impl Default for Floor {
    fn default() -> Self {
        Floor {
            at: [f32::NAN; 3],
            still: u64::MAX,
            ground: f64::NAN,
            hill: false,
        }
    }
}

/// The dense columns over the live monster list.
#[derive(Clone, Debug, Default)]
pub struct MonsterTable {
    pub count: usize,
    pub generation: u64,
    pub monsters: Vec<Handle>,
    pub row_of: HashMap<Handle, usize>,
    pub team_names: Vec<String>,
    pub rows_read: usize,
    pub rays_cast: usize,
    pub python_rows: usize,
    /// `'dense'`, or why the per-monster path ran.
    pub path: String,

    pub pos: Vec<[f64; 3]>,
    pub team: Vec<i32>,
    /// Its side, by the roll's numbering.
    pub(crate) side: Vec<u32>,
    /// Out of the running world: nobody meets it.
    pub(crate) parked: Vec<bool>,
    pub hidden: Vec<bool>,
    pub disabled: Vec<bool>,
    pub dead: Vec<bool>,
    pub awake: Vec<bool>,
    pub triggered: Vec<bool>,
    pub wake_on_sight: Vec<bool>,
    pub can_hear: Vec<bool>,
    pub non_hostile: Vec<bool>,
    /// What multiplies its speed ([`crate::props::pace`]).
    pub(crate) speed: Vec<f64>,
    pub flying: Vec<bool>,
    pub sprite_height: Vec<f64>,
    pub mass: Vec<f64>,
    pub shoot_timer: Vec<f64>,
    pub anim_timer: Vec<f64>,
    pub in_sight: Vec<bool>,
    pub vel_y: Vec<f64>,
    pub target: Vec<i32>,
    pub target_pos: Vec<[f32; 3]>,
    pub portal_via: Vec<i32>,
    pub dist_sq: Vec<f32>,
    pub ground_y: Vec<f64>,
    pub mode: Vec<u8>,
    pub ray_cast: Vec<bool>,
    pub fired: Vec<bool>,
    /// Where an awake one stood, in `f32`, as the tick's pass began.
    pub(crate) stood: Vec<[f32; 3]>,
    pub(crate) floor: Vec<Floor>,
    /// The `g_*` columns (see [`GRow`]).
    pub g: Vec<GRow>,

    /// Rows whose own columns of a tick (`target` to `fired`) were written.
    used: Vec<u32>,
    /// By row: it is at rest since, and they say what they would say again.
    kept: Vec<bool>,
    /// The pace's step it was last gathered in.
    gathered_in: i64,
    /// Rows written, or whose monsters moved, since gravity volumes were last
    /// asked about (some twice).
    pub(crate) gathered: Vec<u32>,
    /// Rows moved since bodies last met them (`fio_sim::monster_physics`),
    /// each once.
    moved: Vec<u32>,
    is_moved: Vec<bool>,
    /// By row: it was parked until lately, and has not walked here.
    is_back: Vec<bool>,
}

impl MonsterTable {
    pub fn new() -> Self {
        MonsterTable {
            path: "not run".into(),
            ..Default::default()
        }
    }

    /// What the row of one monster takes here: its columns, and its place.
    #[cfg(test)]
    pub fn bytes_a_row() -> usize {
        use std::mem::size_of;
        // 17 columns a byte wide, 5 of four bytes, 7 of eight, the places.
        size_of::<(GRow, Floor, Handle, (Handle, usize))>()
            + 17
            + 5 * 4
            + 7 * 8
            + size_of::<([f64; 3], [f32; 3], [f32; 3])>()
    }

    fn resize(&mut self, n: usize) {
        if n <= self.pos.len() {
            return;
        }
        let cap = n.max(16).max(self.pos.len() * 2);
        self.pos.resize(cap, [0.0; 3]);
        self.team.resize(cap, -1);
        self.side.resize(cap, NO_SIDE);
        self.parked.resize(cap, false);
        self.is_moved.resize(cap, false);
        self.is_back.resize(cap, false);
        self.hidden.resize(cap, false);
        self.disabled.resize(cap, false);
        self.dead.resize(cap, false);
        self.awake.resize(cap, false);
        self.triggered.resize(cap, false);
        self.wake_on_sight.resize(cap, true);
        self.can_hear.resize(cap, false);
        self.non_hostile.resize(cap, false);
        self.speed.resize(cap, 1.0);
        self.flying.resize(cap, false);
        self.sprite_height.resize(cap, 128.0);
        self.mass.resize(cap, 85.0);
        self.shoot_timer.resize(cap, 0.0);
        self.anim_timer.resize(cap, 0.0);
        self.in_sight.resize(cap, false);
        self.vel_y.resize(cap, 0.0);
        self.target.resize(cap, TARGET_NONE);
        self.target_pos.resize(cap, [0.0; 3]);
        self.portal_via.resize(cap, -1);
        self.dist_sq.resize(cap, 0.0);
        self.ground_y.resize(cap, f64::NAN);
        self.mode.resize(cap, MODE_SKIPPED);
        self.ray_cast.resize(cap, false);
        self.fired.resize(cap, false);
        self.stood.resize(cap, [0.0; 3]);
        self.floor.resize(cap, Floor::default());
        self.kept.resize(cap, false);
        self.g.resize(cap, GRow::default());
    }

    /// `_reconcile`: the list is `monsters` now; `from`: the row each had.
    /// What a monster keeps across ticks (its `g_` row) follows it. The
    /// others are written when it is gathered: every one of them has changed.
    pub(crate) fn follow(&mut self, monsters: &[Handle], from: &[Option<usize>]) {
        let n = monsters.len();
        self.kept.fill(false);
        self.reset_used();
        self.resize(n);
        let kept: Vec<GRow> = from
            .iter()
            .map(|was| was.map_or_else(GRow::default, |was| self.g[was]))
            .collect();
        let end = n.max(self.count);
        self.g[..end].fill(GRow::default());
        self.g[..n].copy_from_slice(&kept);
        self.floor.fill(Floor::default());
        self.gathered.clear();
        self.moved.clear();
        self.is_moved.fill(false);
        // (Taken for nobody's until it is, and of a team to be coded.)
        self.parked.fill(true);
        self.team[..n].fill(UNCODED);
        self.monsters = monsters.to_vec();
        self.row_of = monsters.iter().enumerate().map(|(r, h)| (*h, r)).collect();
        self.count = n;
        self.generation += 1;
    }

    /// Whether the row's columns say this of its monster.
    #[inline]
    pub(crate) fn says(
        &self,
        row: usize,
        pos: [f64; 3],
        hidden: bool,
        disabled: bool,
        parked: bool,
        (dead, awake): (bool, bool),
    ) -> bool {
        self.pos[row] == pos
            && (self.dead[row], self.awake[row]) == (dead, awake)
            && (self.hidden[row], self.disabled[row], self.parked[row])
                == (hidden, disabled, parked)
    }

    /// Whether the row's monster is where, and on the side, the table has it.
    #[inline]
    pub(crate) fn has(&self, row: usize, pos: [f64; 3], parked: bool, side: u32) -> bool {
        self.pos[row] == pos && self.parked[row] == parked && self.side[row] == side
    }

    /// The row's `pos` as Python's `float32`.
    #[inline]
    pub(crate) fn pos32(&self, row: usize) -> [f32; 3] {
        self.pos[row].map(|v| v as f32)
    }

    /// The row's monster stands at `pos` now: whoever moves one says so here,
    /// so that who asks for the moved ones finds it among them.
    #[inline]
    pub fn put(&mut self, row: usize, pos: [f64; 3]) {
        if self.pos[row] != pos {
            self.pos[row] = pos;
            self.mark(row);
            // (Walked into a volume, or out of one: `gravity_select` asks.)
            self.gathered.push(row as u32);
        }
    }

    fn mark(&mut self, row: usize) {
        if !std::mem::replace(&mut self.is_moved[row], true) {
            self.moved.push(row as u32);
        }
    }

    /// Whether the row's monster was parked when it was last asked about.
    pub fn take_back(&mut self, row: usize) -> bool {
        std::mem::take(&mut self.is_back[row])
    }

    /// Out of the running world.
    pub fn is_parked(&self, row: usize) -> bool {
        self.parked[row]
    }

    /// Alive, there and switched on.
    #[inline]
    pub fn is_live(&self, row: usize) -> bool {
        !(self.parked[row] || self.dead[row] || self.hidden[row] || self.disabled[row])
    }

    /// The rows put somewhere else since this was last asked, in order.
    pub fn take_moved(&mut self, out: &mut Vec<u32>) {
        out.clear();
        out.append(&mut self.moved);
        for &row in &*out {
            self.is_moved[row as usize] = false;
        }
        out.sort_unstable();
    }

    /// The row's monster is `f`, there and so.
    fn write(&mut self, row: usize, f: &Fact) {
        self.dead[row] = f.dead;
        self.awake[row] = f.awake;
        self.triggered[row] = f.triggered;
        self.wake_on_sight[row] = f.wake_on_sight;
        self.can_hear[row] = f.can_hear;
        self.non_hostile[row] = f.non_hostile;
        self.speed[row] = f.speed;
        self.flying[row] = f.flying;
        self.mass[row] = if f.flying { FLYER_MASS } else { MONSTER_MASS };
        self.sprite_height[row] = f.sprite_height;
        self.side[row] = f.side;
    }

    /// The row has columns of its own this tick.
    #[inline]
    pub(crate) fn uses(&mut self, row: usize, mode: u8) {
        self.mode[row] = mode;
        self.used.push(row as u32);
    }

    /// The row is at rest from here on: what its columns of this tick say
    /// stands until it is gone over again.
    pub(crate) fn keeps(&mut self, row: usize) {
        self.kept[row] = true;
    }

    /// These rows are gone over this tick.
    pub(crate) fn goes_over(&mut self, rows: &[u32]) {
        for &row in rows {
            self.kept[row as usize] = false;
        }
    }

    /// The columns that are a tick's own, as they were before any had one.
    fn reset_used(&mut self) {
        let mut used = std::mem::take(&mut self.used);
        used.retain(|&row| {
            let row = row as usize;
            if self.kept[row] {
                return true;
            }
            self.target[row] = TARGET_NONE;
            self.dist_sq[row] = 0.0;
            self.ground_y[row] = f64::NAN;
            self.mode[row] = MODE_SKIPPED;
            self.ray_cast[row] = false;
            self.fired[row] = false;
            false
        });
        self.used = used;
        self.rays_cast = 0;
        self.python_rows = 0;
    }

    /// `gather_states(rows, states)`: the numeric AI state of `rows`.
    pub fn gather_states(&mut self, rows: &[usize], states: &[(f64, f64, bool, f64)]) {
        for (row, s) in rows.iter().zip(states) {
            self.shoot_timer[*row] = s.0;
            self.anim_timer[*row] = s.1;
            self.in_sight[*row] = s.2;
            self.vel_y[*row] = s.3;
        }
    }

    /// The per-tick columns of every row (for snapshots and fixtures).
    pub fn snapshot_row(&self, row: usize) -> TableRow {
        TableRow {
            pos: self.pos[row],
            team: self.team[row],
            awake: self.awake[row],
            dead: self.dead[row],
            in_sight: self.in_sight[row],
            target: self.target[row],
            target_pos: self.target_pos[row],
            dist_sq: self.dist_sq[row],
            ground_y: self.ground_y[row],
            shoot_timer: self.shoot_timer[row],
            anim_timer: self.anim_timer[row],
            vel_y: self.vel_y[row],
            mode: self.mode[row],
            ray_cast: self.ray_cast[row],
            fired: self.fired[row],
        }
    }
}

/// One row's columns, comparable (NaN-aware via bits where it matters).
#[derive(Clone, Copy, Debug)]
pub struct TableRow {
    pub pos: [f64; 3],
    pub team: i32,
    pub awake: bool,
    pub dead: bool,
    pub in_sight: bool,
    pub target: i32,
    pub target_pos: [f32; 3],
    pub dist_sq: f32,
    pub ground_y: f64,
    pub shoot_timer: f64,
    pub anim_timer: f64,
    pub vel_y: f64,
    pub mode: u8,
    pub ray_cast: bool,
    pub fired: bool,
}

impl PartialEq for TableRow {
    fn eq(&self, o: &Self) -> bool {
        let f = |a: f64, b: f64| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan());
        self.pos.iter().zip(&o.pos).all(|(a, b)| f(*a, *b))
            && self.team == o.team
            && self.awake == o.awake
            && self.dead == o.dead
            && self.in_sight == o.in_sight
            && self.target == o.target
            && self
                .target_pos
                .iter()
                .zip(&o.target_pos)
                .all(|(a, b)| a.to_bits() == b.to_bits())
            && self.dist_sq.to_bits() == o.dist_sq.to_bits()
            && f(self.ground_y, o.ground_y)
            && f(self.shoot_timer, o.shoot_timer)
            && f(self.anim_timer, o.anim_timer)
            && f(self.vel_y, o.vel_y)
            && self.mode == o.mode
            && self.ray_cast == o.ray_cast
            && self.fired == o.fired
    }
}

impl MonsterAi {
    /// The row of `monster`, if the pass at hand is about it. A parked one has
    /// a row, but Python's table, and what it says of who is in it, has not:
    /// but for the step after it was parked, which tidies it up.
    pub(crate) fn tabled(&self, monster: Handle) -> Option<usize> {
        let row = *self.table.row_of.get(&monster)?;
        (!self.table.parked[row] || self.pace.steps_now(row)).then_some(row)
    }

    /// Whether it is of others than those that are not parked now.
    pub(crate) fn is_of_others(&self) -> bool {
        self.pace.others > self.table.gathered_in
    }

    /// `gather(monsters)`: the rows whose monsters have changed since the last
    /// one are written, and no row has columns of this tick yet.
    pub fn gather(&mut self, world: &mut World) {
        self.sync(world);
        let mut teams_same = true;
        while let Some(row) = self.roll.pop(Queue::Table) {
            let things = &world.things;
            let Some(r) = things.row(self.table.monsters[row]) else {
                continue;
            };
            let t = &mut self.table;
            t.put(row, things.pos[r].to_array());
            t.gathered.push(row as u32);
            t.hidden[row] = things.hidden(r);
            t.disabled[row] = things.disabled(r);
            if std::mem::replace(&mut t.parked[row], self.roll.parked[row]) && !t.parked[row] {
                t.is_back[row] = true;
                t.mark(row);
            }
            let side = t.side[row];
            t.write(row, self.roll.fact(row));
            teams_same &= t.side[row] == side && t.team[row] != UNCODED;
        }
        self.roll.empty(Queue::Displaced);
        let t = &mut self.table;
        t.rows_read = t.count;
        t.gathered_in = self.pace.next;
        t.reset_used();
        if !teams_same {
            self.code_teams();
        }
        #[cfg(debug_assertions)]
        fio_prof::tally::aside(|| self.check_table(world));
    }

    /// Team codes in order of first appearance: one monster in another team
    /// can change them all.
    fn code_teams(&mut self) {
        let t = &mut self.table;
        let mut codes: HashMap<u32, i32> = HashMap::default();
        t.team_names.clear();
        for row in 0..t.count {
            let side = t.side[row];
            let next = codes.len() as i32;
            t.team[row] = match side {
                NO_SIDE => -1,
                side => *codes.entry(side).or_insert_with(|| {
                    t.team_names.push(self.roll.name_of(side));
                    next
                }),
            };
        }
    }

    /// The table against the monsters, a few rows at a time.
    #[cfg(debug_assertions)]
    fn check_table(&mut self, world: &World) {
        const AT_A_TIME: usize = 64;
        let n = self.table.count;
        let from = self.checked;
        let rows = (0..n.min(AT_A_TIME)).map(move |i| (from + i) % n);
        self.check_roll(world, rows.clone());
        for row in rows {
            let (t, things) = (&self.table, &world.things);
            let Some(r) = things.row(t.monsters[row]) else {
                continue; // (gone in the midst of a step)
            };
            let f = self.roll.fact(row);
            let [pos, hidden, disabled, parked] = [
                t.pos[row] == things.pos[r].to_array(),
                t.hidden[row] == things.hidden(r),
                t.disabled[row] == things.disabled(r),
                t.parked[row] == self.roll.parked[row],
            ];
            assert!(pos && hidden && disabled && parked, "a row not gathered");
            assert!(
                (t.dead[row], t.awake[row], t.side[row]) == (f.dead, f.awake, f.side),
                "a row not gathered"
            );
        }
        self.checked = if n == 0 { 0 } else { (from + AT_A_TIME) % n };
    }

    /// The first monster row a shot from row `shooter` at `ray_end` passes
    /// through (radius 80 on the middle of the body), or `None`. Where they
    /// stand is the table's to say, and whether they are alive the World's.
    pub(crate) fn crossfire(
        &mut self,
        world: &mut World,
        shooter: usize,
        start: [f64; 3],
        end: [f64; 3],
    ) -> Option<usize> {
        const RADIUS: f64 = 80.0;
        let mut d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
        // `direction @ direction`: a three-term dot product.
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if length < 1.0 || self.table.count == 0 {
            return None;
        }
        for v in &mut d {
            *v /= length;
        }
        self.sync(world);
        let (t, roll) = (&self.table, &self.roll);
        let mut best: Option<(f64, usize)> = None;
        let mut meet = |row: usize| {
            let own = t.side[shooter] != NO_SIDE && t.side[row] == t.side[shooter];
            if own || row == shooter || t.parked[row] {
                return;
            }
            let c = t.pos[row];
            let oc = [
                start[0] - c[0],
                start[1] - (c[1] + MONSTER_BODY_RISE * t.sprite_height[row]),
                start[2] - c[2],
            ];
            let b = 2.0 * (oc[0] * d[0] + oc[1] * d[1] + oc[2] * d[2]);
            let cc = (oc[0] * oc[0] + oc[1] * oc[1] + oc[2] * oc[2]) - RADIUS * RADIUS;
            let disc = b * b - 4.0 * cc;
            if !(disc >= 0.0) {
                return;
            }
            let at = (-b - disc.sqrt()) * 0.5;
            // (The first of those as near.)
            let nearer = best.is_none_or(|best| (at, row) < best);
            if at > 0.0 && at < length && nearer {
                best = Some((at, row));
            }
        };
        let pad = RADIUS + 1.0;
        let lo = [0, 2].map(|a| start[a].min(end[a]) - pad);
        let hi = [0, 2].map(|a| start[a].max(end[a]) + pad);
        roll.living.each(lo, hi, |h| {
            let row = h.row as usize;
            if !h.hidden && !roll.is_queued(Queue::Displaced, row) {
                meet(row);
            }
        });
        // Those that are not where the table has them.
        for &row in roll.waiting(Queue::Displaced) {
            if roll.living.get(row as usize).is_some_and(|h| !h.hidden) {
                meet(row as usize);
            }
        }
        best.map(|(_, row)| row)
    }
}

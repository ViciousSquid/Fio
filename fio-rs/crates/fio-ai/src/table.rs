//! `engine/monster_table.py`: the dense monster projection the AI computes
//! over, as columns.
//!
//! Monsters stay authoritative (their `World` rows): positions and flags are
//! gathered at the start of a tick, one column at a time, and results are
//! scattered back. Rows are monsters in `monster_things` order (thing
//! order), so "first in order" means the same monster everywhere.
//!
//! Ported: every column (the gravity-volume ones, `g_*`, as one
//! [`GRow`] per row, written by `crate::gravity`), `gather`,
//! `gather_states`, `_reconcile` (which carries a monster's `g_*` row to its
//! new row) and `crossfire` (both its scalar walk below
//! [`MonsterTable::CROSSFIRE_NUMPY_MIN`] rows and the NumPy row query
//! above, with the scalar walk's fall-backs to the NumPy arithmetic).

use fio_world::fasthash::FastMap as HashMap;

use fio_json::{Map, Value};
use fio_world::{Handle, World};

use crate::constants::{monster_mass, MONSTER_BODY_RISE};
use crate::props::{pace_of, py_float, truthy, Side, SPEED_SCALE, TEAM_PLAYER};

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

/// The record's `revision` a reader may go by; `None` when the record is away
/// and something else stands in for it.
pub(crate) fn revision_of(world: &World, r: usize) -> Option<u32> {
    let t = &world.things;
    (!t.is_away(r)).then(|| t.revision[r])
}

pub const TARGET_NONE: i32 = -2;
pub const TARGET_PLAYER: i32 = -1;

/// The dense columns over the live monster list.
#[derive(Clone, Debug, Default)]
pub struct MonsterTable {
    pub count: usize,
    pub generation: u64,
    pub monsters: Vec<Handle>,
    pub row_of: HashMap<Handle, usize>,
    /// `properties['id'] -> row`.
    pub slot_of_id: HashMap<String, usize>,
    pub team_names: Vec<String>,
    /// The code of the player's own team, if a monster is of it.
    ally_code: Option<i32>,
    pub rows_read: usize,
    pub rays_cast: usize,
    pub python_rows: usize,
    /// `'dense'`, or why the per-monster path ran.
    pub path: String,
    /// Who crossfire may hit this tick (read on the first shot of a tick).
    live: Option<Vec<bool>>,

    /// Each row's record as it was read into the columns below: its
    /// revision, or `None` when it has to be read again.
    read: Vec<Option<u32>>,

    pub pos: Vec<[f64; 3]>,
    pub team: Vec<i32>,
    pub hidden: Vec<bool>,
    pub disabled: Vec<bool>,
    pub dead: Vec<bool>,
    pub awake: Vec<bool>,
    pub triggered: Vec<bool>,
    pub wake_on_sight: Vec<bool>,
    pub can_hear: Vec<bool>,
    pub non_hostile: Vec<bool>,
    /// Counts its shots or fetches pickups: ticked on its own, not in the
    /// batch (`crate::supplies`).
    pub supplied: Vec<bool>,
    /// Nothing sets its tick apart: no `_kill`, `target_name`, `non_hostile`
    /// or `_aggro_target`.
    pub(crate) plain: Vec<bool>,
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
    /// The `g_*` columns (see [`GRow`]).
    pub g: Vec<GRow>,
}

impl MonsterTable {
    /// Below this population crossfire is a scalar walk.
    pub const CROSSFIRE_NUMPY_MIN: usize = 32;

    pub fn new() -> Self {
        MonsterTable {
            path: "not run".into(),
            ..Default::default()
        }
    }

    fn resize(&mut self, n: usize) {
        if n <= self.pos.len() {
            return;
        }
        let cap = n.max(16).max(self.pos.len() * 2);
        self.pos.resize(cap, [0.0; 3]);
        self.team.resize(cap, -1);
        self.hidden.resize(cap, false);
        self.disabled.resize(cap, false);
        self.dead.resize(cap, false);
        self.awake.resize(cap, false);
        self.triggered.resize(cap, false);
        self.wake_on_sight.resize(cap, true);
        self.can_hear.resize(cap, false);
        self.non_hostile.resize(cap, false);
        self.supplied.resize(cap, false);
        self.plain.resize(cap, false);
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
        self.g.resize(cap, GRow::default());
    }

    fn reconcile(&mut self, world: &World, monsters: &[Handle]) {
        let n = monsters.len();
        let old_count = self.monsters.len();
        self.resize(n);
        if old_count > 0 {
            // The columns a monster keeps across ticks (the `g_` ones) follow
            // it to its new row; every other row's are filled afresh.
            let kept: Vec<Option<GRow>> = monsters
                .iter()
                .map(|h| {
                    self.row_of
                        .get(h)
                        .filter(|&&old| old < old_count && self.monsters[old] == *h)
                        .map(|&old| self.g[old])
                })
                .collect();
            let end = n.max(old_count);
            self.g[..end].fill(GRow::default());
            for (row, g) in kept.into_iter().enumerate() {
                if let Some(g) = g {
                    self.g[row] = g;
                }
            }
        }
        self.monsters = monsters.to_vec();
        self.row_of = monsters.iter().enumerate().map(|(r, h)| (*h, r)).collect();
        self.slot_of_id.clear();
        for (row, h) in monsters.iter().enumerate() {
            if let Some(r) = world.things.row(*h) {
                let p = &world.things.props[r];
                self.mass[row] = monster_mass(p);
                if let Some(Value::Str(id)) = p.get("id") {
                    if !id.is_empty() {
                        self.slot_of_id.insert(id.clone(), row);
                    }
                }
            }
        }
        self.count = n;
        self.read.clear();
        self.read.resize(n, None);
        self.generation += 1;
    }

    /// Read this tick's positions and flags from the live monsters, and
    /// reset the per-tick columns. A record not written since it was last
    /// read is not read again.
    pub fn gather(&mut self, world: &World, monsters: &[Handle]) {
        if monsters.len() != self.count || monsters != &self.monsters[..] {
            self.reconcile(world, monsters);
        }
        let n = self.count;
        self.rows_read = n;
        if n == 0 {
            return;
        }
        // Team codes in order of first appearance: one monster in another
        // team can change them all.
        if !self.read_rows(world, false) {
            self.read_rows(world, true);
        }
        for row in 0..n {
            self.target[row] = TARGET_NONE;
            self.dist_sq[row] = 0.0;
            self.ground_y[row] = f64::NAN;
            self.mode[row] = MODE_SKIPPED;
            self.ray_cast[row] = false;
            self.fired[row] = false;
        }
        self.rays_cast = 0;
        self.python_rows = 0;
        self.live = None;
    }

    /// Read the rows whose records were written since, or `all` of them, with
    /// new team codes. False when a team is not what its code says: then all
    /// have to be.
    fn read_rows(&mut self, world: &World, all: bool) -> bool {
        // (A handful of teams, so a scan beats hashing, and allocates only a
        // new team's name.)
        let mut names: Vec<String> = Vec::new();
        for row in 0..self.count {
            let Some(r) = world.things.row(self.monsters[row]) else {
                continue;
            };
            self.pos[row] = world.things.pos[r].to_array();
            let revision = revision_of(world, r);
            if !all && self.is_read(row, revision) {
                #[cfg(debug_assertions)]
                self.check_read(row, &world.things.props[r]);
                continue;
            }
            self.read[row] = revision;
            let f = Fields::of(&world.things.props[r]);
            let t = |v: Option<&Value>| v.is_some_and(Value::truthy);
            self.hidden[row] = t(f.hidden);
            self.disabled[row] = t(f.disabled);
            self.dead[row] = t(f.dead);
            self.awake[row] = t(f.awake);
            self.triggered[row] = t(f.triggered);
            self.wake_on_sight[row] = f.wake_on_sight.map_or(true, Value::truthy);
            self.can_hear[row] = t(f.can_hear);
            self.non_hostile[row] = t(f.non_hostile);
            self.supplied[row] = f.supplied;
            self.plain[row] = !(f.set_apart || self.non_hostile[row]);
            self.speed[row] = f.speed.map_or(1.0, pace_of);
            // `monster_type(p) == "flying"`.
            self.flying[row] = matches!(f.monster_type, Some(Value::Str(s)) if &**s == "flying");
            self.sprite_height[row] = f.sprite_height.and_then(py_float).unwrap_or(128.0);
            let team = match f.team {
                Some(Value::Str(name)) if !name.is_empty() => Some(&**name),
                _ => None,
            };
            if !all {
                let code = usize::try_from(self.team[row]).ok();
                if code.map(|c| self.team_names[c].as_str()) != team {
                    return false;
                }
                continue;
            }
            self.team[row] = team.map_or(-1, |name| {
                let known = names.iter().position(|x| x == name);
                known.unwrap_or_else(|| {
                    names.push(name.to_string());
                    names.len() - 1
                }) as i32
            });
        }
        if all {
            let ally = names.iter().position(|n| n == TEAM_PLAYER);
            self.ally_code = ally.map(|i| i as i32);
            self.team_names = names;
        }
        true
    }

    /// Whether the row's columns are its record's, whose revision this is.
    pub(crate) fn is_read(&self, row: usize, revision: Option<u32>) -> bool {
        revision.is_some() && self.read[row] == revision
    }

    /// A record whose revision has not moved says what it said.
    #[cfg(debug_assertions)]
    fn check_read(&self, row: usize, p: &Map) {
        let flags = [
            (self.hidden[row], truthy(p, "hidden")),
            (self.dead[row], truthy(p, "dead")),
            (self.disabled[row], truthy(p, "disabled")),
            (self.awake[row], truthy(p, "awake")),
            (self.speed[row] != 1.0, crate::props::pace(p) != 1.0),
        ];
        let team = usize::try_from(self.team[row]).ok();
        assert!(
            flags.iter().all(|(have, is)| have == is)
                && team.map(|c| self.team_names[c].as_str()) == crate::props::team(p),
            "a write to a monster that was not committed"
        );
    }

    /// The side the row's monster is on.
    pub fn side(&self, row: usize) -> Side<i32> {
        match self.team[row] {
            -1 => Side::None,
            code if self.ally_code == Some(code) => Side::Player,
            code => Side::Team(code),
        }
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

    fn live_of(world: &World, h: Handle) -> bool {
        match world.things.row(h) {
            Some(r) => {
                let p = &world.things.props[r];
                !(truthy(p, "dead") || truthy(p, "hidden"))
            }
            None => false,
        }
    }

    fn ensure_live(&mut self, world: &World) {
        if self.live.is_none() {
            self.live = Some(
                self.monsters[..self.count]
                    .iter()
                    .map(|h| Self::live_of(world, *h))
                    .collect(),
            );
        }
    }

    /// The first monster row a shot from row `shooter` at `ray_end` passes
    /// through (radius 80 on the middle of the body), or `None`.
    pub fn crossfire(
        &mut self,
        world: &World,
        shooter: usize,
        ray_start: [f64; 3],
        ray_end: [f64; 3],
    ) -> Option<usize> {
        let radius = 80.0;
        let n = self.count;
        if n < Self::CROSSFIRE_NUMPY_MIN {
            let (s, e) = (ray_start, ray_end);
            let (dx, dy, dz) = (e[0] - s[0], e[1] - s[1], e[2] - s[2]);
            let length = (dx * dx + dy * dy + dz * dz).sqrt();
            if !length.is_finite() || (length - 1.0).abs() <= 1e-12 {
                return self.crossfire_numpy_ray(world, shooter, s, e, radius);
            }
            if length < 1.0 || n == 0 {
                return None;
            }
            let dir = [dx / length, dy / length, dz / length];
            self.ensure_live(world);
            return self.crossfire_scalar(world, shooter, s, dir, length, radius, e);
        }
        self.crossfire_numpy_ray(world, shooter, ray_start, ray_end, radius)
    }

    fn crossfire_numpy_ray(
        &mut self,
        world: &World,
        shooter: usize,
        start: [f64; 3],
        end: [f64; 3],
        radius: f64,
    ) -> Option<usize> {
        let n = self.count;
        let mut d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
        // `direction @ direction`: a three-term dot product.
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if length < 1.0 || n == 0 {
            return None;
        }
        for v in &mut d {
            *v /= length;
        }
        self.ensure_live(world);
        self.crossfire_numpy(world, shooter, start, d, length, radius)
    }

    #[allow(clippy::too_many_arguments)]
    fn crossfire_scalar(
        &mut self,
        world: &World,
        shooter: usize,
        start: [f64; 3],
        dir: [f64; 3],
        length: f64,
        radius: f64,
        ray_end: [f64; 3],
    ) -> Option<usize> {
        let [sx, sy, sz] = start;
        let [dx, dy, dz] = dir;
        let shooter_team = self.team[shooter];
        let radius_sq = radius * radius;
        let mut best = length;
        let mut best_edge = 0.0;
        let mut victim: Option<usize> = None;
        let mut best_offset: Option<(f64, f64, f64)> = None;
        let mut hits: Vec<(f64, usize, f64)> = Vec::new();
        for row in 0..self.count {
            let live = self.live.as_ref().unwrap()[row];
            if !live || row == shooter {
                continue;
            }
            if shooter_team >= 0 && self.team[row] == shooter_team {
                continue;
            }
            let [x, y, z] = self.pos[row];
            let y = y + MONSTER_BODY_RISE * self.sprite_height[row];
            let (x, y, z) = (sx - x, sy - y, sz - z);
            let b = 2.0 * (x * dx + y * dy + z * dz);
            let c = (x * x + y * y + z * z) - radius_sq;
            let disc = b * b - 4.0 * c;
            if disc.abs() <= 1e-12 * (b * b + (4.0 * c).abs()) {
                return self.crossfire_numpy_ray(world, shooter, start, ray_end, radius);
            }
            if disc < 0.0 {
                continue;
            }
            let t = (-b - disc.sqrt()) / 2.0;
            let edge = 1e-12 * 1.0f64.max(length).max(b.abs());
            if t.abs() <= edge || (t - length).abs() <= edge {
                return self.crossfire_numpy_ray(world, shooter, start, ray_end, radius);
            }
            if !(0.0 < t && t < length) {
                continue;
            }
            if victim.is_some()
                && (t - best).abs() <= edge.max(best_edge)
                && Some((x, y, z)) != best_offset
            {
                return self.crossfire_numpy_ray(world, shooter, start, ray_end, radius);
            }
            hits.push((t, row, edge));
            if t < best {
                best = t;
                victim = Some(row);
                best_edge = edge;
                best_offset = Some((x, y, z));
            }
        }
        let victim = victim?;
        if Self::live_of(world, self.monsters[victim]) {
            return Some(victim);
        }
        // Python sorts the (t, row, edge) tuples.
        hits.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(a.1.cmp(&b.1))
                .then(a.2.total_cmp(&b.2))
        });
        for w in hits.windows(2) {
            let ((ta, ra, ea), (tb, rb, eb)) = (w[0], w[1]);
            if tb - ta <= ea.max(eb) && self.pos[ra] != self.pos[rb] {
                return self.crossfire_numpy_ray(world, shooter, start, ray_end, radius);
            }
        }
        for (_, row, _) in hits {
            if !Self::live_of(world, self.monsters[row]) {
                self.live.as_mut().unwrap()[row] = false;
                continue;
            }
            return Some(row);
        }
        None
    }

    fn crossfire_numpy(
        &mut self,
        world: &World,
        shooter: usize,
        start: [f64; 3],
        dir: [f64; 3],
        length: f64,
        radius: f64,
    ) -> Option<usize> {
        let n = self.count;
        let live = self.live.as_ref().unwrap();
        let shooter_team = self.team[shooter];
        let rows: Vec<usize> = (0..n)
            .filter(|&r| {
                live[r] && r != shooter && !(shooter_team >= 0 && self.team[r] == shooter_team)
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        let mut t = vec![f64::INFINITY; rows.len()];
        let mut valid = vec![false; rows.len()];
        for (i, &r) in rows.iter().enumerate() {
            let c = self.pos[r];
            let oc = [
                start[0] - c[0],
                start[1] - (c[1] + MONSTER_BODY_RISE * self.sprite_height[r]),
                start[2] - c[2],
            ];
            let b = 2.0 * (oc[0] * dir[0] + oc[1] * dir[1] + oc[2] * dir[2]);
            let cc = (oc[0] * oc[0] + oc[1] * oc[1] + oc[2] * oc[2]) - radius * radius;
            let disc = b * b - 4.0 * cc;
            if disc >= 0.0 {
                let ti = (-b - disc.sqrt()) * 0.5;
                if ti > 0.0 && ti < length {
                    valid[i] = true;
                    t[i] = ti;
                }
            }
        }
        // argmin: the first smallest.
        let mut nearest = 0;
        for i in 1..t.len() {
            if t[i] < t[nearest] {
                nearest = i;
            }
        }
        if !valid[nearest] {
            return None;
        }
        let row = rows[nearest];
        if Self::live_of(world, self.monsters[row]) {
            return Some(row);
        }
        self.live.as_mut().unwrap()[row] = false;
        valid[nearest] = false;
        let mut entered: Vec<usize> = (0..rows.len()).filter(|&i| valid[i]).collect();
        entered.sort_by(|&a, &b| t[a].total_cmp(&t[b]).then(rows[a].cmp(&rows[b])));
        for i in entered {
            let row = rows[i];
            if !Self::live_of(world, self.monsters[row]) {
                self.live.as_mut().unwrap()[row] = false;
                continue;
            }
            return Some(row);
        }
        None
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

/// The fields `gather` reads from a monster's record, found in one pass.
#[derive(Default)]
struct Fields<'a> {
    supplied: bool,
    set_apart: bool,
    speed: Option<&'a Value>,
    hidden: Option<&'a Value>,
    disabled: Option<&'a Value>,
    dead: Option<&'a Value>,
    awake: Option<&'a Value>,
    triggered: Option<&'a Value>,
    wake_on_sight: Option<&'a Value>,
    can_hear: Option<&'a Value>,
    non_hostile: Option<&'a Value>,
    monster_type: Option<&'a Value>,
    sprite_height: Option<&'a Value>,
    team: Option<&'a Value>,
}

impl<'a> Fields<'a> {
    /// One pass over the record: each key is matched once (keys are unique),
    /// where a `get` per field would scan the record ten times.
    fn of(p: &'a Map) -> Fields<'a> {
        let mut f = Fields::default();
        for (k, v) in p.entries() {
            match k.as_str() {
                "hidden" => f.hidden = Some(v),
                "disabled" => f.disabled = Some(v),
                "dead" => f.dead = Some(v),
                "awake" => f.awake = Some(v),
                "triggered" => f.triggered = Some(v),
                "wake_on_sight" => f.wake_on_sight = Some(v),
                "can_hear" => f.can_hear = Some(v),
                "non_hostile" => f.non_hostile = Some(v),
                "limited_ammo" | "seeks_pickups" | "uses_weapons" => f.supplied |= v.truthy(),
                "_kill" => f.set_apart |= v.truthy(),
                "target_name" | "_aggro_target" => f.set_apart |= !matches!(v, Value::Null),
                SPEED_SCALE => f.speed = Some(v),
                "monster_type" => f.monster_type = Some(v),
                "sprite_height" => f.sprite_height = Some(v),
                "team" => f.team = Some(v),
                _ => {}
            }
        }
        f
    }
}

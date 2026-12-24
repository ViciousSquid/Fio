//! `engine/monster_ai.py::MonsterAI`: every monster's tick.
//!
//! [`MonsterAi::update`] is `MonsterAI.update(delta)`: the dense pass
//! (`_update_dense`, `_fall_dead`, `_chase` and the `_chase_stuck_*`
//! helpers) over [`MonsterTable`], the per-monster reference path
//! (`_update_monster`) for irregular rows and the `notarget` cheat, shots
//! (`_monster_attack`, crossfire, infighting), the nearest-enemy batch and
//! knockback. Patrol is in [`crate::patrol`], perception in
//! [`crate::alert`], doors in [`crate::doors`].
//!
//! Arithmetic follows the Python to the bit: PyGLM vectors are `f32`
//! ([`fio_math::Vec3`]), NumPy float32 columns are `f32` component
//! arithmetic in NumPy's evaluation order, everything else is `f64`.
//!
//! Monsters under a gravity volume's gravity (`engine.monster_gravity`,
//! [`crate::gravity`]) sit the dense pass out and run the per-monster tick
//! with `gravity.current` naming their row (`_update_with_gravity`).
//!
//! What monsters do with open portal pairs is in [`crate::portals`], over
//! [`crate::portal_sight`].
//!
//! Not ported (a session without them takes exactly the code paths here):
//! the Big World overhead rectangle (`_view_rect() is None`) and the F7
//! debug view (`monster_debug_active` false).

use fio_math::det;
use fio_world::fasthash::{FastMap as HashMap, FastSet as HashSet};

use fio_geometry::kinds::PASS_MONSTERS;
use fio_json::{Map, Value};
use fio_math::{DVec3, Vec3};
use fio_physics::SpatialGrid;
use fio_world::{Handle, World};

use crate::blow::{lands, Blow};
use crate::constants::*;
use crate::debug::name_of;
use crate::facing::face_direction;
use crate::host::{MonsterHost, PlayerView, ProjectileSpawn, MONSTER_KIND};
use crate::portal_sight::PortalSight;
use crate::portals::{mouth_clear, ShotLegs, Wall};
use crate::projectile::{owner_handle, owner_key};
use crate::props::{
    get_f64_or, hostile, hunts_player, monster_type, py_eq, py_int, side, team, truthy, truthy_or,
    Side, Whom,
};
use crate::state::{MonsterState, StuckRec};
use crate::table::{
    MonsterTable, MODE_ASLEEP, MODE_CHASE, MODE_DEAD, MODE_SCALAR, MODE_SEARCH, MODE_WAITING,
    TARGET_NONE, TARGET_PLAYER,
};
use crate::terrain;

/// `MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE`.
const SIGHT_SQ: f64 = MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE;
/// `MONSTER_STOP_DISTANCE * MONSTER_STOP_DISTANCE`.
const STOP_SQ: f64 = MONSTER_STOP_DISTANCE * MONSTER_STOP_DISTANCE;

/// `MonsterAI.KNOCKBACK_DRAG` and friends.
pub const KNOCKBACK_DRAG: f64 = 6.0;
pub const KNOCKBACK_MIN_SPEED: f64 = 8.0;
pub const KNOCKBACK_MAX_STEPS: i64 = 16;

const NEAREST_MONOLITHIC_SMALL_COUNT: usize = 64;
const NEAREST_MONOLITHIC_MIN_TEAMS: usize = 8;
const NEAREST_MONOLITHIC_TEAM_RATIO: f64 = 0.25;
const NEAREST_MONOLITHIC_MAX_COUNT: usize = 1024;

/// What one AI tick works on: the world, the session's collision grid, the
/// simulation around it and the player as this tick sees it.
pub struct Cx<'a> {
    pub world: &'a mut World,
    pub grid: &'a SpatialGrid,
    pub host: &'a mut dyn MonsterHost,
    /// The player: with several, whoever the monster at hand is after
    /// ([`Cx::attend`]).
    pub player: PlayerView,
    /// Everyone, in the session's order, when there are several (else
    /// empty: `player` is all there is).
    pub players: Vec<PlayerView>,
    /// `world_gravity(physics_world)`: signed, negative is down.
    pub gravity: f64,
}

impl Cx<'_> {
    /// `player` is `players[place]` from now on, for the host too.
    fn attend(&mut self, place: usize) {
        if self.player.id != self.players[place].id {
            self.player = self.players[place];
            self.host.act_as_player(self.player.id);
        }
    }

    /// Whether any player a monster may go for is within `range` of `at`.
    pub(crate) fn player_within(&self, at: [f64; 3], range: f64) -> bool {
        let near = |p: &PlayerView| {
            let pp = p.pos64();
            !p.notarget
                && (at[0] - pp[0]) * (at[0] - pp[0])
                    + (at[1] - pp[1]) * (at[1] - pp[1])
                    + (at[2] - pp[2]) * (at[2] - pp[2])
                    <= range * range
        };
        match &self.players[..] {
            [] => near(&self.player),
            all => all.iter().any(|p| !p.dead && near(p)),
        }
    }
}

/// How much nearer another player has to be for a monster to leave the one
/// it is after.
const QUARRY_MARGIN: f64 = 0.8;
/// A monster looks about for a better one every so many ticks (at once when
/// the one it is after dies or is `notarget`).
const QUARRY_TICKS: u64 = 8;

static EMPTY: std::sync::OnceLock<Map> = std::sync::OnceLock::new();

/// `thing.properties` (an empty bag for a monster that is gone).
#[inline]
pub(crate) fn props(world: &World, h: Handle) -> &Map {
    match world.things.row(h) {
        Some(r) => &world.things.props[r],
        None => EMPTY.get_or_init(Map::new),
    }
}

/// `thing.pos` as its Python floats.
#[inline]
pub(crate) fn pos64(world: &World, h: Handle) -> [f64; 3] {
    world
        .things
        .row(h)
        .map_or([0.0; 3], |r| world.things.pos[r].to_array())
}

/// `glm.vec3(thing.pos)`.
#[inline]
pub(crate) fn pos32(world: &World, h: Handle) -> Vec3 {
    let p = pos64(world, h);
    Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}

/// `thing.pos = [x, y, z]`.
#[inline]
pub(crate) fn set_pos(world: &mut World, h: Handle, p: [f64; 3]) {
    world.set_thing_pos(h, DVec3::new(p[0], p[1], p[2]));
}

/// `thing.pos = [v.x, v.y, v.z]` from a PyGLM vector.
#[inline]
pub(crate) fn set_pos_v(world: &mut World, h: Handle, v: Vec3) {
    set_pos(world, h, [v.x as f64, v.y as f64, v.z as f64]);
}

/// `_set_render_flag(thing, key, value)`: written only when it changes.
pub(crate) fn set_render_flag(world: &mut World, h: Handle, key: &str, value: Value) {
    if !py_eq(props(world, h).get(key), &value) {
        world.set_thing_property(h, key, value);
    }
}

/// `thing.properties.pop(key, None)`.
#[inline]
pub(crate) fn pop_prop(world: &mut World, h: Handle, key: &str) -> Option<Value> {
    if props(world, h).contains_key(key) {
        world.remove_thing_property(h, key)
    } else {
        None
    }
}

/// `glm.vec3(x, y, z)` from Python floats.
#[inline]
pub(crate) fn v3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32)
}

/// `glm.length(v)`.
#[inline]
pub(crate) fn glen(v: Vec3) -> f32 {
    ((v.x * v.x + v.y * v.y) + v.z * v.z).sqrt()
}

/// `glm.dot(a, b)`.
#[inline]
pub(crate) fn gdot(a: Vec3, b: Vec3) -> f32 {
    (a.x * b.x + a.y * b.y) + a.z * b.z
}

/// `_flatten_to_ground(direction)`.
pub(crate) fn flatten_to_ground(d: Vec3) -> Option<Vec3> {
    let flat = Vec3::new(d.x, 0.0, d.z);
    let length = glen(flat);
    if (length as f64) < 1e-6 {
        return None;
    }
    Some(flat / length)
}

/// `_ground_vector(to, from)` (no gravity volume: the XZ plane).
#[inline]
pub(crate) fn ground_vector(to: Vec3, from: Vec3) -> Vec3 {
    Vec3::new(to.x - from.x, 0.0, to.z - from.z)
}

/// Scratch columns of the dense chase, kept between ticks.
#[derive(Debug, Default)]
struct Scratch {
    x: Vec<f64>,
    y: Vec<f64>,
    z: Vec<f64>,
}

/// One nearest-enemy signature entry (`_enemy_runtime_signature`).
/// What the nearest-enemy answer depends on, per monster: handle, dead,
/// hidden, team and position. Teams are codes into `teams` in order of
/// first appearance, so two signatures are equal exactly when every row's
/// team string is.
#[derive(Clone, Debug, Default, PartialEq)]
struct Signature {
    rows: Vec<(Handle, bool, bool, i32, [f64; 3])>,
    teams: Vec<String>,
}

/// The monster AI of one session.
#[derive(Debug, Default)]
pub struct MonsterAi {
    /// `monster_states`.
    pub states: HashMap<Handle, MonsterState>,
    pub table: MonsterTable,
    sight_changed: Vec<bool>,
    // -- nearest-enemy batch --
    enemy_answered: Vec<bool>,
    enemy_nearest: Option<Vec<i32>>,
    enemy_range: f64,
    enemy_ready: bool,
    enemy_signature: Option<Signature>,
    /// This tick's monsters: `world_runtime.monster_things` without the
    /// parked ones.
    pub(crate) tick_monsters: Vec<Handle>,
    /// Which of them step, and for how long (`crate::pace`).
    pub(crate) pace: crate::pace::Pace,
    /// Every monster that is not parked steps every time, whatever its tier:
    /// for the tests that compare with Python, whose monsters do.
    pub same_pace: bool,
    /// With several players: the one each monster is after, by id.
    quarry: HashMap<Handle, u32>,
    /// `_knockback`: monster, vx, vz (insertion order).
    pub(crate) knockback: Vec<(Handle, f64, f64)>,
    /// `_chase_stuck` (insertion order).
    pub(crate) chase_stuck: Vec<(Handle, StuckRec)>,
    pub flyer_floor_checks: u64,
    /// `_path_nodes()`'s cache: (thing count, the PathNodes).
    pub(crate) path_nodes: Option<(usize, Vec<Handle>)>,
    pub path_node_scans: u64,
    pub(crate) alerts: crate::alert::Alerts,
    pub(crate) doors: crate::doors::Doors,
    /// `gravity`: the monsters in gravity volumes (`engine.monster_gravity`).
    pub gravity: crate::gravity::MonsterGravity,
    scratch: Scratch,
    // -- portals (`crate::portals`) --
    /// `_portal_sight`: the open pairs (empty: Python's `None`).
    pub portal_sight: PortalSight,
    /// `_portal_via_rows`: the table's `portal_via` holds pairs.
    portal_via_rows: bool,
    /// `_portal_sides`: how far in front of each open entrance (by its
    /// handle) the monsters near it stood last tick.
    pub(crate) portal_sides: HashMap<(Handle, Handle), f64>,
    /// The next tick's `portal_sides`, its storage reused.
    pub(crate) portal_sides_next: HashMap<(Handle, Handle), f64>,
    /// `_portal_goals`: the monsters walking through a pair for a PathNode.
    pub(crate) portal_goals: HashSet<Handle>,
    pub portal_route_checks: u64,
    /// `_shot_legs`: this tick's shots through a pair, by table row.
    shot_legs: Vec<(usize, ShotLegs)>,
    /// `monster_debug_active` (`crate::debug`).
    pub watch: Option<Box<crate::debug::Watch>>,
    /// Monsters reaching for a pickup beside a wall this tick, and the
    /// pickups: the session's pickup tick hands them over.
    pub reaching: Vec<(Handle, Handle)>,
    /// Walked by a game's code since the last pass, which they sit out
    /// (`crate::walk`).
    pub(crate) walked: HashSet<Handle>,
    /// The monsters looked at so far for the terrain (`crate::terrain`).
    pub(crate) settled: Vec<Handle>,
    /// The map's navigation, if it has one (`crate::nav`).
    pub nav: Option<Box<crate::nav::Nav>>,
}

/// The outcome of [`MonsterAi::stuck_step`].
pub(crate) struct Stepped {
    pub moved: Option<Vec3>,
    pub free: bool,
    pub rec: Option<StuckRec>,
}

impl MonsterAi {
    pub fn new() -> Self {
        let mut ai = MonsterAi {
            table: MonsterTable::new(),
            ..Default::default()
        };
        ai.alerts.rebuild = true;
        ai
    }

    /// `forget_monsters()`: drop everything a finished session left.
    pub fn forget_monsters(&mut self) {
        *self = MonsterAi {
            same_pace: self.same_pace,
            ..MonsterAi::new()
        };
    }

    /// `knock_back(monster, dx, dz, speed)`.
    pub fn knock_back(&mut self, monster: Handle, dx: f64, dz: f64, speed: f64) {
        let length = det::powf(dx * dx + dz * dz, 0.5);
        if length < 1e-6 || speed <= 0.0 {
            return;
        }
        let (vx, vz) = (dx / length * speed, dz / length * speed);
        match self.knockback.iter_mut().find(|e| e.0 == monster) {
            Some(e) => {
                e.1 += vx;
                e.2 += vz;
            }
            None => self.knockback.push((monster, vx, vz)),
        }
    }

    /// `_apply_knockback(delta)`.
    fn apply_knockback(&mut self, cx: &mut Cx, delta: f64) {
        let decay = det::exp(-KNOCKBACK_DRAG * delta);
        let mut entries = std::mem::take(&mut self.knockback);
        entries.retain_mut(|entry| {
            let (monster, mut vx, mut vz) = *entry;
            let p = props(cx.world, monster);
            if truthy(p, "dead") || truthy(p, "hidden") {
                return false;
            }
            let flying = monster_type(p) == "flying";
            let [mut x, mut y, mut z] = pos64(cx.world, monster);
            if !(vx.is_finite() && vz.is_finite()) {
                return false;
            }
            let reach = fio_physics::num::py_hypot(vx, vz) * delta;
            let steps = 1.max(KNOCKBACK_MAX_STEPS.min((reach / MONSTER_WALL_MARGIN).ceil() as i64));
            let scale = if reach > 0.0 {
                1.0f64.min(MONSTER_WALL_MARGIN * steps as f64 / reach)
            } else {
                1.0
            };
            let (mut sx, mut sz) = (
                vx * delta * scale / steps as f64,
                vz * delta * scale / steps as f64,
            );
            let mut moved = false;
            let from = v3(x, y, z);
            for _ in 0..steps {
                let (nx, nz) = (x + sx, z + sz);
                let at = [x, y, z];
                let free = |ai: &Self, x: f64, z: f64| {
                    !ai.overlaps_wall(cx, x, y, z) && !ai.slope_stops(cx, monster, at, [x, y, z])
                };
                if free(self, nx, nz) {
                    x = nx;
                    z = nz;
                } else if free(self, nx, z) {
                    x = nx;
                    sz = 0.0;
                    vz = 0.0;
                } else if free(self, x, nz) {
                    z = nz;
                    sx = 0.0;
                    vx = 0.0;
                } else {
                    vx = 0.0;
                    vz = 0.0;
                    break;
                }
                moved = true;
            }
            if moved {
                if flying {
                    let at = self.floor_clamp(cx, monster, v3(x, y, z));
                    x = at.x as f64;
                    y = at.y as f64;
                    z = at.z as f64;
                } else if cx.grid.monster_terrain().is_some() {
                    y = self.landed(cx, monster, flying, from, v3(x, y, z)).y as f64;
                }
                set_pos(cx.world, monster, [x, y, z]);
            }
            vx *= decay;
            vz *= decay;
            if vx * vx + vz * vz < KNOCKBACK_MIN_SPEED * KNOCKBACK_MIN_SPEED {
                return false;
            }
            entry.1 = vx;
            entry.2 = vz;
            true
        });
        self.knockback = entries;
    }

    // ---------------------------------------------------------------------
    // Main update entry point
    // ---------------------------------------------------------------------

    /// `MonsterAI.update(delta)` over `monsters`
    /// (`world_runtime.monster_things`: every monster, in thing order).
    pub fn update(&mut self, cx: &mut Cx, delta: f64, monsters: &[Handle]) {
        let several = cx.players.len() > 1;
        if match several {
            true => cx.players.iter().all(|p| p.dead),
            false => cx.player.dead,
        } {
            self.walked.clear();
            return;
        }
        let all = self.alerts.rebuild;
        self.pace.same = self.same_pace;
        self.pace
            .choose(cx.world, monsters, delta, all, &mut self.tick_monsters);
        self.settle_new(cx, monsters);
        if self.nav.is_some() {
            self.nav_tick(cx);
        }
        if several {
            self.choose_quarries(cx);
        } else if !self.quarry.is_empty() {
            self.quarry.clear();
        }
        self.alerts_tick(cx, delta);
        if !self.knockback.is_empty() {
            self.apply_knockback(cx, delta);
        }
        self.enemy_ready = false;
        self.enemy_nearest = None;
        self.enemy_signature = None;

        let dense = !cx.player.notarget;
        let path = if dense {
            "dense"
        } else {
            "per-monster (notarget)"
        };
        if self.table.path != path {
            self.table.path = path.into();
        }
        let mut gravity_rows = None;
        let mut gathered = false;
        if self.gravity.wanted(cx.host.gravity_volumes()) {
            // Monsters under a gravity volume's gravity, chosen over the
            // table's columns: gathered here, once, for the whole tick.
            self.table.gather(cx.world, &self.tick_monsters);
            gathered = true;
            gravity_rows = self.gravity_select(cx, delta);
        }
        if let Some(rows) = gravity_rows {
            self.update_with_gravity(cx, dense, &rows, gathered);
        } else if !dense || self.pace.any_sits || !self.walked.is_empty() {
            self.update_with_gravity(cx, dense, &[], gathered);
        } else {
            self.update_dense(cx, gathered, None);
        }
        self.walked.clear();

        if !self.portal_sight.is_empty() || !self.portal_sides.is_empty() {
            self.portal_transit(cx);
        }
        self.watch_sight(cx);

        // ---- Player death check (after all monsters processed) ----
        if several {
            for place in 0..cx.players.len() {
                cx.attend(place);
                if cx.host.player_health() <= 0.0 && !cx.player.dead {
                    cx.players[place].dead = true;
                    cx.player.dead = true;
                    cx.host.player_died(cx.world);
                }
            }
            return cx.attend(0);
        }
        if cx.host.player_health() <= 0.0 && !cx.player.dead {
            cx.player.dead = true;
            cx.host.player_died(cx.world);
        }
    }

    /// Who each monster goes for, of several players: the nearest it can see
    /// (alive, and not `notarget`), or the nearest of all when it sees none;
    /// it keeps the one it has unless another is a good deal better.
    fn choose_quarries(&mut self, cx: &mut Cx) {
        let fair = |p: &&PlayerView| !p.dead && !p.notarget;
        // The one attended while nobody's monster is at hand decides whether
        // the monsters hunt at all.
        let first = cx.players.iter().position(|p| fair(&p));
        let first = first.or_else(|| cx.players.iter().position(|p| !p.dead));
        cx.attend(first.unwrap_or(0));
        let tick = self.alerts.tick;
        for (row, &h) in self.tick_monsters.iter().enumerate() {
            let has = self.quarry.get(&h).copied();
            let had = has.and_then(|id| cx.players.iter().filter(fair).find(|p| p.id == id));
            if had.is_some() && (tick + u64::from(self.pace.place[row])) % QUARRY_TICKS != 0 {
                continue;
            }
            let p = props(cx.world, h);
            if truthy(p, "dead") || truthy(p, "hidden") {
                continue;
            }
            let at = pos32(cx.world, h);
            let eye = v3(at.x as f64, at.y as f64 + monster_eye_rise(p), at.z as f64);
            let mut best: Option<(bool, f64, u32)> = None;
            let several = cx.players.iter().filter(fair).count() > 1;
            for p in cx.players.iter().filter(fair) {
                let d = p.pos - at;
                let mut far = (d.x as f64 * d.x as f64)
                    + (d.y as f64 * d.y as f64)
                    + (d.z as f64 * d.z as f64);
                let head = v3(
                    p.pos.x as f64,
                    p.pos.y as f64 + p.camera_height,
                    p.pos.z as f64,
                );
                let hid =
                    several && (far > SIGHT_SQ || !cx.grid.has_line_of_sight(eye, head, true));
                if Some(p.id) == has {
                    far *= QUARRY_MARGIN * QUARRY_MARGIN;
                }
                if best.is_none_or(|b| (hid, far) < (b.0, b.1)) {
                    best = Some((hid, far, p.id));
                }
            }
            match best {
                Some((_, _, id)) => self.quarry.insert(h, id),
                None => self.quarry.remove(&h),
            };
        }
    }

    /// The id of the player `monster` is after, among several.
    pub fn quarry(&self, monster: Handle) -> Option<u32> {
        self.quarry.get(&monster).copied()
    }

    /// The place of the player `monster` goes for, among several; one it was
    /// never asked about goes for whoever is attended.
    fn quarry_place(&self, cx: &Cx, monster: Handle) -> usize {
        let id = self.quarry.get(&monster).copied().unwrap_or(cx.player.id);
        cx.players.iter().position(|p| p.id == id).unwrap_or(0)
    }

    /// The player `monster` goes for.
    #[inline]
    fn hunted<'c>(&self, cx: &'c Cx, monster: Handle) -> &'c PlayerView {
        match cx.players.len() {
            0 | 1 => &cx.player,
            _ => &cx.players[self.quarry_place(cx, monster)],
        }
    }

    /// `cx.player` is the one `monster` goes for from now on.
    #[inline]
    pub(crate) fn hunt_for(&self, cx: &mut Cx, monster: Handle) {
        if cx.players.len() > 1 {
            let place = self.quarry_place(cx, monster);
            cx.attend(place);
        }
    }

    /// `_update_with_gravity(...)`: every other monster as ever, the gravity
    /// rows sitting that pass out (they stay in its table, so they are still
    /// seen as targets), then each of them on its own.
    fn update_with_gravity(
        &mut self,
        cx: &mut Cx,
        dense: bool,
        gravity_rows: &[usize],
        gathered: bool,
    ) {
        // (Those a game's code walked sit it out too, and those whose turn it
        // is not.)
        let walked = |ai: &Self, h: Handle| !ai.walked.is_empty() && ai.walked.contains(&h);
        let turns = self.tick_monsters.iter().zip(&self.pace.sits);
        let mut held: Vec<bool> = turns.map(|(&h, &sits)| sits || walked(self, h)).collect();
        if !self.walked.is_empty() {
            for (row, h) in self.tick_monsters.iter().enumerate() {
                if self.walked.contains(h) {
                    self.pace.walked(row);
                }
            }
        }
        for &row in gravity_rows {
            held[row] = true;
        }
        if dense {
            self.update_dense(cx, gathered, Some(&held));
        } else {
            self.table.rows_read = 0;
            // (By index: each looks for its enemies among them all.)
            for (i, held) in held.into_iter().enumerate() {
                if !held {
                    self.update_monster(cx, self.tick_monsters[i], self.pace.delta[i]);
                }
            }
        }
        for &row in gravity_rows {
            if !self.pace.sits[row] && !walked(self, self.table.monsters[row]) {
                self.gravity_update_row(cx, row, self.pace.delta[row]);
            }
        }
    }

    /// `_update_dense(monsters, delta, player_pos, sit_out, gathered)`, each
    /// row for its own time (`crate::pace`):
    /// `sit_out` marks rows that skip this tick altogether.
    fn update_dense(&mut self, cx: &mut Cx, gathered: bool, sit_out: Option<&[bool]>) {
        if !gathered {
            // (the gravity rows' tick gathered it already)
            self.table.gather(cx.world, &self.tick_monsters);
        }
        let n = self.table.count;
        if n == 0 {
            return;
        }
        self.sight_changed.clear();
        self.sight_changed.resize(n, false);

        let mut scalar = vec![false; n];
        let mut awake_rows: Vec<usize> = Vec::new();
        let mut dead_rows: Vec<usize> = Vec::new();
        let mut watching: Vec<usize> = Vec::new();
        // A row sitting the tick out is not touched at all.
        let sitting = |row: usize| sit_out.is_some_and(|s| s.get(row).copied().unwrap_or(false));
        for row in 0..n {
            let t = &mut self.table;
            let skip = t.hidden[row] || t.disabled[row] || sitting(row);
            let dead = !skip && t.dead[row];
            if dead {
                t.mode[row] = MODE_DEAD;
                dead_rows.push(row);
            }
            if skip || dead {
                continue;
            }
            if t.awake[row] {
                awake_rows.push(row);
            } else if t.triggered[row] {
                t.mode[row] = MODE_WAITING;
            } else if !t.wake_on_sight[row] {
                scalar[row] = true;
            } else {
                watching.push(row);
            }
        }
        // Hidden and dead monsters are never mid-shot.
        for row in 0..n {
            let hidden = self.table.hidden[row] && !sitting(row);
            if !(hidden || (self.table.mode[row] == MODE_DEAD)) {
                continue;
            }
            let h = self.table.monsters[row];
            // (Asked first: a far monster's record may be on the disk.)
            if props(cx.world, h).contains_key("is_shooting") {
                cx.world.remove_thing_property(h, "is_shooting");
            }
            if truthy(props(cx.world, h), "alert_icon") {
                self.alerts_clear(cx, h);
            }
        }
        // ---- Dead monsters fall, as one batch ----
        if !dead_rows.is_empty() {
            self.fall_dead(cx, &dead_rows);
        }

        let pos32: Vec<[f32; 3]> = self.table.pos[..n]
            .iter()
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
            .collect();
        let mut nearest: Option<Vec<i32>> = None;
        let mut nearest_asked = false;

        // ---- Sleeping monsters: does anything wake them? ----
        if !watching.is_empty() {
            let mut woke: Vec<bool> = watching
                .iter()
                .map(|&row| {
                    if !hostile(self.table.side(row), Whom::Player) {
                        return false; // the player is no enemy of an ally
                    }
                    let p = pos32[row];
                    let player32 = self.hunted(cx, self.table.monsters[row]).pos;
                    let d = [player32.x - p[0], player32.y - p[1], player32.z - p[2]];
                    ((d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]) <= SIGHT_SQ as f32
                })
                .collect();
            if watching
                .iter()
                .zip(&woke)
                .any(|(&row, &seen)| !seen && self.table.team[row] >= 0)
            {
                nearest = self.enemy_batch(cx, MONSTER_SIGHT_RANGE, true);
                nearest_asked = true;
                for (i, &row) in watching.iter().enumerate() {
                    if woke[i] || self.table.team[row] < 0 {
                        continue;
                    }
                    woke[i] = match &nearest {
                        Some(near) => near[row] >= 0,
                        None => self
                            .find_closest_enemy(cx, self.table.monsters[row], MONSTER_SIGHT_RANGE)
                            .is_some(),
                    };
                }
            }
            let listening = watching
                .iter()
                .zip(&woke)
                .any(|(&row, &w)| !w && self.table.can_hear[row]);
            if listening && cx.host.has_noise(NOISE_HEARD_SECONDS) {
                for (i, &row) in watching.iter().enumerate() {
                    if woke[i] || !self.table.can_hear[row] {
                        continue;
                    }
                    woke[i] = self.hear(cx, self.table.monsters[row]).is_some();
                    if woke[i] {
                        cx.world.set_thing_property(
                            self.table.monsters[row],
                            "awake",
                            Value::Bool(true),
                        );
                    }
                }
            }
            for (i, &row) in watching.iter().enumerate() {
                if woke[i] {
                    scalar[row] = true;
                } else {
                    self.table.mode[row] = MODE_ASLEEP;
                }
            }
        }

        // ---- Awake monsters: which ticks are irregular? ----
        let mut aggro_row: Vec<i64> = vec![-1; n];
        let mut rows: Vec<usize> = Vec::with_capacity(awake_rows.len());
        for &row in &awake_rows {
            if self.table.supplied[row] || self.nav_has(cx.world, self.table.monsters[row]) {
                scalar[row] = true;
                continue;
            }
            let p = props(cx.world, self.table.monsters[row]);
            if truthy(p, "_kill")
                || !matches!(p.get("target_name"), None | Some(Value::Null))
                || truthy(p, "non_hostile")
            {
                scalar[row] = true;
                continue;
            }
            match p.get("_aggro_target") {
                None | Some(Value::Null) => {}
                Some(v) => {
                    let target_row = py_int(v)
                        .and_then(owner_handle)
                        .and_then(|t| self.table.row_of.get(&t).copied());
                    match target_row {
                        Some(tr) if !truthy(props(cx.world, self.table.monsters[tr]), "dead") => {
                            aggro_row[row] = tr as i64
                        }
                        _ => {
                            scalar[row] = true;
                            continue;
                        }
                    }
                }
            }
            rows.push(row);
        }
        for row in 0..n {
            if scalar[row] {
                self.table.mode[row] = MODE_SCALAR;
            }
        }
        if !rows.is_empty() {
            self.chase(cx, &rows, &aggro_row, &pos32, &mut nearest, nearest_asked);
        }

        // ---- Irregular rows, events, search: in row order ----
        // This tick's columns, as the batch left them (a row run through the
        // per-monster path may re-gather the table).
        let t = &self.table;
        let fired: Vec<bool> = t.fired[..n].to_vec();
        let mode_now: Vec<u8> = t.mode[..n].to_vec();
        let target_now: Vec<i32> = t.target[..n].to_vec();
        let dist_now: Vec<f32> = t.dist_sq[..n].to_vec();
        let sight_now: Vec<bool> = t.in_sight[..n].to_vec();
        let target_pos_now: Vec<[f32; 3]> = t.target_pos[..n].to_vec();
        let via_now: Vec<i32> = if self.portal_via_rows {
            t.portal_via[..n].to_vec()
        } else {
            Vec::new()
        };
        let sight_changed = std::mem::take(&mut self.sight_changed);
        let mut python_rows = 0;
        for row in 0..n {
            if !(scalar[row] || fired[row] || mode_now[row] == MODE_SEARCH || sight_changed[row]) {
                continue;
            }
            python_rows += 1;
            let thing = self.table.monsters[row];
            if scalar[row] {
                self.update_monster(cx, thing, self.pace.delta[row]);
                continue;
            }
            if truthy(props(cx.world, thing), "dead") {
                continue; // killed earlier in this tick
            }
            self.hunt_for(cx, thing);
            let aggro_monster = if target_now[row] >= 0 {
                Some(self.table.monsters[target_now[row] as usize])
            } else {
                None
            };
            if sight_changed[row] {
                if sight_now[row] {
                    self.sight_gained(cx, thing, aggro_monster);
                } else {
                    self.sight_lost(cx, thing, aggro_monster);
                }
            }
            if fired[row] {
                let tp = target_pos_now[row];
                let target_pos = Vec3::new(tp[0], tp[1], tp[2]);
                let p = props(cx.world, thing);
                let eye = v3(
                    pos32[row][0] as f64,
                    pos32[row][1] as f64 + monster_eye_rise(p),
                    pos32[row][2] as f64,
                );
                let via = via_now.get(row).copied().unwrap_or(-1);
                let target_eye = match aggro_monster {
                    Some(a) => v3(
                        target_pos.x as f64,
                        target_pos.y as f64 + monster_eye_rise(props(cx.world, a)),
                        target_pos.z as f64,
                    ),
                    // The player's image through a portal pair: its eye.
                    None if via >= 0 => v3(
                        target_pos.x as f64,
                        target_pos.y as f64 + cx.player.camera_height,
                        target_pos.z as f64,
                    ),
                    None => v3(
                        cx.player.pos.x as f64,
                        cx.player.pos.y as f64 + cx.player.camera_height,
                        cx.player.pos.z as f64,
                    ),
                };
                let flying = monster_type(p) == "flying";
                let legs = self.shot_legs.iter().find(|l| l.0 == row).map(|l| l.1);
                self.monster_attack(
                    cx,
                    thing,
                    flying,
                    target_pos,
                    aggro_monster,
                    dist_now[row] as f64,
                    eye,
                    target_eye,
                    true,
                    legs,
                    via,
                );
            }
            if mode_now[row] == MODE_SEARCH {
                if aggro_monster.is_some() {
                    pop_prop(cx.world, thing, "_aggro_target");
                }
                let flying = monster_type(props(cx.world, thing)) == "flying";
                self.search(cx, thing, flying, self.pace.delta[row]);
            }
        }
        self.shot_legs.clear();
        self.table.python_rows = python_rows;
        self.sight_changed = sight_changed;
    }

    /// `_fall_dead(t, rows, delta)`, each row for its own time.
    fn fall_dead(&mut self, cx: &mut Cx, rows: &[usize]) {
        let s = &mut self.scratch;
        s.x.clear();
        s.y.clear();
        s.z.clear();
        for &r in rows {
            let p = self.table.pos[r];
            s.x.push(p[0]);
            s.y.push(p[1]);
            s.z.push(p[2]);
        }
        let (ground, _) = terrain::ground_under_batch(cx.grid, &s.x, &s.z, &s.y);
        for (i, &row) in rows.iter().enumerate() {
            let h = self.table.monsters[row];
            let pos = self.table.pos[row];
            let g = ground[i];
            self.table.ground_y[row] = g;
            let vel = get_f64_or(props(cx.world, h), "_vel_y", 0.0);
            let target_y = g + self.table.sprite_height[row] / 2.0;
            let has_ground = !g.is_nan();
            let falling = has_ground && pos[1] > target_y + 1.0;
            let settle = has_ground && !falling && (pos[1] - target_y).abs() > 1.0;
            let mut new_vel = 0.0;
            let mut out_y = pos[1];
            if falling {
                let delta = self.pace.delta[row];
                let fv = (vel + cx.gravity * delta).max(MONSTER_TERMINAL_VEL);
                let mut new_y = pos[1] + fv * delta;
                new_vel = fv;
                if new_y <= target_y {
                    new_y = target_y;
                    new_vel = 0.0;
                }
                out_y = new_y;
            } else if settle {
                out_y = target_y;
            }
            let p = props(cx.world, h);
            if !py_eq(p.get("_vel_y"), &Value::Float(new_vel)) {
                cx.world
                    .set_thing_property(h, "_vel_y", Value::Float(new_vel));
            }
            if falling || settle {
                let out = [pos[0], out_y, pos[2]];
                self.table.pos[row] = out;
                set_pos(cx.world, h, out);
            }
        }
    }

    /// `_chase(...)`: awake monsters with a regular tick: gravity, target,
    /// step, shot timers.
    #[allow(clippy::too_many_arguments)]
    fn chase(
        &mut self,
        cx: &mut Cx,
        rows: &[usize],
        aggro_row: &[i64],
        pos32: &[[f32; 3]],
        nearest: &mut Option<Vec<i32>>,
        mut nearest_asked: bool,
    ) {
        let k = rows.len();
        let n = self.table.count;
        // Per-monster state is created on the first awake tick.
        for &row in rows {
            let h = self.table.monsters[row];
            self.state_for(cx.world, h);
            let st = &self.states[&h];
            self.table.shoot_timer[row] = st.shoot_timer;
            self.table.anim_timer[row] = st.anim_timer;
            self.table.in_sight[row] = st.in_sight;
            self.table.vel_y[row] = st.vel_y;
        }
        let mut p32: Vec<[f32; 3]> = rows.iter().map(|&r| pos32[r]).collect();

        // ---- Gravity for ground monsters (one batched ground query) ----
        let mut gravity_y = vec![f64::NAN; k];
        let mut vel: Vec<f64> = rows.iter().map(|&r| self.table.vel_y[r]).collect();
        {
            let s = &mut self.scratch;
            s.x.clear();
            s.y.clear();
            s.z.clear();
            for (i, &row) in rows.iter().enumerate() {
                if !self.table.flying[row] {
                    s.x.push(p32[i][0] as f64);
                    s.y.push(p32[i][1] as f64 + 10.0);
                    s.z.push(p32[i][2] as f64);
                }
            }
            if !s.x.is_empty() {
                let (ground, on_terrain) = terrain::ground_under_batch(cx.grid, &s.x, &s.z, &s.y);
                let mut j = 0;
                for (i, &row) in rows.iter().enumerate() {
                    if self.table.flying[row] {
                        continue;
                    }
                    let g = ground[j];
                    let hill = on_terrain.get(j).copied().unwrap_or(false);
                    j += 1;
                    self.table.ground_y[row] = g;
                    let y = p32[i][1] as f64;
                    let half = self.table.sprite_height[row] / 2.0;
                    if g.is_nan() {
                        continue;
                    }
                    let foot = y - half;
                    let (stands, rest) = terrain::stands(foot, vel[i], g, hill);
                    if !stands {
                        let delta = self.pace.delta[row];
                        let mut fv = (vel[i] + cx.gravity * delta).max(MONSTER_TERMINAL_VEL);
                        let mut new_foot = foot + fv * delta;
                        if new_foot <= g {
                            new_foot = g;
                            fv = 0.0;
                        }
                        gravity_y[i] = new_foot + half;
                        vel[i] = fv;
                    } else {
                        let desired = g + half;
                        if (y - desired).abs() > rest {
                            gravity_y[i] = desired;
                        }
                        vel[i] = 0.0;
                    }
                }
            }
        }
        for (i, &row) in rows.iter().enumerate() {
            self.table.vel_y[row] = vel[i];
            // The rest of the tick starts from where gravity left each monster.
            if !gravity_y[i].is_nan() {
                p32[i][1] = gravity_y[i] as f32;
            }
        }

        // ---- Target: aggro monster, nearest enemy, else the player (an ally:
        // nobody) ----
        let mut target = vec![TARGET_PLAYER; k];
        let mut target_pos: Vec<[f32; 3]> = rows
            .iter()
            .map(|&row| self.hunted(cx, self.table.monsters[row]).pos.to_array())
            .collect();
        for (i, &row) in rows.iter().enumerate() {
            if aggro_row[row] >= 0 {
                target[i] = aggro_row[row] as i32;
            } else if self.table.team[row] >= 0 {
                if !hostile(self.table.side(row), Whom::Player) {
                    target[i] = TARGET_NONE;
                    target_pos[i] = p32[i];
                }
                if !nearest_asked {
                    *nearest = self.enemy_batch(cx, MONSTER_SIGHT_RANGE, true);
                    nearest_asked = true;
                }
                match nearest.as_ref() {
                    Some(near) => {
                        if near[row] >= 0 {
                            target[i] = near[row];
                        }
                    }
                    None => {
                        let h = self.table.monsters[row];
                        if let Some(found) = self.find_closest_enemy(cx, h, MONSTER_SIGHT_RANGE) {
                            if let Some(&enemy) = self.table.row_of.get(&found) {
                                target[i] = enemy as i32;
                            }
                        }
                    }
                }
            }
        }
        for i in 0..k {
            if target[i] >= 0 {
                let p = self.table.pos[target[i] as usize];
                target_pos[i] = [p[0] as f32, p[1] as f32, p[2] as f32];
            }
        }
        // Seen through an open portal pair, nearer that way: aim, move and
        // measure to the target's image behind the entrance.
        let portals = !self.portal_sight.is_empty();
        let mut via: Vec<i32> = Vec::new();
        let mut straight: Vec<[f32; 3]> = Vec::new(); // where each really is
        if portals {
            straight.clone_from(&target_pos);
            via.resize(k, -1);
            for (i, &row) in rows.iter().enumerate() {
                let (a, b) = (p32[i], target_pos[i]);
                if let Some((pair, image)) = self.portal_sight.aim(
                    [a[0] as f64, a[1] as f64, a[2] as f64],
                    [b[0] as f64, b[1] as f64, b[2] as f64],
                ) {
                    via[i] = pair as i32;
                    target_pos[i] = [image[0] as f32, image[1] as f32, image[2] as f32];
                }
                self.table.portal_via[row] = via[i];
            }
            self.portal_via_rows = true;
        } else if self.portal_via_rows {
            // The portals closed: straight again.
            self.table.portal_via.fill(-1);
            self.portal_via_rows = false;
        }
        let through = |i: usize| via.get(i).is_some_and(|&v| v >= 0);
        for i in 0..k {
            self.table.target[rows[i]] = target[i];
            self.table.target_pos[rows[i]] = target_pos[i];
        }

        // ---- Distance and sight, in the float32 the glm path used ----
        let mut dist_sq = vec![0f32; k];
        let mut in_sight = vec![false; k];
        self.sight_changed.clear();
        self.sight_changed.resize(n, false);
        for (i, &row) in rows.iter().enumerate() {
            let d = [
                p32[i][0] - target_pos[i][0],
                p32[i][1] - target_pos[i][1],
                p32[i][2] - target_pos[i][2],
            ];
            dist_sq[i] = (d[0] * d[0] + d[1] * d[1]) + d[2] * d[2];
            if target[i] == TARGET_NONE {
                dist_sq[i] = f32::INFINITY; // nobody: never in sight
            }
            self.table.dist_sq[row] = dist_sq[i];
            in_sight[i] = dist_sq[i] <= SIGHT_SQ as f32;
            self.sight_changed[row] = in_sight[i] != self.table.in_sight[row];
            self.table.in_sight[row] = in_sight[i];
            self.table.mode[row] = if in_sight[i] { MODE_CHASE } else { MODE_SEARCH };
        }
        for i in 0..k {
            if in_sight[i] {
                let (dx, dz) = (target_pos[i][0] - p32[i][0], target_pos[i][2] - p32[i][2]);
                face_direction(cx.world, self.table.monsters[rows[i]], dx as f64, dz as f64);
            }
        }

        // ---- Step toward the target, sliding along walls ----
        let mut fin = p32.clone();
        let mut stepped = vec![false; k];
        // The rows that tried a step (indices into `rows`), for _chase_stuck.
        let mut m: Vec<usize> = Vec::new();
        let mut direction: Vec<[f32; 3]> = Vec::new();
        let mut any_mover = false;
        for (i, &row) in rows.iter().enumerate() {
            if !(in_sight[i] && dist_sq[i] > STOP_SQ as f32) {
                continue;
            }
            any_mover = true;
            let d = [
                target_pos[i][0] - p32[i][0],
                target_pos[i][1] - p32[i][1],
                target_pos[i][2] - p32[i][2],
            ];
            let dir_len = ((d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]).sqrt();
            let mut ok = dir_len > 0.001f32;
            let mut d = [d[0] / dir_len, d[1] / dir_len, d[2] / dir_len];
            if !self.table.flying[row] {
                let fl = ((d[0] * d[0] + 0f32 * 0f32) + d[2] * d[2]).sqrt();
                ok &= !(fl < 1e-6f32);
                d = [d[0] / fl, 0.0, d[2] / fl];
            }
            if ok {
                m.push(i);
                direction.push(d);
            }
        }
        if !m.is_empty() {
            let km = m.len();
            // Rows stuck or sidestepping (_stuck_step's records).
            let mut stuck_recs: Vec<(usize, Handle, bool)> = Vec::new();
            if !self.chase_stuck.is_empty() {
                for (key, rec) in &self.chase_stuck {
                    if let Some(&row) = self.table.row_of.get(key) {
                        if row < n {
                            // (A row whose way runs through a pair holds
                            // its line on the aperture: never stuck.)
                            if let Some(at) = m.iter().position(|&i| rows[i] == row && !through(i))
                            {
                                stuck_recs.push((at, *key, rec.sidestep > 0));
                            }
                        }
                    }
                }
                // _chase_side_ways: each sidestepping row's side way.
                for &(at, key, sidestepping) in &stuck_recs {
                    if !sidestepping {
                        continue;
                    }
                    let which = self
                        .chase_stuck
                        .iter()
                        .find(|e| e.0 == key)
                        .map_or(0, |e| e.1.side);
                    let d = direction[at];
                    let fly = self.table.flying[rows[m[at]]];
                    let mut lateral = [-d[2], 0f32, d[0]];
                    let length =
                        ((lateral[0] * lateral[0] + 0f32 * 0f32) + lateral[2] * lateral[2]).sqrt();
                    if fly {
                        lateral = if (length as f64) >= 1e-6 {
                            [
                                lateral[0] / length,
                                lateral[1] / length,
                                lateral[2] / length,
                            ]
                        } else {
                            [1.0, 0.0, 0.0]
                        };
                    }
                    if which % 2 != 0 {
                        lateral = [-lateral[0], -lateral[1], -lateral[2]];
                    }
                    direction[at] = if fly && which < 2 {
                        [0.0, if which == 0 { 1.0 } else { -1.0 }, 0.0]
                    } else {
                        lateral
                    };
                }
            }
            let paces: Vec<f64> = m
                .iter()
                .map(|&i| crate::props::pace(props(cx.world, self.table.monsters[rows[i]])))
                .collect();
            let s = &mut self.scratch;
            s.x.clear();
            s.y.clear();
            s.z.clear();
            let mut cand: Vec<[[f32; 3]; 3]> = Vec::with_capacity(km);
            for (j, &i) in m.iter().enumerate() {
                let d = direction[j];
                let speed = (MONSTER_MOVE_SPEED * paces[j]) as f32;
                let d32 = self.pace.delta[rows[i]] as f32;
                let step = [d[0] * speed * d32, d[1] * speed * d32, d[2] * speed * d32];
                let start = p32[i];
                let full = [start[0] + step[0], start[1] + step[1], start[2] + step[2]];
                let slide_x = [start[0] + step[0], start[1], start[2]];
                let slide_z = [start[0], start[1], start[2] + step[2]];
                cand.push([full, slide_x, slide_z]);
            }
            for c in 0..3 {
                for cs in &cand {
                    s.x.push(cs[c][0] as f64);
                    s.y.push(cs[c][1] as f64);
                    s.z.push(cs[c][2] as f64);
                }
            }
            let mut blocked =
                cx.grid
                    .overlaps_wall_batch(&s.x, &s.y, &s.z, MONSTER_WALL_MARGIN, PASS_MONSTERS);
            // An open portal's mouth is a way through its wall, and only its
            // wall; `refused`: the rows whose step itself a mouth refused.
            let mut refused: Vec<usize> = Vec::new();
            if portals {
                for j in 0..3 * km {
                    if !blocked[j] {
                        continue;
                    }
                    let at = [s.x[j], s.y[j], s.z[j]];
                    let no = match mouth_clear(&self.portal_sight, cx.grid, at, MONSTER_WALL_MARGIN)
                    {
                        Ok(true) => {
                            blocked[j] = false;
                            false
                        }
                        Ok(false) => true, // in the mouth, not let through
                        Err(refused) => refused,
                    };
                    if no && j < km {
                        refused.push(j);
                    }
                }
            }
            // A hillside too steep for them stops them as a wall does: each
            // step, then the slides of those it (or a wall) stopped.
            if cx.grid.monster_terrain().is_some() {
                for c in 0..3 {
                    let ask: Vec<usize> = (0..km)
                        .filter(|&j| (0..c).all(|b| blocked[b * km + j]) && !blocked[c * km + j])
                        .collect();
                    let (cand, p32, m, half) = (&cand, &p32, &m, &self.table.sprite_height);
                    let stopped = fio_par::map_range(ask.len(), terrain::PARALLEL_MIN, |a| {
                        let j = ask[a];
                        let (from, to) =
                            (Vec3::from_array(p32[m[j]]), Vec3::from_array(cand[j][c]));
                        terrain::too_steep(cx.grid, half[rows[m[j]]] / 2.0, from, to)
                    });
                    for (&j, stop) in ask.iter().zip(stopped) {
                        blocked[c * km + j] = stop;
                    }
                }
            }
            let mut progressed = vec![false; km];
            let mut all_progressed = true;
            for (j, &i) in m.iter().enumerate() {
                let start = p32[i];
                let choice = if !blocked[j] {
                    Some(cand[j][0])
                } else if !blocked[km + j] {
                    Some(cand[j][1])
                } else if !blocked[2 * km + j] {
                    Some(cand[j][2])
                } else {
                    None
                };
                let moved = choice.is_some();
                let choice = choice.unwrap_or(start);
                if moved {
                    fin[i] = choice;
                    stepped[i] = true;
                }
                // Progress along the way each row wanted, in doubles from
                // the float32 positions.
                let way = direction[j];
                let disp = [
                    choice[0] as f64 - start[0] as f64,
                    choice[1] as f64 - start[1] as f64,
                    choice[2] as f64 - start[2] as f64,
                ];
                let progress =
                    (disp[0] * way[0] as f64 + disp[1] * way[1] as f64) + disp[2] * way[2] as f64;
                let delta = self.pace.delta[rows[i]];
                progressed[j] = moved
                    && progress >= MONSTER_STUCK_PROGRESS * MONSTER_MOVE_SPEED * paces[j] * delta;
                // Held on a portal, or pressed against a mouth that refuses
                // it: it holds there, never stuck.
                progressed[j] |= through(i);
                if !progressed[j] && refused.binary_search(&j).is_ok() {
                    progressed[j] = true;
                    if let Some(at) = stuck_recs.iter().position(|r| r.0 == j) {
                        let (_, key, _) = stuck_recs.remove(at);
                        self.chase_stuck.retain(|e| e.0 != key);
                    }
                }
                all_progressed &= progressed[j];
            }
            if !stuck_recs.is_empty() || !all_progressed {
                self.chase_stuck_update(rows, &m, &progressed, &stuck_recs, &dist_sq);
            }
        }
        let _ = any_mover;
        if !self.chase_stuck.is_empty() {
            // _chase_stuck_drop: forget the records of batched rows that did
            // not step this tick, and of monsters no longer in the table.
            let table = &self.table;
            self.chase_stuck
                .retain(|(key, _)| match table.row_of.get(key) {
                    Some(&row) if row < n => {
                        let here = rows.binary_search(&row).is_ok()
                            && !m.iter().any(|&i| rows[i] == row && !through(i));
                        !here
                    }
                    _ => false,
                });
        }

        // ---- A flyer that moved down never sinks into the floor ----
        for (i, &row) in rows.iter().enumerate() {
            if !(stepped[i] && self.table.flying[row] && fin[i][1] < p32[i][1]) {
                continue;
            }
            let half = self.table.sprite_height[row] / 2.0;
            let fy = fin[i][1] as f64;
            let (ground, _) =
                terrain::ground_under(cx.grid, fin[i][0] as f64, fin[i][2] as f64, fy + half);
            self.flyer_floor_checks += 1;
            if let Some(g) = ground {
                if fy - half < g {
                    fin[i][1] = (g + half) as f32;
                }
            }
        }

        // ---- On the terrain where they are now ----
        if cx.grid.monster_terrain().is_some() {
            let walked: Vec<usize> = (0..k).filter(|&i| stepped[i]).collect();
            let table = &self.table;
            let now = fio_par::map_range(walked.len(), terrain::PARALLEL_MIN, |a| {
                let i = walked[a];
                let (half, flying) = (table.sprite_height[rows[i]] / 2.0, table.flying[rows[i]]);
                let (from, to) = (Vec3::from_array(p32[i]), Vec3::from_array(fin[i]));
                match flying && to.y < from.y {
                    true => to, // clamped above
                    false => terrain::follow(cx.grid, half, flying, from, to),
                }
            });
            for (&i, at) in walked.iter().zip(now) {
                fin[i] = at.to_array();
            }
        }

        // ---- Shot timers; a ray only for a shot that is due ----
        let mut rays = 0;
        for (i, &row) in rows.iter().enumerate() {
            let mut shoot = self.table.shoot_timer[row];
            let mut anim = self.table.anim_timer[row];
            let delta = self.pace.delta[row];
            let mut fired = false;
            if in_sight[i] {
                shoot -= delta;
                if shoot <= 0.0 {
                    let eye_rise = |t: &MonsterTable, r: usize| {
                        (if t.flying[r] {
                            MONSTER_EYE_RISE_FLYING
                        } else {
                            MONSTER_EYE_RISE_HUMAN
                        }) * t.sprite_height[r]
                    };
                    let eye = v3(
                        p32[i][0] as f64,
                        p32[i][1] as f64 + eye_rise(&self.table, row),
                        p32[i][2] as f64,
                    );
                    let rise = if target[i] >= 0 {
                        eye_rise(&self.table, target[i] as usize)
                    } else {
                        self.hunted(cx, self.table.monsters[row]).camera_height
                    };
                    let real = if portals { straight[i] } else { target_pos[i] };
                    let target_eye = v3(real[0] as f64, real[1] as f64 + rise, real[2] as f64);
                    if !through(i) {
                        fired = cx.grid.has_line_of_sight(eye, target_eye, true);
                    } else if let Some(legs) =
                        self.portal_shot_legs(cx, via[i] as usize, eye, target_eye)
                    {
                        fired = true;
                        self.shot_legs.push((row, legs));
                    } else if self.straight_shot_clear(
                        cx,
                        Vec3::from_array(p32[i]),
                        Vec3::from_array(real),
                        eye,
                        target_eye,
                    ) {
                        // The shot goes straight: the row says so (events
                        // read its target there).
                        fired = true;
                        let d = [
                            p32[i][0] - real[0],
                            p32[i][1] - real[1],
                            p32[i][2] - real[2],
                        ];
                        self.table.portal_via[row] = -1;
                        self.table.target_pos[row] = real;
                        self.table.dist_sq[row] = (d[0] * d[0] + d[1] * d[1]) + d[2] * d[2];
                    }
                    self.table.ray_cast[row] = true;
                    rays += 1;
                    shoot = if fired { MONSTER_SHOOT_INTERVAL } else { 0.1 };
                    if fired {
                        anim = MONSTER_SHOOT_ANIM_TIME;
                    }
                }
            }
            self.table.fired[row] = fired;
            let shooting = in_sight[i] && anim > 0.0;
            if shooting {
                anim -= delta;
            }
            if !in_sight[i] {
                anim = 0.0;
            }
            self.table.shoot_timer[row] = shoot;
            self.table.anim_timer[row] = anim;

            // ---- Scatter: positions, state, sprite flags ----
            let h = self.table.monsters[row];
            if stepped[i] || !gravity_y[i].is_nan() {
                let mut out = [fin[i][0] as f64, fin[i][1] as f64, fin[i][2] as f64];
                if !stepped[i] {
                    out[1] = gravity_y[i];
                }
                self.table.pos[row] = out;
                set_pos(cx.world, h, out);
            }
            if let Some(st) = self.states.get_mut(&h) {
                st.shoot_timer = shoot;
                st.anim_timer = anim;
                st.in_sight = in_sight[i];
                if !self.table.flying[row] {
                    st.vel_y = vel[i];
                }
            }
            set_render_flag(cx.world, h, "is_shooting", Value::Bool(shooting));
        }
        self.table.rays_cast = rays;
    }

    /// `_chase_stuck_update(...)`: `_stuck_step`'s bookkeeping for the rows
    /// that stepped.
    fn chase_stuck_update(
        &mut self,
        rows: &[usize],
        m: &[usize],
        progressed: &[bool],
        stuck_recs: &[(usize, Handle, bool)],
        dist_sq: &[f32],
    ) {
        let mut has = vec![false; m.len()];
        for &(i, key, sidestepping) in stuck_recs {
            has[i] = true;
            let Some(at) = self.chase_stuck.iter().position(|e| e.0 == key) else {
                continue;
            };
            let row = rows[m[i]];
            let (flying, turns) = (
                self.table.flying[row],
                self.pace.steps(self.pace.delta[row]),
            );
            let rec = &mut self.chase_stuck[at].1;
            if sidestepping {
                rec.sidestep -= turns;
                if !progressed[i] {
                    rec.side = (rec.side + 1) % (if flying { 4 } else { 2 });
                }
            } else if progressed[i] {
                if (dist_sq[m[i]] as f64).sqrt() < rec.dist - MONSTER_STUCK_CLEAR {
                    self.chase_stuck.remove(at);
                } else {
                    rec.ticks = 0;
                }
            } else {
                rec.blocked(turns);
            }
        }
        for i in 0..m.len() {
            if progressed[i] || has[i] {
                continue;
            }
            let h = self.table.monsters[rows[m[i]]];
            let mut rec = StuckRec {
                ticks: 0,
                sidestep: 0,
                side: 0,
                dist: (dist_sq[m[i]] as f64).sqrt(),
            };
            rec.blocked(self.pace.steps(self.pace.delta[rows[m[i]]]));
            match self.chase_stuck.iter_mut().find(|e| e.0 == h) {
                Some(e) => e.1 = rec,
                None => self.chase_stuck.push((h, rec)),
            }
        }
    }

    pub(crate) fn chase_stuck_pop(&mut self, h: Handle) {
        if !self.chase_stuck.is_empty() {
            self.chase_stuck.retain(|e| e.0 != h);
        }
    }

    // ---------------------------------------------------------------------
    // The per-monster reference path
    // ---------------------------------------------------------------------

    /// `_update_monster(thing, delta, player_pos)`.
    pub(crate) fn update_monster(&mut self, cx: &mut Cx, thing: Handle, delta: f64) {
        self.hunt_for(cx, thing);
        let p = props(cx.world, thing);
        if truthy(p, "hidden") {
            pop_prop(cx.world, thing, "is_shooting");
            if truthy(props(cx.world, thing), "alert_icon") {
                self.alerts_clear(cx, thing);
            }
            return;
        }
        if truthy(p, "disabled") {
            return;
        }

        // ---- Dead monsters: sprite falls ----
        if truthy(p, "dead") {
            pop_prop(cx.world, thing, "is_shooting");
            if truthy(props(cx.world, thing), "alert_icon") {
                self.alerts_clear(cx, thing);
            }
            let p = props(cx.world, thing);
            let mut vel_y = get_f64_or(p, "_vel_y", 0.0);
            let pos = pos64(cx.world, thing);
            match terrain::ground_under(cx.grid, pos[0], pos[2], pos[1]).0 {
                Some(ground_y) => {
                    let sprite_h = get_f64_or(p, "sprite_height", 128.0);
                    let target_y = ground_y + sprite_h / 2.0;
                    if pos[1] > target_y + 1.0 {
                        vel_y += cx.gravity * delta;
                        if vel_y < MONSTER_TERMINAL_VEL {
                            vel_y = MONSTER_TERMINAL_VEL;
                        }
                        let mut new_y = pos[1] + vel_y * delta;
                        if new_y <= target_y {
                            new_y = target_y;
                            vel_y = 0.0;
                        }
                        set_pos(cx.world, thing, [pos[0], new_y, pos[2]]);
                        cx.world
                            .set_thing_property(thing, "_vel_y", Value::Float(vel_y));
                    } else {
                        if (pos[1] - target_y).abs() > 1.0 {
                            set_pos(cx.world, thing, [pos[0], target_y, pos[2]]);
                        }
                        cx.world
                            .set_thing_property(thing, "_vel_y", Value::Float(0.0));
                    }
                }
                None => {
                    cx.world
                        .set_thing_property(thing, "_vel_y", Value::Float(0.0));
                }
            }
            return;
        }

        // ---- Awake / triggered logic ----
        if !truthy(p, "awake") {
            if truthy(p, "triggered") {
                return; // scripted ambush: waits for its I/O trigger
            } else if !truthy_or(p, "wake_on_sight", true) {
                cx.world
                    .set_thing_property(thing, "awake", Value::Bool(true));
            } else {
                let diff = cx.player.pos - pos32(cx.world, thing);
                let mut woke = hunts_player(p) && (gdot(diff, diff) as f64) <= SIGHT_SQ;
                if !woke {
                    woke = self
                        .find_closest_enemy(cx, thing, MONSTER_SIGHT_RANGE)
                        .is_some();
                }
                if !woke && self.hear(cx, thing).is_some() {
                    woke = true;
                }
                if !woke {
                    return;
                }
                cx.world
                    .set_thing_property(thing, "awake", Value::Bool(true));
            }
        }

        // ---- Kill input handling ----
        if pop_prop(cx.world, thing, "_kill").is_some_and(|v| v.truthy()) {
            set_render_flag(cx.world, thing, "dead", Value::Bool(true));
            pop_prop(cx.world, thing, "is_shooting");
            self.died(cx, thing);
            self.note(|| format!("{} was killed by an input", name_of(cx.world, thing)));
            return;
        }

        let flying = monster_type(props(cx.world, thing)) == "flying";
        let mut thing_pos = pos32(cx.world, thing);
        self.state_for(cx.world, thing);

        // ---- Gravity for ground monsters ----
        // (A monster under a gravity volume fell before its tick:
        // `gravity_update_row`.)
        let g = self.gravity.current;
        if !flying && g.is_none() {
            self.fall(cx, thing, delta);
            thing_pos = pos32(cx.world, thing);
        }

        // ---- Off to fetch health or ammo (`crate::supplies`) ----
        if self.errand(cx, thing, flying, delta) {
            return;
        }

        // ---- Notarget: skip all player-targeting when the cheat is on ----
        if cx.player.notarget || truthy(props(cx.world, thing), "non_hostile") {
            set_render_flag(cx.world, thing, "is_shooting", Value::Bool(false));
            let was_in_sight = {
                let st = self.states.get_mut(&thing).expect("state");
                st.anim_timer = 0.0;
                std::mem::replace(&mut st.in_sight, false)
            };
            if was_in_sight {
                if let Some(st) = self.states.get_mut(&thing) {
                    st.chasing = None;
                }
                self.sight_changed_alert(cx, thing, false, None);
            }
            self.chase_stuck_pop(thing);
            if !self.alerts_search(cx, thing, flying, delta, true) {
                self.update_monster_patrol(cx, thing, flying, delta);
            }
            return;
        }

        // ---- Target name override (set via I/O settarget input) ----
        let ally = !hunts_player(props(cx.world, thing));
        let mut override_target: Option<Vec3> = None;
        let mut target_entity: Option<Handle> = None;
        match props(cx.world, thing).get("target_name") {
            None | Some(Value::Null) => {}
            Some(Value::Str(name)) if !name.is_empty() => {
                let found = cx.host.find_entity(cx.world, name).and_then(|h| {
                    cx.world
                        .things
                        .row(h)
                        .map(|r| (h, cx.world.things.pos[r].to_array()))
                });
                match found {
                    Some((h, p)) => {
                        override_target = Some(v3(p[0], p[1], p[2]));
                        target_entity = Some(h);
                    }
                    None => {
                        pop_prop(cx.world, thing, "target_name");
                    }
                }
            }
            Some(_) => {
                pop_prop(cx.world, thing, "target_name");
            }
        }

        // ---- Resolve target (player or aggro monster for infighting) ----
        let mut aggro_monster: Option<Handle> = None;
        // An ally fights the monster a `settarget` names until it is dead,
        // and only walks to anything else (Python shoots at the player).
        if let Some(named) = target_entity.filter(|&h| ally && h != thing) {
            let row = cx.world.things.row(named).expect("found");
            let p = &cx.world.things.props[row];
            if &*cx.world.things.kind[row] == MONSTER_KIND && !truthy(p, "hidden") {
                if truthy(p, "dead") {
                    pop_prop(cx.world, thing, "target_name");
                    override_target = None;
                    target_entity = None;
                } else {
                    aggro_monster = Some(named);
                }
            }
        }
        let mut target_pos = match override_target {
            Some(t) => t,
            None => {
                match props(cx.world, thing).get("_aggro_target") {
                    None | Some(Value::Null) => {}
                    Some(v) => {
                        let found = py_int(v)
                            .and_then(owner_handle)
                            .filter(|a| cx.world.things.row(*a).is_some());
                        match found {
                            Some(a) if !truthy(props(cx.world, a), "dead") => {
                                aggro_monster = Some(a)
                            }
                            _ => {
                                pop_prop(cx.world, thing, "_aggro_target");
                            }
                        }
                    }
                }
                match aggro_monster {
                    Some(a) => pos32(cx.world, a),
                    None => {
                        match self.find_closest_enemy(cx, thing, MONSTER_SIGHT_RANGE) {
                            Some(e) => {
                                aggro_monster = Some(e);
                                pos32(cx.world, e)
                            }
                            None if ally => {
                                // Nobody to fight.
                                self.out_of_sight(cx, thing, flying, delta, None);
                                return;
                            }
                            None => cx.player.pos,
                        }
                    }
                }
            }
        };

        // An ally on its way to a place, with nobody to shoot at.
        let place = ally && aggro_monster.is_none();

        // ---- Line of sight check ----
        let (monster_eye, mut target_eye) = match g {
            // Each eye along its own up.
            Some(row) => self.gravity_eyes(cx, row, thing, target_pos, aggro_monster),
            None => self.eye_line(cx, thing, thing_pos, target_pos, aggro_monster),
        };
        let mut via = -1;
        let mut shot_legs = None;
        // The way through is blocked but the target is in plain sight: the
        // shot goes straight (the monster still walks the shorter way).
        let mut straight_shot = None;
        let aim = self.portal_sight.aim(
            [thing_pos.x as f64, thing_pos.y as f64, thing_pos.z as f64],
            [
                target_pos.x as f64,
                target_pos.y as f64,
                target_pos.z as f64,
            ],
        );
        let has_los = match aim {
            None => cx.grid.has_line_of_sight(monster_eye, target_eye, true),
            // Seen through a portal pair: the sight line in its two legs, to
            // the entrance and on from the exit; aimed, moved and measured
            // to the target's image.
            Some((k, image)) => {
                via = k as i32;
                // The eye carried back through the pair (turned with it).
                let e = self.portal_sight.image(
                    k,
                    [
                        target_eye.x as f64,
                        target_eye.y as f64,
                        target_eye.z as f64,
                    ],
                );
                let image_eye = v3(e[0], e[1], e[2]);
                shot_legs = self.clear_legs(
                    cx,
                    k,
                    monster_eye,
                    [image_eye.x as f64, image_eye.y as f64, image_eye.z as f64],
                    target_eye,
                );
                if shot_legs.is_none()
                    && self.straight_shot_clear(cx, thing_pos, target_pos, monster_eye, target_eye)
                {
                    let d = thing_pos - target_pos;
                    straight_shot = Some((target_pos, target_eye, gdot(d, d) as f64));
                }
                target_pos = v3(image[0], image[1], image[2]);
                target_eye = image_eye;
                shot_legs.is_some() || straight_shot.is_some()
            }
        };
        if !self.portal_sight.is_empty() || self.portal_via_rows {
            if let Some(&row) = self.table.row_of.get(&thing) {
                self.table.portal_via[row] = if straight_shot.is_none() { via } else { -1 };
                self.portal_via_rows = via >= 0 || !self.portal_sight.is_empty();
            }
        }

        let dist_diff = thing_pos - target_pos;
        let distance_sq = gdot(dist_diff, dist_diff) as f64;

        if distance_sq <= SIGHT_SQ {
            let to = target_pos - thing_pos;
            face_direction(cx.world, thing, to.x as f64, to.z as f64);
            // ---- Entered sight range ----
            if !self.states[&thing].in_sight {
                self.states.get_mut(&thing).expect("state").in_sight = true;
                if place {
                    self.end_investigation(cx, thing);
                } else {
                    self.sight_gained(cx, thing, aggro_monster);
                }
            }

            // ---- Move toward target ----
            // (Under a gravity volume a walker holds off a target it cannot
            // reach, and a flyer closes on a hover above it.)
            // With nothing left to shoot a flyer closes in to bite the
            // player, and a walker backs away (`crate::supplies`).
            let p = props(cx.world, thing);
            let dry = crate::supplies::dry(p)
                && !(crate::inventory::armed(p)
                    && cx
                        .host
                        .weapon_shot(cx.world, thing, distance_sq.sqrt())
                        .is_some());
            let biting = dry && flying && aggro_monster.is_none();
            let bite_sq = MONSTER_BITE_DISTANCE * MONSTER_BITE_DISTANCE;
            let stop_sq = if biting { bite_sq * 0.81 } else { STOP_SQ };
            if dry && !flying && !place {
                self.back_off(cx, thing, thing_pos, target_pos, delta);
            } else if distance_sq > stop_sq
                && g.is_none_or(|row| {
                    !self.gravity_unreachable(
                        cx,
                        row,
                        thing_pos,
                        target_pos,
                        aggro_monster,
                        target_entity,
                    )
                })
            {
                let to = match g {
                    None => target_pos - thing_pos,
                    Some(row) => self.gravity_aim(row, target_pos) - thing_pos,
                };
                let mut direction = Some(to);
                let dir_len = glen(to) as f64;
                if dir_len > 0.001 {
                    let d = to / dir_len as f32;
                    direction = if flying { Some(d) } else { self.flatten(d) };
                }
                let pace = crate::props::pace(props(cx.world, thing));
                match direction {
                    // Through an open portal pair: it holds its line on the
                    // aperture, and is never stuck.
                    Some(direction) if dir_len > 0.001 && via >= 0 => {
                        self.chase_stuck_pop(thing);
                        let step = direction * (MONSTER_MOVE_SPEED * pace) as f32 * delta as f32;
                        if let Some(moved) = self.try_step(cx, thing, thing_pos, step) {
                            let moved = self.landed(cx, thing, flying, thing_pos, moved);
                            set_pos_v(cx.world, thing, moved);
                        }
                    }
                    // By the map's navigation, if it says how.
                    Some(_)
                        if dir_len > 0.001
                            && self
                                .nav_walk(
                                    cx,
                                    thing,
                                    flying,
                                    thing_pos,
                                    target_pos,
                                    MONSTER_MOVE_SPEED * pace,
                                    delta,
                                )
                                .is_some() =>
                    {
                        self.chase_stuck_pop(thing);
                    }
                    Some(direction) if dir_len > 0.001 => {
                        let rec = self.chase_stuck.iter().find(|e| e.0 == thing).map(|e| e.1);
                        let out = self.stuck_step(
                            cx,
                            thing,
                            rec,
                            thing_pos,
                            direction,
                            &[MONSTER_MOVE_SPEED * pace, delta],
                            flying,
                            distance_sq.sqrt(),
                            self.pace.steps(delta),
                        );
                        self.chase_stuck_pop(thing);
                        if let Some(rec) = out.rec {
                            self.chase_stuck.push((thing, rec));
                        }
                        if let Some(moved) = out.moved {
                            let moved = self.landed(cx, thing, flying, thing_pos, moved);
                            set_pos_v(cx.world, thing, moved);
                        }
                    }
                    _ => self.chase_stuck_pop(thing),
                }
            } else {
                self.chase_stuck_pop(thing); // not stepping: not stuck
            }

            if place {
                set_render_flag(cx.world, thing, "is_shooting", Value::Bool(false));
                return;
            }

            // ---- Shooting ----
            let shoot_timer = {
                let st = self.states.get_mut(&thing).expect("state");
                st.shoot_timer -= delta;
                st.shoot_timer
            };
            let armed = !dry || (biting && distance_sq <= bite_sq);
            if shoot_timer <= 0.0 && has_los && armed {
                {
                    let st = self.states.get_mut(&thing).expect("state");
                    st.shoot_timer = MONSTER_SHOOT_INTERVAL;
                    st.anim_timer = MONSTER_SHOOT_ANIM_TIME;
                }
                let (shot_pos, shot_eye, shot_dist_sq) =
                    straight_shot.unwrap_or((target_pos, target_eye, distance_sq));
                self.monster_attack(
                    cx,
                    thing,
                    flying,
                    shot_pos,
                    aggro_monster,
                    shot_dist_sq,
                    monster_eye,
                    shot_eye,
                    false,
                    shot_legs,
                    via,
                );
            } else if shoot_timer <= 0.0 {
                self.states.get_mut(&thing).expect("state").shoot_timer = 0.1; // re-check soon
            }
            let shooting = match self.states.get_mut(&thing) {
                Some(st) if st.anim_timer > 0.0 => {
                    st.anim_timer -= delta;
                    true
                }
                _ => false,
            };
            set_render_flag(cx.world, thing, "is_shooting", Value::Bool(shooting));
        } else {
            self.out_of_sight(cx, thing, flying, delta, aggro_monster);
        }
    }

    /// A walker's gravity for one tick (the world's: under a gravity volume,
    /// `gravity_fall`): it falls to the ground under it, or stands on it.
    pub(crate) fn fall(&mut self, cx: &mut Cx, thing: Handle, delta: f64) {
        let thing_pos = pos32(cx.world, thing);
        let mut vel_y = self.states[&thing].vel_y;
        let (ground, hill) = terrain::ground_under(
            cx.grid,
            thing_pos.x as f64,
            thing_pos.z as f64,
            thing_pos.y as f64 + 10.0,
        );
        let half_height = get_f64_or(props(cx.world, thing), "sprite_height", 128.0) / 2.0;
        if let Some(ground_y) = ground {
            let foot_y = thing_pos.y as f64 - half_height;
            let (stands, rest) = terrain::stands(foot_y, vel_y, ground_y, hill);
            if !stands {
                vel_y += cx.gravity * delta;
                if vel_y < MONSTER_TERMINAL_VEL {
                    vel_y = MONSTER_TERMINAL_VEL;
                }
                let mut new_foot_y = foot_y + vel_y * delta;
                if new_foot_y <= ground_y {
                    new_foot_y = ground_y;
                    vel_y = 0.0;
                }
                set_pos(
                    cx.world,
                    thing,
                    [
                        thing_pos.x as f64,
                        new_foot_y + half_height,
                        thing_pos.z as f64,
                    ],
                );
            } else {
                let desired = ground_y + half_height;
                if (thing_pos.y as f64 - desired).abs() > rest {
                    set_pos(
                        cx.world,
                        thing,
                        [thing_pos.x as f64, desired, thing_pos.z as f64],
                    );
                }
                vel_y = 0.0;
            }
        }
        if let Some(st) = self.states.get_mut(&thing) {
            st.vel_y = vel_y;
        }
    }

    /// `_update_monster`'s "Out of sight" (or nobody to see).
    fn out_of_sight(
        &mut self,
        cx: &mut Cx,
        thing: Handle,
        flying: bool,
        delta: f64,
        aggro_monster: Option<Handle>,
    ) {
        if self.states[&thing].in_sight {
            self.states.get_mut(&thing).expect("state").in_sight = false;
            self.sight_lost(cx, thing, aggro_monster);
        }
        set_render_flag(cx.world, thing, "is_shooting", Value::Bool(false));
        if let Some(st) = self.states.get_mut(&thing) {
            st.anim_timer = 0.0;
        }
        // An aggro target out of range is dropped.
        if aggro_monster.is_some() {
            pop_prop(cx.world, thing, "_aggro_target");
        }
        self.chase_stuck_pop(thing);
        self.search(cx, thing, flying, delta);
    }

    // ---------------------------------------------------------------------
    // One monster's events -- shared by the per-monster and the dense paths
    // ---------------------------------------------------------------------

    /// The eye line of a monster under the world's gravity: its eye over
    /// its centre, the target monster's over its, or the player's camera.
    pub(crate) fn eye_line(
        &self,
        cx: &Cx,
        thing: Handle,
        thing_pos: Vec3,
        target_pos: Vec3,
        aggro: Option<Handle>,
    ) -> (Vec3, Vec3) {
        let monster_eye = v3(
            thing_pos.x as f64,
            thing_pos.y as f64 + monster_eye_rise(props(cx.world, thing)),
            thing_pos.z as f64,
        );
        let target_eye = match aggro {
            Some(a) => v3(
                target_pos.x as f64,
                target_pos.y as f64 + monster_eye_rise(props(cx.world, a)),
                target_pos.z as f64,
            ),
            None => v3(
                cx.player.pos.x as f64,
                cx.player.pos.y as f64 + cx.player.camera_height,
                cx.player.pos.z as f64,
            ),
        };
        (monster_eye, target_eye)
    }

    /// `_sight_gained(thing, aggro_monster)`.
    fn sight_gained(&mut self, cx: &mut Cx, thing: Handle, aggro_monster: Option<Handle>) {
        self.sight_changed_alert(cx, thing, true, aggro_monster);
        if aggro_monster.is_none() {
            cx.host.fire_output(cx.world, thing, "OnSeePlayer");
        }
        self.note(|| {
            let foe = aggro_monster.map_or("player".into(), |a| name_of(cx.world, a));
            format!("{} engaging enemy: {foe}", name_of(cx.world, thing))
        });
    }

    /// `_sight_lost(thing, aggro_monster, distance_sq)`.
    fn sight_lost(&mut self, cx: &mut Cx, thing: Handle, aggro_monster: Option<Handle>) {
        self.sight_changed_alert(cx, thing, false, aggro_monster);
        if !hunts_player(props(cx.world, thing)) {
            self.back_to_post(cx, thing);
        } else if aggro_monster.is_none() {
            cx.host.fire_output(cx.world, thing, "OnLostPlayer");
        }
        self.note(|| format!("{} lost target", name_of(cx.world, thing)));
    }

    /// `_monster_attack(...)`: one shot's effects (damage, projectile,
    /// sound, outputs). `table_crossfire` is the dense pass's crossfire;
    /// `legs`, for a shot through portal pair `via`, are the physical
    /// segments it flies, tested in that order; else the one line.
    #[allow(clippy::too_many_arguments)]
    fn monster_attack(
        &mut self,
        cx: &mut Cx,
        thing: Handle,
        flying: bool,
        target_pos: Vec3,
        aggro_monster: Option<Handle>,
        distance_sq: f64,
        monster_eye: Vec3,
        target_eye: Vec3,
        table_crossfire: bool,
        legs: Option<ShotLegs>,
        via: i32,
    ) {
        let p = props(cx.world, thing);
        let damage = p.get("damage").map_or(Some(20), py_int).unwrap_or(20);
        // The weapon it takes up for this shot, if it has any.
        let weapon = if crate::inventory::armed(p) {
            cx.host.weapon_shot(cx.world, thing, distance_sq.sqrt())
        } else {
            None
        };
        let damage = weapon.as_ref().map_or(damage, |w| w.damage);
        let flight = weapon.as_ref().and_then(|w| w.flight);
        if let Some(w) = &weapon {
            set_render_flag(cx.world, thing, "weapon_in_hand", Value::Str(w.id.into()));
            self.states.get_mut(&thing).expect("state").shoot_timer = w.interval;
        }
        let arm = weapon.as_ref().map_or("", |w| w.id);
        let mut bit = false;
        if flying || flight.is_some() {
            // ---- Flying monsters: bite if very close, else projectile ----
            // (and a walker's rocket)
            if flying
                && distance_sq <= MONSTER_BITE_DISTANCE * MONSTER_BITE_DISTANCE
                && aggro_monster.is_none()
            {
                bit = true;
                let bite = (damage as f64 * MONSTER_BITE_DAMAGE_MULT).trunc();
                let blow = Blow::new("melee", thing.into()).from(pos64(cx.world, thing));
                cx.host.damage_player(cx.world, bite, &blow);
            } else if let Some([(eye, at_a), _]) = legs {
                // Through the pair it flies its own checked entry leg, aimed
                // at the target's hit sphere; where that leg misses the
                // aperture or is walled, the eye line's.
                let centre = match aggro_monster {
                    Some(a) => pos64(cx.world, a),
                    None => cx.player.pos64(),
                };
                let at = usize::try_from(via)
                    .ok()
                    .and_then(|k| self.portal_projectile_aim(cx, k, eye, centre));
                self.spawn_monster_projectile(
                    cx,
                    thing,
                    at.unwrap_or(at_a),
                    damage,
                    Some(eye),
                    flight,
                    arm,
                );
            } else {
                self.spawn_monster_projectile(cx, thing, target_pos, damage, None, flight, arm);
            }
        } else {
            // ---- Human monsters: instant hitscan damage ----
            // Leg by leg (one leg for a straight shot): a barrel in the way
            // takes it; else, shooting at the player, a monster in the way.
            let line = [(monster_eye, target_eye)];
            let mut taken = false;
            let blow = Blow::new("bullet", thing.into())
                .with(arm)
                .from(pos64(cx.world, thing));
            for &(from, to) in legs.as_ref().map_or(&line[..], |l| &l[..]) {
                let start = [from.x as f64, from.y as f64, from.z as f64];
                let end = [to.x as f64, to.y as f64, to.z as f64];
                if cx
                    .host
                    .shot_hits_barrel(cx.world, thing, start, end, damage, arm)
                {
                    taken = true;
                    break;
                }
                if aggro_monster.is_some() {
                    continue;
                }
                // ---- Check for crossfire (Doom-style infighting) ----
                let row = if table_crossfire {
                    self.table.row_of.get(&thing).copied()
                } else {
                    None
                };
                let victim = match row {
                    Some(row) => self
                        .table
                        .crossfire(cx.world, row, start, end)
                        .map(|r| self.table.monsters[r]),
                    None => self.find_monster_in_crossfire(cx, thing, from, to),
                };
                if let Some(v) = victim {
                    self.apply_monster_damage(cx, v, damage, Some(thing), None, blow);
                    self.note(|| {
                        let [a, v] = [thing, v].map(|m| name_of(cx.world, m));
                        format!("CROSSFIRE: {a} hit {v} — infighting!")
                    });
                    taken = true;
                    break;
                }
            }
            if !taken {
                match aggro_monster {
                    // ---- Infighting: damage the aggro target monster ----
                    Some(aggro) => {
                        self.apply_monster_damage(cx, aggro, damage, Some(thing), None, blow);
                    }
                    None => cx.host.damage_player(cx.world, damage as f64, &blow),
                }
            }
        }
        let sound = weapon
            .as_ref()
            .map(|w| w.sound.as_str())
            .filter(|s| !s.is_empty());
        cx.host.queue_sound(
            sound.unwrap_or(monster_shoot_sound(if flying { "flying" } else { "human" })),
            0.6,
            thing,
        );
        cx.host.fire_output(cx.world, thing, "OnAttack");
        if !bit {
            self.spend_shot(cx, thing, weapon.as_ref().map_or(1, |w| w.ammo));
        }
        self.note(|| {
            let foe = aggro_monster.map_or("player".into(), |a| name_of(cx.world, a));
            format!(
                "{} attacks {foe} for {damage} damage (LOS clear)",
                name_of(cx.world, thing)
            )
        });
    }

    /// `_search(thing, state, mtype, delta, player_pos)`.
    fn search(&mut self, cx: &mut Cx, thing: Handle, flying: bool, delta: f64) {
        let can_walk = self.gravity.current.is_none_or(|g| self.g_may_walk(g));
        // Adrift in zero-g it still hears (and shows it), but walks nowhere.
        if self.alerts_search(cx, thing, flying, delta, can_walk) {
            return;
        }
        if !can_walk {
            return;
        }
        self.update_monster_patrol(cx, thing, flying, delta);
    }

    /// `_state_for(thing)`: its AI state, made (with its home) on first need.
    pub(crate) fn state_for(&mut self, world: &World, thing: Handle) -> &mut MonsterState {
        self.states.entry(thing).or_insert_with(|| {
            let mut st = MonsterState::new();
            record_home(world, thing, &mut st);
            st
        })
    }

    /// `_floor_clamp(thing, pos)`.
    pub fn floor_clamp(&mut self, cx: &mut Cx, thing: Handle, pos: Vec3) -> Vec3 {
        self.flyer_floor_checks += 1;
        let g = self.gravity.current.or_else(|| self.gravity_row_of(thing));
        if let Some(row) = g {
            return self.gravity_floor_clamp(cx.grid, row, pos);
        }
        let half = monster_sprite_height(props(cx.world, thing)) * 0.5;
        let at = terrain::ground_under(cx.grid, pos.x as f64, pos.z as f64, pos.y as f64 + half);
        if let Some(ground) = at.0 {
            if (pos.y as f64) - half < ground {
                return v3(pos.x as f64, ground + half, pos.z as f64);
            }
        }
        pos
    }

    // ---------------------------------------------------------------------
    // Monster infighting helpers
    // ---------------------------------------------------------------------

    /// `_find_closest_enemy_team_monster(thing, my_team, player_pos, max_range)`.
    pub(crate) fn find_closest_enemy(
        &mut self,
        cx: &mut Cx,
        thing: Handle,
        max_range: f64,
    ) -> Option<Handle> {
        if side(props(cx.world, thing)) == Side::None {
            return None; // takes no side
        }
        if self.enemy_batch(cx, max_range, false).is_some() {
            if let Some(&row) = self.table.row_of.get(&thing) {
                let same = usize::try_from(self.table.team[row]).is_ok_and(|code| {
                    team(props(cx.world, thing)) == Some(self.table.team_names[code].as_str())
                });
                if same && self.enemy_answered[row] {
                    let nearest = self.enemy_nearest.as_ref().map_or(-1, |n| n[row]);
                    return if nearest >= 0 {
                        Some(self.table.monsters[nearest as usize])
                    } else {
                        None
                    };
                }
            }
        }
        self.find_closest_enemy_scalar(cx.world, thing, max_range)
    }

    fn signature(&self, world: &World) -> Signature {
        let mut sig = Signature {
            rows: Vec::with_capacity(self.tick_monsters.len()),
            teams: Vec::new(),
        };
        for &h in &self.tick_monsters {
            let p = props(world, h);
            let code = match team(p) {
                Some(name) => match sig.teams.iter().position(|t| t == name) {
                    Some(i) => i as i32,
                    None => {
                        sig.teams.push(name.to_string());
                        sig.teams.len() as i32 - 1
                    }
                },
                None => -1,
            };
            sig.rows.push((
                h,
                truthy(p, "dead"),
                truthy(p, "hidden"),
                code,
                pos64(world, h),
            ));
        }
        sig
    }

    /// `self.signature(world) == *sig`, without building one: every row's
    /// team string equal to the one its code names is exactly the old
    /// per-row string comparison.
    fn signature_matches(&self, world: &World, sig: &Signature) -> bool {
        sig.rows.len() == self.tick_monsters.len()
            && self.tick_monsters.iter().zip(&sig.rows).all(|(&h, row)| {
                let p = props(world, h);
                let team_ok = match team(p) {
                    None => row.3 == -1,
                    Some(name) => row.3 >= 0 && sig.teams[row.3 as usize] == name,
                };
                row.0 == h
                    && team_ok
                    && row.1 == truthy(p, "dead")
                    && row.2 == truthy(p, "hidden")
                    && row.4 == pos64(world, h)
            })
    }

    /// `_enemy_batch(max_range, table)`: this tick's nearest enemy for
    /// every monster. `with_table` is the dense pass's call (`table=t`).
    fn enemy_batch(&mut self, cx: &mut Cx, max_range: f64, with_table: bool) -> Option<Vec<i32>> {
        let mut refresh_table = false;
        if self.enemy_ready {
            if self.enemy_range != max_range {
                return None;
            }
            if with_table {
                return self.enemy_nearest.clone();
            }
            if self
                .enemy_signature
                .as_ref()
                .is_some_and(|sig| self.signature_matches(cx.world, sig))
            {
                return self.enemy_nearest.clone();
            }
            self.enemy_ready = false;
            refresh_table = true;
        }
        self.enemy_ready = true;
        self.enemy_nearest = None;
        self.enemy_range = max_range;
        if !with_table {
            if self.tick_monsters.is_empty() {
                return None;
            }
            let same_rows = self.table.count == self.tick_monsters.len()
                && self.table.monsters[..self.table.count] == self.tick_monsters[..];
            if let Some(sig) = &self.enemy_signature {
                if !self.signature_matches(cx.world, sig) {
                    refresh_table = true;
                }
            }
            if refresh_table || !same_rows {
                let monsters = std::mem::take(&mut self.tick_monsters);
                self.table.gather(cx.world, &monsters);
                self.tick_monsters = monsters;
            }
        }
        let count = self.table.count;
        if count == 0 {
            return None;
        }
        let t = &self.table;
        let alive: Vec<bool> = (0..count).map(|r| !(t.dead[r] || t.hidden[r])).collect();
        self.enemy_answered = (0..count).map(|r| alive[r] && t.team[r] >= 0).collect();
        let sides: Vec<Side<i32>> = (0..count).map(|r| t.side(r)).collect();
        self.enemy_nearest = Some(nearest_enemy_rows(
            &t.pos[..count],
            &sides,
            &t.non_hostile[..count],
            &alive,
            max_range,
        ));
        self.enemy_signature = Some(self.signature(cx.world));
        self.enemy_nearest.clone()
    }

    /// `_find_closest_enemy_scalar(thing, my_team, max_range)`.
    pub(crate) fn find_closest_enemy_scalar(
        &self,
        world: &World,
        thing: Handle,
        max_range: f64,
    ) -> Option<Handle> {
        let me = side(props(world, thing));
        if me == Side::None {
            return None;
        }
        let my_pos = pos32(world, thing);
        let mut best_dist_sq = f64::INFINITY;
        let mut best = None;
        let max_range_sq = max_range * max_range;
        for &t in &self.tick_monsters {
            if t == thing {
                continue;
            }
            let p = props(world, t);
            if truthy(p, "dead") || truthy(p, "hidden") {
                continue;
            }
            let whom = Whom::Monster {
                side: side(p),
                non_hostile: truthy(p, "non_hostile"),
            };
            if !hostile(me, whom) {
                continue;
            }
            let diff = my_pos - pos32(world, t);
            let dist_sq = gdot(diff, diff) as f64;
            if dist_sq > max_range_sq {
                continue;
            }
            if dist_sq < best_dist_sq {
                best_dist_sq = dist_sq;
                best = Some(t);
            }
        }
        best
    }

    /// `_find_monster_in_crossfire(shooter, ray_start, ray_end)`.
    fn find_monster_in_crossfire(
        &self,
        cx: &Cx,
        shooter: Handle,
        ray_start: Vec3,
        ray_end: Vec3,
    ) -> Option<Handle> {
        let ray_dir = ray_end - ray_start;
        let ray_len = glen(ray_dir) as f64;
        if ray_len < 1.0 {
            return None;
        }
        let ray_dir = ray_dir / ray_len as f32;
        let mut best_t = ray_len;
        let mut best = None;
        let shooter_team = team(props(cx.world, shooter));
        for &t in &self.tick_monsters {
            if t == shooter {
                continue;
            }
            let p = props(cx.world, t);
            if truthy(p, "dead") || truthy(p, "hidden") {
                continue;
            }
            if let (Some(a), Some(b)) = (shooter_team, team(p)) {
                if a == b {
                    continue;
                }
            }
            let radius = 80.0f64;
            let at = pos64(cx.world, t);
            let center = v3(at[0], at[1] + monster_body_rise(p), at[2]);
            let oc = ray_start - center;
            let a = gdot(ray_dir, ray_dir) as f64;
            let b = 2.0 * gdot(oc, ray_dir) as f64;
            let c = gdot(oc, oc) as f64 - radius * radius;
            let disc = b * b - 4.0 * a * c;
            if disc < 0.0 {
                continue;
            }
            let hit_t = (-b - disc.sqrt()) / (2.0 * a);
            if 0.0 < hit_t && hit_t < best_t {
                best_t = hit_t;
                best = Some(t);
            }
        }
        best
    }

    /// `_apply_monster_damage(victim, damage, attacker, source)`, by `blow`,
    /// which the game's code is asked about first. False when it hurt
    /// nothing, as if it had never been struck.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_monster_damage(
        &mut self,
        cx: &mut Cx,
        victim: Handle,
        damage: i64,
        attacker: Option<Handle>,
        source: Option<[f64; 3]>,
        blow: Blow,
    ) -> bool {
        let Some(damage) = lands(cx, victim, damage, &blow) else {
            return false;
        };
        let health = props(cx.world, victim)
            .get("health")
            .map_or(Some(100), py_int)
            .unwrap_or(100);
        let new_health = health - damage;
        cx.world
            .set_thing_property(victim, "health", Value::Int(new_health));
        cx.host
            .fire_output_by(cx.world, victim, "OnDamaged", blow.by);
        self.note(|| {
            let from = attacker.map_or("?".into(), |a| name_of(cx.world, a));
            let v = name_of(cx.world, victim);
            format!(
                "Infighting: {v} took {damage} dmg from {from} (health {health} -> {new_health})"
            )
        });
        if new_health <= 0 {
            set_render_flag(cx.world, victim, "dead", Value::Bool(true));
            pop_prop(cx.world, victim, "is_shooting");
            pop_prop(cx.world, victim, "_aggro_target");
            self.died(cx, victim);
            cx.host.fire_output_by(cx.world, victim, "OnDeath", blow.by);
            self.note(|| format!("{} DIED", name_of(cx.world, victim)));
        } else if let Some(attacker) = attacker {
            // Retaliate: aggro toward the attacker (an investigation is over).
            cx.world
                .set_thing_property(victim, "_aggro_target", Value::Int(owner_key(attacker)));
            self.end_investigation(cx, victim);
            cx.world
                .set_thing_property(victim, "awake", Value::Bool(true));
            self.note(|| {
                let [v, a] = [victim, attacker].map(|m| name_of(cx.world, m));
                format!("{v} was shot by {a} and turns on it")
            });
        } else {
            let source = source.or_else(|| self.hurt_source(cx));
            self.hurt(cx, victim, source);
        }
        true
    }

    /// `_hurt_source()`.
    fn hurt_source(&self, cx: &Cx) -> Option<[f64; 3]> {
        if let Some(owner) = cx.host.projectile_damage_owner() {
            if cx.world.things.row(owner).is_some() {
                return Some(pos64(cx.world, owner));
            }
        }
        Some(cx.player.pos64())
    }

    /// `_spawn_monster_projectile(thing, target_pos, damage, owner_id)`.
    #[allow(clippy::too_many_arguments)]
    fn spawn_monster_projectile(
        &mut self,
        cx: &mut Cx,
        thing: Handle,
        target_pos: Vec3,
        damage: i64,
        start: Option<Vec3>,
        flight: Option<crate::host::Flight>,
        weapon: &'static str,
    ) {
        let p = props(cx.world, thing);
        let at = pos64(cx.world, thing);
        let start = start.unwrap_or_else(|| v3(at[0], at[1] + monster_eye_rise(p), at[2]));
        let mut direction = target_pos - start;
        let mut dir_len = glen(direction) as f64;
        if dir_len < 0.001 {
            direction = Vec3::new(0.0, 0.0, 1.0);
            dir_len = 1.0;
        }
        let direction = direction / dir_len as f32;
        let speed = flight.map_or(MONSTER_PROJECTILE_SPEED, |f| f.speed);
        let lifetime = flight.map_or(MONSTER_PROJECTILE_MAX_DIST / speed, |f| f.lifetime);
        let sprite = match p.get("projectile_sprite") {
            Some(Value::Str(s)) => s.clone(),
            _ => String::new(),
        };
        cx.host.spawn_projectile(ProjectileSpawn {
            pos: [start.x as f64, start.y as f64, start.z as f64],
            vel: [
                direction.x as f64 * speed,
                direction.y as f64 * speed,
                direction.z as f64 * speed,
            ],
            owner: thing,
            damage,
            lifetime,
            sprite,
            flight,
            weapon,
        });
    }

    // ---------------------------------------------------------------------
    // Walking
    // ---------------------------------------------------------------------

    /// `_monster_overlaps_wall(mx, my, mz, MONSTER_WALL_MARGIN)`.
    #[inline]
    pub fn overlaps_wall(&self, cx: &Cx, x: f64, y: f64, z: f64) -> bool {
        self.wall_test(cx, x, y, z).blocked
    }

    /// `_step_blocked(pos)`: the monster's body at `pos` meets a wall
    /// (stood along a gravity row's up, under a volume).
    #[inline]
    fn step_blocked(&self, cx: &Cx, pos: Vec3) -> bool {
        self.step_wall(cx, pos).blocked
    }

    /// [`Self::step_blocked`] on its way from `from`: by a hillside too.
    pub(crate) fn way_blocked(&self, cx: &Cx, thing: Handle, from: Vec3, to: Vec3) -> bool {
        self.step_blocked(cx, to) || self.hill_stops(cx, thing, from, to)
    }

    #[inline]
    fn step_wall(&self, cx: &Cx, pos: Vec3) -> Wall {
        if let Some(g) = self.gravity.current {
            return self.gravity_wall_v(cx.grid, g, pos);
        }
        self.wall_test(cx, pos.x as f64, pos.y as f64, pos.z as f64)
    }

    /// `_flatten(direction)`: a ground monster's walking direction --
    /// horizontal, or in its floor plane under a gravity volume.
    #[inline]
    pub(crate) fn flatten(&self, direction: Vec3) -> Option<Vec3> {
        match self.gravity.current {
            None => flatten_to_ground(direction),
            Some(g) => self.g_flatten(g, direction),
        }
    }

    /// `_ground_vector(to_pos, from_pos)`: along the ground (XZ, or a
    /// gravity row's floor plane).
    #[inline]
    pub(crate) fn ground_vec(&self, to: Vec3, from: Vec3) -> Vec3 {
        match self.gravity.current {
            None => ground_vector(to, from),
            Some(g) => self.g_planar(g, to - from),
        }
    }

    /// `_side_direction(direction, side, flyer)`: the unit way a stuck
    /// monster sidesteps (under a gravity volume: along the row's own up,
    /// and across it).
    pub(crate) fn side_dir(&self, direction: Vec3, side: i64, flyer: bool) -> Vec3 {
        let Some(g) = self.gravity.current else {
            return side_direction(direction, side, flyer);
        };
        let [ux, uy, uz] = self.g_up(g);
        let up = v3(ux, uy, uz);
        if flyer && side < 2 {
            return if side == 0 { up } else { -up };
        }
        let mut lateral = direction.cross(up);
        let mut length = glen(lateral);
        if (length as f64) < 1e-6 {
            let other = if (up.x as f64).abs() < 0.9 {
                Vec3::new(1.0, 0.0, 0.0)
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            };
            lateral = other.cross(up);
            length = glen(lateral);
        }
        lateral = lateral / length;
        if side % 2 == 0 {
            lateral
        } else {
            -lateral
        }
    }

    /// `_try_step(pos, step)`: where a step lands, sliding along walls.
    pub(crate) fn try_step(&self, cx: &Cx, thing: Handle, pos: Vec3, step: Vec3) -> Option<Vec3> {
        self.try_step_at(cx, thing, pos, step).0
    }

    /// [`Self::try_step`], and whether an open portal's mouth refused the
    /// step itself (`_way_refused`).
    fn try_step_at(&self, cx: &Cx, thing: Handle, pos: Vec3, step: Vec3) -> (Option<Vec3>, bool) {
        if let Some(g) = self.gravity.current {
            return self.gravity_try_step_at(cx.grid, g, pos, step);
        }
        let new_pos = pos + step;
        let wall = self.step_wall(cx, new_pos);
        if !wall.blocked && !self.hill_stops(cx, thing, pos, new_pos) {
            return (Some(new_pos), false);
        }
        let slide_x = Vec3::new(pos.x + step.x, pos.y, pos.z);
        if !self.way_blocked(cx, thing, pos, slide_x) {
            return (Some(slide_x), wall.refused);
        }
        let slide_z = Vec3::new(pos.x, pos.y, pos.z + step.z);
        if !self.way_blocked(cx, thing, pos, slide_z) {
            return (Some(slide_z), wall.refused);
        }
        (None, wall.refused)
    }

    /// `_stuck_step(store, key, pos, direction, factors, flyer, dist)` with
    /// the store's record passed in and handed back. `turns`: how many
    /// steps' time this one covers (`Pace::steps`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn stuck_step(
        &self,
        cx: &Cx,
        thing: Handle,
        rec: Option<StuckRec>,
        pos: Vec3,
        direction: Vec3,
        factors: &[f64],
        flyer: bool,
        dist: f64,
        turns: i64,
    ) -> Stepped {
        let sidestep = rec.is_some_and(|r| r.sidestep > 0);
        let way = match rec {
            Some(r) if sidestep => self.side_dir(direction, r.side, flyer),
            _ => direction,
        };
        let mut step = way;
        for f in factors {
            step = step * (*f as f32);
        }
        let (moved, way_refused) = self.try_step_at(cx, thing, pos, step);
        let mut progressed = false;
        if let Some(mv) = moved {
            let mut need = MONSTER_STUCK_PROGRESS;
            for f in factors {
                need *= f;
            }
            progressed = ((mv.x as f64 - pos.x as f64) * way.x as f64
                + (mv.y as f64 - pos.y as f64) * way.y as f64)
                + (mv.z as f64 - pos.z as f64) * way.z as f64
                >= need;
        }
        if way_refused && !progressed {
            // Held at a portal that refuses it for its size: never stuck.
            return Stepped {
                moved,
                free: moved.is_some(),
                rec: None,
            };
        }
        let mut rec = match rec {
            None => {
                if progressed {
                    return Stepped {
                        moved,
                        free: true,
                        rec: None,
                    };
                }
                StuckRec {
                    ticks: 0,
                    sidestep: 0,
                    side: 0,
                    dist,
                }
            }
            Some(mut r) => {
                if sidestep {
                    r.sidestep -= turns;
                    if !progressed {
                        r.side = (r.side + 1) % (if flyer { 4 } else { 2 });
                    }
                    return Stepped {
                        moved,
                        free: false,
                        rec: Some(r),
                    };
                } else if progressed {
                    if dist < r.dist - MONSTER_STUCK_CLEAR {
                        return Stepped {
                            moved,
                            free: true,
                            rec: None,
                        };
                    }
                    r.ticks = 0;
                    return Stepped {
                        moved,
                        free: false,
                        rec: Some(r),
                    };
                }
                r
            }
        };
        rec.blocked(turns);
        Stepped {
            moved,
            free: false,
            rec: Some(rec),
        }
    }
}

/// `_record_home(thing, state)`.
pub(crate) fn record_home(world: &World, thing: Handle, st: &mut MonsterState) {
    st.home = Some(pos64(world, thing));
    st.home_angle = get_f64_or(props(world, thing), "angle", 0.0);
}

/// `_side_direction(direction, side, flyer)` (no gravity volume).
pub(crate) fn side_direction(direction: Vec3, side: i64, flyer: bool) -> Vec3 {
    if flyer && side < 2 {
        return Vec3::new(0.0, if side == 0 { 1.0 } else { -1.0 }, 0.0);
    }
    let mut lateral = Vec3::new(-direction.z, 0.0, direction.x);
    if flyer {
        let length = glen(lateral);
        lateral = if (length as f64) >= 1e-6 {
            lateral / length
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
    }
    if side % 2 == 0 {
        lateral
    } else {
        -lateral
    }
}

/// Rows at which [`nearest_enemy_rows`] splits its rows across cores. Below
/// it the whole search is cheaper than handing work to the pool (512 rows,
/// two teams: ~130k pair distances, ~70 microseconds on one core).
pub const NEAREST_PARALLEL_MIN_ROWS: usize = 512;

/// Lanes of the vector argmin: eight independent first-minimum searches over
/// interleaved candidates, merged by (distance, index).
const LANES: usize = 8;

/// The packed positions of the candidates one search runs over (structure
/// of arrays, row order) and, for a mixed list, their teams.
struct Candidates {
    x: Vec<f32>,
    y: Vec<f32>,
    z: Vec<f32>,
    team: Vec<i32>,
    row: Vec<u32>,
}

impl Candidates {
    fn of(rows: impl Iterator<Item = usize>, p: &[[f32; 3]], team: &[i32], n: usize) -> Self {
        let mut c = Candidates {
            x: Vec::with_capacity(n),
            y: Vec::with_capacity(n),
            z: Vec::with_capacity(n),
            team: Vec::with_capacity(n),
            row: Vec::with_capacity(n),
        };
        for r in rows {
            c.x.push(p[r][0]);
            c.y.push(p[r][1]);
            c.z.push(p[r][2]);
            c.team.push(team[r]);
            c.row.push(r as u32);
        }
        c
    }

    /// The first candidate at the least float32 squared distance from `me`
    /// (`argmin`: the earliest on a tie; `d < best`, so NaN and +inf are
    /// never taken), skipping team `skip` when given. Each lane keeps the
    /// first minimum of its own candidates; the least (distance, index)
    /// over the lanes is then the first minimum overall.
    fn nearest(&self, me: [f32; 3], skip: Option<i32>) -> Option<usize> {
        match skip {
            None => self.scan::<false>(me, 0),
            Some(t) => self.scan::<true>(me, t),
        }
    }

    /// The lane loop, over whole chunks of [`LANES`] (no bounds checks, so
    /// it compiles to vector compares and selects), then the tail.
    #[inline(always)]
    fn scan<const MASK: bool>(&self, me: [f32; 3], skip: i32) -> Option<usize> {
        let mut bd = [f32::INFINITY; LANES];
        let mut bi = [u32::MAX; LANES];
        let chunks = self
            .x
            .chunks_exact(LANES)
            .zip(self.y.chunks_exact(LANES))
            .zip(self.z.chunks_exact(LANES))
            .zip(self.team.chunks_exact(LANES));
        let mut base = 0u32;
        for (((cx, cy), cz), ct) in chunks {
            let cx: &[f32; LANES] = cx.try_into().unwrap();
            let cy: &[f32; LANES] = cy.try_into().unwrap();
            let cz: &[f32; LANES] = cz.try_into().unwrap();
            let ct: &[i32; LANES] = ct.try_into().unwrap();
            for l in 0..LANES {
                let dx = me[0] - cx[l];
                let dy = me[1] - cy[l];
                let dz = me[2] - cz[l];
                let mut d = (dx * dx + dy * dy) + dz * dz;
                if MASK {
                    d = if ct[l] == skip { f32::INFINITY } else { d };
                }
                let take = d < bd[l];
                bd[l] = if take { d } else { bd[l] };
                bi[l] = if take { base + l as u32 } else { bi[l] };
            }
            base += LANES as u32;
        }
        let whole = base as usize;
        for i in whole..self.x.len() {
            if MASK && self.team[i] == skip {
                continue;
            }
            let l = i - whole;
            let dx = me[0] - self.x[i];
            let dy = me[1] - self.y[i];
            let dz = me[2] - self.z[i];
            let d = (dx * dx + dy * dy) + dz * dz;
            if d < bd[l] {
                bd[l] = d;
                bi[l] = i as u32;
            }
        }
        let mut best: Option<(f32, u32)> = None;
        for l in 0..LANES {
            if bi[l] == u32::MAX {
                continue;
            }
            let cand = (bd[l], bi[l]);
            best = match best {
                Some(b) if b.0 < cand.0 || (b.0 == cand.0 && b.1 < cand.1) => Some(b),
                _ => Some(cand),
            };
        }
        best.map(|(_, i)| i as usize)
    }
}

/// `_nearest_enemy_rows(pos, team_id, alive, max_range)`: each row's
/// nearest living enemy row, or -1 (float32 distances; the earliest row on
/// a tie, as `argmin`).
///
/// Every pair distance is the same float32 expression the Python kernel
/// evaluates, and the first minimum is kept exactly, so the answer does not
/// depend on how the work is laid out: with few teams each team searches a
/// packed list of its enemies only; with many, one list with the own team
/// masked (and the player's allies, who fight the teamless too, their own
/// list). Who is whose enemy is [`hostile`]'s to say. Rows are split across cores from [`NEAREST_PARALLEL_MIN_ROWS`];
/// each row's answer is computed alone, so the result is the same on any
/// number of threads.
pub fn nearest_enemy_rows(
    pos: &[[f64; 3]],
    side: &[Side<i32>],
    non_hostile: &[bool],
    alive: &[bool],
    max_range: f64,
) -> Vec<i32> {
    let count = pos.len();
    let mut nearest = vec![-1i32; count];
    let active: Vec<usize> = (0..count)
        .filter(|&r| alive[r] && side[r] != Side::None)
        .collect();
    if active.is_empty() {
        return nearest;
    }
    let limit = max_range as f32 * max_range as f32;
    let p: Vec<[f32; 3]> = pos
        .iter()
        .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
        .collect();
    // Both Python kernels (monolithic and by-team) compute the same float32
    // distances and take the first minimum over the same row order, so one
    // answer serves either crossover.
    let _ = (
        NEAREST_MONOLITHIC_SMALL_COUNT,
        NEAREST_MONOLITHIC_MIN_TEAMS,
        NEAREST_MONOLITHIC_TEAM_RATIO,
        NEAREST_MONOLITHIC_MAX_COUNT,
    );
    let mut sides: Vec<Side<i32>> = active.iter().map(|&r| side[r]).collect();
    sides.sort_unstable();
    sides.dedup();
    let allies = sides.contains(&Side::Player);
    if sides.len() < 2 && !allies {
        return nearest; // nobody has an enemy
    }
    let team: Vec<i32> = side
        .iter()
        .map(|s| if let Side::Team(t) = s { *t } else { -1 })
        .collect();
    let enemies_of = |me: Side<i32>| {
        let foe = |&r: &usize| {
            let whom = Whom::Monster {
                side: side[r],
                non_hostile: non_hostile[r],
            };
            alive[r] && hostile(me, whom)
        };
        Candidates::of((0..count).filter(foe), &p, &team, active.len())
    };
    // Few teams: one packed list per side, of its enemies only. Many: one
    // list of what any team fights (code -1 is no team's), the own team
    // masked, and the allies' own.
    let shared = (sides.len() > LANES).then(|| enemies_of(Side::Team(-1)));
    if shared.is_some() {
        sides.retain(|&s| s == Side::Player);
    }
    let lists: Vec<Candidates> = sides.iter().map(|&s| enemies_of(s)).collect();
    let answer: Vec<i32> = fio_par::map(&active, NEAREST_PARALLEL_MIN_ROWS, |&r| {
        let (list, skip) = match (sides.iter().position(|&s| s == side[r]), &shared) {
            (Some(k), _) => (&lists[k], None),
            (None, Some(list)) => (list, Some(team[r])),
            (None, None) => unreachable!("every side has a list"),
        };
        match list.nearest(p[r], skip) {
            Some(i) if best_within(list, i, p[r], limit) => list.row[i] as i32,
            _ => -1,
        }
    });
    for (k, &r) in active.iter().enumerate() {
        nearest[r] = answer[k];
    }
    nearest
}

/// `best <= max_range**2` for the chosen candidate (its distance recomputed
/// by the same expression).
fn best_within(list: &Candidates, i: usize, me: [f32; 3], limit: f32) -> bool {
    let dx = me[0] - list.x[i];
    let dy = me[1] - list.y[i];
    let dz = me[2] - list.z[i];
    (dx * dx + dy * dy) + dz * dz <= limit
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The original loop: every active row against every active row in row
    /// order, `d < best`.
    fn reference(
        pos: &[[f64; 3]],
        side: &[Side<i32>],
        non_hostile: &[bool],
        alive: &[bool],
        max_range: f64,
    ) -> Vec<i32> {
        let count = pos.len();
        let mut nearest = vec![-1i32; count];
        let active: Vec<usize> = (0..count)
            .filter(|&r| alive[r] && side[r] != Side::None)
            .collect();
        let limit = max_range as f32 * max_range as f32;
        let p: Vec<[f32; 3]> = pos
            .iter()
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
            .collect();
        for &r in &active {
            let (mut best, mut best_row, mut first) = (f32::INFINITY, -1i32, false);
            for c in (0..count).filter(|&c| alive[c]) {
                let foe = if side[r] == Side::Player {
                    side[c] != Side::Player && !non_hostile[c]
                } else {
                    side[c] != Side::None && side[c] != side[r]
                };
                if !foe {
                    continue;
                }
                first = true;
                let (dx, dy, dz) = (p[r][0] - p[c][0], p[r][1] - p[c][1], p[r][2] - p[c][2]);
                let d = (dx * dx + dy * dy) + dz * dz;
                if d < best {
                    best = d;
                    best_row = c as i32;
                }
            }
            if first && best <= limit {
                nearest[r] = best_row;
            }
        }
        nearest
    }

    #[test]
    fn nearest_enemy_matches_the_reference_on_any_layout_and_thread_count() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..60 {
            let n = [0, 1, 2, 7, 8, 9, 31, 64, 300, 700][case % 10];
            let teams = [1, 2, 3, 5, 8, 9, 40][case % 7] as u64;
            // Integer positions on a small grid: many exact ties.
            let pos: Vec<[f64; 3]> = (0..n)
                .map(|_| {
                    let mut v = [0.0; 3];
                    for x in v.iter_mut() {
                        *x = (next() % 9) as f64 * 16.0;
                    }
                    if next() % 97 == 0 {
                        v[1] = f64::NAN;
                    }
                    v
                })
                .collect();
            // Every other round of the cases with the player's allies.
            let allies = case / 10 % 2 == 1;
            let side: Vec<Side<i32>> = (0..n)
                .map(|_| match (next() % (teams + 1)) as i32 - 1 {
                    -1 => Side::None,
                    0 if allies => Side::Player,
                    t => Side::Team(t),
                })
                .collect();
            let calm: Vec<bool> = (0..n).map(|_| next() % 5 == 0).collect();
            let alive: Vec<bool> = (0..n).map(|_| next() % 7 != 0).collect();
            let range = [1e9, 64.0, 0.0, f64::INFINITY][case % 4];
            let want = reference(&pos, &side, &calm, &alive, range);
            assert_eq!(
                nearest_enemy_rows(&pos, &side, &calm, &alive, range),
                want,
                "case {case}"
            );
            let four =
                fio_par::with_threads(4, || nearest_enemy_rows(&pos, &side, &calm, &alive, range));
            assert_eq!(four, want, "case {case}, 4 threads");
        }
    }

    #[test]
    fn nearest_enemy_is_the_first_minimum_within_range() {
        let pos = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [-10.0, 0.0, 0.0],
            [5.0, 0.0, 0.0],
            [5000.0, 0.0, 0.0],
        ];
        let side = [0, 1, 1, 0, 1].map(Side::Team);
        let near = nearest_enemy_rows(&pos, &side, &[false; 5], &[true; 5], 1024.0);
        assert_eq!(near, vec![1, 3, 0, 1, -1]);
    }

    #[test]
    fn side_directions_follow_the_python() {
        let d = Vec3::new(0.0, 0.0, 1.0);
        assert_eq!(side_direction(d, 0, false), Vec3::new(-1.0, 0.0, 0.0));
        assert_eq!(side_direction(d, 1, false), Vec3::new(1.0, -0.0, -0.0));
        assert_eq!(side_direction(d, 0, true), Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(
            side_direction(Vec3::new(0.0, 1.0, 0.0), 2, true),
            Vec3::new(1.0, 0.0, 0.0)
        );
    }

    #[test]
    fn flatten_drops_the_vertical_and_rejects_overhead() {
        assert!(flatten_to_ground(Vec3::new(0.0, 1.0, 0.0)).is_none());
        let f = flatten_to_ground(Vec3::new(3.0, 9.0, 4.0)).unwrap();
        assert_eq!(f, Vec3::new(3.0 / 5.0, 0.0, 4.0 / 5.0));
    }
}

#[cfg(test)]
mod nearest_cost {
    use super::*;

    /// `cargo test --release -p fio-ai --lib nearest_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn nearest_kernel_cost() {
        for &n in &[256usize, 512, 1024, 4096] {
            let pos: Vec<[f64; 3]> = (0..n)
                .map(|i| [(i % 37) as f64 * 40.0, 160.0, (i / 37) as f64 * 40.0])
                .collect();
            let side: Vec<Side<i32>> = (0..n).map(|i| Side::Team((i % 2) as i32)).collect();
            let calm = vec![false; n];
            let alive = vec![true; n];
            let time = |threads: usize| {
                fio_par::with_threads(threads, || {
                    let mut best = f64::INFINITY;
                    for _ in 0..30 {
                        let t = std::time::Instant::now();
                        std::hint::black_box(nearest_enemy_rows(&pos, &side, &calm, &alive, 1e9));
                        best = best.min(t.elapsed().as_secs_f64() * 1e3);
                    }
                    best
                })
            };
            let (one, four) = (time(1), time(4));
            println!(
                "{n:6} rows  1 thread {one:8.3} ms  4 threads {four:8.3} ms  {:.2}x",
                one / four
            );
        }
    }
}

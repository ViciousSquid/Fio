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
use fio_world::{Handle, Kind, World};

use crate::blow::{lands, Blow};
use crate::constants::*;
use crate::crowd::Here;
use crate::debug::name_of;
use crate::host::{MonsterHost, PlayerView, ProjectileSpawn};
use crate::nearest::Best;
use crate::portal_sight::PortalSight;
use crate::portals::{mouth_clear, ShotLegs, Wall};
use crate::props::{get_f64_or, hostile, py_eq, Side, Whom};
use crate::rest::{Laid, Sleepers, Stirred};
use crate::roll::{side, Aggro, Fact, Queue, Roll, NO_SIDE};
use crate::state::{MonsterState, StuckRec};
use crate::table::{
    Floor, MonsterTable, MODE_ASLEEP, MODE_CHASE, MODE_DEAD, MODE_SCALAR, MODE_SEARCH,
    MODE_WAITING, TARGET_NONE, TARGET_PLAYER,
};
use crate::terrain;

/// `MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE`.
const SIGHT_SQ: f64 = MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE;
/// `MONSTER_STOP_DISTANCE * MONSTER_STOP_DISTANCE`.
const STOP_SQ: f64 = MONSTER_STOP_DISTANCE * MONSTER_STOP_DISTANCE;
/// Who keeps off gives way to whoever comes nearer than this share of it.
const KEEPS_OFF_FROM: f64 = 0.75;
/// Faster than this, units a second, no target is taken to move.
const AIM_FASTEST: f64 = 1500.0;
/// How much of what it sees in a step goes into what it thinks of the speed.
const AIM_LEARNS: f64 = 0.35;

/// `MonsterAI.KNOCKBACK_DRAG` and friends.
pub const KNOCKBACK_DRAG: f64 = 6.0;
pub const KNOCKBACK_MIN_SPEED: f64 = 8.0;
pub const KNOCKBACK_MAX_STEPS: i64 = 16;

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
/// In a column of players' ids: none.
const NOBODY: u32 = u32::MAX;

static EMPTY: std::sync::OnceLock<Map> = std::sync::OnceLock::new();

/// Whether monster `h` is out of the running world, by its record or parked.
pub(crate) fn hidden(world: &World, h: Handle) -> bool {
    world.things.row(h).is_some_and(|r| world.things.hidden(r))
}

/// Whether it is switched off, likewise.
pub(crate) fn disabled(world: &World, h: Handle) -> bool {
    world
        .things
        .row(h)
        .is_some_and(|r| world.things.disabled(r))
}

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

/// Whether one that stands nearer to a wall already, at `from`, than
/// [`MONSTER_WALL_MARGIN`] may step to `to`: if that is no nearer. It fell
/// there, or was put there, and every step would be too near for it. (So it
/// gets into no place narrower than the one it is in, and through no wall.)
fn leaves(grid: &SpatialGrid, from: Vec3, to: Vec3) -> bool {
    let near = |v: Vec3, margin: f64| {
        let [x, y, z] = [v.x, v.y, v.z].map(f64::from);
        grid.overlaps_wall(x, y, z, margin, PASS_MONSTERS)
    };
    if !near(from, MONSTER_WALL_MARGIN) || near(to, 0.0) {
        return false;
    }
    // How much room there is about it where it stands.
    let (mut room, mut half) = (0.0, MONSTER_WALL_MARGIN / 2.0);
    for _ in 0..8 {
        if !near(from, room + half) {
            room += half;
        }
        half /= 2.0;
    }
    !near(to, room)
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

/// No record in `chase_stuck`, and no row of the table.
const NO_RECORD: usize = usize::MAX;
const NO_ROW: usize = usize::MAX;

/// A row that the batch leaves something to do for on its own, and the
/// tick's columns of it.
struct Event {
    row: usize,
    scalar: bool,
    fired: bool,
    searches: bool,
    target: i32,
    dist_sq: f32,
    sight_changed: bool,
    in_sight: bool,
    target_pos: [f32; 3],
    via: i32,
    /// Where it stood as the pass began.
    pos: [f32; 3],
}

/// The monster AI of one session.
#[derive(Debug, Default)]
pub struct MonsterAi {
    /// `monster_states`.
    pub states: HashMap<Handle, MonsterState>,
    pub table: MonsterTable,
    /// Every monster of the map, and what its record says.
    pub roll: Roll,
    /// Whether a nearest enemy was asked for this tick.
    pub(crate) asked: bool,
    /// The rows gone over in the step at hand, in order.
    pub(crate) steps: Vec<u32>,
    /// Which those are, and what time each has (`crate::pace`).
    pub(crate) pace: crate::pace::Pace,
    pub(crate) sleepers: Sleepers,
    pub(crate) stirred: Stirred,
    pub(crate) laid: Laid,
    /// Scratch: sleepers something may wake.
    pub(crate) woken: Vec<u32>,
    /// By row: it sits out the step at hand, though it is its turn.
    held: Vec<bool>,
    /// By row: it is ticked on its own.
    scalar: Vec<bool>,
    sight_changed: Vec<bool>,
    /// By row: the pass that left it with its target in sight. Until that
    /// pass is over (`pass` moves on) it is `certain`, and nobody need open
    /// its state to know.
    pub(crate) sees: Vec<u64>,
    pub(crate) pass: u64,
    /// Where the debug build's checks have got to.
    #[cfg(debug_assertions)]
    pub(crate) checked: usize,
    /// Every monster that is not parked steps every time, whatever its tier:
    /// for the tests that compare with Python, whose monsters do.
    pub same_pace: bool,
    /// With several players: the one each monster is after, by id.
    quarry: HashMap<Handle, u32>,
    /// The same by row, or [`NOBODY`], of the roll's list of this generation.
    after: Vec<u32>,
    after_list: Option<u64>,
    /// `_knockback`: monster, vx, vz (insertion order).
    pub(crate) knockback: Vec<(Handle, f64, f64)>,
    /// Those in the air of their own rockets, and until which tick who has
    /// thought of it does not again ([`crate::leap`]).
    pub(crate) leaps: Vec<crate::leap::Leap>,
    pub(crate) leap_rest: HashMap<Handle, u64>,
    /// What stands in whose way, as they know it ([`crate::nav`]), and who has
    /// something over its head at the moment.
    pub(crate) blocks: HashMap<Handle, Vec<crate::nav::Stands>>,
    pub lifting: HashSet<Handle>,
    /// `_chase_stuck` (insertion order).
    pub(crate) chase_stuck: Vec<(Handle, StuckRec)>,
    /// Who is in it.
    pub(crate) is_stuck: HashSet<Handle>,
    /// Boxes (lowest corner, highest corner) that hurt the monsters that come
    /// into them: no walker steps off an edge into one.
    pub harmful: Vec<([f64; 3], [f64; 3])>,
    pub flyer_floor_checks: u64,
    /// `_path_nodes()`'s cache: (thing count, the PathNodes).
    pub(crate) nodes: crate::nodes::Nodes,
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
    /// The monsters looked at so far for the terrain (`crate::terrain`), and
    /// which list of them that was.
    pub(crate) settled: Vec<Handle>,
    pub(crate) settled_list: Option<u64>,
    /// The map's navigation, if it has one (`crate::nav`).
    pub nav: Option<Box<crate::nav::Nav>>,
}

/// The outcome of [`MonsterAi::stuck_step`].
pub(crate) struct Stepped {
    pub moved: Option<Vec3>,
    pub free: bool,
    pub rec: Option<StuckRec>,
}

/// `seconds` from one shot to the next: whoever shoots faster than monsters
/// do takes up to a third more each time, as nobody clicks like a clock. The
/// same in every replay.
fn uneven(seconds: f64, who: Handle, tick: u64) -> f64 {
    if seconds >= MONSTER_SHOOT_INTERVAL {
        return seconds;
    }
    seconds * (1.0 + crate::mindful::luck(who, tick) / 3.0)
}

impl MonsterAi {
    pub fn new() -> Self {
        let mut ai = MonsterAi {
            table: MonsterTable::new(),
            roll: Roll::new(),
            sleepers: Sleepers::new(),
            ..Default::default()
        };
        ai.alerts.rebuild = true;
        ai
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
            let f = self.fact(cx.world, monster);
            if f.dead || hidden(cx.world, monster) {
                return false;
            }
            let flying = f.flying;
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

    /// `MonsterAI.update(delta)`, over every monster of the map
    /// (`world_runtime.monster_things`).
    pub fn update(&mut self, cx: &mut Cx, delta: f64) {
        let several = cx.players.len() > 1;
        if match several {
            true => cx.players.iter().all(|p| p.dead),
            false => cx.player.dead,
        } {
            self.walked.clear();
            return;
        }
        self.refresh(cx.world);
        self.pace.begin(delta, self.same_pace);
        self.choose_steps(cx);
        self.settle_new(cx);
        let stage = fio_prof::Scope::new("ai: alerts");
        if self.nav.is_some() {
            self.nav_tick(cx);
            if !self.leaps.is_empty() {
                self.leap_tick(cx, delta);
            }
        }
        if several {
            self.choose_quarries(cx);
        } else if !self.quarry.is_empty() {
            self.quarry.clear();
            self.after_list = None;
        }
        self.alerts_tick(cx, delta);
        self.jump_tick(cx, delta);
        if !self.knockback.is_empty() {
            self.apply_knockback(cx, delta);
        }
        drop(stage);
        self.asked = false;
        // (Settled, carried, shoved, or shown to be alerted since.)
        self.sync(cx.world);
        self.choose_steps(cx);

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
            self.gather(cx.world);
            gathered = true;
            gravity_rows = self.gravity_select(cx, delta);
            // (Those a volume took or let go of.)
            self.choose_steps(cx);
        } else {
            self.gravity.idle(&mut self.table);
        }
        if let Some(rows) = gravity_rows {
            self.update_with_gravity(cx, dense, &rows, gathered);
        } else if !dense || !self.walked.is_empty() {
            self.update_with_gravity(cx, dense, &[], gathered);
        } else {
            self.update_dense(cx, gathered);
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

    /// The step at hand's rows, as things stand.
    fn choose_steps(&mut self, cx: &Cx) {
        self.stir(cx);
        #[cfg(debug_assertions)]
        {
            const AT_A_TIME: usize = 64;
            let (n, from) = (self.roll.monsters().len(), self.checked);
            fio_prof::tally::aside(|| {
                self.check_rest(cx, (0..n.min(AT_A_TIME)).map(|i| (from + i) % n));
            });
        }
        let mut steps = std::mem::take(&mut self.steps);
        self.pace.choose(cx.world, self.roll.monsters(), &mut steps);
        self.roll.rows_looked_at += steps.len() as u64;
        fio_prof::tally::rows(steps.len());
        self.table.goes_over(&steps);
        self.steps = steps;
    }

    /// Whether `thing` is after another monster: one that hurt it, or one of
    /// another side that is near.
    fn has_a_monster_to_fight(&mut self, cx: &mut Cx, thing: Handle) -> bool {
        let hurt_by = match self.fact(cx.world, thing).aggro {
            Aggro::On(a) => cx.world.things.row(a).is_some() && !self.fact(cx.world, a).dead,
            _ => false,
        };
        hurt_by
            || self
                .find_closest_enemy(cx, thing, MONSTER_SIGHT_RANGE)
                .is_some()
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
        let n = self.roll.monsters().len();
        if self.after_list != Some(self.roll.generation) {
            self.after_list = Some(self.roll.generation);
            let after = |h: &Handle| self.quarry.get(h).copied().unwrap_or(NOBODY);
            self.after = self.roll.monsters().iter().map(after).collect();
        }
        // Everybody that is not parked, asleep or not, and whether or not the
        // step is one of theirs: whom one is after hangs on whom it was after.
        // (A dense row each, and only when there are several players.)
        fio_prof::tally::rows(n);
        for row in 0..n {
            let has = Some(self.after[row]).filter(|&id| id != NOBODY);
            let had = has.and_then(|id| cx.players.iter().filter(fair).find(|p| p.id == id));
            let look = had.is_none() || (tick + row as u64) % QUARRY_TICKS == 0;
            if self.roll.parked[row] || !look {
                continue;
            }
            let h = self.roll.monsters()[row];
            let f = self.fact(cx.world, h);
            if f.dead || hidden(cx.world, h) {
                continue;
            }
            let at = pos32(cx.world, h);
            let eye = v3(at.x as f64, at.y as f64 + f.eye_rise, at.z as f64);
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
            let now = best.map(|b| b.2);
            if now == has {
                continue;
            }
            self.after[row] = now.unwrap_or(NOBODY);
            match now {
                Some(id) => self.quarry.insert(h, id),
                None => self.quarry.remove(&h),
            };
            // (Asleep, it may wake to this one.)
            self.sleepers.take(row);
            self.pace.stir(row);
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
        // (Those a game's code walked sit it out too.)
        self.held.resize(self.table.count, false);
        for h in &self.walked {
            if let Some(row) = self.roll.row(*h) {
                self.held[row] = true;
                self.pace.walked(row);
            }
        }
        let walked = |ai: &Self, row: usize| ai.walked.contains(&ai.roll.monsters()[row]);
        for &row in gravity_rows {
            self.held[row] = true;
        }
        if dense {
            self.update_dense(cx, gathered);
        } else {
            self.table.rows_read = 0;
            self.update_one_by_one(cx);
        }
        for h in &self.walked {
            if let Some(row) = self.roll.row(*h) {
                self.held[row] = false;
            }
        }
        for &row in gravity_rows {
            self.held[row] = false;
            // (Under a volume's gravity it is never at rest.)
            if self.pace.steps_now(row) && !walked(self, row) {
                self.gravity_update_row(cx, row, self.pace.delta(row));
            }
        }
    }

    /// Every row of the step on its own, as `notarget` has it.
    fn update_one_by_one(&mut self, cx: &mut Cx) {
        let steps = std::mem::take(&mut self.steps);
        for &row in &steps {
            let row = row as usize;
            if self.held[row] {
                continue;
            }
            let h = self.roll.monsters()[row];
            let things = |cx: &Cx| {
                let r = cx.world.things.row(h)?;
                Some((r, cx.world.things.revision[r], cx.world.things.pos[r]))
            };
            let before = things(cx);
            self.update_monster(cx, h, self.pace.delta(row));
            let Some((r, _, pos)) = things(cx).filter(|now| Some(*now) == before) else {
                continue;
            };
            // It did nothing: will it ever?
            let f = self.fact(cx.world, h);
            if cx.world.things.is_off(r) || (!f.dead && !f.awake && f.triggered) {
                self.pace.rest(row);
            } else if f.dead {
                self.lies(cx.grid, row, pos.to_array());
            } else if !f.awake && !self.peers(cx, h) {
                self.sleeps(row);
            }
        }
        self.steps = steps;
    }

    /// `_update_dense(monsters, delta, player_pos, sit_out, gathered)`, over
    /// the rows whose step it is, each for its own time (`crate::pace`).
    fn update_dense(&mut self, cx: &mut Cx, gathered: bool) {
        if !gathered {
            // (the gravity rows' tick gathered it already)
            fio_prof::scope!("ai: gathered");
            self.gather(cx.world);
        }
        let n = self.table.count;
        self.held.resize(n, false);
        self.scalar.resize(n, false);
        self.sight_changed.resize(n, false);
        self.pass += 1;
        self.sees.resize(n, 0);
        let steps = std::mem::take(&mut self.steps);
        self.step_rows(cx, &steps);
        self.pass += 1;
        for &row in &steps {
            self.scalar[row as usize] = false;
            self.sight_changed[row as usize] = false;
        }
        self.steps = steps;
    }

    fn step_rows(&mut self, cx: &mut Cx, steps: &[u32]) {
        let mut awake_rows: Vec<usize> = Vec::new();
        let mut dead_rows: Vec<usize> = Vec::new();
        let mut watching: Vec<usize> = Vec::new();
        for &row in steps {
            let row = row as usize;
            if self.held[row] {
                continue;
            }
            let t = &mut self.table;
            if t.hidden[row] || t.disabled[row] {
                // Hidden ones are never mid-shot; and that is all.
                if t.hidden[row] {
                    self.tidy(cx, row);
                }
                self.pace.rest(row);
            } else if t.dead[row] {
                t.uses(row, MODE_DEAD);
                dead_rows.push(row);
                self.tidy(cx, row);
            } else if t.awake[row] {
                awake_rows.push(row);
            } else if t.triggered[row] {
                t.uses(row, MODE_WAITING);
                t.keeps(row);
                self.pace.rest(row);
            } else if !t.wake_on_sight[row] {
                self.scalar[row] = true;
            } else {
                watching.push(row);
            }
        }
        // ---- Dead monsters fall, as one batch ----
        if !dead_rows.is_empty() {
            self.fall_dead(cx, &dead_rows);
        }

        // ---- Sleeping monsters: does anything wake them? ----
        let sided_asleep = self.sleepers.any_sided(&self.pace.turns_now());
        if !watching.is_empty() || sided_asleep {
            let mut woke: Vec<bool> = watching
                .iter()
                .map(|&row| {
                    if !hostile(side(self.table.side[row]), Whom::Player) {
                        return false; // the player is no enemy of an ally
                    }
                    let p = self.table.pos32(row);
                    let player32 = self.hunted(cx, self.table.monsters[row]).pos;
                    let d = [player32.x - p[0], player32.y - p[1], player32.z - p[2]];
                    ((d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]) <= SIGHT_SQ as f32
                })
                .collect();
            // (In the dark, or behind a wall: `crate::mindful`.)
            for (i, &row) in watching.iter().enumerate() {
                let h = self.table.monsters[row];
                if woke[i] && self.fact(cx.world, h).thinks {
                    self.hunt_for(cx, h);
                    woke[i] = self.makes_out_player(cx, h);
                }
            }
            let sided = |ai: &Self, row: usize| ai.table.side[row] != NO_SIDE;
            if sided_asleep
                || watching
                    .iter()
                    .zip(&woke)
                    .any(|(&row, &seen)| !seen && sided(self, row))
            {
                self.note_world(cx.world);
                for (i, &row) in watching.iter().enumerate() {
                    if !woke[i] && sided(self, row) {
                        woke[i] = self.nearest_of(row, MONSTER_SIGHT_RANGE).is_some();
                    }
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
                        self.wakes(cx.world, self.table.monsters[row]);
                    }
                }
            }
            for (i, &row) in watching.iter().enumerate() {
                if woke[i] {
                    self.scalar[row] = true;
                } else {
                    self.table.uses(row, MODE_ASLEEP);
                    if !self.peers(cx, self.table.monsters[row]) {
                        self.sleeps(row);
                    }
                }
            }
        }

        // ---- Awake monsters: which ticks are irregular? ----
        let mut aggro_row: Vec<i64> = Vec::with_capacity(awake_rows.len());
        let mut rows: Vec<usize> = Vec::with_capacity(awake_rows.len());
        for &row in &awake_rows {
            let h = self.table.monsters[row];
            // (What the table read, unless something wrote it since.)
            let f = self.fact(cx.world, h);
            if self.is_alone(cx, h, &f) {
                self.scalar[row] = true;
                continue;
            }
            let on = match f.aggro {
                Aggro::No => -1,
                Aggro::On(target) => match self.tabled(target) {
                    Some(tr) if !self.fact(cx.world, target).dead => tr as i64,
                    _ => {
                        self.scalar[row] = true;
                        continue;
                    }
                },
                Aggro::Lost => {
                    self.scalar[row] = true;
                    continue;
                }
            };
            rows.push(row);
            aggro_row.push(on);
        }
        for &row in steps {
            if self.scalar[row as usize] {
                self.table.uses(row as usize, MODE_SCALAR);
            }
        }
        if !rows.is_empty() {
            self.chase(cx, &rows, &aggro_row);
        }

        // ---- Irregular rows, events, search: in row order ----
        fio_prof::scope!("ai: one by one");
        // Those with any, and this tick's columns of them as the batch left
        // them (a row run through the per-monster path may re-gather the
        // table).
        let t = &self.table;
        let events: Vec<Event> = steps
            .iter()
            .map(|&row| row as usize)
            .filter(|&row| {
                self.scalar[row]
                    || t.fired[row]
                    || t.mode[row] == MODE_SEARCH
                    || self.sight_changed[row]
            })
            .map(|row| Event {
                row,
                scalar: self.scalar[row],
                fired: t.fired[row],
                searches: t.mode[row] == MODE_SEARCH,
                target: t.target[row],
                dist_sq: t.dist_sq[row],
                sight_changed: self.sight_changed[row],
                in_sight: t.in_sight[row],
                target_pos: t.target_pos[row],
                via: if self.portal_via_rows {
                    t.portal_via[row]
                } else {
                    -1
                },
                pos: t.stood[row],
            })
            .collect();
        for e in &events {
            let row = e.row;
            let thing = self.table.monsters[row];
            if e.scalar {
                self.update_monster(cx, thing, self.pace.delta(row));
                continue;
            }
            let f = self.fact(cx.world, thing);
            if f.dead {
                continue; // killed earlier in this tick
            }
            self.hunt_for(cx, thing);
            let aggro_monster = usize::try_from(e.target)
                .ok()
                .map(|target| self.table.monsters[target]);
            if e.sight_changed {
                if e.in_sight {
                    self.sight_gained(cx, thing, aggro_monster);
                } else {
                    self.sight_lost(cx, thing, aggro_monster);
                }
            }
            if e.fired {
                let target_pos = Vec3::from_array(e.target_pos);
                let eye = v3(
                    e.pos[0] as f64,
                    e.pos[1] as f64 + f.eye_rise,
                    e.pos[2] as f64,
                );
                let target_eye = match aggro_monster {
                    Some(a) => v3(
                        target_pos.x as f64,
                        target_pos.y as f64 + self.fact(cx.world, a).eye_rise,
                        target_pos.z as f64,
                    ),
                    // The player's image through a portal pair: its eye.
                    None if e.via >= 0 => v3(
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
                let legs = self.shot_legs.iter().find(|l| l.0 == row).map(|l| l.1);
                self.monster_attack(
                    cx,
                    thing,
                    f.flying,
                    target_pos,
                    aggro_monster,
                    e.dist_sq as f64,
                    eye,
                    target_eye,
                    true,
                    legs,
                    e.via,
                );
            }
            if e.searches {
                if aggro_monster.is_some() {
                    self.forgives(cx.world, thing);
                }
                self.search(cx, thing, f.flying, self.pace.delta(row));
            }
        }
        self.shot_legs.clear();
        self.table.python_rows = events.len();
    }

    /// Whether an awake monster is ticked on its own instead of in the batch,
    /// which only knows how to go for an enemy, shoot it, and search:
    ///
    /// * it was told to die, or to fight something by name, or is nobody's
    ///   enemy ([`Fact::regular`]);
    /// * it counts its shots, chooses among weapons or fetches pickups. While
    ///   it does none of that the batch could have it, but it would not fight
    ///   as it does: on its own it goes by who is still alive at its turn,
    ///   where the batch aims for all at once and wastes shots on the dying;
    /// * it goes by a navigation mesh;
    /// * it shoots at a pace of its own, keeps off its enemy or aims ahead;
    /// * it has a mind of its own ([`crate::mindful`]).
    ///
    /// (And for one step, whoever has just woken or had turned on somebody who
    /// is gone.) It is worked out from the fact of whoever the batch goes over
    /// anyway, so there is no list of them to keep.
    fn is_alone(&mut self, cx: &Cx, h: Handle, f: &Fact) -> bool {
        !f.regular()
            || f.is_supplied()
            || f.shoots_every != MONSTER_SHOOT_INTERVAL
            || f.keeps_off > 0.0
            || f.leads > 0.0
            || f.thinks
            || self.nav_has(cx.world, h)
    }

    /// Hidden and dead monsters are never mid-shot, nor show an icon.
    fn tidy(&mut self, cx: &mut Cx, row: usize) {
        let h = self.table.monsters[row];
        let f = self.fact(cx.world, h);
        self.holds_fire(cx.world, h);
        if f.icon {
            self.alerts_clear(cx, h);
        }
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
            let half = self.table.sprite_height[row] / 2.0;
            let g = terrain::over_slit(cx.grid, pos[0], pos[2], pos[1] - half, ground[i]);
            self.table.ground_y[row] = g;
            let vel = self.fact(cx.world, h).falling;
            let target_y = g + half;
            let has_ground = !g.is_nan();
            let falling = has_ground && pos[1] > target_y + 1.0;
            let settle = has_ground && !falling && (pos[1] - target_y).abs() > 1.0;
            let mut new_vel = 0.0;
            let mut out_y = pos[1];
            if falling {
                let delta = self.pace.delta(row);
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
            let slowed = self.falls_at(cx.world, h, new_vel);
            if falling || settle {
                let out = [pos[0], out_y, pos[2]];
                self.table.put(row, out);
                set_pos(cx.world, h, out);
            } else if !slowed {
                self.lies(cx.grid, row, pos);
            }
        }
    }

    /// `_chase(...)`: awake monsters with a regular tick: gravity, target,
    /// step, shot timers.
    #[allow(clippy::too_many_arguments)]
    fn chase(&mut self, cx: &mut Cx, rows: &[usize], aggro_row: &[i64]) {
        let k = rows.len();
        let n = self.table.count;
        let stage = fio_prof::Scope::new("ai: fall");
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
        let mut p32: Vec<[f32; 3]> = rows.iter().map(|&r| self.table.pos32(r)).collect();
        for (&row, &p) in rows.iter().zip(&p32) {
            self.table.stood[row] = p;
        }

        // ---- Gravity for ground monsters (one batched ground query) ----
        let mut gravity_y = vec![f64::NAN; k];
        let mut vel: Vec<f64> = rows.iter().map(|&r| self.table.vel_y[r]).collect();
        {
            let s = &mut self.scratch;
            s.x.clear();
            s.y.clear();
            s.z.clear();
            // (One that stands where it stood knows the ground under it.)
            let still = cx.grid.ground_stamp();
            let mut asked: Vec<usize> = Vec::new();
            for (i, &row) in rows.iter().enumerate() {
                let known = &self.table.floor[row];
                if !self.table.flying[row] && !(known.still == still && known.at == p32[i]) {
                    s.x.push(p32[i][0] as f64);
                    s.y.push(p32[i][1] as f64 + 10.0);
                    s.z.push(p32[i][2] as f64);
                    asked.push(i);
                }
            }
            if !asked.is_empty() {
                let (ground, on_terrain) = terrain::ground_under_batch(cx.grid, &s.x, &s.z, &s.y);
                for (j, &i) in asked.iter().enumerate() {
                    // (Under what moves it is asked for again.)
                    let moving = cx.grid.moving_over(s.x[j], s.z[j]);
                    let half = self.table.sprite_height[rows[i]] / 2.0;
                    let foot = p32[i][1] as f64 - half;
                    self.table.floor[rows[i]] = Floor {
                        at: p32[i],
                        still: if moving { u64::MAX } else { still },
                        ground: terrain::over_slit(cx.grid, s.x[j], s.z[j], foot, ground[j]),
                        hill: on_terrain.get(j).copied().unwrap_or(false),
                    };
                }
            }
            for (i, &row) in rows.iter().enumerate() {
                if self.table.flying[row] {
                    continue;
                }
                let Floor {
                    ground: g, hill, ..
                } = self.table.floor[row];
                self.table.ground_y[row] = g;
                let y = p32[i][1] as f64;
                let half = self.table.sprite_height[row] / 2.0;
                if g.is_nan() {
                    continue;
                }
                let foot = y - half;
                let (stands, rest) = terrain::stands(foot, vel[i], g, hill);
                if !stands {
                    let delta = self.pace.delta(row);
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
        for (i, &row) in rows.iter().enumerate() {
            self.table.vel_y[row] = vel[i];
            // The rest of the tick starts from where gravity left each monster.
            if !gravity_y[i].is_nan() {
                p32[i][1] = gravity_y[i] as f32;
            }
        }

        drop(stage);
        let stage = fio_prof::Scope::new("ai: target");
        // ---- Target: aggro monster, nearest enemy, else the player (an ally:
        // nobody) ----
        let mut target = vec![TARGET_PLAYER; k];
        let mut target_pos: Vec<[f32; 3]> = rows
            .iter()
            .map(|&row| self.hunted(cx, self.table.monsters[row]).pos.to_array())
            .collect();
        let mut asking: Vec<usize> = Vec::new();
        for (i, &row) in rows.iter().enumerate() {
            if aggro_row[i] >= 0 {
                target[i] = aggro_row[i] as i32;
            } else if self.table.side[row] != NO_SIDE {
                if !hostile(side(self.table.side[row]), Whom::Player) {
                    target[i] = TARGET_NONE;
                    target_pos[i] = p32[i];
                }
                asking.push(i);
            }
        }
        if !asking.is_empty() {
            self.note_world(cx.world);
            // Each answer is worked out alone: the same on any number of
            // threads.
            let this = &*self;
            let found = fio_par::map(&asking, crate::nearest::PARALLEL_MIN, |&i| {
                this.nearest_of(rows[i], MONSTER_SIGHT_RANGE)
            });
            for (&i, enemy) in asking.iter().zip(found) {
                if let Some(enemy) = enemy {
                    target[i] = enemy as i32;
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

        drop(stage);
        let stage = fio_prof::Scope::new("ai: sight, facing");
        // ---- Distance and sight, in the float32 the glm path used ----
        let mut dist_sq = vec![0f32; k];
        let mut in_sight = vec![false; k];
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
            let mode = if in_sight[i] { MODE_CHASE } else { MODE_SEARCH };
            self.table.uses(row, mode);
        }
        for i in 0..k {
            if in_sight[i] {
                let (dx, dz) = (target_pos[i][0] - p32[i][0], target_pos[i][2] - p32[i][2]);
                self.faces(cx.world, self.table.monsters[rows[i]], dx as f64, dz as f64);
            }
        }

        // ---- Step toward the target, sliding along walls ----
        drop(stage);
        let stage = fio_prof::Scope::new("ai: step");
        let mut fin = p32.clone();
        let mut stepped = vec![false; k];
        // The rows that tried a step (indices into `rows`), for _chase_stuck.
        let mut m: Vec<usize> = Vec::new();
        let mut direction: Vec<[f32; 3]> = Vec::new();
        let mut any_mover = false;
        // Which record of `chase_stuck` each of them has, and whose row each
        // record is (`NO_ROW`: it is to be forgotten).
        let mut stuck_of: Vec<usize> = Vec::new();
        let mut stuck_row: Vec<usize> = Vec::with_capacity(self.chase_stuck.len());
        for (key, _) in &self.chase_stuck {
            let row = self.tabled(*key);
            stuck_row.push(row.filter(|&row| row < n).unwrap_or(NO_ROW));
        }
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
            // Rows stuck or sidestepping (_stuck_step's records): the record
            // of each that tries a step, if it has one.
            stuck_of.resize(km, NO_RECORD);
            if !stuck_row.is_empty() {
                for (at, &row) in stuck_row.iter().enumerate() {
                    // (A row whose way runs through a pair holds its line on
                    // the aperture: never stuck.)
                    let trying = m.binary_search_by_key(&row, |&i| rows[i]);
                    if let Some(j) = trying.ok().filter(|&j| !through(m[j])) {
                        stuck_of[j] = at;
                    }
                }
                // _chase_side_ways: each sidestepping row's side way.
                for (at, &rec) in stuck_of.iter().enumerate() {
                    if rec == NO_RECORD || self.chase_stuck[rec].1.sidestep <= 0 {
                        continue;
                    }
                    let which = self.chase_stuck[rec].1.side;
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
            let paces: Vec<f64> = m.iter().map(|&i| self.table.speed[rows[i]]).collect();
            let s = &mut self.scratch;
            s.x.clear();
            s.y.clear();
            s.z.clear();
            let mut cand: Vec<[[f32; 3]; 3]> = Vec::with_capacity(km);
            for (j, &i) in m.iter().enumerate() {
                let d = direction[j];
                let speed = (MONSTER_MOVE_SPEED * paces[j]) as f32;
                let d32 = self.pace.delta(rows[i]) as f32;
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
            let walls = fio_prof::Scope::new("ai: walls");
            let mut blocked =
                cx.grid
                    .overlaps_wall_batch(&s.x, &s.y, &s.z, MONSTER_WALL_MARGIN, PASS_MONSTERS);
            drop(walls);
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
            // One that is too near a wall where it stands gets away from it.
            for j in 0..km {
                if !(0..3).all(|c| blocked[c * km + j]) || refused.binary_search(&j).is_ok() {
                    continue;
                }
                let from = Vec3::from_array(p32[m[j]]);
                let half = self.table.sprite_height[rows[m[j]]] / 2.0;
                let steep = cx.grid.monster_terrain().is_some();
                let out = |c: &usize| {
                    let to = Vec3::from_array(cand[j][*c]);
                    !(steep && terrain::too_steep(cx.grid, half, from, to))
                        && leaves(cx.grid, from, to)
                };
                if let Some(c) = (0..3).find(out) {
                    blocked[c * km + j] = false;
                }
            }
            // Nobody runs into a pit after an enemy on its other side.
            if !self.harmful.is_empty() {
                for (j, &i) in m.iter().enumerate() {
                    let row = rows[i];
                    if self.table.flying[row] {
                        continue;
                    }
                    let half = self.table.sprite_height[row] / 2.0;
                    for c in 0..3 {
                        let (from, to) = (Vec3::from_array(p32[i]), Vec3::from_array(cand[j][c]));
                        if !blocked[c * km + j] && self.falls_into_harm(cx, half, from, to) {
                            blocked[c * km + j] = true;
                        }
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
                let delta = self.pace.delta(rows[i]);
                progressed[j] = moved
                    && progress >= MONSTER_STUCK_PROGRESS * MONSTER_MOVE_SPEED * paces[j] * delta;
                // Held on a portal, or pressed against a mouth that refuses
                // it: it holds there, never stuck.
                progressed[j] |= through(i);
                if !progressed[j] && refused.binary_search(&j).is_ok() {
                    progressed[j] = true;
                    let rec = std::mem::replace(&mut stuck_of[j], NO_RECORD);
                    if rec != NO_RECORD {
                        stuck_row[rec] = NO_ROW;
                    }
                }
                all_progressed &= progressed[j];
            }
            if !stuck_row.is_empty() || !all_progressed {
                fio_prof::scope!("ai: stuck");
                self.chase_stuck_update(rows, &m, &progressed, &stuck_of, &mut stuck_row, &dist_sq);
            }
        }
        let _ = any_mover;
        if !stuck_row.is_empty() {
            // _chase_stuck_drop: forget the records of batched rows that did
            // not step this tick, and of monsters no longer in the table.
            for row in &mut stuck_row {
                let trying = m.binary_search_by_key(row, |&i| rows[i]);
                let trying = trying.is_ok_and(|j| !through(m[j]));
                if rows.binary_search(row).is_ok() && !trying {
                    *row = NO_ROW;
                }
            }
            let mut at = 0;
            // (Those begun this tick are behind the ones it began with.)
            let is_stuck = &mut self.is_stuck;
            self.chase_stuck.retain(|(h, _)| {
                at += 1;
                let stays = stuck_row.get(at - 1) != Some(&NO_ROW);
                stays || !is_stuck.remove(h)
            });
        }

        // ---- A flyer that moved down never sinks into the floor ----
        for (i, &row) in rows.iter().enumerate() {
            if !(stepped[i] && self.table.flying[row] && fin[i][1] < p32[i][1]) {
                continue;
            }
            let half = self.table.sprite_height[row] / 2.0;
            let fy = fin[i][1] as f64;
            let (x, z) = (fin[i][0] as f64, fin[i][2] as f64);
            let ground = terrain::floor_under(cx.grid, x, z, fy, half);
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
        drop(stage);
        fio_prof::scope!("ai: shots, written");
        let mut rays = 0;
        for (i, &row) in rows.iter().enumerate() {
            let mut shoot = self.table.shoot_timer[row];
            let mut anim = self.table.anim_timer[row];
            let delta = self.pace.delta(row);
            let mut fired = false;
            if in_sight[i] {
                let reach = bite_reach(self.table.sprite_height[row]);
                let bites = self.table.flying[row]
                    && self.table.portal_via[row] < 0
                    && self.table.dist_sq[row] as f64 <= reach * reach;
                if bites {
                    shoot = shoot.min(BITE_INTERVAL);
                }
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
                    shoot = match (fired, bites) {
                        (true, true) => BITE_INTERVAL,
                        (true, false) => MONSTER_SHOOT_INTERVAL,
                        _ => 0.1,
                    };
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
                self.table.put(row, out);
                set_pos(cx.world, h, out);
            }
            if let Some(st) = self.states.get_mut(&h) {
                st.shoot_timer = shoot;
                st.anim_timer = anim;
                st.in_sight = in_sight[i];
                if in_sight[i] {
                    self.sees[row] = self.pass;
                }
                if !self.table.flying[row] {
                    st.vel_y = vel[i];
                }
            }
            self.shoots(cx.world, h, shooting);
        }
        self.table.rays_cast = rays;
    }

    /// `_chase_stuck_update(...)`: `_stuck_step`'s bookkeeping for the rows
    /// that stepped. `stuck_of`: each one's record, `stuck_row`: each
    /// record's row, [`NO_ROW`] once it is free again.
    fn chase_stuck_update(
        &mut self,
        rows: &[usize],
        m: &[usize],
        progressed: &[bool],
        stuck_of: &[usize],
        stuck_row: &mut [usize],
        dist_sq: &[f32],
    ) {
        for (i, &at) in stuck_of.iter().enumerate() {
            let row = rows[m[i]];
            if at == NO_RECORD {
                if !progressed[i] {
                    let mut rec = StuckRec {
                        ticks: 0,
                        sidestep: 0,
                        side: 0,
                        dist: (dist_sq[m[i]] as f64).sqrt(),
                    };
                    rec.blocked(self.pace.steps(self.pace.delta(row)));
                    self.chase_stuck.push((self.table.monsters[row], rec));
                    self.is_stuck.insert(self.table.monsters[row]);
                }
                continue;
            }
            let (flying, turns) = (
                self.table.flying[row],
                self.pace.steps(self.pace.delta(row)),
            );
            let rec = &mut self.chase_stuck[at].1;
            if rec.sidestep > 0 {
                rec.sidestep -= turns;
                if !progressed[i] {
                    rec.side = (rec.side + 1) % (if flying { 4 } else { 2 });
                }
            } else if progressed[i] {
                if (dist_sq[m[i]] as f64).sqrt() < rec.dist - MONSTER_STUCK_CLEAR {
                    stuck_row[at] = NO_ROW;
                } else {
                    rec.ticks = 0;
                }
            } else {
                rec.blocked(turns);
            }
        }
    }

    pub(crate) fn chase_stuck_pop(&mut self, h: Handle) {
        if self.is_stuck.remove(&h) {
            self.chase_stuck.retain(|e| e.0 != h);
        }
    }

    // ---------------------------------------------------------------------
    // The per-monster reference path
    // ---------------------------------------------------------------------

    /// `_update_monster(thing, delta, player_pos)`.
    pub(crate) fn update_monster(&mut self, cx: &mut Cx, thing: Handle, delta: f64) {
        self.hunt_for(cx, thing);
        let f = self.fact(cx.world, thing);
        if hidden(cx.world, thing) {
            self.holds_fire(cx.world, thing);
            if f.icon {
                self.alerts_clear(cx, thing);
            }
            return;
        }
        if disabled(cx.world, thing) {
            return;
        }

        // ---- Dead monsters: sprite falls ----
        if f.dead {
            self.holds_fire(cx.world, thing);
            if f.icon {
                self.alerts_clear(cx, thing);
            }
            let mut vel_y = f.falling;
            let pos = pos64(cx.world, thing);
            match terrain::ground_under(cx.grid, pos[0], pos[2], pos[1]).0 {
                Some(ground_y) => {
                    let half = f.sprite_height / 2.0;
                    let foot = pos[1] - half;
                    let ground_y = terrain::over_slit(cx.grid, pos[0], pos[2], foot, ground_y);
                    let target_y = ground_y + half;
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
                        self.falls_at(cx.world, thing, vel_y);
                    } else {
                        if (pos[1] - target_y).abs() > 1.0 {
                            set_pos(cx.world, thing, [pos[0], target_y, pos[2]]);
                        }
                        self.falls_at(cx.world, thing, 0.0);
                    }
                }
                None => {
                    self.falls_at(cx.world, thing, 0.0);
                }
            }
            return;
        }

        // ---- Awake / triggered logic ----
        if !f.awake {
            if f.triggered {
                return; // scripted ambush: waits for its I/O trigger
            } else if !f.wake_on_sight {
                self.wakes(cx.world, thing);
            } else {
                let diff = cx.player.pos - pos32(cx.world, thing);
                let mut woke = f.hunts_player()
                    && (gdot(diff, diff) as f64) <= SIGHT_SQ
                    && (!f.thinks || self.makes_out_player(cx, thing));
                if !woke {
                    woke = self.nearest_foe(cx, thing).is_some();
                }
                if !woke && self.hear(cx, thing).is_some() {
                    woke = true;
                }
                if !woke {
                    return;
                }
                self.wakes(cx.world, thing);
            }
        }

        // ---- Kill input handling ----
        if f.has_kill && pop_prop(cx.world, thing, "_kill").is_some_and(|v| v.truthy()) {
            self.dies(cx.world, thing);
            self.holds_fire(cx.world, thing);
            self.died(cx, thing);
            self.note(|| format!("{} was killed by an input", name_of(cx.world, thing)));
            return;
        }

        let flying = f.flying;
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
        // (or out of a fight that is going badly: `crate::mindful`)
        if f.flees && !f.non_hostile && self.flees(cx, thing, flying, delta) {
            return;
        }
        if (f.seeks || f.flees) && self.errand(cx, thing, flying, delta) {
            return;
        }

        // ---- Notarget: skip all player-targeting when the cheat is on ----
        // (Rust only: it is the player whom they ignore, so one with another
        // monster to fight still fights it. In Python it stops as well.)
        if f.non_hostile || (cx.player.notarget && !self.has_a_monster_to_fight(cx, thing)) {
            self.shoots(cx.world, thing, false);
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
            // One that fights nobody and was told to walk somewhere does
            // that, whatever it sees on the way (Rust only, as `walk_to`
            // is): else a body stops it, and a player it sees from there
            // it follows for ever.
            if f.non_hostile && f.has_errand {
                self.end_investigation(cx, thing);
            } else if self.alerts_search(cx, thing, flying, delta, true) {
                return;
            }
            self.update_monster_patrol(cx, thing, flying, delta);
            return;
        }

        // ---- Target name override (set via I/O settarget input) ----
        let ally = !f.hunts_player();
        let mut override_target: Option<Vec3> = None;
        let mut target_entity: Option<Handle> = None;
        let named = self.fact(cx.world, thing).named;
        let kit = named.then(|| self.kit(cx.world, thing));
        match kit.as_ref().map(|k| k.target_name.as_str()) {
            None => {}
            Some(name) if !name.is_empty() => {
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
            if cx.world.things.kinds[row] == Kind::Monster && !cx.world.things.hidden(row) {
                if self.fact(cx.world, named).dead {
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
                match self.fact(cx.world, thing).aggro {
                    Aggro::No => {}
                    Aggro::On(a)
                        if cx.world.things.row(a).is_some() && !self.fact(cx.world, a).dead =>
                    {
                        aggro_monster = Some(a)
                    }
                    _ => self.forgives(cx.world, thing),
                }
                match aggro_monster {
                    Some(a) => pos32(cx.world, a),
                    None => {
                        match self.nearest_foe(cx, thing) {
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
        if f.leads > 0.0 && !place {
            self.follows_with_its_eyes(cx.world, thing, target_pos, delta);
        }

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
            // (Cast when there is a shot to be had.)
            None => true,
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

        let told = place || via >= 0 || (target_entity.is_some() && aggro_monster.is_none());
        let sees = !f.thinks || told || {
            let eyes = (monster_eye, target_eye);
            self.makes_out(cx, thing, thing_pos, target_pos, eyes)
        };
        // One that does not see them just now makes for where they were.
        let was = match f.thinks && !told {
            true => self.only_knows(thing),
            false => None,
        };
        let (target_pos, distance_sq, has_los) = match was {
            Some(at) => (at, gdot(thing_pos - at, thing_pos - at) as f64, false),
            None => (target_pos, distance_sq, has_los),
        };
        if distance_sq <= SIGHT_SQ && sees {
            let to = target_pos - thing_pos;
            if f.skill < 1.0 && !place {
                self.turns_after(cx, thing, to.x as f64, to.z as f64, delta);
            } else {
                self.faces(cx.world, thing, to.x as f64, to.z as f64);
            }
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
            // With nothing left to shoot a flyer closes in to bite, and a
            // walker backs away (`crate::supplies`).
            let dry = self.is_dry(cx, thing, distance_sq.sqrt());
            let biting = dry && flying;
            let bite_sq = MONSTER_BITE_DISTANCE * MONSTER_BITE_DISTANCE;
            // One that keeps off shoots from there, as long as it sees whom.
            let off = if flying && !place && !dry && has_los && via < 0 && g.is_none() {
                f.keeps_off
            } else {
                0.0
            };
            let stop_sq = if biting {
                bite_sq * 0.81
            } else {
                STOP_SQ.max(off * off)
            };
            let mut walks = distance_sq > stop_sq;
            let gives_way = distance_sq < {
                let near = off * KEEPS_OFF_FROM;
                near * near
            };
            if let Some(row) = g.filter(|_| walks && (!dry || flying || place)) {
                let off = self.gravity_unreachable(
                    cx,
                    row,
                    thing_pos,
                    target_pos,
                    aggro_monster,
                    target_entity,
                );
                // (Rust only: the map's navigation may know a way there.)
                if off && via < 0 {
                    let speed = MONSTER_MOVE_SPEED * f.speed;
                    self.nav_walk(cx, thing, flying, thing_pos, target_pos, speed, delta);
                }
                walks = !off;
            }
            if gives_way || (dry && !flying && !place) {
                self.back_off(cx, thing, thing_pos, target_pos, delta);
            } else if walks {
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
                let pace = f.speed;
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
                        let factors = [MONSTER_MOVE_SPEED * pace, delta];
                        let far = distance_sq.sqrt();
                        let moved =
                            self.steps_round(cx, thing, thing_pos, direction, factors, flying, far);
                        if let Some(moved) = moved {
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
                self.shoots(cx.world, thing, false);
                return;
            }

            // ---- Shooting ----
            let reach = bite_reach(f.sprite_height);
            let clear = |cx: &Cx| {
                has_los
                    && (aim.is_some() || cx.grid.has_line_of_sight(monster_eye, target_eye, true))
            };
            // One that uses weapons bites besides, as a player who flies does:
            // its mouth is its pistol, and it shoots on (owner).
            let besides = flying && f.armed();
            if besides {
                let st = self.states.get_mut(&thing).expect("state");
                st.bite_timer = (st.bite_timer - delta * f.fires).max(0.0);
                let ready = st.bite_timer <= 0.0 && via < 0 && distance_sq <= reach * reach;
                if ready && clear(cx) {
                    self.states.get_mut(&thing).expect("state").bite_timer = BITE_INTERVAL;
                    self.bites(cx, thing, aggro_monster);
                    cx.host.queue_sound(BITE_SOUND, 0.6, thing);
                    cx.host.fire_output(cx.world, thing, "OnAttack");
                }
            }
            let shoot_timer = {
                let st = self.states.get_mut(&thing).expect("state");
                // (A bite waits for no shot.)
                if flying && !besides && distance_sq <= reach * reach {
                    st.shoot_timer = st.shoot_timer.min(BITE_INTERVAL);
                }
                st.shoot_timer -= delta * f.fires;
                st.shoot_timer
            };
            let armed = !dry || (biting && distance_sq <= reach * reach);
            let mut shoots = shoot_timer <= 0.0 && armed && clear(cx);
            if f.thinks && shoot_timer <= 0.0 && armed {
                let to = target_pos - thing_pos;
                shoots = self.is_ready(cx.world, thing, shoots, to.x as f64, to.z as f64);
            }
            if shoots {
                {
                    let st = self.states.get_mut(&thing).expect("state");
                    st.shoot_timer = uneven(f.shoots_every, thing, self.alerts.tick);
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
            self.shoots(cx.world, thing, shooting);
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
        let half_height = self.fact(cx.world, thing).sprite_height / 2.0;
        if let Some(ground_y) = ground {
            let foot_y = thing_pos.y as f64 - half_height;
            let ground_y = terrain::over_slit(
                cx.grid,
                thing_pos.x as f64,
                thing_pos.z as f64,
                foot_y,
                ground_y,
            );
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
        self.shoots(cx.world, thing, false);
        if let Some(st) = self.states.get_mut(&thing) {
            st.anim_timer = 0.0;
        }
        // An aggro target out of range is dropped.
        if aggro_monster.is_some() {
            self.forgives(cx.world, thing);
        }
        // (One with a mind of its own goes round corners on its way too.)
        if !self.fact(cx.world, thing).thinks {
            self.chase_stuck_pop(thing);
        }
        if self.fact(cx.world, thing).remembers {
            self.recalls(cx, thing);
        }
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
            thing_pos.y as f64 + self.fact(cx.world, thing).eye_rise,
            thing_pos.z as f64,
        );
        let target_eye = match aggro {
            Some(a) => v3(
                target_pos.x as f64,
                target_pos.y as f64 + self.fact(cx.world, a).eye_rise,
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
        if !self.fact(cx.world, thing).hunts_player() {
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
        let f = self.fact(cx.world, thing);
        let damage = f.damage;
        // The weapon it takes up for this shot, if it has any.
        let stock = f.armed().then(|| self.stock(cx.world, thing));
        let mut weapon = stock
            .as_ref()
            .and_then(|s| cx.host.weapon_shot(s, distance_sq.sqrt()));
        let blast = weapon
            .as_ref()
            .and_then(|w| w.flight)
            .map_or(0.0, |w| f64::from(w.blast[1]));
        let mut stock = stock;
        if f.careful
            && blast > 0.0
            && self.blast_reaches(cx, thing, aggro_monster, monster_eye, target_eye, blast)
        {
            stock = stock.map(|s| s.without_blast());
            weapon = stock
                .as_ref()
                .and_then(|s| cx.host.weapon_shot(s, distance_sq.sqrt()));
        }
        // A flyer bites whom it touches (owner); one that uses weapons has
        // done so already (`besides`).
        let reach = bite_reach(f.sprite_height);
        let bit = flying && !f.armed() && legs.is_none() && distance_sq <= reach * reach;
        if bit {
            weapon = None;
        }
        let damage = match &weapon {
            Some(w) => w.damage,
            // The mouth of one that uses weapons is its pistol.
            None if flying && f.armed() => {
                (damage as f64 * PISTOL_DAMAGE as f64 / EVEN_DAMAGE).round() as i64
            }
            None => damage,
        };
        let flight = weapon.as_ref().and_then(|w| w.flight);
        if let (Some(w), Some(stock)) = (&weapon, &stock) {
            if stock.in_hand() != w.id {
                set_render_flag(cx.world, thing, "weapon_in_hand", Value::Str(w.id.into()));
            }
            self.states.get_mut(&thing).expect("state").shoot_timer =
                uneven(w.interval, thing, self.alerts.tick);
        }
        if bit {
            // (Whatever it shoots and how often.)
            self.states.get_mut(&thing).expect("state").shoot_timer = BITE_INTERVAL;
        }
        let arm = weapon.as_ref().map_or("", |w| w.id);
        // One that is not that good shoots past them now and then.
        let past = match f.skill < 1.0 && !bit {
            true => self.misses(cx.world, thing, monster_eye, target_eye),
            false => None,
        };
        let target_eye = past.unwrap_or(target_eye);
        // (A flyer with nothing better in reach uses its mouth.)
        let mouth = flying && weapon.is_none();
        if !mouth {
            let to = target_eye - monster_eye;
            let far = (to.x * to.x + to.y * to.y + to.z * to.z).sqrt().max(1.0);
            let (e, k) = (monster_eye, 36.0 / far);
            let at = [e.x + to.x * k, e.y + to.y * k, e.z + to.z * k];
            cx.host.flash(at.map(f64::from));
        }
        if mouth || flight.is_some() {
            // ---- Flying monsters: bite if very close, else projectile ----
            // (and anybody's rocket)
            if bit {
                self.bites(cx, thing, aggro_monster);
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
                let speed = flight.as_ref().map_or(MONSTER_PROJECTILE_SPEED, |f| f.speed);
                let at = match past {
                    Some(past) => past,
                    None => self.aims_ahead(cx, thing, monster_eye, target_pos, speed),
                };
                self.spawn_monster_projectile(cx, thing, at, damage, None, flight, arm);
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
                    self.roll.row(thing)
                } else {
                    None
                };
                let victim = match row {
                    Some(row) => self
                        .crossfire(cx.world, row, start, end)
                        .map(|r| self.table.monsters[r]),
                    None => self.find_monster_in_crossfire(cx, thing, from, to),
                };
                if let Some(v) = victim {
                    if self.apply_monster_damage(cx, v, damage, Some(thing), None, blow) {
                        cx.host
                            .bleeds(cx.world, v, pos64(cx.world, thing), Some(arm));
                    }
                    self.note(|| {
                        let [a, v] = [thing, v].map(|m| name_of(cx.world, m));
                        format!("CROSSFIRE: {a} hit {v} — infighting!")
                    });
                    taken = true;
                    break;
                }
            }
            if !taken && past.is_none() {
                match aggro_monster {
                    // ---- Infighting: damage the aggro target monster ----
                    Some(aggro) => {
                        if self.apply_monster_damage(cx, aggro, damage, Some(thing), None, blow) {
                            let from = pos64(cx.world, thing);
                            cx.host.bleeds(cx.world, aggro, from, Some(arm));
                        }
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
            sound.unwrap_or(match (bit, flying) {
                (true, _) => BITE_SOUND,
                (_, true) => monster_shoot_sound("flying"),
                _ => monster_shoot_sound("human"),
            }),
            0.6,
            thing,
        );
        cx.host.fire_output(cx.world, thing, "OnAttack");
        // (One that uses weapons has its mouth where a walker has a pistol,
        // which costs no shots.)
        if !bit && !(mouth && f.armed()) {
            match weapon.as_ref().filter(|w| w.rockets) {
                Some(w) => self.spend_rockets(cx, thing, w.ammo),
                None => self.spend_shot(cx, thing, weapon.as_ref().map_or(1, |w| w.ammo)),
            }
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
        let half = self.fact(cx.world, thing).sprite_height * 0.5;
        let [x, y, z] = [pos.x, pos.y, pos.z].map(f64::from);
        if let Some(ground) = terrain::floor_under(cx.grid, x, z, y, half) {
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
        let me = self.fact(cx.world, thing);
        if me.side == NO_SIDE {
            return None; // takes no side
        }
        self.columns_for_asking(cx.world);
        let row = self.roll.row(thing)?;
        let t = &self.table;
        let as_read = t.side[row] == me.side && !(t.dead[row] || t.hidden[row] || t.parked[row]);
        let found = match as_read {
            true => self.nearest_of(row, max_range),
            false => self.nearest_now(cx.world, row, max_range),
        };
        found.map(|row| self.roll.monsters()[row])
    }

    /// The World is noted as it is now, for [`Self::columns_for_asking`].
    fn note_world(&mut self, world: &mut World) {
        self.sync(world);
        self.note_asked(world);
        self.asked = true;
    }

    /// The table ready for a monster of its own to ask for its nearest enemy:
    /// gathered again if anything that matters has changed since one last
    /// asked, or if others are parked than were when it was gathered. (What was
    /// asked first in a tick finds it as it is.)
    fn columns_for_asking(&mut self, world: &mut World) {
        self.sync(world);
        let news = !self.note_asked(world);
        if (std::mem::replace(&mut self.asked, true) && news) || self.is_of_others() {
            self.gather(world);
        }
    }

    /// The nearest living enemy of the monster in `row` within `range`, the
    /// first of those as near, all of them where the table has them. (After
    /// a [`MonsterAi::sync`].)
    pub(crate) fn nearest_of(&self, row: usize, range: f64) -> Option<usize> {
        let t = &self.table;
        let me = side(t.side[row]);
        // (Those that are not as the table has them are asked apart.)
        let mut best = self.nearest_from(t.pos[row], me, range, |h| {
            !self.roll.is_queued(Queue::Table, h.row as usize)
        });
        for &r in self.roll.waiting(Queue::Table) {
            let o = r as usize;
            let whom = Whom::Monster {
                side: side(t.side[o]),
                non_hostile: t.non_hostile[o],
            };
            best.offer(t.pos[o], r, || {
                !(t.dead[o] || t.hidden[o] || t.parked[o]) && hostile(me, whom)
            });
        }
        best.row()
    }

    /// `_find_closest_enemy_scalar(thing, my_team, max_range)`: the same, all
    /// of them where the World has them.
    pub(crate) fn nearest_now(&self, world: &World, row: usize, range: f64) -> Option<usize> {
        let h = self.roll.monsters()[row];
        let me = side(self.fact(world, h).side);
        let other = |h: &Here| h.row as usize != row;
        self.nearest_from(pos64(world, h), me, range, other).row()
    }

    /// The nearest to `at` of the living whom `me` goes for, and of whom `f`
    /// is so.
    fn nearest_from(
        &self,
        at: [f64; 3],
        me: Side<u32>,
        range: f64,
        f: impl Fn(&Here) -> bool,
    ) -> Best {
        let foe = |side_of: u32, non_hostile: bool| {
            let side = side(side_of);
            hostile(me, Whom::Monster { side, non_hostile })
        };
        let mut best = Best::within(at, range);
        if !self.roll.living.sides().any(|side| foe(side, false)) {
            return best; // nobody has an enemy
        }
        self.roll.living.outward(
            at,
            &mut best,
            |side| !foe(side, false),
            |best, h| {
                best.offer(h.pos, h.row, || {
                    !h.hidden && foe(h.side, h.non_hostile) && f(h)
                });
            },
            |best, least| best.reaches(least),
        );
        best
    }

    /// `_find_monster_in_crossfire(shooter, ray_start, ray_end)`.
    fn find_monster_in_crossfire(
        &mut self,
        cx: &mut Cx,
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
        let own = self.fact(cx.world, shooter).side;
        let me = self.roll.row(shooter);
        self.sync(cx.world);
        let mut best = (ray_len, usize::MAX);
        let radius = 80.0f64;
        let pad = radius + 1.0;
        let (a, b) = (ray_start, ray_end);
        let lo = [a.x.min(b.x), a.z.min(b.z)].map(|v| f64::from(v) - pad);
        let hi = [a.x.max(b.x), a.z.max(b.z)].map(|v| f64::from(v) + pad);
        self.roll.living.each(lo, hi, |h| {
            let row = h.row as usize;
            if h.hidden || Some(row) == me || (own != NO_SIDE && h.side == own) {
                return;
            }
            let rise = MONSTER_BODY_RISE * self.roll.fact(row).sprite_height;
            let center = v3(h.pos[0], h.pos[1] + rise, h.pos[2]);
            let oc = ray_start - center;
            let a = gdot(ray_dir, ray_dir) as f64;
            let b = 2.0 * gdot(oc, ray_dir) as f64;
            let c = gdot(oc, oc) as f64 - radius * radius;
            let disc = b * b - 4.0 * a * c;
            if disc < 0.0 {
                return;
            }
            let hit_t = (-b - disc.sqrt()) / (2.0 * a);
            // (The first of those as near.)
            if 0.0 < hit_t && hit_t < ray_len && (hit_t, row) < best {
                best = (hit_t, row);
            }
        });
        self.roll.monsters().get(best.1).copied()
    }

    /// Whether a shot from `eye` to `target` that blasts `radius` wide does
    /// what its shooter would be sorry for: a friend is in the blast or on
    /// the line, or anybody so near on it that the blast comes back.
    fn blast_reaches(
        &mut self,
        cx: &mut Cx,
        shooter: Handle,
        foe: Option<Handle>,
        eye: Vec3,
        target: Vec3,
        radius: f64,
    ) -> bool {
        const BODY: f64 = 80.0;
        let reach = radius * 1.25;
        let f = self.fact(cx.world, shooter);
        let way = target - eye;
        let long = f64::from(glen(way)).max(1.0);
        let minds = |at: Vec3, friend: bool| {
            let on = f64::from(gdot(at - eye, way)) / long;
            let off = f64::from(glen(at - eye - way * (on / long) as f32));
            let ahead = on > 0.0 && on < long && off < BODY;
            (friend && f64::from(glen(at - target)) < reach) || (ahead && (friend || on < reach))
        };
        self.sync(cx.world);
        let (me, him) = (self.roll.row(shooter), foe.and_then(|a| self.roll.row(a)));
        let mut found = false;
        let lo = [eye.x.min(target.x), eye.z.min(target.z)].map(|v| f64::from(v) - reach);
        let hi = [eye.x.max(target.x), eye.z.max(target.z)].map(|v| f64::from(v) + reach);
        self.roll.living.each(lo, hi, |h| {
            let row = Some(h.row as usize);
            if !h.hidden && row != me && row != him {
                let friend = f.side != NO_SIDE && h.side == f.side;
                found |= minds(v3(h.pos[0], h.pos[1], h.pos[2]), friend);
            }
        });
        // The players: friends of who does not hunt them.
        let player = foe.is_some() && !cx.player.notarget;
        let [x, y, z] = cx.player.pos64();
        found || (player && minds(v3(x, y, z), !f.hunts_player()))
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
        let had = self.fact(cx.world, victim);
        let health = had.health;
        let new_health = health - damage;
        cx.host.about_to_change(victim, (health, had.ammo));
        self.set_key(cx.world, victim, "health", Value::Int(new_health), |f| {
            f.health = new_health;
        });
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
            self.dies(cx.world, victim);
            self.holds_fire(cx.world, victim);
            self.forgives(cx.world, victim);
            self.died(cx, victim);
            cx.host.fire_output_by(cx.world, victim, "OnDeath", blow.by);
            self.note(|| format!("{} DIED", name_of(cx.world, victim)));
        } else if let Some(attacker) = attacker {
            // Retaliate: aggro toward the attacker (an investigation is over).
            self.turns_on(cx.world, victim, attacker);
            self.end_investigation(cx, victim);
            self.wakes(cx.world, victim);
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
    pub(crate) fn spawn_monster_projectile(
        &mut self,
        cx: &mut Cx,
        thing: Handle,
        target_pos: Vec3,
        damage: i64,
        start: Option<Vec3>,
        flight: Option<crate::host::Flight>,
        weapon: &'static str,
    ) {
        let at = pos64(cx.world, thing);
        let rise = self.fact(cx.world, thing).eye_rise;
        let start = start.unwrap_or_else(|| v3(at[0], at[1] + rise, at[2]));
        let mut direction = target_pos - start;
        let mut dir_len = glen(direction) as f64;
        if dir_len < 0.001 {
            direction = Vec3::new(0.0, 0.0, 1.0);
            dir_len = 1.0;
        }
        let direction = direction / dir_len as f32;
        let speed = flight.map_or(MONSTER_PROJECTILE_SPEED, |f| f.speed);
        let lifetime = flight.map_or(MONSTER_PROJECTILE_MAX_DIST / speed, |f| f.lifetime);
        let sprite = self.kit(cx.world, thing).projectile_sprite.clone();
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
        self.step_blocked(cx, to)
            || self.hill_stops(cx, thing, from, to)
            || self.steps_into_harm(cx, thing, from, to)
    }

    /// Whether a walker whose middle is `half` above its feet leaves the floor
    /// with this step and lands in one of the `harmful` boxes. (One that is
    /// falling already goes where it goes.)
    fn falls_into_harm(&self, cx: &Cx, half: f64, from: Vec3, to: Vec3) -> bool {
        let (x, z) = (f64::from(to.x), f64::from(to.z));
        let feet = f64::from(to.y) - half;
        let below = |(lo, hi): &&([f64; 3], [f64; 3])| {
            hi[1] <= feet && lo[0] <= x && x <= hi[0] && lo[2] <= z && z <= hi[2]
        };
        let Some(top) = self.harmful.iter().filter(below).map(|b| b.1[1]).reduce(f64::max) else {
            return false;
        };
        let over = |at: Vec3| {
            let up = f64::from(at.y) + 10.0;
            let floor = terrain::ground_under(cx.grid, f64::from(at.x), f64::from(at.z), up).0;
            floor.is_none_or(|floor| floor < top)
        };
        over(to) && !over(from)
    }

    /// [`Self::falls_into_harm`] for `thing`.
    pub(crate) fn steps_into_harm(&self, cx: &Cx, thing: Handle, from: Vec3, to: Vec3) -> bool {
        if self.harmful.is_empty() || self.fact(cx.world, thing).flying {
            return false;
        }
        self.falls_into_harm(cx, self.fact(cx.world, thing).sprite_height / 2.0, from, to)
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

    /// `monster` watches how its target moves, which is now at `at`.
    fn follows_with_its_eyes(&mut self, w: &World, monster: Handle, at: Vec3, delta: f64) {
        let at = [f64::from(at.x), f64::from(at.y), f64::from(at.z)];
        let st = self.state_for(w, monster);
        if let Some(was) = st.aim_at.replace(at).filter(|_| delta > 0.0) {
            let vel: [f64; 3] = std::array::from_fn(|k| (at[k] - was[k]) / delta);
            // (Nobody is that fast: it is somebody else, or came by a portal.)
            let jumped = vel.iter().map(|v| v * v).sum::<f64>() > AIM_FASTEST * AIM_FASTEST;
            st.aim_vel = std::array::from_fn(|k| match jumped {
                true => 0.0,
                false => st.aim_vel[k] + (vel[k] - st.aim_vel[k]) * AIM_LEARNS,
            });
        }
    }

    /// Where `monster` aims a shot from `eye` that flies at `speed`, at a
    /// target now at `at`: where that will be by then, as far as the monster
    /// aims ahead, unless something is in the way there.
    fn aims_ahead(&mut self, cx: &Cx, monster: Handle, eye: Vec3, at: Vec3, speed: f64) -> Vec3 {
        let leads = self.fact(cx.world, monster).leads;
        if leads <= 0.0 || speed <= 0.0 {
            return at;
        }
        let vel = self.state_for(cx.world, monster).aim_vel;
        let vel = v3(vel[0], vel[1], vel[2]) * leads as f32;
        let mut to = at;
        // (The way there is longer or shorter by then: twice is near enough.)
        for _ in 0..2 {
            let way = to - eye;
            to = at + vel * (glen(way) / speed as f32);
        }
        match cx.grid.has_line_of_sight(eye, to, true) {
            true => to,
            false => at,
        }
    }

    /// `monster` bites `foe`, or the player it hunts.
    fn bites(&mut self, cx: &mut Cx, monster: Handle, foe: Option<Handle>) {
        let from = pos64(cx.world, monster);
        let blow = Blow::new("melee", monster.into()).from(from);
        match foe {
            Some(foe) => {
                if self.apply_monster_damage(cx, foe, BITE_DAMAGE, Some(monster), None, blow) {
                    cx.host.bleeds(cx.world, foe, from, None);
                }
            }
            None => cx.host.damage_player(cx.world, BITE_DAMAGE as f64, &blow),
        }
    }

    /// Whether something solid is where its body would be at `pos`.
    pub(crate) fn has_no_room(&self, cx: &Cx, pos: Vec3) -> bool {
        self.step_wall(cx, pos).blocked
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
        let harm = self.steps_into_harm(cx, thing, pos, new_pos);
        if !wall.blocked && !harm && !self.hill_stops(cx, thing, pos, new_pos) {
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
        let out = |to: &Vec3| {
            !self.hill_stops(cx, thing, pos, *to)
                && leaves(cx.grid, pos, *to)
                && !self.steps_into_harm(cx, thing, pos, *to)
        };
        let way = [new_pos, slide_x, slide_z];
        let way = way.into_iter().filter(|_| !wall.refused).find(out);
        (way, wall.refused)
    }

    /// A step of `thing` toward what is `far` off, or aside where it is held
    /// up ([`Self::stuck_step`]). `factors`: its speed, and the step's time.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn steps_round(
        &mut self,
        cx: &Cx,
        thing: Handle,
        pos: Vec3,
        direction: Vec3,
        factors: [f64; 2],
        flyer: bool,
        far: f64,
    ) -> Option<Vec3> {
        let stuck = self.is_stuck.contains(&thing);
        let rec = self.chase_stuck.iter().find(|e| stuck && e.0 == thing);
        let (rec, turns) = (rec.map(|e| e.1), self.pace.steps(factors[1]));
        let out = self.stuck_step(cx, thing, rec, pos, direction, &factors, flyer, far, turns);
        self.chase_stuck_pop(thing);
        if let Some(rec) = out.rec {
            self.chase_stuck.push((thing, rec));
            self.is_stuck.insert(thing);
        }
        out.moved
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

#[cfg(test)]
mod tests {
    use super::*;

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

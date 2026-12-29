//! The Prop domain's per-tick gameplay: collecting, respawning, carrying
//! and dropping.
//!
//! Python reference: `engine/prop_runtime.py::PropSession` (`start`,
//! `rebuild`, `adopt_things`, `release_things`, `tick`, `_collect_walk_over`,
//! `_collect_in_view`, `_collect`, `_give_*`, `_update_respawns`,
//! `_update_respawn_fades`, `_carry_in_view`, `_carry`, `_put_down`,
//! `_update_falling`, `_turn_with_player`), `engine/prop_entity.py::
//! Prop.reset_collection` and the Play-start block of
//! `engine/logic_session.py` that calls them.
//!
//! ## Layout
//!
//! The session's Props are the `prop` / `propphysics` things, in thing
//! order. They are filed by point into 512-unit cells ([`PropCells`]); a
//! query visits the cells in the order Python's does -- `cells_within`
//! returns a `set` of `(cx, cz)` tuples, and CPython's iteration order of
//! that set is reproduced by [`py_set_order`] (tuple hash + the set's open
//! addressing), so when two Props in different cells are in reach in the
//! same tick, the one Python collects first is collected first here.
//! Timers, fades and falls are small insertion-ordered lists (Python
//! dicts). A tick with nothing in reach reads one cell bucket and allocates
//! nothing.
//!
//! Collecting writes `collect_collected` through the session's write log,
//! which bumps the thing's revision: the entity table re-resolves the row
//! and leaves it out of the visible slots (`things_without_collected`).
//! The respawn fade (`Prop._respawn_fade_alpha`) and a carried billboard's
//! locked facing (`_carry_sprite_yaw`) are runtime state the table reads
//! through [`Pickups::render_states`].
//!
//! A carried **body** (`_holds`: a prop_physics with a Soma body and
//! physics on) is held as one (`Soma.hold`, from the tick after it is
//! taken), slips from the hands kept `HOLD_BREAK` from them for
//! `HOLD_BREAK_TIME`, is thrown by the fire button (`throw`) and put down
//! by use (`_let_go`). A Prop with a body but physics off is carried
//! kinematic (`set_kinematic`, stood up if it lay over) and dropped as a
//! body. Bodies that crossed a cell on the step are re-filed
//! (`sync_physics_positions`).
//!
//! ## Carryable physics brushes (Rust-only)
//!
//! A brush made `prop_physics` is carried as a prop_physics is (owner,
//! 2026-12-21: "a prop_physics is a prop_physics"; Python never carries a
//! brush). What the hands take is an [`ObjectRef`]: a Prop (a thing) or a
//! physics brush, whose record has the same carry settings (`carry_enabled`,
//! `carry_reach`, `carry_distance`, `carry_offset`, `drop_velocity`,
//! `drop_angular_velocity`) read by the same code: the same reach test (at
//! its body's origin), the same `_too_heavy` and [`throw_speed`] with its
//! body's mass (its volume times its density, worked out once when it was
//! registered), the same hold, put-down and HUD. A brush body is always
//! held as one (`_holds`: its `BrushBody` has physics on). The Props are
//! filed in cells; the physics brushes are few and move as bodies, so the
//! carryable ones are looked at in body order after the Props.
//!
//! Prop-only: the I/O outputs (`OnCarried`, `OnDropped`: a physics brush
//! has no I/O), a billboard's locked facing and a model's carried turn (a
//! held body turns by the hold). A held physics brush goes through a
//! portal as a held Prop does.
//!
//! `Prop._carry_before_collect` has no counterpart: a Prop loaded already
//! collected keeps its authored `carry_enabled` (`fio_entities::prop`), and
//! what is collected is never carried.
//!
//! ## Not ported
//!
//! * The `prop_collected` plugin event and `drop_interceptor` (there is no
//!   plugin to hear them); `collect_prop`'s `grant` and `collector`.

use fio_math::det;

use fio_ai::props::{degrees, py_float, py_int};
use fio_ai::supplies::Want;
use fio_entities::prop::{SML_HEALTH, SML_HEALTH_GIVES};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_physics::gravity_volumes::{GravityState, AFFECTS_PHYSICS};
use fio_physics::rules::{HEAVY_MASS, MIN_MASS, STANDARD_MASS};
use fio_physics::SpatialGrid;
use fio_prof::tally;
use fio_world::fasthash::{FastMap, FastSet};
use fio_world::spatial::{cell_distance_sq, cell_of_point, Cell, CELL_SIZE};
use fio_world::{Handle, Kind, ObjectRef, World};

use crate::combat::Arms;
use crate::gameplay::Gameplay;
use crate::hurt_numbers::Whose;
use crate::interact::Hint;
use crate::io_host::Parts;
use crate::items::{Effect, Item};
use crate::players::{runs_down, PlayerSlot, Players, Vitals, OVER_MAX, RUNS_DOWN};
use crate::props::PropPhysics;
use crate::writes::WriteLog;

/// `PropSession.DEFAULT_CARRY_REACH`.
pub const DEFAULT_CARRY_REACH: f64 = 110.0;
/// `MIN_CARRY_GAP`: the least gap from the eye to a held body's near side.
pub const MIN_CARRY_GAP: f64 = 30.0;
/// `HOLD_BREAK`, `HOLD_BREAK_TIME`: a held body kept further than this
/// from the hands for this long slips from them.
pub const HOLD_BREAK: f64 = 48.0;
pub const HOLD_BREAK_TIME: f64 = 0.2;
/// `THROW_SPEED`: the throw of a body of [`THROW_MASS`], units a second.
/// Deviation (owner, 2026-12-21): 450, slower than Python's 750, now that a
/// click throws the held body (`PlaySession::click`).
pub const THROW_SPEED: f64 = 450.0;

/// The mass thrown at [`THROW_SPEED`], kg.
pub const THROW_MASS: f64 = 8.0;

/// The fastest throw (the lightest bodies), units a second.
pub const THROW_SPEED_MAX: f64 = 700.0;

/// How fast a body of mass `mass` (its `mass` property; none or not a
/// number: `STANDARD_MASS`, as its body) is thrown: `THROW_SPEED *
/// sqrt(THROW_MASS / mass)`, at most `THROW_SPEED_MAX`, so the distance
/// falls with the mass over every mass that can be held (1 kg 700, 8 kg 450,
/// 20 kg 285, 199 kg 90). Deviation (owner, 2026-12-21): Python's
/// `THROW_SPEED / sqrt(max(1, mass / STANDARD_MASS))` throws everything up
/// to 20 kg (every shipped Prop) at the same speed.
pub fn throw_speed(mass: Option<&Value>) -> f64 {
    let m = mass
        .and_then(py_float)
        .filter(|m| m.is_finite())
        .unwrap_or(STANDARD_MASS);
    throw_speed_of(m)
}

/// The same of a body's own mass.
pub fn throw_speed_of(mass: f64) -> f64 {
    THROW_SPEED_MAX.min(THROW_SPEED * (THROW_MASS / mass.max(MIN_MASS)).sqrt())
}
/// `DEFAULT_COLLECT_USE_REACH`.
pub const DEFAULT_COLLECT_USE_REACH: f64 = 80.0;
/// `DEFAULT_COLLECT_WALK_REACH`.
pub const DEFAULT_COLLECT_WALK_REACH: f64 = 32.0;
/// `DROP_TERMINAL_VELOCITY`.
pub const DROP_TERMINAL_VELOCITY: f64 = 2400.0;
/// A monster takes what comes this near its body, floor to head.
const MONSTER_COLLECT_REACH: f64 = 48.0;
/// `RESPAWN_FADE_DURATION`.
pub const RESPAWN_FADE_DURATION: f64 = 2.0;
/// `DROP_PROBE_STEP`.
const DROP_PROBE_STEP: f64 = 8.0;
/// `REST_STILL`.
pub const REST_STILL: f64 = 1e-3;
/// `LogicPlayer.player_max_health` / `player_max_armor`.
pub const PLAYER_MAX_HEALTH: f64 = 100.0;
pub const PLAYER_MAX_ARMOR: f64 = 100.0;
/// `SPRITE_CAMERA_FACING`: a free billboard's `sprite_fixed_yaw`.
pub const SPRITE_CAMERA_FACING: f32 = -10000.0;

/// The type tokens of `PROP_TYPES`.
pub const PROP_KIND: &str = "prop";
pub const PROP_PHYSICS_KIND: &str = "propphysics";

fn truthy(p: &Map, key: &str) -> bool {
    p.get(key).is_some_and(Value::truthy)
}

// ---------------------------------------------------------------------------
// CPython set order
// ---------------------------------------------------------------------------

/// `hash(int)` for an `i64` cell coordinate.
fn py_hash_int(v: i64) -> u64 {
    const M: i128 = (1 << 61) - 1;
    let m = (v as i128).unsigned_abs() % (M as u128);
    let h = if v < 0 { -(m as i128) } else { m as i128 };
    (if h == -1 { -2 } else { h }) as i64 as u64
}

/// `hash((cx, cz))` (CPython 3.8+: xxHash-style `tuplehash`).
pub fn py_hash_cell(c: Cell) -> u64 {
    const P1: u64 = 11400714785074694791;
    const P2: u64 = 14029467366897019727;
    const P5: u64 = 2870177450012600261;
    let mut acc = P5;
    for lane in [py_hash_int(c.0), py_hash_int(c.1)] {
        acc = acc.wrapping_add(lane.wrapping_mul(P2));
        acc = acc.rotate_left(31);
        acc = acc.wrapping_mul(P1);
    }
    acc = acc.wrapping_add(2 ^ (P5 ^ 3527539));
    if acc == u64::MAX {
        1546275796
    } else {
        acc
    }
}

/// The order CPython iterates a `set` built by adding `cells` (distinct)
/// one at a time (`setobject.c`: `set_add_entry`, `set_table_resize`,
/// `set_insert_clean`; `LINEAR_PROBES` 9, `PERTURB_SHIFT` 5). `out` is
/// reused.
pub fn py_set_order(cells: &[Cell], table: &mut Vec<Option<(u64, Cell)>>, out: &mut Vec<Cell>) {
    const LINEAR_PROBES: usize = 9;
    fn place(table: &mut [Option<(u64, Cell)>], hash: u64, cell: Cell) {
        let mask = table.len() - 1;
        let mut perturb = hash;
        let mut i = hash as usize & mask;
        loop {
            let probes = if i + LINEAR_PROBES <= mask {
                LINEAR_PROBES
            } else {
                0
            };
            for j in i..=i + probes {
                if table[j].is_none() {
                    table[j] = Some((hash, cell));
                    return;
                }
            }
            perturb >>= 5;
            i = (i
                .wrapping_mul(5)
                .wrapping_add(1)
                .wrapping_add(perturb as usize))
                & mask;
        }
    }
    out.clear();
    if cells.len() <= 1 {
        out.extend_from_slice(cells);
        return;
    }
    table.clear();
    table.resize(8, None);
    let mut used = 0usize;
    for &cell in cells {
        place(table, py_hash_cell(cell), cell);
        used += 1;
        let mask = table.len() - 1;
        if used * 5 >= mask * 3 {
            // `set_table_resize(so, used > 50000 ? used * 2 : used * 4)`.
            let min_used = if used > 50000 { used * 2 } else { used * 4 };
            let mut size = 8;
            while size <= min_used {
                size <<= 1;
            }
            let old = std::mem::replace(table, vec![None; size]);
            for (hash, cell) in old.into_iter().flatten() {
                place(table, hash, cell);
            }
        }
    }
    out.extend(table.iter().flatten().map(|e| e.1));
}

// ---------------------------------------------------------------------------
// The Prop cell index
// ---------------------------------------------------------------------------

/// `PropSession._cells` (`CellIndex` filed by point) with `_filed`: the
/// cells in the order Python's `dict` holds them (creation order; a cell
/// emptied is dropped and re-created at the end).
#[derive(Debug, Default)]
pub struct PropCells {
    order: Vec<Cell>,
    buckets: FastMap<Cell, Vec<Handle>>,
    filed: FastMap<Handle, Cell>,
    scratch: Vec<Cell>,
    table: Vec<Option<(u64, Cell)>>,
    visit: Vec<Cell>,
}

impl PropCells {
    fn clear(&mut self) {
        self.order.clear();
        self.buckets.clear();
        self.filed.clear();
    }

    fn insert(&mut self, h: Handle, coord: Cell) {
        match self.buckets.get_mut(&coord) {
            Some(bucket) => bucket.push(h),
            None => {
                self.buckets.insert(coord, vec![h]);
                self.order.push(coord);
            }
        }
    }

    fn remove(&mut self, h: Handle, coord: Cell) {
        let Some(bucket) = self.buckets.get_mut(&coord) else {
            return;
        };
        if let Some(i) = bucket.iter().position(|e| *e == h) {
            bucket.remove(i);
            if bucket.is_empty() {
                self.buckets.remove(&coord);
                self.order.retain(|c| *c != coord);
            }
        }
    }

    /// Whether the Prop is filed: whether it is one of the session's.
    fn holds(&self, h: Handle) -> bool {
        self.filed.contains_key(&h)
    }

    /// `_file(prop)`.
    pub fn file(&mut self, h: Handle, x: f64, z: f64) {
        let coord = cell_of_point(x, z, CELL_SIZE);
        self.insert(h, coord);
        self.filed.insert(h, coord);
    }

    /// `_unfile(prop)`.
    pub fn unfile(&mut self, h: Handle) {
        if let Some(coord) = self.filed.remove(&h) {
            self.remove(h, coord);
        }
    }

    /// `moved(prop)`.
    pub fn moved(&mut self, h: Handle, x: f64, z: f64) {
        let Some(&previous) = self.filed.get(&h) else {
            return;
        };
        let coord = cell_of_point(x, z, CELL_SIZE);
        if coord == previous {
            return;
        }
        self.remove(h, previous);
        self.insert(h, coord);
        self.filed.insert(h, coord);
    }

    /// `props_within(x, z, radius)` into `found`: the Props of every
    /// occupied cell the circle reaches, cells in Python's set order.
    pub fn within(&mut self, x: f64, z: f64, radius: f64, found: &mut Vec<Handle>) {
        found.clear();
        if self.order.is_empty() || !(radius >= 0.0) || !x.is_finite() || !z.is_finite() {
            return;
        }
        self.scratch.clear();
        if radius == f64::INFINITY {
            self.scratch.extend_from_slice(&self.order);
        } else {
            let r2 = radius * radius;
            let span = radius / CELL_SIZE + 1.0;
            if 2.0 * span + 3.0 > (self.order.len() as f64).sqrt() {
                for &c in &self.order {
                    if cell_distance_sq(c.0, c.1, x, z, CELL_SIZE) <= r2 {
                        self.scratch.push(c);
                    }
                }
            } else {
                // (A little further than it reaches: the last word is the
                // distance's.)
                let far = radius + 1.0;
                let (ax, az) = cell_of_point(x - far, z - far, CELL_SIZE);
                let (bx, bz) = cell_of_point(x + far, z + far, CELL_SIZE);
                for cx in ax..=bx {
                    for cz in az..=bz {
                        let c = (cx, cz);
                        if self.buckets.contains_key(&c)
                            && cell_distance_sq(c.0, c.1, x, z, CELL_SIZE) <= r2
                        {
                            self.scratch.push(c);
                        }
                    }
                }
            }
        }
        py_set_order(&self.scratch, &mut self.table, &mut self.visit);
        for c in &self.visit {
            found.extend_from_slice(&self.buckets[c]);
        }
    }
}

// ---------------------------------------------------------------------------
// The session
// ---------------------------------------------------------------------------

/// A dropped non-physics Prop on its way to the floor (`_falling[id]`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fall {
    velocity: f64,
    /// It came to rest drifting in zero-g and has not moved since.
    rested: bool,
    /// The way it was last falling: what it keeps drifting along in zero-g.
    drift: Option<[f64; 3]>,
}

/// `_WORLD_DOWN`.
const WORLD_DOWN: [f64; 3] = [0.0, -1.0, 0.0];

/// Where the player sees from and which way (`tick`'s `eye`, `_forward`;
/// `LogicCombat._aim`): in their gravity frame when they have one.
pub(crate) fn view_of(player: &fio_physics::Player) -> ([f64; 3], [f64; 3]) {
    use fio_physics::gravity_frame as frame;
    if frame::has_view_basis(player) {
        let (eye, _, _) = frame::view_basis(player);
        let (f, _) = frame::view_vectors(player.angle, player.pitch, player.gravity_frame.as_ref());
        return ([eye.x as f64, eye.y as f64, eye.z as f64], f);
    }
    world_view_of(player, player.pitch)
}

/// [`view_of`] with the world's up, the view tilted by `pitch`.
pub(crate) fn world_view_of(player: &fio_physics::Player, pitch: f64) -> ([f64; 3], [f64; 3]) {
    let angle = player.angle;
    (
        [
            player.pos.x as f64,
            player.pos.y as f64 + player.view_height(),
            player.pos.z as f64,
        ],
        [
            det::sin(angle) * det::cos(pitch),
            det::sin(pitch),
            det::cos(angle) * det::cos(pitch),
        ],
    )
}

/// A carried model's turn (`Prop._carry_turn`): the player's yaw at pickup
/// and the rotation it had.
#[derive(Clone, Debug, PartialEq)]
struct CarryTurn {
    yaw0: f64,
    rotation0: Vec<Value>,
}

/// What the entity table draws of a Prop's runtime state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderState {
    pub handle: Handle,
    /// `_render_alpha(thing)`: `_respawn_fade_alpha` clamped to 0..1.
    pub alpha: f32,
    /// `_carry_sprite_yaw(thing)`, or [`SPRITE_CAMERA_FACING`].
    pub fixed_yaw: f32,
}

/// Everything a Prop tick may touch besides the Prop domain itself.
pub struct Cx<'a> {
    pub parts: Parts<'a>,
    pub gameplay: &'a mut Gameplay,
    pub grid: &'a SpatialGrid,
    /// `LogicPlayer.kill_height()`.
    pub kill_height: f64,
    /// The physics world (`physics`): the bodies of physics Props.
    pub physics: &'a mut PropPhysics,
    /// The portals the hands reach through (`_hands_through_portal`);
    /// `None` where nothing is carried.
    pub portals: Option<PortalReach<'a>>,
}

/// `logic.portal_runtime` as the hands reach through it, with what a held
/// body taken through needs to be put clear of the walls at the exit.
pub struct PortalReach<'a> {
    pub portals: &'a mut crate::portals::Portals,
    pub moving: &'a fio_physics::Moving,
    pub meshes: &'a fio_physics::MeshWorld,
}

impl Cx<'_> {
    pub(crate) fn props(&self, h: Handle) -> Option<&Map> {
        let r = self.parts.world.things.row(h)?;
        Some(&self.parts.world.things.props[r])
    }

    /// Whether it is switched off, by its record or parked.
    pub(crate) fn is_disabled(&self, h: Handle) -> bool {
        let t = &self.parts.world.things;
        t.row(h).is_some_and(|r| t.disabled(r))
    }

    fn pos(&self, h: Handle) -> Option<[f64; 3]> {
        let r = self.parts.world.things.row(h)?;
        Some(self.parts.world.things.pos[r].to_array())
    }

    /// The carry settings of what the hands may take: a Prop's properties,
    /// or a physics brush's record (the same keys).
    fn settings(&self, o: ObjectRef) -> Option<&Map> {
        match o {
            ObjectRef::Thing(h) => self.props(h),
            ObjectRef::Brush(h) => {
                let r = self.parts.world.brushes.row(h)?;
                Some(&self.parts.world.brushes.records[r])
            }
        }
    }

    /// Its body's row (`physics.get_body`).
    fn body(&self, o: ObjectRef) -> Option<usize> {
        self.physics.row_of_body(o)
    }

    /// Where the reach test aims: a Prop's origin, a physics brush's
    /// body's origin.
    fn carry_pos(&self, o: ObjectRef) -> Option<[f64; 3]> {
        match o {
            ObjectRef::Thing(h) => self.pos(h),
            ObjectRef::Brush(_) => Some(self.physics.soma.origin[self.body(o)?]),
        }
    }

    /// The `mass` `_too_heavy` and `throw` read: a Prop's property; a
    /// physics brush's body's (`BrushBody.properties['mass']`, its volume
    /// times its density, as registered).
    fn mass(&self, o: ObjectRef, p: &Map) -> Option<Value> {
        match o {
            ObjectRef::Thing(_) => p.get("mass").cloned(),
            ObjectRef::Brush(_) => Some(Value::Float(self.physics.soma.mass[self.body(o)?])),
        }
    }

    /// `io_manager.fire_output(prop, output)`.
    pub(crate) fn fire(&mut self, h: Handle, output: &str) {
        self.fire_output(h, output, None);
    }

    /// `io_manager.fire_output(thing, output, value=value)`.
    pub(crate) fn fire_value(&mut self, h: Handle, output: &str, value: &str) {
        self.fire_output(h, output, Some(value));
    }

    fn fire_output(&mut self, h: Handle, output: &str, value: Option<&str>) {
        self.fire_by(h, output, value, None);
    }

    /// The same, set off by `by`.
    fn fire_by(&mut self, h: Handle, output: &str, value: Option<&str>, by: Option<Handle>) {
        let parts = Parts {
            world: &mut *self.parts.world,
            index: &mut *self.parts.index,
            writes: &mut *self.parts.writes,
            players: &mut *self.parts.players,
            solver: self.parts.solver,
            cutscene: &mut *self.parts.cutscene,
            root: self.parts.root,
            grid: self.parts.grid,
        };
        self.gameplay
            .fire_thing_output_by(parts, h, output, value, by);
    }

    /// `prop.properties[key] = value`, logged and journalled.
    pub(crate) fn set(&mut self, h: Handle, key: &str, value: Value) {
        set_property(self.parts.world, self.parts.writes, h, key, value);
    }
}

/// A runtime write to a thing's property, through the write log.
pub(crate) fn set_property(
    world: &mut World,
    log: &mut WriteLog,
    h: Handle,
    key: &str,
    value: Value,
) {
    let o = ObjectRef::Thing(h);
    log.begin(world, o, false);
    if let Some(props) = world.thing_props_mut(h) {
        props.insert(key, value);
    }
    log.flush_one(world, o);
}

/// What one player's hands hold.
#[derive(Debug, Default)]
pub struct Hands {
    /// `held`: a Prop, or a physics brush.
    pub held: Option<ObjectRef>,
    carry_turn: Option<CarryTurn>,
    /// `_held_stuck`: seconds the held body has been kept from the hands.
    held_stuck: f64,
    /// From the eye to the hands, as far as they would reach with nothing in
    /// the way ([`Pickups::reach`]).
    hands_reach: [f64; 3],
    /// What is held is stuck on the frame of a portal too small for it.
    jammed: bool,
    /// `_held_extent` of `_held_measured`.
    held_extent: f64,
    held_measured: Option<ObjectRef>,
    /// `prop._hold_yaw`: the player's yaw when the held body was last
    /// taken (`None`: not yet).
    hold_yaw: Option<f64>,
}

impl Hands {
    /// The Prop held, if what is held is a Prop.
    pub fn held_thing(&self) -> Option<Handle> {
        match self.held {
            Some(ObjectRef::Thing(h)) => Some(h),
            _ => None,
        }
    }

    /// What the hands reach for: from the eye to the middle of what is held,
    /// and how far its near side is short of that. `None`: nothing held.
    pub fn reach(&self) -> Option<([f64; 3], f64)> {
        self.held.map(|_| (self.hands_reach, self.held_extent))
    }

    /// `_carry_held_through`'s end: the held body's hold turns no further
    /// for the view's turn through a portal (`prop._hold_yaw = player.angle`
    /// when it is set).
    pub fn hold_through_portal(&mut self, yaw: f64) {
        if self.hold_yaw.is_some() {
            self.hold_yaw = Some(yaw);
        }
    }
}

/// `PropSession`: the session's Props, whoever holds one.
#[derive(Debug, Default)]
pub struct Pickups {
    /// `props`: every Prop, in thing order.
    props: Vec<Handle>,
    /// `World::thing_epoch` when `props` was last brought up to date.
    thing_epoch: u64,
    cells: PropCells,
    /// `_max_reach`.
    max_reach: f64,
    /// The Props that reach further than [`DEFAULT_CARRY_REACH`], and how far:
    /// all that `max_reach` has to be told of when one goes.
    wide: Vec<(Handle, f64)>,
    /// `frozen`: the Props the console's `pick` holds where they are.
    pub frozen: crate::pick::Frozen,
    /// What takes Props that have a category, and what counts them.
    pub receptacles: crate::receptacles::Receptacles,
    pub goals: crate::goals::Goals,
    /// `collected_ids`, in collection order.
    collected: Vec<Handle>,
    /// The pickups just taken.
    pub taken_in: Vec<TakenIn>,
    /// `respawn_timers`: Prop -> seconds remaining, in dict order.
    respawn_timers: Vec<(Handle, f64)>,
    /// The Props that are Sml health: few or none.
    small: Vec<Handle>,
    /// The monsters that Sml health took over what they began with, and the
    /// seconds until each one's next point goes.
    over: Vec<(Handle, f64)>,
    /// Who has less health for it since this was last emptied, and how much.
    pub(crate) ran_down: Vec<(Whose, i64)>,
    /// Where players have collected something since this was last emptied:
    /// monsters hear it.
    pub(crate) taken_at: Vec<[f64; 3]>,
    /// `respawn_fades`: Prop -> seconds remaining, in dict order.
    respawn_fades: Vec<(Handle, f64)>,
    /// `_falling`, in dict order.
    falling: Vec<(Handle, Fall)>,
    /// `Prop._respawn_fade_alpha` where it is not 1, and `_carry_sprite_yaw`
    /// where it is set.
    render: Vec<RenderState>,
    /// Bumped whenever `render` changes.
    pub render_version: u64,
    /// `_reported_items`.
    reported: Vec<Handle>,
    /// `print` lines of `_report_unknown_item`.
    pub reports: Vec<String>,
    found: Vec<Handle>,
}

/// `h`'s `collect_collected` as Play starts it.
pub(crate) fn uncollected(world: &mut World, log: &mut WriteLog, h: Handle) {
    let Some(r) = world.things.row(h) else { return };
    let collected = world.things.props[r].get("collect_collected");
    if collected != Some(&Value::Bool(false)) {
        set_property(world, log, h, "collect_collected", Value::Bool(false));
    }
}

impl Pickups {
    /// Play start: every Prop un-collected (`reset_collection`), then
    /// `PropSession.start()`. One `later` says is to be made as the player
    /// comes near it is given its first value then, unless it has one
    /// ([`uncollected`]).
    pub fn start(
        world: &mut World,
        log: &mut WriteLog,
        later: &dyn Fn(&World, usize) -> bool,
    ) -> Pickups {
        for r in 0..world.things.len() {
            // Scenery (a plain Prop) is never collected.
            if world.things.kinds[r] != Kind::PropPhysics {
                continue;
            }
            let has_one = world.things.props[r].contains_key("collect_collected");
            if has_one || !later(world, r) {
                uncollected(world, log, world.things.handle(r));
            }
        }
        let mut p = Pickups {
            max_reach: DEFAULT_CARRY_REACH,
            ..Default::default()
        };
        p.rebuild(world);
        p
    }

    /// `rebuild(things)` from scratch.
    fn rebuild(&mut self, world: &World) {
        let t = &world.things;
        self.thing_epoch = world.thing_epoch;
        self.props.clear();
        self.cells.clear();
        self.max_reach = DEFAULT_CARRY_REACH;
        self.wide.clear();
        self.small.clear();
        for r in 0..t.len() {
            if t.kinds[r].is_prop() {
                let h = t.handle(r);
                self.props.push(h);
                self.cells.file(h, t.pos[r].x, t.pos[r].z);
                self.reach_of(h, &t.props[r]);
            }
        }
    }

    /// How far the Prop `h` of these properties may be reached from.
    fn reach_of(&mut self, h: Handle, p: &Map) {
        self.small.retain(|s| *s != h);
        if p.get("collect_type").and_then(Value::as_str) == Some(SML_HEALTH) {
            self.small.push(h);
        }
        let reach = interaction_reach(p);
        if reach > DEFAULT_CARRY_REACH {
            self.wide.push((h, reach));
            self.max_reach = self.max_reach.max(reach);
        }
    }

    /// The Prop `h` was written to from outside: it may reach further now.
    /// (Each found within the reach is asked its own: one that reaches less
    /// changes nothing.)
    pub(crate) fn written(&mut self, world: &World, h: Handle) {
        self.receptacles.written(world, h);
        self.goals.written(world, h);
        if let Some(r) = world.things.row(h).filter(|_| self.cells.holds(h)) {
            self.wide.retain(|w| w.0 != h);
            self.reach_of(h, &world.things.props[r]);
        }
    }

    #[cfg(test)]
    pub(crate) fn listed(&self) -> &[Handle] {
        &self.props
    }

    /// `adopt_things` / `release_things`: follow the thing list when things
    /// came or went (a spawner, a projectile's light).
    pub(crate) fn refresh(&mut self, world: &World, players: &mut Players) {
        if world.thing_epoch == self.thing_epoch {
            debug_assert!(tally::aside(|| {
                let is = |&h: &Handle| world.things.row(h).is_some();
                self.props.iter().all(is)
            }));
            return;
        }
        fio_prof::scope!("props listed");
        let t = &world.things;
        // Those that went, then those that came: where too much has for
        // that, every one there is.
        let passed = world.things_since(self.thing_epoch);
        self.thing_epoch = world.thing_epoch;
        let mut gone: Vec<Handle> = match &passed {
            Some(passed) => passed.iter().filter(|p| !p.1).map(|p| p.0).collect(),
            None => self.props.clone(),
        };
        gone.retain(|h| self.cells.holds(*h) && t.row(*h).is_none());
        for &h in &gone {
            self.cells.unfile(h);
            self.collected.retain(|c| *c != h);
            forget_thing(players, h);
        }
        if !gone.is_empty() {
            // (Most often one: quicker compared than looked up.)
            if let [one] = gone[..] {
                self.props.retain(|&h| h != one);
            } else {
                let gone: FastSet<Handle> = gone.iter().copied().collect();
                self.props.retain(|h| !gone.contains(h));
            }
            self.wide.retain(|w| !gone.contains(&w.0));
            self.small.retain(|s| !gone.contains(s));
            let far = self.wide.iter().map(|w| w.1);
            self.max_reach = far.fold(DEFAULT_CARRY_REACH, f64::max);
        }
        let came: Vec<usize> = match &passed {
            // (After all there were.)
            Some(passed) => {
                let came = passed.iter().filter(|p| p.1);
                came.filter_map(|p| t.row(p.0)).collect()
            }
            None => {
                self.props.clear();
                (0..t.len()).collect()
            }
        };
        for r in came {
            if !t.kinds[r].is_prop() {
                continue;
            }
            let h = t.handle(r);
            self.props.push(h);
            if !self.cells.holds(h) {
                self.cells.file(h, t.pos[r].x, t.pos[r].z);
                if truthy(&t.props[r], "collect_collected") && !self.collected.contains(&h) {
                    self.collected.push(h);
                }
                self.reach_of(h, &t.props[r]);
            }
        }
    }

    /// `refile(props)`: the bodies that crossed a cell on the step just
    /// taken (`sync_physics_positions`).
    pub fn refile(&mut self, world: &World, moved: &[Handle]) {
        for &h in moved {
            if let Some(r) = world.things.row(h) {
                let at = world.things.pos[r];
                self.cells.moved(h, at.x, at.z);
            }
        }
    }

    /// A saved game is about to be put back: nothing is held any more (what
    /// was, for its body to be let go of).
    pub(crate) fn forget_held(&mut self, hands: &mut Hands) -> Option<ObjectRef> {
        let held = std::mem::take(hands).held;
        if let Some(ObjectRef::Thing(h)) = held {
            self.set_fixed_yaw(h, None);
        }
        held
    }

    /// Each collected Prop's wait to come back, and each fade in progress
    /// (Prop, seconds left), for a save.
    pub fn respawns(&self) -> (&[(Handle, f64)], &[(Handle, f64)]) {
        (&self.respawn_timers, &self.respawn_fades)
    }

    /// The monsters with more health than they began with, by Sml health, and
    /// how long until the next point of it goes, for a save.
    pub fn over(&self) -> &[(Handle, f64)] {
        &self.over
    }

    /// A saved game was put back: what is collected is what the Props say
    /// now, with the save's waits and fades. Python keeps the session's own
    /// sets, so an item collected before the save stays an item to collect
    /// for them, and one that respawns never does in a fresh session
    /// (Rust-only). Nothing falls on from a drop made before the load.
    pub fn restored(
        &mut self,
        world: &World,
        waits: Vec<(Handle, f64)>,
        fades: Vec<(Handle, f64)>,
        over: Vec<(Handle, f64)>,
    ) {
        self.rebuild(world);
        let within = |(h, left): (Handle, f64)| (h, left.clamp(0.0, RUNS_DOWN));
        self.over = over.into_iter().map(within).collect();
        self.ran_down.clear();
        let t = &world.things;
        let taken = |h: &Handle| {
            t.row(*h)
                .is_some_and(|r| truthy(&t.props[r], "collect_collected"))
        };
        self.collected = self.props.iter().copied().filter(taken).collect();
        self.falling.clear();
        self.respawn_timers = waits.into_iter().filter(|(h, _)| taken(h)).collect();
        for h in std::mem::take(&mut self.respawn_fades) {
            self.set_alpha(h.0, 1.0);
        }
        for (h, left) in fades {
            if !taken(&h) && self.props.contains(&h) {
                self.set_alpha(h, (1.0 - left / RESPAWN_FADE_DURATION).clamp(0.0, 1.0));
                self.respawn_fades.push((h, left));
            }
        }
    }

    /// The session's Props, in thing order.
    pub fn props(&self) -> &[Handle] {
        &self.props
    }

    /// The pickups that are to come back, and in how many seconds.
    pub fn coming_back(&self) -> &[(Handle, f64)] {
        &self.respawn_timers
    }

    /// `collected_ids`.
    pub fn collected(&self) -> &[Handle] {
        &self.collected
    }

    /// `props_within(x, z, radius)` (the explosion system asks too).
    pub fn props_within(&mut self, x: f64, z: f64, radius: f64, found: &mut Vec<Handle>) {
        self.cells.within(x, z, radius, found);
    }

    /// The Props drawn other than at rest (fading in, or carried).
    pub fn render_states(&self) -> &[RenderState] {
        &self.render
    }

    fn render_slot(&mut self, h: Handle) -> &mut RenderState {
        let i = match self.render.iter().position(|s| s.handle == h) {
            Some(i) => i,
            None => {
                self.render.push(RenderState {
                    handle: h,
                    alpha: 1.0,
                    fixed_yaw: SPRITE_CAMERA_FACING,
                });
                self.render.len() - 1
            }
        };
        &mut self.render[i]
    }

    fn set_alpha(&mut self, h: Handle, alpha: f64) {
        let alpha = alpha.clamp(0.0, 1.0) as f32;
        let slot = self.render_slot(h);
        if slot.alpha != alpha {
            slot.alpha = alpha;
            self.render_version += 1;
        }
        self.prune_render();
    }

    fn set_fixed_yaw(&mut self, h: Handle, yaw: Option<f64>) {
        let yaw = yaw.map_or(SPRITE_CAMERA_FACING, |y| y as f32);
        let slot = self.render_slot(h);
        if slot.fixed_yaw != yaw {
            slot.fixed_yaw = yaw;
            self.render_version += 1;
        }
        self.prune_render();
    }

    fn prune_render(&mut self) {
        self.render
            .retain(|s| s.alpha != 1.0 || s.fixed_yaw != SPRITE_CAMERA_FACING);
    }

    // -- the tick -----------------------------------------------------------

    /// `tick(delta, use_pressed)`: what no one holds, then each player's
    /// hands, in order.
    pub fn tick(&mut self, cx: &mut Cx<'_>, delta: f64) {
        self.refresh(cx.parts.world, cx.parts.players);
        self.taken_in.retain_mut(|t| {
            t.left -= delta;
            t.left > 0.0
        });
        self.update_respawns(cx, delta);
        self.update_respawn_fades(cx, delta);
        self.update_falling(cx, delta);
        // (Kept while there is no one alive to drop anything.)
        let dropped = if cx.parts.players.all_dead() {
            Vec::new()
        } else {
            std::mem::take(&mut cx.gameplay.state.drop_requested)
        };
        self.ran_down.clear();
        for (place, p) in cx.parts.players.iter_mut().enumerate() {
            let had = p.vitals.health.ceil();
            p.vitals.run_down(delta);
            let gone = had - p.vitals.health.ceil();
            if gone > 0.0 {
                self.ran_down.push((Whose::Player(place), gone as i64));
            }
        }
        self.monsters_run_down(cx, delta);
        for place in 0..cx.parts.players.len() {
            cx.parts.players.act_as(place);
            self.tick_hands(cx, delta, &dropped);
        }
        cx.parts.players.act_as(0);
    }

    /// One player's part of the tick: carrying, or collecting and taking.
    fn tick_hands(&mut self, cx: &mut Cx<'_>, delta: f64, dropped: &[Handle]) {
        // A dead player collects and carries nothing; respawns and falling
        // pickups go on (the world keeps ticking after death: owner rule).
        if cx.parts.players.vitals.dead {
            // What they held falls from their hands.
            if cx.parts.players.hands.held.is_some() {
                self.drop_held(cx);
            }
            return;
        }

        let player = &cx.parts.players.body;
        let pos = [
            player.pos.x as f64,
            player.pos.y as f64,
            player.pos.z as f64,
        ];
        let (eye, forward) = view_of(player);
        let me = &*cx.parts.players;
        let use_pressed = me.use_key || me.hands.held_thing().is_some_and(|h| dropped.contains(&h));

        if cx.parts.players.hands.held.is_some() {
            self.carry(cx, eye, forward, use_pressed, delta);
            return;
        }
        // (Who only looks on, flying free and seen by no monster, does not.)
        let me = &*cx.parts.players;
        let looks_on = me.vitals.notarget && !me.body.physics_enabled;
        // Walk-over collection is passive: before any use-driven decision.
        if !looks_on && self.collect_walk_over(cx, pos) {
            return;
        }
        if use_pressed {
            // A use-activated collectible wins over carrying the same Prop.
            if self.collect_in_view(cx, eye, forward) {
                return;
            }
            self.carry_in_view(cx, eye, forward);
        } else if cx.parts.players.hud.may_hint_pick_up()
            && (self.collectable_in_view(cx, eye, forward).is_some()
                || self.carryable_in_view(cx, eye, forward).is_some())
        {
            cx.parts.players.hud.hint_pick_up();
        }
    }

    /// `_collect_walk_over()`.
    fn collect_walk_over(&mut self, cx: &mut Cx<'_>, at: [f64; 3]) -> bool {
        let mut found = std::mem::take(&mut self.found);
        self.cells
            .within(at[0], at[2], DEFAULT_COLLECT_WALK_REACH, &mut found);
        let mut done = false;
        for &h in &found {
            let Some(p) = cx.props(h) else { continue };
            if cx.is_disabled(h)
                || !collectable(p)
                || !for_players(p)
                || activation_by_use(p, &cx.parts.players.arms)
            {
                continue;
            }
            if in_hands(cx.parts.players, ObjectRef::Thing(h)) {
                continue;
            }
            let Some(q) = cx.pos(h) else { continue };
            let d = [q[0] - at[0], q[1] - at[1], q[2] - at[2]];
            if length(d) <= DEFAULT_COLLECT_WALK_REACH && self.collect(cx, h) {
                done = true;
                break;
            }
        }
        self.found = found;
        done
    }

    /// The nearest collectible in view that use collects.
    fn collectable_in_view(
        &mut self,
        cx: &Cx<'_>,
        eye: [f64; 3],
        forward: [f64; 3],
    ) -> Option<Handle> {
        let mut found = std::mem::take(&mut self.found);
        self.cells
            .within(eye[0], eye[2], DEFAULT_COLLECT_USE_REACH, &mut found);
        let mut best: Option<(Handle, f64)> = None;
        for &h in &found {
            let Some(p) = cx.props(h) else { continue };
            if cx.is_disabled(h)
                || !collectable(p)
                || !for_players(p)
                || !activation_by_use(p, &cx.parts.players.arms)
                || no_use_for(p, cx.parts.players)
            {
                continue;
            }
            if in_hands(cx.parts.players, ObjectRef::Thing(h)) {
                continue;
            }
            let Some(q) = cx.pos(h) else { continue };
            let d = [q[0] - eye[0], q[1] - eye[1], q[2] - eye[2]];
            let distance = length(d);
            if distance < 0.001 || distance > DEFAULT_COLLECT_USE_REACH {
                continue;
            }
            if dot(forward, [d[0] / distance, d[1] / distance, d[2] / distance]) <= 0.8 {
                continue;
            }
            if best.map_or(true, |b| distance < b.1) {
                best = Some((h, distance));
            }
        }
        self.found = found;
        best.map(|b| b.0)
    }

    /// `_collect_in_view(eye, forward)`.
    fn collect_in_view(&mut self, cx: &mut Cx<'_>, eye: [f64; 3], forward: [f64; 3]) -> bool {
        let Some(best) = self.collectable_in_view(cx, eye, forward) else {
            return false;
        };
        cx.parts.players.hud.hints_done |= Hint::PickUp as u8;
        let label = {
            let p = cx.props(best).expect("candidate");
            if p.get("collect_type").and_then(Value::as_str) == Some("item") {
                match item_of(p, &cx.parts.players.arms) {
                    Some(item) => item.name.clone(),
                    None => "Item".to_string(),
                }
            } else {
                let kind = match p.get("collect_type") {
                    None => "health".to_string(),
                    Some(v) => fio_logic::pystr::py_str(v),
                };
                match kind.as_str() {
                    "health" => "Med health".to_string(),
                    SML_HEALTH => "Sml health".to_string(),
                    kind => py_title(&kind.replace('_', " ")),
                }
            }
        };
        let it = &mut cx.parts.players.hud;
        it.hud_message.clear();
        it.hud_message.push_str("[RMB] Collect ");
        it.hud_message.push_str(&label);
        self.collect(cx, best)
    }

    /// `_collect(prop)`: false (and nothing happens) if it gives nothing.
    fn collect(&mut self, cx: &mut Cx<'_>, h: Handle) -> bool {
        let Some(p) = cx.props(h) else { return false };
        if no_use_for(p, cx.parts.players) {
            return false;
        }
        let kind = match p.get("collect_type") {
            None => Some("health"),
            Some(v) => v.as_str(),
        };
        let value = value_of(p);
        // A pickup item's definition says whether it comes back.
        let mut item_respawn: Option<(bool, f64)> = None;
        match kind {
            Some("health") => give_health(&mut cx.parts.players.vitals, value as f64),
            Some(SML_HEALTH) => {
                let gives = sml_gives(p) as f64;
                cx.parts.players.vitals.sml_health(gives);
            }
            Some("key") => {
                let name = match p.get("collect_key_name") {
                    Some(v) if v.truthy() => Some(fio_logic::pystr::py_str(v)),
                    _ => None,
                };
                if let Some(name) = name {
                    give_key(cx.parts.players, &name);
                }
            }
            Some("ammo") => give_ammo(&mut cx.parts.players.arms, value),
            Some("rockets") => give_rockets(&mut cx.parts.players.arms, value),
            Some("item") => {
                let item = item_of(p, &cx.parts.players.arms).cloned();
                let given = match &item {
                    Some(item) => give_item(cx, item),
                    None => false,
                };
                let Some(item) = item.filter(|_| given) else {
                    // An unknown item, or one whose definition does not
                    // compile, gives nothing.
                    self.report_unknown_item(cx, h);
                    return false;
                };
                let it = &mut cx.parts.players.hud;
                it.hud_message.clear();
                it.hud_message.push_str("Collected ");
                it.hud_message.push_str(&item.name);
                if let Some(pickup) = &item.pickup {
                    item_respawn = Some((pickup.respawns, pickup.respawn_time));
                }
            }
            _ => {}
        }
        // Whoever collected it is the activator: a player here (Rust only;
        // in Python it is the Prop itself).
        let by = cx.gameplay.state.start;
        let by = by.filter(|&h| cx.parts.world.things.row(h).is_some());
        let who = Taker::Player(cx.parts.players.id);
        self.take_in(cx, h, who);
        self.taken(cx, h, item_respawn, by, who);
        true
    }

    /// `h` has been collected, by `by`: out of sight, the word
    /// goes out, and its wait begins if it comes back (`item_respawn`: what
    /// a pickup item's definition says of that).
    fn take_in(&mut self, cx: &Cx<'_>, coin: Handle, by: Taker) {
        if cx.props(coin).is_some_and(goes_in) {
            self.taken_in.retain(|t| t.coin != coin);
            let left = TAKES_IN;
            self.taken_in.push(TakenIn { coin, by, left });
        }
    }

    fn taken(
        &mut self,
        cx: &mut Cx<'_>,
        h: Handle,
        item_respawn: Option<(bool, f64)>,
        by: Option<Handle>,
        who: Taker,
    ) {
        cx.set(h, "collect_collected", Value::Bool(true));
        if !self.collected.contains(&h) {
            self.collected.push(h);
        }
        Self::set_kinematic(cx, h, true);
        // From whoever took it, who is not always where it lay.
        let from = match who {
            Taker::Player(_) => Some(cx.parts.players.pos()),
            Taker::Monster(m) => cx.pos(m),
        };
        if let Some(at) = from.or_else(|| cx.pos(h)) {
            use crate::sounds::{Play, SoundRequest, COLLECT_RADIUS};
            let arms = &cx.parts.players.arms;
            let weapon = cx.props(h).is_some_and(|p| is_weapon(p, arms));
            let file = match weapon {
                true => crate::sounds::COLLECT_WEAPON_SOUND,
                false => crate::sounds::COLLECT_SOUND,
            };
            let play = Play::new(file, 1.0).at(at, Some(COLLECT_RADIUS));
            cx.gameplay.state.sounds.push(SoundRequest::Play(play));
            // (Monsters do not go after one another's.)
            if matches!(who, Taker::Player(_)) {
                self.taken_at.push(at);
            }
        }
        cx.fire_by(h, "OnCollected", None, by);

        let (respawns, respawn_time) = match item_respawn {
            Some(r) => r,
            None => match cx.props(h) {
                Some(p) => (
                    truthy(p, "collect_respawns"),
                    match p.get("collect_respawn_time") {
                        None => 20.0,
                        Some(v) => py_float(v).unwrap_or(20.0),
                    },
                ),
                None => (false, 20.0),
            },
        };
        if respawns {
            let remaining = if respawn_time > 0.0 {
                respawn_time
            } else {
                0.0
            };
            match self.respawn_timers.iter_mut().find(|t| t.0 == h) {
                Some(t) => t.1 = remaining,
                None => self.respawn_timers.push((h, remaining)),
            }
        }
    }

    /// The monsters that take pickups, each what it stands on, if it needs
    /// it (one a tick); `reaching`: a monster held off by a wall, and the
    /// pickup it reaches for (Rust only; `fio_ai::supplies`).
    pub(crate) fn monsters_take(
        &mut self,
        cx: &mut Cx<'_>,
        monsters: &mut crate::monsters::Monsters,
    ) {
        use fio_ai::{inventory, supplies};
        self.monsters_take_small(cx, &mut monsters.ai);
        let mut found = std::mem::take(&mut self.found);
        let mut reaching = std::mem::take(&mut monsters.ai.reaching);
        let count = |ai: &mut fio_ai::MonsterAi, cx: &mut Cx<'_>| {
            let writes = &*cx.parts.writes;
            ai.count_needy(cx.parts.world, |m, has| writes.began(m, has));
        };
        count(&mut monsters.ai, cx);
        let mut next = 0;
        while let Some((row, m)) = monsters.ai.needy(next) {
            next = row + 1;
            let ai = &monsters.ai;
            if !ai.about(cx.parts.world, m) {
                continue;
            }
            let stock = ai.stock(cx.parts.world, m);
            let has = (stock.health(), stock.ammo());
            let want = stock.needs(|| cx.parts.writes.began(m, has));
            if !want.any() {
                continue;
            }
            let full = want.full;
            let half = stock.tall() / 2.0;
            let Some(at) = cx.pos(m) else { continue };
            self.cells
                .within(at[0], at[2], MONSTER_COLLECT_REACH, &mut found);
            let reached = reaching.iter().find(|r| r.0 == m).map(|r| r.1);
            let world = &*cx.parts.world;
            // (Where it lies is a column; what it is, its record says.)
            let touched = |h: &&Handle| {
                let near = world.things.row(**h).is_some_and(|r| {
                    let q = world.things.pos[r].to_array();
                    let up = (q[1] - at[1]).abs() - half;
                    length([q[0] - at[0], up.max(0.0), q[2] - at[2]]) <= MONSTER_COLLECT_REACH
                });
                near && supply_at(world, cx.parts.players, **h, want).is_some()
            };
            let reached =
                reached.filter(|h| supply_at(world, cx.parts.players, *h, want).is_some());
            let Some(h) = found.iter().find(touched).copied().or(reached) else {
                continue;
            };
            let arms = &cx.parts.players.arms;
            let Some(supply) = supply_of(cx.parts.world, h, arms) else {
                continue;
            };
            let again = cx
                .props(h)
                .filter(|p| p.get("collect_type").and_then(Value::as_str) == Some("item"));
            let again = again
                .and_then(|p| item_of(p, arms)?.pickup.as_ref())
                .map(|p| (p.respawns, p.respawn_time));
            let p = cx.props(m).expect("a taker");
            let mut writes = Vec::new();
            let told = match supply {
                Supply::Health(n) => {
                    let now = supplies::health(p).saturating_add(n).min(full.0);
                    writes.push(("health", Value::Int(now)));
                    now.to_string()
                }
                Supply::Ammo(n) => {
                    let now = supplies::ammo(p).saturating_add(n).min(full.1);
                    writes.push((supplies::AMMO, Value::Int(now)));
                    now.to_string()
                }
                Supply::Rockets(n) => {
                    let has = inventory::count(p, supplies::ROCKETS);
                    let now = has.saturating_add(n).min(supplies::MOST_ROCKETS.max(has));
                    writes.push(inventory::with(p, supplies::ROCKETS, now));
                    now.to_string()
                }
                // (Loaded with rockets, of which some may be there before it.)
                Supply::Weapon(id, loaded) if id == supplies::LAUNCHER => {
                    let has = inventory::count(p, supplies::ROCKETS);
                    let (_, held) = inventory::with(p, id, 1);
                    let mut held = held.as_object().cloned().unwrap_or_default();
                    if supplies::limited(p) {
                        held.insert(supplies::ROCKETS, Value::Int(loaded.max(has)));
                    }
                    writes.push(("inventory", Value::Object(held)));
                    id.to_string()
                }
                Supply::Weapon(id, loaded) => {
                    writes.push(inventory::with(p, id, 1));
                    // Loaded, as it is for a player.
                    if supplies::limited(p) && supplies::ammo(p) < loaded {
                        writes.push((supplies::AMMO, Value::Int(loaded)));
                    }
                    id.to_string()
                }
                Supply::Key(name) => {
                    writes.push(inventory::with(p, &name, 1));
                    name
                }
                Supply::Event => String::new(),
            };
            for (key, value) in writes {
                cx.set(m, key, value);
            }
            self.take_in(cx, h, Taker::Monster(m));
            self.taken(cx, h, again, Some(m), Taker::Monster(m));
            cx.fire_by(m, "OnPickup", Some(&told), None);
            // (What that set off may have hurt those after it.)
            count(&mut monsters.ai, cx);
        }
        reaching.clear();
        monsters.ai.reaching = reaching;
        self.found = found;
    }

    /// The monsters set to collect health take the Sml health they pass, whole
    /// or not, up to [`OVER_MAX`]. (They go looking for the other kind only.)
    fn monsters_take_small(&mut self, cx: &mut Cx<'_>, ai: &mut fio_ai::MonsterAi) {
        const REACH: f64 = MONSTER_COLLECT_REACH;
        for i in 0..self.small.len() {
            let h = self.small[i];
            let Some(gives) = small_for_monsters(cx, h) else {
                continue;
            };
            let Some([x, y, z]) = cx.pos(h) else { continue };
            let near = ai.bodies_in(
                cx.parts.world,
                [x - REACH, z - REACH],
                [x + REACH, z + REACH],
            );
            for b in near {
                let m = b.monster;
                let stock = ai.stock(cx.parts.world, m);
                let Some(at) = cx.pos(m) else { continue };
                let up = ((y - at[1]).abs() - stock.tall() / 2.0).max(0.0);
                let has = stock.health();
                if !stock.takes_health()
                    || has <= 0
                    || !ai.about(cx.parts.world, m)
                    || length([x - at[0], up, z - at[2]]) > REACH
                {
                    continue;
                }
                let full = cx.parts.writes.began(m, (has, stock.ammo())).0;
                let top = (full as f64 * OVER_MAX + 1e-6) as i64;
                if has >= top {
                    continue;
                }
                let now = has.saturating_add(gives).min(top);
                cx.set(m, "health", Value::Int(now));
                self.over.retain(|o| o.0 != m);
                if now > full {
                    self.over.push((m, RUNS_DOWN));
                }
                self.take_in(cx, h, Taker::Monster(m));
                self.taken(cx, h, None, Some(m), Taker::Monster(m));
                cx.fire_by(m, "OnPickup", Some(&now.to_string()), None);
                break;
            }
        }
    }

    /// What Sml health gave them over what they began with goes again. (Of one
    /// that is parked it waits, as all of it does.)
    fn monsters_run_down(&mut self, cx: &mut Cx<'_>, delta: f64) {
        let mut over = std::mem::take(&mut self.over);
        over.retain_mut(|(m, left)| {
            let world = &*cx.parts.world;
            let Some(r) = world.things.row(*m) else {
                return false;
            };
            if world.things.is_parked(r) {
                return true;
            }
            let has = fio_ai::supplies::health(&world.things.props[r]);
            let full = cx.parts.writes.began_with(world, *m).0;
            let gone = match has > full {
                true => runs_down(left, delta).min(has - full),
                false => return false,
            };
            if gone > 0 {
                cx.set(*m, "health", Value::Int(has - gone));
                self.ran_down.push((Whose::Monster(*m), gone));
            }
            has - gone > full
        });
        self.over = over;
    }

    /// The nearest pickup within `range` of `at` a monster could use
    /// (`want`: health, ammo) and is `clear` to get to, but for `not`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn find_supply(
        &mut self,
        world: &World,
        players: &Players,
        at: [f64; 3],
        range: f64,
        want: Want<'_>,
        not: Option<Handle>,
        clear: &dyn Fn([f64; 3]) -> bool,
    ) -> Option<Handle> {
        let mut found = std::mem::take(&mut self.found);
        self.cells.within(at[0], at[2], range, &mut found);
        let mut near: Vec<(f64, Handle, [f64; 3])> = Vec::new();
        for &h in found.iter().filter(|h| Some(**h) != not) {
            let Some(r) = world.things.row(h) else {
                continue;
            };
            let q = world.things.pos[r].to_array();
            let far = length([q[0] - at[0], q[1] - at[1], q[2] - at[2]]);
            // (What gives nothing is taken in passing, not looked for.)
            let event = world.things.props[r].get("collect_type");
            let event = event.and_then(Value::as_str) == Some("event");
            if far <= range && !event && supply_at(world, players, h, want).is_some() {
                near.push((far, h, q));
            }
        }
        self.found = found;
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.iter().find(|n| clear(n.2)).map(|n| n.1)
    }

    /// A pickup comes back where it was placed, not where it was taken (Rust
    /// only; owner, 2026-12-22). One that rides a mover stays with it.
    fn back_to_place(&mut self, cx: &mut Cx<'_>, h: Handle) {
        self.falling.retain(|f| f.0 != h);
        if cx.props(h).is_some_and(|p| !truthy(p, "parent_mover")) {
            self.back_home(cx, h);
        }
    }

    /// A Prop that blew up is whole again: at home, and fading in.
    pub(crate) fn stands_again(&mut self, cx: &mut Cx<'_>, h: Handle) {
        self.back_home(cx, h);
        self.start_respawn_fade(h);
        Self::sounds_back(cx, h);
    }

    /// It is heard that `h` is back.
    fn sounds_back(cx: &mut Cx<'_>, h: Handle) {
        if let Some(at) = cx.pos(h) {
            cx.gameplay.state.sounds.push(crate::sounds::spawned(at));
        }
    }

    /// `h` where it was placed, as it stood there, and still.
    pub(crate) fn back_home(&mut self, cx: &mut Cx<'_>, h: Handle) {
        self.falling.retain(|f| f.0 != h);
        let world = &*cx.parts.world;
        let Some(p) = cx.props(h) else { return };
        let (Some(home), Some(at)) = (cx.parts.writes.authored_pos(world, h), cx.pos(h)) else {
            return;
        };
        let turn = cx
            .parts
            .writes
            .authored_value(world, ObjectRef::Thing(h), "rotation")
            .cloned();
        let turned = p.get("rotation") != turn.as_ref();
        if home.to_array() == at && !turned {
            return;
        }
        if let Some(turn) = turn.filter(|_| turned) {
            cx.set(h, "rotation", turn);
        }
        cx.parts
            .writes
            .set_thing_pos(cx.parts.world, h, home, false);
        self.file_moved(h, home);
        cx.physics.sync_entity_position(cx.parts.world, h, false);
        if let Some(row) = cx.physics.row_of(h) {
            cx.physics.soma.wake(row, Some([0.0; 3]));
        }
    }

    /// `collect_prop(prop)`: the `Collect` input, for the player.
    pub fn collect_prop(&mut self, cx: &mut Cx<'_>, h: Handle) -> bool {
        let can = self.props.contains(&h)
            && !cx.is_disabled(h)
            && cx
                .props(h)
                .is_some_and(|p| collectable(p) && for_players(p));
        can && self.collect(cx, h)
    }

    /// `_report_unknown_item(prop)`: once per Prop.
    fn report_unknown_item(&mut self, cx: &Cx<'_>, h: Handle) {
        if self.reported.contains(&h) {
            return;
        }
        self.reported.push(h);
        let Some(p) = cx.props(h) else { return };
        let id = p.get("collect_item");
        let error = id
            .and_then(Value::as_str)
            .and_then(crate::items::slot_of)
            .and_then(|slot| cx.parts.players.arms.items.errors[slot].as_deref());
        let reason = match error {
            Some(e) => format!("its definition is invalid: {e}"),
            None => "there is no such item".to_string(),
        };
        let name = match p.get("name") {
            Some(v) => fio_logic::pystr::py_str(v),
            None => "Prop".to_string(),
        };
        let id = match id {
            Some(Value::Str(s)) => format!("'{s}'"),
            Some(v) => fio_logic::pystr::py_str(v),
            None => "None".to_string(),
        };
        self.reports
            .push(format!("[Props] {name} gives item {id}, but {reason}"));
    }

    /// `respawn_prop(prop)`: force a collected Prop back (the `Respawn`
    /// input, a plugin).
    pub fn respawn_prop(&mut self, cx: &mut Cx<'_>, h: Handle) -> bool {
        if !self.props.contains(&h) {
            return false;
        }
        self.respawn_timers.retain(|t| t.0 != h);
        let was_taken = self.collected.contains(&h);
        cx.set(h, "collect_collected", Value::Bool(false));
        self.collected.retain(|c| *c != h);
        forget_thing(cx.parts.players, h);
        if was_taken {
            self.back_to_place(cx, h);
            Self::sounds_back(cx, h);
        }
        self.start_respawn_fade(h);
        Self::set_kinematic(cx, h, false);
        cx.fire(h, "OnRespawn");
        true
    }

    /// `_update_respawns(delta)`.
    fn update_respawns(&mut self, cx: &mut Cx<'_>, delta: f64) {
        if self.respawn_timers.is_empty() {
            return;
        }
        let mut any = false;
        for t in &mut self.respawn_timers {
            t.1 -= delta;
            any |= t.1 <= 0.0;
        }
        if !any {
            return;
        }
        let finished: Vec<Handle> = self
            .respawn_timers
            .iter()
            .filter(|t| t.1 <= 0.0)
            .map(|t| t.0)
            .collect();
        for h in finished {
            self.respawn_timers.retain(|t| t.0 != h);
            if !self.props.contains(&h) || cx.props(h).is_none() {
                continue;
            }
            cx.set(h, "collect_collected", Value::Bool(false));
            self.collected.retain(|c| *c != h);
            self.back_to_place(cx, h);
            self.start_respawn_fade(h);
            Self::sounds_back(cx, h);
            Self::set_kinematic(cx, h, false);
            cx.fire(h, "OnRespawn");
        }
    }

    /// `_start_respawn_fade(prop)`: fully transparent, for a 2-second fade.
    fn start_respawn_fade(&mut self, h: Handle) {
        self.set_alpha(h, 0.0);
        match self.respawn_fades.iter_mut().find(|f| f.0 == h) {
            Some(f) => f.1 = RESPAWN_FADE_DURATION,
            None => self.respawn_fades.push((h, RESPAWN_FADE_DURATION)),
        }
    }

    /// `_update_respawn_fades(delta)`.
    fn update_respawn_fades(&mut self, cx: &Cx<'_>, delta: f64) {
        if self.respawn_fades.is_empty() {
            return;
        }
        let step = if delta > 0.0 { delta } else { 0.0 };
        let mut i = 0;
        while i < self.respawn_fades.len() {
            let h = self.respawn_fades[i].0;
            if cx.props(h).is_none() {
                self.respawn_fades.remove(i);
                continue;
            }
            self.respawn_fades[i].1 -= step;
            let left = self.respawn_fades[i].1;
            let remaining = if left > 0.0 { left } else { 0.0 };
            if remaining <= 0.0 {
                self.set_alpha(h, 1.0);
                self.respawn_fades.remove(i);
            } else {
                self.set_alpha(h, 1.0 - remaining / RESPAWN_FADE_DURATION);
                i += 1;
            }
        }
    }

    // -- carrying -------------------------------------------------------------

    /// `_holds(prop)`: carried as a body in the hands (a physics brush's
    /// `BrushBody` has physics on).
    fn holds(cx: &Cx<'_>, o: ObjectRef, p: &Map) -> bool {
        (matches!(o, ObjectRef::Brush(_)) || truthy(p, "physics_enabled")) && cx.body(o).is_some()
    }

    /// `physics.set_kinematic(prop, value)` (nothing without a body).
    pub(crate) fn set_kinematic(cx: &mut Cx<'_>, h: Handle, value: bool) {
        cx.physics
            .set_kinematic(cx.parts.world, cx.parts.writes, h, value);
    }

    /// `_carry_extent(prop)`: the body's horizontal half-width, or 0.
    fn carry_extent(cx: &Cx<'_>, o: ObjectRef) -> f64 {
        match cx.body(o) {
            Some(row) => {
                let half = cx.physics.soma.rows.half[row];
                half[0].max(half[2])
            }
            None => 0.0,
        }
    }

    /// The distance to `o` when the hands can take it from `eye` looking
    /// along `forward` (`_carry_in_view`'s test of one Prop).
    fn reaches(cx: &Cx<'_>, o: ObjectRef, eye: [f64; 3], forward: [f64; 3]) -> Option<f64> {
        let p = cx.settings(o)?;
        let off = match o {
            ObjectRef::Thing(h) => cx.is_disabled(h),
            ObjectRef::Brush(_) => truthy(p, "disabled"),
        };
        if off || !truthy(p, "carry_enabled") {
            return None;
        }
        if truthy(p, "collect_collected") || too_heavy(cx.mass(o, p).as_ref()) {
            return None;
        }
        let q = cx.carry_pos(o)?;
        let d = [q[0] - eye[0], q[1] - eye[1], q[2] - eye[2]];
        let distance = length(d);
        if distance < 0.001 || distance > carry_reach(p) {
            return None;
        }
        if dot(forward, [d[0] / distance, d[1] / distance, d[2] / distance]) < 0.86 {
            return None;
        }
        Some(distance)
    }

    /// `_carry_in_view(eye, forward)`: the nearest carryable Prop in view,
    /// then the physics brushes (Rust-only), each as a Prop.
    fn carryable_in_view(
        &mut self,
        cx: &Cx<'_>,
        eye: [f64; 3],
        forward: [f64; 3],
    ) -> Option<ObjectRef> {
        let mut found = std::mem::take(&mut self.found);
        self.cells
            .within(eye[0], eye[2], self.max_reach, &mut found);
        let mut best: Option<(ObjectRef, f64)> = None;
        // (Those within reach: the rest are not looked at further.)
        let brushes = cx.physics.brush_rows.iter().filter_map(|&row| {
            let row = row as usize;
            let o = ObjectRef::Brush(cx.physics.brushes[row]?);
            let at = cx.physics.soma.origin[row];
            let way = length([at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]]);
            (way <= carry_reach(cx.settings(o)?)).then_some(o)
        });
        for o in found.iter().map(|&h| ObjectRef::Thing(h)).chain(brushes) {
            // A frozen body is never carried (`prop_runtime.frozen`).
            if matches!(o, ObjectRef::Thing(h) if self.frozen.things.contains(&h)) {
                continue;
            }
            // Nor what another player has in their hands.
            if in_hands(cx.parts.players, o) {
                continue;
            }
            let Some(distance) = Self::reaches(cx, o, eye, forward) else {
                continue;
            };
            if best.map_or(true, |b| distance < b.1) {
                best = Some((o, distance));
            }
        }
        self.found = found;
        best.map(|b| b.0)
    }

    /// What is in view taken into the hands.
    fn carry_in_view(&mut self, cx: &mut Cx<'_>, eye: [f64; 3], forward: [f64; 3]) {
        let Some(best) = self.carryable_in_view(cx, eye, forward) else {
            return;
        };
        cx.parts.players.hud.hints_done |= Hint::PickUp as u8;
        self.takes(cx, best);
        if let ObjectRef::Thing(h) = best {
            cx.fire(h, "OnCarried");
        }
    }

    /// The acting player has `o` in their hands from now on.
    pub(crate) fn takes(&mut self, cx: &mut Cx<'_>, o: ObjectRef) {
        cx.parts.players.hands.held = Some(o);
        let yaw = cx.parts.players.body.angle;
        cx.parts.players.hands.held_stuck = 0.0;
        cx.parts.players.hands.jammed = false;
        cx.parts.players.hands.hold_yaw = None;
        let ObjectRef::Thing(h) = o else {
            // A physics brush is a body held as one, taken in the first
            // `_carry`; it has no facing, no carried turn and no I/O.
            return;
        };
        // The billboard's facing is locked at pickup.
        self.set_fixed_yaw(h, Some(yaw));
        self.falling.retain(|f| f.0 != h);
        let holds = Self::holds(cx, o, cx.props(h).expect("candidate"));
        if !holds {
            // Before its turn is remembered: taking a body over may turn
            // it (a barrel on its side is stood up in the hands). A body
            // held as one is taken in the first `_carry`.
            Self::set_kinematic(cx, h, true);
        }
        let p = cx.props(h).expect("candidate");
        cx.parts.players.hands.carry_turn = is_model(p).then(|| CarryTurn {
            yaw0: yaw,
            rotation0: match p.get("rotation") {
                Some(Value::Array(a)) if !a.is_empty() => a.clone(),
                _ => vec![Value::Float(0.0); 3],
            },
        });
    }

    /// `_carry(eye, forward, use_pressed, delta)`.
    fn carry(
        &mut self,
        cx: &mut Cx<'_>,
        eye: [f64; 3],
        forward: [f64; 3],
        use_pressed: bool,
        delta: f64,
    ) {
        let Some(o) = cx.parts.players.hands.held else {
            return;
        };
        let Some(p) = cx.settings(o) else {
            cx.parts.players.hands.held = None;
            return;
        };
        let offset = match p.get("carry_offset").and_then(Value::as_array) {
            Some(a) if a.len() >= 3 => [
                py_float(&a[0]).unwrap_or(0.0),
                py_float(&a[1]).unwrap_or(0.0),
                py_float(&a[2]).unwrap_or(0.0),
            ],
            _ => [0.0, -6.0, 0.0],
        };
        // carry_distance is the gap from the eye to the held body's near
        // side: its own half-width goes on top. Without a body it is the
        // distance to the Prop's origin.
        let mut gap = match p.get("carry_distance") {
            None => 55.0,
            Some(v) => py_float(v).unwrap_or(55.0),
        };
        let holds = Self::holds(cx, o, p);
        if cx.parts.players.hands.held_measured != Some(o) {
            cx.parts.players.hands.held_extent = Self::carry_extent(cx, o);
            cx.parts.players.hands.held_measured = Some(o);
        }
        if cx.parts.players.hands.held_extent > 0.0 {
            gap = gap.max(MIN_CARRY_GAP);
        }
        let distance = gap + cx.parts.players.hands.held_extent;
        let hands = [
            eye[0] + forward[0] * distance + offset[0],
            eye[1] + forward[1] * distance + offset[1],
            eye[2] + forward[2] * distance + offset[2],
        ];
        cx.parts.players.hands.hands_reach = std::array::from_fn(|k| hands[k] - eye[k]);
        cx.parts.players.hands.jammed = false;
        let (hands, yaw_through) = self.hands_through_portal(cx, eye, hands, o, holds);
        if holds {
            // A body in the hands: steered to them, never put there, so a
            // wall stops it. Kept from them too long, it slips.
            if self.hold(cx, o, hands) {
                return;
            }
            let row = cx.body(o).expect("held body");
            match cx.physics.soma.hold_gap(row) {
                Some(gap) if gap > HOLD_BREAK => cx.parts.players.hands.held_stuck += delta,
                _ => cx.parts.players.hands.held_stuck = 0.0,
            }
            if cx.parts.players.hands.jammed {
                cx.parts.players.hands.held_stuck = 0.0;
            }
            if cx.parts.players.hands.held_stuck >= HOLD_BREAK_TIME {
                self.let_go(cx, o, None);
                return;
            }
            if !use_pressed {
                cx.parts.players.hud.hint(Hint::Drop, "[RMB] Drop", None);
                return;
            }
            if !matches!(o, ObjectRef::Thing(h) if self.stow(cx, h, eye, forward)) {
                self.let_go(cx, o, None);
            }
            return;
        }
        let ObjectRef::Thing(h) = o else {
            // A brush whose body is gone: nothing left to carry.
            cx.parts.players.hands.held = None;
            return;
        };
        cx.parts
            .writes
            .set_thing_pos(cx.parts.world, h, DVec3::from_array(hands), false);
        self.cells.moved(h, hands[0], hands[2]);
        self.turn_with_player(cx, h, yaw_through);

        if !use_pressed {
            cx.parts.players.hud.hint(Hint::Drop, "[RMB] Drop", None);
            return;
        }
        if !self.stow(cx, h, eye, forward) {
            self.put_down(cx, h);
        }
    }

    /// The acting player's hands let go of Prop `h` where it is, without a drop.
    pub(crate) fn free_hands(&mut self, cx: &mut Cx<'_>, h: Handle) {
        self.forget_held(&mut cx.parts.players.hands);
        if let Some(row) = cx.physics.row_of(h) {
            cx.physics.soma.acting = cx.parts.players.id;
            cx.physics.soma.let_go(row, Some([0.0; 3]));
        }
    }

    /// `moved(prop)`: something else moved Prop `h`.
    pub(crate) fn file_moved(&mut self, h: Handle, at: DVec3) {
        self.cells.moved(h, at.x, at.z);
    }

    /// `_hands_through_portal(eye, hands, prop)`: where the hands are when
    /// the reach from `eye` to `hands` goes into an open portal -- on
    /// through it, out of its partner, so what the player carries goes
    /// through ahead of them (a held body is steered to the aperture and
    /// the portal takes it). A Prop wider or taller than the aperture is
    /// held short of it instead, stuck on its frame, and the player is held
    /// back with it ([`crate::portals::Portals::hold_player_back`]; Python
    /// drops it there).
    /// Returns `(hands, yaw turn through the portal in radians)`.
    fn hands_through_portal(
        &mut self,
        cx: &mut Cx<'_>,
        eye: [f64; 3],
        hands: [f64; 3],
        o: ObjectRef,
        holds: bool,
    ) -> ([f64; 3], f64) {
        use crate::portals::BodyWorld;
        let Some(reach) = cx.portals.as_mut() else {
            return (hands, 0.0);
        };
        if reach.portals.rows.is_empty() {
            return (hands, 0.0);
        }
        let Some((a, b, t)) = reach.portals.segment_through(eye, hands) else {
            return (hands, 0.0);
        };
        let mut bodies = crate::body_transit::SessionBodies {
            world: &mut *cx.parts.world,
            log: &mut *cx.parts.writes,
            props: &mut *cx.physics,
            grid: cx.grid,
            moving: reach.moving,
            runtime: &cx.gameplay.state.movers,
            solver: cx.parts.solver,
            meshes: reach.meshes,
            rows: Vec::new(),
        };
        let body = bodies.body(o);
        if body.map_or(true, |b| reach.portals.fits_aperture(a, &b)) {
            let through = reach.portals.map_through(a, b, hands);
            if holds && body.is_some() {
                // Held bodies are left out of the portals' own crossing
                // test: once this one is into the aperture, it is taken
                // through. Until it is through, the hands straight ahead
                // take it into the aperture; then the hands through.
                reach.portals.take_held_through(&mut bodies, o, a, b);
                if let Some(now) = bodies.body(o) {
                    let c = now.centre;
                    let d2 = |p: [f64; 3]| {
                        let d = [c[0] - p[0], c[1] - p[1], c[2] - p[2]];
                        d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
                    };
                    if d2(hands) < d2(through) {
                        return (hands, 0.0);
                    }
                }
            }
            return (through, reach.portals.yaw_turn(a, b));
        }
        let d = [hands[0] - eye[0], hands[1] - eye[1], hands[2] - eye[2]];
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if length <= 1e-6 {
            return (hands, 0.0);
        }
        cx.parts.players.hands.jammed = true;
        let room = t * length - cx.parts.players.hands.held_extent - 1.0;
        let short = (if room > 1.0 { room } else { 1.0 }) / length;
        (
            [
                eye[0] + d[0] * short,
                eye[1] + d[1] * short,
                eye[2] + d[2] * short,
            ],
            0.0,
        )
    }

    /// `_hold(prop, hands)`: `Soma.hold`, turned as far as the player has
    /// turned since taking it. True when it can no longer be held.
    fn hold(&mut self, cx: &mut Cx<'_>, o: ObjectRef, hands: [f64; 3]) -> bool {
        let yaw = cx.parts.players.body.angle;
        let turn = cx
            .parts
            .players
            .hands
            .hold_yaw
            .map_or(0.0, |t| degrees(yaw - t));
        cx.physics.soma.acting = cx.parts.players.id;
        let taken = cx
            .body(o)
            .and_then(|row| cx.physics.soma.hold(row, hands, turn));
        match taken {
            None => {
                cx.parts.players.hands.held = None;
                true
            }
            Some(taken) => {
                if taken {
                    cx.parts.players.hands.hold_yaw = Some(yaw);
                }
                false
            }
        }
    }

    /// `throw()`: throw what the player holds as a body, along the view.
    /// False when nothing is held that way (the shot is then a shot).
    pub fn throw(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(o) = cx.parts.players.hands.held else {
            return false;
        };
        let Some(p) = cx.settings(o) else {
            return false;
        };
        if !Self::holds(cx, o, p) {
            return false;
        }
        let speed = throw_speed(cx.mass(o, p).as_ref());
        let player = &cx.parts.players.body;
        let (_, forward) = view_of(player);
        let moving = player.velocity;
        let velocity = [
            forward[0] * speed + moving.x as f64,
            forward[1] * speed + moving.y as f64,
            forward[2] * speed + moving.z as f64,
        ];
        self.let_go(cx, o, Some(velocity));
        true
    }

    /// `_let_go(prop, velocity)`: a held body out of the hands (thrown at
    /// `velocity`).
    fn let_go(&mut self, cx: &mut Cx<'_>, o: ObjectRef, velocity: Option<[f64; 3]>) {
        cx.parts.players.hands.held = None;
        cx.parts.players.hands.held_stuck = 0.0;
        cx.parts.players.hands.jammed = false;
        let row = cx.body(o);
        if let Some(row) = row {
            cx.physics.soma.acting = cx.parts.players.id;
            cx.physics.soma.let_go(row, velocity);
        }
        if velocity.is_none() {
            let drop = cx
                .settings(o)
                .and_then(|p| p.get("drop_velocity"))
                .and_then(py_float)
                .unwrap_or(0.0);
            if drop != 0.0 {
                if let Some(row) = row {
                    let v = cx.physics.soma.rows.velocity[row];
                    cx.physics.soma.wake(row, Some([v[0], v[1] + drop, v[2]]));
                }
            }
        }
        cx.parts.players.hands.carry_turn = None;
        cx.parts.players.hands.hold_yaw = None;
        if let ObjectRef::Thing(h) = o {
            self.set_fixed_yaw(h, None);
            cx.fire(h, "OnDropped");
        }
    }

    /// `_turn_with_player(prop, extra)`: `extra` radians more (the turn of
    /// a portal it is held through).
    fn turn_with_player(&mut self, cx: &mut Cx<'_>, h: Handle, extra: f64) {
        let Some(turn) = &cx.parts.players.hands.carry_turn else {
            return;
        };
        let delta = degrees(cx.parts.players.body.angle - turn.yaw0 + extra);
        let mut rotation = turn.rotation0.clone();
        while rotation.len() < 3 {
            rotation.push(Value::Float(0.0));
        }
        let Some(yaw) = py_float(&turn.rotation0[1.min(turn.rotation0.len() - 1)]) else {
            return;
        };
        rotation[1] = Value::Float(yaw + delta);
        let rotation = Value::Array(rotation);
        if cx.props(h).and_then(|p| p.get("rotation")) != Some(&rotation) {
            cx.set(h, "rotation", rotation);
        }
    }

    /// `drop_held()`.
    pub fn drop_held(&mut self, cx: &mut Cx<'_>) {
        let Some(o) = cx.parts.players.hands.held else {
            return;
        };
        if cx.settings(o).is_some_and(|p| Self::holds(cx, o, p)) {
            self.let_go(cx, o, None);
            return;
        }
        match o {
            ObjectRef::Thing(h) => self.put_down(cx, h),
            ObjectRef::Brush(_) => cx.parts.players.hands.held = None,
        }
    }

    /// `_put_down(prop)`: it falls from where it is.
    fn put_down(&mut self, cx: &mut Cx<'_>, h: Handle) {
        cx.parts.players.hands.held = None;
        let velocity = cx
            .props(h)
            .and_then(|p| p.get("drop_velocity"))
            .map_or(Some(0.0), py_float)
            .unwrap_or(0.0);
        let body = cx.physics.row_of(h);
        let physics_drop =
            body.is_some() && cx.props(h).is_some_and(|p| truthy(p, "physics_enabled"));
        Self::set_kinematic(cx, h, false);
        if physics_drop {
            let row = body.expect("body");
            cx.physics.soma.wake(row, Some([0.0, velocity, 0.0]));
        } else {
            // A carryable Prop need not opt into physics: released, it
            // falls to the floor here.
            let fall = Fall {
                velocity,
                rested: false,
                drift: None,
            };
            match self.falling.iter_mut().find(|f| f.0 == h) {
                Some(f) => f.1 = fall,
                None => self.falling.push((h, fall)),
            }
        }
        self.set_fixed_yaw(h, None);
        cx.parts.players.hands.carry_turn = None;
        cx.fire(h, "OnDropped");
    }

    /// `h`, left in the air, falls to the floor.
    pub(crate) fn let_fall(&mut self, h: Handle) {
        self.falling.push((
            h,
            Fall {
                velocity: 0.0,
                rested: false,
                drift: None,
            },
        ));
    }

    /// `_update_falling(delta)`: released non-physics Props fall to the
    /// floor.
    fn update_falling(&mut self, cx: &mut Cx<'_>, delta: f64) {
        if self.falling.is_empty() {
            return;
        }
        // `-world_gravity(physics)`: as bodies fall now.
        let drop_gravity = -cx.physics.soma.gravity;
        let kill_y = cx.kill_height;
        let mut i = 0;
        while i < self.falling.len() {
            let (h, state) = self.falling[i];
            let (Some(at), Some(p)) = (cx.pos(h), cx.props(h)) else {
                self.falling.remove(i);
                continue;
            };
            let mut fall = drop_gravity;
            let field = &cx.gameplay.state.gravity;
            if field.active {
                // In a gravity volume, by its gravity.
                let here = field.gravity_at(cx.grid, at[0], at[1], at[2], AFFECTS_PHYSICS);
                if here.volume.is_some() && (here.down != WORLD_DOWN || here.zero_g()) {
                    let half = drop_half(p);
                    if self.fall_along(cx, i, at, half, here, drop_gravity, delta) {
                        self.falling.remove(i);
                    } else {
                        i += 1;
                    }
                    continue;
                }
                fall = drop_gravity * here.scale;
            }
            let velocity = DROP_TERMINAL_VELOCITY.min(state.velocity + fall * delta);
            let old_y = at[1];
            let new_y = old_y - velocity * delta;
            let half_height = drop_half(p);
            let start_y = (old_y + half_height).max(new_y + half_height);
            let mut floor_y = cx.grid.raycast_down(at[0], at[2], start_y, 0);
            if let Some(ground) = cx.grid.terrain_heights(&[at[0]], &[at[2]]) {
                let g = ground[0];
                if !g.is_nan() && floor_y.map_or(true, |f| g > f) {
                    floor_y = Some(g);
                }
            }
            if let Some(floor) = floor_y.filter(|f| new_y <= f + half_height) {
                let y = floor + half_height;
                self.move_to(cx, h, [at[0], y, at[2]]);
                self.falling.remove(i);
                let rested = state.rested && (y - old_y).abs() <= REST_STILL;
                if !rested {
                    cx.fire(h, "OnRest");
                }
                continue;
            }
            if !new_y.is_finite() || new_y < kill_y {
                // Out of the world: retired where it left it.
                if new_y.is_finite() {
                    self.move_to(cx, h, [at[0], kill_y, at[2]]);
                }
                self.falling.remove(i);
                continue;
            }
            self.move_to(cx, h, [at[0], new_y, at[2]]);
            self.falling[i].1 = Fall {
                velocity,
                rested: false,
                drift: Some(WORLD_DOWN),
            };
            i += 1;
        }
    }

    /// `_fall_along(prop, state, here, drop_gravity, delta)`: one tick of a
    /// dropped Prop (`falling[i]`, at `at`) falling along a gravity volume's
    /// own down. In zero-g it drifts the way it was going, slowing. It lands
    /// on the world's surface across its fall. True when it came to rest.
    #[allow(clippy::too_many_arguments)]
    fn fall_along(
        &mut self,
        cx: &mut Cx<'_>,
        i: usize,
        at: [f64; 3],
        half: f64,
        here: GravityState,
        drop_gravity: f64,
        delta: f64,
    ) -> bool {
        use fio_physics::rigid::{step, sweep, world as contacts};
        let (h, mut state) = self.falling[i];
        let way = if here.zero_g() {
            state.velocity *= det::exp(-step::ZERO_G_DAMPING * delta);
            state.drift.unwrap_or(here.down)
        } else {
            let v = state.velocity + drop_gravity * here.scale * delta;
            state.velocity = DROP_TERMINAL_VELOCITY.min(v);
            here.down
        };
        state.drift = Some(way);
        self.falling[i].1 = state;
        let go = state.velocity * delta;
        if go.is_nan() || go <= 1e-9 {
            return false;
        }
        let along =
            |p: [f64; 3], s: f64| -> [f64; 3] { std::array::from_fn(|k| p[k] + way[k] * s) };
        // Longest move before the world is looked at again: under the
        // thinnest wall.
        let steps = (go / DROP_PROBE_STEP).ceil().max(1.0) as usize;
        let mut pos = at;
        let mut out = contacts::WorldContacts::default();
        let mut swept = sweep::Sweep::default();
        let grid = cx.grid;
        let mut meets = |foot: [f64; 3], from: [f64; 3]| -> Option<f64> {
            contacts::world_contacts(grid, &[foot], &[from], None, &mut out);
            let n = out.normal[0];
            let against = -(n[0] * way[0] + n[1] * way[1] + n[2] * way[2]);
            (out.depth[0] > 0.0 && against > 0.5).then_some(out.depth[0])
        };
        for _ in 0..steps {
            let before = along(pos, half);
            let mut next = along(pos, go / steps as f64);
            let foot = along(next, half);
            let mut landed = meets(foot, before);
            if landed.is_none() {
                // Right through a wall thinner than the step: met where the
                // fall first enters it (from a hair behind, so a step from
                // right on a face counts), if that faces it.
                let back = along(before, -contacts::EDGE);
                sweep::sweep(grid, &[foot], &[back], 0.0, &mut swept);
                let share = swept.times[0];
                if share < 1.0 {
                    let tip = std::array::from_fn(|k| back[k] + (foot[k] - back[k]) * share);
                    landed = meets(tip, back);
                    if landed.is_some() {
                        next = along(tip, -half);
                    }
                }
            }
            if let Some(depth) = landed {
                // Landed: back out along the fall, onto the surface.
                pos = along(next, -depth);
                self.move_to(cx, h, pos);
                let still = (0..3).all(|k| (pos[k] - at[k]).abs() <= REST_STILL);
                let rested = state.rested && still;
                if here.zero_g() {
                    // Drifted into it: stopped there, and come to rest, once.
                    // Kept falling, so a change of gravity moves it.
                    state.velocity = 0.0;
                    state.rested = true;
                    self.falling[i].1 = state;
                }
                if !rested {
                    cx.fire(h, "OnRest");
                }
                return !here.zero_g();
            }
            pos = next;
            state.rested = false;
        }
        self.falling[i].1 = state;
        self.move_to(cx, h, pos);
        false
    }

    fn move_to(&mut self, cx: &mut Cx<'_>, h: Handle, pos: [f64; 3]) {
        cx.parts
            .writes
            .set_thing_pos(cx.parts.world, h, DVec3::from_array(pos), false);
        self.cells.moved(h, pos[0], pos[2]);
    }
}

/// Whether any player holds `o`.
fn in_hands(players: &Players, o: ObjectRef) -> bool {
    players.iter().any(|p| p.hands.held == Some(o))
}

/// `h` is gone, or back where it belongs: out of any hands.
fn forget_thing(players: &mut Players, h: Handle) {
    for p in players.iter_mut() {
        if p.hands.held == Some(ObjectRef::Thing(h)) {
            p.hands.held = None;
        }
    }
}

/// `_length(v)`: `math.sqrt(sum(x * x for x in v))`.
fn length(v: [f64; 3]) -> f64 {
    (0.0 + v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// `_dot(a, b)`: `sum(x * y for x, y in zip(a, b))`.
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    0.0 + a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `str.title()` for the collect types (ASCII).
fn py_title(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_word = false;
    for c in text.chars() {
        if c.is_alphabetic() {
            if in_word {
                out.extend(c.to_lowercase());
            } else {
                out.extend(c.to_uppercase());
            }
            in_word = true;
        } else {
            out.push(c);
            in_word = false;
        }
    }
    out
}

/// `_interaction_reach(prop)`.
fn interaction_reach(p: &Map) -> f64 {
    let mut reach: f64 = 0.0;
    if truthy(p, "carry_enabled") {
        reach = reach.max(match p.get("carry_reach") {
            None => DEFAULT_CARRY_REACH,
            Some(v) => py_float(v).unwrap_or(DEFAULT_CARRY_REACH),
        });
    }
    if truthy(p, "collect_enabled") {
        let by_use = p.get("collect_activation").and_then(Value::as_str) == Some("use");
        reach = reach.max(if by_use {
            DEFAULT_COLLECT_USE_REACH
        } else {
            DEFAULT_COLLECT_WALK_REACH
        });
    }
    reach
}

/// `_collectable(prop)`, of one that is not disabled.
fn collectable(p: &Map) -> bool {
    truthy(p, "collect_enabled") && !truthy(p, "collect_collected")
}

/// Whether a pickup is seen to go into whoever took it: weapons, ammunition
/// and health shown as pictures, and a game's own coins.
fn goes_in(p: &Map) -> bool {
    let is = |key: &str, default: &'static str| p.get(key).map_or(Some(default), Value::as_str);
    p.contains_key("coin")
        || is("render_mode", "billboard") == Some("billboard")
            && matches!(
                is("collect_type", "health"),
                Some("item" | "ammo" | "rockets" | "health" | SML_HEALTH)
            )
}

/// How long a pickup takes to shrink into whoever took it, in seconds.
pub const TAKES_IN: f64 = 0.28;

/// Who took a pickup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taker {
    Monster(Handle),
    /// By [`crate::players::PlayerSlot::id`].
    Player(u32),
}

/// A pickup ([`goes_in`]) on its way into whoever took it: only to be
/// seen, the taking is done.
#[derive(Clone, Copy, Debug)]
pub struct TakenIn {
    pub coin: Handle,
    pub by: Taker,
    /// Seconds to go, of [`TAKES_IN`].
    pub left: f64,
}

/// "Who can collect?" (`collect_by`; Rust only): everyone unless it says.
fn for_players(p: &Map) -> bool {
    p.get("collect_by").and_then(Value::as_str) != Some("monsters")
}

/// What a Sml health gives.
fn sml_gives(p: &Map) -> i64 {
    let value = p.get("collect_value").and_then(py_int);
    value.unwrap_or(SML_HEALTH_GIVES).max(0)
}

/// What Sml health `h` gives, if it is there for monsters to walk over.
fn small_for_monsters(cx: &Cx<'_>, h: Handle) -> Option<i64> {
    let p = cx.props(h)?;
    let theirs = p.get("collect_by").and_then(Value::as_str) != Some("players");
    let there = !cx.is_disabled(h)
        && collectable(p)
        && theirs
        && !activation_by_use(p, &cx.parts.players.arms)
        && !in_hands(cx.parts.players, ObjectRef::Thing(h));
    there.then(|| sml_gives(p))
}

/// Health that this player leaves lying: Sml health with no room for any more,
/// the other kind when they have all their health already (owner,
/// 2026-12-29; in Python it is taken all the same).
fn no_use_for(p: &Map, player: &PlayerSlot) -> bool {
    let v = &player.vitals;
    let whole = v.health >= v.max_health;
    match p.get("collect_type").map_or(Some("health"), Value::as_str) {
        Some(SML_HEALTH) => v.health <= 0.0 || v.health >= v.max_health * OVER_MAX,
        Some("health") => whole && value_of(p) >= 0,
        Some("item") if whole => {
            let pickup = item_of(p, &player.arms).and_then(|i| i.pickup.as_ref());
            pickup.is_some_and(|i| i.effect == Effect::Health && i.amount >= 0)
        }
        _ => false,
    }
}

/// Whether a pickup gives a weapon.
fn is_weapon(p: &Map, arms: &Arms) -> bool {
    p.get("collect_type").and_then(Value::as_str) == Some("item")
        && item_of(p, arms).is_some_and(|i| i.weapon.is_some())
}

/// `collect_value`.
fn value_of(p: &Map) -> i64 {
    p.get("collect_value")
        .map_or(25, |v| py_int(v).unwrap_or(25))
}

/// What a monster can use a pickup for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Supply {
    Health(i64),
    Ammo(i64),
    Rockets(i64),
    /// The weapon's item name, and the shots it comes with.
    Weapon(&'static str, i64),
    Key(String),
    /// Nothing: its `OnCollected` says what it does.
    Event,
}

/// What a monster gets from a pickup lying about; armour, and what is taken
/// with the use key, are left to players.
fn supply_of(world: &World, h: Handle, arms: &Arms) -> Option<Supply> {
    let r = world.things.row(h).filter(|&r| !world.things.is_off(r))?;
    let p = &world.things.props[r];
    let theirs = p.get("collect_by").and_then(Value::as_str) != Some("players");
    if !collectable(p) || !theirs || activation_by_use(p, arms) {
        return None;
    }
    let value = || value_of(p);
    let weapon = |item: &Item| {
        let w = item.weapon.as_ref().filter(|w| w.fires())?;
        Some(Supply::Weapon(item.id(), w.ammo))
    };
    let got = match p
        .get("collect_type")
        .map_or(Some("health"), Value::as_str)?
    {
        "health" => Supply::Health(value()),
        "ammo" => Supply::Ammo(value()),
        "rockets" => Supply::Rockets(value()),
        "event" => Supply::Event,
        "key" => Supply::Key(
            p.get("collect_key_name")
                .map_or("blue_key".into(), fio_geometry::py::py_str),
        ),
        "item" => {
            let item = item_of(p, arms)?;
            let Some(pickup) = &item.pickup else {
                return weapon(item);
            };
            match pickup.effect {
                Effect::Health => Supply::Health(pickup.amount),
                Effect::Ammo => Supply::Ammo(pickup.amount),
                Effect::Rockets => Supply::Rockets(pickup.amount),
                Effect::Key => Supply::Key(pickup.key_name.clone()),
                Effect::Weapon => weapon(arms.items.resolve(&pickup.item_id)?)?,
                Effect::Armor => return None,
            }
        }
        _ => return None,
    };
    match &got {
        Supply::Health(n) | Supply::Ammo(n) | Supply::Rockets(n) => *n > 0,
        Supply::Key(name) => !name.is_empty(),
        Supply::Weapon(..) | Supply::Event => true,
    }
    .then_some(got)
}

/// Where pickup `h` lies, if it gives what is wanted (health, ammo) and is
/// in no one's hands.
pub(crate) fn supply_at(
    world: &World,
    players: &Players,
    h: Handle,
    want: Want<'_>,
) -> Option<[f64; 3]> {
    let r = world
        .things
        .row(h)
        .filter(|&r| world.things.kinds[r].is_prop())?;
    let lacks = |of: Option<fio_ai::supplies::Carried<'_>>, name: &str| {
        of.is_some_and(|c| c.count(name) == 0)
    };
    let wanted = match supply_of(world, h, &players.arms)? {
        Supply::Health(_) => want.health,
        Supply::Ammo(_) => want.ammo,
        Supply::Rockets(_) => want.rockets,
        Supply::Weapon(id, _) => lacks(want.weapons, id),
        Supply::Key(name) => lacks(want.keys, &name),
        Supply::Event => true,
    };
    (wanted && !in_hands(players, ObjectRef::Thing(h))).then(|| world.things.pos[r].to_array())
}

/// `_item(prop)`: the compiled item an `item` pickup gives.
fn item_of<'a>(p: &Map, arms: &'a Arms) -> Option<&'a Item> {
    arms.items.resolve(p.get("collect_item")?.as_str()?)
}

/// `_activation(prop) == 'use'`: an item says for itself (a pickup item by
/// its definition, a weapon by walking over it); health, ammo and keys use
/// the Prop's own setting.
fn activation_by_use(p: &Map, arms: &Arms) -> bool {
    if p.get("collect_type").and_then(Value::as_str) == Some("item") {
        return item_of(p, arms)
            .and_then(|item| item.pickup.as_ref())
            .is_some_and(|pickup| pickup.by_use);
    }
    p.get("collect_activation").and_then(Value::as_str) == Some("use")
}

/// `carry_reach` of a Prop's or a physics brush's own.
fn carry_reach(p: &Map) -> f64 {
    match p.get("carry_reach") {
        None => DEFAULT_CARRY_REACH,
        Some(v) => py_float(v).unwrap_or(DEFAULT_CARRY_REACH),
    }
}

/// `_too_heavy(properties)`, given `properties.get('mass')`.
fn too_heavy(mass: Option<&Value>) -> bool {
    match mass {
        None => STANDARD_MASS >= HEAVY_MASS,
        Some(v) => py_float(v).is_some_and(|m| m >= HEAVY_MASS),
    }
}

/// `_is_model(prop)`.
fn is_model(p: &Map) -> bool {
    p.get("render_mode").and_then(Value::as_str) == Some("model") && truthy(p, "model_path")
}

/// `_drop_half(prop)`.
fn drop_half(p: &Map) -> f64 {
    match p.get("sprite_size") {
        None => 16.0,
        Some(Value::Array(a)) if a.len() >= 2 => match py_float(&a[1]) {
            Some(h) => (h * 0.5).max(1.0),
            None => 16.0,
        },
        Some(_) => 16.0,
    }
}

/// `_give_health(amount)`. Who is over the maximum loses nothing by it.
fn give_health(vitals: &mut Vitals, amount: f64) {
    let top = match amount >= 0.0 {
        true => PLAYER_MAX_HEALTH.max(vitals.health),
        false => PLAYER_MAX_HEALTH,
    };
    vitals.health = top.min(vitals.health + amount);
}

/// What the console's `give` hands the acting player (Rust only), as a
/// pickup would: `health`, `ammo` and `armour` by the amount, `key <name>`,
/// or an item by its id. Why not, when it cannot.
pub(crate) fn give(cx: &mut Cx<'_>, what: &str, amount: i64) -> Result<(), String> {
    let player = &mut *cx.parts.players;
    if player.vitals.health <= 0.0 {
        return Err("the player is dead".into());
    }
    match what {
        "health" => give_health(&mut player.vitals, amount.max(0) as f64),
        SML_HEALTH => {
            player.vitals.sml_health(amount as f64);
        }
        "ammo" => give_ammo(&mut player.arms, amount),
        "rockets" => give_rockets(&mut player.arms, amount),
        "armour" | "armor" => {
            player.vitals.armor = PLAYER_MAX_ARMOR.min(player.vitals.armor + amount.max(0) as f64);
        }
        _ => {
            if let Some(name) = what.strip_prefix("key ") {
                give_key(player, name.trim());
                return Ok(());
            }
            let Some(slot) = crate::items::slot_of(what) else {
                return Err(format!(
                    "'{what}' is not health, sml_health, ammo, rockets, armour, key <name> or an item ({})",
                    crate::items::ITEM_IDS.join(", ")
                ));
            };
            let item = player.arms.items.by_slot(slot).cloned();
            let something = |i: &Item| i.weapon.is_some() || i.pickup.is_some();
            if !item
                .filter(something)
                .is_some_and(|item| give_item(cx, &item))
            {
                return Err(format!("item '{what}' is not set up in this map"));
            }
        }
    }
    Ok(())
}

/// What the console's `take` takes from a player (Rust only): `ammo` and
/// `armour` by the amount (`None`: all of it), `key <name>`, a weapon by its
/// id, or `all` there is. It takes nothing when there is too little.
pub(crate) fn take(player: &mut PlayerSlot, what: &str, amount: Option<i64>) -> Result<(), String> {
    let has = |has: i64| match amount {
        Some(n) if n > has => Err(format!("the player has {has} {what}, not {n}")),
        n => Ok(n.unwrap_or(has)),
    };
    match what {
        "all" => {
            (player.arms.ammo, player.arms.rockets) = (0, 0);
            player.vitals.armor = 0.0;
            player.keys.clear();
            for slot in 0..player.arms.weapons.len() {
                player.arms.take_weapon(slot);
            }
        }
        "ammo" => {
            let ammo = player.arms.ammo.max(0);
            player.arms.ammo = ammo - has(ammo)?;
        }
        "rockets" => {
            let rockets = player.arms.rockets.max(0);
            player.arms.rockets = rockets - has(rockets)?;
        }
        "armour" | "armor" => {
            let n = has(player.vitals.armor.floor() as i64)?;
            player.vitals.armor = if amount.is_none() {
                0.0
            } else {
                player.vitals.armor - n as f64
            };
        }
        _ => {
            if let Some(name) = what.strip_prefix("key ").map(str::trim) {
                if !player.keys.remove(name) {
                    return Err(format!("the player has no key '{name}'"));
                }
            } else {
                match crate::items::slot_of(what) {
                    Some(slot) if player.arms.take_weapon(slot) => {}
                    Some(_) => return Err(format!("the player does not have '{what}'")),
                    None => {
                        return Err(format!(
                        "'{what}' is not ammo, rockets, armour, key <name>, a weapon ({}) or all",
                        crate::items::ITEM_IDS.join(", ")
                    ))
                    }
                }
            }
        }
    }
    Ok(())
}

/// `_give_ammo(amount)`.
fn give_ammo(arms: &mut Arms, amount: i64) {
    arms.ammo = arms.ammo.max(0).saturating_add(amount.max(0));
}

/// Some for the rocket launcher, which one may have yet to find.
fn give_rockets(arms: &mut Arms, amount: i64) {
    arms.rockets = arms.rockets.max(0).saturating_add(amount.max(0));
}

/// `_give_key(key_name)`.
fn give_key(player: &mut PlayerSlot, name: &str) {
    if !name.is_empty() {
        player.keys.insert(name.to_string());
        player.hud.hud_key_name = Some(name.to_string());
    }
}

/// `_give_item(item)`: false when there is nothing to give.
fn give_item(cx: &mut Cx<'_>, item: &Item) -> bool {
    if item.weapon.is_some() {
        cx.parts.players.arms.give_weapon(item.slot, true);
        return true;
    }
    let Some(pickup) = &item.pickup else {
        return true;
    };
    match pickup.effect {
        Effect::Health => give_health(&mut cx.parts.players.vitals, pickup.amount as f64),
        Effect::Ammo => give_ammo(&mut cx.parts.players.arms, pickup.amount),
        Effect::Rockets => give_rockets(&mut cx.parts.players.arms, pickup.amount),
        Effect::Armor => {
            // `LogicPlayer.give_armor(amount)`.
            let p = &mut cx.parts.players.vitals;
            p.armor = PLAYER_MAX_ARMOR.min(p.armor + pickup.amount.max(0) as f64);
        }
        Effect::Key => give_key(cx.parts.players, &pickup.key_name),
        Effect::Weapon => {
            let weapon = cx
                .parts
                .players
                .arms
                .items
                .resolve(&pickup.item_id)
                .filter(|w| w.weapon.is_some())
                .map(|w| w.slot);
            match weapon {
                Some(slot) => cx.parts.players.arms.give_weapon(slot, true),
                None => return false,
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::TickInput;
    use crate::session::PlaySession;

    /// Generated with CPython 3.13: `hash((cx, cz)) & (2**64 - 1)`.
    #[test]
    fn cell_hash_is_cpythons_tuple_hash() {
        for (cell, want) in [
            ((0, 0), 0x8a9e_a735_17b2_b067_u64),
            ((0, -1), 0x7436_8f52_cafd_ac3c),
            ((-1, 0), 0x23be_1065_7299_3a50),
            ((3, -7), 0xfbc0_4fa1_a954_9d55),
            ((-1, -1), 0x0d55_f883_25e4_3625),
            ((1 << 40, 5), 0x4da0_6539_b304_8836),
        ] {
            assert_eq!(py_hash_cell(cell), want, "{cell:?}");
        }
    }

    /// Generated with CPython 3.13: `s = set(); [s.add(c) for c in cells];
    /// list(s)` (through one and two table resizes).
    #[test]
    fn set_order_matches_cpython() {
        let cases: [(&[Cell], &[Cell]); 7] = [
            (&[(3, -2), (5, -1)], &[(5, -1), (3, -2)]),
            (&[(6, 5), (5, 4), (2, -6)], &[(5, 4), (2, -6), (6, 5)]),
            (
                &[(1, 6), (-3, 4), (-6, -4), (-5, -1)],
                &[(1, 6), (-3, 4), (-5, -1), (-6, -4)],
            ),
            (
                &[(1, -3), (0, 2), (-5, 3), (-3, -6), (5, -3)],
                &[(-3, -6), (-5, 3), (5, -3), (0, 2), (1, -3)],
            ),
            (
                &[(0, -2), (-4, 6), (0, -4), (6, 6), (-5, -4), (3, 3)],
                &[(0, -4), (-5, -4), (-4, 6), (3, 3), (6, 6), (0, -2)],
            ),
            (
                &[
                    (1, -4),
                    (-4, -6),
                    (-6, -3),
                    (6, -3),
                    (-4, -4),
                    (-2, -1),
                    (-3, 2),
                    (4, 4),
                    (-3, -4),
                ],
                &[
                    (4, 4),
                    (1, -4),
                    (-2, -1),
                    (-4, -6),
                    (-6, -3),
                    (6, -3),
                    (-4, -4),
                    (-3, -4),
                    (-3, 2),
                ],
            ),
            (
                &[
                    (5, -3),
                    (0, -2),
                    (-6, -1),
                    (0, -4),
                    (-4, -2),
                    (-5, -1),
                    (-2, 3),
                    (3, -6),
                    (3, 4),
                    (5, -1),
                    (-5, -2),
                    (-1, -2),
                    (1, 5),
                    (-1, -4),
                ],
                &[
                    (-4, -2),
                    (-5, -2),
                    (3, 4),
                    (-1, -2),
                    (1, 5),
                    (-6, -1),
                    (5, -1),
                    (3, -6),
                    (5, -3),
                    (0, -4),
                    (-2, 3),
                    (-1, -4),
                    (0, -2),
                    (-5, -1),
                ],
            ),
        ];
        let (mut table, mut out) = (Vec::new(), Vec::new());
        for (cells, want) in cases {
            py_set_order(cells, &mut table, &mut out);
            assert_eq!(out, want, "{cells:?}");
        }
    }

    fn world_of(things: &str) -> World {
        let doc = fio_json::parse(&format!(
            r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[2048,16,2048],"id":"floor"}}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"PlayerStart","primary":true,"creation_index":0,"angle":90}}}},{things}]}}"#
        ))
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    fn pickup(pos: &str, rest: &str) -> String {
        format!(
            r#"{{"type":"prop_physics","pos":{pos},"properties":{{"name":"P","render_mode":"billboard","collect_enabled":true,"collect_activation":"walk_over",{rest}}}}}"#
        )
    }

    fn step(s: &mut PlaySession, w: &mut World, use_key: bool) {
        s.step(
            w,
            &TickInput {
                use_key,
                ..Default::default()
            },
        );
    }

    /// tests/engine/test_item_runtime.py::test_a_health_pickup_heals: a health
    /// pickup under the player is collected on the first tick, caps at the
    /// maximum, and leaves the visible Props.
    #[test]
    fn walk_over_health_is_collected_and_capped() {
        let mut w = world_of(&pickup(
            "[0,48,8]",
            r#""collect_type":"health","collect_value":25"#,
        ));
        let mut s = PlaySession::start(&mut w).unwrap();
        s.players.vitals.health = 90.0;
        step(&mut s, &mut w, false);
        assert_eq!(s.player_health(), 100.0);
        let h = w.things.handle(1);
        assert_eq!(s.pickups.collected(), [h]);
        assert_eq!(
            w.things.props[1].get("collect_collected"),
            Some(&Value::Bool(true))
        );
        // Collected once.
        s.players.vitals.health = 50.0;
        step(&mut s, &mut w, false);
        assert_eq!(s.player_health(), 50.0);
        s.stop(&mut w);
        assert_ne!(
            w.things.props[1].get("collect_collected"),
            Some(&Value::Bool(true))
        );
    }

    /// A respawning pickup carried or knocked away comes back where it was
    /// placed, with a body or without; one on a mover stays with it.
    #[test]
    fn it_comes_back_where_it_was_placed() {
        for rest in [
            "",
            r#","physics_enabled":true,"mass":5"#,
            r#","parent_mover":"lift""#,
        ] {
            let kit = format!(
                r#""collect_type":"ammo","collect_respawns":true,"collect_respawn_time":0.5{rest}"#
            );
            let mut w = world_of(&pickup("[300,16,300]", &kit));
            let mut s = PlaySession::start(&mut w).unwrap();
            for _ in 0..60 {
                step(&mut s, &mut w, false);
            }
            let (h, home) = (w.things.handle(1), w.things.pos[1]);
            let away = DVec3::new(0.0, 40.0, 0.0);
            s.write_log.set_thing_pos(&mut w, h, away, false);
            s.pickups.file_moved(h, away);
            s.props.sync_entity_position(&w, h, true);
            step(&mut s, &mut w, false);
            assert_eq!(s.pickups.collected(), [h], "{rest}");
            for _ in 0..150 {
                step(&mut s, &mut w, false);
            }
            let far = w.things.pos[1] - home;
            let far = (far.x * far.x + far.z * far.z).sqrt();
            if rest.contains("lift") {
                assert!(far > 100.0);
            } else {
                assert!(s.pickups.collected().is_empty());
                assert!(far < 1.0, "{rest}: {:?}", w.things.pos[1]);
            }
        }
    }

    /// tests/engine/test_prop_collection.py (after it): out of reach, disabled, or already
    /// collected Props are left alone; a Prop authored collected is
    /// un-collected at Play start (`reset_collection`).
    #[test]
    fn reach_disabled_and_reset_collection() {
        let far = pickup("[0,48,40]", r#""collect_type":"ammo","collect_value":5"#);
        let off = pickup(
            "[0,48,4]",
            r#""collect_type":"ammo","collect_value":7,"disabled":true"#,
        );
        let was = pickup(
            "[0,48,-4]",
            r#""collect_type":"ammo","collect_value":3,"collect_collected":true"#,
        );
        let mut w = world_of(&format!("{far},{off},{was}"));
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, false);
        assert_eq!(s.players.arms.ammo, 3, "only the un-collected one in reach");
        assert_eq!(s.pickups.collected(), [w.things.handle(3)]);
        s.stop(&mut w);
    }

    /// tests/engine/test_prop_collection.py::test_collect_prop_equips_explicit_weapon,
    /// test_first_gun2_collection_gives_eight_ammo: a key goes to the
    /// player's keys and the HUD; a weapon item is taken in hand with its
    /// ammunition and "Collected <name>" shows for that tick only.
    #[test]
    fn keys_and_weapon_items() {
        let key = pickup(
            "[0,48,4]",
            r#""collect_type":"key","collect_key_name":"red_key""#,
        );
        let mut w = world_of(&key);
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, false);
        assert!(s.players.keys.contains("red_key"));
        assert_eq!(s.players.hud.hud_key_name.as_deref(), Some("red_key"));
        s.stop(&mut w);

        let gun = pickup("[0,48,4]", r#""collect_type":"item","collect_item":"gun2""#);
        let mut w = world_of(&gun);
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, false);
        assert_eq!(s.players.hud.hud_message, "Collected Shotgun");
        assert_eq!(s.players.arms.active_id(), Some("gun2"));
        assert_eq!(s.players.arms.ammo, 8);
        assert!(s.players.arms.switching());
        step(&mut s, &mut w, false);
        assert_eq!(s.players.hud.hud_message, "");
        s.stop(&mut w);
    }

    /// tests/engine/test_item_runtime.py::test_an_unknown_item_id_is_never_collected:
    /// an item that does not resolve
    /// gives nothing, stays where it is, and is reported once.
    #[test]
    fn unknown_items_are_not_collected() {
        let bad = pickup("[0,48,4]", r#""collect_type":"item","collect_item":"gun9""#);
        let mut w = world_of(&bad);
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, false);
        step(&mut s, &mut w, false);
        assert!(s.pickups.collected().is_empty());
        assert_eq!(
            s.pickups.reports,
            ["[Props] P gives item 'gun9', but there is no such item"]
        );
        s.stop(&mut w);
    }

    /// tests/engine/test_item_runtime.py::test_a_use_activated_pickup_is_collected_by_using_it
    /// (and `..._is_not_collected_by_walking_over_it`): a use-activated
    /// pickup needs the use key and to be looked at.
    #[test]
    fn use_activated_pickups_need_the_key_and_the_view() {
        // The start faces authored angle 90: game angle pi, forward -z.
        let ahead = r#"{"type":"prop_physics","pos":[0,88,-60],"properties":{"name":"A","render_mode":"billboard","collect_enabled":true,"collect_activation":"use","collect_type":"ammo","collect_value":4}}"#;
        let behind = r#"{"type":"prop_physics","pos":[0,88,60],"properties":{"name":"B","render_mode":"billboard","collect_enabled":true,"collect_activation":"use","collect_type":"ammo","collect_value":9}}"#;
        let mut w = world_of(&format!("{ahead},{behind}"));
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..30 {
            step(&mut s, &mut w, false); // settle on the floor
        }
        assert_eq!(s.players.arms.ammo, 0);
        step(&mut s, &mut w, true);
        assert_eq!(s.players.arms.ammo, 4);
        assert_eq!(s.players.hud.hud_message, "[RMB] Collect Ammo");
        step(&mut s, &mut w, true);
        assert_eq!(s.players.arms.ammo, 4, "the one behind is not in view");
        s.stop(&mut w);
    }

    /// tests/test_prop_runtime.py::test_respawn_fades_in_over_two_seconds,
    /// tests/engine/test_item_runtime.py::test_a_respawning_pickup_comes_back_as_its_definition_says: a respawning pickup
    /// comes back after its time, fully transparent, and fades in over two
    /// seconds; then it can be collected again.
    #[test]
    fn respawn_and_fade() {
        let p = pickup(
            "[0,48,4]",
            r#""collect_type":"ammo","collect_value":2,"collect_respawns":true,"collect_respawn_time":0.5"#,
        );
        let mut w = world_of(&p);
        let mut s = PlaySession::start(&mut w).unwrap();
        // Hold the player in place: no input, standing on the floor.
        step(&mut s, &mut w, false);
        assert_eq!(s.players.arms.ammo, 2);
        let h = w.things.handle(1);
        // 0.5 s is 30 ticks, but thirty sixtieths subtracted one by one
        // leave a little: the timer runs out on the 31st tick after.
        for _ in 0..30 {
            step(&mut s, &mut w, false);
            assert_eq!(s.pickups.collected(), [h]);
        }
        step(&mut s, &mut w, false);
        // Back -- and at once collected again (the player stands on it),
        // while its fade runs on.
        assert_eq!(s.players.arms.ammo, 4);
        let state = s.pickups.render_states()[0];
        assert_eq!(state.handle, h);
        assert_eq!(state.alpha, (1.0 - (2.0 - 1.0 / 60.0) / 2.0) as f32);
        for _ in 0..118 {
            step(&mut s, &mut w, false);
        }
        assert!(!s.pickups.render_states().is_empty());
        // (the second respawn restarts the fade well before this)
        s.stop(&mut w);
    }

    /// tests/test_prop_runtime.py::test_non_physics_prop_still_falls_to_ground_on_drop,
    /// tests/editor/test_models_are_props.py::test_resetting_collection_restores_the_authored_carry_setting:
    /// as the map loads, through the entity classes.
    #[test]
    fn a_prop_authored_collected_is_carried_after_play_starts() {
        let doc = r#"{"version":5,"brushes":[{"pos":[0,-8,0],"size":[2048,16,2048],"id":"floor"}],"things":[
            {"type":"playerstart","pos":[0,48,0],"properties":{"name":"PlayerStart","primary":true,"angle":90}},
            {"type":"prop_physics","pos":[0,88,-60],"properties":{"name":"C","render_mode":"billboard","sprite_size":[32,32],"physics_enabled":true,"carry_enabled":true,"collect_collected":true}}]}"#;
        let registry = fio_entities::Registry::core(fio_entities::EntityEnv::default());
        let mut cx = fio_entities::EntityContext::deterministic();
        let doc = fio_json::parse(doc).unwrap();
        let mut ids = fio_format::ids::SeqUuids { next: 0 };
        let mut w = fio_world::load::load_map(&doc, &registry, &mut cx, &mut ids, String::new)
            .unwrap()
            .0;
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..30 {
            step(&mut s, &mut w, false);
        }
        step(&mut s, &mut w, true);
        assert_eq!(s.players.hands.held_thing(), Some(w.things.handle(1)));
    }

    /// test_holding_shows_only_e_drop_and_only_for_the_first_hold: a carry-enabled billboard
    /// is picked up with use, follows the hands, shows the drop hint once,
    /// and falls to the floor when put down.
    #[test]
    fn carry_follow_and_drop() {
        let crate_ = r#"{"type":"prop_physics","pos":[0,88,-60],"properties":{"name":"C","render_mode":"billboard","sprite_size":[32,32],"carry_enabled":true}}"#;
        let mut w = world_of(crate_);
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..30 {
            step(&mut s, &mut w, false);
        }
        let h = w.things.handle(1);
        // In view it says how to take it; looked away from, nothing.
        assert_eq!(s.players.hud.hud_message, "[RMB] Pick up");
        s.players.body.angle += 2.0;
        step(&mut s, &mut w, false);
        assert_eq!(s.players.hud.hud_message, "");
        s.players.body.angle -= 2.0;
        step(&mut s, &mut w, false);
        assert_eq!(s.players.hud.hud_message, "[RMB] Pick up");
        step(&mut s, &mut w, true);
        assert_eq!(s.players.hands.held_thing(), Some(h));
        assert_eq!(
            s.pickups.render_states()[0].fixed_yaw,
            s.players.body.angle as f32
        );
        step(&mut s, &mut w, false);
        assert_eq!(s.players.hud.hud_message, "[RMB] Drop");
        let eye = s.eye_now();
        let at = w.things.pos[1].to_array();
        // carry_distance 55 along the view, carry_offset (0, -6, 0).
        assert!((at[2] - (eye.pos[2] - 55.0)).abs() < 1e-9);
        assert!((at[1] - (eye.pos[1] - 6.0)).abs() < 1e-9);
        step(&mut s, &mut w, true);
        assert_eq!(s.players.hands.held, None);
        assert!(s.pickups.render_states().is_empty());
        for _ in 0..120 {
            step(&mut s, &mut w, false);
        }
        // Resting on the floor (top at y = 0), half its sprite above it.
        assert_eq!(w.things.pos[1].y, 16.0);
        s.stop(&mut w);
    }

    /// The throw falls with the mass over every mass that can be held:
    /// light bodies at the cap, 8 kg at THROW_SPEED, heavier ever slower; no
    /// mass (or not a number) as the standard 20 kg body.
    #[test]
    fn a_heavier_body_is_thrown_slower() {
        let at = |m: f64| throw_speed(Some(&Value::Float(m)));
        assert_eq!(at(1.0), THROW_SPEED_MAX);
        assert_eq!(at(THROW_MASS), THROW_SPEED);
        let masses = [4.0, 8.0, 12.0, 20.0, 50.0, 100.0, HEAVY_MASS - 1.0];
        for w in masses.windows(2) {
            assert!(at(w[0]) > at(w[1]), "{} kg vs {} kg", w[0], w[1]);
        }
        assert!((at(20.0) - 284.6049894151541).abs() < 1e-9);
        assert_eq!(throw_speed(None), at(STANDARD_MASS));
        assert_eq!(
            throw_speed(Some(&Value::Str("x".into()))),
            at(STANDARD_MASS)
        );
        assert_eq!(at(0.0), THROW_SPEED_MAX, "no mass is MIN_MASS, capped");
    }

    /// The console's `pick` freeze through the session: a held body is put
    /// down first, a frozen one stays where it is and cannot be taken, and
    /// one let go falls and can be again.
    #[test]
    fn a_frozen_body_stays_and_cannot_be_carried() {
        let drum = r#"{"type":"prop_physics","pos":[0,70,-80],"properties":{"type":"prop_physics","name":"D","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"carry_enabled":true,"mass":20.0,"gravity":true}}"#;
        let mut w = world_of(drum);
        let mut s = PlaySession::start(&mut w).unwrap();
        let (start, h) = (w.things.handle(0), w.things.handle(1));
        assert!(!s.freeze_prop(&mut w, start), "no body");
        assert!(!s.unfreeze_prop(&mut w, h), "not frozen");
        for _ in 0..30 {
            step(&mut s, &mut w, false);
        }
        step(&mut s, &mut w, true);
        for _ in 0..30 {
            step(&mut s, &mut w, false);
        }
        assert_eq!(s.players.hands.held_thing(), Some(h));
        assert!(s.freeze_prop(&mut w, h));
        assert_eq!(s.players.hands.held, None);
        let at = w.things.pos[1];
        for _ in 0..60 {
            step(&mut s, &mut w, false);
        }
        assert_eq!(w.things.pos[1], at, "it hangs where it was let go");
        step(&mut s, &mut w, true);
        assert_eq!(s.players.hands.held, None, "never carried");
        step(&mut s, &mut w, false);
        assert!(s.unfreeze_prop(&mut w, h));
        for _ in 0..60 {
            step(&mut s, &mut w, false);
        }
        assert!(w.things.pos[1].y < at.y - 10.0, "it falls");
        s.stop(&mut w);
    }

    /// tests/test_prop_runtime.py's held-body cases: a physics model is
    /// held as a body (`Soma.hold`, from the tick after it is taken), the
    /// fire button throws it along the view at its mass's `throw_speed`
    /// (285 for this 20 kg drum), and use puts it down no faster than
    /// DROP_SPEED.
    #[test]
    fn a_physics_body_is_held_thrown_and_put_down() {
        let drum = r#"{"type":"prop_physics","pos":[0,70,-80],"properties":{"type":"prop_physics","name":"D","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"carry_enabled":true,"mass":20.0,"gravity":true}}"#;
        for throw in [true, false] {
            let mut w = world_of(drum);
            let mut s = PlaySession::start(&mut w).unwrap();
            let h = w.things.handle(1);
            let row = s.props.row_of(h).expect("the drum is a body");
            for _ in 0..30 {
                step(&mut s, &mut w, false);
            }
            step(&mut s, &mut w, true);
            assert_eq!(s.players.hands.held_thing(), Some(h));
            assert!(!s.props.soma.is_held(row), "taken in the next carry");
            assert!(
                !s.props.soma.kinematic[row],
                "held as a body, not kinematic"
            );
            step(&mut s, &mut w, false);
            assert!(s.props.soma.is_held(row));
            assert!(s.props.soma.rows.awake[row]);
            assert_eq!(s.players.hud.hud_message, "[RMB] Drop");
            let gap = s.props.soma.hold_gap(row).unwrap();
            assert!(gap < HOLD_BREAK, "{gap}");
            if throw {
                s.step(
                    &mut w,
                    &TickInput {
                        shoot: true,
                        ..Default::default()
                    },
                );
                assert_eq!(s.players.hands.held, None);
                assert!(!s.props.soma.is_held(row));
                let v = s.props.soma.rows.velocity[row];
                let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                let want = throw_speed(Some(&Value::Float(20.0)));
                assert!((speed - want).abs() < 1e-6, "{v:?}");
                assert!(v[2] < -0.9 * want, "thrown along the view: {v:?}");
            } else {
                step(&mut s, &mut w, true);
                assert_eq!(s.players.hands.held, None);
                assert!(!s.props.soma.is_held(row));
                let v = s.props.soma.rows.velocity[row];
                assert!(
                    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
                        <= fio_physics::soma::Soma::DROP_SPEED + 1e-9
                );
            }
            s.stop(&mut w);
        }
    }

    /// `QtGameView.mousePressEvent`'s Play branch as `PlaySession::click`
    /// judges it, unarmed: a click with nothing to do is not queued (no
    /// weapon, no screen, nothing held); holding a body it is, and the tick
    /// throws the body (the deviation: Python's view queues nothing here,
    /// so its throw is never reached by a click); dead, nothing.
    #[test]
    fn an_unarmed_click_goes_in_only_to_throw_a_held_body() {
        let drum = r#"{"type":"prop_physics","pos":[0,70,-80],"properties":{"type":"prop_physics","name":"D","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"carry_enabled":true,"mass":20.0,"gravity":true}}"#;
        let mut w = world_of(drum);
        let mut s = PlaySession::start(&mut w).unwrap();
        let h = w.things.handle(1);
        let row = s.props.row_of(h).unwrap();
        for _ in 0..30 {
            step(&mut s, &mut w, false);
        }
        assert!(s.players.arms.active_id().is_none());
        assert!(!s.click(), "nothing in hand, no screen: not queued");
        step(&mut s, &mut w, false);
        assert_eq!(s.players.arms.shots, 0);
        step(&mut s, &mut w, true);
        assert_eq!(s.players.hands.held_thing(), Some(h));
        step(&mut s, &mut w, false);
        assert!(s.props.soma.is_held(row));
        assert!(s.click(), "holding a body: the click throws it");
        step(&mut s, &mut w, false);
        assert_eq!(s.players.hands.held, None);
        let v = s.props.soma.rows.velocity[row];
        let want = throw_speed(Some(&Value::Float(20.0)));
        assert!(v[2] < -0.9 * want, "thrown along the view: {v:?}");
        assert!(!s.click(), "thrown: nothing held any more");
        s.players.vitals.dead = true;
        assert!(!s.click(), "a dead player's click does nothing");
        s.stop(&mut w);
    }

    /// A weapon picked up is taken in hand at once, whatever one is doing with
    /// the last; the number keys change it as ever. It is seen to go into
    /// whoever took it, for a moment, and ammunition and health with it.
    #[test]
    fn a_weapon_picked_up_comes_to_hand() {
        let at = |name: &str, z: i32, more: &str| {
            format!(
                r#"{{"type":"prop_physics","pos":[0,40,{z}],"properties":{{"name":"{name}","render_mode":"billboard","collect_enabled":true,"collect_activation":"walk_over",{more}}}}}"#
            )
        };
        let gun = |name: &str, z: i32| {
            let more = format!(r#""collect_type":"item","collect_item":"{name}""#);
            at(name, z, &more)
        };
        let things = [
            gun("gun3", 0),
            gun("gun2", 900),
            at("Shells", 900, r#""collect_type":"ammo","collect_value":8"#),
            at("Key", 900, r#""collect_type":"key""#),
        ];
        let mut w = world_of(&things.join(","));
        let mut s = PlaySession::start(&mut w).unwrap();
        s.players.arms.give_weapon(0, false);
        step(&mut s, &mut w, false);
        assert_eq!(s.players.arms.active_id(), Some("gun3"));
        assert_eq!(s.pickups.taken_in.len(), 1);
        for _ in 0..40 {
            step(&mut s, &mut w, false);
        }
        // The key for the pistol, and while that comes up, another weapon.
        s.players.arms.select_slot(1);
        for _ in 0..4 {
            step(&mut s, &mut w, false);
        }
        assert_eq!(s.players.arms.active_id(), Some("gun1"));
        assert!(s.players.arms.switching());
        s.players.body.pos.z = 900.0;
        for _ in 0..3 {
            step(&mut s, &mut w, false);
        }
        assert_eq!(s.players.arms.active_id(), Some("gun2"));
        // (Not the key.)
        assert_eq!(s.pickups.taken_in.len(), 2);
        for _ in 0..60 {
            step(&mut s, &mut w, false);
        }
        assert_eq!(s.players.arms.shown_weapon().0, Some(1));
        assert!(s.pickups.taken_in.is_empty());
        for (key, id) in [(1, "gun1"), (3, "gun3"), (2, "gun2")] {
            s.players.arms.select_slot(key);
            assert_eq!(s.players.arms.active_id(), Some(id));
        }
        s.stop(&mut w);
    }

    /// Rockets are counted apart from every other ammunition: a box of them
    /// is no use to the shotgun, nor its shells to the launcher, whose first
    /// finding brings ten. A save and a level change keep both; a save from
    /// before gives the launcher what it could shoot then.
    #[test]
    fn rockets_are_counted_apart() {
        let at = |name: &str, z: i32, more: &str| {
            format!(
                r#"{{"type":"prop_physics","pos":[0,40,{z}],"properties":{{"name":"{name}","render_mode":"billboard","collect_enabled":true,"collect_activation":"walk_over",{more}}}}}"#
            )
        };
        let boxes = [
            at("Shells", 0, r#""collect_type":"ammo","collect_value":8"#),
            at(
                "Rockets",
                10,
                r#""collect_type":"rockets","collect_value":3"#,
            ),
        ];
        let mut w = world_of(&boxes.join(","));
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..3 {
            step(&mut s, &mut w, false);
        }
        let has = |s: &PlaySession| (s.players.arms.ammo, s.players.arms.rockets);
        assert_eq!(has(&s), (8, 3));
        s.give_player(&mut w, 0, "gun3", 1).unwrap();
        assert_eq!(has(&s), (8, 10), "loaded");
        assert_eq!(s.players.arms.shots_left(), 10);
        s.give_player(&mut w, 0, "gun2", 1).unwrap();
        assert_eq!((has(&s), s.players.arms.shots_left()), ((8, 10), 8));
        s.give_player(&mut w, 0, "rockets", 3).unwrap();
        s.take_from_player(0, "ammo", Some(2)).unwrap();
        assert_eq!(has(&s), (6, 13));
        assert!(s.take_from_player(0, "rockets", Some(14)).is_err());

        let carried = s.players.arms.loadout();
        let save = s.capture_save(&w, "m.json", "2026-01-01T00:00:00");
        let (mut now, mut before) = (Arms::default(), Arms::default());
        now.restore_loadout(carried);
        assert_eq!((now.ammo, now.rockets), (6, 13));
        let mut runtime = save
            .get("runtime")
            .and_then(Value::as_object)
            .unwrap()
            .clone();
        now.restore(&runtime, None);
        assert_eq!((now.ammo, now.rockets), (6, 13));
        runtime.remove("player_rockets");
        before.restore(&runtime, None);
        assert_eq!((before.ammo, before.rockets), (6, 6));
        s.take_from_player(0, "all", None).unwrap();
        assert_eq!(has(&s), (0, 0));
        s.stop(&mut w);
    }

    /// Armed (`starting_weapon` gun2: cooldown 0.4 s): a click goes in only
    /// while the weapon is `shot_ready` (so none waits behind the
    /// cooldown), and holding a body it goes in although the held body has
    /// lowered the weapon, and throws the body with no shot fired.
    #[test]
    fn an_armed_click_goes_in_when_shot_ready_or_to_throw() {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[{"pos":[0,-8,0],"size":[2048,16,2048],"id":"floor"}],"things":[{"type":"playerstart","pos":[0,48,0],"properties":{"name":"PlayerStart","primary":true,"creation_index":0,"angle":90,"starting_weapon":"gun2"}},{"type":"prop_physics","pos":[0,70,-80],"properties":{"type":"prop_physics","name":"D","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"carry_enabled":true,"mass":20.0,"gravity":true}}]}"#,
        )
        .unwrap();
        let mut w = World::from_level(&doc).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        let h = w.things.handle(1);
        for _ in 0..30 {
            step(&mut s, &mut w, false);
        }
        assert_eq!(s.players.arms.active_id(), Some("gun2"));
        assert!(s.click(), "shot_ready: queued");
        step(&mut s, &mut w, false);
        assert_eq!(s.players.arms.shots, 1);
        let ammo = s.players.arms.ammo;
        // The cooldown: no click goes in until it has run out.
        let mut waited = 0;
        while !s.click() {
            step(&mut s, &mut w, false);
            waited += 1;
        }
        assert!((23..=25).contains(&waited), "{waited}");
        step(&mut s, &mut w, false);
        assert_eq!((s.players.arms.shots, s.players.arms.ammo), (2, ammo - 1));
        // Hold the drum: the weapon goes down, so it is not shot_ready, but
        // the click goes in and throws the drum.
        step(&mut s, &mut w, true);
        assert_eq!(s.players.hands.held_thing(), Some(h));
        step(&mut s, &mut w, false);
        assert!(
            !s.players.arms.shot_ready(s.clock),
            "lowered for the held body"
        );
        assert!(s.click());
        step(&mut s, &mut w, false);
        assert_eq!(s.players.hands.held, None);
        assert_eq!(s.players.arms.shots, 2, "the click threw the body: no shot");
        // Raising again after the throw: no click goes in until it is up.
        assert!(!s.click());
        s.stop(&mut w);
    }

    // -- carryable physics brushes (Rust-only) --------------------------------

    /// A level of the floor, `brushes` after it and `things` after the
    /// start.
    fn brush_world(brushes: &str, things: &str) -> World {
        let things = if things.is_empty() {
            String::new()
        } else {
            format!(",{things}")
        };
        let doc = fio_json::parse(&format!(
            r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[2048,16,2048],"id":"floor"}},{brushes}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"PlayerStart","primary":true,"creation_index":0,"angle":90}}}}{things}]}}"#
        ))
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    /// The physics brush `brush` (its `pos`, `size` and the rest), a
    /// standard carryable one with its settings as `make` writes them.
    fn physics_brush(pos: &str, size: &str, rest: &str) -> String {
        format!(r#"{{"id":"box","pos":{pos},"size":{size},"is_physics":true{rest}}}"#)
    }

    /// The view turned down (or up) at body `row`'s origin.
    fn aim_at(s: &mut PlaySession, row: usize) {
        let eye = s.eye_now().pos;
        let at = s.props.soma.origin[row];
        let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
        s.players.body.pitch = det::atan2(d[1], (d[0] * d[0] + d[2] * d[2]).sqrt());
    }

    /// Held in the hands looking straight ahead for a while, then thrown by
    /// a click: how far it went across the floor when it first came down
    /// on it.
    fn throw_and_land(s: &mut PlaySession, w: &mut World, row: usize) -> f64 {
        s.players.body.pitch = 0.0;
        for _ in 0..40 {
            step(s, w, false);
        }
        assert!(s.props.soma.is_held(row));
        let from = s.props.soma.rows.position[row];
        assert!(s.click(), "holding a body: the click throws it");
        step(s, w, false);
        assert_eq!(s.players.hands.held, None);
        for _ in 0..600 {
            step(s, w, false);
            if s.props.soma.grounded(row) {
                let at = s.props.soma.rows.position[row];
                let (dx, dz) = (at[0] - from[0], at[2] - from[2]);
                return (dx * dx + dz * dz).sqrt();
            }
        }
        panic!("never came down");
    }

    /// Owner, 2026-12-21: "physics brushes need a 'carryable' flag the same
    /// as physics props have" and "the player should not be able to throw a
    /// 20kg barrel as far as a 2kg physics brush". A carryable 2 kg physics
    /// brush is taken with use as a prop_physics is (held as a body by
    /// Soma, the drop hint shown, the weapon lowered), thrown by a click at
    /// `throw_speed(2 kg)`, and lands farther than the 20 kg drum thrown the
    /// same way.
    #[test]
    fn a_carryable_physics_brush_is_carried_and_thrown_as_a_prop_physics() {
        // 32 units a side at density 0.8: 2 kg.
        let brush = physics_brush(
            "[0,16,-48]",
            "[32,32,32]",
            r#","physics_density":0.8,"carry_enabled":true"#,
        );
        let mut w = brush_world(&brush, "");
        let mut s = PlaySession::start(&mut w).unwrap();
        let h = w.brushes.handle(1);
        let row = s.props.row_of_brush(h).expect("the brush is a body");
        assert_eq!(s.props.soma.mass[row], 2.0);
        // A brush body's row holds no thing: no thing's lookup finds it.
        assert_eq!(s.props.row_of(crate::props::NO_THING), None);
        for _ in 0..30 {
            step(&mut s, &mut w, false);
        }
        aim_at(&mut s, row);
        step(&mut s, &mut w, true);
        assert_eq!(s.players.hands.held, Some(ObjectRef::Brush(h)));
        assert_eq!(s.players.hands.held_thing(), None);
        assert!(!s.props.soma.is_held(row), "taken in the next carry");
        step(&mut s, &mut w, false);
        assert!(s.props.soma.is_held(row));
        assert_eq!(s.players.hud.hud_message, "[RMB] Drop");
        assert!(s.props.soma.hold_gap(row).unwrap() < HOLD_BREAK);
        // Thrown at its mass's speed (the lightest: the cap).
        s.players.body.pitch = 0.0;
        for _ in 0..40 {
            step(&mut s, &mut w, false);
        }
        assert!(s.click());
        step(&mut s, &mut w, false);
        assert_eq!(s.players.hands.held, None);
        assert!(!s.props.soma.is_held(row));
        let v = s.props.soma.rows.velocity[row];
        let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let want = throw_speed(Some(&Value::Float(2.0)));
        assert_eq!(want, THROW_SPEED_MAX);
        assert!((speed - want).abs() < 1e-6, "{v:?}");
        assert!(v[2] < -0.9 * want, "thrown along the view: {v:?}");
        s.stop(&mut w);

        // The same throw, brush against drum: the 2 kg brush goes farther.
        let mut w = brush_world(&brush, "");
        let mut s = PlaySession::start(&mut w).unwrap();
        let row = s.props.row_of_brush(w.brushes.handle(1)).unwrap();
        for _ in 0..30 {
            step(&mut s, &mut w, false);
        }
        aim_at(&mut s, row);
        step(&mut s, &mut w, true);
        let brush_went = throw_and_land(&mut s, &mut w, row);
        s.stop(&mut w);
        // A solid drum (`no_collision` off, as the editor places one), so it
        // comes down on the floor too.
        let drum = r#"{"type":"prop_physics","pos":[0,70,-56],"properties":{"type":"prop_physics","name":"D","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"carry_enabled":true,"mass":20.0,"gravity":true,"no_collision":false}}"#;
        let mut w = world_of(drum);
        let mut s = PlaySession::start(&mut w).unwrap();
        let row = s.props.row_of(w.things.handle(1)).unwrap();
        for _ in 0..60 {
            step(&mut s, &mut w, false);
        }
        assert!(s.props.soma.grounded(row), "the drum stands on the floor");
        aim_at(&mut s, row);
        step(&mut s, &mut w, true);
        assert_eq!(s.players.hands.held_thing(), Some(w.things.handle(1)));
        let drum_went = throw_and_land(&mut s, &mut w, row);
        s.stop(&mut w);
        assert!(
            brush_went > 1.5 * drum_went,
            "brush {brush_went}, drum {drum_went}"
        );
    }

    /// A physics brush that is not Carryable (unticked, or a map saved
    /// before brushes had the setting), or that weighs `HEAVY_MASS` or
    /// more, is not taken, as a prop_physics would not be; just under it,
    /// it is.
    #[test]
    fn a_brush_not_carryable_or_too_heavy_is_not_picked_up() {
        for (rest, taken) in [
            (r#","carry_enabled":false"#, false),
            ("", false),
            // 64 units a side: 20 kg a unit of density.
            (r#","carry_enabled":true,"physics_density":10.0"#, false),
            (r#","carry_enabled":true,"physics_density":12.5"#, false),
            (r#","carry_enabled":true,"physics_density":9.95"#, true),
        ] {
            let brush = physics_brush("[0,32,-64]", "[64,64,64]", rest);
            let mut w = brush_world(&brush, "");
            let mut s = PlaySession::start(&mut w).unwrap();
            let h = w.brushes.handle(1);
            let row = s.props.row_of_brush(h).unwrap();
            for _ in 0..30 {
                step(&mut s, &mut w, false);
            }
            aim_at(&mut s, row);
            step(&mut s, &mut w, true);
            let want = taken.then_some(ObjectRef::Brush(h));
            assert_eq!(
                s.players.hands.held, want,
                "{rest} ({} kg)",
                s.props.soma.mass[row]
            );
            s.stop(&mut w);
        }
    }

    /// Use puts a held brush down as it does a held prop_physics: let go no
    /// faster than `DROP_SPEED`, then its `drop_velocity` added upward.
    #[test]
    fn a_held_brush_is_put_down_with_use() {
        for drop in [0.0, 150.0] {
            let rest =
                format!(r#","carry_enabled":true,"physics_density":0.8,"drop_velocity":{drop}"#);
            let brush = physics_brush("[0,16,-48]", "[32,32,32]", &rest);
            let mut w = brush_world(&brush, "");
            let mut s = PlaySession::start(&mut w).unwrap();
            let h = w.brushes.handle(1);
            let row = s.props.row_of_brush(h).unwrap();
            for _ in 0..30 {
                step(&mut s, &mut w, false);
            }
            aim_at(&mut s, row);
            step(&mut s, &mut w, true);
            s.players.body.pitch = 0.0;
            for _ in 0..40 {
                step(&mut s, &mut w, false);
            }
            assert!(s.props.soma.is_held(row));
            let at = s.props.soma.rows.position[row];
            step(&mut s, &mut w, true);
            assert_eq!(s.players.hands.held, None);
            assert!(!s.props.soma.is_held(row));
            assert_ne!(s.players.hud.hud_message, "[RMB] Drop");
            let v = s.props.soma.rows.velocity[row];
            let up = v[1] - drop;
            let speed = (v[0] * v[0] + up * up + v[2] * v[2]).sqrt();
            assert!(speed <= fio_physics::soma::Soma::DROP_SPEED + 1e-9, "{v:?}");
            if drop > 0.0 {
                assert!(v[1] > 0.5 * drop, "{v:?}");
            }
            // It falls to the floor where it was let go.
            for _ in 0..240 {
                step(&mut s, &mut w, false);
            }
            let now = s.props.soma.rows.position[row];
            assert!((now[1] - 16.0).abs() < 1.0, "{now:?}");
            assert!((now[2] - at[2]).abs() < 48.0, "{now:?} from {at:?}");
            // And can be taken again.
            aim_at(&mut s, row);
            step(&mut s, &mut w, true);
            assert_eq!(s.players.hands.held, Some(ObjectRef::Brush(h)));
            s.stop(&mut w);
        }
    }

    /// The brush world with the portal pair A (ahead of the player, `width`
    /// wide) -> B (off to the side, facing +x).
    fn portal_world(width: f64) -> World {
        let portal = |name: &str, to: &str, pos: &str, yaw: f64| {
            format!(
                r#"{{"type":"portal","pos":{pos},"properties":{{"type":"portal","name":"{name}","portal_target":"{to}","width":{width},"height":240,"rotation":[{yaw},0,0],"angle":{yaw},"active":true,"portal_direction":"both"}}}}"#
            )
        };
        brush_world(
            &physics_brush(
                "[0,32,-64]",
                "[64,64,64]",
                r#","carry_enabled":true,"physics_density":0.8"#,
            ),
            &format!(
                "{},{}",
                portal("A", "B", "[0,120,-400]", 0.0),
                portal("B", "A", "[600,120,300]", 90.0)
            ),
        )
    }

    /// The brush taken in the hands, then the player walked ahead for
    /// `ticks`; the bodies that went through a portal.
    fn walk_holding(s: &mut PlaySession, w: &mut World, ticks: usize) -> Vec<ObjectRef> {
        use crate::plugin_events::{PluginEvent, PORTAL_BODY_TRANSIT};
        s.plugin_events.listen(PORTAL_BODY_TRANSIT);
        let h = w.brushes.handle(1);
        let row = s.props.row_of_brush(h).unwrap();
        for _ in 0..30 {
            step(s, w, false);
        }
        aim_at(s, row);
        step(s, w, true);
        assert_eq!(s.players.hands.held, Some(ObjectRef::Brush(h)));
        s.players.body.pitch = 0.0;
        for _ in 0..40 {
            step(s, w, false);
        }
        let mut went = Vec::new();
        for _ in 0..ticks {
            s.step(
                w,
                &TickInput {
                    keys: crate::input::Keys::W,
                    ..Default::default()
                },
            );
            went.extend(s.plugin_events.drain().filter_map(|e| match e {
                PluginEvent::PortalBodyTransit { entity, .. } => Some(entity),
                _ => None,
            }));
        }
        went
    }

    /// A held brush goes through a portal with the player, as a held
    /// prop_physics does, and is still in the hands on the far side.
    #[test]
    fn a_held_brush_goes_through_a_portal() {
        let mut w = portal_world(200.0);
        let mut s = PlaySession::start(&mut w).unwrap();
        let h = w.brushes.handle(1);
        let went = walk_holding(&mut s, &mut w, 150);
        assert_eq!(went, [ObjectRef::Brush(h)]);
        assert!(
            s.players.body.pos.x > 600.0,
            "through: {:?}",
            s.players.body.pos
        );
        assert_eq!(s.players.hands.held, Some(ObjectRef::Brush(h)));
        let row = s.props.row_of_brush(h).unwrap();
        assert!(s.props.soma.is_held(row));
        let at = s.props.soma.rows.position[row];
        let gap = at[0] - s.players.body.pos.x as f64;
        assert!((40.0..200.0).contains(&gap), "ahead of the player: {at:?}");
        // Drawn where its body is.
        let drawn = s.props.brush_poses.get(h).unwrap().centre;
        assert!((drawn[0] - at[0]).abs() < 16.0, "{drawn:?} for {at:?}");
        s.stop(&mut w);
    }

    /// Wider than the aperture: it sticks on the frame, still in the hands,
    /// and holds the player back; without it they go through.
    #[test]
    fn a_held_brush_too_big_for_a_portal_holds_the_player_back() {
        let mut w = portal_world(50.0);
        let mut s = PlaySession::start(&mut w).unwrap();
        let h = w.brushes.handle(1);
        let went = walk_holding(&mut s, &mut w, 300);
        assert!(went.is_empty());
        assert_eq!(s.players.hands.held, Some(ObjectRef::Brush(h)));
        let stopped = s.players.body.pos;
        assert!(stopped.x.abs() < 20.0 && stopped.z > -400.0, "{stopped:?}");
        let row = s.props.row_of_brush(h).unwrap();
        let at = s.props.soma.rows.position[row];
        assert!(at[0].abs() < 40.0 && at[2] > -400.0, "{at:?}");
        // Looking away from it does not let them by.
        s.players.body.angle += std::f64::consts::FRAC_PI_2;
        for _ in 0..120 {
            s.step(
                &mut w,
                &TickInput {
                    keys: crate::input::Keys::D,
                    ..Default::default()
                },
            );
        }
        assert!(s.players.body.pos.x < 300.0 && s.players.body.pos.z > -400.0);
        s.players.body.angle -= std::f64::consts::FRAC_PI_2;
        s.players.body.pos = stopped;
        // Let go of, and out of the way: through they go.
        step(&mut s, &mut w, true);
        assert_eq!(s.players.hands.held, None);
        s.props.soma.rows.position[row][0] += 300.0;
        for _ in 0..200 {
            s.step(
                &mut w,
                &TickInput {
                    keys: crate::input::Keys::W,
                    ..Default::default()
                },
            );
        }
        assert!(
            s.players.body.pos.x > 500.0,
            "through: {:?}",
            s.players.body.pos
        );
        s.stop(&mut w);
    }

    #[test]
    fn title_and_reach() {
        assert_eq!(py_title("blue key"), "Blue Key");
        assert_eq!(py_title("HEALTH"), "Health");
        let w = world_of(&pickup("[0,0,0]", r#""collect_activation":"use""#));
        assert_eq!(interaction_reach(&w.things.props[1]), 80.0);
    }
}

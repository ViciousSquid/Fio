//! The portal runtime (`engine/logic_portals.py::LogicPortals`), with the
//! frame algebra it stands on (`engine/portal_transform.py`), the linked
//! groups' shared active state (`editor/portal_links.py`), the authoring
//! object's readers (`editor/things.py::Portal`: `is_active`, `get_basis`,
//! `get_width`, `get_height`, `tick_fade`) and mover-carried portals
//! (`engine/logic_parenting.py::_init_parented_portals`,
//! `_update_parented_portals`).
//!
//! Per tick, in `_tick_play_mode`'s order:
//!
//! * before the player's physics, [`Portals::release_player_from_closed_holes`]
//!   hands out the holes the open pairs cut in their walls
//!   (`fio_physics::portal_holes`) after letting the player out of a hole
//!   that has gone (`LogicPlayer._portal_holes`);
//! * after triggers and the plugin tick, [`Portals::begin_update`] opens or
//!   closes the `auto_open` groups and advances the fades, then
//!   [`Portals::transit_player`] takes the player through an aperture its
//!   hull's middle crossed front to back: the safe-exit search, the view
//!   carried through (`_map_player_view`: yaw/pitch, or
//!   `gravity_frame.carry_view_through` for a frame, a rolled view or a pair
//!   that turns it over), the gravity volume taken at the exit
//!   (`take_player`), the exit push, the held body and the alert.
//!
//! # Layout
//!
//! The portals are resolved once (`rebuild_links`) into packed rows: thing
//! handle, frame (position, basis, half sizes), partner row, active flag,
//! fade. A row is read again from the world only when the thing's revision
//! counter moves, and the links are rebuilt only when the world's epoch
//! does (a thing added or removed). The holes handed to the player's
//! physics are kept in one reused buffer; a tick in which nothing changed
//! allocates nothing and reads no property by name.
//!
//! * after the player's transit, [`Portals::update_bodies`] (`bodies.rs`)
//!   takes the physics bodies whose leading face crossed an open aperture
//!   through, once per Soma step; the session pushes the bodies in the
//!   player's way at an exit out of it (`PortalEvent::ExitPush`).
//!
//! # Events
//!
//! What other systems own leaves as [`PortalEvent`]s, drained by
//! `PlaySession::dispatch_portal_events` at Python's points in the tick:
//! I/O outputs (`OnEnabled`, `OnDisabled`, `OnTeleport`, `OnPlayerEnter`),
//! the plugin `portal_transit` event, the exit push of bodies and of
//! monsters (`monster_exit_pushes`, drained by the monster AI's update), the
//! held body carried through (`bodies.rs`: `_carry_held_through`,
//! `take_held_through`, `held_box`, `fits_aperture`), the two monster
//! noises and the transit sound. Projectiles pass through in
//! `combat::update_projectiles` ([`Portals::transit_projectile`]).
//!
//! The open pairs as monsters see through them (`fio_ai::portal_sight`)
//! are handed to the AI by [`Portals::update_sight`].

use fio_math::det;

use crate::players::PlayerSlot;
use fio_geometry::placement::{self, rotation_matrix};
use fio_json::Value;
use fio_math::DVec3;
use fio_physics::gravity_frame::carry_view_through;
use fio_physics::gravity_volumes::{GravityVolumes, AFFECTS_PLAYER};
use fio_physics::portal_holes::{hole_box, Basis, PortalHole};
use fio_physics::{Extras, GravityState, MeshWorld, Player, Scene};
use fio_world::fasthash::FastMap;
use fio_world::world::ObjectRef;
use fio_world::{Handle, World};

use crate::writes::WriteLog;

mod bodies;
pub use bodies::{
    portal_turn, qmul, quat_from_matrix, BodyCandidate, BodyState, BodyTransit, BodyWorld,
    BODY_EDGE_TOLERANCE, BODY_EXIT_CLEARANCE, BODY_FACE_TOLERANCE, BODY_NEAR, EXIT_PUSH_BODY_SPEED,
};

/// `_PORTAL_PLAYER_EXIT_EPSILON`.
pub const PLAYER_EXIT_EPSILON: f64 = 0.05;
/// `_PORTAL_RELEASE_CLEARANCE`.
pub const RELEASE_CLEARANCE: f64 = 0.5;
/// `_SAFE_EXIT_CLEARANCE`, `_SAFE_EXIT_STEP`, `_SAFE_EXIT_STEPS`.
pub const SAFE_EXIT_CLEARANCE: f64 = 1.0;
pub const SAFE_EXIT_STEP: f64 = 16.0;
pub const SAFE_EXIT_STEPS: usize = 8;
/// `_TRANSIT_LOUDNESS`.
pub const TRANSIT_LOUDNESS: f64 = 0.6;
/// `_EXIT_PUSH_MONSTER_SPEED`.
pub const EXIT_PUSH_MONSTER_SPEED: f64 = 200.0;
/// `_AUTO_OPEN_HYSTERESIS`, `_AUTO_OPEN_DEFAULT_DISTANCE`.
pub const AUTO_OPEN_HYSTERESIS: f64 = 16.0;
pub const AUTO_OPEN_DEFAULT_DISTANCE: f64 = 512.0;
/// `Portal.FADE_DURATION`, `DEFAULT_WIDTH`, `DEFAULT_HEIGHT`.
pub const FADE_DURATION: f64 = 1.0;
pub const DEFAULT_WIDTH: f64 = 128.0;
pub const DEFAULT_HEIGHT: f64 = 256.0;
/// `Portal.EXIT_CLEARANCE` (projectiles).
pub const EXIT_CLEARANCE: f64 = 8.0;

/// The portals whose far side is live for one who stands near them: as many
/// as are drawn at once (`portal_views::MAX_PORTALS`).
pub(crate) const MOST_FAR_SIDES: usize = 4;

type P3 = [f64; 3];

/// The pair a player went through in the latest tick: the eye is drawn
/// between where it was, on the one side, and where it is, on the other.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Passage {
    from: (P3, Basis),
    to: (P3, Basis),
}

impl Passage {
    /// A place before the pair as one behind it.
    pub(crate) fn on(&self, p: P3) -> P3 {
        map_point(self.from.0, &self.from.1, self.to.0, &self.to.1, p)
    }

    /// Whether `p`, a place as behind the pair, is still before it.
    pub(crate) fn before(&self, p: P3) -> bool {
        to_local(self.to.0, &self.to.1, p)[2] < 0.0
    }

    /// [`Passage::on`] undone.
    pub(crate) fn back(&self, p: P3) -> P3 {
        map_point(self.to.0, &self.to.1, self.from.0, &self.from.1, p)
    }

    /// A direction, undone likewise.
    pub(crate) fn direction_back(&self, d: P3) -> P3 {
        map_direction(&self.to.1, &self.from.1, d)
    }
}

// ---------------------------------------------------------------------------
// engine/portal_transform.py
// ---------------------------------------------------------------------------

/// `basis_from_rotation([yaw, pitch, roll] degrees)`: `(right, up, normal)`.
pub fn basis_from_rotation(rotation: P3) -> Basis {
    let (yaw, pitch, roll) = (
        rotation[0].to_radians(),
        rotation[1].to_radians(),
        rotation[2].to_radians(),
    );
    let (cy, sy) = (det::cos(yaw), det::sin(yaw));
    let (cp, sp) = (det::cos(pitch), det::sin(pitch));
    let (cr, sr) = (det::cos(roll), det::sin(roll));
    [
        [cy * cr + sy * sp * sr, cp * sr, -sy * cr + cy * sp * sr],
        [-cy * sr + sy * sp * cr, cp * cr, sy * sr + cy * sp * cr],
        [sy * cp, -sp, cy * cp],
    ]
}

/// `rotation_from_basis(basis)`: the inverse, in degrees.
pub fn rotation_from_basis(basis: &Basis) -> P3 {
    let [right, up, normal] = basis;
    let ny = (-1.0f64).max(normal[1].min(1.0));
    let pitch = det::asin(-ny);
    let cp = det::cos(pitch);
    let (yaw, roll) = if cp > 1e-6 {
        (
            det::atan2(normal[0], normal[2]),
            det::atan2(right[1], up[1]),
        )
    } else {
        (det::atan2(-right[2], right[0]), 0.0)
    };
    [yaw.to_degrees(), pitch.to_degrees(), roll.to_degrees()]
}

/// `rotate_frame(rotation, vector)`: turned by 3x3 rows (`None`: unturned).
pub fn rotate_frame(r: Option<&[[f64; 3]; 3]>, v: P3) -> P3 {
    match r {
        None => v,
        Some(r) => [
            r[0][0] * v[0] + r[0][1] * v[1] + r[0][2] * v[2],
            r[1][0] * v[0] + r[1][1] * v[1] + r[1][2] * v[2],
            r[2][0] * v[0] + r[2][1] * v[1] + r[2][2] * v[2],
        ],
    }
}

/// `unrotate_frame(rotation, vector)`: turned back (the transpose).
pub fn unrotate_frame(r: Option<&[[f64; 3]; 3]>, v: P3) -> P3 {
    match r {
        None => v,
        Some(r) => [
            r[0][0] * v[0] + r[1][0] * v[1] + r[2][0] * v[2],
            r[0][1] * v[0] + r[1][1] * v[1] + r[2][1] * v[2],
            r[0][2] * v[0] + r[1][2] * v[1] + r[2][2] * v[2],
        ],
    }
}

/// `to_local(pos, basis, point)`: `(right, up, out)` from the centre.
pub fn to_local(pos: P3, basis: &Basis, point: P3) -> P3 {
    let [r, u, n] = basis;
    let (dx, dy, dz) = (point[0] - pos[0], point[1] - pos[1], point[2] - pos[2]);
    [
        dx * r[0] + dy * r[1] + dz * r[2],
        dx * u[0] + dy * u[1] + dz * u[2],
        dx * n[0] + dy * n[1] + dz * n[2],
    ]
}

/// `from_local(pos, basis, local)`.
pub fn from_local(pos: P3, basis: &Basis, local: P3) -> P3 {
    let [r, u, n] = basis;
    let [a, b, c] = local;
    [
        pos[0] + a * r[0] + b * u[0] + c * n[0],
        pos[1] + a * r[1] + b * u[1] + c * n[1],
        pos[2] + a * r[2] + b * u[2] + c * n[2],
    ]
}

/// `map_point(src_pos, src_basis, dst_pos, dst_basis, point)`.
pub fn map_point(src_pos: P3, src: &Basis, dst_pos: P3, dst: &Basis, point: P3) -> P3 {
    let l = to_local(src_pos, src, point);
    let (lr, lu, ln) = (-l[0], l[1], -l[2]);
    let [r2, u2, n2] = dst;
    [
        dst_pos[0] + lr * r2[0] + lu * u2[0] + ln * n2[0],
        dst_pos[1] + lr * r2[1] + lu * u2[1] + ln * n2[1],
        dst_pos[2] + lr * r2[2] + lu * u2[2] + ln * n2[2],
    ]
}

/// `mirror_point(...)`: reflected across the source plane, then mapped.
pub fn mirror_point(src_pos: P3, src: &Basis, dst_pos: P3, dst: &Basis, point: P3) -> P3 {
    let n = src[2];
    let (dx, dy, dz) = (
        point[0] - src_pos[0],
        point[1] - src_pos[1],
        point[2] - src_pos[2],
    );
    let d2 = 2.0 * (dx * n[0] + dy * n[1] + dz * n[2]);
    map_point(
        src_pos,
        src,
        dst_pos,
        dst,
        [
            point[0] - d2 * n[0],
            point[1] - d2 * n[1],
            point[2] - d2 * n[2],
        ],
    )
}

/// `map_direction(src_basis, dst_basis, direction)`.
pub fn map_direction(src: &Basis, dst: &Basis, d: P3) -> P3 {
    let [r, u, n] = src;
    let lr = -(d[0] * r[0] + d[1] * r[1] + d[2] * r[2]);
    let lu = d[0] * u[0] + d[1] * u[1] + d[2] * u[2];
    let ln = -(d[0] * n[0] + d[1] * n[1] + d[2] * n[2]);
    let [r2, u2, n2] = dst;
    [
        lr * r2[0] + lu * u2[0] + ln * n2[0],
        lr * r2[1] + lu * u2[1] + ln * n2[1],
        lr * r2[2] + lu * u2[2] + ln * n2[2],
    ]
}

/// `corners(pos, basis, width, height)`: the four aperture corners.
pub fn corners(pos: P3, basis: &Basis, width: f64, height: f64) -> [P3; 4] {
    let (w2, h2) = (width.max(16.0) * 0.5, height.max(16.0) * 0.5);
    let [r, u, _] = basis;
    let at = |sr: f64, su: f64| {
        [
            pos[0] + sr * r[0] * w2 + su * u[0] * h2,
            pos[1] + sr * r[1] * w2 + su * u[1] * h2,
            pos[2] + sr * r[2] * w2 + su * u[2] * h2,
        ]
    };
    [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)]
}

/// `contains_point(pos, basis, width, height, point, margin)`.
pub fn contains_point(
    pos: P3,
    basis: &Basis,
    width: f64,
    height: f64,
    point: P3,
    margin: f64,
) -> bool {
    let l = to_local(pos, basis, point);
    let hw = width.max(16.0) * 0.5 + margin;
    let hh = height.max(16.0) * 0.5 + margin;
    let plane_eps = margin.abs().max(1e-6);
    l[0].abs() <= hw && l[1].abs() <= hh && l[2].abs() <= plane_eps
}

/// `_reach(axis, half)`.
fn reach(axis: &P3, half: &P3) -> f64 {
    axis[0].abs() * half[0] + axis[1].abs() * half[1] + axis[2].abs() * half[2]
}

// ---------------------------------------------------------------------------
// editor/things.py::Portal readers
// ---------------------------------------------------------------------------

/// `Portal.is_active()`: a bool as it is; anything else by its `str()`.
pub fn is_active(props: &fio_json::Map) -> bool {
    match props.get("active") {
        None => true,
        Some(Value::Bool(b)) => *b,
        Some(Value::Int(i)) => *i != 0,
        Some(Value::Str(s)) => !matches!(s.to_lowercase().as_str(), "false" | "0" | "no"),
        Some(_) => true,
    }
}

fn size_of(props: &fio_json::Map, key: &str, default: f64) -> f64 {
    match props.get(key) {
        None => default.max(16.0),
        Some(v) => match v.as_f64() {
            Some(f) => 16.0f64.max(f),
            None => default,
        },
    }
}

/// `Portal.get_basis()`'s rotation: `rotation`, else `[angle, 0, 0]`; any
/// component that is not a number makes the whole turn zero.
fn rotation_of(props: &fio_json::Map) -> P3 {
    let from = |a: &[Value]| -> Option<P3> {
        Some([
            a.first()?.as_f64()?,
            a.get(1)?.as_f64()?,
            a.get(2)?.as_f64()?,
        ])
    };
    match props.get("rotation") {
        Some(Value::Array(a)) => from(a).unwrap_or([0.0; 3]),
        Some(_) => [0.0; 3],
        None => [
            props.get("angle").and_then(Value::as_f64).unwrap_or(0.0),
            0.0,
            0.0,
        ],
    }
}

fn auto_open_distance(props: &fio_json::Map) -> f64 {
    let value = match props.get("auto_open_distance") {
        None => AUTO_OPEN_DEFAULT_DISTANCE,
        Some(v) => match v.as_f64() {
            Some(f) => f,
            None => return AUTO_OPEN_DEFAULT_DISTANCE,
        },
    };
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

// ---------------------------------------------------------------------------
// editor/portal_links.py
// ---------------------------------------------------------------------------

pub(crate) fn portal_rows(world: &World) -> Vec<usize> {
    (0..world.things.len())
        .filter(|&r| is_portal(world, r))
        .collect()
}

fn is_portal(world: &World, row: usize) -> bool {
    &*world.things.kind[row] == "portal"
}

/// `portal_group(portal, things)`: the thing rows of `row`'s portal and
/// every portal linked to it, directly or through others, in things order.
pub fn portal_group(world: &World, row: usize) -> Vec<usize> {
    let t = &world.things;
    let portals = portal_rows(world);
    let Some(me) = portals.iter().position(|&r| r == row) else {
        return vec![row];
    };
    let mut neighbours: Vec<Vec<usize>> = vec![Vec::new(); portals.len()];
    for (i, &r) in portals.iter().enumerate() {
        let target = t.props[r]
            .get("portal_target")
            .and_then(Value::as_str)
            .unwrap_or("");
        if target.is_empty() {
            continue;
        }
        for (j, &o) in portals.iter().enumerate() {
            if j != i && &*t.names[o] == target {
                neighbours[i].push(j);
                neighbours[j].push(i);
            }
        }
    }
    let mut seen = vec![false; portals.len()];
    seen[me] = true;
    let mut stack = vec![me];
    while let Some(i) = stack.pop() {
        for &o in &neighbours[i] {
            if !seen[o] {
                seen[o] = true;
                stack.push(o);
            }
        }
    }
    portals
        .iter()
        .enumerate()
        .filter(|(i, _)| seen[*i])
        .map(|(_, &r)| r)
        .collect()
}

fn apply_active(world: &mut World, row: usize, active: bool) {
    let h = world.things.handle(row);
    world.set_thing_property(h, "active", Value::Bool(active));
}

/// `set_group_active(portal, things, active)`: the linked rows this changed
/// (never `row` itself, which is always written).
pub fn set_group_active(world: &mut World, row: usize, active: bool) -> Vec<usize> {
    apply_active(world, row, active);
    let mut changed = Vec::new();
    for other in portal_group(world, row) {
        if other != row && is_active(&world.things.props[other]) != active {
            apply_active(world, other, active);
            changed.push(other);
        }
    }
    changed
}

/// `sync_group_to(portal, things)`.
pub fn sync_group_to(world: &mut World, row: usize) -> Vec<usize> {
    let active = is_active(&world.things.props[row]);
    set_group_active(world, row, active)
}

/// `normalize_portal_groups(things)`: any inactive portal makes its whole
/// group inactive (the load-time step of `EditorState`). Returns the rows
/// changed.
pub fn normalize_portal_groups(world: &mut World) -> Vec<usize> {
    let mut changed = Vec::new();
    let mut done: Vec<usize> = Vec::new();
    for row in portal_rows(world) {
        if done.contains(&row) {
            continue;
        }
        let group = portal_group(world, row);
        done.extend(&group);
        let any_on = group.iter().any(|&r| is_active(&world.things.props[r]));
        let any_off = group.iter().any(|&r| !is_active(&world.things.props[r]));
        if any_on && any_off {
            for &r in &group {
                if is_active(&world.things.props[r]) {
                    apply_active(world, r, false);
                    changed.push(r);
                }
            }
        }
    }
    changed
}

// ---------------------------------------------------------------------------
// The runtime
// ---------------------------------------------------------------------------

/// What a tick of the portal runtime asks of the systems that own it.
#[derive(Clone, Debug, PartialEq)]
pub enum PortalEvent {
    /// `io_manager.fire_output(portal, output)`.
    Output {
        portal: Handle,
        output: &'static str,
    },
    /// The player went through `from` and came out of `to` (the plugin
    /// event `portal_transit`).
    Transit { from: Handle, to: Handle },
    /// `_carry_held_through(portal_a, portal_b, delta, before, after)`:
    /// the player went through `from` from `before` to `after`; what they
    /// carry goes with them ([`Portals::carry_held_through`]).
    CarryHeld {
        from: Handle,
        to: Handle,
        before: P3,
        after: P3,
    },
    /// `_alert_monsters`: a noise at `at`, `loudness` of a monster's range.
    Noise { at: P3, loudness: f64 },
    /// `_push_from_exit`: monsters in the hull's way at the exit are pushed
    /// by `push` (the monster code finds them in `lo..hi`).
    /// `normal` is the exit portal's (the bodies there are pushed along
    /// it by the session, at once).
    ExitPush {
        portal: Handle,
        lo: P3,
        hi: P3,
        push: P3,
        normal: P3,
    },
    /// `_play_transit_sound` at both ends.
    Sound {
        name: Box<str>,
        from: Handle,
        to: Handle,
    },
}

/// One portal, resolved.
#[derive(Clone, Debug)]
pub struct PortalRow {
    pub handle: Handle,
    /// The thing's row and revision this was read at.
    row: usize,
    revision: u32,
    pub pos: P3,
    rotation: P3,
    pub basis: Basis,
    pub width: f64,
    pub height: f64,
    pub active: bool,
    /// The partner's row in [`Portals::rows`].
    pub target: Option<u32>,
    /// `_fade_alpha` / `_fade_target`.
    pub fade_alpha: f64,
    pub fade_target: f64,
    /// `(key, hole, plane)` of `_holes[id(portal)]`.
    hole_key: Option<(P3, P3, f64, f64)>,
    hole: Option<PortalHole>,
    plane: (P3, P3),
    /// `_frames[id(portal)]` for a carried portal: where it stood at the end
    /// of last tick's update.
    frame: Option<(P3, Basis)>,
    /// A world write of `active` is pending ([`Portals::flush`]).
    dirty_active: bool,
    dirty_frame: bool,
    transit_sound: Option<Box<str>>,
}

/// A portal a mover carries (`_parented_portals` entry).
#[derive(Clone, Debug)]
struct Carried {
    portal: Handle,
    mover: Handle,
    local_pos: P3,
    local_basis: Basis,
    /// `_written[id(portal)]`'s mover part.
    last: Option<(P3, Option<(P3, f64)>)>,
}

#[derive(Clone, Debug)]
struct AutoOpen {
    portal: u32,
    group: Vec<u32>,
    distance: f64,
}

/// What [`Portals::rebuild_links`] made the links from.
#[derive(Debug, Default)]
struct Linked {
    /// `ThingStore::renamed` then.
    renamed: u64,
    /// The names portals lead to, and the last thing that had each.
    targets: Vec<(Box<str>, Option<Handle>)>,
    /// The portals, and their records' revisions.
    portals: Vec<(Handle, u32)>,
}

/// `LogicPortals`.
#[derive(Debug, Default)]
pub struct Portals {
    pub rows: Vec<PortalRow>,
    epoch: Option<u64>,
    /// `World::thing_epoch` then.
    thing_epoch: u64,
    /// What the links were made from, to tell whether they still hold.
    linked: Linked,
    /// The holes handed to this tick's physics (reused buffer).
    holes: Vec<PortalHole>,
    planes: Vec<(P3, P3)>,
    scratch: Vec<(PortalHole, (P3, P3))>,
    next_hole_id: u64,
    carried: Vec<Carried>,
    auto_open: Vec<AutoOpen>,
    /// Queued for the owning systems; drained by [`Portals::drain_events`].
    events: Vec<PortalEvent>,
    /// `_body_sides` (per open portal row, what it saw of the bodies near
    /// it on the last Soma step) and `_body_step`; buffers reused by
    /// [`Portals::update_bodies`].
    body_sides: Vec<(u32, bodies::Sides)>,
    body_sides_next: Vec<(u32, bodies::Sides)>,
    sides_pool: Vec<bodies::Sides>,
    body_step: Option<u64>,
    body_pairs: Vec<(usize, usize)>,
    body_cands: Vec<BodyCandidate>,
    body_crossed: Vec<(usize, f64)>,
    body_moved: Vec<ObjectRef>,
    /// `monster_exit_pushes`: `(monster, push, exit portal)` for each
    /// monster that stood in the player's way at an exit, for the monster
    /// AI ([`Portals::drain_monster_exit_pushes`]). Bounded: unread, the
    /// oldest go.
    pub monster_exit_pushes: std::collections::VecDeque<(Handle, P3, Handle)>,
    /// Held bodies the hands took through a pair this tick
    /// ([`Portals::take_held_through`]), for `portal_body_transit`.
    pub held_transits: Vec<BodyTransit>,
    /// `_sight_signature`: the open entrances the AI's sight table was made
    /// of (`None`: it is to be made again).
    sight_signature: Option<Vec<Handle>>,
}

/// `deque(maxlen=32)` of `monster_exit_pushes`.
pub const MONSTER_EXIT_PUSHES_KEPT: usize = 32;

impl Portals {
    /// Play start: `rebuild_links()`, `reset_session()` and
    /// `_init_parented_portals()`.
    pub fn start(&mut self, world: &World) {
        *self = Portals::default();
        self.rebuild_links(world);
        for r in &mut self.rows {
            r.fade_alpha = if r.active { 1.0 } else { 0.0 };
            r.fade_target = r.fade_alpha;
        }
        self.init_parented(world);
    }

    fn read_row(world: &World, row: usize, out: &mut PortalRow) {
        let t = &world.things;
        let props = &t.props[row];
        out.row = row;
        out.revision = t.revision[row];
        if !out.dirty_frame {
            out.pos = t.pos[row].to_array();
            let rotation = rotation_of(props);
            if rotation != out.rotation || out.basis == [[0.0; 3]; 3] {
                out.rotation = rotation;
                out.basis = basis_from_rotation(rotation);
            }
        }
        out.width = size_of(props, "width", DEFAULT_WIDTH);
        out.height = size_of(props, "height", DEFAULT_HEIGHT);
        if !out.dirty_active {
            let active = is_active(props);
            if active != out.active {
                // Enable / Disable (editor/io_handlers.py) drive the fade.
                out.fade_target = if active { 1.0 } else { 0.0 };
            }
            out.active = active;
        }
        out.transit_sound = props
            .get("transit_sound")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(Into::into);
    }

    /// Whether nothing that came, went or was written to since the links were
    /// made is a portal, has the name one leads to, or had it.
    fn links_hold(&self, world: &World) -> bool {
        let t = &world.things;
        let l = &self.linked;
        let Some(passed) = self
            .epoch
            .and_then(|_| world.things_since(self.thing_epoch))
        else {
            return false;
        };
        let answers = |h: Handle| l.targets.iter().any(|a| a.1 == Some(h));
        let names = |r: usize| l.targets.iter().any(|a| *a.0 == *t.names[r]);
        l.renamed == t.renamed
            && l.portals.len() == self.rows.len()
            && passed.iter().all(|&(h, came)| match t.row(h) {
                Some(r) if came => !is_portal(world, r) && !names(r),
                _ => !answers(h) && l.portals.iter().all(|p| p.0 != h),
            })
            && l.portals
                .iter()
                .all(|&(h, revision)| t.row(h).is_some_and(|r| t.revision[r] == revision))
    }

    /// Things came or went and the links are the same ones: only the places
    /// are read again, and what was seen of the bodies about is forgotten.
    fn keep_links(&mut self, world: &World) {
        for pr in &mut self.rows {
            pr.frame = None;
            let row = world.things.row(pr.handle).expect("a portal that stays");
            Self::read_row(world, row, pr);
        }
        self.thing_epoch = world.thing_epoch;
        self.epoch = Some(world.epoch);
        self.body_sides.clear();
        self.body_step = None;
        self.sight_signature = None;
    }

    /// `rebuild_links()`: resolve `portal_target` names to partner rows.
    pub fn rebuild_links(&mut self, world: &World) {
        if self.links_hold(world) {
            self.keep_links(world);
            #[cfg(debug_assertions)]
            fio_prof::tally::aside(|| self.check_links(world));
            return;
        }
        self.link_all(world);
    }

    /// The kept links are the ones made anew.
    #[cfg(debug_assertions)]
    fn check_links(&self, world: &World) {
        let mut fresh = Portals::default();
        fresh.link_all(world);
        let links = |p: &Portals| -> Vec<_> {
            let rows = p.rows.iter();
            rows.map(|r| (r.handle, r.row, r.revision, r.target))
                .collect()
        };
        assert_eq!(links(self), links(&fresh), "links kept that had changed");
        let groups = |p: &Portals| format!("{:?}", p.auto_open);
        assert_eq!(groups(self), groups(&fresh));
    }

    fn link_all(&mut self, world: &World) {
        let t = &world.things;
        // With no portal among those there were, only one that came can be.
        let passed = self
            .epoch
            .and_then(|_| world.things_since(self.thing_epoch));
        self.thing_epoch = world.thing_epoch;
        let came = |p: &(Handle, bool)| t.row(p.0).is_some_and(|r| is_portal(world, r));
        let none = self.rows.is_empty() && passed.is_some_and(|p| !p.iter().any(came));
        let thing_rows = if none { Vec::new() } else { portal_rows(world) };
        let old = std::mem::take(&mut self.rows);
        for &row in &thing_rows {
            let handle = t.handle(row);
            let mut pr = match old.iter().find(|o| o.handle == handle) {
                Some(o) => o.clone(),
                None => {
                    let active = is_active(&t.props[row]);
                    PortalRow {
                        handle,
                        row,
                        revision: 0,
                        pos: [0.0; 3],
                        rotation: [0.0; 3],
                        basis: [[0.0; 3]; 3],
                        width: DEFAULT_WIDTH,
                        height: DEFAULT_HEIGHT,
                        active,
                        target: None,
                        fade_alpha: if active { 1.0 } else { 0.0 },
                        fade_target: if active { 1.0 } else { 0.0 },
                        hole_key: None,
                        hole: None,
                        plane: ([0.0; 3], [0.0; 3]),
                        frame: None,
                        dirty_active: false,
                        dirty_frame: false,
                        transit_sound: None,
                    }
                }
            };
            pr.frame = None;
            Self::read_row(world, row, &mut pr);
            self.rows.push(pr);
        }
        // The last thing of a name answers for it.
        let target_of = |row: usize| {
            let target = t.props[row].get("portal_target");
            target.and_then(Value::as_str).unwrap_or("")
        };
        let mut named: FastMap<&str, Option<usize>> = FastMap::default();
        for &row in &thing_rows {
            named.insert(target_of(row), None);
        }
        named.remove("");
        if !named.is_empty() {
            for (r, name) in t.names.iter().enumerate() {
                if let Some(of) = named.get_mut(&**name) {
                    *of = Some(r);
                }
            }
        }
        for (pr, &row) in self.rows.iter_mut().zip(&thing_rows) {
            let to = named.get(target_of(row)).copied().flatten();
            pr.target = to
                .and_then(|to| thing_rows.iter().position(|&r| r == to))
                .map(|p| p as u32);
        }
        let answer = |(name, r): (&&str, &Option<usize>)| ((*name).into(), r.map(|r| t.handle(r)));
        self.linked = Linked {
            renamed: t.renamed,
            targets: named.iter().map(answer).collect(),
            portals: self.rows.iter().map(|r| (r.handle, r.revision)).collect(),
        };
        // A carried portal whose thing has gone is carried no longer.
        let rows = &self.rows;
        self.carried
            .retain(|c| rows.iter().any(|r| r.handle == c.portal));
        self.auto_open = self.auto_open_groups(world);
        self.epoch = Some(world.epoch);
        self.body_sides.clear();
        self.body_step = None;
        self.sight_signature = None;
    }

    /// `_auto_open_groups()`.
    fn auto_open_groups(&self, world: &World) -> Vec<AutoOpen> {
        let t = &world.things;
        let asks = |r: &PortalRow| t.props[r.row].get("auto_open").is_some_and(Value::truthy);
        let mut groups = Vec::new();
        let mut seen: Vec<usize> = Vec::new();
        for (i, r) in self.rows.iter().enumerate() {
            if !asks(r) || seen.contains(&r.row) {
                continue;
            }
            let group = portal_group(world, r.row);
            seen.extend(&group);
            let members: Vec<u32> = group
                .iter()
                .filter_map(|tr| self.rows.iter().position(|p| p.row == *tr))
                .map(|p| p as u32)
                .collect();
            let mut asking = members
                .iter()
                .map(|&m| &self.rows[m as usize])
                .filter(|p| asks(p));
            let first = asking.next().map_or(i as u32, |p| {
                self.rows.iter().position(|q| q.handle == p.handle).unwrap() as u32
            });
            let mut distance = auto_open_distance(&t.props[self.rows[first as usize].row]);
            for p in asking {
                let d = auto_open_distance(&t.props[p.row]);
                if d > distance {
                    distance = d;
                }
            }
            groups.push(AutoOpen {
                portal: first,
                group: members,
                distance,
            });
        }
        groups
    }

    /// `_init_parented_portals()`: each portal's place and frame in its
    /// mover's own frame, as both stand when play starts (every mover where
    /// it was authored, unturned).
    fn init_parented(&mut self, world: &World) {
        self.carried.clear();
        let brushes = &world.brushes;
        let solver = fio_geometry::GeoCache::new();
        for r in &self.rows {
            let parent = world.things.props[r.row]
                .get("parent_mover")
                .and_then(Value::as_str)
                .unwrap_or("");
            if parent.is_empty() {
                continue;
            }
            let found = (0..brushes.len()).find(|&b| {
                let rec = &brushes.records[b];
                rec.get("is_mover").is_some_and(Value::truthy)
                    && rec.get("name").and_then(Value::as_str) == Some(parent)
            });
            let Some(b) = found else {
                eprintln!(
                    "[Portal] Warning: parent_mover '{}' not found for portal '{}'",
                    fio_format::user_files::said(&parent),
                    fio_format::user_files::said(&world.things.names[r.row])
                );
                continue;
            };
            let centre = placement::authored_box(&brushes.records[b], &solver);
            let local_pos = [
                r.pos[0] - centre[0],
                r.pos[1] - centre[1],
                r.pos[2] - centre[2],
            ];
            self.carried.push(Carried {
                portal: r.handle,
                mover: brushes.handle(b),
                local_pos,
                local_basis: r.basis,
                last: None,
            });
        }
    }

    /// Whether a portal is parented to a mover.
    /// The mover a portal is carried by.
    pub(crate) fn mover_of(&self, h: Handle) -> Option<Handle> {
        Some(self.carried.iter().find(|c| c.portal == h)?.mover)
    }

    pub fn any_carried(&self) -> bool {
        !self.carried.is_empty()
    }

    /// `_update_parented_portals()`: carry each parented portal with its
    /// mover (before the I/O update in the tick). The world's record is
    /// written by [`Portals::flush`].
    pub fn update_parented(&mut self, scene: &Scene<'_>) {
        for c in &mut self.carried {
            let Some(rec) = scene.world.brushes.record(c.mover) else {
                continue;
            };
            let rt = scene.runtime.runtime(c.mover);
            let centre = match &rt {
                Some(r) => r.centre,
                None => {
                    let b = placement::authored_box(rec, scene.solver);
                    [b[0], b[1], b[2]]
                }
            };
            let spin = rt
                .as_ref()
                .filter(|r| r.angle != 0.0)
                .map(|r| (r.axis, r.angle));
            let mover = (centre, spin);
            if c.last == Some(mover) {
                continue;
            }
            let turn = spin.and_then(|(axis, angle)| rotation_matrix(axis, angle));
            let offset = rotate_frame(turn.as_ref(), c.local_pos);
            let Some(row) = self.rows.iter_mut().find(|r| r.handle == c.portal) else {
                continue;
            };
            row.pos = [
                centre[0] + offset[0],
                centre[1] + offset[1],
                centre[2] + offset[2],
            ];
            let basis = [
                rotate_frame(turn.as_ref(), c.local_basis[0]),
                rotate_frame(turn.as_ref(), c.local_basis[1]),
                rotate_frame(turn.as_ref(), c.local_basis[2]),
            ];
            let rotation = rotation_from_basis(&basis);
            if rotation != row.rotation {
                row.rotation = rotation;
                row.basis = basis_from_rotation(rotation);
            }
            row.dirty_frame = true;
            c.last = Some(mover);
        }
    }

    /// Bring the rows in step with the world: links when a thing was added
    /// or removed, a row when its thing was written.
    fn refresh(&mut self, world: &World) {
        if self.epoch != Some(world.epoch) {
            self.rebuild_links(world);
            return;
        }
        let revisions = &world.things.revision;
        for i in 0..self.rows.len() {
            let row = self.rows[i].row;
            if revisions[row] != self.rows[i].revision {
                Self::read_row(world, row, &mut self.rows[i]);
            }
        }
    }

    /// Write what the runtime changed back to the world's records: a group
    /// opened or closed by `auto_open`, a carried portal's place and turn.
    pub fn flush(&mut self, world: &mut World, log: &mut WriteLog) {
        for r in &mut self.rows {
            if !(r.dirty_active || r.dirty_frame) {
                continue;
            }
            // What someone else wrote since (an input's Disable) is still
            // to be read: only our own writes are known already.
            let known = (world.things.row(r.handle))
                .is_some_and(|row| r.revision == world.things.revision[row]);
            if r.dirty_active {
                r.dirty_active = false;
                let o = ObjectRef::Thing(r.handle);
                log.begin(world, o, false);
                if let Some(p) = world.thing_props_mut(r.handle) {
                    p.insert("active", Value::Bool(r.active));
                }
                log.flush_one(world, o);
            }
            if r.dirty_frame {
                r.dirty_frame = false;
                log.set_thing_pos(world, r.handle, DVec3::from_array(r.pos), false);
                let o = ObjectRef::Thing(r.handle);
                log.begin(world, o, false);
                if let Some(p) = world.thing_props_mut(r.handle) {
                    let [yaw, pitch, roll] = r.rotation;
                    p.insert(
                        "rotation",
                        Value::Array(vec![
                            Value::Float(yaw),
                            Value::Float(pitch),
                            Value::Float(roll),
                        ]),
                    );
                    p.insert("angle", Value::Float(yaw));
                }
                log.flush_one(world, o);
            }
            if let Some(row) = world.things.row(r.handle).filter(|_| known) {
                r.revision = world.things.revision[row];
            }
        }
    }

    /// `_play_transit_sound(portal_a, portal_b)`: the pair's sound `name`
    /// from both ends, where they are now. Only a path in `assets/sounds`
    /// or `assets/music` that is not the water enter/exit sound plays.
    pub fn transit_sound(
        &self,
        name: &str,
        from: Handle,
        to: Handle,
        out: &mut Vec<crate::sounds::SoundRequest>,
    ) {
        use crate::sounds::{is_water_transition_sound, Play, SoundRequest, TRANSIT_SOUND_RADIUS};
        let Some(path) = fio_format::audio_paths::speaker_sound_path(name) else {
            eprintln!(
                "[Portal] transit sound '{}' is not in assets/sounds or assets/music; not played",
                fio_format::user_files::said(name)
            );
            return;
        };
        if is_water_transition_sound(name) {
            eprintln!("[Portal] transit sound '{}' is the water enter/exit sound, never a portal's; not played", fio_format::user_files::said(name));
            return;
        }
        for h in [from, to] {
            if let Some(r) = self.rows.iter().find(|r| r.handle == h) {
                out.push(SoundRequest::Play(
                    Play::new(path.clone(), 1.0).at(r.pos, Some(TRANSIT_SOUND_RADIUS)),
                ));
            }
        }
    }

    /// `_push_from_exit`'s monsters: queue `push` for `monster` (the oldest
    /// goes past [`MONSTER_EXIT_PUSHES_KEPT`]).
    pub fn queue_monster_exit_push(&mut self, monster: Handle, push: P3, portal: Handle) {
        if self.monster_exit_pushes.len() == MONSTER_EXIT_PUSHES_KEPT {
            self.monster_exit_pushes.pop_front();
        }
        self.monster_exit_pushes.push_back((monster, push, portal));
    }

    /// `drain_monster_exit_pushes()`: the pushes queued since the last
    /// call, oldest first.
    pub fn drain_monster_exit_pushes(
        &mut self,
    ) -> std::collections::vec_deque::Drain<'_, (Handle, P3, Handle)> {
        self.monster_exit_pushes.drain(..)
    }

    /// Move the events queued since the last call, oldest first, onto
    /// `out` (the session dispatches them each tick, so nothing piles up).
    pub fn take_events(&mut self, out: &mut Vec<PortalEvent>) {
        out.append(&mut self.events);
    }

    /// The events queued since the last call, oldest first.
    pub fn drain_events(&mut self) -> std::vec::Drain<'_, PortalEvent> {
        self.events.drain(..)
    }

    #[inline]
    fn pair_open(&self, i: usize) -> Option<usize> {
        let r = &self.rows[i];
        let t = r.target? as usize;
        (r.active && self.rows[t].active).then_some(t)
    }

    /// `_open_pairs()`: `(portal, partner)` rows something can go through.
    pub fn open_pairs(&self) -> impl Iterator<Item = (&PortalRow, &PortalRow)> + '_ {
        (0..self.rows.len())
            .filter_map(|i| self.pair_open(i).map(|t| (&self.rows[i], &self.rows[t])))
    }

    /// Where each linked portal stands and where it leads, open or not.
    pub(crate) fn ways(&self) -> impl Iterator<Item = (P3, P3)> + '_ {
        let to = |r: &PortalRow| r.target.map(|t| self.rows[t as usize].pos);
        self.rows.iter().filter_map(move |r| Some((r.pos, to(r)?)))
    }

    /// Where who stands at `at` stands to what is on the far side of the
    /// open portals nearest to them, of those `near` (by where it stands):
    /// as far from it as it is to the portal and on from its partner. Into
    /// `out`; how many.
    pub(crate) fn far_sides(
        &self,
        at: P3,
        near: impl Fn(P3) -> bool,
        out: &mut [P3; MOST_FAR_SIDES],
    ) -> usize {
        let (mut n, mut away) = (0, [0.0; MOST_FAR_SIDES]);
        for (a, b) in self.open_pairs().filter(|(a, _)| near(a.pos)) {
            let d = (0..3)
                .map(|k| fio_math::det::powi(a.pos[k] - at[k], 2))
                .sum::<f64>();
            let place = away[..n].partition_point(|&v| v <= d);
            if place == MOST_FAR_SIDES {
                continue;
            }
            n = (n + 1).min(MOST_FAR_SIDES);
            away[place..n].rotate_right(1);
            out[place..n].rotate_right(1);
            away[place] = d;
            out[place] = map_point(a.pos, &a.basis, b.pos, &b.basis, at);
        }
        n
    }

    /// `update(delta)`'s sight table: the open pairs as monsters see, shoot
    /// and walk through them, made again only when which pairs are open
    /// changes, or a carried portal among them may have moved.
    pub fn update_sight(&mut self, sight: &mut fio_ai::portal_sight::PortalSight) {
        let carried = !self.carried.is_empty()
            && self.open_pairs().any(|(a, b)| {
                self.carried
                    .iter()
                    .any(|c| c.portal == a.handle || c.portal == b.handle)
            });
        let same = self.sight_signature.as_ref().is_some_and(|s| {
            s.iter()
                .copied()
                .eq(self.open_pairs().map(|(a, _)| a.handle))
        });
        if same && !carried {
            return;
        }
        let mut signature = self.sight_signature.take().unwrap_or_default();
        signature.clear();
        signature.extend(self.open_pairs().map(|(a, _)| a.handle));
        self.sight_signature = Some(signature);
        sight.rebuild(
            self.open_pairs()
                .map(|(a, b)| fio_ai::portal_sight::SightPair {
                    entrance: a.handle,
                    exit: b.handle,
                    a_pos: a.pos,
                    a_basis: a.basis,
                    b_pos: b.pos,
                    b_basis: b.basis,
                    w2: a.width * 0.5,
                    h2: a.height * 0.5,
                }),
        );
    }

    /// `_open_holes()` into the reused buffers.
    fn open_holes(&mut self, held: Option<&BodyState>) {
        self.holes.clear();
        self.planes.clear();
        for i in 0..self.rows.len() {
            if self.pair_open(i).is_none() || self.jammed(i, held) {
                continue;
            }
            let r = &mut self.rows[i];
            let key = (r.pos, r.rotation, r.width, r.height);
            if r.hole_key != Some(key) {
                r.hole_key = Some(key);
                r.plane = (r.pos, r.basis[2]);
                r.hole = hole_box(r.pos, &r.basis, r.width, r.height).map(|(lo, hi)| {
                    self.next_hole_id += 1;
                    PortalHole::new(lo, hi, self.next_hole_id)
                });
            }
            if let Some(h) = &r.hole {
                self.holes.push(h.clone());
                self.planes.push(r.plane);
            }
        }
    }

    /// Whether row `i` is shut to the player by what they hold: too big for
    /// its aperture, it sticks on the frame. Deviation: Python drops it there
    /// and lets the player go on.
    fn jammed(&self, i: usize, held: Option<&BodyState>) -> bool {
        held.is_some_and(|b| !self.fits_aperture(i, b))
    }

    /// The player, moved this tick from `before`, kept in front of every open
    /// portal that what they hold does not fit: `reach` and `extent` are
    /// [`crate::pickups::Hands::reach`]'s.
    pub fn hold_player_back(&self, slot: &mut PlayerSlot, before: P3, reach_to: P3, extent: f64) {
        let Some(held) = slot.held_body.as_ref() else {
            return;
        };
        let player = &mut slot.body;
        let half = Self::player_half(player);
        for i in 0..self.rows.len() {
            if self.pair_open(i).is_none() || !self.jammed(i, Some(held)) {
                continue;
            }
            let r = &self.rows[i];
            let [right, up, n] = &r.basis;
            let at = |p: P3| to_local(r.pos, &r.basis, p);
            let p = player.pos;
            let (was, now) = (at(before), at([p.x as f64, p.y as f64, p.z as f64]));
            if was[2] < 0.0
                || now[2] >= was[2]
                || now[0].abs() > r.width * 0.5 + reach(right, &half)
                || now[1].abs() > r.height * 0.5 + reach(up, &half)
            {
                continue;
            }
            let mut stop = reach(n, &half);
            // What is held ahead of them needs its room before a portal in a
            // wall; one in the floor is stood on.
            let length = reach_to.iter().map(|v| v * v).sum::<f64>().sqrt();
            if n[1].abs() < 0.7 && length > 1e-6 {
                let into = -(reach_to[0] * n[0] + reach_to[1] * n[1] + reach_to[2] * n[2]) / length;
                stop = stop.max((extent + crate::pickups::MIN_CARRY_GAP + 1.0) * into);
            }
            let push = stop.min(was[2]) - now[2];
            if push <= 0.0 {
                continue;
            }
            let v = player.velocity;
            let into = v.x as f64 * n[0] + v.y as f64 * n[1] + v.z as f64 * n[2];
            let back = (-into).max(0.0);
            let add = |v: fio_math::Vec3, by: f64| {
                fio_math::Vec3::new(
                    (v.x as f64 + n[0] * by) as f32,
                    (v.y as f64 + n[1] * by) as f32,
                    (v.z as f64 + n[2] * by) as f32,
                )
            };
            player.pos = add(p, push);
            player.velocity = add(v, back);
            if n[1] > 0.7 {
                player.on_ground = true;
            }
        }
    }

    /// `_player_half(player)`: the hull's world half size, stood up in its
    /// gravity frame.
    pub fn player_half(player: &Player) -> P3 {
        let h = [
            player.half.x as f64,
            player.half.y as f64,
            player.half.z as f64,
        ];
        match &player.gravity_frame {
            None => h,
            Some(f) => f.to_world(h[0], h[1], h[2]).map(f64::abs),
        }
    }

    /// `release_player_from_closed_holes()`: the holes open to this player
    /// this tick ([`Self::holes`]), after letting them out of any hole handed
    /// to their physics last tick that has gone since and left them inside a
    /// wall.
    pub fn release_player_from_closed_holes(
        &mut self,
        world: &World,
        player: &mut PlayerSlot,
        scene: &Scene<'_>,
        meshes: Option<&MeshWorld>,
    ) {
        if self.rows.is_empty() && self.epoch == Some(world.epoch) && player.seen_holes.is_empty() {
            self.holes.clear();
            return;
        }
        self.refresh(world);
        self.open_holes(player.held_body.as_ref());
        // last = self._last_holes; self._last_holes = opened
        std::mem::swap(&mut player.seen_holes, &mut self.scratch);
        player.seen_holes.clear();
        player
            .seen_holes
            .extend(self.holes.iter().cloned().zip(self.planes.iter().copied()));
        if !self.scratch.is_empty() && self.pushed_out(&mut player.body, scene, meshes) {
            player.portal_pos = None;
        }
    }

    /// Push `player` out of a hole that closed on it since last tick.
    fn pushed_out(
        &self,
        player: &mut Player,
        scene: &Scene<'_>,
        meshes: Option<&MeshWorld>,
    ) -> bool {
        let mut pushed = false;
        let half = Self::player_half(player);
        for k in 0..self.scratch.len() {
            let (hole, (origin, normal)) = &self.scratch[k];
            if self.holes.iter().any(|h| h.id == hole.id) {
                continue;
            }
            let c = [
                player.pos.x as f64,
                player.pos.y as f64,
                player.pos.z as f64,
            ];
            let lo = [c[0] - half[0], c[1] - half[1], c[2] - half[2]];
            let hi = [c[0] + half[0], c[1] + half[1], c[2] + half[2]];
            let ex = Extras {
                holes: &self.holes,
                meshes,
                frame: None,
                bodies: &[],
            };
            if !hole.touches(&[lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]])
                || Player::hull_fits(scene, &ex, lo, hi)
            {
                continue;
            }
            let [nx, ny, nz] = *normal;
            let ahead = (c[0] - origin[0]) * nx + (c[1] - origin[1]) * ny + (c[2] - origin[2]) * nz;
            let push = reach(normal, &half) + RELEASE_CLEARANCE - ahead;
            if push > 0.0 {
                player.pos = fio_math::Vec3::new(
                    (c[0] + nx * push) as f32,
                    (c[1] + ny * push) as f32,
                    (c[2] + nz * push) as f32,
                );
                pushed = true;
            }
        }
        pushed
    }

    /// The holes the portals cut for the player last asked of
    /// ([`release_player_from_closed_holes`](Self::release_player_from_closed_holes)).
    pub fn holes(&self) -> &[PortalHole] {
        &self.holes
    }

    /// Bring the rows in step with the world (a portal input, an output
    /// wired to one): what Python reads live from the things.
    pub fn sync(&mut self, world: &World) {
        if !(self.rows.is_empty() && self.epoch == Some(world.epoch)) {
            self.refresh(world);
        }
    }

    /// `update(delta)`'s head: the `auto_open` groups opened or closed
    /// (their outputs queued as [`PortalEvent::Output`]) and the fades.
    /// False when there is no portal (the rest of the update is skipped).
    /// The session writes the groups back ([`Portals::flush`]) and fires
    /// the outputs before [`Portals::transit_player`].
    pub fn begin_update(&mut self, world: &World, players: &[P3], delta: f64) -> bool {
        if self.rows.is_empty() && self.epoch == Some(world.epoch) {
            return false;
        }
        self.refresh(world);
        if self.rows.is_empty() {
            return false;
        }
        if !self.auto_open.is_empty() {
            self.update_auto_open(players);
        }
        // Portal.tick_fade(delta)
        let step = delta / FADE_DURATION.max(0.001);
        for r in &mut self.rows {
            if r.fade_alpha == r.fade_target {
                continue;
            }
            r.fade_alpha = if r.fade_target > r.fade_alpha {
                r.fade_target.min(r.fade_alpha + step)
            } else {
                r.fade_target.max(r.fade_alpha - step)
            };
        }
        true
    }

    /// `update(delta)`'s player transit: through the first open aperture
    /// the hull's middle crossed front to back since last tick. What goes
    /// with it (`portal_transit`, the exit push, the held body, the noise,
    /// the transit sound, then `OnTeleport` / `OnPlayerEnter`) is queued as
    /// [`PortalEvent`]s in Python's order. True when the player went
    /// through.
    pub fn transit_player(
        &mut self,
        world: &World,
        player: &mut PlayerSlot,
        scene: &Scene<'_>,
        meshes: Option<&MeshWorld>,
        gravity: &mut GravityVolumes,
        delta: f64,
    ) -> bool {
        self.refresh(world);
        let cur = player.pos();
        let prev = player.portal_pos.unwrap_or(cur);
        let mut went = false;
        for i in 0..self.rows.len() {
            let Some(b) = self.pair_open(i) else { continue };
            if self.jammed(i, player.held_body.as_ref()) {
                continue;
            }
            // Front to back across the aperture: moving into it.
            let Some(hit) = self.crossing(i, prev, cur) else {
                continue;
            };
            self.execute_player_transit(i, b, hit, delta, player, scene, meshes, gravity);
            let from = self.rows[i].handle;
            self.events.push(PortalEvent::Output {
                portal: from,
                output: "OnTeleport",
            });
            self.events.push(PortalEvent::Output {
                portal: from,
                output: "OnPlayerEnter",
            });
            went = true;
            break;
        }
        player.portal_pos = Some(player.pos());
        went
    }

    /// The end of `update(delta)`, after the bodies (`_update_bodies`,
    /// which reads the frames the carried portals stood in last tick): the
    /// carried portals' frames kept for the next tick.
    pub fn end_update(&mut self) {
        for c in &self.carried {
            if let Some(r) = self.rows.iter_mut().find(|r| r.handle == c.portal) {
                r.frame = Some((r.pos, r.basis));
            }
        }
    }

    /// `_update_auto_open(player_pos)`: open while any player is near.
    fn update_auto_open(&mut self, players: &[P3]) {
        for k in 0..self.auto_open.len() {
            let (portal, distance) = (
                self.auto_open[k].portal as usize,
                self.auto_open[k].distance,
            );
            let active = self.rows[portal].active;
            let reach = distance + if active { AUTO_OPEN_HYSTERESIS } else { 0.0 };
            let reach_sq = reach * reach;
            let near = self.auto_open[k].group.iter().any(|&m| {
                let o = self.rows[m as usize].pos;
                players.iter().any(|p| {
                    let (dx, dy, dz) = (p[0] - o[0], p[1] - o[1], p[2] - o[2]);
                    dx * dx + dy * dy + dz * dz <= reach_sq
                })
            });
            if near == active {
                continue;
            }
            // set_group_active(portal, things, near)
            for j in 0..self.auto_open[k].group.len() {
                let m = self.auto_open[k].group[j] as usize;
                if m == portal || self.rows[m].active != near {
                    let r = &mut self.rows[m];
                    r.active = near;
                    r.fade_target = if near { 1.0 } else { 0.0 };
                    r.dirty_active = true;
                }
            }
            self.events.push(PortalEvent::Output {
                portal: self.rows[portal].handle,
                output: if near { "OnEnabled" } else { "OnDisabled" },
            });
        }
    }

    /// `_crossing(portal, prev, cur)`: the crossing as the point in the
    /// portal's frame `(right, up, 0)`.
    fn crossing(&self, i: usize, prev: P3, cur: P3) -> Option<P3> {
        let r = &self.rows[i];
        let Some((then_pos, then_basis)) = &r.frame else {
            let hit = segment_crosses_aperture(r, prev, cur)?;
            return Some(to_local(r.pos, &r.basis, hit));
        };
        let lp = to_local(*then_pos, then_basis, prev);
        let lc = to_local(r.pos, &r.basis, cur);
        if !(lp[2] >= 0.0 && lc[2] < 0.0) {
            return None;
        }
        let t = lp[2] / (lp[2] - lc[2]);
        let t = 1.0f64.min(0.0f64.max(t));
        let right = lp[0] + (lc[0] - lp[0]) * t;
        let up = lp[1] + (lc[1] - lp[1]) * t;
        (right.abs() <= r.width * 0.5 && up.abs() <= r.height * 0.5).then_some([right, up, 0.0])
    }

    /// `_point_velocity(portal, local, delta)`.
    fn point_velocity(&self, i: usize, local: P3, delta: f64) -> P3 {
        let r = &self.rows[i];
        let Some((then_pos, then_basis)) = &r.frame else {
            return [0.0; 3];
        };
        if !(delta > 0.0) || (*then_pos == r.pos && *then_basis == r.basis) {
            return [0.0; 3];
        }
        let a = from_local(*then_pos, then_basis, local);
        let b = from_local(r.pos, &r.basis, local);
        [
            (b[0] - a[0]) / delta,
            (b[1] - a[1]) / delta,
            (b[2] - a[2]) / delta,
        ]
    }

    /// `_safe_exit(portal, mapped, half, holes, what)`.
    fn safe_exit(
        &self,
        b: usize,
        mapped: P3,
        half: &P3,
        scene: &Scene<'_>,
        meshes: Option<&MeshWorld>,
    ) -> P3 {
        let ex = Extras {
            holes: &self.holes,
            meshes,
            frame: None,
            bodies: &[],
        };
        self.safe_exit_by(
            b,
            mapped,
            half,
            |lo, hi| Player::hull_fits(scene, &ex, lo, hi),
            "Player",
        )
    }

    /// `_safe_exit` with the fit test given (`_box_fits(lo, hi, holes)`).
    fn safe_exit_by(
        &self,
        b: usize,
        mapped: P3,
        half: &P3,
        box_fits: impl Fn(P3, P3) -> bool,
        what: &str,
    ) -> P3 {
        let fits = |c: P3| {
            box_fits(
                [c[0] - half[0], c[1] - half[1], c[2] - half[2]],
                [c[0] + half[0], c[1] + half[1], c[2] + half[2]],
            )
        };
        if fits(mapped) {
            return mapped;
        }
        let r = &self.rows[b];
        let local = to_local(r.pos, &r.basis, mapped);
        let out = reach(&r.basis[2], half) + SAFE_EXIT_CLEARANCE;
        let spot = |up: f64| from_local(r.pos, &r.basis, [local[0], up, out]);
        let centre = spot(local[1]);
        if fits(centre) {
            return centre;
        }
        for k in 1..=SAFE_EXIT_STEPS {
            let step = k as f64 * SAFE_EXIT_STEP;
            for up in [local[1] + step, local[1] - step] {
                let centre = spot(up);
                if fits(centre) {
                    return centre;
                }
            }
        }
        eprintln!("[Portal] WARNING: {what} does not fit at the exit of '{:?}'; left where the transit put it ({:.0}, {:.0}, {:.0})", r.handle, mapped[0], mapped[1], mapped[2]);
        mapped
    }

    /// `_execute_player_transit(portal_a, portal_b, hit, delta)`.
    #[allow(clippy::too_many_arguments)]
    fn execute_player_transit(
        &mut self,
        a: usize,
        b: usize,
        hit: P3,
        delta: f64,
        slot: &mut PlayerSlot,
        scene: &Scene<'_>,
        meshes: Option<&MeshWorld>,
        gravity: &mut GravityVolumes,
    ) {
        let player = &mut slot.body;
        let (pa, pb) = (&self.rows[a], &self.rows[b]);
        let p = [
            player.pos.x as f64,
            player.pos.y as f64,
            player.pos.z as f64,
        ];
        let before = p;
        let t = map_point(pa.pos, &pa.basis, pb.pos, &pb.basis, p);
        let va = self.point_velocity(a, hit, delta);
        let vb = self.point_velocity(b, [-hit[0], hit[1], 0.0], delta);
        let v = map_direction(
            &pa.basis,
            &pb.basis,
            [
                player.velocity.x as f64 - va[0],
                player.velocity.y as f64 - va[1],
                player.velocity.z as f64 - va[2],
            ],
        );
        let v = [v[0] + vb[0], v[1] + vb[1], v[2] + vb[2]];
        let bn = pb.basis[2];
        let mut mapped = [
            t[0] + bn[0] * PLAYER_EXIT_EPSILON,
            t[1] + bn[1] * PLAYER_EXIT_EPSILON,
            t[2] + bn[2] * PLAYER_EXIT_EPSILON,
        ];
        // The hull in the frame the player is in: the one it keeps at the
        // exit unless it is stood up in the exit's gravity.
        let half = Self::player_half(player);

        self.open_holes(slot.held_body.as_ref());
        mapped = self.safe_exit(b, mapped, &half, scene, meshes);
        // The hull may be left in one of these holes: kept for the next
        // release, as if handed to physics.
        for k in 0..self.holes.len() {
            if !slot
                .seen_holes
                .iter()
                .any(|(h, _)| h.id == self.holes[k].id)
            {
                slot.seen_holes
                    .push((self.holes[k].clone(), self.planes[k]));
            }
        }
        player.pos = fio_math::Vec3::new(mapped[0] as f32, mapped[1] as f32, mapped[2] as f32);
        player.velocity = fio_math::Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32);

        self.map_player_view(a, b, player, scene, gravity);

        // The exit's gravity at once, with no grace from the entrance's.
        if gravity.active {
            let grid = scene.grid.expect("Play has a grid");
            let volume = gravity
                .volume_at(grid, mapped[0], mapped[1], mapped[2], AFFECTS_PLAYER)
                .map(|v| v.brush);
            gravity.take_player(slot.id, volume);
        }

        let (pa, pb) = (&self.rows[a], &self.rows[b]);
        let (from, to) = (pa.handle, pb.handle);
        slot.passage = Some(Passage {
            from: (pa.pos, pa.basis),
            to: (pb.pos, pb.basis),
        });
        self.events.push(PortalEvent::Transit { from, to });
        // _push_from_exit: the hull as it stands now (its frame may have
        // turned at the exit).
        let half = Self::player_half(player);
        let lo = [
            mapped[0] - half[0],
            mapped[1] - half[1],
            mapped[2] - half[2],
        ];
        let hi = [
            mapped[0] + half[0],
            mapped[1] + half[1],
            mapped[2] + half[2],
        ];
        let push = [
            bn[0] * EXIT_PUSH_MONSTER_SPEED,
            bn[1] * EXIT_PUSH_MONSTER_SPEED,
            bn[2] * EXIT_PUSH_MONSTER_SPEED,
        ];
        self.events.push(PortalEvent::ExitPush {
            portal: to,
            lo,
            hi,
            push,
            normal: bn,
        });
        // _carry_held_through
        self.events.push(PortalEvent::CarryHeld {
            from,
            to,
            before,
            after: mapped,
        });
        // _alert_monsters
        self.events.push(PortalEvent::Noise {
            at: pa.pos,
            loudness: TRANSIT_LOUDNESS,
        });
        self.events.push(PortalEvent::Noise {
            at: mapped,
            loudness: TRANSIT_LOUDNESS,
        });
        // _play_transit_sound
        if let Some(name) = pa
            .transit_sound
            .clone()
            .or_else(|| pb.transit_sound.clone())
        {
            self.events.push(PortalEvent::Sound { name, from, to });
        }
    }

    /// `_map_player_view(portal_a, portal_b)`: the view through the pair.
    /// Where the pair turns the view over, or the player is in a gravity
    /// frame or has a rolled view, or gravity volumes are in play, the
    /// whole view goes through (`gravity_frame.carry_view_through`), its up
    /// too, and the player is stood up in the gravity at the exit; else
    /// the facing goes through as yaw and pitch.
    fn map_player_view(
        &self,
        a: usize,
        b: usize,
        player: &mut Player,
        scene: &Scene<'_>,
        gravity: &GravityVolumes,
    ) {
        let (ba, bb) = (&self.rows[a].basis, &self.rows[b].basis);
        let active = gravity.active;
        if active
            || player.gravity_frame.is_some()
            || player.view_up.is_some()
            || map_direction(ba, bb, [0.0, 1.0, 0.0])[1] < 0.9999
        {
            let state = if active {
                let grid = scene.grid.expect("Play has a grid");
                let p = player.pos;
                gravity.gravity_at(grid, p.x as f64, p.y as f64, p.z as f64, AFFECTS_PLAYER)
            } else {
                GravityState::WORLD
            };
            carry_view_through(player, |d| map_direction(ba, bb, d), &state, scene);
            return;
        }
        let (angle, pitch) = (player.angle, player.pitch);
        let f = [
            det::sin(angle) * det::cos(pitch),
            det::sin(pitch),
            det::cos(angle) * det::cos(pitch),
        ];
        let m = map_direction(ba, bb, f);
        player.angle = det::atan2(m[0], m[2]);
        player.pitch = det::asin((-1.0f64).max(1.0f64.min(m[1])));
    }

    /// `transit_projectile_through_portals(projectiles, index, prev_pos)`
    /// for one row of the projectile store: where a projectile that moved
    /// `prev -> cur` (`cur` and `vel` its float32 row) comes out, and its
    /// new velocity, if it crossed an open aperture front to back -- the
    /// first such pair in portal order.
    ///
    /// The crossing test runs as NumPy 2 runs it on the row's float32
    /// scalars (`cur` minus a Python float is a float32: NEP 50), the
    /// mapping on Python floats; the row stores the result as float32.
    pub fn transit_projectile(
        &self,
        prev: P3,
        cur: [f32; 3],
        vel: [f32; 3],
    ) -> Option<([f32; 3], [f32; 3])> {
        for i in 0..self.rows.len() {
            let Some(b) = self.pair_open(i) else { continue };
            let (pa, pb) = (&self.rows[i], &self.rows[b]);
            if segment_crosses_aperture_f32(pa, prev, cur).is_none() {
                continue;
            }
            let c = cur.map(f64::from);
            let np = map_point(pa.pos, &pa.basis, pb.pos, &pb.basis, c);
            let direction = map_direction(&pa.basis, &pb.basis, vel.map(f64::from));
            let bn = pb.basis[2];
            return Some((
                [
                    (np[0] + bn[0] * EXIT_CLEARANCE) as f32,
                    (np[1] + bn[1] * EXIT_CLEARANCE) as f32,
                    (np[2] + bn[2] * EXIT_CLEARANCE) as f32,
                ],
                direction.map(|v| v as f32),
            ));
        }
        None
    }
}

/// `_segment_crosses_aperture(portal, prev, cur)` with `prev` Python floats
/// and `cur` a float32 row (the scalar projectile path): `s_cur`, the
/// denominator, `t` and the crossing point are float32 arithmetic.
fn segment_crosses_aperture_f32(r: &PortalRow, prev: P3, cur: [f32; 3]) -> Option<P3> {
    let [nx, ny, nz] = r.basis[2];
    let [ox, oy, oz] = r.pos;
    let s_prev = (prev[0] - ox) * nx + (prev[1] - oy) * ny + (prev[2] - oz) * nz;
    let f = |v: f64| v as f32;
    let s_cur = (cur[0] - f(ox)) * f(nx) + (cur[1] - f(oy)) * f(ny) + (cur[2] - f(oz)) * f(nz);
    if !(s_prev >= 0.0 && s_cur < 0.0) {
        return None;
    }
    let denom = f(s_prev) - s_cur;
    let t = if denom > 1e-9 { f(s_prev) / denom } else { 0.0 };
    // min(1.0, max(0.0, t))
    let t = if t > 0.0 { t } else { 0.0 };
    let t = if 1.0 > t { t } else { 1.0 };
    let hit = [
        f(prev[0]) + (cur[0] - f(prev[0])) * t,
        f(prev[1]) + (cur[1] - f(prev[1])) * t,
        f(prev[2]) + (cur[2] - f(prev[2])) * t,
    ]
    .map(f64::from);
    contains_point(r.pos, &r.basis, r.width, r.height, hit, 0.0).then_some(hit)
}

/// `_segment_crosses_aperture(portal, prev, cur)`: the crossing point if
/// `prev -> cur` crosses front to back inside the aperture.
fn segment_crosses_aperture(r: &PortalRow, prev: P3, cur: P3) -> Option<P3> {
    let [nx, ny, nz] = r.basis[2];
    let [ox, oy, oz] = r.pos;
    let s_prev = (prev[0] - ox) * nx + (prev[1] - oy) * ny + (prev[2] - oz) * nz;
    let s_cur = (cur[0] - ox) * nx + (cur[1] - oy) * ny + (cur[2] - oz) * nz;
    if !(s_prev >= 0.0 && s_cur < 0.0) {
        return None;
    }
    let denom = s_prev - s_cur;
    let t = if denom > 1e-9 { s_prev / denom } else { 0.0 };
    let t = 1.0f64.min(0.0f64.max(t));
    let hit = [
        prev[0] + (cur[0] - prev[0]) * t,
        prev[1] + (cur[1] - prev[1]) * t,
        prev[2] + (cur[2] - prev[2]) * t,
    ];
    contains_point(r.pos, &r.basis, r.width, r.height, hit, 0.0).then_some(hit)
}

#[cfg(test)]
mod tests {
    //! Ports of `tests/engine/test_portal_transform.py` and the group cases
    //! of `tests/editor/test_portal_links.py`, with the runtime's own
    //! crossing, auto-open and fade checks. The player's transit itself is
    //! held against the Python oracle tick by tick in
    //! `fio-diff/tests/portal_transit.rs`.
    use super::*;

    fn close(a: P3, b: P3, tol: f64) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() <= tol)
    }

    fn dot(a: P3, b: P3) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    fn portal(
        name: &str,
        target: &str,
        pos: P3,
        yaw: f64,
        extra: &[(&str, Value)],
    ) -> fio_json::Map {
        let mut props = fio_json::Map::new();
        props.insert("type", Value::Str("portal".into()));
        props.insert("name", Value::Str(name.into()));
        props.insert("portal_target", Value::Str(target.into()));
        props.insert(
            "rotation",
            Value::Array(vec![
                Value::Float(yaw),
                Value::Float(0.0),
                Value::Float(0.0),
            ]),
        );
        for (k, v) in extra {
            props.insert(*k, v.clone());
        }
        let mut rec = fio_json::Map::new();
        rec.insert("type", Value::Str("portal".into()));
        rec.insert(
            "pos",
            Value::Array(pos.iter().map(|&f| Value::Float(f)).collect()),
        );
        rec.insert("properties", Value::Object(props));
        rec
    }

    fn world_of(portals: &[fio_json::Map]) -> World {
        let mut w = World::new();
        for p in portals {
            w.add_thing_record(p);
        }
        w
    }

    fn off() -> (&'static str, Value) {
        ("active", Value::Bool(false))
    }

    #[test]
    fn basis_is_orthonormal_for_tilted_portals() {
        let b = basis_from_rotation([37.0, -23.0, 11.0]);
        for i in 0..3 {
            for j in 0..3 {
                let want = if i == j { 1.0 } else { 0.0 };
                assert!((dot(b[i], b[j]) - want).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn rotation_from_basis_inverts_basis_from_rotation() {
        let r = [37.0, -23.0, 11.0];
        assert!(close(rotation_from_basis(&basis_from_rotation(r)), r, 1e-9));
    }

    #[test]
    fn point_and_direction_mapping_use_one_shared_transform() {
        let (a_pos, b_pos) = ([10.0, 20.0, 30.0], [-80.0, 12.0, 140.0]);
        let a = basis_from_rotation([30.0, 15.0, 5.0]);
        let b = basis_from_rotation([-70.0, -10.0, 20.0]);
        let (p, d) = ([25.0, 60.0, -12.0], [0.3, -0.4, 0.5]);
        let mapped = map_point(a_pos, &a, b_pos, &b, p);
        assert!(close(map_point(b_pos, &b, a_pos, &a, mapped), p, 1e-9));
        let md = map_direction(&a, &b, d);
        assert!(close(map_direction(&b, &a, md), d, 1e-9));
    }

    #[test]
    fn aperture_corners_and_contains_share_the_same_frame() {
        let pos = [4.0, 8.0, 12.0];
        let basis = basis_from_rotation([90.0, 0.0, 0.0]);
        let quad = corners(pos, &basis, 128.0, 256.0);
        assert!(quad
            .iter()
            .all(|&p| contains_point(pos, &basis, 128.0, 256.0, p, 0.0)));
        assert!(contains_point(pos, &basis, 128.0, 256.0, pos, 0.0));
        assert!(!contains_point(
            pos,
            &basis,
            128.0,
            256.0,
            [pos[0] + 1000.0, pos[1], pos[2]],
            0.0
        ));
    }

    #[test]
    fn mirror_point_shows_the_viewer_straight_back_through_the_portal() {
        let (a_pos, b_pos) = ([1072.0, 224.0, -800.0], [480.0, 224.0, -448.0]);
        let a = basis_from_rotation([180.0, 0.0, 0.0]);
        let b = basis_from_rotation([270.0, 0.0, 0.0]);
        let eye = [1000.0, 154.0, -1100.0];
        let cam = map_point(a_pos, &a, b_pos, &b, eye);
        let mirrored = mirror_point(a_pos, &a, b_pos, &b, eye);
        let dist = dot(
            [eye[0] - a_pos[0], eye[1] - a_pos[1], eye[2] - a_pos[2]],
            a[2],
        );
        assert!(dist > 0.0);
        let rel = |p: P3| [p[0] - b_pos[0], p[1] - b_pos[1], p[2] - b_pos[2]];
        assert!((dot(rel(mirrored), b[2]) - dist).abs() < 1e-9);
        assert!((dot(rel(cam), b[2]) + dist).abs() < 1e-9);
        let ahead = map_direction(&a, &b, [-a[2][0], -a[2][1], -a[2][2]]);
        let want = [
            ahead[0] * 2.0 * dist,
            ahead[1] * 2.0 * dist,
            ahead[2] * 2.0 * dist,
        ];
        assert!(close(
            [
                mirrored[0] - cam[0],
                mirrored[1] - cam[1],
                mirrored[2] - cam[2]
            ],
            want,
            1e-9
        ));
    }

    #[test]
    fn a_mutual_pair_and_a_one_way_link_are_each_one_group() {
        let w = world_of(&[
            portal("A", "B", [0.0; 3], 0.0, &[]),
            portal("B", "A", [0.0; 3], 0.0, &[]),
        ]);
        assert_eq!(portal_group(&w, 0), vec![0, 1]);
        let w = world_of(&[
            portal("A", "B", [0.0; 3], 0.0, &[]),
            portal("B", "", [0.0; 3], 0.0, &[]),
        ]);
        assert_eq!(portal_group(&w, 1), vec![0, 1]);
    }

    #[test]
    fn links_chain_into_one_group_and_an_unlinked_portal_is_alone() {
        let w = world_of(&[
            portal("A", "B", [0.0; 3], 0.0, &[]),
            portal("B", "C", [0.0; 3], 0.0, &[]),
            portal("C", "", [0.0; 3], 0.0, &[]),
            portal("D", "", [0.0; 3], 0.0, &[]),
        ]);
        assert_eq!(portal_group(&w, 2), vec![0, 1, 2]);
        assert_eq!(portal_group(&w, 3), vec![3]);
    }

    #[test]
    fn setting_one_portal_sets_its_whole_group() {
        let mut w = world_of(&[
            portal("A", "B", [0.0; 3], 0.0, &[]),
            portal("B", "A", [0.0; 3], 0.0, &[]),
            portal("C", "", [0.0; 3], 0.0, &[]),
        ]);
        assert_eq!(set_group_active(&mut w, 0, false), vec![1]);
        assert!(!is_active(&w.things.props[0]) && !is_active(&w.things.props[1]));
        assert!(is_active(&w.things.props[2]));
    }

    #[test]
    fn a_group_that_disagrees_is_made_inactive() {
        let mut w = world_of(&[
            portal("A", "B", [0.0; 3], 0.0, &[]),
            portal("B", "A", [0.0; 3], 0.0, &[off()]),
            portal("C", "", [0.0; 3], 0.0, &[]),
        ]);
        assert_eq!(normalize_portal_groups(&mut w), vec![0]);
        assert!(!is_active(&w.things.props[0]) && !is_active(&w.things.props[1]));
        assert!(is_active(&w.things.props[2]));
        assert!(normalize_portal_groups(&mut w).is_empty(), "idempotent");
    }

    #[test]
    fn active_reads_strings_as_python_does() {
        let mut p = fio_json::Map::new();
        assert!(is_active(&p));
        for (text, want) in [
            ("False", false),
            ("0", false),
            ("no", false),
            ("true", true),
            ("yes", true),
        ] {
            p.insert("active", Value::Str(text.into()));
            assert_eq!(is_active(&p), want, "{text}");
        }
    }

    /// What comes and goes leaves the links alone, unless it is a portal or
    /// has the name one leads to; so does a name given to another.
    #[test]
    fn links_are_sought_again_when_a_name_may_be_anothers() {
        let mut w = world_of(&[
            portal("A", "B", [0.0; 3], 0.0, &[]),
            portal("B", "A", [500.0, 0.0, 0.0], 0.0, &[]),
        ]);
        let mut p = Portals::default();
        let mut linked = |w: &World| {
            p.refresh(w);
            let mut fresh = Portals::default();
            fresh.refresh(w);
            let of = |p: &Portals| -> Vec<_> {
                let rows = p.rows.iter();
                rows.map(|r| (r.row, r.handle, r.target)).collect()
            };
            assert_eq!(of(&p), of(&fresh));
            p.rows.iter().map(|r| r.target).collect::<Vec<_>>()
        };
        let lamp = |w: &mut World, name: &str| {
            let text =
                format!(r#"{{"type":"light","pos":[0,0,0],"properties":{{"name":"{name}"}}}}"#);
            w.add_thing_record(fio_json::parse(&text).unwrap().as_object().unwrap())
        };
        let both = [Some(1), Some(0)];
        assert_eq!(linked(&w), both);
        let passing = lamp(&mut w, "Lamp");
        assert_eq!(linked(&w), both);
        // The last thing of a name answers for it.
        let other = lamp(&mut w, "B");
        assert_eq!(linked(&w), [None, Some(0)]);
        w.remove_thing(other);
        assert_eq!(linked(&w), both);
        w.set_thing_property(passing, "name", Value::Str("A".into()));
        let third = lamp(&mut w, "Lamp");
        assert_eq!(linked(&w), [Some(1), None]);
        // A portal goes, and what lay after it moves up.
        w.remove_thing(passing);
        w.remove_thing(w.things.handle(0));
        assert_eq!(linked(&w), [None]);
        w.remove_thing(third);
        assert_eq!(linked(&w), [None]);
    }

    #[test]
    fn links_resolve_once_and_only_open_pairs_cut_holes() {
        let w = world_of(&[
            portal("A", "B", [0.0, 100.0, 0.0], 0.0, &[]),
            portal("B", "A", [500.0, 100.0, 0.0], 90.0, &[]),
            portal("C", "Nobody", [900.0, 100.0, 0.0], 0.0, &[]),
        ]);
        let mut p = Portals::default();
        p.start(&w);
        assert_eq!(
            p.rows.iter().map(|r| r.target).collect::<Vec<_>>(),
            vec![Some(1), Some(0), None]
        );
        assert_eq!(p.open_pairs().count(), 2);
        p.open_holes(None);
        assert_eq!(p.holes.len(), 2);
        let ids: Vec<u64> = p.holes.iter().map(|h| h.id).collect();
        p.open_holes(None);
        assert_eq!(
            p.holes.iter().map(|h| h.id).collect::<Vec<_>>(),
            ids,
            "a hole that has not moved is the same hole"
        );
    }

    #[test]
    fn a_crossing_is_front_to_back_inside_the_aperture() {
        let w = world_of(&[
            portal("A", "B", [0.0, 100.0, 0.0], 0.0, &[]),
            portal("B", "A", [500.0, 100.0, 0.0], 90.0, &[]),
        ]);
        let mut p = Portals::default();
        p.start(&w);
        // A faces +z: in front is z > 0.
        assert!(p
            .crossing(0, [10.0, 100.0, 5.0], [10.0, 100.0, -5.0])
            .is_some());
        assert!(
            p.crossing(0, [10.0, 100.0, -5.0], [10.0, 100.0, 5.0])
                .is_none(),
            "back to front"
        );
        assert!(
            p.crossing(0, [80.0, 100.0, 5.0], [80.0, 100.0, -5.0])
                .is_none(),
            "beside the aperture"
        );
        let out = p
            .transit_projectile([0.0, 100.0, 5.0], [0.0, 100.0, -5.0], [0.0, 0.0, -100.0])
            .unwrap();
        // Out of B (facing +x), clear of its plane, flying along its normal.
        let f = |v: [f32; 3]| v.map(f64::from);
        assert!(
            close(f(out.0), [500.0 + 5.0 + EXIT_CLEARANCE, 100.0, 0.0], 1e-4),
            "{:?}",
            out.0
        );
        assert!(close(f(out.1), [100.0, 0.0, 0.0], 1e-4), "{:?}", out.1);
        assert!(
            p.transit_projectile([0.0, 100.0, -5.0], [0.0, 100.0, 5.0], [0.0, 0.0, 100.0])
                .is_none(),
            "out of the back of the aperture"
        );
    }

    #[test]
    fn auto_open_follows_the_player_with_hysteresis_and_fades() {
        let auto = [
            ("auto_open", Value::Bool(true)),
            ("auto_open_distance", Value::Float(100.0)),
            off(),
        ];
        let w = world_of(&[
            portal("A", "B", [0.0; 3], 0.0, &auto),
            portal("B", "A", [1000.0, 0.0, 0.0], 0.0, &[off()]),
        ]);
        let mut p = Portals::default();
        p.start(&w);
        assert_eq!(p.auto_open.len(), 1);
        p.update_auto_open(&[[150.0, 0.0, 0.0]]);
        assert!(!p.rows[0].active);
        p.update_auto_open(&[[90.0, 0.0, 0.0]]);
        assert!(
            p.rows[0].active && p.rows[1].active,
            "the whole group opens"
        );
        assert_eq!(p.rows[0].fade_target, 1.0);
        p.update_auto_open(&[[110.0, 0.0, 0.0]]);
        assert!(p.rows[0].active, "inside the hysteresis band it stays open");
        p.update_auto_open(&[[120.0, 0.0, 0.0]]);
        assert!(!p.rows[0].active && !p.rows[1].active);
        let events: Vec<PortalEvent> = p.drain_events().collect();
        assert_eq!(events.len(), 2);
        assert!(matches!(
            events[0],
            PortalEvent::Output {
                output: "OnEnabled",
                ..
            }
        ));
        assert!(matches!(
            events[1],
            PortalEvent::Output {
                output: "OnDisabled",
                ..
            }
        ));
    }
}

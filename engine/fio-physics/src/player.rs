//! The player controller (`engine/player.py`): Fio's collision, Quake 2's
//! movement rules.
//!
//! Collision is Fio's own: the spatial grid's colliders, per-axis box
//! resolution with the stair lip, capsule depenetration against angled
//! brushes and turning movers, terrain, and water. Movement follows Quake 2
//! (`pmove.c`): 200 walk / 300 run / 100 ducked, ground acceleration 10 and
//! friction 6 with stop speed 100, air acceleration 1, the wish shortened by
//! a third of the pitch, a 270 jump released between jumps and locked out
//! after a hard landing, 18-unit steps (in the air too), ducking that halves
//! the hull, and ground no steeper than ~45 degrees.
//!
//! Rust only (owner, 2026-12-25): a solid with planes (a stair turned by an
//! angle) is stepped onto as a box is, by the same height and with the same
//! headroom ([`Player::step_onto`]); Python's player steps onto boxes and
//! meshes alone. Only a solid met at its side is asked, and only for a face
//! to stand on, so slopes are walked as they were. Soma's bodies are not
//! stepped onto when they lie turned.
//!
//! Every value keeps the precision the Python keeps (see the crate docs):
//! `pos`, `velocity` and `half` are `Vec3` (`f32`), component arithmetic is
//! `f64` rounded on store ([`st`]), whole-vector arithmetic is `f32`.
//!
//! Triangle-mesh proxies (a solid curve's collision mesh) are collided with
//! through [`Extras::meshes`]: the sweep/step/support passes are in
//! `player/mesh_passes.rs`. Portal holes ([`Extras::holes`]) are cut out of
//! every gather (`crate::portal_holes`).
//!
//! Inside a gravity volume the tick runs in the volume's frame
//! ([`Extras::frame`], `update(..., frame=)`): the passes see turned copies
//! of the colliders (`crate::gravity_frame`), water and terrain are not met,
//! and the caller (`gravity_frame::step_player`) carries the player in and
//! out.
//!
//! Scenery models collide as Python's proxies: their boxes are grid rows
//! (`SpatialGrid::set_scenery`), their Mesh / Simplified triangles
//! `Extras::meshes` entries after the curves; standing on one, the ground
//! is its scenery handle (`grid::scenery_handle`, no brush).
//!
//! Soma's bodies near the player (`bodies=`, `Soma.player_colliders`) come
//! in through [`Extras::bodies`]: each body's proxy as a collider, gathered
//! after the grid's colliders as Python appends them. A proxy collider's
//! handle is not a brush's ([`body_handle`]): the player standing on it
//! stands on [`Ground::Body`], and a ball's proxy ([`is_ball`]) holds
//! nobody up -- the player slides off it.
//!
//! Carried and turning models' meshes move with `fio_sim::groups`. Not
//! ported: the editor-preview `overridden` movers.

use fio_math::det;
mod mesh_passes;
mod portal_fit;
pub use portal_fit::SAFE_EXIT_SKIN;

use fio_geometry::brush::Solver;
use fio_math::{Mat4, Vec3};
use fio_world::fasthash::FastSet;
use fio_world::{Handle, World};

use crate::classify;
use crate::constants::*;
use crate::gravity_frame::{FrameCache, GravityFrame, ShapeCache};
use crate::grid::{collider_from_record, Collider, Shape, SpatialGrid};
use crate::inputs::{MoverRuntime, Terrain};
use crate::mesh::{MeshProxy, MeshWorld};
use crate::num::{glm_length, glm_normalize, py_floordiv, py_hypot, rd, st, v3, vdiv, vmul};
use crate::portal_holes::{self, PortalHole};
use crate::rules::{py_max, py_min, SV_GRAVITY};

/// What the player stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    Brush(Handle),
    Terrain,
    /// A Soma body's proxy, by its serial (Python: the proxy dict, whose
    /// `id` `Soma._proxy_row` maps to the body's row).
    Body(u32),
}

/// The slot of a body proxy collider's handle (a box, turned or not).
pub const BODY_SLOT: u32 = u32::MAX;
/// The slot of a ball's proxy collider (`'_ball_planes' in brush`).
pub const BALL_SLOT: u32 = u32::MAX - 1;

/// The handle a body proxy's collider carries: no brush's (no store has
/// these slots), unique per proxy (`serial`), and telling a ball apart.
#[inline]
pub fn body_handle(serial: u32, ball: bool) -> Handle {
    Handle {
        slot: if ball { BALL_SLOT } else { BODY_SLOT },
        gen: serial,
    }
}

/// The proxy serial of a body proxy's collider handle.
#[inline]
pub fn body_of(h: Handle) -> Option<u32> {
    (h.slot == BODY_SLOT || h.slot == BALL_SLOT).then_some(h.gen)
}

/// `'_ball_planes' in brush`: a ball's proxy, round all over.
#[inline]
pub fn is_ball(h: Handle) -> bool {
    h.slot == BALL_SLOT
}

/// What standing on the collider with handle `h` stands on.
#[inline]
pub fn ground_of(h: Handle) -> Ground {
    match body_of(h) {
        Some(serial) => Ground::Body(serial),
        None => Ground::Brush(h),
    }
}

/// One tick's input (`move_dir`, `jump`, `crouch`, `sprint`).
#[derive(Clone, Copy, Debug, Default)]
pub struct MoveInput {
    /// `move_dir.x` (+1 strafes left, Qt `A`), a `glm.vec3` component.
    pub x: f32,
    /// `move_dir.z` (+1 forward).
    pub z: f32,
    pub jump: bool,
    pub crouch: bool,
    pub sprint: bool,
}

impl MoveInput {
    pub fn forward() -> Self {
        MoveInput {
            z: 1.0,
            ..Default::default()
        }
    }
}

/// The level's movers and doors, each once: movers first, then doors, the
/// order the passes meet them in. Made at Play start; a move finds the place
/// of one near it here and does not go over the rest.
#[derive(Clone, Debug, Default)]
pub struct Moving {
    list: Vec<Handle>,
    /// By slot: its place in `list`, or `NO_PLACE`.
    place: Vec<u32>,
}

const NO_PLACE: u32 = u32::MAX;

/// Less deep in a shape is touching it.
const TOUCHING: f64 = 1e-4;

impl Moving {
    /// A level without any.
    pub const NONE: Moving = Moving {
        list: Vec::new(),
        place: Vec::new(),
    };

    pub fn new(movers: &[Handle], doors: &[Handle]) -> Self {
        let mut m = Moving::default();
        for &h in movers.iter().chain(doors) {
            let slot = h.slot as usize;
            if m.place.len() <= slot {
                m.place.resize(slot + 1, NO_PLACE);
            }
            if m.place[slot] == NO_PLACE {
                m.place[slot] = m.list.len() as u32;
                m.list.push(h);
            }
        }
        m
    }

    pub fn list(&self) -> &[Handle] {
        &self.list
    }

    /// Where in the list `h` is, if it is one of them.
    #[inline]
    pub fn place(&self, h: Handle) -> Option<u32> {
        let at = *self.place.get(h.slot as usize)?;
        (at != NO_PLACE && self.list[at as usize] == h).then_some(at)
    }
}

/// What the player collides with this tick.
pub struct Scene<'a> {
    pub world: &'a World,
    /// The collision grid; `None` is the no-grid fallback (every brush).
    pub grid: Option<&'a SpatialGrid>,
    /// The level's movers and doors.
    pub moving: &'a Moving,
    pub runtime: &'a dyn MoverRuntime,
    pub terrain: Option<&'a dyn Terrain>,
    pub solver: &'a dyn Solver,
    /// The live physics' gravity (`world_gravity`); `None`: -800.
    pub gravity: Option<f64>,
    /// Floating in a zero-gravity volume.
    pub zero_g: bool,
}

/// What a tick's `update` takes beyond the [`Scene`]: `portal_holes=` and
/// the mesh proxies Python files in the grid beside the brushes.
#[derive(Clone, Copy, Default)]
pub struct Extras<'a> {
    /// The holes the open portals cut in their walls this tick.
    pub holes: &'a [PortalHole],
    /// The session's triangle-mesh proxies (solid curves).
    pub meshes: Option<&'a MeshWorld>,
    /// The gravity frame the tick runs in (`frame=`; `None`: the world).
    pub frame: Option<GravityFrame>,
    /// `bodies=`: the Soma bodies near the player as colliders
    /// (`Soma::body_colliders`), met after the grid's colliders.
    pub bodies: &'a [Collider],
}

/// `_Reach`: what the tick's mover broad phase covers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub room: f64,
}

impl Reach {
    #[inline]
    pub fn holds(&self, x: f64, y: f64, z: f64) -> bool {
        let r = self.room;
        let (dx, dy, dz) = (x - self.x, y - self.y, z - self.z);
        -r <= dx && dx <= r && -r <= dy && dy <= r && -r <= dz && dz <= r
    }
}

/// `_reach_pads(width, height, depth, step, room)`: `(pad, pad_turned,
/// allowed)`.
pub fn reach_pads(
    width: f64,
    height: f64,
    depth: f64,
    step: f64,
    room: f64,
) -> ([f64; 3], [f64; 3], f64) {
    let (hx, hy, hz) = (width * 0.5, height * 0.5, depth * 0.5);
    let radius = py_min(hx, hz);
    let pad = [hx + radius + room, hy + radius + room, hz + radius + room];
    let turned = ((hx * hx + hy * hy + hz * hz).sqrt() + radius) * 3f64.sqrt() + room;
    (pad, [turned; 3], room - (step + 0.001) - 1.0)
}

/// A water volume as the swim test reads it.
struct WaterView {
    bounds: [f64; 6],
    hidden: bool,
    tint: Option<Vec<f64>>,
}

/// What a move against a solid's side may step by: the height the tick's
/// moves along the ground ended at, and what else must leave room.
struct StepUp<'a> {
    level: f32,
    aabb: &'a [Collider],
    models: &'a [&'a MeshProxy],
}

/// What a touch of a solid's side leads to.
enum Side {
    /// Nothing to step onto: it is a wall.
    Wall,
    /// Up, the body's middle to this height.
    Up(f32),
    /// Another wall is in the way, touched too: out of that one first
    /// (depth, normal, shape).
    Beside(f64, [f64; 3], usize),
}

/// One convex shape in a capsule pass (`[brush, planes, bounds, frame, turned]`).
struct ShapeEntry<'c> {
    handle: Handle,
    shape: &'c Shape,
    turned: Option<[[f64; 3]; 3]>,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub pos: Vec3,
    pub velocity: Vec3,
    pub angle: f64,
    pub pitch: f64,
    pub speed: f64,
    pub mouse_sensitivity: f64,
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    pub camera_height: f64,
    pub stand_height: f64,
    pub stand_camera_height: f64,
    pub ducked: bool,
    pub view_offset: f64,
    pub landing: bool,
    pub pm_time: f64,
    pub on_ground: bool,
    pub ground_object: Option<Ground>,
    pub physics_enabled: bool,
    pub step_height: f64,
    pub mesh_support_snap_distance: f64,
    pub in_water: bool,
    pub swimming: bool,
    pub eye_underwater: bool,
    pub water_surface_y: Option<f64>,
    pub water_depth_frac: f64,
    pub water_tint: Vec<f64>,
    pub waterjump_timer: f64,
    pub waterjump_cooldown: f64,
    pub half: Vec3,
    pub jump_held: bool,
    pub gravity: f64,
    pub kill_height: f64,
    pub respawn_point: Option<[f64; 3]>,
    /// What the player meant to move at this tick, before collision.
    pub push_velocity: Vec3,
    /// How much faster than usual it walks and swims (Rust only: the
    /// console's `speed`).
    pub speed_scale: f64,
    /// It flies, as a flying monster does (Rust only): the way it looks,
    /// with nothing pulling it down. Walls, water and the rest are as ever.
    pub flies: bool,
    /// The gravity frame the player stands in (`None`: the world's).
    pub gravity_frame: Option<GravityFrame>,
    /// The up its view shows while it rolls round to a new one (`None`:
    /// the frame's own).
    pub view_up: Option<[f64; 3]>,
    /// Shots and the use key go level whatever the pitch (the Overhead
    /// camera, `LogicCombat._aim`).
    pub aim_level: bool,
    /// That roll: where it started and how far it has come (0..1).
    pub gravity_roll: Option<([f64; 3], f64)>,
    /// Turned copies of what the player collides with, per frame.
    pub frame_cache: FrameCache,
}

/// The mover broad phase's room (`MOVER_ROOM`).
pub const MOVER_ROOM: f64 = 80.0;
/// From this many movers and doors the broad phase runs (`MOVER_NEAR_FROM`).
pub const MOVER_NEAR_FROM: usize = 3;
pub const DUCK_VIEW_TIME: f64 = 0.5;
/// How soon a flyer goes the way it wants to: this share of what is missing,
/// a second.
const FLIGHT_DRAG: f64 = 6.0;
pub const KILL_HEIGHT_DEFAULT: f64 = -2000.0;
pub const RESPAWN_DEFAULT: [f64; 3] = [0.0, 100.0, 0.0];

/// The colliders one tick's passes walk (`_gather`'s split).
#[derive(Clone, Debug, Default)]
struct Gathered {
    aabb: Vec<Collider>,
    mesh: Vec<Collider>,
}

impl Player {
    /// `Player(x, z, angle, physics_enabled)`: standing two tiles up.
    pub fn new(x: f64, z: f64, angle: f64, physics_enabled: bool) -> Self {
        let (width, height, depth) = PLAYER_HULL_SIZE;
        Player {
            pos: v3(x, TILE_SIZE * 2.0, z),
            velocity: Vec3::ZERO,
            angle,
            pitch: 0.0,
            speed: CL_FORWARDSPEED,
            mouse_sensitivity: 0.0015,
            width,
            height,
            depth,
            camera_height: 40.0,
            stand_height: height,
            stand_camera_height: 40.0,
            ducked: false,
            view_offset: 0.0,
            landing: false,
            pm_time: 0.0,
            on_ground: false,
            ground_object: None,
            physics_enabled,
            step_height: 18.0,
            mesh_support_snap_distance: 0.25,
            in_water: false,
            swimming: false,
            eye_underwater: false,
            water_surface_y: None,
            water_depth_frac: 0.0,
            water_tint: vec![0.0, 0.4, 0.6],
            waterjump_timer: 0.0,
            waterjump_cooldown: 0.0,
            half: v3(width / 2.0, height / 2.0, depth / 2.0),
            jump_held: false,
            gravity: -SV_GRAVITY,
            kill_height: KILL_HEIGHT_DEFAULT,
            respawn_point: None,
            push_velocity: Vec3::ZERO,
            speed_scale: 1.0,
            flies: false,
            gravity_frame: None,
            view_up: None,
            aim_level: false,
            gravity_roll: None,
            frame_cache: FrameCache::default(),
        }
    }

    // ------------------------------------------------------------------
    // Void, view, ducking
    // ------------------------------------------------------------------

    /// `leave_void()`: back to the respawn point when below the kill
    /// height with nothing under it, or not a finite number.
    pub fn leave_void(&mut self) -> bool {
        let (p, v) = (self.pos, self.velocity);
        let finite = p.is_finite() && v.is_finite();
        if finite && (rd(p.y) >= self.kill_height || self.on_ground) {
            return false;
        }
        let [x, y, z] = self.respawn_point.unwrap_or(RESPAWN_DEFAULT);
        self.pos = v3(x, y, z);
        self.velocity = Vec3::ZERO;
        self.on_ground = false;
        self.ground_object = None;
        true
    }

    /// `view_height`: the eye above `pos`, easing after a duck.
    pub fn view_height(&self) -> f64 {
        self.camera_height + self.view_offset
    }

    fn duck_drop(&self) -> f64 {
        self.stand_height * (1.0 - PM_DUCK_HEIGHT_FRACTION) * 0.5
    }

    fn duck_eye_travel(&self) -> f64 {
        let stand_eye = self.stand_height * 0.5 + self.stand_camera_height;
        let duck_height = self.stand_height * PM_DUCK_HEIGHT_FRACTION;
        let duck_eye = stand_eye * PM_DUCK_EYE_FRACTION - duck_height * 0.5;
        self.duck_drop() + self.stand_camera_height - duck_eye
    }

    fn settle_view(&mut self, delta: f64) {
        if self.view_offset == 0.0 {
            return;
        }
        let step = self.duck_eye_travel() / DUCK_VIEW_TIME * delta;
        if self.view_offset.abs() <= step * (1.0 + 1e-9) {
            self.view_offset = 0.0;
        } else if self.view_offset > 0.0 {
            self.view_offset -= step;
        } else {
            self.view_offset += step;
        }
    }

    /// `set_ducked(ducked)`: the hull and eye, the centre left where it is.
    pub fn set_ducked(&mut self, ducked: bool) {
        let stand_eye = self.stand_height * 0.5 + self.stand_camera_height;
        let height = if ducked {
            let h = self.stand_height * PM_DUCK_HEIGHT_FRACTION;
            self.camera_height = stand_eye * PM_DUCK_EYE_FRACTION - h * 0.5;
            h
        } else {
            self.camera_height = self.stand_camera_height;
            self.stand_height
        };
        self.ducked = ducked;
        self.height = height;
        self.half = v3(self.width / 2.0, height / 2.0, self.depth / 2.0);
    }

    /// `get_view_matrix()` (world frame).
    pub fn view_matrix(&self) -> Mat4 {
        let cam = self.pos + v3(0.0, self.view_height(), 0.0);
        let dir = v3(
            det::sin(self.angle) * det::cos(self.pitch),
            det::sin(self.pitch),
            det::cos(self.angle) * det::cos(self.pitch),
        );
        Mat4::look_at(cam, cam + dir, Vec3::new(0.0, 1.0, 0.0))
    }

    #[inline]
    fn has_headroom(c: &Collider, lo: Vec3, hi: Vec3) -> bool {
        let b = c.headroom_box();
        !(rd(hi.x) > b[0]
            && rd(lo.x) < b[3]
            && rd(hi.y) > b[1]
            && rd(lo.y) < b[4]
            && rd(hi.z) > b[2]
            && rd(lo.z) < b[5])
    }

    fn check_duck(&mut self, crouch: bool, g: &Gathered, models: &[&MeshProxy]) {
        if crouch && self.on_ground {
            if !self.ducked {
                let eye = rd(self.pos.y) + self.camera_height;
                self.pos.y = st(rd(self.pos.y) - self.duck_drop());
                self.set_ducked(true);
                self.view_offset += eye - (rd(self.pos.y) + self.camera_height);
            }
            return;
        }
        if !self.ducked {
            return;
        }
        let lift = self.duck_drop();
        let half = v3(self.width / 2.0, self.stand_height / 2.0, self.depth / 2.0);
        let centre = Vec3::new(self.pos.x, st(rd(self.pos.y) + lift), self.pos.z);
        let (lo, hi) = (centre - half, centre + half);
        if g.aabb
            .iter()
            .chain(g.mesh.iter())
            .all(|c| Self::has_headroom(c, lo, hi))
            && models.iter().all(|m| mesh_passes::mesh_headroom(m, lo, hi))
        {
            let eye = rd(self.pos.y) + self.camera_height;
            self.pos.y = st(rd(self.pos.y) + lift);
            self.set_ducked(false);
            self.view_offset += eye - (rd(self.pos.y) + self.camera_height);
        }
    }

    // ------------------------------------------------------------------
    // Gathering
    // ------------------------------------------------------------------

    pub(crate) fn collider_of(scene: &Scene<'_>, h: Handle) -> Option<Collider> {
        if let Some(grid) = scene.grid {
            if let Some(row) = grid.row_of(h) {
                return Some(grid.collider(row));
            }
        }
        let rec = scene.world.brushes.record(h)?;
        let rt = scene.runtime.runtime(h);
        Some(collider_from_record(
            h,
            rec,
            scene.solver,
            rt.as_ref(),
            classify::record_passes(rec),
        ))
    }

    /// Every mover and door, wherever it is: without a grid, for a player
    /// that leaves what its cover holds in one tick, or where there are
    /// fewer than [`MOVER_NEAR_FROM`].
    pub(crate) fn all_moving(scene: &Scene<'_>) -> Vec<Collider> {
        let list = scene.moving.list();
        fio_prof::tally::rows(list.len());
        list.iter()
            .filter_map(|&h| Self::collider_of(scene, h))
            .collect()
    }

    /// The movers and doors the grid has no row for though they may block:
    /// what a query of its cells does not give.
    pub(crate) fn unfiled_moving(scene: &Scene<'_>, grid: &SpatialGrid) -> Vec<Collider> {
        grid.unfiled(scene.world)
            .filter(|&h| scene.moving.place(h).is_some() && grid.row_of(h).is_none())
            .filter_map(|h| Self::collider_of(scene, h))
            .collect()
    }

    /// `_gather(colliders, moving)`.
    fn gather(
        colliders: &[Collider],
        moving: &[Collider],
        scene: &Scene<'_>,
        ex: &Extras<'_>,
        cache: &mut ShapeCache,
    ) -> Gathered {
        let most = colliders.len() + moving.len();
        let mut g = Gathered {
            aabb: Vec::with_capacity(most),
            mesh: Vec::with_capacity(most),
        };
        let mut held: FastSet<Handle> = FastSet::default();
        for c in colliders.iter().chain(moving) {
            if c.kind & crate::grid::kind::MOVER_KEY != 0 {
                if !held.insert(c.handle) {
                    continue;
                }
            }
            if !c.blocks_player {
                continue;
            }
            if c.shape.is_some() {
                g.mesh.push(c.clone());
            } else {
                g.aabb.push(c.clone());
            }
        }
        if !ex.holes.is_empty() {
            let (aabb, mesh) = portal_holes::carve_gathered(
                std::mem::take(&mut g.aabb),
                std::mem::take(&mut g.mesh),
                ex.holes,
                |c| scene.world.brushes.record(c.handle),
            );
            g.aabb = aabb;
            g.mesh = mesh;
        }
        if let Some(frame) = &ex.frame {
            // In the gravity frame: copies of the world's colliders.
            cache.localise(frame, &mut g.aabb);
            cache.localise(frame, &mut g.mesh);
        }
        g
    }

    /// `_near_movers`: the movers near enough for a pass to reach, as grid
    /// rows in the list's order, and the cover; `None` means every mover.
    /// From the cells about the player, so what is far costs nothing.
    fn near_movers(&self, grid: &SpatialGrid, moving: &Moving) -> Option<(Reach, Vec<u32>)> {
        let (pad, pad_turned, allowed) = reach_pads(
            self.width,
            self.stand_height,
            self.depth,
            self.step_height,
            MOVER_ROOM,
        );
        let reach = py_max(
            pad.iter().copied().fold(f64::NEG_INFINITY, py_max),
            pad_turned[0],
        );
        let (x, y, z) = (rd(self.pos.x), rd(self.pos.y), rd(self.pos.z));
        let cs = grid.cell_size;
        let span = [
            py_floordiv(x - reach, cs),
            py_floordiv(x + reach, cs),
            py_floordiv(z - reach, cs),
            py_floordiv(z + reach, cs),
        ];
        if span.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let (x0, x1, z0, z1) = (
            span[0] as i64,
            span[1] as i64,
            span[2] as i64,
            span[3] as i64,
        );
        // Whether the player is within the pads of all of a mover's travel.
        let within = |row: u32| {
            grid.mover_filed(row).is_some_and(|(filed, turns)| {
                let p = if turns { pad_turned } else { pad };
                filed[0] - p[0] <= x
                    && x <= filed[3] + p[0]
                    && filed[1] - p[1] <= y
                    && y <= filed[4] + p[1]
                    && filed[2] - p[2] <= z
                    && z <= filed[5] + p[2]
            })
        };
        let by_cell = grid.movers_by_cell();
        let mut near: Vec<(u32, u32)> = Vec::new();
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                let Some(rows) = by_cell.get(&(cx, cz)) else {
                    continue;
                };
                fio_prof::tally::rows(rows.len());
                for &row in rows {
                    let Some(place) = moving.place(grid.handle(row)) else {
                        continue;
                    };
                    if within(row) {
                        near.push((place, row));
                    }
                }
            }
        }
        fio_prof::tally::rows(grid.off_range().len());
        for &row in grid.off_range() {
            if let Some(place) = moving.place(grid.handle(row)) {
                near.push((place, row));
            }
        }
        // One in several cells, or in a cell and off its range, is there
        // more than once.
        near.sort_unstable();
        near.dedup();
        let room = allowed - 1e-6 * py_max(py_max(x.abs(), y.abs()), z.abs());
        let near: Vec<u32> = near.into_iter().map(|(_, row)| row).collect();
        if cfg!(debug_assertions) {
            fio_prof::tally::aside(|| {
                let rows = moving.list().iter().filter_map(|&h| grid.row_of(h));
                let all = rows.filter(|&r| within(r) || grid.off_range().contains(&r));
                assert!(all.eq(near.iter().copied()), "the cells missed a mover");
            });
        }
        Some((Reach { x, y, z, room }, near))
    }

    // ------------------------------------------------------------------
    // The tick
    // ------------------------------------------------------------------

    /// `update(delta, move_input, jump, crouch, brushes, movers, doors,
    /// terrain, spatial_grid, sprint, gravity, zero_g=...)`.
    pub fn update(&mut self, delta: f64, input: MoveInput, scene: &Scene<'_>) {
        self.update_with(delta, input, scene, &Extras::default());
    }

    /// [`Player::update`] with `portal_holes=` and the mesh proxies.
    pub fn update_with(
        &mut self,
        delta: f64,
        input: MoveInput,
        scene: &Scene<'_>,
        ex: &Extras<'_>,
    ) {
        let mut cache = std::mem::take(&mut self.frame_cache);
        self.update_in(delta, input, scene, ex, &mut cache);
        self.frame_cache = cache;
    }

    fn update_in(
        &mut self,
        delta: f64,
        input: MoveInput,
        scene: &Scene<'_>,
        ex: &Extras<'_>,
        cache: &mut FrameCache,
    ) {
        let frame = ex.frame;
        self.settle_view(delta);
        // Before anything queries the world with a position that is not one.
        if frame.is_none() {
            self.leave_void();
        }
        let gravity = scene.gravity.unwrap_or(-SV_GRAVITY);
        self.gravity = gravity;
        self.mesh_support_snap_distance = py_max(0.25, gravity.abs() * delta * delta + 1e-3);

        // --- colliders -----------------------------------------------------
        let mut model_ids: Vec<u32> = Vec::new();
        let mut colliders: Vec<Collider> = match scene.grid {
            Some(grid) => {
                let max_wish_speed = py_max(PM_MAXSPEED, self.speed.abs() * WATER_SWIM_SPEED_MULT)
                    * self.speed_scale.max(1.0);
                let horizontal_accel = py_max(PM_ACCELERATE, PM_AIRACCELERATE) * max_wish_speed;
                let pad_x =
                    rd(self.velocity.x).abs() * delta + horizontal_accel * delta * delta + 32.0;
                let pad_z =
                    rd(self.velocity.z).abs() * delta + horizontal_accel * delta * delta + 32.0;
                let max_vertical_impulse = py_max(JUMP_STRENGTH, WATERJUMP_MAX_BOOST);
                let pad_y =
                    (rd(self.velocity.y).abs() + max_vertical_impulse + gravity.abs() * delta)
                        * delta
                        + 32.0;
                let pad = v3(pad_x, pad_y, pad_z);
                let mut lo = self.pos - self.half - pad;
                let mut hi = self.pos + self.half + pad;
                if let Some(f) = &frame {
                    (lo, hi) = f.box_to_world(lo, hi);
                }
                if let Some(w) = ex.meshes {
                    w.potential(lo, hi, &mut model_ids);
                }
                let rows = grid.get_potential_colliders(lo, hi);
                let mut met = Vec::with_capacity(rows.len() + ex.bodies.len());
                met.extend(rows.into_iter().map(|r| grid.collider(r)));
                met
            }
            None => {
                if let Some(w) = ex.meshes {
                    let there = (0u32..).zip(&w.proxies).filter(|(_, p)| w.is_there(p));
                    model_ids.extend(there.map(|(i, _)| i));
                }
                let store = &scene.world.brushes;
                (0..store.len())
                    .map(|r| {
                        let h = store.handle(r);
                        let rec = &store.records[r];
                        let rt = scene.runtime.runtime(h);
                        collider_from_record(
                            h,
                            rec,
                            scene.solver,
                            rt.as_ref(),
                            classify::record_passes(rec),
                        )
                    })
                    .collect()
            }
        };
        // `if bodies: colliders = list(colliders) + list(bodies)`.
        colliders.extend_from_slice(ex.bodies);
        if let (Some(f), Some(w)) = (&frame, ex.meshes) {
            cache.prepare_models(f, w, &model_ids);
        }
        let (shape_cache, model_cache) = cache.split();
        let models: Vec<&MeshProxy> = match (ex.meshes, &frame) {
            (Some(w), None) => model_ids.iter().map(|&i| &w.proxies[i as usize]).collect(),
            (Some(_), Some(f)) => model_ids
                .iter()
                .filter_map(|&i| model_cache.model(f, i))
                .collect(),
            (None, _) => Vec::new(),
        };
        let shape_cache = std::cell::RefCell::new(shape_cache);
        let near = match scene.grid {
            // (In a gravity frame every mover is met: that a turned one is
            // there at all, however far, has the capsule's pass say which of
            // two floors as high as each other is stood on.)
            Some(grid) if frame.is_none() && scene.moving.list().len() >= MOVER_NEAR_FROM => self
                .near_movers(grid, scene.moving)
                .map(|(reach, rows)| (reach, rows.iter().map(|&r| grid.collider(r)).collect())),
            _ => None,
        };
        let (mut cover, moving): (Option<Reach>, Vec<Collider>) = match near {
            Some((reach, near)) => (Some(reach), near),
            None => (None, Self::all_moving(scene)),
        };
        let gather = |moving: &[Collider]| {
            let cache = &mut shape_cache.borrow_mut();
            Self::gather(&colliders, moving, scene, ex, cache)
        };
        let mut g = gather(&moving);
        let full = |cover: &mut Option<Reach>, g: &mut Gathered| {
            *cover = None;
            *g = gather(&Self::all_moving(scene));
        };

        // --- water ---------------------------------------------------------
        let water: Vec<WaterView> = match scene.grid {
            // Water is a world-down thing: not met in a turned frame.
            _ if frame.is_some() => Vec::new(),
            Some(grid) => grid
                .water()
                .iter()
                .map(|w| WaterView {
                    bounds: w.bounds,
                    hidden: w.hidden,
                    tint: w.tint.clone(),
                })
                .collect(),
            None => {
                let store = &scene.world.brushes;
                (0..store.len())
                    .filter(|&r| fio_geometry::kinds::is_water_brush(&store.records[r]))
                    .map(|r| {
                        let rec = &store.records[r];
                        let h = store.handle(r);
                        let rt = scene.runtime.runtime(h);
                        let rt = if fio_geometry::placement::is_dynamic(rec) {
                            rt
                        } else {
                            None
                        };
                        WaterView {
                            bounds: fio_geometry::placement::world_bounds(
                                rec,
                                scene.solver,
                                rt.as_ref(),
                            ),
                            hidden: store.hidden(r),
                            tint: rec
                                .get("water_tint")
                                .and_then(fio_json::Value::as_array)
                                .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect()),
                        }
                    })
                    .collect()
            }
        };
        self.update_water_state(&water);
        if self.waterjump_timer > 0.0 {
            self.waterjump_timer = py_max(0.0, self.waterjump_timer - delta);
        }
        if self.waterjump_cooldown > 0.0 {
            self.waterjump_cooldown = py_max(0.0, self.waterjump_cooldown - delta);
        }
        if self.pm_time > 0.0 {
            self.pm_time -= delta;
            if self.pm_time <= 0.0 {
                self.pm_time = 0.0;
                self.landing = false;
            }
        }

        // --- 1. movement -----------------------------------------------------
        let forward_vec = v3(det::sin(self.angle), 0.0, det::cos(self.angle));
        let right_vec = v3(det::cos(self.angle), 0.0, -det::sin(self.angle));
        let run = if input.sprint { CL_RUN_SCALE } else { 1.0 };
        let fmove = py_max(-1.0, py_min(1.0, rd(input.z))) * CL_FORWARDSPEED * run;
        let smove = py_max(-1.0, py_min(1.0, rd(input.x))) * CL_SIDESPEED * run;
        let wish = vmul(forward_vec, fmove * det::cos(self.pitch / 3.0)) + vmul(right_vec, smove);
        let wish_len = glm_length(wish);
        let mut wish_speed = rd(wish_len);
        let wish_dir = if wish_speed > 0.0 {
            vdiv(wish, wish_speed)
        } else {
            Vec3::ZERO
        };
        wish_speed = py_min(
            wish_speed,
            if self.ducked {
                PM_DUCKSPEED
            } else {
                PM_MAXSPEED
            },
        ) * self.speed_scale;

        let swimming = self.swimming && self.physics_enabled;

        if !self.physics_enabled {
            // Flying through everything (`noclip`, who spectates): the way it
            // looks, up with the jump key and down with the crouch key.
            // (Rust only: Python's moved along the ground alone.)
            self.jump_held = input.jump;
            let speed = py_min(CL_FORWARDSPEED * run, PM_MAXSPEED) * self.speed_scale;
            self.velocity = vmul(self.flight_way(input, right_vec), speed);
            self.pos += vmul(self.velocity, delta);
            return;
        }

        if let Some(c) = cover {
            if self.ducked
                && !c.holds(
                    rd(self.pos.x),
                    rd(self.pos.y) + self.duck_drop(),
                    rd(self.pos.z),
                )
            {
                full(&mut cover, &mut g);
            }
        }
        // (A flyer has no legs to bend: the key takes it down.)
        let flying = self.flies && !swimming;
        self.check_duck(input.crouch && !flying, &g, &models);

        if flying {
            let speed = py_min(CL_FORWARDSPEED * run, PM_MAXSPEED) * self.speed_scale;
            self.apply_flight(delta, input, right_vec, speed);
        } else if scene.zero_g && !swimming {
            self.apply_zero_g_physics(delta, input, right_vec);
        } else if swimming {
            self.apply_swim_physics(delta, input, right_vec);
        } else {
            if self.in_water {
                wish_speed *= WATER_WADE_SPEED_MULT;
            }
            if self.on_ground {
                self.apply_move_friction(delta);
                self.accelerate(wish_dir, wish_speed, PM_ACCELERATE, delta);
            } else {
                self.accelerate(wish_dir, wish_speed, PM_AIRACCELERATE, delta);
            }
        }

        // --- 2. jumping and gravity ------------------------------------------
        if (scene.zero_g || flying) && !swimming {
            // floating: no jump, no fall
        } else if !swimming {
            self.check_jump(input.jump);
            self.velocity.y = st(rd(self.velocity.y) + gravity * delta);
            if rd(self.velocity.y) < TERMINAL_VELOCITY {
                self.velocity.y = st(TERMINAL_VELOCITY);
            }
            if self.in_water && rd(self.velocity.y) < WATER_MAX_SINK_SPEED {
                self.velocity.y = st(WATER_MAX_SINK_SPEED);
            }
        } else if !input.jump {
            self.jump_held = false;
        }

        // --- 2b. waterjump -----------------------------------------------------
        if self.in_water && input.jump {
            // (It probes higher than the pads reach.)
            if cover.is_some() {
                full(&mut cover, &mut g);
            }
            self.try_water_jump(&g.aabb, wish_dir);
        }

        // --- 3. collision ------------------------------------------------------
        self.push_velocity = self.velocity;
        let was_on_ground = self.on_ground;
        let fall_speed = rd(self.velocity.y);
        let sweep_start = self.pos;

        if let Some(c) = cover {
            if !c.holds(
                rd(self.pos.x) + rd(self.velocity.x) * delta,
                rd(self.pos.y),
                rd(self.pos.z),
            ) {
                full(&mut cover, &mut g);
            }
        }
        self.move_with_collision(delta, &g.aabb, Axis::X);
        if let Some(c) = cover {
            if !c.holds(
                rd(self.pos.x),
                rd(self.pos.y),
                rd(self.pos.z) + rd(self.velocity.z) * delta,
            ) {
                full(&mut cover, &mut g);
            }
        }
        self.move_with_collision(delta, &g.aabb, Axis::Z);
        let level = self.pos.y;

        self.pos.y = st(rd(self.pos.y) + rd(self.velocity.y) * delta);
        self.on_ground = false;
        self.ground_object = None;

        if let Some(c) = cover {
            if !c.holds(rd(self.pos.x), rd(self.pos.y), rd(self.pos.z)) {
                full(&mut cover, &mut g);
            }
        }
        match cover {
            None => {
                self.resolve_collision(&g.aabb, Axis::Y, delta, None);
            }
            Some(c) => {
                let saved = (self.pos.y, self.velocity.y);
                if self.resolve_collision(&g.aabb, Axis::Y, delta, Some(&c)) {
                    self.pos.y = saved.0;
                    self.velocity.y = saved.1;
                    self.on_ground = false;
                    self.ground_object = None;
                    full(&mut cover, &mut g);
                    self.resolve_collision(&g.aabb, Axis::Y, delta, None);
                }
            }
        }

        let terrain = if frame.is_some() { None } else { scene.terrain };
        if self.resolve_mesh_capsule(
            &g.mesh,
            &models,
            cover.as_ref(),
            &g.aabb,
            terrain,
            sweep_start,
            level,
        ) {
            full(&mut cover, &mut g);
            self.resolve_mesh_capsule(&g.mesh, &models, None, &g.aabb, terrain, sweep_start, level);
        }

        if let Some(t) = terrain.filter(|t| t.is_solid()) {
            if t.has_sides() {
                let (x, z, foot) = (
                    rd(self.pos.x),
                    rd(self.pos.z),
                    rd(self.pos.y) - self.height / 2.0,
                );
                let radius = py_max(rd(self.half.x), rd(self.half.z));
                if let Some(p) = t.side_at(x, foot, z, radius, self.height) {
                    self.pos.x = st(x + p.way[0] * p.depth);
                    self.pos.z = st(z + p.way[1] * p.depth);
                    let into = rd(self.velocity.x) * p.way[0] + rd(self.velocity.z) * p.way[1];
                    if into < 0.0 {
                        self.velocity.x = st(rd(self.velocity.x) - p.way[0] * into);
                        self.velocity.z = st(rd(self.velocity.z) - p.way[1] * into);
                    }
                }
            }
            if let Some(h) = t.height_at(rd(self.pos.x), rd(self.pos.z)) {
                let feet_y = rd(self.pos.y) - self.height / 2.0;
                if feet_y < h {
                    self.pos.y = st(h + self.height / 2.0);
                    self.velocity.y = 0.0;
                    self.on_ground = true;
                    self.ground_object = Some(Ground::Terrain);
                }
            }
        }

        if self.on_ground && !was_on_ground && fall_speed < PM_LAND_SPEED {
            self.landing = true;
            self.pm_time = if fall_speed < PM_HARD_LAND_SPEED {
                PM_HARD_LAND_TIME
            } else {
                PM_LAND_TIME
            };
        }

        if frame.is_none() {
            self.leave_void();
        }
    }

    // ------------------------------------------------------------------
    // Quake-style ground / air movement
    // ------------------------------------------------------------------

    fn check_jump(&mut self, jump: bool) {
        if self.landing {
            return;
        }
        if !jump {
            self.jump_held = false;
            return;
        }
        if self.jump_held || !self.on_ground {
            return;
        }
        self.jump_held = true;
        self.velocity.y = st(py_max(rd(self.velocity.y) + JUMP_STRENGTH, JUMP_STRENGTH));
        self.on_ground = false;
        self.ground_object = None;
    }

    fn apply_move_friction(&mut self, delta: f64) {
        let speed = py_hypot(rd(self.velocity.x), rd(self.velocity.z));
        if speed < 1.0 {
            self.velocity.x = 0.0;
            self.velocity.z = 0.0;
            return;
        }
        let control = py_max(speed, PM_STOPSPEED);
        let drop = control * PM_FRICTION * delta;
        let newspeed = py_max(speed - drop, 0.0);
        if newspeed == 0.0 {
            self.velocity.x = 0.0;
            self.velocity.z = 0.0;
            return;
        }
        let scale = newspeed / speed;
        self.velocity.x = st(rd(self.velocity.x) * scale);
        self.velocity.z = st(rd(self.velocity.z) * scale);
    }

    fn accelerate(&mut self, wish_dir: Vec3, wish_speed: f64, accelerate: f64, delta: f64) {
        if wish_speed <= 0.0 || rd(glm_length(wish_dir)) < 0.0001 {
            return;
        }
        let current = rd(self.velocity.x) * rd(wish_dir.x) + rd(self.velocity.z) * rd(wish_dir.z);
        let add = wish_speed - current;
        if add <= 0.0 {
            return;
        }
        let accel = py_min(accelerate * delta * wish_speed, add);
        self.velocity.x = st(rd(self.velocity.x) + accel * rd(wish_dir.x));
        self.velocity.z = st(rd(self.velocity.z) + accel * rd(wish_dir.z));
    }

    // ------------------------------------------------------------------
    // Water / swimming / zero-g
    // ------------------------------------------------------------------

    fn update_water_state(&mut self, water: &[WaterView]) {
        let feet_y = rd(self.pos.y) - rd(self.half.y);
        let eye_y = rd(self.pos.y) + self.camera_height;
        let (px, pz) = (rd(self.pos.x), rd(self.pos.z));
        let mut depth = 0.0f64;
        let mut surface: Option<f64> = None;
        let mut tint: Option<&Vec<f64>> = None;
        let mut eye_under = false;
        for w in water {
            if w.hidden {
                continue;
            }
            let b = &w.bounds;
            if !(b[0] <= px && px <= b[3] && b[2] <= pz && pz <= b[5]) {
                continue;
            }
            let overlap_top = py_min(eye_y, b[4]);
            let overlap_bot = py_max(feet_y, b[1]);
            if overlap_top <= overlap_bot {
                continue;
            }
            depth = py_max(depth, overlap_top - overlap_bot);
            if surface.map_or(true, |s| b[4] > s) {
                surface = Some(b[4]);
                tint = w.tint.as_ref();
            }
            if b[1] <= eye_y && eye_y <= b[4] {
                eye_under = true;
            }
        }
        let span = py_max(eye_y - feet_y, 0.001);
        let frac = depth / span;
        self.water_depth_frac = frac;
        self.in_water = frac > 0.12;
        self.swimming = frac > 0.55;
        self.eye_underwater = eye_under;
        self.water_surface_y = surface;
        if let Some(t) = tint {
            self.water_tint = t.clone();
        }
    }

    fn apply_swim_physics(&mut self, delta: f64, input: MoveInput, right_vec: Vec3) {
        let cos_p = det::cos(self.pitch);
        let swim_fwd = v3(
            det::sin(self.angle) * cos_p,
            det::sin(self.pitch),
            det::cos(self.angle) * cos_p,
        );
        let mut wish = vmul(swim_fwd, rd(input.z)) + vmul(right_vec, rd(input.x));
        if rd(glm_length(wish)) > 0.1 {
            wish = glm_normalize(wish);
        }
        let swim_speed = self.speed * WATER_SWIM_SPEED_MULT * self.speed_scale;
        let mut target = vmul(wish, swim_speed);
        let vertical_speed = swim_speed * WATER_VERTICAL_SPEED_MULT;
        if input.jump {
            target.y = st(rd(target.y) + vertical_speed);
        }
        if input.crouch {
            target.y = st(rd(target.y) - vertical_speed);
        }
        if !input.jump && !input.crouch && rd(input.z).abs() < 0.1 {
            if let Some(surface) = self.water_surface_y {
                let float_target_y = surface - self.camera_height * 0.35;
                let err = float_target_y - rd(self.pos.y);
                target.y = st(rd(target.y) + py_max(py_min(err * 1.8, 40.0), -25.0));
            }
        }
        let k = py_min(1.0, WATER_DRAG * delta);
        self.velocity.x = st(rd(self.velocity.x) + (rd(target.x) - rd(self.velocity.x)) * k);
        self.velocity.z = st(rd(self.velocity.z) + (rd(target.z) - rd(self.velocity.z)) * k);
        if self.waterjump_timer <= 0.0 {
            self.velocity.y = st(rd(self.velocity.y) + (rd(target.y) - rd(self.velocity.y)) * k);
        }
        self.on_ground = false;
        self.ground_object = None;
    }

    /// Which way one that flies is to go, no longer than 1: where it looks,
    /// and up and down by the keys.
    fn flight_way(&self, input: MoveInput, right_vec: Vec3) -> Vec3 {
        let cos_p = det::cos(self.pitch);
        let ahead = v3(
            det::sin(self.angle) * cos_p,
            det::sin(self.pitch),
            det::cos(self.angle) * cos_p,
        );
        let mut wish = vmul(ahead, rd(input.z)) + vmul(right_vec, rd(input.x));
        let up = f64::from(u8::from(input.jump)) - f64::from(u8::from(input.crouch));
        wish.y = st(rd(wish.y) + up);
        let length = rd(glm_length(wish));
        if length > 1.0 {
            vdiv(wish, length)
        } else {
            wish
        }
    }

    fn apply_flight(&mut self, delta: f64, input: MoveInput, right_vec: Vec3, speed: f64) {
        let wish = self.flight_way(input, right_vec);
        let k = py_min(1.0, FLIGHT_DRAG * delta);
        self.velocity += vmul(vmul(wish, speed) - self.velocity, k);
        self.jump_held = input.jump;
    }

    fn apply_zero_g_physics(&mut self, delta: f64, input: MoveInput, right_vec: Vec3) {
        let cos_p = det::cos(self.pitch);
        let fwd = v3(
            det::sin(self.angle) * cos_p,
            det::sin(self.pitch),
            det::cos(self.angle) * cos_p,
        );
        let mut wish = vmul(fwd, rd(input.z)) + vmul(right_vec, rd(input.x));
        if input.jump {
            wish.y = st(rd(wish.y) + 1.0);
        }
        if input.crouch {
            wish.y = st(rd(wish.y) - 1.0);
        }
        let length = rd(glm_length(wish));
        if length > 1.0 {
            wish = vdiv(wish, length);
        }
        let thrust = if self.on_ground {
            ZERO_G_PUSH
        } else {
            ZERO_G_THRUST
        };
        self.velocity += vmul(wish, thrust * delta);
        let speed = rd(glm_length(self.velocity));
        if speed > ZERO_G_MAX_SPEED {
            self.velocity = vmul(self.velocity, ZERO_G_MAX_SPEED / speed);
        }
        self.velocity = vmul(self.velocity, py_max(0.0, 1.0 - ZERO_G_DRAG * delta));
        self.jump_held = input.jump;
    }

    fn try_water_jump(&mut self, aabb: &[Collider], wish_dir: Vec3) {
        if self.waterjump_cooldown > 0.0 {
            return;
        }
        if rd(glm_length(wish_dir)) < 0.1 {
            return;
        }
        let feet_y = rd(self.pos.y) - rd(self.half.y);
        let surface_y = self.water_surface_y.unwrap_or(feet_y);
        let body_r = py_max(rd(self.half.x), rd(self.half.z));
        for probe in [body_r + 10.0, body_r + 26.0] {
            let px = rd(self.pos.x) + rd(wish_dir.x) * probe;
            let pz = rd(self.pos.z) + rd(wish_dir.z) * probe;
            let mut ledge_top: Option<f64> = None;
            for c in aabb {
                let b = &c.bounds;
                if !(b[0] <= px && px <= b[3] && b[2] <= pz && pz <= b[5]) {
                    continue;
                }
                let (top, bottom) = (b[4], b[1]);
                if bottom > feet_y + 8.0
                    || top <= feet_y + 4.0
                    || top > feet_y + WATERJUMP_MAX_CLIMB
                    || top > surface_y + WATERJUMP_EDGE_ABOVE_SURFACE
                {
                    continue;
                }
                if ledge_top.map_or(true, |l| top > l) {
                    ledge_top = Some(top);
                }
            }
            let Some(ledge_top) = ledge_top else { continue };
            let blocked = aabb.iter().any(|c| {
                let b = &c.bounds;
                b[0] <= px
                    && px <= b[3]
                    && b[2] <= pz
                    && pz <= b[5]
                    && b[4] > ledge_top + 4.0
                    && b[1] < ledge_top + self.height
            });
            if blocked {
                continue;
            }
            let rise = (ledge_top - feet_y) + 12.0;
            self.velocity.y = st(py_min(
                (2.0 * self.gravity.abs() * rise).sqrt(),
                WATERJUMP_MAX_BOOST,
            ));
            self.waterjump_timer = 0.6;
            self.waterjump_cooldown = 0.7;
            return;
        }
    }

    // ------------------------------------------------------------------
    // Box passes
    // ------------------------------------------------------------------

    fn move_with_collision(&mut self, delta: f64, aabb: &[Collider], axis: Axis) {
        let move_val = rd(self.velocity[axis as usize]) * delta;
        if move_val.abs() < 0.0001 {
            return;
        }
        let orig = self.pos;
        let a = axis as usize;
        self.pos[a] = st(rd(self.pos[a]) + move_val);
        let half_dims = v3(self.width * 0.5, self.height * 0.5, self.depth * 0.5);
        let (lo, hi) = (self.pos - half_dims, self.pos + half_dims);
        for c in aabb {
            if !Self::has_headroom(c, lo, hi) {
                if axis != Axis::Y && self.try_step_up(aabb, orig) {
                    return;
                }
                self.pos = orig;
                self.velocity[a] = 0.0;
                return;
            }
        }
    }

    fn try_step_up(&mut self, aabb: &[Collider], orig: Vec3) -> bool {
        if self.swimming {
            return false;
        }
        let half = self.half;
        let feet_y = rd(orig.y) - rd(half.y);
        let (lo, hi) = (self.pos - half, self.pos + half);
        let mut step_top: Option<f64> = None;
        for c in aabb {
            if Self::has_headroom(c, lo, hi) {
                continue;
            }
            let top = c.bounds[4];
            let rise = top - feet_y;
            if rise <= 0.0 || rise > self.step_height {
                return false;
            }
            if step_top.map_or(true, |s| top > s) {
                step_top = Some(top);
            }
        }
        let Some(step_top) = step_top else {
            return false;
        };
        let lifted_y = step_top + rd(half.y) + 0.001;
        let l_lo = Vec3::new(lo.x, st(lifted_y - rd(half.y)), lo.z);
        let l_hi = Vec3::new(hi.x, st(lifted_y + rd(half.y)), hi.z);
        if aabb.iter().any(|c| !Self::has_headroom(c, l_lo, l_hi)) {
            return false;
        }
        self.pos.y = st(lifted_y);
        true
    }

    /// `_resolve_collision(brushes, axis, delta, cover=cover)`: push out of
    /// each overlapping box on one axis; `true` when a push left the cover.
    fn resolve_collision(
        &mut self,
        aabb: &[Collider],
        axis: Axis,
        delta: f64,
        cover: Option<&Reach>,
    ) -> bool {
        // As deep as a landing, a lift or a low ceiling can be in a tick.
        let most = self.step_height + rd(self.velocity.y).abs() * delta;
        for c in aabb {
            let half = self.half;
            let (lo, hi) = (self.pos - half, self.pos + half);
            let b = &c.aabb;
            let (lx, ly, lz, hx, hy, hz) =
                (rd(lo.x), rd(lo.y), rd(lo.z), rd(hi.x), rd(hi.y), rd(hi.z));
            match axis {
                Axis::X | Axis::Z => {
                    if !(lx < b[3] && hx > b[0] && ly < b[4] && hy > b[1] && lz < b[5] && hz > b[2])
                    {
                        continue;
                    }
                }
                Axis::Y => {
                    if hx <= b[0]
                        || lx >= b[3]
                        || hz <= b[2]
                        || lz >= b[5]
                        || hy < b[1]
                        || ly > b[4]
                    {
                        continue;
                    }
                }
            }
            match axis {
                Axis::X => {
                    let (d1, d2) = (hx - b[0], b[3] - lx);
                    self.pos.x = if d1 < d2 {
                        st(rd(self.pos.x) - (d1 + 0.001))
                    } else {
                        st(rd(self.pos.x) + (d2 + 0.001))
                    };
                    self.velocity.x = 0.0;
                }
                Axis::Z => {
                    let (d1, d2) = (hz - b[2], b[5] - lz);
                    self.pos.z = if d1 < d2 {
                        st(rd(self.pos.z) - (d1 + 0.001))
                    } else {
                        st(rd(self.pos.z) + (d2 + 0.001))
                    };
                    self.velocity.z = 0.0;
                }
                Axis::Y => {
                    let (d1, d2) = (hy - b[1], b[4] - ly);
                    // A loose body that bumps the player goes under them.
                    let under = body_of(c.handle).is_some()
                        && d2 <= d1
                        && !self.shut([0.0, d2, 0.0], c, aabb);
                    if py_min(d1, d2) > most && !under {
                        // Met from the side (what moves came against the
                        // player): down or up would be through the floor, or
                        // onto the top of a wall.
                        self.leave_box(c, aabb, true);
                    } else if d1 < d2 && self.shut([0.0, -(d1 + 0.001), 0.0], c, aabb) {
                        // What comes down on the player does not put them
                        // into what they stand on.
                    } else if d1 < d2 {
                        self.pos.y = st(rd(self.pos.y) - (d1 + 0.001));
                        if self.velocity.y > 0.0 {
                            self.velocity.y = 0.0;
                        }
                    } else {
                        self.pos.y = st(rd(self.pos.y) + d2);
                        self.velocity.y = 0.0;
                        self.on_ground = true;
                        self.ground_object = Some(ground_of(c.handle));
                    }
                }
            }
            if let Some(cv) = cover {
                if !cv.holds(rd(self.pos.x), rd(self.pos.y), rd(self.pos.z)) {
                    return true;
                }
            }
        }
        false
    }

    /// How deep the player, `by` from where they are, is in the box.
    fn depth_in(&self, b: &[f64; 6], by: [f64; 3]) -> f64 {
        let mut least = f64::MAX;
        for k in 0..3 {
            let (p, h) = (rd(self.pos[k]) + by[k], rd(self.half[k]));
            least = least.min(p + h - b[k]).min(b[k + 3] - (p - h));
        }
        least
    }

    /// Whether going `by` (along one axis) to be out of `from` leads the
    /// player into another box, or deeper into one they are in.
    fn shut(&self, by: [f64; 3], from: &Collider, aabb: &[Collider]) -> bool {
        const TOUCH: f64 = 0.01;
        aabb.iter().any(|o| {
            if o.handle == from.handle {
                return false;
            }
            let o = &o.aabb;
            let was = self.depth_in(o, [0.0; 3]);
            if was > TOUCH {
                return self.depth_in(o, by) > was + 1e-6;
            }
            (0..3).all(|k| {
                let (p, h) = (rd(self.pos[k]), rd(self.half[k]));
                p + h + by[k].max(0.0) > o[k] + TOUCH && p - h + by[k].min(0.0) < o[k + 3] - TOUCH
            })
        })
    }

    /// Out of a box deeply overlapped, the shortest way that leads into and
    /// through nothing else; where there is none the player stays. Never
    /// down; `up` onto its top only as far as they are tall (who starts at
    /// a floor's height is half in it).
    fn leave_box(&mut self, c: &Collider, aabb: &[Collider], up: bool) {
        let b = &c.aabb;
        let (p, h) = (
            [0, 1, 2].map(|k| rd(self.pos[k])),
            [0, 1, 2].map(|k| rd(self.half[k])),
        );
        let mut ways = [
            (p[0] + h[0] - b[0], 0, -1.0),
            (b[3] - (p[0] - h[0]), 0, 1.0),
            (p[2] + h[2] - b[2], 2, -1.0),
            (b[5] - (p[2] - h[2]), 2, 1.0),
            (b[4] - (p[1] - h[1]), 1, 1.0),
        ];
        ways.sort_by(|x, y| x.0.total_cmp(&y.0));
        for (depth, axis, sign) in ways {
            if axis == 1 && (!up || depth > 2.0 * h[1]) {
                continue;
            }
            let mut by = [0.0; 3];
            by[axis] = if axis == 1 {
                depth
            } else {
                sign * (depth + 0.001)
            };
            if self.shut(by, c, aabb) {
                continue;
            }
            self.pos[axis] = st(p[axis] + by[axis]);
            self.velocity[axis] = 0.0;
            if axis == 1 {
                self.on_ground = true;
                self.ground_object = Some(ground_of(c.handle));
            }
            return;
        }
    }

    /// The first box the player is in the side of, more than a touch the
    /// next tick puts right. (A floor or a ceiling a little way in is the
    /// landing pass's.)
    fn wall_in<'c>(&self, aabb: &'c [Collider]) -> Option<&'c Collider> {
        let (y, h) = (rd(self.pos.y), rd(self.half.y));
        aabb.iter().find(|c| {
            let b = &c.aabb;
            self.depth_in(b, [0.0; 3]) > 0.25
                && y + h - b[1] > self.step_height
                && b[4] - (y - h) > self.step_height
        })
    }

    // ------------------------------------------------------------------
    // Capsule passes (convex shapes)
    // ------------------------------------------------------------------

    /// `_capsule_offsets()`: three sphere centres and the radius.
    fn capsule(&self) -> ([[f64; 3]; 3], f64) {
        let r = py_min(rd(self.half.x), rd(self.half.z));
        let span = py_max(rd(self.half.y) - r, 0.0);
        let s = rd(st(span));
        let ns = rd(st(-span));
        ([[0.0, ns, 0.0], [0.0, 0.0, 0.0], [0.0, s, 0.0]], r)
    }

    fn shape_point(&self, sh: &Shape) -> (f64, f64, f64) {
        Self::point_in(sh, self.pos)
    }

    fn point_in(sh: &Shape, at: Vec3) -> (f64, f64, f64) {
        let (wx, wy, wz) = (rd(at.x), rd(at.y), rd(at.z));
        match &sh.frame {
            None => (wx, wy, wz),
            Some(f) if f.r.is_none() => (wx + f.o[0], wy + f.o[1], wz + f.o[2]),
            Some(f) => {
                let p = f.to_shape(wx, wy, wz);
                (p[0], p[1], p[2])
            }
        }
    }

    fn turned_offsets(entry: &mut ShapeEntry<'_>, offsets: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
        if let Some(t) = entry.turned {
            return t;
        }
        let t = match &entry.shape.frame {
            Some(f) if f.r.is_some() => [
                f.dir_to_shape(offsets[0][0], offsets[0][1], offsets[0][2]),
                f.dir_to_shape(offsets[1][0], offsets[1][1], offsets[1][2]),
                f.dir_to_shape(offsets[2][0], offsets[2][1], offsets[2][2]),
            ],
            _ => *offsets,
        };
        entry.turned = Some(t);
        t
    }

    /// Whether a point is further than `reach` from the shape's own box (all
    /// in the shape's coordinates). Faces that meet at a sharp edge, each
    /// moved out by the capsule's radius, meet far from the shape: their
    /// planes alone would find a splinter where there is nothing.
    #[inline]
    fn beside(sh: &Shape, at: [f64; 3], reach: f64) -> bool {
        // (A touch that lies on the box itself is no matter of rounding.)
        let reach = reach + 1e-3;
        sh.bounds
            .as_ref()
            .is_some_and(|(mn, mx)| (0..3).any(|k| at[k] < mn[k] - reach || at[k] > mx[k] + reach))
    }

    /// How far `at` is from the sharp edge of the shape that is nearest to
    /// it, and which way that is, where it is further than `than`, the
    /// farthest of its planes. A shape that ends in an edge, as two walls cut
    /// to meet at a corner do, has no side that way: by its planes alone, who
    /// slides along the one wall would run into the end of the other. Looked
    /// for only where `at` is out past the shape's own box by more than its
    /// planes say. (Rust only.)
    #[inline]
    fn past_edge(sh: &Shape, at: [f64; 3], than: f64) -> Option<(f64, [f64; 3])> {
        let (mn, mx) = sh.bounds.as_ref()?;
        let past = [0, 2]
            .into_iter()
            .any(|k| (mn[k] - at[k]).max(at[k] - mx[k]) > than + 1e-6);
        past.then(|| Self::edge_from(sh, at, than)).flatten()
    }

    /// Two planes the point is before meet in an edge: where the nearest spot
    /// of both is on that edge, the shape is as far away at least.
    fn edge_from(sh: &Shape, at: [f64; 3], than: f64) -> Option<(f64, [f64; 3])> {
        let dot = |a: &[f64; 4], b: &[f64; 4]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let mut most = (than + 1e-6, None);
        for (i, p) in sh.planes.iter().enumerate() {
            let a = p[0] * at[0] + p[1] * at[1] + p[2] * at[2] - p[3];
            for q in &sh.planes[i + 1..] {
                let b = q[0] * at[0] + q[1] * at[1] + q[2] * at[2] - q[3];
                let c = dot(p, q);
                let det = 1.0 - c * c;
                let (u, v) = (a - c * b, b - c * a);
                if det < 1e-9 || u <= 0.0 || v <= 0.0 {
                    continue;
                }
                let way: [f64; 3] = std::array::from_fn(|k| (p[k] * u + q[k] * v) / det);
                let far = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt();
                if far > most.0 {
                    most = (far, Some(way.map(|w| w / far)));
                }
            }
        }
        most.1.map(|n| (most.0, n))
    }

    /// How deep the capsule, its middle at `at`, is in the shape, and the
    /// way out (in the world).
    fn touch(
        entry: &mut ShapeEntry<'_>,
        at: Vec3,
        offsets: &[[f64; 3]; 3],
        radius: f64,
    ) -> Option<(f64, [f64; 3])> {
        let sh = entry.shape;
        let (px, py, pz) = Self::point_in(sh, at);
        let mut worst: Option<(f64, [f64; 3])> = None;
        for o in &Self::turned_offsets(entry, offsets) {
            let c = [px + o[0], py + o[1], pz + o[2]];
            if Self::beside(sh, c, radius) {
                continue;
            }
            let mut best: Option<(f64, [f64; 3])> = None;
            let mut separated = false;
            for p in &sh.planes {
                let sd = p[0] * c[0] + p[1] * c[1] + p[2] * c[2] - p[3];
                if sd > radius {
                    separated = true;
                    break;
                }
                if best.map_or(true, |b| sd > b.0) {
                    best = Some((sd, [p[0], p[1], p[2]]));
                }
            }
            if let Some(b) = best {
                best = Self::past_edge(sh, c, b.0).or(best);
            }
            if let Some((sd, n)) = best.filter(|_| !separated) {
                let deep = radius - sd;
                if deep > TOUCHING && worst.map_or(true, |w| deep > w.0) {
                    worst = Some((deep, n));
                }
            }
        }
        worst.map(
            |(deep, n)| match sh.frame.as_ref().filter(|f| f.r.is_some()) {
                Some(f) => (deep, f.to_world_dir(n[0], n[1], n[2])),
                None => (deep, n),
            },
        )
    }

    /// How far up from `at` the capsule stands on the shape, whose side it
    /// touches: on a face that is ground, with no other face of the shape
    /// under the capsule there.
    fn rise_onto(
        entry: &mut ShapeEntry<'_>,
        at: Vec3,
        offsets: &[[f64; 3]; 3],
        radius: f64,
    ) -> Option<f64> {
        let sh = entry.shape;
        let (px, py, pz) = Self::point_in(sh, at);
        let o = Self::turned_offsets(entry, offsets)[0];
        let foot = [px + o[0], py + o[1], pz + o[2]];
        let up = match sh.frame.as_ref().filter(|f| f.r.is_some()) {
            Some(f) => f.dir_to_shape(0.0, 1.0, 0.0),
            None => [0.0, 1.0, 0.0],
        };
        // (How fast each face is left going up, and how far there is to go.)
        let face = |p: &[f64; 4]| {
            (
                p[0] * up[0] + p[1] * up[1] + p[2] * up[2],
                p[0] * foot[0] + p[1] * foot[1] + p[2] * foot[2] - p[3],
            )
        };
        let rise = sh
            .planes
            .iter()
            .map(face)
            .filter(|f| f.0 >= PM_GROUND_NORMAL)
            .map(|(ny, sd)| (radius - sd) / ny)
            .min_by(f64::total_cmp)?;
        let stands = sh
            .planes
            .iter()
            .map(face)
            .all(|(ny, sd)| sd + ny * rise <= radius + TOUCHING);
        stands.then_some(rise)
    }

    /// `try_step_up` for the side of a solid with planes, shape `i`: asked
    /// of what the move touched, where the moves along the ground ended. Up
    /// onto the highest of what is touched there, if none is higher than a
    /// step and all of it leaves room above.
    fn step_onto(
        &self,
        shapes: &mut [ShapeEntry<'_>],
        i: usize,
        offsets: &[[f64; 3]; 3],
        radius: f64,
        step: &StepUp<'_>,
    ) -> Side {
        // As far off as a height may be that a push left the player at.
        const ROUNDING: f64 = 1e-3;
        if self.swimming || body_of(shapes[i].handle).is_some() {
            return Side::Wall;
        }
        let from = Vec3::new(self.pos.x, step.level, self.pos.z);
        let onto = |entry: &mut ShapeEntry<'_>| {
            Self::rise_onto(entry, from, offsets, radius)
                .filter(|&r| r > 0.0 && r <= self.step_height + ROUNDING)
                .filter(|_| body_of(entry.handle).is_none())
        };
        let Some(mut rise) = onto(&mut shapes[i]) else {
            return Side::Wall;
        };
        let mut lifted = from;
        // (A second time where a higher one is touched as well.)
        for _ in 0..3 {
            lifted.y = st(rd(from.y) + rise + 0.001);
            let mut higher = rise;
            for j in 0..shapes.len() {
                if Self::touch(&mut shapes[j], lifted, offsets, radius).is_none() {
                    continue;
                }
                // (A slope walked up beside the step too.)
                if let Some(r) = onto(&mut shapes[j]).filter(|&r| r > rise) {
                    higher = higher.max(r);
                    continue;
                }
                // A wall beside the step does not keep the player off it.
                return match Self::touch(&mut shapes[j], self.pos, offsets, radius) {
                    Some((deep, n)) if n[1].abs() < 0.3 => Side::Beside(deep, n, j),
                    _ => Side::Wall,
                };
            }
            if higher <= rise {
                let (lo, hi) = (lifted - self.half, lifted + self.half);
                let room = step.aabb.iter().all(|c| Self::has_headroom(c, lo, hi))
                    && step
                        .models
                        .iter()
                        .all(|m| mesh_passes::mesh_headroom(m, lo, hi));
                return if room { Side::Up(lifted.y) } else { Side::Wall };
            }
            rise = higher;
        }
        Side::Wall
    }

    /// `_resolve_mesh_capsule(mesh_brushes, ..., cover, sweep_start,
    /// aabb_brushes, terrain)`: sweep the tick's displacement against the
    /// mesh proxies, push the capsule out of the deepest convex overlap a
    /// few times, settle all three constraint kinds together, then publish
    /// ground state. `true` when a push left the cover (entry state
    /// restored): the caller retries on every mover.
    fn resolve_mesh_capsule(
        &mut self,
        mesh: &[Collider],
        models: &[&MeshProxy],
        cover: Option<&Reach>,
        aabb: &[Collider],
        terrain: Option<&dyn Terrain>,
        sweep_start: Vec3,
        level: f32,
    ) -> bool {
        if mesh.is_empty() && models.is_empty() {
            return false;
        }
        let (offsets, radius) = self.capsule();
        let mut shapes: Vec<ShapeEntry<'_>> = Vec::new();
        for c in mesh {
            let Some(sh) = c.shape.as_deref() else {
                continue;
            };
            if sh.planes.is_empty() {
                continue;
            }
            let turned = match &sh.frame {
                None => Some(offsets),
                Some(f) if f.r.is_none() => Some(offsets),
                _ => None,
            };
            shapes.push(ShapeEntry {
                handle: c.handle,
                shape: sh,
                turned,
            });
        }
        let entry = (self.pos, self.velocity, self.on_ground, self.ground_object);
        let restore = |p: &mut Player| {
            p.pos = entry.0;
            p.velocity = entry.1;
            p.on_ground = entry.2;
            p.ground_object = entry.3;
        };
        let start = cover.map(|_| entry.0);
        let mut sweep_start = [rd(sweep_start.x), rd(sweep_start.y), rd(sweep_start.z)];

        // Sweep the frame displacement before discrete depenetration.
        if !models.is_empty() {
            let step_rise = self.try_step_up_model_meshes(models, aabb, sweep_start);
            if step_rise != 0.0 {
                sweep_start[1] += step_rise;
            }
            self.sweep_model_triangle_meshes(models, &offsets, radius, sweep_start);
            if let Some(cv) = cover {
                if !cv.holds(rd(self.pos.x), rd(self.pos.y), rd(self.pos.z)) {
                    restore(self);
                    return true;
                }
            }
        }

        let step = StepUp {
            level,
            aabb,
            models,
        };
        if !shapes.is_empty()
            && self.convex_relax(&mut shapes, &offsets, radius, cover, Some(&step))
        {
            restore(self);
            return true;
        }

        // A push out of a turned brush may end in a box beside it: out of
        // that too, and where both cannot be, back to where the tick began.
        if models.is_empty() && self.pos != entry.0 && self.wall_in(aabb).is_some() {
            for _ in 0..4 {
                let Some(c) = self.wall_in(aabb) else { break };
                self.leave_box(c, aabb, false);
                if self.convex_relax(&mut shapes, &offsets, radius, cover, None) {
                    restore(self);
                    return true;
                }
            }
            if self.wall_in(aabb).is_some() {
                let ended = self.pos;
                self.pos = v3(sweep_start[0], sweep_start[1], sweep_start[2]);
                if self.wall_in(aabb).is_some() {
                    self.pos = ended;
                } else {
                    self.velocity.x = 0.0;
                    self.velocity.z = 0.0;
                }
            }
        }

        // finish_model_constraints()
        if !models.is_empty() {
            for _ in 0..8 {
                let before = [rd(self.pos.x), rd(self.pos.y), rd(self.pos.z)];
                if self.resolve_model_triangle_meshes(models, &offsets, radius, cover, start)
                    || (!shapes.is_empty()
                        && self.convex_relax(&mut shapes, &offsets, radius, cover, None))
                    || (!aabb.is_empty() && self.push_out_of_boxes(aabb, cover))
                {
                    restore(self);
                    return true;
                }
                let after = [rd(self.pos.x), rd(self.pos.y), rd(self.pos.z)];
                let moved = (0.0 + (after[0] - before[0]) * (after[0] - before[0]))
                    + (after[1] - before[1]) * (after[1] - before[1])
                    + (after[2] - before[2]) * (after[2] - before[2]);
                if moved <= 1e-8 {
                    break;
                }
            }
            let unresolved = self.model_mesh_max_penetration(models, &offsets, radius) > 1e-4
                || self.convex_max_penetration(&mut shapes, &offsets, radius) > 1e-4
                || {
                    let (lo, hi) = (self.pos - self.half, self.pos + self.half);
                    aabb.iter().any(|c| !Self::has_headroom(c, lo, hi))
                };
            if unresolved {
                // rollback_unresolved(): never publish a penetrated endpoint.
                self.pos = v3(sweep_start[0], sweep_start[1], sweep_start[2]);
                self.on_ground = false;
                self.ground_object = None;
                self.apply_final_ground_state(models, &mut shapes, aabb, &offsets, radius, terrain);
                return false;
            }
        }
        self.apply_final_ground_state(models, &mut shapes, aabb, &offsets, radius, terrain);
        false
    }

    /// The convex relaxation of `_resolve_mesh_capsule` (also its
    /// `_resolve_models=False` re-entry): up to four pushes out of the
    /// deepest overlap, then the contact state applied to velocity and
    /// ground flags. `true` when a push left the cover; the caller restores
    /// its entry state.
    fn convex_relax(
        &mut self,
        shapes: &mut [ShapeEntry<'_>],
        offsets: &[[f64; 3]; 3],
        radius: f64,
        cover: Option<&Reach>,
        mut step: Option<&StepUp<'_>>,
    ) -> bool {
        let mut ground_normal: Option<[f64; 3]> = None;
        let mut ground_brush: Option<Handle> = None;
        let mut wall_normal: Option<[f64; 3]> = None;
        let mut hit_ceiling = false;
        // On top of a physics ball: slid off.
        let mut ball_normals: Vec<[f64; 3]> = Vec::new();
        let half = self.half;
        let (hx, hy, hz) = (rd(half.x), rd(half.y), rd(half.z));
        let reach = (hx * hx + hy * hy + hz * hz).sqrt();

        for _ in 0..4 {
            if let Some(cv) = cover {
                if !cv.holds(rd(self.pos.x), rd(self.pos.y), rd(self.pos.z)) {
                    return true;
                }
            }
            let mut deepest = TOUCHING;
            let mut push: Option<(f64, [f64; 3], usize)> = None;
            for i in 0..shapes.len() {
                let sh = shapes[i].shape;
                let (px, py, pz) = self.shape_point(sh);
                if let Some((mn, mx)) = &sh.bounds {
                    match &sh.frame {
                        None => {
                            let (pmn, pmx) = (self.pos - half, self.pos + half);
                            if rd(pmx.x) < mn[0] - radius
                                || rd(pmn.x) > mx[0] + radius
                                || rd(pmx.y) < mn[1] - radius
                                || rd(pmn.y) > mx[1] + radius
                                || rd(pmx.z) < mn[2] - radius
                                || rd(pmn.z) > mx[2] + radius
                            {
                                continue;
                            }
                        }
                        Some(f) => {
                            let (ex, ey, ez) = if f.r.is_none() {
                                (hx + radius, hy + radius, hz + radius)
                            } else {
                                (reach + radius, reach + radius, reach + radius)
                            };
                            if px < mn[0] - ex
                                || px > mx[0] + ex
                                || py < mn[1] - ey
                                || py > mx[1] + ey
                                || pz < mn[2] - ez
                                || pz > mx[2] + ez
                            {
                                continue;
                            }
                        }
                    }
                }
                let turned = Self::turned_offsets(&mut shapes[i], offsets);
                for o in &turned {
                    let (cx, cy, cz) = (px + o[0], py + o[1], pz + o[2]);
                    if Self::beside(sh, [cx, cy, cz], radius) {
                        continue;
                    }
                    let mut best_sd = -1e30;
                    let mut best_n: Option<[f64; 3]> = None;
                    let mut separated = false;
                    for p in &sh.planes {
                        let sd = p[0] * cx + p[1] * cy + p[2] * cz - p[3];
                        if sd > radius {
                            separated = true;
                            break;
                        }
                        if sd > best_sd {
                            best_sd = sd;
                            best_n = Some([p[0], p[1], p[2]]);
                        }
                    }
                    if let Some((sd, n)) = Self::past_edge(sh, [cx, cy, cz], best_sd) {
                        (best_sd, best_n) = (sd, Some(n));
                    }
                    let Some(mut n) = best_n.filter(|_| !separated) else {
                        continue;
                    };
                    let pen = radius - best_sd;
                    if pen > deepest {
                        if let Some(f) = sh.frame.as_ref().filter(|f| f.r.is_some()) {
                            n = f.to_world_dir(n[0], n[1], n[2]);
                        }
                        deepest = pen;
                        push = Some((pen, n, i));
                    }
                }
            }
            let Some((mut pen, mut n, mut i)) = push else {
                break;
            };
            // Against the side of a solid by the player's own going.
            if let Some(up) = step.filter(|_| {
                n[1] < PM_GROUND_NORMAL
                    && n[1] >= -0.3
                    && rd(self.velocity.x) * n[0] + rd(self.velocity.z) * n[2] < 0.0
            }) {
                match self.step_onto(shapes, i, offsets, radius, up) {
                    Side::Wall => {}
                    Side::Up(y) => {
                        self.pos.y = y;
                        step = None;
                        continue;
                    }
                    Side::Beside(deep, normal, j) => (pen, n, i) = (deep, normal, j),
                }
            }
            let (p, h) = ([n[0] * pen, n[1] * pen, n[2] * pen], shapes[i].handle);
            self.pos.x = st(rd(self.pos.x) + p[0]);
            self.pos.y = st(rd(self.pos.y) + p[1]);
            self.pos.z = st(rd(self.pos.z) + p[2]);
            if n[1] >= PM_GROUND_NORMAL {
                if is_ball(h) {
                    // A physics ball is round all over: nowhere on top of
                    // it to stand. The player slides along it, off it.
                    ball_normals.push(n);
                } else if ground_normal.map_or(true, |g| n[1] > g[1]) {
                    ground_normal = Some(n);
                    ground_brush = Some(h);
                }
            } else if n[1] < -0.3 {
                hit_ceiling = true;
            } else {
                wall_normal = Some(n);
            }
        }

        if ground_normal.is_some() {
            if self.velocity.y < 0.0 {
                self.velocity.y = 0.0;
            }
            self.on_ground = true;
            self.ground_object = ground_brush.map(ground_of);
        }
        if hit_ceiling && self.velocity.y > 0.0 {
            self.velocity.y = 0.0;
        }
        if let Some(w) = wall_normal {
            let vn = rd(self.velocity.x) * w[0] + rd(self.velocity.z) * w[2];
            if vn < 0.0 {
                self.velocity.x = st(rd(self.velocity.x) - w[0] * vn);
                self.velocity.z = st(rd(self.velocity.z) - w[2] * vn);
            }
        }
        for [nx, ny, nz] in ball_normals {
            // Off the top of a ball: whatever heads into it, falling
            // included, goes along its surface instead.
            let vn = rd(self.velocity.x) * nx + rd(self.velocity.y) * ny + rd(self.velocity.z) * nz;
            if vn < 0.0 {
                self.velocity.x = st(rd(self.velocity.x) - nx * vn);
                self.velocity.y = st(rd(self.velocity.y) - ny * vn);
                self.velocity.z = st(rd(self.velocity.z) - nz * vn);
            }
        }
        false
    }

    fn find_aabb_support(&self, aabb: &[Collider]) -> Option<Handle> {
        let half = self.half;
        let feet_y = rd(self.pos.y) - rd(half.y);
        let (px, pz) = (rd(self.pos.x), rd(self.pos.z));
        for c in aabb {
            let b = &c.aabb;
            if (feet_y - b[4]).abs() > 0.25 {
                continue;
            }
            if px + rd(half.x) > b[0]
                && px - rd(half.x) < b[3]
                && pz + rd(half.z) > b[2]
                && pz - rd(half.z) < b[5]
            {
                return Some(c.handle);
            }
        }
        None
    }

    fn find_convex_support(
        &self,
        shapes: &mut [ShapeEntry<'_>],
        offsets: &[[f64; 3]; 3],
        radius: f64,
    ) -> Option<(Handle, [f64; 3])> {
        for i in 0..shapes.len() {
            let sh = shapes[i].shape;
            if sh.planes.is_empty() || is_ball(shapes[i].handle) {
                // A physics ball holds nobody up: they slide off it.
                continue;
            }
            let (px, py, pz) = self.shape_point(sh);
            let local = Self::turned_offsets(&mut shapes[i], offsets);
            let o = local[0];
            let (cx, cy, cz) = (px + o[0], py + o[1], pz + o[2]);
            if Self::beside(sh, [cx, cy, cz], radius + 0.25) {
                continue;
            }
            let mut best_sd = -1e30;
            let mut normal: Option<[f64; 3]> = None;
            let mut normal_y = -1.0;
            for p in &sh.planes {
                let sd = p[0] * cx + p[1] * cy + p[2] * cz - p[3];
                if sd > best_sd {
                    best_sd = sd;
                    let n = match sh.frame.as_ref().filter(|f| f.r.is_some()) {
                        Some(f) => f.to_world_dir(p[0], p[1], p[2]),
                        None => [p[0], p[1], p[2]],
                    };
                    normal = Some(n);
                    normal_y = n[1];
                }
            }
            if (best_sd - radius).abs() <= 0.25
                && best_sd <= radius + 0.25
                && normal_y >= PM_GROUND_NORMAL
            {
                return normal.map(|n| (shapes[i].handle, n));
            }
        }
        None
    }

    /// `_apply_final_ground_state`: grounded only while velocity is not
    /// leaving the support, measured along its normal.
    fn apply_final_ground_state(
        &mut self,
        models: &[&MeshProxy],
        shapes: &mut [ShapeEntry<'_>],
        aabb: &[Collider],
        offsets: &[[f64; 3]; 3],
        radius: f64,
        terrain: Option<&dyn Terrain>,
    ) {
        self.on_ground = false;
        self.ground_object = None;
        let mut support: Option<(Ground, [f64; 3])> = None;
        if let Some((h, n)) = self.find_model_mesh_support(models, shapes, aabb, offsets, radius) {
            support = Some((ground_of(h), n));
        }
        if support.is_none() {
            if let Some(h) = self.find_aabb_support(aabb) {
                support = Some((ground_of(h), [0.0, 1.0, 0.0]));
            }
        }
        if support.is_none() {
            if let Some((h, n)) = self.find_convex_support(shapes, offsets, radius) {
                support = Some((ground_of(h), n));
            }
        }
        if support.is_none() {
            if let Some(t) = terrain.filter(|t| t.is_solid()) {
                let (x, z) = (rd(self.pos.x), rd(self.pos.z));
                if let Some(h) = t.height_at(x, z) {
                    if ((rd(self.pos.y) - rd(self.half.y)) - h).abs() <= 0.25 {
                        let step = 1.0;
                        let n = match (
                            t.height_at(x - step, z),
                            t.height_at(x + step, z),
                            t.height_at(x, z - step),
                            t.height_at(x, z + step),
                        ) {
                            (Some(l), Some(r), Some(b), Some(f)) => {
                                let nx = (l - r) / (2.0 * step);
                                let nz = (b - f) / (2.0 * step);
                                let len = (nx * nx + 1.0 + nz * nz).sqrt();
                                [nx / len, 1.0 / len, nz / len]
                            }
                            _ => [0.0, 1.0, 0.0],
                        };
                        support = Some((Ground::Terrain, n));
                    }
                }
            }
        }
        let Some((ground, n)) = support else { return };
        let normal_speed =
            rd(self.velocity.x) * n[0] + rd(self.velocity.y) * n[1] + rd(self.velocity.z) * n[2];
        if normal_speed > 1e-3 {
            return;
        }
        if normal_speed < 0.0 {
            self.velocity.x = st(rd(self.velocity.x) - n[0] * normal_speed);
            self.velocity.y = st(rd(self.velocity.y) - n[1] * normal_speed);
            self.velocity.z = st(rd(self.velocity.z) - n[2] * normal_speed);
        }
        self.on_ground = true;
        self.ground_object = Some(ground);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Axis {
    X = 0,
    Y = 1,
    Z = 2,
}

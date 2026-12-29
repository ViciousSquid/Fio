//! The player's gravity frame (`engine/gravity_frame.py`): the world as the
//! player stands in it.
//!
//! Inside a gravity volume down is one of the six world axes. The player's
//! passes ([`crate::player`]) are written for down being -y; a tick inside a
//! volume runs those same passes in a *local frame* whose -y is that
//! volume's down, and the results are carried back out. The map between the
//! two is a quarter-turn rotation (a signed permutation of the axes), so it
//! is exact: no float is rounded by it.
//!
//! `G` ([`GravityFrame::m`], row by row) takes a local vector into world
//! space; its transpose takes it back. Its columns (local x, y, z) are:
//!
//! | down  | columns        |
//! |-------|----------------|
//! | up    | +X, -Y, -Z     |
//! | north | +X, -Z, +Y     |
//! | south | +X, +Z, -Y     |
//! | east  | +Y, -X, +Z     |
//! | west  | +Y, +X, -Z     |
//!
//! The world (down = -y) has no frame: [`frame_for`] answers `None` and the
//! player takes exactly the path it always did.
//!
//! What the player collides with is handed to the passes in the local
//! frame ([`localise`]): a box as a box of its world bounds turned, a convex
//! shape with its frame composed with this one, a curve's mesh turned. The
//! copies keep the world brush's handle, so `ground_object` names the real
//! brush. Turned shapes and meshes are kept per frame against the world
//! shape they were made from ([`FrameCache`]): a static brush is turned
//! once, a mover again only when it moves.

use fio_math::det;
use std::sync::Arc;

use fio_geometry::placement::Frame;
use fio_math::Vec3;
use fio_world::fasthash::FastMap as HashMap;
use fio_world::Handle;

use crate::gravity_volumes::GravityState;
use crate::grid::{Collider, Shape};
use crate::mesh::{MeshProxy, MeshWorld};
use crate::num::{py_hypot, rd, v3};
use crate::player::{MoveInput, Player, Scene};

/// Seconds the view takes to roll round to a new up.
pub const ROLL_TIME: f64 = 0.35;
/// Past this |cos| between forward and up, lookAt has no steady right.
const PARALLEL: f64 = 0.999;
/// Copies a frame cache keeps before it starts again.
const CACHE_LIMIT: usize = 8192;

/// One of the five turned frames.
#[derive(Clone, Copy, Debug)]
pub struct GravityFrame {
    /// 1..=5: up, north, south, east, west.
    pub id: u8,
    pub down: [f64; 3],
    pub up: [f64; 3],
    /// `G` row by row: `m[3*i + j]` is world axis i of local axis j.
    pub m: [f64; 9],
    /// `G^T` row by row.
    pub mt: [f64; 9],
}

impl PartialEq for GravityFrame {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
    }
}
impl Eq for GravityFrame {}

/// `_COLUMNS`: the down vector and the local axes' world images.
const COLUMNS: [([f64; 3], [[f64; 3]; 3]); 5] = [
    (
        [0.0, 1.0, 0.0],
        [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
    ),
    (
        [0.0, 0.0, 1.0],
        [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
    ),
    (
        [0.0, 0.0, -1.0],
        [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
    ),
    (
        [1.0, 0.0, 0.0],
        [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
    ),
    (
        [-1.0, 0.0, 0.0],
        [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
    ),
];

/// `frame_for(down)`: the frame for gravity along `down` (a unit axis), or
/// `None` for the world's own (-y) and anything that is not an axis.
pub fn frame_for(down: [f64; 3]) -> Option<GravityFrame> {
    let key = [down[0] + 0.0, down[1] + 0.0, down[2] + 0.0];
    let i = COLUMNS.iter().position(|(d, _)| *d == key)?;
    let [cx, cy, cz] = COLUMNS[i].1;
    Some(GravityFrame {
        id: i as u8 + 1,
        down: key,
        up: [-key[0], -key[1], -key[2]],
        m: [
            cx[0], cy[0], cz[0], cx[1], cy[1], cz[1], cx[2], cy[2], cz[2],
        ],
        mt: [
            cx[0], cx[1], cx[2], cy[0], cy[1], cy[2], cz[0], cz[1], cz[2],
        ],
    })
}

impl GravityFrame {
    #[inline]
    pub fn to_world(&self, x: f64, y: f64, z: f64) -> [f64; 3] {
        let m = &self.m;
        [
            m[0] * x + m[1] * y + m[2] * z,
            m[3] * x + m[4] * y + m[5] * z,
            m[6] * x + m[7] * y + m[8] * z,
        ]
    }

    #[inline]
    pub fn to_local(&self, x: f64, y: f64, z: f64) -> [f64; 3] {
        let t = &self.mt;
        [
            t[0] * x + t[1] * y + t[2] * z,
            t[3] * x + t[4] * y + t[5] * z,
            t[6] * x + t[7] * y + t[8] * z,
        ]
    }

    /// `vec_to_world(v)` (`glm.vec3` in and out).
    pub fn vec_to_world(&self, v: Vec3) -> Vec3 {
        let w = self.to_world(rd(v.x), rd(v.y), rd(v.z));
        v3(w[0], w[1], w[2])
    }

    pub fn vec_to_local(&self, v: Vec3) -> Vec3 {
        let l = self.to_local(rd(v.x), rd(v.y), rd(v.z));
        v3(l[0], l[1], l[2])
    }

    /// `box_to_world(lo, hi)`: the world box of a local box.
    pub fn box_to_world(&self, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
        let a = self.to_world(rd(lo.x), rd(lo.y), rd(lo.z));
        let b = self.to_world(rd(hi.x), rd(hi.y), rd(hi.z));
        (
            v3(pmin(a[0], b[0]), pmin(a[1], b[1]), pmin(a[2], b[2])),
            v3(pmax(a[0], b[0]), pmax(a[1], b[1]), pmax(a[2], b[2])),
        )
    }

    /// `bounds_to_local(bounds)`.
    pub fn bounds_to_local(&self, b: &[f64; 6]) -> [f64; 6] {
        let a = self.to_local(b[0], b[1], b[2]);
        let c = self.to_local(b[3], b[4], b[5]);
        [
            pmin(a[0], c[0]),
            pmin(a[1], c[1]),
            pmin(a[2], c[2]),
            pmax(a[0], c[0]),
            pmax(a[1], c[1]),
            pmax(a[2], c[2]),
        ]
    }

    /// `_box_copy(brush, bounds)`: a plain box copy of world `bounds`, as
    /// the passes read it (`brush_aabb_bounds` / `world_bounds` of the
    /// copy's `pos` and `size`).
    fn box_copy(&self, c: &Collider, bounds: &[f64; 6]) -> Collider {
        let l = self.bounds_to_local(bounds);
        let pos = [
            (l[0] + l[3]) * 0.5,
            (l[1] + l[4]) * 0.5,
            (l[2] + l[5]) * 0.5,
        ];
        let size = [l[3] - l[0], l[4] - l[1], l[5] - l[2]];
        // glm.vec3(pos) -/+ glm.vec3(size) * 0.5, in f32.
        let mut aabb = [0.0; 6];
        let mut wb = [0.0; 6];
        for k in 0..3 {
            let (p, h) = (pos[k] as f32, size[k] as f32 * 0.5f32);
            aabb[k] = (p - h) as f64;
            aabb[k + 3] = (p + h) as f64;
            let hh = size[k] * 0.5;
            wb[k] = pos[k] - hh;
            wb[k + 3] = pos[k] + hh;
        }
        Collider {
            handle: c.handle,
            aabb,
            bounds: wb,
            shape: None,
            kind: 0,
            blocks_player: c.blocks_player,
        }
    }

    /// `shape(brush, shape)`'s convex branch: its frame composed with this
    /// one, `s = A + (G^T R)^T (l - G^T P)`.
    fn compose(&self, shape: &Shape) -> Shape {
        let (authored, centre, rot) = match &shape.frame {
            None => ([0.0; 3], [0.0; 3], None),
            Some(f) => (f.a, f.p, f.r),
        };
        let t = &self.mt;
        let rows: [[f64; 3]; 3] = match rot {
            None => [[t[0], t[1], t[2]], [t[3], t[4], t[5]], [t[6], t[7], t[8]]],
            Some(r) => {
                let mut rows = [[0.0; 3]; 3];
                for (i, row) in rows.iter_mut().enumerate() {
                    for (j, e) in row.iter_mut().enumerate() {
                        *e = t[3 * i] * r[j] + t[3 * i + 1] * r[3 + j] + t[3 * i + 2] * r[6 + j];
                    }
                }
                rows
            }
        };
        let frame = Frame::new(
            authored,
            self.to_local(centre[0], centre[1], centre[2]),
            Some(rows),
        );
        Shape {
            planes: shape.planes.clone(),
            bounds: shape.bounds,
            frame: Some(frame),
            world: Default::default(),
        }
    }

    /// A model's world-space mesh turned into the frame.
    fn mesh(&self, p: &MeshProxy, cell_size: f64) -> Option<MeshProxy> {
        let tris = p
            .triangles
            .iter()
            .map(|(v, n)| {
                (
                    [
                        self.to_local(v[0][0], v[0][1], v[0][2]),
                        self.to_local(v[1][0], v[1][1], v[1][2]),
                        self.to_local(v[2][0], v[2][1], v[2][2]),
                    ],
                    self.to_local(n[0], n[1], n[2]),
                )
            })
            .collect();
        MeshProxy::new(p.source, tris, cell_size)
    }
}

/// The turned copies one player keeps (`GravityFrame._copies`, for every
/// frame): convex shapes by brush, against the world shape they were made
/// from, and curve meshes by proxy.
#[derive(Clone, Debug, Default)]
pub struct FrameCache {
    shapes: ShapeCache,
    models: ModelCache,
}

/// Turned convex shapes, by frame and brush.
#[derive(Clone, Debug, Default)]
pub struct ShapeCache {
    shapes: HashMap<(u8, Handle), (Arc<Shape>, Arc<Shape>)>,
}

/// Turned curve meshes, by frame and proxy.
#[derive(Clone, Debug, Default)]
pub struct ModelCache {
    models: HashMap<(u8, u32), Option<MeshProxy>>,
}

impl FrameCache {
    /// Make sure the turned copies of the meshes `ids` of `world` are kept.
    pub(crate) fn prepare_models(&mut self, frame: &GravityFrame, world: &MeshWorld, ids: &[u32]) {
        let models = &mut self.models.models;
        if models.len() + ids.len() >= CACHE_LIMIT {
            models.clear();
        }
        for &i in ids {
            models
                .entry((frame.id, i))
                .or_insert_with(|| frame.mesh(&world.proxies[i as usize], world.cell_size));
        }
    }

    pub(crate) fn split(&mut self) -> (&mut ShapeCache, &ModelCache) {
        (&mut self.shapes, &self.models)
    }
}

impl ShapeCache {
    /// A collider of the gather in `frame` (`box` / `shape`).
    pub(crate) fn localise_collider(&mut self, frame: &GravityFrame, c: &Collider) -> Collider {
        let Some(world) = &c.shape else {
            return frame.box_copy(c, &c.aabb);
        };
        let mut copy = frame.box_copy(c, &c.bounds);
        let key = (frame.id, c.handle);
        if let Some((w, local)) = self.shapes.get(&key) {
            if Arc::ptr_eq(w, world) {
                copy.shape = Some(local.clone());
                return copy;
            }
        }
        if self.shapes.len() >= CACHE_LIMIT {
            self.shapes.clear();
        }
        let local = Arc::new(frame.compose(world));
        self.shapes.insert(key, (world.clone(), local.clone()));
        copy.shape = Some(local);
        copy
    }

    /// `localise(aabb, mesh)` in place.
    pub(crate) fn localise(&mut self, frame: &GravityFrame, list: &mut [Collider]) {
        for c in list.iter_mut() {
            *c = self.localise_collider(frame, c);
        }
    }
}

impl ModelCache {
    pub(crate) fn model(&self, frame: &GravityFrame, i: u32) -> Option<&MeshProxy> {
        self.models.get(&(frame.id, i)).and_then(Option::as_ref)
    }
}

#[inline]
fn pmin(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

#[inline]
fn pmax(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// `world_up_of(frame)`.
pub fn world_up_of(frame: Option<&GravityFrame>) -> [f64; 3] {
    frame.map_or([0.0, 1.0, 0.0], |f| f.up)
}

/// `view_vectors(angle, pitch, frame)`: `(forward, up)` world unit vectors
/// of a view in `frame`'s local space.
pub fn view_vectors(angle: f64, pitch: f64, frame: Option<&GravityFrame>) -> ([f64; 3], [f64; 3]) {
    let cp = det::cos(pitch);
    let fwd = [det::sin(angle) * cp, det::sin(pitch), det::cos(angle) * cp];
    match frame {
        None => (fwd, [0.0, 1.0, 0.0]),
        Some(f) => (f.to_world(fwd[0], fwd[1], fwd[2]), f.up),
    }
}

/// `angles_of(direction, frame)`: `(angle, pitch)` of a world direction
/// seen from `frame` (`angle` is `None` looking straight up or down).
pub fn angles_of(direction: [f64; 3], frame: Option<&GravityFrame>) -> Option<(Option<f64>, f64)> {
    let [mut x, mut y, mut z] = direction;
    if let Some(f) = frame {
        [x, y, z] = f.to_local(x, y, z);
    }
    let length = (x * x + y * y + z * z).sqrt();
    if length <= 1e-9 {
        return None;
    }
    (x, y, z) = (x / length, y / length, z / length);
    let pitch = det::asin((-1.0f64).max(1.0f64.min(y)));
    let flat = py_hypot(x, z);
    let angle = if flat > 1e-6 {
        Some(det::atan2(x, z))
    } else {
        None
    };
    Some((angle, pitch))
}

/// `_rotate_towards(start, target, forward, t)`.
pub fn rotate_towards(start: [f64; 3], target: [f64; 3], forward: [f64; 3], t: f64) -> [f64; 3] {
    let [sx, sy, sz] = start;
    let [tx, ty, tz] = target;
    let dot = (-1.0f64).max(1.0f64.min(sx * tx + sy * ty + sz * tz));
    let angle = det::acos(dot);
    if angle < 1e-6 {
        return target;
    }
    let (mut kx, mut ky, mut kz) = (sy * tz - sz * ty, sz * tx - sx * tz, sx * ty - sy * tx);
    let mut k = (kx * kx + ky * ky + kz * kz).sqrt();
    if k < 1e-6 {
        let [fx, fy, fz] = forward;
        let along = fx * sx + fy * sy + fz * sz;
        (kx, ky, kz) = (fx - sx * along, fy - sy * along, fz - sz * along);
        k = (kx * kx + ky * ky + kz * kz).sqrt();
        if k < 1e-6 {
            (kx, ky, kz) = if sx.abs() < 0.9 {
                (1.0, 0.0, 0.0)
            } else {
                (0.0, 0.0, 1.0)
            };
            k = 1.0;
        }
    }
    (kx, ky, kz) = (kx / k, ky / k, kz / k);
    let a = angle * t;
    let (c, s) = (det::cos(a), det::sin(a));
    let kv = kx * sx + ky * sy + kz * sz;
    let (cx, cy, cz) = (ky * sz - kz * sy, kz * sx - kx * sz, kx * sy - ky * sx);
    [
        sx * c + cx * s + kx * kv * (1.0 - c),
        sy * c + cy * s + ky * kv * (1.0 - c),
        sz * c + cz * s + kz * kv * (1.0 - c),
    ]
}

/// `advance_roll(player, delta)`: ease the displayed up toward the frame's;
/// back at the world's, `view_up` is `None` again.
pub fn advance_roll(player: &mut Player, delta: f64) {
    let Some((start, t)) = player.gravity_roll else {
        return;
    };
    let t = 1.0f64.min(t + delta / ROLL_TIME);
    let target = world_up_of(player.gravity_frame.as_ref());
    if t >= 1.0 {
        player.gravity_roll = None;
        player.view_up = player.gravity_frame.map(|_| target);
        return;
    }
    player.gravity_roll = Some((start, t));
    let eased = t * t * (3.0 - 2.0 * t);
    let forward = view_vectors(player.angle, player.pitch, player.gravity_frame.as_ref()).0;
    player.view_up = Some(rotate_towards(start, target, forward, eased));
}

/// `_hull_fits(player, frame, centre, grid, moving)`: the hull stood up in
/// `frame` with its centre at `centre` is clear of everything solid (boxes
/// by their derived bounds).
pub fn hull_fits(
    player: &Player,
    frame: Option<&GravityFrame>,
    centre: [f64; 3],
    scene: &Scene<'_>,
) -> bool {
    let half = player.half;
    let [hx, hy, hz] = match frame {
        None => [rd(half.x), rd(half.y), rd(half.z)],
        Some(f) => f.to_world(rd(half.x), rd(half.y), rd(half.z)).map(f64::abs),
    };
    let [cx, cy, cz] = centre;
    let lo = v3(cx - hx, cy - hy, cz - hz);
    let hi = v3(cx + hx, cy + hy, cz + hz);
    let clear = |c: &Collider| {
        // A mesh (a curve's, a model's) too, by its box: it blocks the
        // player, though not as one (`kind::PROXY`).
        if !c.blocks_player && c.kind & crate::grid::kind::PROXY == 0 {
            return true;
        }
        let b = &c.bounds;
        !(rd(lo.x) < b[3]
            && rd(hi.x) > b[0]
            && rd(lo.y) < b[4]
            && rd(hi.y) > b[1]
            && rd(lo.z) < b[5]
            && rd(hi.z) > b[2])
    };
    if let Some(grid) = scene.grid {
        for r in grid.get_potential_colliders(lo, hi) {
            if !clear(&grid.collider(r)) {
                return false;
            }
        }
        // (The movers that meet the box are filed in its cells.)
        let fits = Player::unfiled_moving(scene, grid).iter().all(clear);
        debug_assert!(
            !fits || fio_prof::tally::aside(|| Player::all_moving(scene).iter().all(clear)),
            "a mover met the hull that is not filed there"
        );
        return fits;
    }
    Player::all_moving(scene).iter().all(clear)
}

/// `_try_reorient(player, frame, grid, moving)`: stand the player up in
/// `frame` if there is room (where it is, or a little toward the new floor
/// or away from it); keeps where it looks and eases the view's roll.
pub fn try_reorient(player: &mut Player, frame: Option<GravityFrame>, scene: &Scene<'_>) -> bool {
    let half = player.half;
    let reach = 0.0f64.max(rd(half.y) - rd(half.x).min(rd(half.z))) + 1.0;
    let down = frame.map_or([0.0, -1.0, 0.0], |f| f.down);
    let (px, py, pz) = (rd(player.pos.x), rd(player.pos.y), rd(player.pos.z));
    let mut found = None;
    for along in [0.0, reach, -reach, 2.0 * reach, -2.0 * reach] {
        let centre = [
            px + down[0] * along,
            py + down[1] * along,
            pz + down[2] * along,
        ];
        if hull_fits(player, frame.as_ref(), centre, scene) {
            found = Some(centre);
            break;
        }
    }
    let Some(centre) = found else { return false };
    let old = player.gravity_frame;
    let (forward, old_up) = view_vectors(player.angle, player.pitch, old.as_ref());
    let shown = player.view_up.unwrap_or(old_up);
    if let Some((angle, pitch)) = angles_of(forward, frame.as_ref()) {
        if let Some(a) = angle {
            player.angle = a;
        }
        player.pitch = (-1.5f64).max(1.5f64.min(pitch));
    }
    player.pos = v3(centre[0], centre[1], centre[2]);
    player.gravity_frame = frame;
    player.on_ground = false;
    player.ground_object = None;
    player.view_up = Some(shown);
    player.gravity_roll = Some((shown, 0.0));
    true
}

/// `step_player(player, state, delta, base_gravity, update, grid, moving)`:
/// one physics tick under gravity `state` -- the frame chosen, turned to if
/// there is room, the tick run there by `update(player, frame, zero_g,
/// gravity)` and carried back to the world. Where the player cannot turn
/// (no room, or `gravity_reorient` off) the volume's pull is added to its
/// velocity in the world and it floats otherwise.
pub fn step_player(
    player: &mut Player,
    state: &GravityState,
    delta: f64,
    base_gravity: f64,
    scene: &Scene<'_>,
    update: impl FnOnce(&mut Player, Option<GravityFrame>, bool, f64),
) {
    let target = if state.volume.is_none() {
        None
    } else {
        frame_for(state.down)
    };
    let reorient = state.volume.is_none() || state.reorient;
    if target != player.gravity_frame && reorient {
        try_reorient(player, target, scene);
    }
    let frame = player.gravity_frame;
    let mut gravity = base_gravity * state.scale;
    let mut zero_g = state.zero_g();
    if frame != target {
        let pull = -gravity * delta;
        let d = state.down;
        player.velocity += v3(d[0] * pull, d[1] * pull, d[2] * pull);
        gravity = 0.0;
        zero_g = true;
    }
    advance_roll(player, delta);
    let Some(f) = frame else {
        update(player, None, zero_g, gravity);
        return;
    };
    player.pos = f.vec_to_local(player.pos);
    player.velocity = f.vec_to_local(player.velocity);
    // A kinematic tick (physics off) writes no push; whatever is there is
    // already the world's.
    let pushes = player.physics_enabled;
    update(player, Some(f), zero_g, gravity);
    player.pos = f.vec_to_world(player.pos);
    player.velocity = f.vec_to_world(player.velocity);
    if pushes {
        player.push_velocity = f.vec_to_world(player.push_velocity);
    }
    player.leave_void();
}

/// [`step_player`] with `Player::update_with` as the tick (what
/// `LogicPlayer._update_in_gravity` hands it).
pub fn step_player_with(
    player: &mut Player,
    state: &GravityState,
    delta: f64,
    base_gravity: f64,
    input: MoveInput,
    scene: &Scene<'_>,
    ex: &crate::player::Extras<'_>,
) {
    step_player(
        player,
        state,
        delta,
        base_gravity,
        scene,
        |p, frame, zero_g, gravity| {
            let scene = Scene {
                gravity: Some(gravity),
                zero_g,
                ..*scene
            };
            let ex = crate::player::Extras { frame, ..*ex };
            p.update_with(delta, input, &scene, &ex);
        },
    );
}

/// `view_basis(player)`: `(eye, forward, up)` as `glm.vec3`s in world
/// space, for the player's view in its gravity frame (the roll easing in).
pub fn view_basis(player: &Player) -> (Vec3, Vec3, Vec3) {
    view_basis_looking(player, player.angle, player.pitch)
}

/// [`view_basis`] with the view turned to `angle` and `pitch` (a renderer
/// showing mouse look the next tick takes up).
pub fn view_basis_looking(player: &Player, angle: f64, pitch: f64) -> (Vec3, Vec3, Vec3) {
    let frame = player.gravity_frame;
    let (forward, mut up) = view_vectors(angle, pitch, frame.as_ref());
    if let Some(shown) = player.view_up {
        up = shown;
    }
    let h = player.view_height();
    let eye = v3(
        rd(player.pos.x) + up[0] * h,
        rd(player.pos.y) + up[1] * h,
        rd(player.pos.z) + up[2] * h,
    );
    if player.view_up.is_some() {
        up = look_up(forward, up, world_up_of(frame.as_ref()));
    }
    (
        eye,
        v3(forward[0], forward[1], forward[2]),
        v3(up[0], up[1], up[2]),
    )
}

/// `_look_up(forward, up, goal)`.
fn look_up(forward: [f64; 3], up: [f64; 3], goal: [f64; 3]) -> [f64; 3] {
    let [fx, fy, fz] = forward;
    if (fx * up[0] + fy * up[1] + fz * up[2]).abs() <= PARALLEL {
        return up;
    }
    if (fx * goal[0] + fy * goal[1] + fz * goal[2]).abs() <= PARALLEL {
        return goal;
    }
    if fy.abs() > 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// `flat_forward(player)`: the way the player faces along its floor.
pub fn flat_forward(player: &Player) -> [f64; 3] {
    let a = player.angle;
    match &player.gravity_frame {
        None => [det::sin(a), 0.0, det::cos(a)],
        Some(f) => f.to_world(det::sin(a), 0.0, det::cos(a)),
    }
}

/// Whether the player is on the framed path's view (a frame, or a roll
/// still easing): its view is then [`view_basis`]'s.
pub fn has_view_basis(player: &Player) -> bool {
    player.gravity_frame.is_some() || player.view_up.is_some()
}

/// `carry_view_through(player, map_direction, state, grid, moving)`: the
/// player came out of a portal; its view carried through whole (where it
/// looks and which way its head is) and its frame turned to the gravity it
/// came out into, if there is room.
pub fn carry_view_through(
    player: &mut Player,
    map_direction: impl Fn([f64; 3]) -> [f64; 3],
    state: &GravityState,
    scene: &Scene<'_>,
) -> Option<GravityFrame> {
    let old = player.gravity_frame;
    let (forward, mut up) = view_vectors(player.angle, player.pitch, old.as_ref());
    if let Some(v) = player.view_up {
        up = v;
    }
    let forward = map_direction(forward);
    let up = map_direction(up);
    let target = if state.volume.is_none() {
        None
    } else {
        frame_for(state.down)
    };
    let mut frame = old;
    if target != old && (state.volume.is_none() || state.reorient) {
        let c = [rd(player.pos.x), rd(player.pos.y), rd(player.pos.z)];
        if hull_fits(player, target.as_ref(), c, scene) {
            frame = target;
        }
    }
    player.gravity_frame = frame;
    if let Some((angle, pitch)) = angles_of(forward, frame.as_ref()) {
        if let Some(a) = angle {
            player.angle = a;
        }
        player.pitch = (-1.5f64).max(1.5f64.min(pitch));
    }
    let goal = world_up_of(frame.as_ref());
    if up[0] * goal[0] + up[1] * goal[1] + up[2] * goal[2] > 0.9999 {
        player.view_up = frame.map(|_| goal);
        player.gravity_roll = None;
    } else {
        player.view_up = Some(up);
        player.gravity_roll = Some((up, 0.0));
    }
    frame
}

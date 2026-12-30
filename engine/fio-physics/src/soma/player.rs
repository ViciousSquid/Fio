//! Soma meets the player: the bodies near the player handed to its
//! collision, the player pushing light bodies, light bodies put out of the
//! player, riding the body stood on, and heavy bodies shoving, pinning and
//! crushing the player.
//!
//! Python reference: `engine/physics/soma.py::Soma` -- `_set_player_axes`,
//! `_player_box`, `_overlap_player` / `_overlap_player_small`, `_publish`,
//! `_proxy_transform`, `_transform`, `player_colliders`, `_player_push`,
//! `_player_after`, `_pinned`, `_heavy_to_player`, `_player_clear`,
//! `_into_world`, `_pass_along`, `_move_player`, `_player_in_wall`, and the
//! helpers they use: `_rows_in_box` / `_world_boxes`, `_apply`,
//! `_topple_index`, `ball_planes` (`_BALL_FACES`, `_BALL_FACE_SCALE`).
//!
//! # Where the glue calls them (Python's order)
//!
//! * The player's tick, before Soma's: [`Soma::player_colliders`] -- the
//!   rows whose [`Proxy`] the player's collision meets this tick
//!   (`logic_player._bodies_near`); [`Soma::body_colliders`] hands them to
//!   `Player::update` as colliders ([`proxy_collider`], `Extras::bodies`),
//!   none for a player whose own physics is off. Standing on one, the
//!   player's ground is `Ground::Body(serial)`; [`Soma::ground_row`] is
//!   `_proxy_row[id(player.ground_object)]`.
//! * `Soma.step` gets no player while its physics is off (`logic_thread`).
//! * `Soma.step(delta, player)`, before the fixed steps, when there are
//!   bodies and a player: [`Soma::set_player_axes`] (Python only when the
//!   player's frame changed; it is a pure function of the frame, so every
//!   call is the same), the flags refreshed (`_refresh_flags`), then
//!   [`Soma::player_push`], then [`Soma::player_clear`].
//! * The end of each `_fixed_step(player)` that stepped bodies, after
//!   `_after_step`: [`Soma::player_after`], with the poses before the step
//!   (`_prev_position`, `_prev_orientation`).
//! * After `step`: the logic applies the damage when [`Soma::player_crushed`]
//!   is set and clears it (`logic_thread`, `rules.CRUSH_DAMAGE`).
//!
//! `ground` is the row whose proxy the player stands on (Python:
//! `_proxy_row[id(player.ground_object)]`), or `None`. `intact(row)` and
//! `writes` are [`Soma::sync`]'s: the entity writes `_sync` makes are
//! appended to `writes` at the points Python makes them. A proxy's runtime
//! transform ([`Proxy::transform`]) is what `runtime_entries` holds for it;
//! [`Soma::proxy_epoch`] counts `brush_placement.note_runtime_change()`.
//!
//! # Numerics
//!
//! Each NumPy reduction is summed in NumPy's order (measured on the
//! reference machine, AVX-512, NumPy 2.5 + OpenBLAS): `einsum` as
//! [`rigid::bodies`] documents; `a @ b` of two 3-vectors, a 3x3's
//! transpose times a vector, and `(1, 3) @ (3,)` through BLAS as
//! `fma(a2, b2, fma(a1, b1, fma(a0, b0, 0)))` ([`dot_blas`]); a C-ordered
//! `(m, 3) @ (3,)` with `m >= 2` as `fma(a2, b2, fma(a0, b0, fma(a1, b1,
//! 0)))` ([`gemv_row`]); `np.linalg.norm` of one vector as `sqrt` of
//! [`dot_blas`], of rows as [`norm_rows`]. The loops (`*_small`) are
//! Python's own, left to right, and are dispatched on the same counts
//! ([`PLAYER_VECTOR_FROM`], `rigid::pairs::OVERLAP_VECTOR_FROM`).
//!
//! # Notes
//!
//! A clipped brush made `prop_physics` with Collision Shape Mesh keeps its
//! shape ([`Soma::faces`], `proxy['geometry']`): the player meets its faces,
//! turned with it. A brush body's own pose (`body._brush`) is queued by [`Soma::publish`]
//! for the glue, which draws the brush there. A proxy is
//! recreated when its size or ballness changes, as in Python; the stale
//! one's runtime entry, which Python leaves in `runtime_entries`, is not
//! kept.

use fio_math::det;
use std::sync::Arc;

use super::{Soma, SyncWrite};
use crate::gravity_frame::GravityFrame;
use crate::grid::{aabb_of, kind, Collider, Shape, SpatialGrid};
use crate::num::{py_hypot, rd, st};
use crate::player::{body_handle, body_of, Ground, Player};
use crate::rigid::bodies::{cross, dot_c, norm_rows, radius, to_local, to_world, Bodies};
use crate::rigid::pairs::{self, PairScratch};
use crate::rigid::world::{self as rworld, WorldContacts};
use crate::rigid::{self, Mat3, Quat, CYLINDER, SPHERE};
use crate::rules::{self, py_max, py_min};
use fio_geometry::convex::ConvexGeometry;
use fio_geometry::kinds::PASS_PLAYER;
use fio_math::Vec3;

/// `PLAYER_VECTOR_FROM`: from this many bodies `_overlap_player` meets the
/// player with NumPy; below it, `_overlap_player_small`'s loop.
pub const PLAYER_VECTOR_FROM: usize = 20;
/// `FROM_ABOVE`: how nearly straight down a heavy body must meet the player
/// to come down on them rather than shove them.
pub const FROM_ABOVE: f64 = 0.7;
/// `Soma.CONTACT_SKIN`.
pub const CONTACT_SKIN: f64 = 0.03125;
/// `Soma.CRUSH_SPEED`.
pub const CRUSH_SPEED: f64 = 5.0;
/// `Soma.PUSH_REACH`.
pub const PUSH_REACH: f64 = 4.0;
/// `Soma.PUSH_LOW_SPEED`, `Soma.PUSH_HIGH_SPEED`.
pub const PUSH_LOW_SPEED: f64 = 200.0;
pub const PUSH_HIGH_SPEED: f64 = 300.0;
/// `player_colliders`' default `pad`.
pub const COLLIDER_PAD: f64 = 64.0;
/// `engine.spatial.TIER_DISTANT`.
pub const TIER_DISTANT: i8 = 2;
/// `_BALL_FACE_COS`, `_BALL_FACE_SCALE`.
pub const BALL_FACE_COS: f64 = 0.971;
pub const BALL_FACE_SCALE: f64 = 2.0 * BALL_FACE_COS / (1.0 + BALL_FACE_COS);

/// `(cx, cy, cz, ax, ay, az, degrees)`: a body's pose as a runtime
/// transform (`brush_placement`).
pub type Transform = [f64; 7];

/// `_paxes`: the player's up as an axis -- its index, its sign, and the
/// two axes across it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerAxes {
    pub up: usize,
    pub sign: f64,
    pub a: usize,
    pub b: usize,
}

impl Default for PlayerAxes {
    /// The world's: `+y`, across `x` and `z`.
    fn default() -> Self {
        PlayerAxes {
            up: 1,
            sign: 1.0,
            a: 0,
            b: 2,
        }
    }
}

/// `body.proxy`: the brush the player's collision meets for a body -- its
/// box (`size`, centred on the origin), turned and moved by `transform`, or
/// a ball (`ball`: `ball_planes`' radius key), only moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Proxy {
    /// `proxy['size']`: the body's half size doubled.
    pub size: [f64; 3],
    /// `proxy['_ball_planes'][1]`: met as a ball of this radius
    /// ([`ball_plane`]), not as its box.
    pub ball: Option<f64>,
    /// `runtime_entries[id(proxy)][1]` (`None`: not handed over yet).
    pub transform: Option<Transform>,
    /// `id(proxy)`: which proxy this is (a body's new proxy gets a new
    /// one). The player standing on it stands on `Ground::Body(serial)`.
    pub serial: u32,
}

/// The proxies' serials, and the colliders [`Soma::body_colliders`] made
/// of them, kept while their transforms hold (Python keeps a proxy's
/// collision shape per runtime transform, `_collision_entry`).
#[derive(Debug, Default)]
pub struct ProxyCache {
    /// The last serial handed out.
    serial: u32,
    /// The rows `player_colliders` found this tick.
    rows: Vec<usize>,
    /// `(serial, transform, collider)` of the proxies met lately.
    made: Vec<(u32, Transform, Collider)>,
    /// The entries of `made` this call used.
    used: Vec<bool>,
}

/// The collider the player's collision meets for a body proxy (`_gather`'s
/// view of the proxy brush: `pos` the origin, `size`, `is_mover`, its
/// `_aabb_runtime` the proxy's transform): the box where the transform puts
/// it (`constants.mover_box`: `world_box_at` widened by `turned_half` while
/// turned, the AABB in GLM float32), and its solid shape -- a ball's faces
/// (`collision_shape_at`'s `_ball_planes` branch), a turned box's six planes
/// in its own frame -- or none (an unturned box: the AABB passes). With
/// `faces` (a clipped brush's shape, `proxy['geometry']`) and no ball, its
/// faces, turned with it.
pub fn proxy_collider(p: &Proxy, faces: Option<&ConvexGeometry>, t: &Transform) -> Collider {
    use fio_geometry::placement::{rotation_matrix, turned_half, Frame};
    let faces = faces.filter(|f| p.ball.is_none() && f.is_valid());
    let half = match faces.map(ConvexGeometry::shape_box) {
        Some(b) => [b[3], b[4], b[5]],
        None => [p.size[0] * 0.5, p.size[1] * 0.5, p.size[2] * 0.5],
    };
    let (centre, axis, angle) = ([t[0], t[1], t[2]], [t[3], t[4], t[5]], t[6]);
    let h = if angle != 0.0 {
        turned_half(half[0], half[1], half[2], axis, angle)
    } else {
        half
    };
    let cbox = [centre[0], centre[1], centre[2], h[0], h[1], h[2]];
    let bounds = [
        centre[0] - h[0],
        centre[1] - h[1],
        centre[2] - h[2],
        centre[0] + h[0],
        centre[1] + h[1],
        centre[2] + h[2],
    ];
    let shape = match p.ball {
        Some(key) => Some(Shape {
            planes: (0..BALL_FACES.len()).map(|k| ball_plane(key, k)).collect(),
            bounds: Some(([0.0 - key; 3], [0.0 + key; 3])),
            frame: Some(Frame::new([0.0; 3], centre, None)),
            world: Default::default(),
        }),
        None if faces.is_some() => faces.map(|convex| {
            let (b, cs) = (convex.shape_box(), convex.collision_shape());
            let turn = if angle != 0.0 {
                rotation_matrix(axis, angle)
            } else {
                None
            };
            Shape {
                planes: cs.planes.clone(),
                bounds: Some((cs.bounds.0.to_array(), cs.bounds.1.to_array())),
                frame: Some(Frame::new([b[0], b[1], b[2]], centre, turn)),
                world: Default::default(),
            }
        }),
        None if angle != 0.0 => rotation_matrix(axis, angle).map(|rotation| {
            let [cx, cy, cz] = [0.0f64; 3];
            let [hx, hy, hz] = half;
            Shape {
                planes: vec![
                    [1.0, 0.0, 0.0, cx + hx],
                    [-1.0, 0.0, 0.0, -(cx - hx)],
                    [0.0, 1.0, 0.0, cy + hy],
                    [0.0, -1.0, 0.0, -(cy - hy)],
                    [0.0, 0.0, 1.0, cz + hz],
                    [0.0, 0.0, -1.0, -(cz - hz)],
                ],
                bounds: Some(([cx - hx, cy - hy, cz - hz], [cx + hx, cy + hy, cz + hz])),
                frame: Some(Frame::new([cx, cy, cz], centre, Some(rotation))),
                world: Default::default(),
            }
        }),
        None => None,
    };
    Collider {
        handle: body_handle(p.serial, p.ball.is_some()),
        aabb: aabb_of(&cbox),
        bounds,
        shape: shape.map(Arc::new),
        // `kind_of` of a brush with `is_mover`: a mover, moving, shaped.
        // One with `geometry` also says so (the headroom test's bounds).
        kind: kind::MOVER
            | kind::MOVING
            | kind::MOVER_KEY
            | kind::SHAPED
            | if faces.is_some() { kind::GEOMETRY } else { 0 },
        // `_blocks_player`: a solid, enabled, non-trigger box.
        blocks_player: true,
    }
}

/// `ball_planes(radius)[1]`: the key a ball's planes are shared by,
/// `round(radius, 4)` (Python's correctly rounded decimal rounding).
pub fn ball_key(radius: f64) -> f64 {
    use std::io::Write;
    let mut buf = [0u8; 400];
    let mut cur: &mut [u8] = &mut buf;
    if write!(cur, "{radius:.4}").is_err() {
        return radius;
    }
    let len = 400 - cur.len();
    std::str::from_utf8(&buf[..len])
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(radius)
}

/// `ball_planes(key)[0][k]`: face `k` (of [`BALL_FACES`]) of the solid the
/// player meets for a ball, `(nx, ny, nz, d)`, centred on the origin.
pub fn ball_plane(key: f64, k: usize) -> [f64; 4] {
    let [x, y, z] = BALL_FACES[k];
    [x, y, z, key * BALL_FACE_SCALE]
}

/// `fma(a2, b2, fma(a1, b1, fma(a0, b0, 0)))`: BLAS `ddot` of two
/// 3-vectors, as NumPy's `a @ b` (and `M.T @ v`, `(1, 3) @ (3,)`, and
/// `np.linalg.norm(v)` squared) sums them on the reference machine.
#[inline]
pub fn dot_blas(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[2].mul_add(b[2], a[1].mul_add(b[1], a[0].mul_add(b[0], 0.0)))
}

/// One row of a C-ordered `(m, 3) @ (3,)` with `m >= 2` (and `R @ v` of a
/// C-ordered 3x3): OpenBLAS's `dgemv` order on the reference machine.
#[inline]
pub fn gemv_row(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[2].mul_add(b[2], a[0].mul_add(b[0], a[1].mul_add(b[1], 0.0)))
}

#[inline]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn mul(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
fn neg(a: [f64; 3]) -> [f64; 3] {
    [-a[0], -a[1], -a[2]]
}

#[inline]
fn abs_max(a: [f64; 3]) -> f64 {
    a[0].abs().max(a[1].abs()).max(a[2].abs())
}

/// `_world_boxes()` for one row, as NumPy computes it: a box's half size
/// `einsum('nij,nj->ni', |R|, half)`, a cylinder's from its rims, a
/// sphere's its radius.
pub fn world_box(b: &Bodies, i: usize) -> ([f64; 3], [f64; 3]) {
    let r = rigid::qmat(b.orientation[i]);
    let h = b.half[i];
    let e = match b.kind[i] {
        CYLINDER => std::array::from_fn(|k| {
            let axis = r[k][1];
            axis.abs() * h[1] + 0.0f64.max(1.0 - axis * axis).sqrt() * h[0]
        }),
        SPHERE => [h[0]; 3],
        _ => std::array::from_fn(|k| dot_c([r[k][0].abs(), r[k][1].abs(), r[k][2].abs()], h)),
    };
    let p = b.position[i];
    (sub(p, e), add(p, e))
}

/// Buffers of `_overlap_player`.
#[derive(Debug, Default)]
pub struct OverlapScratch {
    rot: Vec<Mat3>,
    box_rows: Vec<usize>,
    box_out: Vec<([f64; 3], f64)>,
}

/// `_overlap_player(found, centre, extent, pad)` over rows `b`: per row of
/// `found`, `(normal, depth)` against the player's box (`centre`,
/// `extent`) grown by `pad`; the normal points from the body toward the
/// player. Boxes through `rigid.overlap_box`; a ball as the player's
/// capsule meets it. `out` is cleared.
#[allow(clippy::too_many_arguments)]
pub fn overlap_player(
    b: &Bodies,
    axes: PlayerAxes,
    found: &[usize],
    centre: [f64; 3],
    extent: [f64; 3],
    pad: [f64; 3],
    s: &mut OverlapScratch,
    out: &mut Vec<([f64; 3], f64)>,
) {
    out.clear();
    out.resize(found.len(), ([0.0; 3], 0.0));
    s.box_rows.clear();
    s.box_rows
        .extend(found.iter().copied().filter(|&i| b.kind[i] != SPHERE));
    if !s.box_rows.is_empty() {
        if s.rot.len() < b.len() {
            s.rot.resize(b.len(), [[0.0; 3]; 3]);
        }
        for &i in &s.box_rows {
            s.rot[i] = rigid::qmat(b.orientation[i]);
        }
        let box_half = add(extent, pad);
        pairs::overlap_box(
            &b.kind,
            &b.half,
            &b.position,
            &s.rot,
            &s.box_rows,
            centre,
            box_half,
            &mut s.box_out,
        );
        let mut next = 0;
        for (k, &i) in found.iter().enumerate() {
            if b.kind[i] != SPHERE {
                out[k] = s.box_out[next];
                next += 1;
            }
        }
    }
    if s.box_rows.len() == found.len() {
        return;
    }
    let PlayerAxes {
        up: ui,
        a: ua,
        b: ub,
        ..
    } = axes;
    if found.len() < PLAYER_VECTOR_FROM {
        // `_overlap_player_small`: Python floats, left to right.
        let radius_ = py_min(extent[ua], extent[ub]);
        let span = py_max(extent[ui] - radius_, 0.0) + pad[ui];
        let reach = radius_ + py_max(pad[ua], pad[ub]);
        for (k, &i) in found.iter().enumerate() {
            if b.kind[i] != SPHERE {
                continue;
            }
            let a = b.position[i];
            let mut v = sub(centre, a);
            v[ui] = py_min(py_max(a[ui], centre[ui] - span), centre[ui] + span) - a[ui];
            let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            let normal = if length > 1e-9 {
                [v[0] / length, v[1] / length, v[2] / length]
            } else {
                // At the player's very centre: out the way it is on the ground.
                let flat = if v[ua].abs() + v[ub].abs() > 0.0 {
                    1.0
                } else {
                    0.0
                };
                let mut f = [0.0; 3];
                f[ui] = 1.0 - flat;
                f[ub] = flat;
                f
            };
            out[k] = (normal, radius(b.half[i]) + reach - length);
        }
    } else {
        // The NumPy path.
        let radius_ = py_min(extent[ua], extent[ub]);
        let span = py_max(extent[ui] - radius_, 0.0) + pad[ui];
        let most = py_max(pad[ua], pad[ub]);
        for (k, &i) in found.iter().enumerate() {
            if b.kind[i] != SPHERE {
                continue;
            }
            let at = b.position[i];
            let mut near = [0.0; 3];
            near[ua] = centre[ua];
            near[ub] = centre[ub];
            near[ui] = at[ui].max(centre[ui] - span).min(centre[ui] + span);
            let between = sub(near, at);
            let length = norm_rows(between);
            let flat = if between[ua].abs() + between[ub].abs() > 0.0 {
                1.0
            } else {
                0.0
            };
            let normal = if length > 1e-9 {
                let l = length.max(1e-9);
                [between[0] / l, between[1] / l, between[2] / l]
            } else {
                let mut f = [0.0; 3];
                f[ui] = 1.0 - flat;
                f[ub] = flat;
                f
            };
            out[k] = (normal, radius(b.half[i]) + radius_ + most - length);
        }
    }
}

/// A body `_player_push` may push: its row and what is worked out for it.
#[derive(Clone, Copy, Debug, Default)]
struct PushRow {
    row: usize,
    dir: [f64; 3],
    along: f64,
    arm: [f64; 3],
    need: f64,
    rot: Mat3,
}

/// The reusable buffers of the player functions (no allocation per call
/// once warm).
#[derive(Debug, Default)]
pub struct PlayerScratch {
    found: Vec<usize>,
    overlap: Vec<([f64; 3], f64)>,
    ov: OverlapScratch,
    push: Vec<PushRow>,
    asleep: Vec<usize>,
    moved: Vec<usize>,
    shift: Vec<[f64; 3]>,
    walled: Vec<bool>,
    // _into_world
    owner: Vec<usize>,
    local: Vec<[f64; 3]>,
    before: Vec<[f64; 3]>,
    after: Vec<[f64; 3]>,
    was: Vec<f64>,
    contacts: WorldContacts,
    // _pass_along
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    mine: Vec<bool>,
    light: Vec<bool>,
    everyone: Vec<bool>,
    frontier: Vec<usize>,
    rotations: Vec<Mat3>,
    pa: Vec<u32>,
    pb: Vec<u32>,
    pairs: PairScratch,
    pushed: Vec<[f64; 3]>,
    touched: Vec<bool>,
    // _player_after
    pressing: Vec<(usize, [f64; 3], f64)>,
}

/// `Soma._move_player(player, delta)`: `pos` moved by `delta`, in Python
/// floats, stored back as `glm.vec3`.
pub fn move_player(player: &mut Player, delta: [f64; 3]) {
    let p = player.pos;
    player.pos = Vec3::new(
        st(rd(p.x) + delta[0]),
        st(rd(p.y) + delta[1]),
        st(rd(p.z) + delta[2]),
    );
}

/// `_BALL_FACES`: 128 directions spread over the sphere (a Fibonacci
/// spiral), as NumPy computes them on the reference machine (its `arccos`
/// differs from libm's in the last bit for some of them, so they are
/// tabled, not computed).
pub static BALL_FACES: [[f64; 3]; 128] = [
    [0.045208304261847965, 0.9921875, -0.11627628334926335],
    [-0.1930181724004224, 0.9765625, 0.09523480832631948],
    [0.26573486325149154, 0.9609375, 0.07735698770286432],
    [-0.16933844306146292, 0.9453125, -0.27876292623889154],
    [-0.07164105709419563, 0.9296875, 0.3613152519368317],
    [0.32689361646125864, 0.9140625, -0.24006313671746757],
    [-0.43653348768112604, 0.8984375, -0.04741911773432952],
    [0.3100703328917848, 0.8828125, 0.3528434192444685],
    [0.010289959042319866, 0.8671875, -0.49787544284354635],
    [-0.3620400469186113, 0.8515625, 0.37916792193027055],
    [0.5475979471417058, 0.8359375, -0.03667402868433644],
    [-0.44658537440975626, 0.8203125, -0.357279870279656],
    [0.09130924535014122, 0.8046875, 0.5866350220173848],
    [0.3403589991660056, 0.7890625, -0.5114060253658194],
    [-0.6154098724502003, 0.7734375, 0.15187205959154645],
    [0.5726979016083169, 0.7578125, 0.31262969842479865],
    [-0.21684466362347532, 0.7421875, -0.634142024078023],
    [-0.2752352318227627, 0.7265625, 0.6295653268384624],
    [0.6429854927306586, 0.7109375, -0.2848464976643773],
    [-0.6811738990313391, 0.6953125, -0.22922182841560512],
    [0.3545911939487206, 0.6796875, 0.6420981136226542],
    [0.17559566258035023, 0.6640625, -0.7267648583804239],
    [-0.6316786718677515, 0.6484375, 0.4248657012529294],
    [0.7656645419256516, 0.6328125, 0.1153522825154841],
    [-0.494521160904667, 0.6171875, -0.6119872639698072],
    [-0.04949099612998147, 0.6015625, 0.7972911638139558],
    [0.5833561011650366, 0.5859375, -0.5624703595099725],
    [-0.8211598576906518, 0.5703125, 0.02097952480916784],
    [0.6276889668978702, 0.5546875, 0.5461944142687971],
    [-0.095041039683511, 0.5390625, -0.8368863852815549],
    [-0.5009894513222313, 0.5234375, 0.6892189443548397],
    [0.8441896860109168, 0.5078124999999999, -0.17166898053096188],
    [-0.7461731306626564, 0.4921875, -0.44830472217102535],
    [0.24983794281660274, 0.4765625000000001, 0.8428933419614358],
    [0.3887762013663958, 0.4609375000000001, -0.7977403627401998],
    [-0.8329259898180801, 0.4453125, 0.32852864841490065],
    [0.843190694306946, 0.42968750000000006, 0.3231069565607033],
    [
        -0.40673584817665814,
        0.4140624999999999,
        -0.8143206959802535,
    ],
    [-0.2520605302580668, 0.3984375000000001, 0.8818804044085411],
    [0.7872133087567416, 0.38281250000000006, -0.483476779545836],
    [-0.913256571451911, 0.3671875, -0.17645332114655893],
    [0.5577998880146381, 0.3515625, 0.7518398057595829],
    [0.09714616234904466, 0.3359375000000001, -0.9368610458518398],
    [-0.7085326619425887, 0.3203124999999999, 0.628793582429321],
    [0.9523336958114551, 0.30468750000000006, 0.01503526407633283],
    [-0.6955948361299543, 0.2890625, -0.6577162724481522],
    [0.06895733046331357, 0.27343749999999994, 0.9594148321602723],
    [0.5999014736024121, 0.25781250000000006, -0.7573974761070995],
    [-0.957946743150088, 0.24218749999999997, 0.1538936390234811],
    [0.8134600252899379, 0.22656250000000006, 0.535679214501593],
    [
        -0.2388298553807905,
        0.21093749999999992,
        -0.9478742908595742,
    ],
    [
        -0.46571344035152984,
        0.19531250000000006,
        0.8631129814918161,
    ],
    [0.9292445387423254, 0.17968749999999994, -0.3228265626637823],
    [
        -0.9057654321487023,
        0.16406249999999994,
        -0.3907332568623058,
    ],
    [0.4049589269614279, 0.14843749999999992, 0.9022053957209516],
    [0.3115244524221444, 0.13281249999999994, -0.9409109178805575],
    [-0.8670032766127175, 0.11718749999999999, 0.4843267576611494],
    [0.9681324707648337, 0.10156249999999989, 0.22892046139331595],
    [-0.560064325448335, 0.08593749999999999, -0.8239797918965318],
    [
        -0.14379285760812155,
        0.07031250000000003,
        0.9871067654740497,
    ],
    [0.7735674920975367, 0.05468749999999993, -0.6313498337005227],
    [
        -0.9976073333593232,
        0.03906249999999996,
        -0.05704147194322919,
    ],
    [0.6974144443248256, 0.023437499999999938, 0.7162847034809865],
    [
        -0.03041576832268194,
        0.007812500000000042,
        -0.9995068013180756,
    ],
    [
        -0.6527295023747208,
        -0.0078124999999999185,
        0.7575507650140678,
    ],
    [
        0.9927781289564745,
        -0.023437500000000035,
        -0.11765317785521828,
    ],
    [
        -0.8111207115105762,
        -0.039062500000000056,
        -0.5835728852956816,
    ],
    [0.20374772702420982, -0.05468750000000003, 0.97749482918132],
    [0.5095512011500518, -0.0703124999999999, -0.8575626657861742],
    [
        -0.953830168944314,
        -0.08593750000000008,
        0.28778942806401236,
    ],
    [0.8963978590925271, -0.10156249999999999, 0.4314579200896467],
    [
        -0.36889159096108887,
        -0.11718750000000008,
        -0.9220553584042265,
    ],
    [
        -0.35013482113648653,
        -0.13281250000000006,
        0.9272359175913488,
    ],
    [0.8825367482568032, -0.1484375, -0.44620084779172936],
    [
        -0.9497795177339856,
        -0.16406250000000006,
        -0.2664626874193602,
    ],
    [0.5189068466926288, -0.17968750000000003, 0.8357320663940463],
    [
        0.1813516038011803,
        -0.19531249999999994,
        -0.9638281087115533,
    ],
    [
        -0.7821857363971852,
        -0.21093750000000003,
        0.5862515201434816,
    ],
    [0.969280670134356, -0.22656249999999992, 0.09573095684074003],
    [
        -0.6475378367688179,
        -0.24218750000000008,
        -0.7225233316623829,
    ],
    [
        -0.010539241457848394,
        -0.25781249999999994,
        0.9661374846434866,
    ],
    [
        0.6574452302736351,
        -0.27343750000000006,
        -0.7021379513914603,
    ],
    [
        -0.9545009174490988,
        -0.2890624999999999,
        0.07328621754858547,
    ],
    [0.7495006745800357, -0.30468749999999994, 0.5877195471888116],
    [-0.15481951772312436, -0.3203125, -0.9345752079291046],
    [
        -0.5141744321107801,
        -0.33593749999999994,
        0.7891581903885346,
    ],
    [
        0.9066652925800134,
        -0.3515624999999999,
        -0.23315629055324397,
    ],
    [
        -0.8207319593681094,
        -0.3671875000000001,
        -0.4376898339184199,
    ],
    [
        0.30742355511110414,
        -0.38281249999999994,
        0.8711746940806994,
    ],
    [0.35918884628176967, -0.3984375, -0.8439377532143714],
    [-0.8286025284826432, -0.4140625, 0.3767891928995848],
    [
        0.8585897775725493,
        -0.42968750000000017,
        0.27962876495752415,
    ],
    [
        -0.44047091825197887,
        -0.4453124999999999,
        -0.7795397023359417,
    ],
    [-0.19999200661618743, -0.4609375, 0.8646038505485508],
    [0.7246643951077014, -0.4765625, -0.49774461127865477],
    [
        -0.8619996163400702,
        -0.4921874999999999,
        -0.12127706408600983,
    ],
    [0.5479518684708563, -0.5078125, 0.6647369514951363],
    [
        0.044489707137011364,
        -0.5234375000000001,
        -0.8509017860791062,
    ],
    [-0.6005943463345611, -0.5390625000000001, 0.5905066064361273],
    [0.8315404113738053, -0.5546875, -0.029365312803250557],
    [
        -0.6249005213954686,
        -0.5703124999999999,
        -0.5331444369994137,
    ],
    [0.09929172145399374, -0.5859375000000002, 0.8042502099125945],
    [0.4633602933413065, -0.6015625000000001, -0.6507071516038596],
    [-0.7694689762381369, -0.6171874999999998, 0.1643078952782966],
    [0.6675841948779793, -0.6328125, 0.3922750088813589],
    [-0.22345111205413268, -0.6484375, -0.727735122909099],
    [-0.3209775771657594, -0.6640624999999999, 0.6752735675639533],
    [0.6796844041131362, -0.6796875000000001, -0.2757789207846037],
    [-0.6735983936571293, -0.6953125, -0.2506107168623981],
    [0.32036610941687393, -0.7109375000000001, 0.6260458665551952],
    [0.18237205291711234, -0.7265625, -0.6624555591951418],
    [-0.5676370292144522, -0.7421875000000001, 0.3562947065398823],
    [0.6418013889249105, -0.7578125, 0.1175210279814033],
    [-0.3826324162404534, -0.7734375, -0.5053581577809371],
    [
        -0.05739581986342971,
        -0.7890624999999999,
        0.6116257768897211,
    ],
    [0.4401851164113396, -0.8046875000000001, -0.3983906256849994],
    [
        -0.5719051579291361,
        -0.8203124999999999,
        -0.0034485761989772224,
    ],
    [
        0.40244343130857385,
        -0.8359374999999999,
        0.37315918947592774,
    ],
    [
        -0.04268329984145872,
        -0.8515624999999999,
        -0.5225126261712671,
    ],
    [
        -0.30536894714875634,
        -0.8671874999999999,
        0.39336452046544595,
    ],
    [
        0.4630300220245289,
        -0.8828125000000001,
        -0.07902713804582631,
    ],
    [-0.3690663061451533, -0.8984375, -0.23790779781697374],
    [0.10292496594571943, -0.9140625, 0.39229605845435483],
    [0.17174276910788244, -0.9296875, -0.3258612796926117],
    [-0.3070437930273873, -0.9453125, 0.11003811388380322],
    [0.2551855101430911, -0.9609374999999999, 0.10714231893495905],
    [-0.09004892723462414, -0.9765625, -0.19549136629949487],
    [-0.03805444503926856, -0.9921875, 0.11881003348414332],
];

/// A player in one fixed step ([`Soma::fixed_step`]).
#[derive(Debug)]
pub struct SteppedPlayer<'a> {
    pub body: &'a mut Player,
    /// The row whose proxy the player stands on.
    pub ground: Option<usize>,
    /// The row of the heavy body that crushed them
    /// ([`Soma::player_crushed`]).
    pub crushed: Option<usize>,
}

impl Soma {
    /// `_set_player_axes(frame)`: the player stands in `frame` now (`None`:
    /// the world's): its up axis, for the passes below.
    pub fn set_player_axes(&mut self, frame: Option<&GravityFrame>) {
        self.player_axes = match frame {
            None => PlayerAxes::default(),
            Some(f) => {
                let up = f.up;
                let ui = if up[0] != 0.0 {
                    0
                } else if up[1] != 0.0 {
                    1
                } else {
                    2
                };
                let (a, b) = match ui {
                    0 => (1, 2),
                    1 => (0, 2),
                    _ => (0, 1),
                };
                PlayerAxes {
                    up: ui,
                    sign: if up[ui] > 0.0 { 1.0 } else { -1.0 },
                    a,
                    b,
                }
            }
        };
    }

    /// `_player_box(player)`: `(centre, extent)` of the player's box, its
    /// height along its up axis.
    pub fn player_box(&self, player: &Player) -> ([f64; 3], [f64; 3]) {
        let p = player.pos;
        let h = player.half;
        let mut extent = [rd(h.x), rd(h.y), rd(h.z)];
        let ui = self.player_axes.up;
        if ui != 1 {
            extent.swap(1, ui);
        }
        ([rd(p.x), rd(p.y), rd(p.z)], extent)
    }

    /// `_overlap_player(found, centre, extent, pad)` (see [`overlap_player`]).
    pub fn overlap_player(
        &mut self,
        found: &[usize],
        centre: [f64; 3],
        extent: [f64; 3],
        pad: [f64; 3],
        out: &mut Vec<([f64; 3], f64)>,
    ) {
        let mut s = std::mem::take(&mut self.player_scratch);
        overlap_player(
            &self.rows,
            self.player_axes,
            found,
            centre,
            extent,
            pad,
            &mut s.ov,
            out,
        );
        self.player_scratch = s;
    }

    /// `_transform(centre, q)`: a body's pose as a runtime transform.
    pub fn transform(centre: [f64; 3], q: Quat) -> Transform {
        let w = py_max(-1.0, py_min(1.0, q[0]));
        let s = py_max(0.0, 1.0 - w * w).sqrt();
        let angle = (2.0 * det::acos(w)).to_degrees();
        if s < 1e-6 || angle < 1e-4 {
            return [centre[0], centre[1], centre[2], 0.0, 1.0, 0.0, 0.0];
        }
        [
            centre[0],
            centre[1],
            centre[2],
            q[1] / s,
            q[2] / s,
            q[3] / s,
            angle,
        ]
    }

    /// `_proxy_transform(i)`: row `i`'s pose as its proxy is placed -- a
    /// ball only moved.
    pub fn proxy_transform(&self, i: usize) -> Transform {
        if self.rows.kind[i] == SPHERE {
            return Self::transform(self.rows.position[i], rigid::UNTURNED);
        }
        Self::transform(self.rows.position[i], self.rows.orientation[i])
    }

    /// `_publish(rows_)`: the player's collision told where the bodies
    /// `rows` are now (each proxy already handed over gets its pose), and a
    /// brush made `prop_physics` drawn where its body is: its pose as a
    /// runtime transform, queued in [`Soma::brush_poses`] for the glue.
    pub fn publish(&mut self, rows: &[usize]) {
        let mut changed = false;
        for &i in rows {
            if self.brush[i] {
                let t = Self::transform(self.rows.position[i], self.rows.orientation[i]);
                self.brush_poses.push((i, t));
            }
            if self.proxy[i].is_some_and(|p| p.transform.is_some()) {
                let t = self.proxy_transform(i);
                if let Some(p) = self.proxy[i].as_mut() {
                    p.transform = Some(t);
                }
                changed = true;
            }
        }
        if changed {
            self.proxy_epoch += 1;
        }
    }

    /// `player_colliders(player, pad=64)`: the rows of the solid, uncarried,
    /// unheld bodies near the player, into `out` (cleared); each one's
    /// [`Proxy`] (made or remade as its size or shape needs, and handed
    /// over with its pose if it was not) is what the player's collision
    /// meets: its box turned as it is, a ball as a ball, never turned.
    pub fn player_colliders(&mut self, player: &Player, out: &mut Vec<usize>) {
        out.clear();
        if self.is_empty() {
            return;
        }
        let (centre, extent) = self.player_box(player);
        let v = player.velocity;
        let speed = [rd(v.x).abs(), rd(v.y).abs(), rd(v.z).abs()];
        let reach: [f64; 3] = std::array::from_fn(|k| (extent[k] + COLLIDER_PAD) + speed[k] * 0.05);
        self.rows_in_box(sub(centre, reach), add(centre, reach), out);
        out.retain(|&i| !self.kinematic[i] && !self.held[i]);
        let mut changed = false;
        for &i in out.iter() {
            let half = self.rows.half[i];
            let ball = self.rows.kind[i] == SPHERE;
            let size = mul(half, 2.0);
            let stale = match &self.proxy[i] {
                None => true,
                Some(p) => p.size != size || p.ball.is_some() != ball,
            };
            if stale {
                self.proxy_cache.serial = self.proxy_cache.serial.wrapping_add(1);
                self.proxy[i] = Some(Proxy {
                    size,
                    ball: ball.then(|| ball_key(radius(half))),
                    transform: None,
                    serial: self.proxy_cache.serial,
                });
            }
            if self.proxy[i].is_some_and(|p| p.transform.is_none()) {
                let t = self.proxy_transform(i);
                if let Some(p) = self.proxy[i].as_mut() {
                    p.transform = Some(t);
                }
                changed = true;
            }
        }
        if changed {
            self.proxy_epoch += 1;
        }
    }

    /// `logic_player._bodies_near(player)`: [`Soma::player_colliders`]'
    /// bodies as the colliders the player's collision meets (`bodies=`),
    /// in its order, into `out` (cleared). A proxy's collider is made again
    /// only when its transform has changed.
    pub fn body_colliders(&mut self, player: &Player, out: &mut Vec<Collider>) {
        out.clear();
        let mut rows = std::mem::take(&mut self.proxy_cache.rows);
        self.player_colliders(player, &mut rows);
        let mut cache = std::mem::take(&mut self.proxy_cache);
        cache.rows = rows;
        cache.used.clear();
        cache.used.resize(cache.made.len(), false);
        for &i in &cache.rows {
            let Some(p) = self.proxy[i] else { continue };
            let Some(t) = p.transform else { continue };
            let held = cache
                .made
                .iter()
                .position(|(serial, _, _)| *serial == p.serial);
            let k = match held {
                Some(k)
                    if cache.made[k]
                        .1
                        .iter()
                        .zip(&t)
                        .all(|(a, b)| a.to_bits() == b.to_bits()) =>
                {
                    k
                }
                Some(k) => {
                    cache.made[k] = (
                        p.serial,
                        t,
                        proxy_collider(&p, self.faces[i].as_deref(), &t),
                    );
                    k
                }
                None => {
                    cache.made.push((
                        p.serial,
                        t,
                        proxy_collider(&p, self.faces[i].as_deref(), &t),
                    ));
                    cache.used.push(false);
                    cache.made.len() - 1
                }
            };
            cache.used[k] = true;
            out.push(cache.made[k].2.clone());
        }
        // Keep only what was met this time.
        let mut k = 0;
        cache.made.retain(|_| {
            k += 1;
            cache.used[k - 1]
        });
        self.proxy_cache = cache;
    }

    /// The colliders of the bodies near `player`, as [`Self::body_colliders`]
    /// has them, for who only looks: no proxy is made or handed over, nothing
    /// kept, so that the world goes on as if nobody had asked.
    pub fn colliders_seen(&self, player: &Player) -> Vec<Collider> {
        let (centre, extent) = self.player_box(player);
        let v = player.velocity;
        let speed = [rd(v.x).abs(), rd(v.y).abs(), rd(v.z).abs()];
        let reach: [f64; 3] = std::array::from_fn(|k| extent[k] + COLLIDER_PAD + speed[k] * 0.05);
        let near = |i: &usize| {
            let (lo, hi) = self.kept_box(*i);
            (0..3).all(|k| lo[k] <= centre[k] + reach[k] && hi[k] >= centre[k] - reach[k])
        };
        let there = |i: &usize| {
            let i = *i;
            let solid = self.solid[i] && !self.inactive[i] && self.physics_enabled[i];
            solid && !self.kinematic[i] && !self.held[i]
        };
        let rows = (0..self.len()).filter(there).filter(near);
        let seen = rows.map(|i| {
            let half = self.rows.half[i];
            let ball = self.rows.kind[i] == SPHERE;
            let p = Proxy {
                size: mul(half, 2.0),
                ball: ball.then(|| ball_key(radius(half))),
                transform: None,
                serial: self.proxy[i].map_or(u32::MAX - i as u32, |p| p.serial),
            };
            proxy_collider(&p, self.faces[i].as_deref(), &self.proxy_transform(i))
        });
        seen.collect()
    }

    /// `_proxy_row[id(player.ground_object)]`: the row of the body whose
    /// proxy the player stands on, if it stands on one.
    pub fn ground_row(&self, ground: Option<Ground>) -> Option<usize> {
        let serial = match ground? {
            Ground::Body(serial) => serial,
            Ground::Brush(h) => body_of(h)?,
            Ground::Terrain => return None,
        };
        self.proxy
            .iter()
            .position(|p| p.is_some_and(|p| p.serial == serial))
    }

    /// `_apply(rows_, impulse, point)` for one body of a batch: velocity by
    /// `impulse / mass`, spin by its turn about the centre met at `point`.
    /// Returns whether it was asleep (the caller wakes what rests on the
    /// batch's sleepers together, as Python does).
    fn apply_one(&mut self, i: usize, impulse: [f64; 3], point: [f64; 3]) -> bool {
        let b = &mut self.rows;
        b.velocity[i] = add(b.velocity[i], mul(impulse, b.inv_mass[i]));
        let arm = sub(point, b.position[i]);
        let turn = cross(arm, impulse);
        let r = rigid::qmat(b.orientation[i]);
        let l = to_local(&r, turn);
        let m = b.inv_moments[i];
        let d = to_world(&r, [l[0] * m[0], l[1] * m[1], l[2] * m[2]]);
        b.spin[i] = add(b.spin[i], d);
        let asleep = !b.awake[i];
        b.awake[i] = true;
        b.still[i] = 0.0;
        self.quiet[i] = false;
        asleep
    }

    /// `_player_push(player)`: the player walks into the light bodies in
    /// front of it, each pushed toward the speed momentum gives it, at the
    /// point the player meets it (a ball away from where it was touched);
    /// run into, one that topples goes over.
    pub fn player_push(&mut self, player: &Player) {
        let mut s = std::mem::take(&mut self.player_scratch);
        self.push_with(player, &mut s);
        self.player_scratch = s;
    }

    fn push_with(&mut self, player: &Player, s: &mut PlayerScratch) {
        let axes = self.player_axes;
        let PlayerAxes {
            up: ui,
            a: ua,
            b: ub,
            ..
        } = axes;
        let pv = player.push_velocity;
        let (vx, vz) = (rd(pv[ua]), rd(pv[ub]));
        let speed = py_hypot(vx, vz);
        if !(speed > 1.0) || !speed.is_finite() {
            return;
        }
        let (centre, extent) = self.player_box(player);
        let mut d = [0.0; 3];
        d[ua] = vx / speed;
        d[ub] = vz / speed;
        let mut pad = [PUSH_REACH; 3];
        pad[ui] = -1.0;
        let reach = add(extent, pad);
        self.rows_in_box(sub(centre, reach), add(centre, reach), &mut s.found);
        s.found.retain(|&i| {
            !self.kinematic[i]
                && !self.held[i]
                && self.mass[i] < rules::HEAVY_MASS
                && self.tier[i] < TIER_DISTANT
        });
        if s.found.is_empty() {
            return;
        }
        overlap_player(
            &self.rows,
            axes,
            &s.found,
            centre,
            extent,
            pad,
            &mut s.ov,
            &mut s.overlap,
        );
        let b = &self.rows;
        let balls = s.found.iter().filter(|&&i| b.kind[i] == SPHERE).count();
        let mut wish = [0.0; 3];
        wish[ua] = vx;
        wish[ub] = vz;
        s.push.clear();
        for (k, &i) in s.found.iter().enumerate() {
            let (normal, depth) = s.overlap[k];
            let (mut dir, mut along) = (d, speed);
            if b.kind[i] == SPHERE {
                // Away from where the player touched it, by the player's
                // speed that way; under the feet or over the head, not
                // walked into.
                let mut across = [1.0; 3];
                across[ui] = 0.0;
                let flat = [
                    -normal[0] * across[0],
                    -normal[1] * across[1],
                    -normal[2] * across[2],
                ];
                let length = norm_rows(flat).max(1e-9);
                dir = [flat[0] / length, flat[1] / length, flat[2] / length];
                along = if balls == 1 {
                    dot_blas(dir, wish)
                } else {
                    gemv_row(dir, wish)
                };
                if !(normal[ui].abs() < 0.7) {
                    along = 0.0;
                }
            }
            let ahead = dot_c(sub(b.position[i], centre), dir) > 0.0;
            if !(depth > 0.0 && ahead && along > 1.0) {
                continue;
            }
            s.push.push(PushRow {
                row: i,
                dir,
                along,
                ..Default::default()
            });
        }
        if s.push.is_empty() {
            return;
        }
        let lift = py_min(
            1.0,
            py_max(
                0.0,
                (speed - PUSH_LOW_SPEED) / (PUSH_HIGH_SPEED - PUSH_LOW_SPEED),
            ),
        );
        for p in s.push.iter_mut() {
            let i = p.row;
            let rot = rigid::qmat(b.orientation[i]);
            let com = b.position[i];
            let across = pairs::extent_np(b.kind[i], b.half[i], &rot, p.dir);
            // At its centre's height: pushed, it slides.
            let mut point = sub(com, mul(p.dir, across));
            point[ui] = com[ui];
            let arm = sub(point, com);
            let target = p.along * rules::PLAYER_MASS / (rules::PLAYER_MASS + self.mass[i]);
            let spin_v = cross(b.spin[i], arm);
            let moving = dot_c(add(b.velocity[i], spin_v), p.dir);
            p.arm = arm;
            p.need = target - moving;
            p.rot = rot;
        }
        s.push.retain(|p| p.need > 0.0);
        if s.push.is_empty() {
            return;
        }
        s.asleep.clear();
        for k in 0..s.push.len() {
            let PushRow {
                row: i,
                dir,
                arm,
                need,
                rot,
                ..
            } = s.push[k];
            self.blame[i] = true;
            self.blamer[i] = self.acting;
            let b = &self.rows;
            let l = to_local(&rot, cross(arm, dir));
            let m = b.inv_moments[i];
            let turn = to_world(&rot, [l[0] * m[0], l[1] * m[1], l[2] * m[2]]);
            let k_eff = b.inv_mass[i] + dot_c(cross(turn, arm), dir);
            let j = need / k_eff.max(1e-12);
            let point = add(b.position[i], arm);
            if self.apply_one(i, mul(dir, j), point) {
                s.asleep.push(i);
            }
        }
        if !s.asleep.is_empty() {
            self.wake_dependents(&s.asleep);
        }
        if lift >= 1.0 {
            // Run into, a barrel goes over the way the player was going.
            for k in 0..s.push.len() {
                let i = s.push[k].row;
                if self.topples[i] {
                    self.topple(i, d);
                }
            }
        }
    }

    /// `_into_world(moved, shift)`: per body of `moved`, whether moving it
    /// by its `shift` would put any of its points deeper into the world than
    /// they are; into `s.walled`.
    fn player_into_world(
        &self,
        grid: &SpatialGrid,
        moved: &[usize],
        shift: &[[f64; 3]],
        s: &mut PlayerScratch,
    ) {
        let b = &self.rows;
        s.owner.clear();
        s.before.clear();
        // `_points`' order: the boxes, then the cylinders, then the balls.
        for kind in [rigid::BOX, CYLINDER, SPHERE] {
            for (k, &i) in moved.iter().enumerate() {
                if b.kind[i] != kind {
                    continue;
                }
                let r = rigid::qmat(b.orientation[i]);
                s.local.clear();
                rworld::points(kind, b.half[i], &r, [0.0, 1.0, 0.0], &mut s.local);
                for &l in &s.local {
                    s.owner.push(k);
                    s.before.push(add(b.position[i], to_world(&r, l)));
                }
            }
        }
        s.after.clear();
        s.after.extend(
            s.before
                .iter()
                .zip(&s.owner)
                .map(|(&p, &k)| add(p, shift[k])),
        );
        rworld::world_contacts(grid, &s.before, &s.before, None, &mut s.contacts);
        s.was.clear();
        s.was.extend_from_slice(&s.contacts.depth);
        rworld::world_contacts(grid, &s.after, &s.before, None, &mut s.contacts);
        s.walled.clear();
        s.walled.resize(moved.len(), false);
        for (p, &k) in s.owner.iter().enumerate() {
            if s.contacts.depth[p] > s.was[p] + rigid::pairs::EDGE {
                s.walled[k] = true;
            }
        }
    }

    /// `_pass_along(moved)`: light bodies the bodies `s.moved` were put
    /// into are put out of them, along the ground, and so on along a row.
    /// Leaves every body moved in `s.moved`, ascending.
    fn pass_along(&mut self, s: &mut PlayerScratch) {
        let n = self.len();
        s.everyone.clear();
        s.everyone.resize(n, false);
        for &i in &s.moved {
            s.everyone[i] = true;
        }
        s.frontier.clear();
        s.frontier.extend_from_slice(&s.moved);
        s.light.clear();
        s.light.extend((0..n).map(|i| {
            self.physics_enabled[i]
                && self.solid[i]
                && !self.inactive[i]
                && !self.heavy_to_player(i)
        }));
        for _ in 0..8 {
            s.lo.clear();
            s.hi.clear();
            for i in 0..n {
                let (lo, hi) = world_box(&self.rows, i);
                s.lo.push(lo);
                s.hi.push(hi);
            }
            s.mine.clear();
            s.mine.resize(n, false);
            for &i in &s.frontier {
                s.mine[i] = true;
            }
            pairs::body_pairs(
                &s.lo,
                &s.hi,
                &s.mine,
                &s.light,
                &mut s.pairs,
                &mut s.pa,
                &mut s.pb,
            );
            if s.pa.is_empty() {
                break;
            }
            let met = s.pa.iter().chain(&s.pb).map(|&r| r as usize);
            self.rows.rotations_of(met, &mut s.rotations);
            s.pushed.clear();
            s.pushed.resize(n, [0.0; 3]);
            s.touched.clear();
            s.touched.resize(n, false);
            let b = &self.rows;
            let mut any = false;
            for (&a, &c) in s.pa.iter().zip(&s.pb) {
                let (a, c) = (a as usize, c as usize);
                let (normal, depth) = pairs::pair_axis_one::<false>(
                    b.kind[a],
                    b.half[a],
                    b.position[a],
                    &s.rotations[a],
                    b.kind[c],
                    b.half[c],
                    b.position[c],
                    &s.rotations[c],
                );
                // Beside each other, and one of them just moved into the
                // other; the one that was not goes (normal points into a).
                if !(depth > 0.0 && normal[1].abs() < 0.5 && s.mine[a] != s.mine[c]) {
                    continue;
                }
                any = true;
                let (other, sign) = if s.mine[a] { (c, -1.0) } else { (a, 1.0) };
                let mut push = mul(normal, sign * (depth + CONTACT_SKIN));
                push[1] = 0.0;
                s.pushed[other] = add(s.pushed[other], push);
                s.touched[other] = true;
            }
            if !any {
                break;
            }
            s.frontier.clear();
            for i in 0..n {
                if s.touched[i] {
                    self.rows.position[i] = add(self.rows.position[i], s.pushed[i]);
                    s.everyone[i] = true;
                    s.frontier.push(i);
                }
            }
        }
        s.moved.clear();
        s.moved.extend((0..n).filter(|&i| s.everyone[i]));
    }

    /// `_player_clear(player)`: light bodies the player's box is in are
    /// moved out of it (never into a wall), and stop closing on it -- one
    /// that bounces bounces off it; one under the feet (or over the head)
    /// is left to the player's own collision unless it is well in. What
    /// they are put into is passed along; what moved wakes, is synced and
    /// published.
    pub fn player_clear<I: FnMut(usize) -> (bool, bool)>(
        &mut self,
        grid: &SpatialGrid,
        player: &Player,
        ground: Option<usize>,
        intact: &mut I,
        writes: &mut Vec<SyncWrite>,
    ) {
        let mut s = std::mem::take(&mut self.player_scratch);
        self.clear_with(grid, player, ground, intact, writes, &mut s);
        self.player_scratch = s;
    }

    fn clear_with<I: FnMut(usize) -> (bool, bool)>(
        &mut self,
        grid: &SpatialGrid,
        player: &Player,
        ground: Option<usize>,
        intact: &mut I,
        writes: &mut Vec<SyncWrite>,
        s: &mut PlayerScratch,
    ) {
        let (centre, extent) = self.player_box(player);
        self.rows_in_box(sub(centre, extent), add(centre, extent), &mut s.found);
        s.found
            .retain(|&i| !self.heavy_to_player(i) && !self.held[i] && Some(i) != ground);
        if s.found.is_empty() {
            return;
        }
        let axes = self.player_axes;
        let ui = axes.up;
        overlap_player(
            &self.rows,
            axes,
            &s.found,
            centre,
            extent,
            [0.0; 3],
            &mut s.ov,
            &mut s.overlap,
        );
        let pv = player.velocity;
        let pv = [rd(pv.x), rd(pv.y), rd(pv.z)];
        s.moved.clear();
        s.shift.clear();
        for (k, &i) in s.found.iter().enumerate() {
            let (normal, depth) = s.overlap[k];
            if !(depth > 0.0 && (normal[ui].abs() < 0.5 || depth > 0.25)) {
                continue;
            }
            let b = &mut self.rows;
            // Closing on the player -- less however fast the player goes
            // its way -- it is stopped; one that bounces bounces off it.
            let closing = dot_c(b.velocity[i], normal);
            let away = dot_c(normal, pv);
            let away = if away > 0.0 || away.is_nan() {
                away
            } else {
                0.0
            };
            let rel = closing - away;
            let bounce = if rel > rigid::solve::BOUNCE_MIN {
                b.restitution[i] * rel
            } else {
                0.0
            };
            let stop = (if rel > 0.0 || rel.is_nan() { rel } else { 0.0 }) + bounce;
            b.velocity[i] = sub(b.velocity[i], mul(normal, stop));
            let mut shift = mul(neg(normal), depth + CONTACT_SKIN);
            if b.kind[i] == SPHERE && normal[ui].abs() < 0.5 {
                // A ball beside the player: put out along the ground, as far
                // as clears it.
                let flat = (1.0 - normal[ui] * normal[ui]).sqrt();
                shift[ui] = 0.0;
                shift = [shift[0] / flat, shift[1] / flat, shift[2] / flat];
            }
            s.moved.push(i);
            s.shift.push(shift);
        }
        if s.moved.is_empty() {
            return;
        }
        let moved = std::mem::take(&mut s.moved);
        let shift = std::mem::take(&mut s.shift);
        self.player_into_world(grid, &moved, &shift, s);
        s.moved = moved;
        s.shift = shift;
        let mut kept = 0;
        for k in 0..s.moved.len() {
            if !s.walled[k] {
                s.moved[kept] = s.moved[k];
                s.shift[kept] = s.shift[k];
                kept += 1;
            }
        }
        s.moved.truncate(kept);
        s.shift.truncate(kept);
        if s.moved.is_empty() {
            return;
        }
        for k in 0..s.moved.len() {
            let i = s.moved[k];
            self.rows.position[i] = add(self.rows.position[i], s.shift[k]);
        }
        self.pass_along(s);
        s.asleep.clear();
        for &i in &s.moved {
            if !self.rows.awake[i] {
                s.asleep.push(i);
            }
        }
        if !s.asleep.is_empty() {
            for &i in &s.asleep {
                self.rows.awake[i] = true;
                self.rows.still[i] = 0.0;
            }
            self.wake_dependents(&s.asleep);
        }
        self.sync(&s.moved, &mut *intact, writes);
        self.publish(&s.moved);
    }

    /// `_pinned(pressing)`: heavy bodies pressing the player against a wall
    /// -- `(row, flat direction toward the player, how far in)` -- each
    /// stops closing on them (nor rolls on into them) and is put back out
    /// of them, as a wall would stop it, if that puts it in no wall.
    fn pinned<I: FnMut(usize) -> (bool, bool)>(
        &mut self,
        grid: &SpatialGrid,
        intact: &mut I,
        writes: &mut Vec<SyncWrite>,
        s: &mut PlayerScratch,
    ) {
        let PlayerAxes {
            up: ui, sign: us, ..
        } = self.player_axes;
        let mut up = [0.0; 3];
        up[ui] = us;
        s.moved.clear();
        s.shift.clear();
        for k in 0..s.pressing.len() {
            let (i, flat, d) = s.pressing[k];
            let b = &mut self.rows;
            let closing = dot_blas(b.velocity[i], flat);
            if closing > 0.0 {
                b.velocity[i] = sub(b.velocity[i], mul(flat, closing));
            }
            let c = cross(up, flat);
            b.spin[i] = sub(b.spin[i], mul(c, dot_blas(b.spin[i], c)));
            s.moved.push(i);
            s.shift.push(mul(neg(flat), d + CONTACT_SKIN));
        }
        if s.moved.is_empty() {
            return;
        }
        let moved = std::mem::take(&mut s.moved);
        let shift = std::mem::take(&mut s.shift);
        self.player_into_world(grid, &moved, &shift, s);
        s.moved = moved;
        s.shift = shift;
        let mut kept = 0;
        for k in 0..s.moved.len() {
            if !s.walled[k] {
                let i = s.moved[k];
                self.rows.position[i] = add(self.rows.position[i], s.shift[k]);
                s.moved[kept] = i;
                kept += 1;
            }
        }
        s.moved.truncate(kept);
        if s.moved.is_empty() {
            return;
        }
        self.sync(&s.moved, &mut *intact, writes);
        self.publish(&s.moved);
    }

    /// `_player_after(player)`, after a step: the player rides the body it
    /// stands on (`ground`; `prev` is each row's pose before the step,
    /// `_prev_position` / `_prev_orientation`, `None` when there are none),
    /// light bodies are cleared out of it ([`Soma::player_clear`]), and a
    /// heavy body that moved into the player shoves them aside -- or, from
    /// above onto a player on the ground, or against a wall when it came
    /// fast, crushes them ([`Soma::player_crushed`]); held at a wall, it is
    /// stopped there (`_pinned`).
    #[allow(clippy::too_many_arguments)]
    pub fn player_after<I: FnMut(usize) -> (bool, bool)>(
        &mut self,
        grid: &SpatialGrid,
        player: &mut Player,
        ground: Option<usize>,
        prev: Option<(&[[f64; 3]], &[Quat])>,
        intact: &mut I,
        writes: &mut Vec<SyncWrite>,
    ) {
        let mut s = std::mem::take(&mut self.player_scratch);
        self.after_with(grid, player, ground, prev, intact, writes, &mut s);
        self.player_scratch = s;
    }

    #[allow(clippy::too_many_arguments)]
    fn after_with<I: FnMut(usize) -> (bool, bool)>(
        &mut self,
        grid: &SpatialGrid,
        player: &mut Player,
        ground: Option<usize>,
        prev: Option<(&[[f64; 3]], &[Quat])>,
        intact: &mut I,
        writes: &mut Vec<SyncWrite>,
        s: &mut PlayerScratch,
    ) {
        let PlayerAxes {
            up: ui,
            sign: us,
            a: ua,
            b: ub,
        } = self.player_axes;
        if let (Some(i), Some((prev_x, prev_q))) = (ground, prev) {
            if i < self.len() {
                // Ride it: the feet carried as its pose moved them.
                let (centre, extent) = self.player_box(player);
                let mut feet = centre;
                feet[ui] -= us * extent[ui];
                let before = rigid::qmat(prev_q[i]);
                let after = rigid::qmat(self.rows.orientation[i]);
                let x = sub(feet, prev_x[i]);
                let local: [f64; 3] = std::array::from_fn(|k| {
                    dot_blas([before[0][k], before[1][k], before[2][k]], x)
                });
                let turned: [f64; 3] = std::array::from_fn(|k| gemv_row(after[k], local));
                let carried = sub(add(self.rows.position[i], turned), feet);
                if carried.iter().all(|v| v.is_finite()) && abs_max(carried) > 1e-6 {
                    move_player(player, carried);
                }
            }
        }
        self.clear_with(grid, player, ground, intact, writes, s);
        let (centre, extent) = self.player_box(player);
        self.rows_in_box(sub(centre, extent), add(centre, extent), &mut s.found);
        s.found
            .retain(|&i| self.heavy_to_player(i) && !self.held[i]);
        if s.found.is_empty() {
            return;
        }
        overlap_player(
            &self.rows,
            self.player_axes,
            &s.found,
            centre,
            extent,
            [0.0; 3],
            &mut s.ov,
            &mut s.overlap,
        );
        if !s.overlap.iter().any(|o| o.1 > 0.25) {
            return;
        }
        let mut shove = [0.0; 3];
        s.pressing.clear();
        let grounded = player.on_ground;
        for (k, &i) in s.found.iter().enumerate() {
            let (n, d) = s.overlap[k];
            if !(d > 0.25) || ground == Some(i) {
                continue;
            }
            let v = self.rows.velocity[i];
            if us * n[ui] < -FROM_ABOVE && grounded && us * v[ui] < -CRUSH_SPEED {
                // Come down on a player who has nowhere lower to go.
                self.player_crushed = true;
                self.player_crusher = i;
                continue;
            }
            let mut flat = n;
            flat[ui] = 0.0;
            let length = dot_blas(flat, flat).sqrt();
            if length < 1e-3 {
                continue;
            }
            flat = [flat[0] / length, flat[1] / length, flat[2] / length];
            let into = d / py_max(length, 0.2);
            s.pressing.push((i, flat, into));
            let push = mul(flat, into + 0.5);
            if abs_max(push) > abs_max(shove) {
                shove = push;
            }
            let speed = dot_blas(v, flat);
            if speed > 0.0 {
                let pv = &mut player.velocity;
                for axis in [ua, ub] {
                    let now = rd(pv[axis]);
                    pv[axis] = st(now + flat[axis] * py_max(0.0, speed - now * flat[axis]));
                }
            }
            if speed > CRUSH_SPEED {
                self.crush_check = true;
                self.player_crusher = i;
            }
        }
        if abs_max(shove) > 0.0 {
            // Never into a wall: one coming fast crushes the player there;
            // one barely moving is held off by them.
            if self.player_in_wall(grid, add(centre, shove), extent) {
                if self.crush_check {
                    self.player_crushed = true;
                }
                self.pinned(grid, intact, writes, s);
            } else {
                move_player(player, shove);
            }
        }
        self.crush_check = false;
    }

    /// What `_sync` last wrote to row `row`'s entity: `(_synced_pos,
    /// _synced_turn)` (NaN: nothing yet). For savegames and differential
    /// tests.
    pub fn synced(&self, row: usize) -> ([f64; 3], [f64; 3]) {
        (self.synced_pos[row], self.synced_turn[row])
    }

    /// Set what `_sync` last wrote to row `row`'s entity (see
    /// [`Soma::synced`]).
    pub fn set_synced(&mut self, row: usize, pos: [f64; 3], turn: [f64; 3]) {
        self.synced_pos[row] = pos;
        self.synced_turn[row] = turn;
    }

    /// `_crush_check`: a heavy body came at the player faster than
    /// [`CRUSH_SPEED`] in this `_player_after` (cleared at its end).
    pub fn crush_check(&self) -> bool {
        self.crush_check
    }

    /// Set `_crush_check` (savegames, differential tests).
    pub fn set_crush_check(&mut self, on: bool) {
        self.crush_check = on;
    }

    /// `_player_in_wall(centre, extent)`: whether the player's box, short of
    /// its feet and head, is in a wall.
    pub fn player_in_wall(&self, grid: &SpatialGrid, centre: [f64; 3], extent: [f64; 3]) -> bool {
        let mut lo = sub(centre, extent);
        let mut hi = add(centre, extent);
        let ui = self.player_axes.up;
        lo[ui] += 8.0;
        hi[ui] -= 8.0;
        let mut met = false;
        grid.visit_box_pairs(&[lo], &[hi], PASS_PLAYER, |_, r| {
            let b = grid.row_bounds(r);
            met |= (0..3).all(|k| b[3 + k] > lo[k] && b[k] < hi[k]);
        });
        met
    }
}

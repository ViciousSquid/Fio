//! Rigid-body kernel: the arithmetic of Soma's bodies.
//!
//! Python reference: `engine/physics/rigid.py` (`qmul`, `qmat`, `inertia`,
//! `_extent`) and the orientation helpers of `engine/physics/soma.py`
//! (`quat_from_rotation`, `_placed_small`'s Euler angles).
//!
//! Everything is `f64` (NumPy `float64` rows), written in the Python's
//! operation order: each function gives bit-identical results to both the
//! loop and the NumPy path of its reference (they evaluate the same
//! expression per element). Functions take and return plain arrays so the
//! callers keep their struct-of-arrays columns.
//!
//! Ported: what registration, start placement and entity sync need;
//! `turn`; the bodies' rows ([`bodies`]), body-body contacts ([`pairs`]),
//! the solver and separation ([`solve`]), rest and settling ([`rest`]),
//! rolling resistance ([`roll`]), and the step over them all ([`step`]:
//! `step`, `_step_own_gravity`, `_need_near`, `_substep`). NumPy's own
//! `exp`, `arctan2` and `arcsin` kernels are in [`svml`].

use fio_math::det;
/// Shape kinds (`BOX, CYLINDER, SPHERE`).
pub const BOX: u8 = 0;
pub const CYLINDER: u8 = 1;
pub const SPHERE: u8 = 2;

/// Depth left in a contact after separation (`SLOP`).
pub const SLOP: f64 = 0.5;
/// Least spin damping (`ANGULAR_DAMPING`).
pub const ANGULAR_DAMPING: f64 = 0.6;

/// `(w, x, y, z)`.
pub type Quat = [f64; 4];
pub mod bodies;
pub mod carry;
pub mod curves;
pub mod edges;
pub mod ledges;
pub mod pairs;
pub mod rest;
pub mod roll;
pub mod solve;
pub mod step;
pub mod svml;
pub mod sweep;
pub mod tangent;
/// Row-major rotation matrix.
pub mod world;

pub type Mat3 = [[f64; 3]; 3];

pub const UNTURNED: Quat = [1.0, 0.0, 0.0, 0.0];

/// `qmul(a, b)`.
#[inline]
pub fn qmul(a: Quat, b: Quat) -> Quat {
    let [aw, ax, ay, az] = a;
    let [bw, bx, by, bz] = b;
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

/// `qmat(q)`: the rotation matrix of a unit quaternion.
#[inline]
pub fn qmat(q: Quat) -> Mat3 {
    let [w, x, y, z] = q;
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - w * z),
            2.0 * (x * z + w * y),
        ],
        [
            2.0 * (x * y + w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - w * x),
        ],
        [
            2.0 * (x * z - w * y),
            2.0 * (y * z + w * x),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

/// `rotation @ v` (NumPy matmul of a 3x3 and a 3-vector: each row's dot,
/// summed left to right).
#[inline]
pub fn mat_vec(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// `_axis_quat(axis, radians)` for one row.
fn axis_quat(axis: usize, radians: f64) -> Quat {
    let mut q = [0.0; 4];
    q[0] = det::cos(radians * 0.5);
    q[1 + axis] = det::sin(radians * 0.5);
    q
}

/// `quat_from_rotation(rotation)[0]`: Fio's `rotation` (degrees, drawn as
/// `Ry(y) * Rx(x) * Rz(z)`) as a quaternion.
pub fn quat_from_rotation(rotation: [f64; 3]) -> Quat {
    let r = [
        rotation[0].to_radians(),
        rotation[1].to_radians(),
        rotation[2].to_radians(),
    ];
    qmul(
        qmul(axis_quat(1, r[1]), axis_quat(0, r[0])),
        axis_quat(2, r[2]),
    )
}

/// `_placed_small`'s angles: Fio `rotation` (Y-X-Z Euler degrees) of `q`.
pub fn rotation_from_quat(q: Quat) -> [f64; 3] {
    let [w, x, y, z] = q;
    let lean = 2.0 * (y * z - w * x);
    let pitch = det::asin((-lean).max(-1.0).min(1.0));
    let (yaw, roll) = if lean.abs() > 0.999999 {
        // Looking straight up or down: all yaw.
        (
            det::atan2(-2.0 * (x * z - w * y), 1.0 - 2.0 * (y * y + z * z)),
            0.0,
        )
    } else {
        (
            det::atan2(2.0 * (x * z + w * y), 1.0 - 2.0 * (x * x + y * y)),
            det::atan2(2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z)),
        )
    };
    [pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees()]
}

/// `QUAT_VECTOR_FROM`: from this many rows `turn` runs on NumPy.
pub const QUAT_VECTOR_FROM: usize = 26;

/// `turn(q, spin, dt)` in place (the orientation half of Doom 3's
/// `idPhysics_RigidBody::Integrate`): each of `q` turned by angular velocity
/// `spin` (one per row, radians a second, world axes) for `dt` seconds, the
/// exact turn, renormalised. When no row turns, nothing is touched (not
/// even renormalised), as Python returns `q` itself.
///
/// Both of Python's paths: under [`QUAT_VECTOR_FROM`] rows `_turn_small`
/// (axis `s / rate * sin`), from it the NumPy one (axis
/// `s / (angle / dt) * sin`, which can differ from the loop's in the last
/// bit when `dt != 1`). Everything else is the same arithmetic.
pub fn turn(q: &mut [Quat], spin: &[[f64; 3]], dt: f64) {
    turn_with(q, spin, dt, q.len() >= QUAT_VECTOR_FROM);
}

/// [`turn`] by one path: `vector` NumPy's, else `_turn_small`'s.
pub fn turn_with(q: &mut [Quat], spin: &[[f64; 3]], dt: f64, vector: bool) {
    let rate = |s: [f64; 3]| (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
    if !spin.iter().any(|&s| rate(s) * dt > 1e-12) {
        return;
    }
    for (qi, &s) in q.iter_mut().zip(spin) {
        let [mut qw, mut qx, mut qy, mut qz] = *qi;
        let r = rate(s);
        let angle = r * dt;
        if angle > 1e-12 {
            let half = angle * 0.5;
            let (c, sn) = (det::cos(half), det::sin(half));
            let d = if vector { angle / dt } else { r };
            let (ax, ay, az) = (s[0] / d * sn, s[1] / d * sn, s[2] / d * sn);
            (qw, qx, qy, qz) = (
                c * qw - ax * qx - ay * qy - az * qz,
                c * qx + ax * qw + ay * qz - az * qy,
                c * qy - ax * qz + ay * qw + az * qx,
                c * qz + ax * qy - ay * qx + az * qw,
            );
        }
        let length = (qw * qw + qx * qx + qy * qy + qz * qz).sqrt();
        *qi = [qw / length, qx / length, qy / length, qz / length];
    }
}

/// `q[rows] = turn(q[rows], spin, dt)`: `spin` one per entry of `rows`.
/// `scratch` holds the gathered rows.
pub fn turn_rows(
    q: &mut [Quat],
    rows: &[usize],
    spin: &[[f64; 3]],
    dt: f64,
    scratch: &mut Vec<Quat>,
) {
    scratch.clear();
    scratch.extend(rows.iter().map(|&r| q[r]));
    turn(scratch, spin, dt);
    for (&r, &v) in rows.iter().zip(scratch.iter()) {
        q[r] = v;
    }
}

/// `inertia(kind, half, mass)[0]`: principal moments about the body's own
/// axes, never below `1e-6 * STANDARD_MASS`.
pub fn inertia(kind: u8, half: [f64; 3], mass: f64) -> [f64; 3] {
    let [hx, hy, hz] = half;
    let m = match kind {
        BOX => [
            (hy * hy + hz * hz) / 3.0,
            (hx * hx + hz * hz) / 3.0,
            (hx * hx + hy * hy) / 3.0,
        ],
        CYLINDER => {
            let r2 = hx * hz;
            let side = (3.0 * r2 + 4.0 * hy * hy) / 12.0;
            [side, r2 * 0.5, side]
        }
        _ => {
            let radius = hx.max(hy).max(hz);
            [0.4 * radius * radius; 3]
        }
    };
    let floor = 1e-6 * crate::rules::STANDARD_MASS;
    [
        (m[0] * mass).max(floor),
        (m[1] * mass).max(floor),
        (m[2] * mass).max(floor),
    ]
}

/// `_extent(kind, half, rotation, n)`: how far the shape reaches from its
/// centre along the unit world vector `n`.
pub fn extent(kind: u8, half: [f64; 3], rotation: &Mat3, n: [f64; 3]) -> f64 {
    // n in the body frame: einsum('nji,nj->ni').
    let local = [
        rotation[0][0] * n[0] + rotation[1][0] * n[1] + rotation[2][0] * n[2],
        rotation[0][1] * n[0] + rotation[1][1] * n[1] + rotation[2][1] * n[2],
        rotation[0][2] * n[0] + rotation[1][2] * n[1] + rotation[2][2] * n[2],
    ];
    match kind {
        BOX => local[0].abs() * half[0] + local[1].abs() * half[1] + local[2].abs() * half[2],
        CYLINDER => {
            let along = local[1].abs();
            half[1] * along + half[0] * (1.0 - along * along).max(0.0).sqrt()
        }
        _ => half[0].max(half[1]).max(half[2]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values printed by `diff/python/debug_soma.py maps/_SHOWCASE.json`
    /// (`rows.orientation` of the bodies turned 104, 90 and 200 degrees).
    #[test]
    fn quat_from_rotation_matches_python() {
        assert_eq!(
            quat_from_rotation([0.0, 104.0, 0.0]),
            [0.6156614753256583, 0.0, 0.788010753606722, 0.0]
        );
        assert_eq!(
            quat_from_rotation([0.0, 90.0, 0.0]),
            [0.7071067811865476, 0.0, 0.7071067811865475, 0.0]
        );
        assert_eq!(
            quat_from_rotation([0.0, 200.0, 0.0]),
            [-0.1736481776669303, 0.0, 0.984807753012208, 0.0]
        );
    }

    /// The same run's `properties['rotation']` after `_sync`.
    #[test]
    fn rotation_from_quat_matches_python() {
        let r = rotation_from_quat(quat_from_rotation([0.0, 90.0, 0.0]));
        assert_eq!(r[1], 89.99999999999999);
        assert!(r[0] == 0.0 && r[0].is_sign_negative() && r[2] == 0.0);
        assert_eq!(
            rotation_from_quat(quat_from_rotation([0.0, 200.0, 0.0]))[1],
            -160.0
        );
        assert_eq!(
            rotation_from_quat(quat_from_rotation([0.0, 104.0, 0.0]))[1],
            104.0
        );
    }

    /// tests/physics/test_rigid.py: a box's reach along an axis is its half
    /// size there; a sphere's its radius whichever way; an upright
    /// cylinder's its half height up and its radius across.
    #[test]
    fn extent_of_each_shape() {
        let id = qmat(UNTURNED);
        assert_eq!(extent(BOX, [1.0, 2.0, 3.0], &id, [0.0, 1.0, 0.0]), 2.0);
        assert_eq!(extent(SPHERE, [5.0, 5.0, 5.0], &id, [1.0, 0.0, 0.0]), 5.0);
        assert_eq!(extent(CYLINDER, [2.0, 7.0, 2.0], &id, [0.0, 1.0, 0.0]), 7.0);
        assert_eq!(extent(CYLINDER, [2.0, 7.0, 2.0], &id, [1.0, 0.0, 0.0]), 2.0);
    }

    #[test]
    fn inertia_of_each_shape() {
        assert_eq!(inertia(BOX, [1.0, 2.0, 3.0], 3.0), [13.0, 10.0, 5.0]);
        assert_eq!(inertia(SPHERE, [2.0, 2.0, 2.0], 10.0), [16.0, 16.0, 16.0]);
        let c = inertia(CYLINDER, [2.0, 3.0, 2.0], 12.0);
        assert_eq!(c, [48.0, 24.0, 48.0]);
        assert_eq!(inertia(BOX, [0.0, 0.0, 0.0], 1.0), [1e-6 * 20.0; 3]);
    }
}

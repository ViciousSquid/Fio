//! The arithmetic the Python reference actually performs.
//!
//! See the crate docs ("Precision") for the analysis. In short:
//!
//! * a PyGLM `vec3` stores `float32`; reading a component gives a Python
//!   float (the exact `f32` value as `f64`), and **component arithmetic is
//!   `f64`**, rounded to `f32` only when stored back (`p.pos.y += d`);
//! * a whole-vector operation (`a - b`, `v * s`, `glm.length(v)`) is done
//!   in `f32`, a Python-float scalar first converted to `f32`;
//! * everything else (Python floats, float64 NumPy) is `f64`.
//!
//! A single `f32` operation on `f32` inputs equals the `f64` operation
//! rounded to `f32` (double rounding is innocuous for `+ - * / sqrt`), so
//! only *chains* of component arithmetic need care: they are computed in
//! `f64` and rounded once, exactly where Python stores.

use fio_math::det;
use fio_math::Vec3;

/// Store a Python float into a `glm.vec3` component (round to nearest).
#[inline]
pub fn st(x: f64) -> f32 {
    x as f32
}

/// Read a `glm.vec3` component as Python sees it.
#[inline]
pub fn rd(x: f32) -> f64 {
    x as f64
}

/// `glm.vec3(x, y, z)` from Python floats.
#[inline]
pub fn v3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32)
}

/// `glm.length(v)`: `sqrt((x*x + y*y) + z*z)` in `f32` (GLM's `compute_dot`
/// multiplies into a temporary, then adds left to right; no contraction).
#[inline]
pub fn glm_length(v: Vec3) -> f32 {
    let xx = v.x * v.x;
    let yy = v.y * v.y;
    let zz = v.z * v.z;
    ((xx + yy) + zz).sqrt()
}

/// `glm.normalize(v)`: `v * inversesqrt(dot(v, v))`, GLM's
/// `inversesqrt(x) = 1 / sqrt(x)`, all `f32`.
#[inline]
pub fn glm_normalize(v: Vec3) -> Vec3 {
    let xx = v.x * v.x;
    let yy = v.y * v.y;
    let zz = v.z * v.z;
    let inv = 1.0f32 / ((xx + yy) + zz).sqrt();
    Vec3::new(v.x * inv, v.y * inv, v.z * inv)
}

/// `vec3 * python_float`: the scalar becomes `f32` first.
#[inline]
pub fn vmul(v: Vec3, s: f64) -> Vec3 {
    let s = s as f32;
    Vec3::new(v.x * s, v.y * s, v.z * s)
}

/// `vec3 / python_float`.
#[inline]
pub fn vdiv(v: Vec3, s: f64) -> Vec3 {
    let s = s as f32;
    Vec3::new(v.x / s, v.y / s, v.z / s)
}

/// Python's `a // b` for floats (CPython `float_floor_div`).
pub fn py_floordiv(vx: f64, wx: f64) -> f64 {
    if wx == 0.0 {
        return f64::NAN; // Python raises ZeroDivisionError; never asked here
    }
    let mut m = vx % wx; // C fmod
    let mut div = (vx - m) / wx;
    if m != 0.0 {
        if (wx < 0.0) != (m < 0.0) {
            m += wx;
            div -= 1.0;
        }
    }
    let _ = m;
    if div != 0.0 {
        let mut floordiv = div.floor();
        if div - floordiv > 0.5 {
            floordiv += 1.0;
        }
        floordiv
    } else {
        (0.0f64).copysign(vx / wx)
    }
}

/// Python's `int(math.floor(x))`, saturating (validation keeps coordinates
/// far inside `i64`).
#[inline]
pub fn floor_i(x: f64) -> i64 {
    x.floor() as i64
}

/// `math.hypot(x, y)` as CPython 3.10+ computes it: correctly rounded in
/// all but vanishingly rare cases (CPython's `vector_norm` sums the squares
/// in extended precision and applies one Newton correction to the root).
/// `f64::hypot` (platform libm) is not guaranteed to agree to the bit.
pub fn py_hypot(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let m = x.max(y);
    if m == 0.0 {
        return 0.0;
    }
    // Scale by a power of two so the squares neither overflow nor go
    // subnormal (exact).
    let e = det::log2(m).floor() as i32;
    let scale = det::powi(2f64, -e);
    let (xs, ys) = (x * scale, y * scale);
    let p1 = xs * xs;
    let e1 = xs.mul_add(xs, -p1);
    let p2 = ys * ys;
    let e2 = ys.mul_add(ys, -p2);
    let s = p1 + p2;
    let bb = s - p1;
    let err = (p1 - (s - bb)) + (p2 - bb);
    let lo = err + e1 + e2;
    let h = s.sqrt();
    let hh = h * h;
    let hh_err = h.mul_add(h, -hh);
    let r = ((s - hh) - hh_err) + lo;
    let h = h + r / (2.0 * h);
    h / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floordiv_matches_python() {
        // Values worked out with CPython's rules.
        assert_eq!(py_floordiv(7.0, 2.0), 3.0);
        assert_eq!(py_floordiv(-7.0, 2.0), -4.0);
        assert_eq!(py_floordiv(-0.5, 512.0), -1.0);
        assert_eq!(py_floordiv(511.999, 512.0), 0.0);
        assert_eq!(py_floordiv(512.0, 512.0), 1.0);
        assert!(py_floordiv(-0.0, 512.0).is_sign_negative());
        assert!(py_floordiv(f64::NAN, 512.0).is_nan());
    }

    #[test]
    fn hypot_is_exact_on_pythagorean_triples_and_close_to_libm() {
        assert_eq!(py_hypot(3.0, 4.0), 5.0);
        assert_eq!(py_hypot(-5.0, 12.0), 13.0);
        assert_eq!(py_hypot(0.0, 0.0), 0.0);
        for i in 1..2000 {
            let x = (i as f64) * 0.37 - 300.0;
            let y = (i as f64) * 1.13 + 0.001;
            let a = py_hypot(x, y);
            let b = det::hypot(x, y);
            assert!((a - b).abs() <= b * 2.3e-16, "{x} {y}");
        }
    }

    #[test]
    fn glm_vector_ops_are_f32() {
        let v = Vec3::new(3.0, 0.0, 4.0);
        assert_eq!(glm_length(v), 5.0);
        let n = glm_normalize(v);
        assert_eq!(n.x, 3.0f32 * (1.0f32 / 5.0f32));
        assert_eq!(vmul(Vec3::ONE, 0.1).x, 0.1f32);
    }
}

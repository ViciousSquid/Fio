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

/// Python's `int(math.floor(x))`, saturating far beyond any coordinate, but
/// where the cells beside it, and their difference, are still numbers.
#[inline]
pub fn floor_i(x: f64) -> i64 {
    fio_world::spatial::floor_i(x)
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

/// CPython 3.12+'s `vector_norm` over three components (`math.dist` /
/// `math.hypot` of a 3-vector), step for step: lossless squares summed onto
/// 1.0 with their rounding kept, then one differential correction.
pub fn py_norm3(v: [f64; 3]) -> f64 {
    let v = v.map(f64::abs);
    if v.iter().any(|x| x.is_infinite()) {
        return f64::INFINITY;
    }
    if v.iter().any(|x| x.is_nan()) {
        return f64::NAN;
    }
    let m = v[0].max(v[1]).max(v[2]);
    if m == 0.0 {
        return 0.0;
    }
    // `frexp`'s exponent, from the bits; what is this small has no path.
    let e = ((m.to_bits() >> 52) & 0x7ff) as i32 - 1022;
    if !(-1000..=1000).contains(&e) {
        return (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    }
    let scale = f64::from_bits(((1023 - e) as u64) << 52);
    let (mut csum, mut frac1, mut frac2) = (1.0f64, 0.0f64, 0.0f64);
    let mut add = |a: f64, b: f64| {
        let hi = a * b;
        let lo = a.mul_add(b, -hi);
        let sum = csum + hi;
        frac1 += lo;
        frac2 += hi - (sum - csum);
        csum = sum;
        csum - 1.0 + (frac1 + frac2)
    };
    let mut total = 0.0;
    for x in v {
        total = add(x * scale, x * scale);
    }
    let h = total.sqrt();
    let left = add(-h, h);
    (h + left / (2.0 * h)) / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `math.dist(v, (0, 0, 0))` of CPython 3.13.
    #[test]
    fn norm3_is_cpythons() {
        for (v, want) in [
            (
                [22.12230508014634, 5313.4841801825405, -847.7905890894934],
                5380.739021024983,
            ),
            (
                [4.967254213842905, 2.681541956464637, -696.2292636243401],
                696.2521467173943,
            ),
            (
                [663.2018241571716, 787.6954662467472, -4.512047140031641],
                1029.7189741286086,
            ),
            (
                [-1.6532810104587485, 749.4216692553935, -0.6127124177555312],
                749.4237433549505,
            ),
            (
                [-6502.186468819744, -0.9929576495246135, -0.8968052480354377],
                6502.186606483016,
            ),
            (
                [-5.229785115087878, 8.282287803914992, 67.03339777862435],
                67.74528294548746,
            ),
            (
                [-3.3542753807708348, 0.7060224396745912, -5.729963966179134],
                6.676984204645141,
            ),
            (
                [839.8157621709518, -36.217998386303805, -1.5316791907905873],
                840.5977657827972,
            ),
            (
                [-42.51385098900536, -3575.536186149675, 1550.5426530606746],
                3897.492651045299,
            ),
            (
                [32.028164918584416, -78.11595890080612, 573.3325343647275],
                579.5154021629847,
            ),
            (
                [3.5355565375408218, -0.338069047736451, -0.7973983268355781],
                3.64009543869735,
            ),
            (
                [80.8596858006947, 0.6207856008986334, 88.31870271212551],
                119.74500996409895,
            ),
            (
                [-2408.6794348465105, 614.2213718320511, -8.158911863419053],
                2485.773738961482,
            ),
            (
                [2.2268345593902312, -6.857629972672051, 773.379575275538],
                773.4131840965529,
            ),
            (
                [-28.011273650457852, 70.68799655471987, 0.4960854264581915],
                76.03729617228159,
            ),
            (
                [16.157406827149156, 0.6474497745376441, -0.12064196689098844],
                16.170823759868583,
            ),
            (
                [-5247.298925121654, 1.9948956856672362, -2880.728520734797],
                5986.0460071207735,
            ),
            (
                [-73.4267977160136, -0.3488920769135656, 22.82503833469932],
                76.89342444897487,
            ),
            (
                [8.94108266166067, 0.3962318754747055, 8760.583958116813],
                8760.588529726328,
            ),
            (
                [0.7624922687604908, -4727.9411306228285, -28.110077763101515],
                4728.024755910376,
            ),
            (
                [-79.8028173168035, -0.6378677658716367, 54.29959750802482],
                96.52638404353156,
            ),
            (
                [6.091727061026379, 8663.40875007182, 809.6374127194179],
                8701.16090070943,
            ),
            (
                [-708.064902544934, -0.2286042700064063, 62.05210146096533],
                710.7787431905945,
            ),
            (
                [-6458.356647515384, 6340.5480760873725, -83.62801873507794],
                9050.962055892123,
            ),
        ] {
            assert_eq!(py_norm3(v), want, "{v:?}");
        }
        assert_eq!(py_norm3([0.0; 3]), 0.0);
        assert_eq!(py_norm3([2.0, -3.0, 6.0]), 7.0);
    }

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

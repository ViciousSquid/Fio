//! NumPy's float64 `exp`, `arctan2`, `arcsin` and `arccos`, one element.
//!
//! On AVX-512 this uses NumPy's SVML kernels. On other CPUs it uses libm,
//! which is the path NumPy's baseline ufunc loops use. `FIO_FORCE_LIBM=1`
//! selects that portable path in CI so fixtures do not depend on the runner CPU.
//!
//! NumPy (2.x, built with SVML, run on a CPU with AVX512_SKX) computes
//! `np.exp`, `np.arctan2`, `np.arcsin` and `np.arccos` of float64 arrays
//! with Intel's SVML kernels `__svml_exp8_ha`, `__svml_atan28_ha`,
//! `__svml_asin8_ha` and `__svml_acos8_ha`
//! (`loops_exponent_log` and `loops_umath_fp` in NumPy's sources; the
//! kernels are the assembly of the `numpy/SVML` repository,
//! `svml_z0_exp_d_ha.s`, `svml_z0_atan2_d_ha.s`, `svml_z0_asin_d_ha.s`,
//! `svml_z0_acos_d_ha.s`).
//! They are not libm's: each differs from glibc in the last bit for a few
//! percent of arguments, so `rigid.step` (which damps by `np.exp`),
//! `_points` (a tilted cylinder's rim phase by `np.arctan2`) and `_square`
//! (the turn onto level by `np.arcsin`) depend on them, and so does Soma's
//! `_steer_held` (a held body's turn to go, by `np.arccos`). `np.sin` and
//! `np.cos` of float64 agree with libm on this machine (checked on
//! millions of arguments), so they stay `f64::sin` / `f64::cos`. Here the
//! kernels' main paths are written out operation for operation (each
//! `vfmadd` a [`f64::mul_add`], the tables and coefficients copied bit for
//! bit), checked against NumPy on millions of arguments (`diff/python/emit_rigid_step_fixtures.py` records
//! a sample in the fixture, compared by `fio-diff/tests/rigid_step.rs`).
//!
//! What is not written out: the kernels' rare paths (`exp` of `|x| >=
//! 707.7`, NaN or infinite; `arctan2` with a NaN, an infinite, a denormal
//! or a huge argument; `arcsin` past 1 or NaN), which run a scalar routine;
//! libm stands in there (none of them reaches a body's step). A zero
//! argument of `arctan2` gives the IEEE value, as libm's does. `arccos`
//! past 1 gives x86's invalid-operation NaN (negative), as NumPy's does;
//! its NaN goes through the main path, as the kernel's does (the sign
//! flipped).
//!
//! `arctan2` starts from `vrcp14pd`, a 14-bit reciprocal estimate, and
//! `arcsin` and `arccos` (from 1/2 up) from `vrsqrt14pd`, whose low bits
//! are the CPU's;
//! the Newton steps after make the results nearly, not quite, independent
//! of them (about one `arctan2` in 150,000 differs in the last bit). On an
//! x86-64 CPU with AVX-512 the instructions themselves are used. The public
//! functions select libm directly when that SVML path is unavailable.

use std::sync::OnceLock;

/// Whether this process should use the AVX-512 SVML translation.
/// Read the override once: this is on the physics hot path.
#[inline]
fn use_svml() -> bool {
    static USE_SVML: OnceLock<bool> = OnceLock::new();
    *USE_SVML.get_or_init(|| {
        if std::env::var_os("FIO_FORCE_LIBM").is_some() {
            return false;
        }
        #[cfg(target_arch = "x86_64")]
        {
            std::arch::is_x86_feature_detected!("avx512f")
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            false
        }
    })
}

/// `f64::from_bits`, for the tables.
const fn f(bits: u64) -> f64 {
    f64::from_bits(bits)
}

/// `__svml_dexp_ha_data_internal_avx512`: `2^(j/16)` as `Th` (head) and
/// `Tlr` (tail, relative).
const EXP_TH: [f64; 16] = [
    f(0x3ff0000000000000),
    f(0x3ff0b5586cf9890f),
    f(0x3ff172b83c7d517b),
    f(0x3ff2387a6e756238),
    f(0x3ff306fe0a31b715),
    f(0x3ff3dea64c123422),
    f(0x3ff4bfdad5362a27),
    f(0x3ff5ab07dd485429),
    f(0x3ff6a09e667f3bcd),
    f(0x3ff7a11473eb0187),
    f(0x3ff8ace5422aa0db),
    f(0x3ff9c49182a3f090),
    f(0x3ffae89f995ad3ad),
    f(0x3ffc199bdd85529c),
    f(0x3ffd5818dcfba487),
    f(0x3ffea4afa2a490da),
];
const EXP_TLR: [f64; 16] = [
    f(0x0000000000000000),
    f(0x3c979aa65d837b6d),
    f(0xbc801b15eaa59348),
    f(0x3c968efde3a8a894),
    f(0x3c834d754db0abb6),
    f(0x3c859f48a72a4c6d),
    f(0x3c7690cebb7aafb0),
    f(0x3c9063e1e21c5409),
    f(0xbc93b3efbf5e2228),
    f(0xbc7b32dcb94da51d),
    f(0x3c8db72fc1f0eab4),
    f(0x3c71affc2b91ce27),
    f(0x3c8c1a7792cb3387),
    f(0x3c736eae30af0cb3),
    f(0x3c74a385a63d07a7),
    f(0xbc8ff7128fd391f0),
];
/// `log2(e)`; the shifter `1.5 * 2^48 + 1023` (rounds to sixteenths);
/// `ln 2` in two parts; the polynomial `c6 .. c1`; the callout threshold.
const EXP_L2E: f64 = f(0x3ff71547652b82fe);
const EXP_SHIFTER: f64 = f(0x42f8000000003ff0);
const EXP_L2H: f64 = f(0x3fe62e42fefa39ef);
const EXP_L2L: f64 = f(0x3c7abc9e3b39803f);
const EXP_C: [f64; 6] = [
    f(0x3f57411836940c04),
    f(0x3f81101cbbc265c0),
    f(0x3fa55557242d68fe),
    f(0x3fc5555553939732),
    f(0x3fe000000000d008),
    f(0x3fefffffffffff70),
];
const EXP_LIMIT: f64 = f(0x40861da04cbafe44);

/// `np.exp(x)` for one float64 (`__svml_exp8_ha`).
pub fn exp(x: f64) -> f64 {
    if !use_svml() || !(x.abs() < EXP_LIMIT) {
        return x.exp(); // the kernel's callout (see the module docs)
    }
    // N ~ x * log2(e), rounded toward zero to four fractional bits: the
    // kernel's `vfmadd213pd {rz-sae}`. Rounded to nearest, then one step
    // down where that went past the exact sum (the shifted sum is positive;
    // `x * L2E + (S - rn)` is its exact excess, rounded once, so its sign
    // is right).
    let rn = x.mul_add(EXP_L2E, EXP_SHIFTER);
    let excess = x.mul_add(EXP_L2E, EXP_SHIFTER - rn);
    let shifted = if excess < 0.0 {
        f64::from_bits(rn.to_bits() - 1)
    } else {
        rn
    };
    let n = shifted - EXP_SHIFTER;
    let j = (shifted.to_bits() & 15) as usize;
    // R = x - N ln 2, in two fused steps; |R| < 2 by masking.
    let r = (-n).mul_add(EXP_L2H, x);
    let r = (-EXP_L2L).mul_add(n, r);
    let r = f64::from_bits(r.to_bits() & 0xbfff_ffff_ffff_ffff);
    let r2 = r * r;
    let p56 = EXP_C[0].mul_add(r, EXP_C[1]);
    let p34 = EXP_C[2].mul_add(r, EXP_C[3]);
    let p12 = EXP_C[4].mul_add(r, EXP_C[5]);
    let p = r2.mul_add(p56, p34);
    let p = r2.mul_add(p, p12);
    let p = p.mul_add(r, EXP_TLR[j]);
    let res = EXP_TH[j].mul_add(p, EXP_TH[j]);
    // vscalefpd: times 2^floor(N).
    scale(res, n.floor())
}

/// `x * 2^m` for an integral `m` (`vscalefpd`), exact while the result is
/// normal.
fn scale(x: f64, m: f64) -> f64 {
    let m = m as i32;
    if (-1022..=1023).contains(&m) {
        x * f64::from_bits(((m + 1023) as u64) << 52)
    } else {
        // Two steps keep the intermediate in range.
        let half = m / 2;
        scale(scale(x, half as f64), (m - half) as f64)
    }
}

/// `__svml_datan2_ha_data_internal`: `atan` of the reduction's bases
/// (1/2, 1, 3/2, infinity) in two parts, the polynomial's two halves, and
/// `pi` in two parts.
const ATAN_BASE_HI: [f64; 4] = [
    f(0x3fddac670561bb4f),
    f(0x3fe921fb54442d18),
    f(0x3fef730bd281f69b),
    f(0x3ff921fb54442d18),
];
const ATAN_BASE_LO: [f64; 4] = [
    f(0x3c7a2b7f222f65e2),
    f(0x3c81a62633145c07),
    f(0x3c7007887af0cbbd),
    f(0x3c91a62633145c07),
];
const ATAN_P1: [f64; 6] = [
    f(0x3f8be4fbe6733718),
    f(0x3fa6ad5558fe19c9),
    f(0x3fae12f1edf7c393),
    f(0x3fb3b132b731e73a),
    f(0x3fbc71c719f99f96),
    f(0x3fc9999999998f43),
];
const ATAN_P2: [f64; 6] = [
    f(0xbfa04cd71f92185e),
    f(0xbfaa9e755ca13d23),
    f(0xbfb1108d326c68ed),
    f(0xbfb745d119677a4f),
    f(0xbfc2492492441a21),
    f(0xbfd5555555555552),
];
const PI_HI: f64 = f(0x400921fb54442d18);
const PI_LO: f64 = f(0x3ca1a64000000000);

/// `vrcp14pd` of one value (see the module docs).
#[inline]
fn rcp14(b: f64) -> f64 {
    #[cfg(target_arch = "x86_64")]
    {
        if use_svml() {
            // SAFETY: the CPU has AVX-512F, checked just above.
            return unsafe { rcp14_avx512(b) };
        }
    }
    1.0 / b
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
fn rcp14_avx512(b: f64) -> f64 {
    use std::arch::x86_64::{_mm_cvtsd_f64, _mm_rcp14_sd, _mm_set_sd};
    let v = _mm_set_sd(b);
    _mm_cvtsd_f64(_mm_rcp14_sd(v, v))
}

/// `np.arctan2(y, x)` for one pair of float64 (`__svml_atan28_ha`).
pub fn atan2(y: f64, x: f64) -> f64 {
    if !use_svml() {
        return y.atan2(x);
    }
    let (ax, ay) = (x.abs(), y.abs());
    // The main path takes exponents well inside the normal range; zeros
    // (IEEE values, as libm's) and the rest (the callout) go to libm.
    let main = |v: f64| {
        let hi = (v.to_bits() >> 32) as u32;
        (0x0030_0000..0x7e00_0000).contains(&hi)
    };
    if !main(ax) || !main(ay) {
        return y.atan2(x);
    }
    // Reduce |y/x| to [0, 7/16]: a = c*y - d*x, b = c*x + d*y about the
    // base atan(d/c) of the interval the ratio is in.
    let k5 = ax * 0.4375 < ay;
    let k1 = ax * 0.6875 < ay;
    let k2 = ax * 1.1875 < ay;
    let k3 = ax * 2.4375 < ay;
    let (d, i): (f64, usize) = if k2 {
        if k3 {
            (1.0, 3)
        } else {
            (1.5, 2)
        }
    } else if k1 {
        (1.0, 1)
    } else {
        (0.5, 0)
    };
    let bx = if k3 { 0.0 } else { ax };
    let b = if k5 { d.mul_add(ay, bx) } else { bx };
    // 1/b: the estimate, refined twice.
    let mut r0 = rcp14(b);
    let e = (-r0).mul_add(b, 1.0);
    r0 = e.mul_add(r0, r0);
    let e = (-r0).mul_add(b, 1.0);
    let a_y = if k3 { 0.0 } else { ay };
    let a = if k5 { (-d).mul_add(ax, a_y) } else { a_y };
    r0 = e.mul_add(r0, r0);
    // r = a/b as a head and a tail.
    let r = a * r0;
    let r2 = r * r;
    let rest = (-r).mul_add(b, a);
    let r4 = r2 * r2;
    let mut lo = rest * r0;
    if k5 {
        lo += ATAN_BASE_LO[i];
    }
    let mut p1 = ATAN_P1[0].mul_add(r4, ATAN_P1[1]);
    let mut p2 = ATAN_P2[0].mul_add(r4, ATAN_P2[1]);
    for k in 2..6 {
        p1 = r4.mul_add(p1, ATAN_P1[k]);
        p2 = r4.mul_add(p2, ATAN_P2[k]);
    }
    let p = r2.mul_add(p1, p2) * r2;
    // Res = ((RLo + AtanBaseLo + PiLo*sx + Poly*R^3 + RHi + AtanBaseHi) * sx + PiHi?) * sy
    let negative_x = x < 0.0;
    if negative_x {
        lo += -PI_LO;
    }
    let mut t = r + r.mul_add(p, lo);
    if k5 {
        t += ATAN_BASE_HI[i];
    }
    if x.is_sign_negative() {
        t = -t;
    }
    if negative_x {
        t += PI_HI;
    }
    if y.is_sign_negative() {
        t = f64::from_bits(t.to_bits() | (1 << 63));
    }
    t
}

/// `__svml_dasin_ha_data_internal`: the `2 sqrt` correction's
/// polynomial, `asin`'s, and `pi / 2` in two parts.
const ASIN_TINY: f64 = f(0x3000000000000000);
const ASIN_S: [f64; 4] = [
    f(0xbf918000993b24c3),
    f(0x3fa400006f70d42d),
    f(0xbfb7fffffffffe97),
    f(0x3fcfffffffffff9d),
];
/// `c704 .. c1408` of the data, by offset / 64 - 11.
const ASIN_C: [f64; 12] = [
    f(0x3fa07520c70eb909),
    f(0xbf90fb17f7dbb0ed),
    f(0x3f943f44bfbc3bae),
    f(0x3f7a583395d45ed5),
    f(0x3f88f8dc2afccad6),
    f(0x3f8c6dbbcb88bd57),
    f(0x3f91c6dcf538ad2e),
    f(0x3f96e89cebdefadd),
    f(0x3f9f1c72e13ad8be),
    f(0x3fa6db6db3b445f8),
    f(0x3fb333333337e0de),
    f(0x3fc555555555529c),
];
const HALF_PI_HI: f64 = f(0x3ff921fb54442d18);
const HALF_PI_LO: f64 = f(0x3c91a62633145c07);

/// `vrsqrt14pd` of one value (see the module docs).
#[inline]
fn rsqrt14(y: f64) -> f64 {
    #[cfg(target_arch = "x86_64")]
    {
        if use_svml() {
            // SAFETY: the CPU has AVX-512F, checked just above.
            return unsafe { rsqrt14_avx512(y) };
        }
    }
    1.0 / y.sqrt()
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
fn rsqrt14_avx512(y: f64) -> f64 {
    use std::arch::x86_64::{_mm_cvtsd_f64, _mm_rsqrt14_sd, _mm_set_sd};
    let v = _mm_set_sd(y);
    _mm_cvtsd_f64(_mm_rsqrt14_sd(v, v))
}

/// `np.arcsin(x)` for one float64 (`__svml_asin8_ha`).
pub fn asin(x: f64) -> f64 {
    if !use_svml() {
        return x.asin();
    }
    let ax = x.abs();
    if !(ax <= 1.0) {
        return x.asin(); // the callout (see the module docs)
    }
    let x2 = ax * ax;
    let big = !(ax < 0.5);
    // Y = 0.5 - 0.5|x|; from 1/2 up asin(x) = pi/2 - 2 asin(sqrt(Y)), with
    // 2 sqrt(Y) = Sh - Sl.
    let y = (-0.5f64).mul_add(ax, 0.5);
    let mut r = rsqrt14(y);
    let z = if x2 < y { x2 } else { y }; // vminpd
    if y < ASIN_TINY {
        r = 0.0;
    }
    let y2 = y + y;
    let sh = y2 * r;
    let e = (r * r).mul_add(y2, -2.0);
    let sl0 = r.mul_add(y2, -sh);
    let mut c = ASIN_S[0].mul_add(e, ASIN_S[1]);
    let she = sh * e;
    c = e.mul_add(c, ASIN_S[2]);
    let q14 = ASIN_C[2].mul_add(z, ASIN_C[3]);
    c = e.mul_add(c, ASIN_S[3]);
    let q9 = ASIN_C[8].mul_add(z, ASIN_C[9]);
    let sl = she.mul_add(c, -sl0);
    let mut q0 = ASIN_C[0].mul_add(z, ASIN_C[1]);
    let z2 = z * z;
    let q7 = ASIN_C[4].mul_add(z, ASIN_C[5]);
    let head = if big { sl - sh } else { ax };
    q0 = z2.mul_add(q0, q14);
    let q10 = ASIN_C[6].mul_add(z, ASIN_C[7]);
    let q7 = z2.mul_add(q7, q10);
    let z4 = z2 * z2;
    q0 = z4.mul_add(q0, q7);
    q0 = z2.mul_add(q0, q9);
    q0 = z.mul_add(q0, ASIN_C[10]);
    q0 = z.mul_add(q0, ASIN_C[11]);
    let poly = q0 * z;
    let top = HALF_PI_HI - sh;
    let low = HALF_PI_LO + sl;
    let back = HALF_PI_HI - top;
    let lost = sh - back;
    let tail = if big { low - lost } else { 0.0 };
    let t = head.mul_add(poly, tail);
    let base = if big { top } else { head };
    let res = base + t;
    f64::from_bits(res.to_bits() ^ (x.to_bits() & (1 << 63)))
}

/// `pi` in two parts, as `__svml_dacos_ha_data_internal` has it (its low
/// part is not `atan2`'s).
const ACOS_PI_HI: f64 = f(0x400921fb54442d18);
const ACOS_PI_LO: f64 = f(0x3ca1a62633145c07);

/// `np.arccos(x)` for one float64 (`__svml_acos8_ha`). Its polynomials
/// and `2 sqrt` correction are `arcsin`'s ([`ASIN_S`], [`ASIN_C`]); below
/// 1/2 `acos(x) = pi/2 - x - x p(x^2)`, from 1/2 up `2 sqrt(Y) (1 + p(Y))`
/// with `Y = (1 - |x|) / 2`, taken from `pi` when `x` is negative.
pub fn acos(x: f64) -> f64 {
    if !use_svml() {
        return x.acos();
    }
    let sign = x.to_bits() & (1 << 63);
    let nx = f64::from_bits(x.to_bits() | (1 << 63)); // -|x|
    if nx < -1.0 {
        return f(0xfff8000000000000); // the callout (see the module docs)
    }
    let y = nx.mul_add(0.5, 0.5);
    let x2 = nx * nx;
    let mut r = rsqrt14(y);
    if y < ASIN_TINY {
        r = 0.0;
    }
    let z = if x2 < y { x2 } else { y }; // vminpd
    let y2 = y + y;
    let big = !(z < y);
    let neg = !(z < x);
    let sh = r * y2;
    let e = (r * r).mul_add(y2, -2.0);
    let sl0 = r.mul_add(y2, -sh);
    let mut c = ASIN_S[0].mul_add(e, ASIN_S[1]);
    let she = sh * e;
    c = e.mul_add(c, ASIN_S[2]);
    c = e.mul_add(c, ASIN_S[3]);
    let q9 = ASIN_C[2].mul_add(z, ASIN_C[3]);
    let sl = she.mul_add(c, -sl0);
    let mut q = ASIN_C[0].mul_add(z, ASIN_C[1]);
    let q10 = ASIN_C[8].mul_add(z, ASIN_C[9]);
    let z2 = z * z;
    let mut q8 = ASIN_C[4].mul_add(z, ASIN_C[5]);
    q = z2.mul_add(q, q9);
    let z4 = z2 * z2;
    let q11 = ASIN_C[6].mul_add(z, ASIN_C[7]);
    q8 = z2.mul_add(q8, q11);
    q = z4.mul_add(q, q8);
    q = z2.mul_add(q, q10);
    let sl = if big { sl } else { 0.0 };
    q = z.mul_add(q, ASIN_C[10]);
    q = z.mul_add(q, ASIN_C[11]);
    let poly = q * z;
    let (hi, lo) = if !big {
        (HALF_PI_HI, HALF_PI_LO)
    } else if neg {
        (ACOS_PI_HI, ACOS_PI_LO)
    } else {
        (0.0, 0.0)
    };
    let lo = f64::from_bits(lo.to_bits() ^ sign);
    let base = if big { sh } else { nx };
    let tail = lo - sl;
    let head = base - sl;
    let res = head.mul_add(poly, tail) + base;
    f64::from_bits(res.to_bits() ^ sign) + hi
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values NumPy 2.5 gives on an AVX-512 machine where glibc's differ.
    #[test]
    fn exp_and_atan2_are_numpys() {
        // AVX-512 NumPy uses SVML; the portable NumPy path uses libm.
        if use_svml() {
            assert_eq!(exp(-0.3 / 30.0).to_bits(), 0x3fefae7cfd2b9cfd);
        } else {
            assert_eq!(exp(-0.3 / 30.0).to_bits(), (-0.3f64 / 30.0).exp().to_bits());
        }
        assert_eq!(exp(0.0), 1.0);
        assert_eq!(atan2(0.0, -1.0), std::f64::consts::PI);
        assert_eq!(atan2(-0.0, 1.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(atan2(1.0, 1.0), std::f64::consts::FRAC_PI_4);
    }
}

//! Portable maths: transcendental functions that give the same bits on
//! every OS and CPU Fio ships on, for everything that feeds the
//! simulation (physics, movement, monsters, logic, the editor's geometry).
//!
//! `f64::sin` and its kin are not portable: Rust calls the platform's libm,
//! which is glibc on Linux, Apple's libm on macOS and the Microsoft CRT on
//! Windows, and these round differently in the last bit for a fraction of
//! arguments (glibc even picks its code by CPU). One differing bit in a
//! physics step grows, tick by tick, into a different game: replays,
//! savegames and the parity tests would differ by machine.
//!
//! These functions are **correctly rounded**: each returns the `f64` (or
//! `f32`) nearest the exact mathematical value, so there is only one right
//! answer and every machine gives it. They are `pxfm`'s, a pure-Rust port
//! of the CORE-MATH project's algorithms (tested against MPFR). pxfm picks
//! an FMA or a plain code path by CPU; both are correctly rounded, so both
//! give the same bits. This module's tests check values against 200-bit
//! references on the machine that runs them, and
//! `fio-diff/tests/portable.rs` whole Play sessions on each CI OS.
//!
//! The Python reference runs on glibc, whose results are not always
//! correctly rounded (`sin` about 0.15% of arguments in the last bit,
//! `log10` 3%, `log1p` 7%, `tanh` 11%, measured on glibc 2.39). Where they
//! differ, these functions give the correct value and Python's glibc the
//! other one.
//!
//! What is already portable and needs no wrapper: `+ - * /`, `sqrt`,
//! `mul_add`, `abs`, `floor`, `ceil`, `round`, `trunc`, `%`, `min`, `max`,
//! `to_radians` and `to_degrees` (IEEE 754 fixes their results exactly).
//! [`powi`] is here as well: Rust leaves its rounding sequence unspecified,
//! so it is written out as the square-and-multiply that compiler-builtins
//! and libgcc use.
//!
//! Use: `use fio_math::det;` and `det::sin(x)` for `x.sin()`. Each
//! function takes `f64` or `f32` and returns the same type. The test
//! `fio-math/tests/portable_calls.rs` refuses the platform methods in the
//! simulation crates; `fio-diff/tests/portable.rs` checks whole Play
//! sessions give the same digests on every OS (CI runs it on each).
//!
//! Python parity: the fixtures carry glibc's rounding, so the parity tests
//! that depend on it run with the `platform-libm` feature on Linux
//! (`--features fio-diff/platform-libm`), where `det` calls the platform's
//! libm as Python did. A game built with that feature is not portable.

/// The float types the functions take: `f64` and `f32`.
pub trait Float: Copy + private::Sealed {
    #[doc(hidden)]
    fn sin_(self) -> Self;
    #[doc(hidden)]
    fn cos_(self) -> Self;
    #[doc(hidden)]
    fn tan_(self) -> Self;
    #[doc(hidden)]
    fn asin_(self) -> Self;
    #[doc(hidden)]
    fn acos_(self) -> Self;
    #[doc(hidden)]
    fn atan_(self) -> Self;
    #[doc(hidden)]
    fn atan2_(self, x: Self) -> Self;
    #[doc(hidden)]
    fn exp_(self) -> Self;
    #[doc(hidden)]
    fn ln_(self) -> Self;
    #[doc(hidden)]
    fn log2_(self) -> Self;
    #[doc(hidden)]
    fn log10_(self) -> Self;
    #[doc(hidden)]
    fn ln_1p_(self) -> Self;
    #[doc(hidden)]
    fn powf_(self, e: Self) -> Self;
    #[doc(hidden)]
    fn hypot_(self, o: Self) -> Self;
    #[doc(hidden)]
    fn tanh_(self) -> Self;
    #[doc(hidden)]
    fn cbrt_(self) -> Self;
    #[doc(hidden)]
    const ONE: Self;
    #[doc(hidden)]
    fn mul_(self, o: Self) -> Self;
    #[doc(hidden)]
    fn div_(self, o: Self) -> Self;
}

mod private {
    pub trait Sealed {}
    impl Sealed for f64 {}
    impl Sealed for f32 {}
}

#[cfg(not(feature = "platform-libm"))]
macro_rules! float_impl {
    ($t:ty, $sin:ident, $cos:ident, $tan:ident, $asin:ident, $acos:ident, $atan:ident,
     $atan2:ident, $exp:ident, $ln:ident, $log2:ident, $log10:ident, $ln1p:ident,
     $pow:ident, $hypot:ident, $tanh:ident, $cbrt:ident) => {
        impl Float for $t {
            #[inline]
            fn sin_(self) -> Self {
                pxfm::$sin(self)
            }
            #[inline]
            fn cos_(self) -> Self {
                pxfm::$cos(self)
            }
            #[inline]
            fn tan_(self) -> Self {
                pxfm::$tan(self)
            }
            #[inline]
            fn asin_(self) -> Self {
                pxfm::$asin(self)
            }
            #[inline]
            fn acos_(self) -> Self {
                pxfm::$acos(self)
            }
            #[inline]
            fn atan_(self) -> Self {
                pxfm::$atan(self)
            }
            #[inline]
            fn atan2_(self, x: Self) -> Self {
                pxfm::$atan2(self, x)
            }
            #[inline]
            fn exp_(self) -> Self {
                pxfm::$exp(self)
            }
            #[inline]
            fn ln_(self) -> Self {
                pxfm::$ln(self)
            }
            #[inline]
            fn log2_(self) -> Self {
                pxfm::$log2(self)
            }
            #[inline]
            fn log10_(self) -> Self {
                pxfm::$log10(self)
            }
            #[inline]
            fn ln_1p_(self) -> Self {
                pxfm::$ln1p(self)
            }
            #[inline]
            fn powf_(self, e: Self) -> Self {
                pxfm::$pow(self, e)
            }
            #[inline]
            fn hypot_(self, o: Self) -> Self {
                pxfm::$hypot(self, o)
            }
            #[inline]
            fn tanh_(self) -> Self {
                pxfm::$tanh(self)
            }
            #[inline]
            fn cbrt_(self) -> Self {
                pxfm::$cbrt(self)
            }
            const ONE: Self = 1.0;
            #[inline]
            fn mul_(self, o: Self) -> Self {
                self * o
            }
            #[inline]
            fn div_(self, o: Self) -> Self {
                self / o
            }
        }
    };
}

#[cfg(not(feature = "platform-libm"))]
float_impl!(
    f64, f_sin, f_cos, f_tan, f_asin, f_acos, f_atan, f_atan2, f_exp, f_log, f_log2, f_log10,
    f_log1p, f_pow, f_hypot, f_tanh, f_cbrt
);
#[cfg(not(feature = "platform-libm"))]
float_impl!(
    f32, f_sinf, f_cosf, f_tanf, f_asinf, f_acosf, f_atanf, f_atan2f, f_expf, f_logf, f_log2f,
    f_log10f, f_log1pf, f_powf, f_hypotf, f_tanhf, f_cbrtf
);

/// The platform's libm (the `platform-libm` feature, for experiments).
#[cfg(feature = "platform-libm")]
macro_rules! float_impl {
    ($t:ty) => {
        #[allow(clippy::disallowed_methods)]
        impl Float for $t {
            fn sin_(self) -> Self {
                self.sin()
            }
            fn cos_(self) -> Self {
                self.cos()
            }
            fn tan_(self) -> Self {
                self.tan()
            }
            fn asin_(self) -> Self {
                self.asin()
            }
            fn acos_(self) -> Self {
                self.acos()
            }
            fn atan_(self) -> Self {
                self.atan()
            }
            fn atan2_(self, x: Self) -> Self {
                self.atan2(x)
            }
            fn exp_(self) -> Self {
                self.exp()
            }
            fn ln_(self) -> Self {
                self.ln()
            }
            fn log2_(self) -> Self {
                self.log2()
            }
            fn log10_(self) -> Self {
                self.log10()
            }
            fn ln_1p_(self) -> Self {
                self.ln_1p()
            }
            fn powf_(self, e: Self) -> Self {
                self.powf(e)
            }
            fn hypot_(self, o: Self) -> Self {
                self.hypot(o)
            }
            fn tanh_(self) -> Self {
                self.tanh()
            }
            fn cbrt_(self) -> Self {
                self.cbrt()
            }
            const ONE: Self = 1.0;
            fn mul_(self, o: Self) -> Self {
                self * o
            }
            fn div_(self, o: Self) -> Self {
                self / o
            }
        }
    };
}
#[cfg(feature = "platform-libm")]
float_impl!(f64);
#[cfg(feature = "platform-libm")]
float_impl!(f32);

/// `x.sin()`, correctly rounded.
#[inline]
pub fn sin<T: Float>(x: T) -> T {
    x.sin_()
}
/// `x.cos()`, correctly rounded.
#[inline]
pub fn cos<T: Float>(x: T) -> T {
    x.cos_()
}
/// `x.sin_cos()`: `(sin(x), cos(x))`, each correctly rounded.
#[inline]
pub fn sin_cos<T: Float>(x: T) -> (T, T) {
    (x.sin_(), x.cos_())
}
/// `x.tan()`, correctly rounded.
#[inline]
pub fn tan<T: Float>(x: T) -> T {
    x.tan_()
}
/// `x.asin()`, correctly rounded.
#[inline]
pub fn asin<T: Float>(x: T) -> T {
    x.asin_()
}
/// `x.acos()`, correctly rounded.
#[inline]
pub fn acos<T: Float>(x: T) -> T {
    x.acos_()
}
/// `x.atan()`, correctly rounded.
#[inline]
pub fn atan<T: Float>(x: T) -> T {
    x.atan_()
}
/// `y.atan2(x)`, correctly rounded.
#[inline]
pub fn atan2<T: Float>(y: T, x: T) -> T {
    y.atan2_(x)
}
/// `x.exp()`, correctly rounded.
#[inline]
pub fn exp<T: Float>(x: T) -> T {
    x.exp_()
}
/// `x.ln()`, correctly rounded.
#[inline]
pub fn ln<T: Float>(x: T) -> T {
    x.ln_()
}
/// `x.log2()`, correctly rounded.
#[inline]
pub fn log2<T: Float>(x: T) -> T {
    x.log2_()
}
/// `x.log10()`, correctly rounded.
#[inline]
pub fn log10<T: Float>(x: T) -> T {
    x.log10_()
}
/// `x.ln_1p()`, correctly rounded.
#[inline]
pub fn ln_1p<T: Float>(x: T) -> T {
    x.ln_1p_()
}
/// `x.powf(e)`, correctly rounded.
#[inline]
pub fn powf<T: Float>(x: T, e: T) -> T {
    x.powf_(e)
}
/// `x.hypot(y)`, correctly rounded.
#[inline]
pub fn hypot<T: Float>(x: T, y: T) -> T {
    x.hypot_(y)
}
/// `x.tanh()`, correctly rounded.
#[inline]
pub fn tanh<T: Float>(x: T) -> T {
    x.tanh_()
}
/// `x.cbrt()`, correctly rounded.
#[inline]
pub fn cbrt<T: Float>(x: T) -> T {
    x.cbrt_()
}

/// `x.powi(n)` as compiler-builtins' and libgcc's `__powidf2` compute it
/// (square and multiply from the low bit; a negative power is the
/// reciprocal of the positive one), written out so the rounding sequence is
/// fixed. Not correctly rounded: `powi(x, 3)` is `x * (x * x)`, rounded
/// twice, as `x.powi(3)` gives.
#[inline]
pub fn powi<T: Float>(x: T, n: i32) -> T {
    let mut base = x;
    let mut k = n.unsigned_abs();
    let mut acc = T::ONE;
    loop {
        if k & 1 != 0 {
            acc = acc.mul_(base);
        }
        k >>= 1;
        if k == 0 {
            break;
        }
        base = base.mul_(base);
    }
    if n < 0 {
        T::ONE.div_(acc)
    } else {
        acc
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    /// Correctly rounded values (mpmath at 200 bits) at arguments where
    /// glibc 2.39 rounds the other way (its value in the last column), so
    /// this also shows the platform libm is not the one called.
    #[test]
    #[cfg(not(feature = "platform-libm"))]
    fn correctly_rounded_where_glibc_is_not() {
        let b = f64::from_bits;
        #[rustfmt::skip]
        let cases: [(&str, u64, u64, u64, u64); 7] = [
            ("sin", 0x401a8d3365d9c178, 0, 0x3fd63a67a5633c3f, 0x3fd63a67a5633c40),
            ("exp", 0xbfe9172370b9d360, 0, 0x3fdd37fc0e5f7fe0, 0x3fdd37fc0e5f7fdf),
            ("log10", 0x409eecb3b0ac9850, 0, 0x400a5f33295768ff, 0x400a5f33295768fe),
            ("ln_1p", 0x3fe2ee8e9210fca5, 0, 0x3fddbe8298856af1, 0x3fddbe8298856af2),
            ("tanh", 0x3fe6b55bf56fd870, 0, 0x3fe388cebd1dbffa, 0x3fe388cebd1dbffb),
            ("asin", 0x3f999e43134ba680, 0, 0x3f999ef242b771c0, 0x3f999ef242b771bf),
            ("hypot", 0xc05732211c413e39, 0xc04b586876dfb4a4, 0x405aecf41a30a760, 0x405aecf41a30a75f),
        ];
        for (name, x, y, want, _glibc) in cases {
            let (x, y) = (b(x), b(y));
            let got = match name {
                "sin" => sin(x),
                "exp" => exp(x),
                "log10" => log10(x),
                "ln_1p" => ln_1p(x),
                "tanh" => tanh(x),
                "asin" => asin(x),
                "hypot" => hypot(x, y),
                _ => unreachable!(),
            };
            assert_eq!(got.to_bits(), want, "{name}({x:e}) = {got:e}");
        }
    }

    #[test]
    fn powi_is_square_and_multiply() {
        let mut s: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..100_000 {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let x = (s >> 11) as f64 / (1u64 << 53) as f64 * 20.0 - 10.0;
            // The products in the order they are rounded, on every machine.
            let (x2, x4) = (x * x, (x * x) * (x * x));
            let powers = [1.0, x, x2, x * x2, x4, x * x4, x2 * x4, (x * x2) * x4];
            for (n, want) in powers.iter().enumerate() {
                let n = n as i32;
                assert_eq!(powi(x, n).to_bits(), want.to_bits(), "{x:e}^{n}");
                assert_eq!(powi(x, -n).to_bits(), (1.0 / want).to_bits(), "{x:e}^-{n}");
            }
            let xf = x as f32;
            let powers = [1.0, xf, xf * xf, xf * (xf * xf), (xf * xf) * (xf * xf)];
            for (n, want) in powers.iter().enumerate() {
                let n = n as i32;
                assert_eq!(powi(xf, n).to_bits(), want.to_bits(), "{xf:e}^{n}");
                assert_eq!(
                    powi(xf, -n).to_bits(),
                    (1.0 / want).to_bits(),
                    "{xf:e}^-{n}"
                );
            }
            // So does the standard library, but where it calls Windows' own
            // `pow`, which rounds otherwise.
            if cfg!(not(windows)) {
                for n in -5..=7 {
                    assert_eq!(powi(x, n).to_bits(), x.powi(n).to_bits(), "{x:e}^{n}");
                }
                for n in -3..=4 {
                    assert_eq!(powi(xf, n).to_bits(), xf.powi(n).to_bits(), "{xf:e}^{n}");
                }
            }
        }
    }
}

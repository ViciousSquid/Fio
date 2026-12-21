//! Bit-exact ports of the two random generators the Python engine seeds.
//!
//! `tools/trace_play.py` seeds both per map (`random.seed(1234)`,
//! `np.random.seed(1234)`), so a Rust session that wants the same trace must
//! draw the same numbers in the same order. Both are MT19937; they differ in
//! how an integer seed initialises the state and in the derived methods.
//!
//! * [`PyRandom`] is CPython's `random.Random` (`Modules/_randommodule.c` +
//!   `Lib/random.py`): `seed(int)` feeds the absolute value's 32-bit limbs
//!   (little-endian; `[0]` for zero) to `init_by_array`; `random()` is the
//!   53-bit `(a >> 5, b >> 6)` construction; `getrandbits(k <= 32)` is one
//!   word shifted right by `32 - k`; `_randbelow` rejects `getrandbits(
//!   n.bit_length())` draws `>= n`; `choice`, `randrange`, `randint`,
//!   `uniform` and `shuffle` are the `Lib/random.py` definitions on top.
//! * [`NpRandomState`] is NumPy's legacy `RandomState`
//!   (`numpy/random/_mt19937.pyx` `_legacy_seeding`,
//!   `src/legacy/legacy-distributions.c`): an integer seed is
//!   `init_genrand(seed & 0xffffffff)` (no `init_by_array`);
//!   `random_sample` is the same 53-bit double; `randint`/`shuffle` use the
//!   masked-rejection bounded integer; `standard_normal` is the legacy polar
//!   Box-Muller with its cached second value.
//!
//! # Where the engine draws
//!
//! The monster code (`engine/monster_*.py`, `engine/projectile_table.py`)
//! draws **no** random numbers. The one draw on the monster path is the
//! player's pain cry when a monster's shot or bite hurts the player:
//! `logic_triggers._apply_player_damage` plays
//! `random.choice(gameplay_sounds.PAIN_SOUNDS)` (three sounds) unless the
//! blow kills -- see [`pain_sound_index`]. The rest of Play's draws are
//! effect phases (`random.random()`), terrain (`np.random.seed` +
//! `shuffle`, `random.uniform`/`choice`) and the lens-water drops.

use fio_math::det;
/// Mersenne Twister state size.
pub const N: usize = 624;
const M: usize = 397;
const MATRIX_A: u32 = 0x9908_b0df;
const UPPER_MASK: u32 = 0x8000_0000;
const LOWER_MASK: u32 = 0x7fff_ffff;

/// The MT19937 core (Matsumoto & Nishimura's reference `mt19937ar.c`).
#[derive(Clone)]
pub struct Mt19937 {
    mt: [u32; N],
    mti: usize,
}

impl std::fmt::Debug for Mt19937 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mt19937").field("mti", &self.mti).finish()
    }
}

impl Mt19937 {
    /// `init_genrand(s)`.
    pub fn new(seed: u32) -> Self {
        let mut m = Mt19937 { mt: [0; N], mti: N };
        m.init_genrand(seed);
        m
    }

    /// `init_by_array(key)`.
    pub fn from_key(key: &[u32]) -> Self {
        let mut m = Mt19937 { mt: [0; N], mti: N };
        m.init_by_array(key);
        m
    }

    pub fn init_genrand(&mut self, s: u32) {
        self.mt[0] = s;
        for i in 1..N {
            let prev = self.mt[i - 1];
            self.mt[i] = 1_812_433_253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(i as u32);
        }
        self.mti = N;
    }

    pub fn init_by_array(&mut self, key: &[u32]) {
        self.init_genrand(19_650_218);
        let len = key.len().max(1);
        let mut i = 1usize;
        let mut j = 0usize;
        let mut k = N.max(len);
        while k > 0 {
            let prev = self.mt[i - 1];
            let kj = key.get(j).copied().unwrap_or(0);
            self.mt[i] = (self.mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_664_525))
                .wrapping_add(kj)
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                self.mt[0] = self.mt[N - 1];
                i = 1;
            }
            if j >= len {
                j = 0;
            }
            k -= 1;
        }
        k = N - 1;
        while k > 0 {
            let prev = self.mt[i - 1];
            self.mt[i] = (self.mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_566_083_941))
                .wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                self.mt[0] = self.mt[N - 1];
                i = 1;
            }
            k -= 1;
        }
        self.mt[0] = 0x8000_0000;
        self.mti = N;
    }

    fn generate(&mut self) {
        let mag = |y: u32| if y & 1 != 0 { MATRIX_A } else { 0 };
        for kk in 0..N - M {
            let y = (self.mt[kk] & UPPER_MASK) | (self.mt[kk + 1] & LOWER_MASK);
            self.mt[kk] = self.mt[kk + M] ^ (y >> 1) ^ mag(y);
        }
        for kk in N - M..N - 1 {
            let y = (self.mt[kk] & UPPER_MASK) | (self.mt[kk + 1] & LOWER_MASK);
            self.mt[kk] = self.mt[kk + M - N] ^ (y >> 1) ^ mag(y);
        }
        let y = (self.mt[N - 1] & UPPER_MASK) | (self.mt[0] & LOWER_MASK);
        self.mt[N - 1] = self.mt[M - 1] ^ (y >> 1) ^ mag(y);
        self.mti = 0;
    }

    /// `genrand_uint32()`.
    pub fn next_u32(&mut self) -> u32 {
        if self.mti >= N {
            self.generate();
        }
        let mut y = self.mt[self.mti];
        self.mti += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// The 53-bit double both generators share (`genrand_res53`).
    pub fn next_f64(&mut self) -> f64 {
        let a = (self.next_u32() >> 5) as f64;
        let b = (self.next_u32() >> 6) as f64;
        (a * 67_108_864.0 + b) * (1.0 / 9_007_199_254_740_992.0)
    }

    /// The raw state: `(key, pos)` as `getstate()` exposes it.
    pub fn state(&self) -> (&[u32; N], usize) {
        (&self.mt, self.mti)
    }
}

/// Bits needed for `n` (`int.bit_length`).
#[inline]
fn bit_length(n: u64) -> u32 {
    64 - n.leading_zeros()
}

/// CPython's `random.Random`.
#[derive(Clone, Debug)]
pub struct PyRandom {
    mt: Mt19937,
}

impl PyRandom {
    /// `random.Random(seed)` / `random.seed(seed)` for an integer seed.
    pub fn new(seed: i128) -> Self {
        let mut a = seed.unsigned_abs();
        let mut key = Vec::new();
        while a != 0 {
            key.push(a as u32);
            a >>= 32;
        }
        if key.is_empty() {
            key.push(0);
        }
        PyRandom {
            mt: Mt19937::from_key(&key),
        }
    }

    pub fn seed(&mut self, seed: i128) {
        *self = PyRandom::new(seed);
    }

    /// `random()`: `[0.0, 1.0)`.
    pub fn random(&mut self) -> f64 {
        self.mt.next_f64()
    }

    /// `getrandbits(k)` for `0 <= k <= 64`.
    pub fn getrandbits(&mut self, k: u32) -> u64 {
        assert!(k <= 64, "getrandbits: k > 64 not ported");
        if k == 0 {
            return 0;
        }
        if k <= 32 {
            return (self.mt.next_u32() >> (32 - k)) as u64;
        }
        // Little-endian 32-bit words; the last one keeps its top bits.
        let lo = self.mt.next_u32() as u64;
        let hi = (self.mt.next_u32() >> (64 - k)) as u64;
        lo | (hi << 32)
    }

    /// `_randbelow(n)` (`_randbelow_with_getrandbits`), `n > 0`.
    pub fn randbelow(&mut self, n: u64) -> u64 {
        if n == 0 {
            return 0;
        }
        let k = bit_length(n);
        let mut r = self.getrandbits(k);
        while r >= n {
            r = self.getrandbits(k);
        }
        r
    }

    /// The index `choice(seq)` picks for a sequence of `len` items.
    pub fn choice_index(&mut self, len: usize) -> usize {
        assert!(len > 0, "Cannot choose from an empty sequence");
        self.randbelow(len as u64) as usize
    }

    pub fn choice<'a, T>(&mut self, seq: &'a [T]) -> &'a T {
        &seq[self.choice_index(seq.len())]
    }

    /// `randrange(start, stop)` (step 1).
    pub fn randrange(&mut self, start: i64, stop: i64) -> i64 {
        let width = stop - start;
        assert!(width > 0, "empty range for randrange");
        start + self.randbelow(width as u64) as i64
    }

    /// `randint(a, b)`: `randrange(a, b + 1)`.
    pub fn randint(&mut self, a: i64, b: i64) -> i64 {
        self.randrange(a, b + 1)
    }

    /// `uniform(a, b)`: `a + (b - a) * random()`.
    pub fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.random()
    }

    /// `shuffle(x)`.
    pub fn shuffle<T>(&mut self, x: &mut [T]) {
        for i in (1..x.len()).rev() {
            let j = self.randbelow(i as u64 + 1) as usize;
            x.swap(i, j);
        }
    }
}

/// NumPy's legacy `RandomState` (what `np.random.seed` / `np.random.*` use).
#[derive(Clone, Debug)]
pub struct NpRandomState {
    mt: Mt19937,
    gauss: Option<f64>,
}

impl NpRandomState {
    /// `RandomState(seed)` / `np.random.seed(seed)`, `0 <= seed < 2**32`.
    pub fn new(seed: u32) -> Self {
        NpRandomState {
            mt: Mt19937::new(seed),
            gauss: None,
        }
    }

    /// Seeding with an array of integers (`init_by_array`).
    pub fn from_array(key: &[u32]) -> Self {
        NpRandomState {
            mt: Mt19937::from_key(key),
            gauss: None,
        }
    }

    pub fn seed(&mut self, seed: u32) {
        *self = NpRandomState::new(seed);
    }

    /// `random_sample()` / `rand()` / `random()`.
    pub fn random_sample(&mut self) -> f64 {
        self.mt.next_f64()
    }

    /// `uniform(low, high)`: `low + (high - low) * random_sample()`.
    pub fn uniform(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.mt.next_f64()
    }

    /// `random_interval(max)`: uniform on `[0, max]` by masked rejection.
    pub fn random_interval(&mut self, max: u64) -> u64 {
        if max == 0 {
            return 0;
        }
        let mut mask = max;
        mask |= mask >> 1;
        mask |= mask >> 2;
        mask |= mask >> 4;
        mask |= mask >> 8;
        mask |= mask >> 16;
        mask |= mask >> 32;
        if max <= 0xffff_ffff {
            loop {
                let v = (self.mt.next_u32() as u64) & mask;
                if v <= max {
                    return v;
                }
            }
        }
        loop {
            let hi = self.mt.next_u32() as u64;
            let lo = self.mt.next_u32() as u64;
            let v = ((hi << 32) | lo) & mask;
            if v <= max {
                return v;
            }
        }
    }

    /// `randint(low, high)` (int64, `high` exclusive): masked rejection on
    /// the range, as the legacy bounded-integer path draws it.
    pub fn randint(&mut self, low: i64, high: i64) -> i64 {
        assert!(high > low, "low >= high");
        let rng = (high - low - 1) as u64;
        low + self.random_interval(rng) as i64
    }

    /// `shuffle(x)` for a one-dimensional sequence.
    pub fn shuffle<T>(&mut self, x: &mut [T]) {
        for i in (1..x.len()).rev() {
            let j = self.random_interval(i as u64) as usize;
            x.swap(i, j);
        }
    }

    /// `standard_normal()` (`legacy_gauss`: polar method, second value cached).
    pub fn standard_normal(&mut self) -> f64 {
        if let Some(g) = self.gauss.take() {
            return g;
        }
        let (x1, x2, r2) = loop {
            let x1 = 2.0 * self.mt.next_f64() - 1.0;
            let x2 = 2.0 * self.mt.next_f64() - 1.0;
            let r2 = x1 * x1 + x2 * x2;
            if r2 < 1.0 && r2 != 0.0 {
                break (x1, x2, r2);
            }
        };
        let f = (-2.0 * det::ln(r2) / r2).sqrt();
        self.gauss = Some(f * x1);
        f * x2
    }
}

/// `engine/gameplay_sounds.py` `PAIN_SOUNDS`.
pub const PAIN_SOUNDS: [&str; 3] = [
    "assets/sounds/pain01.mp3",
    "assets/sounds/pain02.mp3",
    "assets/sounds/pain03.mp3",
];
/// `DEATH_SOUND`, played in place of a pain cry by the blow that kills.
pub const DEATH_SOUND: &str = "assets/sounds/death.mp3";

/// Which pain cry `_apply_player_damage` plays: `random.choice(PAIN_SOUNDS)`
/// -- one `getrandbits(2)` draw, redrawn while it is 3.
pub fn pain_sound_index(rng: &mut PyRandom) -> usize {
    rng.choice_index(PAIN_SOUNDS.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference values: mt19937ar.c's own test output (init_by_array of
    // {0x123, 0x234, 0x345, 0x456}) and the C++11 std::mt19937 default
    // (seed 5489; its 10000th output is 4123659995 by the standard).
    #[test]
    fn mt19937_reference_outputs() {
        let mut m = Mt19937::from_key(&[0x123, 0x234, 0x345, 0x456]);
        let got: Vec<u32> = (0..5).map(|_| m.next_u32()).collect();
        assert_eq!(
            got,
            [1067595299, 955945823, 477289528, 4107218783, 4228976476]
        );
        let mut m = Mt19937::new(5489);
        let got: Vec<u32> = (0..3).map(|_| m.next_u32()).collect();
        assert_eq!(got, [3499211612, 581869302, 3890346734]);
        let mut m = Mt19937::new(5489);
        let mut last = 0;
        for _ in 0..10000 {
            last = m.next_u32();
        }
        assert_eq!(last, 4123659995);
    }
}

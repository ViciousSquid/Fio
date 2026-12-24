//! Advanced's noise texture, byte for byte (`environment._env_noise`):
//! `np.random.default_rng(20261123).integers(0, 256, size=(256, 256, 4),
//! dtype=np.uint8)`, the film grain's (and the clouds' and the occlusion
//! pass's) 256x256 tileable random values.
//!
//! NumPy's stream is reproduced: `SeedSequence` (its entropy pool and
//! `generate_state`), PCG64 (XSL-RR 128/64, seeded as `pcg64_set_seed`), and
//! `integers` for a full byte range, which takes the bytes of each 32-bit
//! draw in turn (`buffered_uint8`), each 64-bit output giving its low then
//! its high half (`pcg64_next32`).

/// `environment._env_noise`'s seed.
pub const SEED: u32 = 20261123;
/// Its size: 256x256 RGBA8.
pub const SIZE: usize = 256;

const INIT_A: u32 = 0x43b0_d7e5;
const MULT_A: u32 = 0x931e_8875;
const INIT_B: u32 = 0x8b51_f9dd;
const MULT_B: u32 = 0x58f3_8ded;
const MIX_MULT_L: u32 = 0xca01_f9dd;
const MIX_MULT_R: u32 = 0x4973_f715;
const POOL: usize = 4;

/// `SeedSequence(seed).generate_state(4, np.uint64)` for a seed that fits
/// one 32-bit word.
pub fn seed_state(seed: u32) -> [u64; 4] {
    let mut hash = INIT_A;
    let mut hashmix = |value: u32| {
        let mut v = value ^ hash;
        hash = hash.wrapping_mul(MULT_A);
        v = v.wrapping_mul(hash);
        v ^ (v >> 16)
    };
    let mix = |x: u32, y: u32| {
        let r = MIX_MULT_L.wrapping_mul(x).wrapping_sub(MIX_MULT_R.wrapping_mul(y));
        r ^ (r >> 16)
    };
    // `mix_entropy`: the entropy (one word) then zeros into the pool.
    let mut pool = [0u32; POOL];
    for (i, p) in pool.iter_mut().enumerate() {
        *p = hashmix(if i == 0 { seed } else { 0 });
    }
    for src in 0..POOL {
        for dst in 0..POOL {
            if src != dst {
                let h = hashmix(pool[src]);
                pool[dst] = mix(pool[dst], h);
            }
        }
    }
    // `generate_state`: eight words cycling over the pool, as four u64
    // (little-endian pairs).
    let mut hash = INIT_B;
    let mut words = [0u32; 8];
    for (i, w) in words.iter_mut().enumerate() {
        let mut v = pool[i % POOL] ^ hash;
        hash = hash.wrapping_mul(MULT_B);
        v = v.wrapping_mul(hash);
        *w = v ^ (v >> 16);
    }
    std::array::from_fn(|i| words[2 * i] as u64 | (words[2 * i + 1] as u64) << 32)
}

/// NumPy's PCG64.
pub struct Pcg64 {
    state: u128,
    inc: u128,
}

const PCG_MULT: u128 = 0x2360_ED05_1FC6_5DA4_4385_DF64_9FCC_F645;

impl Pcg64 {
    /// `PCG64(SeedSequence(seed))`.
    pub fn new(seed: u32) -> Pcg64 {
        let s = seed_state(seed);
        // PCG_128BIT_CONSTANT(high, low): the first word is the high half.
        let init_state = (s[0] as u128) << 64 | s[1] as u128;
        let init_seq = (s[2] as u128) << 64 | s[3] as u128;
        let mut rng = Pcg64 { state: 0, inc: init_seq << 1 | 1 };
        rng.step();
        rng.state = rng.state.wrapping_add(init_state);
        rng.step();
        rng
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(PCG_MULT).wrapping_add(self.inc);
    }

    /// `pcg64_next64`: step, then XSL-RR of the new state.
    pub fn next_u64(&mut self) -> u64 {
        self.step();
        let s = self.state;
        ((s >> 64) as u64 ^ s as u64).rotate_right((s >> 122) as u32)
    }
}

/// The noise texture's bytes, rows in NumPy's order (row 0 first, as
/// `glTexImage2D` takes them).
pub fn noise_bytes() -> Vec<u8> {
    let mut rng = Pcg64::new(SEED);
    let n = SIZE * SIZE * 4;
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        out.extend_from_slice(&rng.next_u64().to_le_bytes());
    }
    out.truncate(n);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values printed by NumPy 2 (`np.random.SeedSequence(20261123)
    /// .generate_state(4, np.uint64)`, and the texture's bytes).
    #[test]
    fn matches_numpy() {
        assert_eq!(
            seed_state(SEED),
            [0x97134637a1e78c33, 0xf350703fc9dfd771, 0x4ed044e4c4401264, 0x650b4124d38d5c53]
        );
        let b = noise_bytes();
        assert_eq!(b.len(), 256 * 256 * 4);
        assert_eq!(b[..16], [51, 206, 129, 235, 71, 53, 74, 11, 0, 48, 134, 145, 74, 104, 154, 60]);
        assert_eq!(b[b.len() - 8..], [77, 160, 238, 168, 115, 150, 110, 92]);
        assert_eq!(b.iter().map(|&v| v as u64).sum::<u64>(), 33429839);
    }
}

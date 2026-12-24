//! Terrains that touch are one surface (`engine/terrain.py`, "Welding";
//! `engine/terrain_set.py`, `weld_terrains`).
//!
//! Near a joined edge a point's height is the weighted mean of every
//! member's own surface there, each weighted by a smoothstep of how far
//! inside it the point is (jittered by low-frequency waves seeded by the
//! member's id), plus each member's sculpt at full height. Python's
//! `_weld_batch`, `_weld_weight`, `_weld_jitter`, `_weld_waves`,
//! `_weld_inside`, `_inside_distance`, `_sculpt_reach`,
//! `_sculpt_heights_batch`.
//!
//! The waves come from `np.random.default_rng(zlib.crc32(id))`: NumPy's
//! `SeedSequence` and `PCG64`, reproduced here.

use std::sync::Arc;

use fio_math::det;

use super::Terrain;

/// `Terrain.WELD_JITTER`.
pub const WELD_JITTER: f64 = 0.9;
/// `Terrain.WELD_WAVES`: (wavelength in half-widths, share of the jitter).
const WELD_WAVES: [(f64, f64); 3] = [(3.5, 0.55), (6.0, 0.3), (10.0, 0.15)];

/// A touching group (`_weld_members`): its terrains in the map's order,
/// each as it is on its own (no weld), and what they share.
#[derive(Debug)]
pub struct Group {
    pub members: Vec<Terrain>,
    /// Each member's place in the map's list.
    pub index: Vec<usize>,
    /// `_weld_blend()`: half the blend's width in world units.
    band: f64,
    /// `_weld_reach()`.
    reach: f64,
    /// `_weld_waves(band)` of each member: `(kx, kz, phase, amplitude)`.
    waves: Vec<[[f64; 4]; 3]>,
}

impl Group {
    pub fn new(members: Vec<Terrain>, index: Vec<usize>) -> Group {
        let band = members
            .iter()
            .map(|m| 0.5 * m.blend_width * m.chunk_size)
            .fold(f64::NEG_INFINITY, py_max);
        let reach = band * (1.0 + WELD_JITTER);
        let waves = members.iter().map(|m| waves(&m.id, band)).collect();
        Group {
            members,
            index,
            band,
            reach,
            waves,
        }
    }

    pub fn band(&self) -> f64 {
        self.band
    }

    pub fn reach(&self) -> f64 {
        self.reach
    }

    pub fn waves(&self, i: usize) -> [[f64; 4]; 3] {
        self.waves[i]
    }

    /// Whether `o` welds the same terrains in the same places, so that only
    /// their own surfaces can make the two differ.
    pub fn same_shape(&self, o: &Group) -> bool {
        self.band == o.band
            && self.waves == o.waves
            && self.members.len() == o.members.len()
            && self
                .members
                .iter()
                .zip(&o.members)
                .all(|(a, b)| a.rect() == b.rect() && a.holes == b.holes)
    }

    /// `_weld_weight(x, z, band)` of member `i`.
    pub(super) fn weight(&self, i: usize, x: f64, z: f64) -> f64 {
        let mut jitter = 0.0;
        for [kx, kz, phase, amplitude] in self.waves[i] {
            jitter += amplitude * det::sin(kx * x + kz * z + phase);
        }
        let d = inside(&self.members[i], x, z) + jitter;
        smoothstep(clip01(0.5 + d / (2.0 * self.band)))
    }
}

/// A terrain's weld: its group, and which member it is.
#[derive(Clone, Debug)]
pub struct Weld {
    pub group: Arc<Group>,
    pub own: usize,
}

impl Weld {
    /// `_weld_batch(x, z, own)` for one `float32` point: `own` (the
    /// terrain's surface there) merged with the group's near a join.
    pub fn merge(&self, x: f32, z: f32, own: f32) -> f32 {
        let g = &*self.group;
        let (mut x, mut z) = (x as f64, z as f64);
        let near = g
            .members
            .iter()
            .enumerate()
            .any(|(i, m)| i != self.own && inside(m, x, z) > -g.reach);
        if !near {
            return own;
        }
        // Points on a shared edge line are put exactly on it.
        let eps = py_max(1e-3, 1e-5 * g.members[self.own].chunk_size);
        for m in &g.members {
            for r in std::iter::once(m.rect()).chain(m.holes.iter().copied()) {
                for line in [r[0], r[1]] {
                    if (x - line).abs() <= eps {
                        x = line;
                    }
                }
                for line in [r[2], r[3]] {
                    if (z - line).abs() <= eps {
                        z = line;
                    }
                }
            }
        }
        let (xf, zf) = (x as f32, z as f32);
        let (mut total, mut weight, mut sculpt) = (0.0f64, 0.0f64, 0.0f64);
        for (i, m) in g.members.iter().enumerate() {
            let w = g.weight(i, x, z);
            if w > 0.0 {
                total += w * m.surface_f32(xf, zf, false) as f64;
                weight += w;
            }
            if m.has_sculpt() {
                let r = smoothstep(clip01(1.0 + inside(m, x, z) / g.band));
                if r > 0.0 {
                    sculpt += r * m.sculpt_part_f32(xf, zf);
                }
            }
        }
        if weight > 0.0 {
            (total / weight + sculpt) as f32
        } else {
            own
        }
    }
}

fn smoothstep(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// `np.clip(t, 0.0, 1.0)`.
fn clip01(t: f64) -> f64 {
    super::style::np_clip(t, 0.0, 1.0)
}

fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// `np.maximum` / `np.minimum`: a NaN wins.
fn np_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if b > a {
        b
    } else {
        a
    }
}

fn np_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if b < a {
        b
    } else {
        a
    }
}

/// `_inside_distance(rect, x, z)`: signed distance into `(x0, x1, z0, z1)`.
pub fn inside_distance(r: [f64; 4], x: f64, z: f64) -> f64 {
    let dx = np_max(np_max(r[0] - x, x - r[1]), 0.0);
    let dz = np_max(np_max(r[2] - z, z - r[3]), 0.0);
    let into = np_min(np_min(x - r[0], r[1] - x), np_min(z - r[2], r[3] - z));
    if dx > 0.0 || dz > 0.0 {
        -det::hypot(dx, dz)
    } else {
        into
    }
}

/// `_weld_inside(x, z)` of a terrain: into its rectangle, out of its holes.
pub fn inside(t: &Terrain, x: f64, z: f64) -> f64 {
    let mut d = inside_distance(t.rect(), x, z);
    for &hole in &t.holes {
        d = np_min(d, -inside_distance(hole, x, z));
    }
    d
}

/// `_weld_waves(band)` of a terrain with id `id`.
fn waves(id: &str, band: f64) -> [[f64; 4]; 3] {
    let mut rng = Pcg64::from_seed(fio_format::crc32::crc32(id.as_bytes()) as u64);
    let jitter = WELD_JITTER * band;
    let two_pi = 2.0 * std::f64::consts::PI;
    let mut out = [[0.0; 4]; 3];
    for (wave, (length, share)) in out.iter_mut().zip(WELD_WAVES) {
        let angle = rng.uniform(0.0, two_pi);
        let k = two_pi / (length * band * rng.uniform(0.85, 1.15));
        let phase = rng.uniform(0.0, two_pi);
        *wave = [
            k * det::cos(angle),
            k * det::sin(angle),
            phase,
            jitter * share,
        ];
    }
    out
}

/// NumPy's `PCG64` seeded through `SeedSequence(seed)`
/// (`np.random.default_rng(seed)` for a seed below 2^64).
pub struct Pcg64 {
    state: u128,
    inc: u128,
}

const PCG_MULT: u128 = 0x2360_ED05_1FC6_5DA4_4385_DF64_9FCC_F645;

impl Pcg64 {
    pub fn from_seed(seed: u64) -> Pcg64 {
        let words = seed_sequence_state(seed);
        let w = |i: usize| (words[2 * i] as u64) | ((words[2 * i + 1] as u64) << 32);
        let initstate = ((w(0) as u128) << 64) | w(1) as u128;
        let initseq = ((w(2) as u128) << 64) | w(3) as u128;
        let mut rng = Pcg64 {
            state: 0,
            inc: (initseq << 1) | 1,
        };
        rng.step();
        rng.state = rng.state.wrapping_add(initstate);
        rng.step();
        rng
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(PCG_MULT).wrapping_add(self.inc);
    }

    /// `random_raw()`.
    pub fn next_u64(&mut self) -> u64 {
        self.step();
        let hi = (self.state >> 64) as u64;
        let lo = self.state as u64;
        (hi ^ lo).rotate_right((hi >> 58) as u32)
    }

    /// `uniform(low, high)`: `low + (high - low) * next_double`.
    pub fn uniform(&mut self, low: f64, high: f64) -> f64 {
        let d = (self.next_u64() >> 11) as f64 * (1.0 / 9007199254740992.0);
        low + (high - low) * d
    }
}

/// `SeedSequence(seed).generate_state(4, np.uint64)` as eight `uint32`
/// words (little-endian pairs).
fn seed_sequence_state(seed: u64) -> [u32; 8] {
    const INIT_A: u32 = 0x43b0d7e5;
    const MULT_A: u32 = 0x931e8875;
    const INIT_B: u32 = 0x8b51f9dd;
    const MULT_B: u32 = 0x58f38ded;
    const MIX_MULT_L: u32 = 0xca01f9dd;
    const MIX_MULT_R: u32 = 0x4973f715;
    const XSHIFT: u32 = 16;
    // `_coerce_to_uint32_array(seed)`: 32-bit words, low first; [0] for 0.
    let mut entropy = vec![seed as u32];
    if seed >> 32 != 0 {
        entropy.push((seed >> 32) as u32);
    }
    let mut hash_const = INIT_A;
    let mut hashmix = |value: u32| -> u32 {
        let mut v = value ^ hash_const;
        hash_const = hash_const.wrapping_mul(MULT_A);
        v = v.wrapping_mul(hash_const);
        v ^ (v >> XSHIFT)
    };
    let mix = |x: u32, y: u32| -> u32 {
        let r = MIX_MULT_L
            .wrapping_mul(x)
            .wrapping_sub(MIX_MULT_R.wrapping_mul(y));
        r ^ (r >> XSHIFT)
    };
    let mut pool = [0u32; 4];
    for (i, p) in pool.iter_mut().enumerate() {
        *p = hashmix(entropy.get(i).copied().unwrap_or(0));
    }
    for src in 0..4 {
        for dst in 0..4 {
            if src != dst {
                let h = hashmix(pool[src]);
                pool[dst] = mix(pool[dst], h);
            }
        }
    }
    for &e in entropy.iter().skip(4) {
        for dst in 0..4 {
            let h = hashmix(e);
            pool[dst] = mix(pool[dst], h);
        }
    }
    let mut hash_const = INIT_B;
    let mut out = [0u32; 8];
    for (i, o) in out.iter_mut().enumerate() {
        let mut v = pool[i % 4] ^ hash_const;
        hash_const = hash_const.wrapping_mul(MULT_B);
        v = v.wrapping_mul(hash_const);
        *o = v ^ (v >> XSHIFT);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcg64_is_numpys_default_rng() {
        // `np.random.default_rng(s).bit_generator.random_raw(...)`.
        let mut r = Pcg64::from_seed(0);
        assert_eq!(
            [r.next_u64(), r.next_u64(), r.next_u64()],
            [
                11749869230777074271,
                4976686463289251617,
                755828109848996024
            ]
        );
        let mut r = Pcg64::from_seed(u32::MAX as u64);
        assert_eq!(
            [r.next_u64(), r.next_u64()],
            [4647538520743280031, 4041050679407036418]
        );
        // `default_rng(zlib.crc32(b'terrain-c'))`: three uniforms, then raw.
        let seed = fio_format::crc32::crc32(b"terrain-c");
        assert_eq!(seed, 3136565043);
        let mut r = Pcg64::from_seed(seed as u64);
        let two_pi = 2.0 * std::f64::consts::PI;
        assert_eq!(
            [
                r.uniform(0.0, two_pi),
                r.uniform(0.0, two_pi),
                r.uniform(0.0, two_pi)
            ],
            [3.64833726842219, 2.107194741182828, 0.9471175195090338]
        );
        assert_eq!(r.next_u64(), 5005763152346587762);
    }
}

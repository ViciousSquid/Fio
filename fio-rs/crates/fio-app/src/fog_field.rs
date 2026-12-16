//! Volumetric fog's density field: the simulation side of `r_fogvolumetric`
//! (the GPU side is `passes/volumetric_fog.rs`).
//!
//! The process, end to end:
//!
//! 1. this module produces a 3D density field ([`FogField`]): a flat grid
//!    of `NX` x `NY` x `NZ` bytes over a world-space box, the density a
//!    height falloff above the map's floor times drifting 3D noise
//!    (seeded value noise, advected by a wind vector over time);
//! 2. the renderer uploads it into a GPU 3D texture (`R8Unorm`, sampled
//!    trilinearly), and only when [`FogField::version`] moved;
//! 3. a fragment shader marches from the camera through the volume, at
//!    half resolution, stopping at the scene's depth;
//! 4. it samples the density at successive positions (jittered start);
//! 5. it accumulates opacity and in-scattered light front to back
//!    ([`march`] is the same arithmetic on the CPU, for the tests).
//!
//! **Where it lives.** The fog's settings are the app's, not the map's or
//! the simulation's (`ViewDistance`, written by the console's `r_fog*`
//! commands and the status bar), and the field depends on nothing in the
//! World: only on time, the camera and the drawn geometry's bounds. So it
//! is a GPU-free module of `fio-app`'s library, held by the [`Scene`]
//! (`scene.volumetric`, `None` while the toggle is off) the way the sprite
//! instances are, stepped by the app's frame and read by the renderer's
//! pass through its `version`. The seam is [`FogField::advance`] (clock,
//! eye, bounds in; a new version out) and the public `data` / `box_lo` /
//! `box_size`: moving it to the simulation thread later is moving one call.
//!
//! **Its box.** The map's bounds where they fit in [`WINDOW`] (most Fio
//! maps: a building or a few rooms), so the box stands still and every
//! cell lies inside the map; on a larger map, along each axis that does
//! not fit, a window of that size centred on the eye, snapped to whole
//! cells and kept inside the bounds, with the density faded to nothing
//! towards a face that is not the map's edge (no wall of fog where the
//! window ends). The cells sit on a world lattice either way, so the
//! pattern does not swim as the window follows the eye. Fog past the
//! window is the distance fog's job (it is opaque before the clip).
//!
//! **Its rate.** [`STEP_HZ`] steps a second, on the clock the app passes
//! (wall time; a scripted `--frames` run's ticks): the field is a pure
//! function of the step's time and the box, so a late frame jumps to the
//! step due rather than replaying the ones it missed. A frame between two
//! steps changes nothing and uploads nothing.
//!
//! [`Scene`]: crate::scene::Scene

/// Cells across x, up y and along z. 64 x 32 x 64 bytes (128 KiB).
pub const NX: usize = 64;
pub const NY: usize = 32;
pub const NZ: usize = 64;
/// Steps a second (the fog's drift rate; not the frame rate).
pub const STEP_HZ: f64 = 20.0;
/// The largest box, world units (x, y, z): about the default view distance
/// across, so 64 units a cell at most.
pub const WINDOW: [f64; 3] = [4096.0, 2048.0, 4096.0];
/// Added around the map's bounds (the fog reaches the outer walls).
pub const MARGIN: f64 = 64.0;

/// The extinction coefficient at density 1, per world unit (`sigma_t`): a
/// mean free path of 250 units in the thickest fog (a room's width of the
/// base density near the floor lets about half the far wall through).
pub const SIGMA_T: f64 = 1.0 / 250.0;
/// Samples along each ray (jittered per pixel).
pub const STEPS: u32 = 48;
/// Henyey-Greenstein asymmetry of the fog's scattering: forward, so a lamp
/// seen through fog glows.
pub const PHASE_G: f64 = 0.55;
/// The march stops once this little of the background shows through.
pub const MIN_TRANSMITTANCE: f64 = 0.01;

/// How the density is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogParams {
    pub seed: u32,
    /// World units a second the noise is carried (x, y, z); the fine
    /// octave drifts at 1.6 times it and across, so the fog changes shape
    /// as well as moving.
    pub wind: [f64; 3],
    /// Height over which the fog thins by e (world units above the floor).
    pub height_scale: f64,
    /// The coarse octave's period (world units); the fine one's is 0.37 of it.
    pub feature: f64,
    /// The density everywhere at the floor, before the noise adds its
    /// patches (0..1).
    pub base: f64,
}

impl Default for FogParams {
    fn default() -> Self {
        FogParams { seed: 0x0f10_f06, wind: [28.0, 2.0, 12.0], height_scale: 260.0, feature: 520.0, base: 0.12 }
    }
}

/// `hash(i, j, k, seed)` in 0..1: a lattice value (integer avalanche, the
/// same on every platform).
fn lattice(i: i64, j: i64, k: i64, seed: u32) -> f64 {
    let mut h = (i as u32).wrapping_mul(0x8da6_b343)
        ^ (j as u32).wrapping_mul(0xd816_3841)
        ^ (k as u32).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h >> 8) as f64 / (1u32 << 24) as f64
}

/// Value noise in 0..1 at `p` (lattice units), quintic-smoothed.
fn value_noise(p: [f64; 3], seed: u32) -> f64 {
    let fl = p.map(f64::floor);
    let f = [0, 1, 2].map(|k| p[k] - fl[k]);
    let s = f.map(|t| t * t * t * (t * (t * 6.0 - 15.0) + 10.0));
    let [i, j, k] = fl.map(|v| v as i64);
    let v = |a: i64, b: i64, c: i64| lattice(i + a, j + b, k + c, seed);
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let x00 = lerp(v(0, 0, 0), v(1, 0, 0), s[0]);
    let x10 = lerp(v(0, 1, 0), v(1, 1, 0), s[0]);
    let x01 = lerp(v(0, 0, 1), v(1, 0, 1), s[0]);
    let x11 = lerp(v(0, 1, 1), v(1, 1, 1), s[0]);
    lerp(lerp(x00, x10, s[1]), lerp(x01, x11, s[1]), s[2])
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The height falloff at world height `y` over a floor at `floor`: 1 at
/// the floor and below, `1/e` one `height_scale` up.
pub fn height_falloff(y: f64, floor: f64, params: &FogParams) -> f64 {
    (-(y - floor).max(0.0) / params.height_scale.max(1.0)).exp()
}

/// The drifting noise at world point `p` at time `t` (0..1).
pub fn drift_noise(p: [f64; 3], t: f64, params: &FogParams) -> f64 {
    let w = params.wind;
    let coarse = params.feature.max(1.0);
    let fine = coarse * 0.37;
    let a = [0, 1, 2].map(|k| (p[k] - w[k] * t) / coarse);
    // The fine octave: faster, and turned across the wind.
    let b = [(p[0] - 1.6 * w[0] * t + 0.8 * w[2] * t) / fine, (p[1] - 1.6 * w[1] * t) / fine, (p[2] - 1.6 * w[2] * t - 0.8 * w[0] * t) / fine];
    0.65 * value_noise(a, params.seed) + 0.35 * value_noise(b, params.seed ^ 0x5bd1_e995)
}

/// The fog's density at world point `p` at time `t`, in 0..1: the height
/// falloff times the base plus the noise's patches.
pub fn density(p: [f64; 3], t: f64, floor: f64, params: &FogParams) -> f64 {
    let h = height_falloff(p[1], floor, params);
    if h < 1.0 / 1024.0 {
        return 0.0;
    }
    let patch = smoothstep(0.32, 0.78, drift_noise(p, t, params));
    (h * (params.base + (1.0 - params.base) * patch)).clamp(0.0, 1.0)
}

/// The box for `eye` and the drawn bounds: (low corner, size, whether each
/// face fades: `[x-, x+, y-, y+, z-, z+]`).
pub fn place_box(eye: [f64; 3], bounds: ([f64; 3], [f64; 3])) -> ([f64; 3], [f64; 3], [bool; 6]) {
    let n = [NX, NY, NZ];
    let mut lo = [0.0; 3];
    let mut size = [0.0; 3];
    let mut fade = [false; 6];
    let empty = (0..3).any(|k| !(bounds.0[k] <= bounds.1[k]));
    for k in 0..3 {
        let (blo, bhi) = if empty { (f64::NEG_INFINITY, f64::INFINITY) } else { (bounds.0[k] - MARGIN, bounds.1[k] + MARGIN) };
        if bhi - blo <= WINDOW[k] {
            lo[k] = blo;
            size[k] = bhi - blo;
            continue;
        }
        let cell = WINDOW[k] / n[k] as f64;
        // Centred on the eye, on whole cells of the world lattice, then
        // kept inside the bounds.
        let mut start = ((eye[k] - WINDOW[k] * 0.5) / cell).round() * cell;
        if start < blo {
            start = blo;
        }
        if start + WINDOW[k] > bhi {
            start = bhi - WINDOW[k];
        }
        lo[k] = start;
        size[k] = WINDOW[k];
        fade[2 * k] = start > blo;
        fade[2 * k + 1] = start + WINDOW[k] < bhi;
    }
    (lo, size, fade)
}

/// One octave's noise coordinates at the cell centres, per axis: the
/// lattice index (`floor`) and the quintic-smoothed fraction, exactly as
/// [`value_noise`] makes them for each sample.
struct NoiseAxes {
    index: [Vec<i64>; 3],
    weight: [Vec<f64>; 3],
}

impl NoiseAxes {
    fn new(n: [usize; 3], coord: impl Fn(usize, usize) -> f64) -> NoiseAxes {
        let axis = |k: usize| {
            let mut index = Vec::with_capacity(n[k]);
            let mut weight = Vec::with_capacity(n[k]);
            for i in 0..n[k] {
                let p = coord(k, i);
                let fl = p.floor();
                let f = p - fl;
                index.push(fl as i64);
                weight.push(f * f * f * (f * (f * 6.0 - 15.0) + 10.0));
            }
            (index, weight)
        };
        let [(ix, wx), (iy, wy), (iz, wz)] = [axis(0), axis(1), axis(2)];
        NoiseAxes { index: [ix, iy, iz], weight: [wx, wy, wz] }
    }
}

/// [`lattice`] at every corner an octave's cells touch: the lowest index
/// per axis and the values, x fastest.
struct LatticeTable {
    lo: [i64; 3],
    dims: [usize; 3],
    values: Vec<f64>,
}

impl LatticeTable {
    fn new(axes: &NoiseAxes, seed: u32) -> LatticeTable {
        let range = |k: usize| {
            let v = &axes.index[k];
            let (a, b) = (*v.iter().min().unwrap_or(&0), *v.iter().max().unwrap_or(&0));
            (a, (b - a + 2) as usize)
        };
        let [(lx, nx), (ly, ny), (lz, nz)] = [range(0), range(1), range(2)];
        let mut values = Vec::with_capacity(nx * ny * nz);
        for k in 0..nz as i64 {
            for j in 0..ny as i64 {
                for i in 0..nx as i64 {
                    values.push(lattice(lx + i, ly + j, lz + k, seed));
                }
            }
        }
        LatticeTable { lo: [lx, ly, lz], dims: [nx, ny, nz], values }
    }

    /// [`value_noise`] at cell `(x, y, z)`: the same blends in the same order.
    fn noise(&self, axes: &NoiseAxes, x: usize, y: usize, z: usize) -> f64 {
        let i = (axes.index[0][x] - self.lo[0]) as usize;
        let j = (axes.index[1][y] - self.lo[1]) as usize;
        let k = (axes.index[2][z] - self.lo[2]) as usize;
        let s = [axes.weight[0][x], axes.weight[1][y], axes.weight[2][z]];
        let [nx, ny, _] = self.dims;
        let v = |a: usize, b: usize, c: usize| self.values[((k + c) * ny + j + b) * nx + i + a];
        let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
        let x00 = lerp(v(0, 0, 0), v(1, 0, 0), s[0]);
        let x10 = lerp(v(0, 1, 0), v(1, 1, 0), s[0]);
        let x01 = lerp(v(0, 0, 1), v(1, 0, 1), s[0]);
        let x11 = lerp(v(0, 1, 1), v(1, 1, 1), s[0]);
        lerp(lerp(x00, x10, s[1]), lerp(x01, x11, s[1]), s[2])
    }
}

/// The density field the renderer uploads (see the module docs).
pub struct FogField {
    pub params: FogParams,
    /// Bumped by every step that regenerated the field: the renderer
    /// uploads when it differs from the one it holds.
    pub version: u64,
    /// The step the field was made at (`None`: never made).
    step: Option<i64>,
    /// Its time in seconds (`step / STEP_HZ`).
    pub time: f64,
    /// The box: low corner and size, world units.
    pub box_lo: [f64; 3],
    pub box_size: [f64; 3],
    /// The floor the height falloff starts from (the bounds' lowest y).
    pub floor: f64,
    /// `NX * NY * NZ` densities, 0..255, x fastest, then y, then z (a 3D
    /// texture's rows and slices: `(z * NY + y) * NX + x`), each the
    /// density at its cell's centre.
    pub data: Vec<u8>,
}

impl FogField {
    pub fn new(params: FogParams) -> FogField {
        FogField {
            params,
            version: 0,
            step: None,
            time: 0.0,
            box_lo: [0.0; 3],
            box_size: [1.0; 3],
            floor: 0.0,
            data: vec![0; NX * NY * NZ],
        }
    }

    /// Step to `clock` (seconds): when a new step is due (or the field was
    /// never made), place the box for `eye` and `bounds`, regenerate the
    /// field and bump `version`; otherwise do nothing. Returns whether it
    /// stepped.
    pub fn advance(&mut self, clock: f64, eye: [f64; 3], bounds: ([f64; 3], [f64; 3])) -> bool {
        let step = (clock.max(0.0) * STEP_HZ).floor() as i64;
        if self.step == Some(step) {
            return false;
        }
        self.step = Some(step);
        self.time = step as f64 / STEP_HZ;
        let (lo, size, fade) = place_box(eye, bounds);
        self.box_lo = lo;
        self.box_size = size;
        self.floor = if bounds.0[1] <= bounds.1[1] { bounds.0[1] } else { eye[1] - 64.0 };
        self.generate(fade);
        self.version += 1;
        true
    }

    /// Fill `data` for the current time and box: rows (one y of one z) on
    /// the worker pool, each a pure function of its index, so the bytes do
    /// not depend on the thread count.
    ///
    /// The same numbers as [`density`] at every cell centre, bit for bit
    /// (test `the_fast_field_is_density_at_every_cell_centre`), without its
    /// per-sample work: each octave's noise coordinate along an axis
    /// depends on that axis's cell alone, so its lattice index and smoothed
    /// weight are made once per column, row and slice ([`NoiseAxes`]), the
    /// lattice values once per corner the box touches ([`LatticeTable`]),
    /// and the height falloff once per layer. A cell is then two trilinear
    /// blends of table values.
    fn generate(&mut self, fade: [bool; 6]) {
        let (lo, size, t, floor, params) = (self.box_lo, self.box_size, self.time, self.floor, self.params);
        let n = [NX, NY, NZ];
        let centre = |k: usize, i: usize| lo[k] + (i as f64 + 0.5) * size[k] / n[k] as f64;
        // The fade towards a window's inner faces: the last eighth of the box.
        let ramp = |k: usize, i: usize| {
            let u = (i as f64 + 0.5) / n[k] as f64;
            let low = if fade[2 * k] { smoothstep(0.0, 0.125, u) } else { 1.0 };
            let high = if fade[2 * k + 1] { smoothstep(0.0, 0.125, 1.0 - u) } else { 1.0 };
            low * high
        };
        let fx: Vec<f64> = (0..NX).map(|i| ramp(0, i)).collect();
        let fy: Vec<f64> = (0..NY).map(|i| ramp(1, i)).collect();
        let fz: Vec<f64> = (0..NZ).map(|i| ramp(2, i)).collect();
        let heights: Vec<f64> = (0..NY).map(|y| height_falloff(centre(1, y), floor, &params)).collect();
        // `drift_noise`'s two octaves, axis by axis (the same expressions).
        let w = params.wind;
        let coarse = params.feature.max(1.0);
        let fine = coarse * 0.37;
        let octave_a = NoiseAxes::new(n, |k, i| (centre(k, i) - w[k] * t) / coarse);
        let octave_b = NoiseAxes::new(n, |k, i| {
            let p = centre(k, i);
            match k {
                0 => (p - 1.6 * w[0] * t + 0.8 * w[2] * t) / fine,
                1 => (p - 1.6 * w[1] * t) / fine,
                _ => (p - 1.6 * w[2] * t - 0.8 * w[0] * t) / fine,
            }
        });
        let table_a = LatticeTable::new(&octave_a, params.seed);
        let table_b = LatticeTable::new(&octave_b, params.seed ^ 0x5bd1_e995);
        let base = params.base;
        let mut rows: Vec<&mut [u8]> = self.data.chunks_mut(NX).collect();
        fio_par::for_each_mut(&mut rows, 256, |r, row| {
            let (z, y) = (r / NY, r % NY);
            let h = heights[y];
            if h < 1.0 / 1024.0 {
                row.fill(0);
                return;
            }
            let outer = fy[y] * fz[z];
            for (x, out) in row.iter_mut().enumerate() {
                let noise = 0.65 * table_a.noise(&octave_a, x, y, z) + 0.35 * table_b.noise(&octave_b, x, y, z);
                let patch = smoothstep(0.32, 0.78, noise);
                let d = (h * (base + (1.0 - base) * patch)).clamp(0.0, 1.0) * outer * fx[x];
                *out = (d * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        });
    }

    /// The bytes' density (0..1) at cell `(x, y, z)`.
    pub fn at(&self, x: usize, y: usize, z: usize) -> f64 {
        self.data[(z * NY + y) * NX + x] as f64 / 255.0
    }
}

/// Henyey-Greenstein's phase for the cosine `cos` between the light's
/// travel and the eye's view, scaled so an isotropic medium is 1 (the
/// shader's `phase_hg`).
pub fn phase_hg(cos: f64, g: f64) -> f64 {
    let g2 = g * g;
    (1.0 - g2) / (1.0 + g2 - 2.0 * g * cos).max(1e-6).powf(1.5)
}

/// Luminance weights (Rec. 709) for the baked lamps' mean direction.
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

/// The lamps' light at one cell of the field, baked when a light changes
/// rather than summed lamp by lamp at every step of every ray (the shader's
/// `fog_bake`): the light the lamps bring, and the luminance-weighted mean
/// of the directions to them. That mean is a unit vector where one lamp
/// lights the cell, and shorter where lamps on different sides share it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BakedLamps {
    pub light: [f64; 3],
    pub mean_dir: [f64; 3],
}

/// Bake one cell from its lamps: each lamp's light there (fall-off taken)
/// and the unit direction from the cell to it.
pub fn bake_lamps(lamps: impl IntoIterator<Item = ([f64; 3], [f64; 3])>) -> BakedLamps {
    let mut light = [0.0; 3];
    let mut dir = [0.0; 3];
    let mut weight = 0.0;
    for (l, d) in lamps {
        let lum = l[0] * LUMA[0] + l[1] * LUMA[1] + l[2] * LUMA[2];
        for k in 0..3 {
            light[k] += l[k];
            dir[k] += lum * d[k];
        }
        weight += lum;
    }
    let mean_dir = dir.map(|v| v / weight.max(1e-6));
    BakedLamps { light, mean_dir }
}

/// The light a baked cell scatters towards the eye along the view ray `rd`
/// (the shader's march): one Henyey-Greenstein lobe about the mean
/// direction, its `g` scaled by the mean's length, so one lamp gives
/// exactly the unbaked glow and lamps from opposite sides an even one.
/// Averaged over all view directions it keeps the lamps' light.
pub fn baked_scatter(b: &BakedLamps, rd: [f64; 3], g: f64) -> [f64; 3] {
    let len = (b.mean_dir[0].powi(2) + b.mean_dir[1].powi(2) + b.mean_dir[2].powi(2)).sqrt().min(1.0);
    let cos = if len > 1e-9 {
        (rd[0] * b.mean_dir[0] + rd[1] * b.mean_dir[1] + rd[2] * b.mean_dir[2]) / len
    } else {
        0.0
    };
    let ph = phase_hg(cos.clamp(-1.0, 1.0), g * len);
    b.light.map(|v| v * ph)
}

/// The same light summed lamp by lamp, each with its own lobe (the march
/// before lamps were baked): the reference [`baked_scatter`] approximates.
pub fn unbaked_scatter(lamps: &[([f64; 3], [f64; 3])], rd: [f64; 3], g: f64) -> [f64; 3] {
    let mut out = [0.0; 3];
    for (l, d) in lamps {
        let ph = phase_hg(rd[0] * d[0] + rd[1] * d[1] + rd[2] * d[2], g);
        for k in 0..3 {
            out[k] += l[k] * ph;
        }
    }
    out
}

/// One ray's march, as the shader does it: for each sample, its density
/// `rho` and the light it scatters towards the eye, over steps of `ds`
/// world units. Per step `alpha = 1 - exp(-sigma_t * rho * ds)`, composited
/// front to back (`colour += T * alpha * light`, `T *= 1 - alpha`), stopping
/// once `T` is below [`MIN_TRANSMITTANCE`]. Returns (in-scattered light,
/// transmittance): the background is seen as `background * T + light`.
pub fn march(samples: impl IntoIterator<Item = (f64, [f64; 3])>, sigma_t: f64, ds: f64) -> ([f64; 3], f64) {
    let mut colour = [0.0; 3];
    let mut t = 1.0;
    for (rho, light) in samples {
        let alpha = 1.0 - (-sigma_t * rho * ds).exp();
        for k in 0..3 {
            colour[k] += t * alpha * light[k];
        }
        t *= 1.0 - alpha;
        if t < MIN_TRANSMITTANCE {
            break;
        }
    }
    (colour, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: ([f64; 3], [f64; 3]) = ([-1000.0, 0.0, -800.0], [1200.0, 600.0, 900.0]);

    #[test]
    fn the_field_is_deterministic_and_the_same_on_any_number_of_threads() {
        let eye = [100.0, 80.0, 50.0];
        let mut a = FogField::new(FogParams::default());
        let mut b = FogField::new(FogParams::default());
        a.advance(1.25, eye, BOUNDS);
        fio_par::with_threads(1, || b.advance(1.25, eye, BOUNDS));
        assert_eq!(a.data, b.data);
        assert_eq!((a.box_lo, a.box_size), (b.box_lo, b.box_size));
        // Another seed, another fog.
        let mut c = FogField::new(FogParams { seed: 7, ..Default::default() });
        c.advance(1.25, eye, BOUNDS);
        assert_ne!(a.data, c.data);
        // It drifts: a later step differs.
        let first = a.data.clone();
        a.advance(1.30, eye, BOUNDS);
        assert_ne!(a.data, first);
    }

    #[test]
    fn the_version_moves_only_when_a_step_is_due() {
        let eye = [0.0, 50.0, 0.0];
        let mut f = FogField::new(FogParams::default());
        assert_eq!(f.version, 0);
        assert!(f.advance(0.0, eye, BOUNDS), "the first call makes the field");
        assert_eq!(f.version, 1);
        // Frames between two steps (20 Hz: every 0.05 s) change nothing.
        for clock in [0.001, 0.02, 0.049] {
            let before = f.data.clone();
            assert!(!f.advance(clock, eye, BOUNDS));
            assert_eq!((f.version, &f.data), (1, &before));
        }
        assert!(f.advance(0.05, eye, BOUNDS));
        assert_eq!(f.version, 2);
        // A long frame jumps to the step due, once.
        assert!(f.advance(3.0, eye, BOUNDS));
        assert_eq!((f.version, f.time), (3, 3.0));
        assert!(!f.advance(3.01, eye, BOUNDS));
    }

    #[test]
    fn densities_are_in_range_thicker_low_and_patchy() {
        let p = FogParams::default();
        let mut lo_sum = 0.0;
        let mut hi_sum = 0.0;
        for i in 0..400 {
            let x = i as f64 * 37.3 - 7000.0;
            let z = i as f64 * -19.1 + 300.0;
            for (t, y) in [(0.0, -50.0), (4.5, 30.0), (100.0, 700.0), (1e4, 2500.0)] {
                let d = density([x, y, z], t, 0.0, &p);
                assert!((0.0..=1.0).contains(&d), "{d}");
            }
            lo_sum += density([x, 20.0, z], 2.0, 0.0, &p);
            hi_sum += density([x, 600.0, z], 2.0, 0.0, &p);
        }
        assert!(lo_sum > 4.0 * hi_sum, "{lo_sum} vs {hi_sum}");
        let mut f = FogField::new(p);
        f.advance(2.0, [0.0, 50.0, 0.0], BOUNDS);
        assert_eq!(f.data.len(), NX * NY * NZ);
        let (min, max) = (f.data.iter().min().unwrap(), f.data.iter().max().unwrap());
        assert!(*max > 100 && *min < 20, "{min}..{max}");
        // The bottom layer is thicker than the top one.
        let layer = |y: usize| (0..NZ).flat_map(|z| (0..NX).map(move |x| (x, z))).map(|(x, z)| f.at(x, y, z)).sum::<f64>();
        assert!(layer(0) > 3.0 * layer(NY - 1));
    }

    #[test]
    fn the_box_is_the_map_where_it_fits_and_a_snapped_window_where_not() {
        let (lo, size, fade) = place_box([0.0; 3], BOUNDS);
        assert_eq!(lo, [-1064.0, -64.0, -864.0]);
        assert_eq!(size, [2328.0, 728.0, 1828.0]);
        assert_eq!(fade, [false; 6]);
        // A wide map: x follows the eye on whole cells, inside the bounds.
        let wide = ([-20000.0, 0.0, -100.0], [20000.0, 300.0, 100.0]);
        let (lo, size, fade) = place_box([1000.0, 0.0, 0.0], wide);
        let cell = WINDOW[0] / NX as f64;
        assert_eq!(size[0], WINDOW[0]);
        assert_eq!(lo[0] / cell, (lo[0] / cell).round());
        assert!(lo[0] <= 1000.0 - 1900.0 && lo[0] + size[0] >= 1000.0 + 1900.0);
        assert_eq!(fade, [true, true, false, false, false, false]);
        // At the map's edge the window stops there and that face does not fade.
        let (lo, _, fade) = place_box([-19990.0, 0.0, 0.0], wide);
        assert_eq!(lo[0], -20064.0);
        assert_eq!(&fade[..2], &[false, true]);
    }

    #[test]
    fn compositing_matches_beer_lambert_on_a_constant_slab() {
        // A slab of constant density rho, length L, lit evenly by `light`:
        // T = exp(-sigma_t * rho * L), and the light it adds is
        // light * (1 - T), whatever the step count.
        let (rho, len, light) = (0.6, 900.0, [0.8, 0.5, 0.2]);
        let want_t = (-SIGMA_T * rho * len).exp();
        for steps in [1usize, 7, 48, 500] {
            let ds = len / steps as f64;
            let (c, t) = march(std::iter::repeat((rho, light)).take(steps), SIGMA_T, ds);
            assert!((t - want_t).abs() < 1e-12, "{steps}: {t} vs {want_t}");
            for k in 0..3 {
                let want = light[k] * (1.0 - want_t);
                assert!((c[k] - want).abs() < 1e-12, "{steps}: {c:?}");
            }
        }
        // An opaque slab stops early, its transmittance under the cut-off.
        let (_, t) = march(std::iter::repeat((1.0, [1.0; 3])).take(10_000), SIGMA_T, 50.0);
        assert!(t < MIN_TRANSMITTANCE && t > MIN_TRANSMITTANCE * (-SIGMA_T * 50.0).exp() * 0.999);
        // No fog: everything shows through, nothing is added.
        assert_eq!(march(std::iter::repeat((0.0, [1.0; 3])).take(48), SIGMA_T, 10.0), ([0.0; 3], 1.0));
    }

    #[test]
    fn the_phase_function_scatters_forward_and_is_one_when_isotropic() {
        assert!((phase_hg(0.3, 0.0) - 1.0).abs() < 1e-12);
        let g = PHASE_G;
        assert!(phase_hg(1.0, g) > 5.0 * phase_hg(-1.0, g));
        // Normalised: its mean over the sphere is 1.
        let n = 20_000;
        let mean = (0..n).map(|i| phase_hg(-1.0 + (i as f64 + 0.5) * 2.0 / n as f64, g)).sum::<f64>() / n as f64;
        assert!((mean - 1.0).abs() < 1e-3, "{mean}");
    }

    /// Evenly spread unit vectors (a Fibonacci sphere).
    fn sphere(n: usize) -> Vec<[f64; 3]> {
        let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
        (0..n)
            .map(|i| {
                let y = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
                let r = (1.0 - y * y).sqrt();
                let a = golden * i as f64;
                [r * a.cos(), y, r * a.sin()]
            })
            .collect()
    }

    fn unit(v: [f64; 3]) -> [f64; 3] {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|c| c / l)
    }

    #[test]
    fn one_baked_lamp_glows_exactly_as_the_lamp_itself() {
        let lamp = ([3.0, 2.0, 0.5], unit([0.3, -0.2, 0.9]));
        let b = bake_lamps([lamp]);
        for rd in sphere(200) {
            let (baked, direct) = (baked_scatter(&b, rd, PHASE_G), unbaked_scatter(&[lamp], rd, PHASE_G));
            for k in 0..3 {
                assert!((baked[k] - direct[k]).abs() < 1e-9 * direct[k].max(1.0), "{rd:?}: {baked:?} vs {direct:?}");
            }
        }
    }

    #[test]
    fn lamps_on_opposite_sides_bake_to_an_even_glow() {
        let lamps = [([1.0; 3], [1.0, 0.0, 0.0]), ([1.0; 3], [-1.0, 0.0, 0.0])];
        let b = bake_lamps(lamps);
        for rd in sphere(50) {
            assert!(baked_scatter(&b, rd, PHASE_G).iter().all(|v| (v - 2.0).abs() < 1e-9));
        }
        // No lamps: no light, and no division by zero.
        assert_eq!(baked_scatter(&bake_lamps([]), [0.0, 0.0, 1.0], PHASE_G), [0.0; 3]);
    }

    #[test]
    fn baking_keeps_the_light_and_dims_only_the_glow_of_shared_cells() {
        // Two lamps a right angle apart, one brighter and warmer.
        let lamps = [([2.0, 1.5, 1.0], [1.0, 0.0, 0.0]), ([0.6, 0.7, 1.0], [0.0, 0.0, 1.0])];
        let b = bake_lamps(lamps);
        let dirs = sphere(40_000);
        let mean = |f: &dyn Fn([f64; 3]) -> [f64; 3]| {
            let mut m = [0.0; 3];
            for &rd in &dirs {
                let v = f(rd);
                for k in 0..3 {
                    m[k] += v[k] / dirs.len() as f64;
                }
            }
            m
        };
        // Over every view direction, both give the lamps' whole light.
        let (baked, direct) = (mean(&|rd| baked_scatter(&b, rd, PHASE_G)), mean(&|rd| unbaked_scatter(&lamps, rd, PHASE_G)));
        for k in 0..3 {
            let total = lamps[0].0[k] + lamps[1].0[k];
            assert!((baked[k] - total).abs() < 5e-3 * total, "baked {baked:?}");
            assert!((direct[k] - total).abs() < 5e-3 * total, "direct {direct:?}");
        }
        // Looking straight into the brighter lamp: a glow, a little less.
        let into = [1.0, 0.0, 0.0];
        let (b1, d1) = (baked_scatter(&b, into, PHASE_G)[1], unbaked_scatter(&lamps, into, PHASE_G)[1]);
        assert!(b1 < d1 && b1 > 0.3 * d1, "{b1} vs {d1}");
    }

    #[test]
    fn the_fast_field_is_density_at_every_cell_centre() {
        // `generate`'s tables give `density`'s numbers bit for bit, for a
        // box that fits, a window with fading faces, late times and another
        // seed (negative lattice indices included).
        let wide = ([-20000.0, -900.0, -100.0], [20000.0, 300.0, 100.0]);
        for (params, clock, eye, bounds) in [
            (FogParams::default(), 1.25, [100.0, 80.0, 50.0], BOUNDS),
            (FogParams::default(), 9876.5, [1000.0, 0.0, 0.0], wide),
            (FogParams { seed: 7, wind: [-40.0, 3.0, 90.0], ..Default::default() }, 33.3, [0.0; 3], BOUNDS),
        ] {
            let mut f = FogField::new(params);
            f.advance(clock, eye, bounds);
            let (_, _, fade) = place_box(eye, bounds);
            let n = [NX, NY, NZ];
            let centre = |k: usize, i: usize| f.box_lo[k] + (i as f64 + 0.5) * f.box_size[k] / n[k] as f64;
            let ramp = |k: usize, i: usize| {
                let u = (i as f64 + 0.5) / n[k] as f64;
                let low = if fade[2 * k] { smoothstep(0.0, 0.125, u) } else { 1.0 };
                let high = if fade[2 * k + 1] { smoothstep(0.0, 0.125, 1.0 - u) } else { 1.0 };
                low * high
            };
            for z in 0..NZ {
                for y in 0..NY {
                    for x in 0..NX {
                        let p = [centre(0, x), centre(1, y), centre(2, z)];
                        let d = density(p, f.time, f.floor, &params) * (ramp(1, y) * ramp(2, z)) * ramp(0, x);
                        let want = (d * 255.0).round().clamp(0.0, 255.0) as u8;
                        assert_eq!(f.data[(z * NY + y) * NX + x], want, "({x}, {y}, {z}) at {clock}");
                    }
                }
            }
        }
    }
}

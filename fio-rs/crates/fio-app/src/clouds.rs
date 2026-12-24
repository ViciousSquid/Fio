//! The cloud layer (`hd_clouds` and the keys after it), GPU-free: its
//! settings, its noise ([`noise`]) and, over a panorama, where the picture
//! is sky and what light its own clouds have ([`measure`]).
//!
//! One layer for every sky and both renderers: `passes/atmosphere.rs` has
//! its shader (`CLOUD_WGSL`) and draws it over the procedural sky,
//! `passes/sky.rs` over a panorama or the plain background.

use std::f64::consts::PI;

use fio_sim::hd_sky::HdSky;

/// `Environment.cloud_height`, `cloud_size`: the ceiling the clouds are on,
/// and how large one is.
pub const HEIGHT: f64 = 2600.0;
pub const SIZE: f64 = 5200.0;

/// A map's cloud layer; there is none at no cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clouds {
    pub cover: f64,
    pub softness: f64,
    /// World units a second, x and z.
    pub wind: [f64; 2],
    /// How dark their shadows are (0 without a sun).
    pub shadows: f64,
    /// Toward the sun, and whether it is the author's (over a panorama the
    /// picture's own is used else).
    pub sun: [f64; 3],
    pub sun_set: bool,
    /// Its author switched it on: Classic draws it too. (A procedural sky
    /// from before the switch has clouds in Advanced alone, as it had.)
    pub set: bool,
}

impl Clouds {
    pub fn of(hd: &HdSky, sun: [f64; 3]) -> Option<Clouds> {
        (hd.has_clouds() && hd.cloud_cover > 0.0).then(|| Clouds {
            cover: hd.cloud_cover,
            softness: hd.cloud_softness.max(0.01),
            wind: [hd.wind_x, hd.wind_z],
            shadows: if hd.sun { hd.cloud_shadows } else { 0.0 },
            sun,
            sun_set: hd.sun,
            set: hd.clouds.is_some(),
        })
    }

    /// How far they have drifted at `time`, in clouds.
    pub fn drift(&self, time: f64) -> [f64; 2] {
        self.wind.map(|w| w * time / SIZE)
    }

    /// How far the shapes have swayed against their puffs: what one read
    /// has to change them by as they go.
    pub fn sway(&self, time: f64) -> f64 {
        let [x, z] = self.drift(time);
        0.9 * (x.hypot(z) * 2.2).sin()
    }
}

/// What a channel of the noise holds: -`RANGE`..`RANGE` as 0..255.
pub const RANGE: f64 = 3.0;
/// Texels a side of the noise.
pub const NOISE: usize = 512;
/// Clouds across it.
pub const TILE: f64 = 5.6;
/// How far toward the sun its light is taken from, in clouds.
pub const STEP: f64 = 0.24;

/// The clouds' noise, every mip level of it. It tiles. Four numbers a texel,
/// so that one read is a cloud: large soft shapes with puffed edges and the
/// puffs on them, each of mean 0 and deviation 1; and how much the shapes
/// change along x and along z over [`STEP`], for the light toward the sun,
/// wherever it is.
pub fn noise() -> Vec<Vec<[u8; 4]>> {
    let n = NOISE;
    let (shapes, puffs) = std::thread::scope(|s| {
        let puffs = s.spawn(|| {
            let sizes = [(18, 0.42), (36, 0.32), (72, 0.26), (144, 0.2)];
            let round = evened(cells(n, &sizes, 40));
            let v = mixed(round, 0.6, evened(waves(n, 15, 4, 0.75, 50)), 0.8);
            // (A soft end to how much they add.)
            evened(v.iter().map(|v| (v / 1.3).tanh()).collect())
                .into_iter()
                .map(|v| v.min(1.5))
                .collect::<Vec<_>>()
        });
        let round = evened(cells(n, &[(8, 0.6), (16, 0.28), (32, 0.14)], 20));
        let shapes = mixed(evened(waves(n, 4, 5, 0.55, 30)), 0.75, round, 0.62);
        (shapes, puffs.join().expect("the clouds' puffs"))
    });
    let step = (STEP / TILE * n as f64).round() as usize;
    let at = |x: usize, y: usize| shapes[(y % n) * n + x % n];
    let mut fine: Vec<[f64; 4]> = (0..n * n)
        .map(|i| {
            let (x, y) = (i % n, i / n);
            let along = (at(x + step, y) - at(x + n - step, y)) / 2.0;
            let down = (at(x, y + step) - at(x, y + n - step)) / 2.0;
            [shapes[i], puffs[i], along, down]
        })
        .collect();
    let mut levels = Vec::new();
    let mut m = n;
    loop {
        let byte = |v: f64| ((v / RANGE).clamp(-1.0, 1.0) * 127.5 + 127.5).round() as u8;
        levels.push(fine.iter().map(|t| t.map(byte)).collect());
        if m == 1 {
            return levels;
        }
        let above = std::mem::take(&mut fine);
        let half = m / 2;
        fine = (0..half * half)
            .map(|i| {
                let o = (i / half) * 2 * m + i % half * 2;
                let four = [o, o + 1, o + m, o + m + 1].map(|k| above[k]);
                std::array::from_fn(|c| four.iter().map(|t| t[c]).sum::<f64>() / 4.0)
            })
            .collect();
        m = half;
    }
}

/// The clouds' noise made on a thread of its own, once a map has clouds: a
/// frame or a few go by without them, and none waits.
#[derive(Default)]
pub struct Making {
    begun: bool,
    thread: Option<std::sync::mpsc::Receiver<Vec<Vec<[u8; 4]>>>>,
}

impl Making {
    /// Begin, if there are `clouds` for the first time.
    pub fn want(&mut self, clouds: bool) {
        if !clouds || self.begun {
            return;
        }
        self.begun = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.thread = Some(rx);
        let make = move || {
            let _ = tx.send(fio_par::background(noise));
        };
        std::thread::Builder::new()
            .name("fio-clouds".into())
            .spawn(make)
            .expect("spawn the clouds' maker");
    }

    /// The noise, once: when it is made, or now (`wait`: a scripted run).
    pub fn take(&mut self, wait: bool) -> Option<Vec<Vec<[u8; 4]>>> {
        let rx = self.thread.as_ref()?;
        let made = if wait {
            rx.recv().ok()
        } else {
            rx.try_recv().ok()
        }?;
        self.thread = None;
        Some(made)
    }

    /// Whether it is being made: the view is drawn again when it is there.
    pub fn busy(&self) -> bool {
        self.thread.is_some()
    }
}

/// Two random numbers (0..1) of lattice point `x`, `y`.
fn random(x: usize, y: usize, seed: u64) -> [f64; 2] {
    // SplitMix64.
    let mut z = (seed << 40 | (y as u64) << 20 | x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    [z >> 32, z & 0xffff_ffff].map(|v| v as f64 / 4_294_967_296.0)
}

/// Every texel's `f(x, y)`, x and y in 0..1.
fn texels(n: usize, f: impl Fn(f64, f64) -> f64 + Sync) -> Vec<f64> {
    let at = |i: usize| (i as f64 + 0.5) / n as f64;
    fio_par::map_range(n, 64, |y| {
        (0..n).map(|x| f(at(x), at(y))).collect::<Vec<_>>()
    })
    .concat()
}

/// Gradient noise: `octaves` from `first` cells a side, each `gain` of the
/// one before.
fn waves(size: usize, first: usize, octaves: usize, gain: f64, seed: u64) -> Vec<f64> {
    let mut sum = vec![0.0; size * size];
    let mut share = 1.0;
    for o in 0..octaves {
        let n = first << o;
        let slopes: Vec<[f64; 2]> = (0..n * n)
            .map(|i| {
                let a = random(i % n, i / n, seed + o as u64)[0] * 2.0 * PI;
                [a.cos(), a.sin()]
            })
            .collect();
        let octave = texels(size, |u, v| {
            let (x, y) = (u * n as f64, v * n as f64);
            let (i, j) = (x as usize, y as usize);
            let (fx, fy) = (x - i as f64, y - j as f64);
            let ease = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
            let dot = |a: usize, b: usize| {
                let g = slopes[(j + b) % n * n + (i + a) % n];
                g[0] * (fx - a as f64) + g[1] * (fy - b as f64)
            };
            let row = |b: usize| dot(0, b) + (dot(1, b) - dot(0, b)) * ease(fx);
            row(0) + (row(1) - row(0)) * ease(fy)
        });
        for (s, v) in sum.iter_mut().zip(octave) {
            *s += v * share;
        }
        share *= gain;
    }
    sum
}

/// Round puffs: nearness to scattered points, `(cells a side, share)` each.
fn cells(size: usize, sizes: &[(usize, f64)], seed: u64) -> Vec<f64> {
    let mut sum = vec![0.0; size * size];
    for (k, &(n, share)) in sizes.iter().enumerate() {
        let points: Vec<[f64; 2]> = (0..n * n)
            .map(|i| random(i % n, i / n, seed + k as u64))
            .collect();
        let near = texels(size, |u, v| {
            let (x, y) = (u * n as f64, v * n as f64);
            let (i, j) = (x as usize, y as usize);
            let mut d = f64::MAX;
            for b in 0..3 {
                for a in 0..3 {
                    let p = points[(j + b + n - 1) % n * n + (i + a + n - 1) % n];
                    let dx = (i + a) as f64 - 1.0 + p[0] - x;
                    let dy = (j + b) as f64 - 1.0 + p[1] - y;
                    d = d.min(dx * dx + dy * dy);
                }
            }
            -d.sqrt()
        });
        for (s, v) in sum.iter_mut().zip(near) {
            *s += v * share;
        }
    }
    sum
}

/// `v` with mean 0 and deviation 1.
fn evened(mut v: Vec<f64>) -> Vec<f64> {
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let spread = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt();
    v.iter_mut().for_each(|x| *x = (*x - mean) / spread);
    v
}

fn mixed(a: Vec<f64>, share_a: f64, b: Vec<f64>, share_b: f64) -> Vec<f64> {
    evened(
        a.iter()
            .zip(&b)
            .map(|(a, b)| a * share_a + b * share_b)
            .collect(),
    )
}

/// The light a picture's own clouds have (display colours), for the clouds
/// over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Facing the sun, and underneath.
    pub lit: [f64; 3],
    pub dark: [f64; 3],
    /// Toward the brightest of its sky.
    pub sun: [f64; 3],
    /// How much they cover at most: thin over a dark sky, whose stars show.
    pub most: f64,
}

impl Light {
    /// Between two pictures, `t` of the way.
    pub fn mix(&self, to: &Light, t: f64) -> Light {
        let m = |a: [f64; 3], b: [f64; 3]| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
        Light {
            lit: m(self.lit, to.lit),
            dark: m(self.dark, to.dark),
            sun: m(self.sun, to.sun),
            most: self.most + (to.most - self.most) * t,
        }
    }
}

/// Cells across a panorama is looked at in.
const CELLS: usize = 512;
/// Neighbouring pixels differ by less than this of their brightness within
/// a sky, its clouds' edges too; at a roof's edge by more.
const SMOOTH: f32 = 0.11;
/// The same for a picture that may have no ground at all: stars, and the
/// sharpest of drawn clouds, are let through.
const SMOOTH_ALL: f32 = 0.2;

/// Where the panorama `rgba` is sky (written to its alpha, which nothing
/// else reads: 0 at a roof, 1 a little away from it) and its clouds' light.
///
/// The sky is what smooth colour reaches from straight up; below the first
/// thing in its way, a column is ground. Where nothing is found to stop it
/// all the way down, the picture has no ground.
pub fn measure(rgba: &mut [u8], width: u32, height: u32) -> Light {
    let (w, h) = (width as usize, height as usize);
    let k = (w / CELLS).max(1);
    let (cw, ch) = ((w / k).max(1), (h / k).max(1));
    // Each cell's mean colour, and its sharpest step against its brightness.
    let mut colour = vec![[0.0f32; 3]; cw * ch];
    let mut sharp = vec![0.0f32; cw * ch];
    let pixel = |x: usize, y: usize| {
        let i = (y.min(h - 1) * w + x % w) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]].map(|v| f32::from(v) / 255.0)
    };
    for cy in 0..ch {
        for cx in 0..cw {
            let (mut sum, mut step) = ([0.0f32; 3], 0.0f32);
            for y in cy * k..(cy + 1) * k {
                for x in cx * k..(cx + 1) * k {
                    let p = pixel(x, y);
                    let (left, up) = (pixel(x + w - 1, y), pixel(x, y.saturating_sub(1)));
                    for c in 0..3 {
                        sum[c] += p[c];
                        step = step.max((p[c] - left[c]).abs().max((p[c] - up[c]).abs()));
                    }
                }
            }
            let mean = sum.map(|v| v / (k * k) as f32);
            colour[cy * cw + cx] = mean;
            sharp[cy * cw + cx] = step / (mean[0].max(mean[1]).max(mean[2]) + 0.12);
        }
    }
    let reached = |smooth: f32, rows: usize| {
        let open = |x: usize, y: usize| y < rows && sharp[y * cw + x] < smooth;
        // (A gap one cell wide lets nothing through.)
        let clear: Vec<bool> = (0..cw * ch)
            .map(|i| {
                let (x, y) = (i % cw, i / cw);
                open(x, y)
                    && open((x + 1) % cw, y)
                    && open((x + cw - 1) % cw, y)
                    && open(x, y.saturating_sub(1))
                    && open(x, (y + 1).min(rows - 1))
            })
            .collect();
        spread(&clear, cw, 0..cw * 3.min(ch))
    };
    // The horizon, a hair below the middle.
    let horizon = (ch * 17 / 32).max(1);
    let all = reached(SMOOTH_ALL, ch);
    let under = &all[cw * (ch / 2)..cw * (ch * 5 / 8).max(ch / 2 + 1).min(ch)];
    let ground = under.iter().filter(|v| **v).count() * 10 < under.len() * 6;
    let mut share = vec![1.0f32; cw * ch];
    if ground {
        let sky = reached(SMOOTH, horizon);
        let blocked: Vec<bool> = sky.iter().map(|v| !v).collect();
        // What is not reached and hangs together with the bottom (a star, or
        // a sharp bit of cloud, does not); and all that is under it.
        let mut solid = spread(&blocked, cw, cw * (ch - 1)..cw * ch);
        for i in cw..cw * ch {
            solid[i] |= solid[i - cw];
        }
        let top = &solid[..cw * (ch / 4).max(1)];
        if top.iter().filter(|v| **v).count() * 2 > top.len() {
            // It cannot be told: well above the horizon only.
            for (i, s) in share.iter_mut().enumerate() {
                let up = 0.5 - (i / cw) as f32 / ch as f32;
                let t = ((up - 0.14) / 0.11).clamp(0.0, 1.0);
                *s = t * t * (3.0 - 2.0 * t);
            }
        } else {
            for (s, v) in share.iter_mut().zip(&solid) {
                *s = if *v { 0.0 } else { 1.0 };
            }
            share = blurred(&blurred(&share, cw, ch), cw, ch);
            // Soft on the sky's side of the edge alone.
            share
                .iter_mut()
                .for_each(|s| *s = ((*s - 0.5) * 2.0).clamp(0.0, 1.0));
        }
    }
    let light = light(&colour, &share, cw, ch);
    for y in 0..h {
        let fy = ((y as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, (ch - 1) as f32);
        let (y0, y1) = (fy as usize, (fy as usize + 1).min(ch - 1));
        for x in 0..w {
            let fx = (x as f32 + 0.5) / k as f32 - 0.5 + cw as f32;
            let (x0, x1) = (fx as usize % cw, (fx as usize + 1) % cw);
            let (tx, ty) = (fx.fract(), fy.fract());
            let row = |y: usize| share[y * cw + x0] * (1.0 - tx) + share[y * cw + x1] * tx;
            let s = row(y0) * (1.0 - ty) + row(y1) * ty;
            rgba[(y * w + x) * 4 + 3] = (s * 255.0).round() as u8;
        }
    }
    light
}

/// The cells of `open` that hang together with those in `from`; a panorama
/// goes round.
fn spread(open: &[bool], w: usize, from: std::ops::Range<usize>) -> Vec<bool> {
    let mut seen = vec![false; open.len()];
    let mut next: Vec<usize> = from.filter(|&i| open[i]).collect();
    next.iter().for_each(|&i| seen[i] = true);
    while let Some(i) = next.pop() {
        let (x, row) = (i % w, i - i % w);
        let sides = [row + (x + 1) % w, row + (x + w - 1) % w];
        let across = [i.checked_sub(w), Some(i + w).filter(|&n| n < open.len())];
        for n in sides.into_iter().chain(across.into_iter().flatten()) {
            if open[n] && !seen[n] {
                seen[n] = true;
                next.push(n);
            }
        }
    }
    seen
}

/// Each cell the mean of the three by three about it.
fn blurred(v: &[f32], w: usize, h: usize) -> Vec<f32> {
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let mut sum = 0.0;
            for y in [y.saturating_sub(1), y, (y + 1).min(h - 1)] {
                sum += v[y * w + (x + w - 1) % w] + v[y * w + x] + v[y * w + (x + 1) % w];
            }
            sum / 9.0
        })
        .collect()
}

/// The clouds' light from the cells that are sky: as bright as the brighter
/// parts of the picture, underneath between those and its middling colour.
fn light(colour: &[[f32; 3]], share: &[f32], w: usize, h: usize) -> Light {
    // (brightness, solid angle, cell), above the horizon's haze.
    let mut sky: Vec<(f64, f64, usize)> = Vec::new();
    for (i, c) in colour.iter().enumerate() {
        let up = (0.5 - (i / w) as f64 / h as f64) * PI;
        if up > 0.09 && share[i] > 0.9 {
            sky.push((crate::hd::luminance(c.map(f64::from)), up.cos(), i));
        }
    }
    sky.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = sky.iter().map(|s| s.1).sum();
    // The weighted mean over the cells between two shares of brightness.
    let between = |lo: f64, hi: f64, of: &dyn Fn(usize) -> [f64; 3]| {
        let (mut sum, mut weight, mut at) = ([0.0; 3], 1e-9, 0.0);
        for (_, solid, i) in &sky {
            at += solid;
            if (lo * total..=hi * total).contains(&at) {
                let c = of(*i);
                (0..3).for_each(|k| sum[k] += c[k] * solid);
                weight += solid;
            }
        }
        sum.map(|v| v / weight)
    };
    let shade = |i: usize| colour[i].map(f64::from);
    let middle = between(0.3, 0.7, &shade);
    let mut lit = between(0.92, 0.985, &shade);
    // Stars are no clouds: no brighter than the sky about them allows.
    let (bright, dim) = (crate::hd::luminance(lit), crate::hd::luminance(middle));
    let over = ((dim * (0.7 + 2.6 * dim) + 0.06) / bright.max(1e-6)).min(1.0);
    lit = lit.map(|v| v * over);
    let sun = between(0.995, 1.0, &|i| {
        let up = (0.5 - ((i / w) as f64 + 0.5) / h as f64) * PI;
        let phi = (((i % w) as f64 + 0.5) / w as f64 - 0.5) * 2.0 * PI;
        [up.cos() * phi.sin(), up.sin(), -up.cos() * phi.cos()]
    });
    let long = sun.iter().map(|v| v * v).sum::<f64>().sqrt();
    let t = ((dim - 0.12) / 0.25).clamp(0.0, 1.0);
    Light {
        lit,
        dark: [0, 1, 2].map(|i| 0.3 * lit[i] + 0.42 * middle[i]),
        sun: if long > 0.05 {
            sun.map(|v| v / long)
        } else {
            [0.0, 1.0, 0.0]
        },
        most: 0.4 + 0.55 * t * t * (3.0 - 2.0 * t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noise_tiles_and_is_even() {
        let (n, levels) = (NOISE, noise());
        assert_eq!(
            (1 << (levels.len() - 1), levels.last().unwrap().len()),
            (n, 1)
        );
        let first = &levels[0];
        let of = |t: &[u8; 4], c: usize| (f64::from(t[c]) / 127.5 - 1.0) * RANGE;
        for c in 0..4 {
            let all = || first.iter().map(|t| of(t, c));
            let count = first.len() as f64;
            assert!((all().sum::<f64>() / count).abs() < 0.03);
            if c < 2 {
                let spread = all().map(|v| v * v).sum::<f64>() / count;
                assert!((spread - 1.0).abs() < 0.05, "{spread}");
            }
            // The step over the edge is no larger than those beside it.
            let at = |x: usize, y: usize| of(&first[y * n + x], c);
            let step = |x: usize| -> f64 {
                let next = (x + 1) % n;
                (0..n)
                    .map(|y| (at(x, y) - at(next, y)).abs() + (at(y, x) - at(y, next)).abs())
                    .sum()
            };
            assert!(step(n - 1) < 1.5 * step(60).max(step(130)).max(step(200)));
        }
        assert_eq!(fio_par::with_threads(1, noise), levels);
    }

    /// No clouds, no noise; with them it is made once, on its thread.
    #[test]
    fn the_noise_is_made_when_a_map_has_clouds() {
        let mut m = Making::default();
        m.want(false);
        assert!(!m.busy() && m.take(true).is_none());
        m.want(true);
        assert!(m.busy());
        assert_eq!(m.take(true).unwrap().len(), 10);
        m.want(true);
        assert!(!m.busy() && m.take(true).is_none());
    }

    /// A panorama of the project, and its alpha at (degrees round, up).
    fn measured(name: &str) -> (Light, impl Fn(f64, f64) -> u8) {
        let path = format!(
            "{}/../../../assets/backgrounds/{name}.webp",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(path).unwrap();
        let img = image::load_from_memory(&bytes).unwrap().into_rgba8();
        let (w, h) = img.dimensions();
        let mut rgba = img.into_raw();
        let light = measure(&mut rgba, w, h);
        let at = move |round: f64, up: f64| {
            let x = (round / 360.0 * f64::from(w)) as usize;
            let y = ((0.5 - up / 180.0) * f64::from(h)) as usize;
            rgba[(y * w as usize + x) * 4 + 3]
        };
        (light, at)
    }

    /// The clouds stay behind the skyline of every city picture, by day
    /// and by night, and have the light of its hour.
    #[test]
    fn a_citys_sky_is_told_from_its_buildings() {
        let hours = [
            "dawn",
            "day",
            "dusk",
            "evening",
            "golden_hour",
            "late_afternoon",
            "night",
        ];
        for hour in hours {
            let (light, at) = measured(&format!("city_{hour}_panorama"));
            // Towers (the tallest, and two others), the streets; the sky
            // between and over them.
            for (round, up) in [
                (97.0, 40.0),
                (117.0, 25.0),
                (155.0, 20.0),
                (197.0, 20.0),
                (310.0, 20.0),
                (50.0, -5.0),
                (270.0, 1.0),
            ] {
                assert_eq!(at(round, up), 0, "{hour}: {round} {up}");
            }
            for (round, up) in [
                (20.0, 30.0),
                (97.0, 60.0),
                (180.0, 40.0),
                (250.0, 35.0),
                (340.0, 45.0),
                (10.0, 88.0),
            ] {
                assert_eq!(at(round, up), 255, "{hour}: {round} {up}");
            }
            let (lit, dark) = (
                crate::hd::luminance(light.lit),
                crate::hd::luminance(light.dark),
            );
            assert!(lit > 1.2 * dark, "{hour}: {light:?}");
            match hour {
                "day" => assert!(lit > 0.6 && light.most > 0.9, "{light:?}"),
                "dusk" | "dawn" => assert!(
                    light.lit[0] > 1.2 * light.lit[2] || light.lit[0] > 1.1 * light.lit[1],
                    "{light:?}"
                ),
                "night" => assert!(lit < 0.25 && light.most < 0.7, "{light:?}"),
                _ => {}
            }
        }
    }

    #[test]
    fn a_picture_that_is_all_sky_has_no_skyline() {
        for name in ["cloudy-sky-panorama", "void-panorama-q80"] {
            let (light, at) = measured(name);
            for round in (0..360).step_by(7) {
                for up in [80.0, 40.0, 10.0, 2.0] {
                    assert_eq!(at(f64::from(round), up), 255, "{name}: {round} {up}");
                }
            }
            if name.starts_with("void") {
                // Thin and dark over the stars.
                assert!(
                    crate::hd::luminance(light.lit) < 0.3 && light.most < 0.65,
                    "{light:?}"
                );
            }
        }
    }

    /// Where the sky cannot be told, clouds keep well above the horizon.
    #[test]
    fn a_picture_that_cannot_be_told_keeps_clouds_high() {
        let (w, h) = (256u32, 128u32);
        let mut rgba = vec![255u8; (w * h * 4) as usize];
        for (i, v) in rgba.iter_mut().enumerate() {
            *v = (random(i % 977, i / 977, 3)[0] * 255.0) as u8;
        }
        measure(&mut rgba, w, h);
        let alpha = |y: u32| rgba[((y * w) * 4 + 3) as usize];
        assert_eq!((alpha(2), alpha(60), alpha(120)), (255, 0, 0));
    }
}

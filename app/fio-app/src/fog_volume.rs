//! Fog volumes (`shader` "Fog", `is_fog`): what the renderer's pass
//! (`passes/fog_volumes.rs`) needs of them, GPU-free.
//!
//! A volume has one of two looks, its `fog_style`:
//!
//! * **Standard** (no `fog_style`, and every map Python made): Quake 3's, at
//!   the owner's word, in place of Python's noisy haze: one flat colour,
//!   unlit, over whatever is seen through the volume, as strong as the
//!   square root of how far through it the eye looks ([`opacity`]), and
//!   opaque from a set distance ([`opaque_at`]).
//! * **Volumetric** (`"volumetric"`, Rust Fio's own; Python keeps the key
//!   and draws the volume standard): the same volume, colour and density,
//!   drifting, lit by the lamps, and stopped by what stands inside it. Its
//!   lamps are baked into a small 3D texture a volume, again only when a
//!   light or the volume changes. A volume larger than [`WINDOW`] (one
//!   round a whole level) bakes a window of it that follows the camera
//!   ([`window`]), so its cells stay small enough for a lamp's glow. The arithmetic of its march is here too
//!   ([`march`], [`baked_scatter`]), as the tests check it.

use crate::see_through::Pane;

/// The property that picks a volume's look, and its value for the second.
pub const STYLE_KEY: &str = "fog_style";
pub const VOLUMETRIC: &str = "volumetric";
/// How far one sees into the fog, world units (Quake 3's `fogparms`
/// distance), whatever the brush's size. Rust Fio's own; without it the
/// distance comes of `fog_density` and the size.
pub const DISTANCE_KEY: &str = "fog_distance";

/// The baked lamps' cells across a volume, or its window (x, y, z).
pub const NX: usize = 64;
pub const NY: usize = 16;
pub const NZ: usize = 64;
/// The most of a volume baked at once, world units a side: cells of 64.
pub const WINDOW: [f32; 3] = [4096.0, 1024.0, 4096.0];
/// The window moves by this many units (four cells), so walking bakes it
/// again now and then, not every frame.
pub const WINDOW_STEP: f32 = 256.0;
/// Henyey-Greenstein asymmetry of the fog's scattering: forward, so a lamp
/// seen through fog glows.
pub const PHASE_G: f64 = 0.55;
/// The march stops once this little of the background shows through.
pub const MIN_TRANSMITTANCE: f64 = 0.01;

/// `vec4` rows a volume has in the pass's table, before the planes.
pub const ROWS: usize = 6;
/// The most sides a volume is cut to; one with more (none is known) fills
/// its box's corners there.
pub const MAX_PLANES: usize = 64;

/// The distance through the volume at which its fog is opaque: its own
/// ([`DISTANCE_KEY`]), or by its density as thick as Python drew the same
/// brush (which hides 95% over 3 / density of the brush's own length, here
/// one length for every direction, the cube root of its volume). Infinite
/// for no fog.
pub fn opaque_at(p: &Pane) -> f32 {
    if p.params[1] > 0.0 {
        return p.params[1].max(1.0);
    }
    let side = p.size.iter().product::<f64>().abs().cbrt() as f32;
    if p.params[0] > 0.0 { (3.0 * side / p.params[0]).max(1.0) } else { f32::INFINITY }
}

/// Quake 3's fog table (`R_InitFogTable`, `R_FogFactor`): how much of what
/// lies `through` units into fog opaque at `opaque` the fog hides.
pub fn opacity(through: f32, opaque: f32) -> f32 {
    (through / opaque).clamp(0.0, 1.0).sqrt()
}

/// The outward planes `(n, d)`, `n . p <= d` inside, of the volume's faces.
pub fn planes(p: &Pane) -> Vec<[f32; 4]> {
    let mut out: Vec<[f32; 4]> = Vec::new();
    for v in p.tris.chunks_exact(3).map(|t| t[0]) {
        let n = [v[3], v[4], v[5]];
        let d = n[0] * v[0] + n[1] * v[1] + n[2] * v[2];
        let same = |q: &[f32; 4]| {
            q[0] * n[0] + q[1] * n[1] + q[2] * n[2] > 0.99999 && (q[3] - d).abs() < 0.05
        };
        if !out.iter().any(same) && out.len() < MAX_PLANES {
            out.push([n[0], n[1], n[2], d]);
        }
    }
    out
}

/// The volume's world box now (a turned one's is larger than its own).
pub fn world_box(p: &Pane) -> ([f32; 3], [f32; 3]) {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in &p.tris {
        for k in 0..3 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    (lo, hi)
}

/// What of the volume `lo`, `size` has its lamps baked for a camera at
/// `eye`, as (low corner, size): all of it, or along a side longer than
/// [`WINDOW`] the part about the camera, kept inside the volume.
pub fn window(lo: [f32; 3], size: [f32; 3], eye: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let mut out = (lo, size);
    for k in 0..3 {
        if size[k] > WINDOW[k] {
            let at = ((eye[k] - WINDOW[k] * 0.5 - lo[k]) / WINDOW_STEP).round() * WINDOW_STEP;
            out.0[k] = lo[k] + at.clamp(0.0, size[k] - WINDOW[k]);
            out.1[k] = WINDOW[k];
        }
    }
    out
}

/// The pass's table: [`ROWS`] rows a volume, then every volume's planes.
pub fn table(volumes: &[&Pane]) -> Vec<[f32; 4]> {
    let mut rows = Vec::with_capacity(volumes.len() * (ROWS + 6));
    let mut cut: Vec<[f32; 4]> = Vec::new();
    for p in volumes {
        let own = planes(p);
        let first = volumes.len() * ROWS + cut.len();
        let (lo, hi) = world_box(p);
        let [r, g, b] = p.colour;
        // (No fog: an opaque distance so far that nothing is hidden.)
        rows.push([r, g, b, opaque_at(p).min(1e30)]);
        rows.push([0.0, first as f32, own.len() as f32, 0.0]);
        rows.push([lo[0], lo[1], lo[2], 0.0]);
        rows.push([hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2], 0.0]);
        // The baked window (the pass writes it for each view).
        rows.extend([[0.0; 4]; 2]);
        cut.extend(own);
    }
    rows.extend(cut);
    rows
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
    use crate::see_through::{pane, Kind};

    /// An extinction to march with (per world unit, at density 1).
    const SIGMA_T: f64 = 1.0 / 250.0;

    fn volume(json: &str) -> Pane {
        let rec = fio_json::parse(json).unwrap();
        let (kind, p) = pane(rec.as_object().unwrap(), 0, fio_world::Handle { slot: 0, gen: 0 }).unwrap();
        assert_eq!(kind, Kind::Fog);
        p
    }

    #[test]
    fn a_volume_is_standard_unless_it_says_volumetric() {
        let base = r#""is_fog": true, "shader": "Fog", "pos": [10, 20, 30], "size": [100, 40, 200]"#;
        let p = volume(&format!("{{{base}}}"));
        assert!(!p.volumetric);
        // `RenderTable.fog_params`: what a brush without the keys has.
        assert_eq!((p.colour, p.params[0], p.params[1]), ([0.5, 0.6, 0.7], 0.01, 0.0));
        let p = volume(&format!(r#"{{{base}, "fog_style": "volumetric", "fog_density": 2.0}}"#));
        assert!(p.volumetric);
        assert_eq!(p.params[0], 2.0);
        assert!(!volume(&format!(r#"{{{base}, "fog_style": "standard"}}"#)).volumetric);
    }

    #[test]
    fn the_table_holds_what_the_brush_holds() {
        let p = volume(r#"{"is_fog": true, "pos": [10, 20, 30], "size": [100, 40, 200]}"#);
        let cut = planes(&p);
        assert_eq!(cut.len(), 6);
        let inside = |w: [f32; 3]| cut.iter().all(|q| q[0] * w[0] + q[1] * w[1] + q[2] * w[2] <= q[3]);
        assert!(inside([59.0, 1.0, 129.0]) && !inside([61.0, 1.0, 129.0]) && !inside([10.0, 41.0, 30.0]));
        assert_eq!(world_box(&p), ([-40.0, 0.0, -70.0], [60.0, 40.0, 130.0]));
        // The table finds each volume's planes after every volume's rows.
        let t = table(&[&p, &p]);
        assert_eq!(t.len(), 2 * (ROWS + 6));
        assert_eq!((t[1][1], t[ROWS + 1][1]), (2.0 * ROWS as f32, 2.0 * ROWS as f32 + 6.0));
        assert_eq!(t[t[ROWS + 1][1] as usize], cut[0]);
    }

    /// A brush round a whole level: the baked part follows the camera in
    /// steps, never leaves the volume, and is all of a smaller one.
    #[test]
    fn a_large_volumes_lamps_are_baked_about_the_camera() {
        let (lo, size) = ([-4000.0, -100.0, -500.0], [8000.0, 600.0, 1000.0]);
        let at = |x: f32| window(lo, size, [x, 0.0, 0.0]);
        let (l, s) = at(0.0);
        assert_eq!((s, l[1], l[2]), ([4096.0, 600.0, 1000.0], -100.0, -500.0));
        assert!((l[0] + 2048.0).abs() <= WINDOW_STEP * 0.5, "{l:?}");
        assert_eq!(at(20.0), at(0.0), "a few steps bake nothing");
        assert!(at(600.0).0[0] > l[0]);
        assert_eq!(at(-9000.0).0[0], -4000.0);
        assert_eq!(at(9000.0).0[0] + 4096.0, 4000.0);
        assert_eq!(window([0.0; 3], [500.0; 3], [9000.0; 3]), ([0.0; 3], [500.0; 3]));
    }

    /// Quake 3's fog: nothing at its surface, half hidden a quarter of the
    /// way to the opaque distance, all of it from there on.
    #[test]
    fn standard_fog_thickens_as_quake_3s() {
        for (through, want) in [(0.0, 0.0), (100.0, 0.5), (225.0, 0.75), (400.0, 1.0), (9000.0, 1.0)] {
            assert_eq!(opacity(through, 400.0), want);
        }
        let base = r#""is_fog": true, "pos": [0, 0, 0], "size": [100, 100, 100]"#;
        // By density, the size counts; by distance it does not.
        assert_eq!(opaque_at(&volume(&format!(r#"{{{base}, "fog_density": 2.0}}"#))), 150.0);
        let own = |size: &str| opaque_at(&volume(&format!(r#"{{"is_fog": true, "pos": [0, 0, 0], "size": {size}, "fog_density": 2.0, "fog_distance": 700.0}}"#)));
        assert_eq!((own("[10, 10, 10]"), own("[9000, 600, 9000]")), (700.0, 700.0));
        assert_eq!(opaque_at(&volume(&format!(r#"{{{base}, "fog_density": 0.0}}"#))), f32::INFINITY);
    }

    /// A volume Play turned is cut by its sides as they now stand.
    #[test]
    fn a_turned_volumes_planes_turn_with_it() {
        let p = volume(r#"{"is_fog": true, "pos": [0, 0, 0], "size": [100, 40, 200]}"#);
        let rt = fio_geometry::placement::Runtime::spun([5.0, 0.0, 0.0], [0.0, 1.0, 0.0], 90.0);
        let cut = planes(&p.posed(&crate::see_through::Pose::new([0.0; 3], &rt)));
        assert_eq!(cut.len(), 6);
        let inside = |w: [f32; 3]| cut.iter().all(|q| q[0] * w[0] + q[1] * w[1] + q[2] * w[2] <= q[3] + 1e-3);
        assert!(inside([104.0, 19.0, 49.0]) && !inside([5.0, 0.0, 51.0]) && !inside([-96.0, 0.0, 0.0]));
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
}

//! The procedural sky (`hd_sky` "procedural"), on the CPU: its settings and
//! the light it gives (`hd_graphics.procedural_sky_texels`,
//! `environment._env_measure_procedural`). `passes/atmosphere.rs` draws it.

use std::f64::consts::PI;

use fio_sim::hd_sky::{HdSky, SKY_PROCEDURAL};

use crate::clouds::Clouds;

/// `Environment.sun_disc`.
pub const SUN_DISC: f64 = 28.0;

const E_CUT: f64 = 1.6110731556870734;
const RAYLEIGH: [f64; 3] = [
    5.804542996261093e-6,
    1.3562911419845635e-5,
    3.0265902468824876e-5,
];
const MIE: [f64; 3] = [
    1.8399918514433978e14,
    2.7798023919660528e14,
    4.0790479543861094e14,
];

/// A procedural sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Atmosphere {
    pub turbidity: f64,
    pub rayleigh: f64,
    pub mie: f64,
    pub mie_g: f64,
    pub clouds: Option<Clouds>,
    /// Toward the sun, and its light (black without one).
    pub sun_dir: [f64; 3],
    pub sun_rgb: [f64; 3],
    /// `_env_ambient`: its light on a surface facing up, sideways, down;
    /// `_env_ground`: the ground's colour under it.
    pub light: [[f64; 3]; 3],
    pub ground: [f64; 3],
}

impl Atmosphere {
    /// The sky of the settings `hd`, if it is procedural; `sun_dir` toward
    /// its sun and `sun_rgb` its light.
    pub fn of(hd: &HdSky, sun_dir: [f64; 3], sun_rgb: [f64; 3]) -> Option<Atmosphere> {
        if hd.sky != SKY_PROCEDURAL {
            return None;
        }
        let mut a = Atmosphere {
            turbidity: hd.turbidity,
            rayleigh: hd.rayleigh,
            mie: hd.mie,
            mie_g: hd.mie_g,
            clouds: Clouds::of(hd, sun_dir),
            sun_dir,
            sun_rgb: if hd.sun { sun_rgb } else { [0.0; 3] },
            light: [[0.0; 3]; 3],
            ground: [0.0; 3],
        };
        // First over a black ground, for the sky's light on it; then with
        // the ground lit by that sky and the sun.
        let [up, ..] = crate::sky::irradiance_from_texels(&a.texels([0.0; 3]));
        let albedo = hd.ground_color.unwrap_or([0.20, 0.19, 0.17]);
        let high = sun_dir[1].max(0.0);
        a.ground = [0, 1, 2].map(|i| albedo[i] * (up[i] + a.sun_rgb[i] * high * 0.55));
        let [up, side, down, _] = crate::sky::irradiance_from_texels(&a.texels(a.ground));
        a.light = [up, side, down];
        Some(a)
    }

    /// `procedural_sky_texels`: the sky as a 16 x 8 equirectangular picture,
    /// its clouds as their average cover.
    fn texels(&self, ground: [f64; 3]) -> [[[f64; 3]; 16]; 8] {
        let sun_y = self.sun_dir[1].clamp(-1.0, 1.0);
        let sun_e = 1000.0 * (1.0 - (-((E_CUT - sun_y.acos()) / 1.5)).exp()).max(0.0);
        let sunfade = 1.0 - (1.0 - sun_y.exp()).clamp(0.0, 1.0);
        let beta_r = RAYLEIGH.map(|r| r * (self.rayleigh - (1.0 - sunfade)));
        let beta_m = MIE.map(|m| 0.434 * (0.2 * self.turbidity) * 10e-18 * m * self.mie);
        let blend = (1.0 - sun_y).powi(5).clamp(0.0, 1.0);
        // The share of the layer that is cloud.
        let share = self.clouds.map(|c| share(c.cover, c.softness));
        let step = |x: f64| x * x * (3.0 - 2.0 * x);
        std::array::from_fn(|j| {
            std::array::from_fn(|i| {
                let elevation = (0.5 - (j as f64 + 0.5) / 8.0) * PI;
                let phi = ((i as f64 + 0.5) / 16.0 - 0.5) * 2.0 * PI;
                let dir = [
                    elevation.cos() * phi.sin(),
                    elevation.sin(),
                    -elevation.cos() * phi.cos(),
                ];
                let mut above = [dir[0], dir[1].max(0.0), dir[2]];
                let len = above.iter().map(|v| v * v).sum::<f64>().sqrt();
                above = above.map(|v| v / len);
                let zenith = above[1].max(0.0).acos();
                let inverse = 1.0
                    / (zenith.cos() + 0.15 * (93.885 - zenith.to_degrees()).max(1e-6).powf(-1.253));
                let cos_theta: f64 = (0..3).map(|k| above[k] * self.sun_dir[k]).sum();
                let half = cos_theta * 0.5 + 0.5;
                let g = self.mie_g;
                let phase = (1.0 - g * g) / (1.0 - 2.0 * g * cos_theta + g * g).max(1e-9).powf(1.5);
                let mut sky: [f64; 3] = std::array::from_fn(|c| {
                    let fex = (-(beta_r[c] * 8.4e3 * inverse + beta_m[c] * 1.25e3 * inverse)).exp();
                    let r = beta_r[c] * (3.0 / (16.0 * PI)) * (1.0 + half * half);
                    let m = beta_m[c] * (1.0 / (4.0 * PI)) * phase;
                    let scatter = sun_e * ((r + m) / (beta_r[c] + beta_m[c]).max(1e-30));
                    let mut lin = (scatter * (1.0 - fex)).max(0.0).powf(1.5);
                    lin *= 1.0 + ((scatter * fex).max(0.0).sqrt() - 1.0) * blend;
                    let colour = (lin + 0.1 * fex) * 0.04 + [0.0, 0.0003, 0.00075][c];
                    colour.max(0.0).powf(1.0 / (1.2 + 1.2 * sunfade))
                });
                if let Some(share) = share {
                    let grey = crate::hd::luminance(sky);
                    let cover =
                        share * 0.75 * step(((dir[1] - 0.004) / (0.16 - 0.004)).clamp(0.0, 1.0));
                    for c in 0..3 {
                        let shade =
                            (sky[c] + (grey - sky[c]) * 0.55) * 0.62 + self.sun_rgb[c] * 0.035;
                        let bright =
                            self.sun_rgb[c] * 0.34 + (sky[c] + (grey - sky[c]) * 0.4) * 0.55;
                        let cloud = shade + (bright - shade) * 0.6;
                        sky[c] += (cloud - sky[c]) * cover;
                    }
                }
                let below = step((-dir[1] / 0.12).clamp(0.0, 1.0));
                [0, 1, 2].map(|c| sky[c] + (ground[c] - sky[c]) * below)
            })
        })
    }
}

/// The share of a cloud layer that is cloud.
fn share(cover: f64, softness: f64) -> f64 {
    let threshold = 0.80 + (0.22 - 0.80) * cover + 0.5 * softness;
    0.5 * erfc((threshold - 0.5) / (0.13 * 2.0f64.sqrt()))
}

/// `math.erfc`, by its power series near 0 and its continued fraction away
/// from it.
fn erfc(x: f64) -> f64 {
    if x < 0.0 {
        return 2.0 - erfc(-x);
    }
    if x < 2.5 {
        let (mut term, mut sum, mut n) = (x, x, 0.0);
        while term.abs() > 1e-17 * sum.abs() {
            n += 1.0;
            term *= -x * x / n;
            sum += term / (2.0 * n + 1.0);
        }
        return 1.0 - sum * 2.0 / PI.sqrt();
    }
    let mut f = x;
    for k in (1..=60).rev() {
        f = x + f64::from(k) * 0.5 / f;
    }
    (-x * x).exp() / (f * PI.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::Value;

    /// `diff/python/emit_atmosphere_fixtures.py`: `_env_measure_procedural`
    /// for skies of many settings.
    #[test]
    fn the_sky_lights_as_pythons_does() {
        let text = include_str!("../../../tests/diff/fixtures/sky/atmosphere.json");
        let v = fio_json::parse(text).unwrap();
        let list = |v: &Value| -> Vec<f64> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap())
                .collect()
        };
        let cases = v.as_array().unwrap();
        assert!(cases.len() >= 8);
        for case in cases {
            let Some(Value::Object(props)) = case.get("props") else {
                panic!("props")
            };
            let hd = fio_sim::hd_sky::sky_settings(&props, "");
            let a = crate::hd::Look::new(&hd, None).atmosphere.unwrap();
            for (got, want) in a
                .light
                .iter()
                .chain([&a.ground])
                .zip(case.get("light").unwrap().as_array().unwrap())
            {
                for (g, w) in got.iter().zip(list(want)) {
                    assert!((g - w).abs() < 1e-9 * w.abs().max(1.0), "{g} {w}");
                }
            }
        }
    }

    #[test]
    fn erfc_is_erfc() {
        for (x, want) in [
            (0.0, 1.0),
            (0.5, 0.4795001221869535),
            (2.4, 0.0006885138966450789),
            (2.6, 0.00023603441652934925),
            (-1.0, 1.8427007929497148),
        ] {
            assert!((erfc(x) - want).abs() < 1e-13, "{x}: {}", erfc(x));
        }
    }

    /// What the light above takes the layer's cover to be is what the noise
    /// gives where it is drawn (`cloud_field` in `passes/atmosphere.rs`).
    #[test]
    fn the_clouds_cover_what_the_light_takes_them_to() {
        let noise = &crate::clouds::noise()[0];
        let of = |v: u8| (f64::from(v) / 127.5 - 1.0) * crate::clouds::RANGE;
        for (cover, softness) in [(0.2, 0.22), (0.42, 0.22), (0.7, 0.1), (0.9, 0.5)] {
            let lo = 0.80 + (0.22 - 0.80) * cover;
            let mut sum = 0.0;
            for texel in noise {
                let v = 0.5 + 0.13 * (0.8 * of(texel[0]) + 0.57 * of(texel[1]));
                let t = ((v - lo) / softness).clamp(0.0, 1.0);
                sum += t * t * (3.0 - 2.0 * t);
            }
            let got = sum / noise.len() as f64;
            let want = share(cover, softness);
            assert!(
                (got - want).abs() < 0.06,
                "{cover} {softness}: {got} {want}"
            );
        }
    }

    #[test]
    fn only_a_procedural_sky_is_one() {
        let hd = fio_sim::hd_sky::sky_settings(&Default::default(), "assets/backgrounds/x.webp");
        assert!(crate::hd::Look::new(&hd, None).atmosphere.is_none());
    }
}

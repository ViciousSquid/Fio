//! `engine/water_caustics.py`: the dancing light water casts on what is
//! around it. Each body of water (touching brushes are one) whose
//! `water_caustics` is set is one light standing in the water; what makes
//! it a caustic is its colour, which the shaders (`caustic_tint`) work out
//! at each fragment. It casts no shadows.
//!
//! A light row (`scene::LightRow`) marks it by a negative cookie:
//! minus its mode, with the water's half sizes (x, z, y) before it, where a
//! volume has its box's centre.

use fio_json::{Map, Value};

use crate::see_through::Pane;
use crate::water_joins::{bodies, contacts, Body, WaterBox};

/// Casts up: on what is above the water, and on its bed.
pub const UP: u8 = 1;
/// Casts out through its sides.
pub const SIDES: u8 = 2;
/// How far under the surface an upward caustic's light stands.
const UP_DEPTH: f64 = 8.0;

/// A water brush's caustic settings (mode 0: none).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Caustic {
    pub mode: u8,
    pub strength: f64,
    pub reach: f64,
}

/// `mode_of`, `strength_of`, `reach_of`.
pub fn caustic_of(rec: &Map) -> Caustic {
    let mode = match rec.get("water_caustics") {
        Some(Value::Bool(true)) => UP,
        Some(Value::Str(s)) => match s.trim().to_lowercase().as_str() {
            "top" | "up" => UP,
            "side" | "sides" => SIDES,
            "both" => UP | SIDES,
            _ => 0,
        },
        _ => 0,
    };
    if mode == 0 {
        return Caustic::default();
    }
    let n = |k: &str, default: f64| crate::see_through::num(rec.get(k), default);
    Caustic {
        mode,
        strength: n("caustic_strength", 1.0).clamp(0.0, 8.0),
        reach: n("caustic_reach", 384.0).clamp(16.0, 4096.0),
    }
}

/// `caustic_colour`: the tint's own hue at full brightness, with a little
/// white.
fn colour(tint: [f64; 3]) -> [f32; 3] {
    let tint = tint.map(|t| t.clamp(0.0, 1.0));
    let peak = tint.iter().copied().fold(0.0, f64::max);
    tint.map(|t| {
        let hue = if peak > 1.0e-3 { t / peak } else { 1.0 };
        (0.15 + 0.85 * hue).clamp(0.0, 1.0) as f32
    })
}

/// A pane's box as the joins see it.
pub fn box_of(p: &Pane) -> WaterBox {
    WaterBox {
        centre: p.centre,
        half: p.size.map(|s| s * 0.5),
        boxy: !p.convex && !p.water.turned,
    }
}

/// `caustic_lights`: a light row for each body of `waters` that casts.
pub fn lights(waters: &[&Pane]) -> Vec<[f32; 16]> {
    if waters.iter().all(|p| p.water.caustic.mode == 0) {
        return Vec::new();
    }
    let boxes: Vec<WaterBox> = waters.iter().map(|p| box_of(p)).collect();
    let found: Vec<Body> = bodies(&boxes, contacts(&boxes).iter().map(|c| (c.a, c.b)));
    let mut body = vec![None; waters.len()];
    for (i, b) in found.iter().enumerate() {
        for &k in &b.brushes {
            body[k] = Some(i);
        }
    }
    // The casting brushes of each body, in order of the first of them.
    let mut groups: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
    for k in (0..waters.len()).filter(|&k| waters[k].water.caustic.mode != 0) {
        match groups.iter_mut().find(|g| g.0.is_some() && g.0 == body[k]) {
            Some(g) => g.1.push(k),
            None => groups.push((body[k], vec![k])),
        }
    }
    let row = |slots: &Vec<usize>| {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        let (mut mode, mut strength, mut reach, mut tint) = (0, 0.0f64, 0.0f64, [0.0f64; 3]);
        for &k in slots {
            let (b, c) = (boxes[k], waters[k].water.caustic);
            for a in 0..3 {
                lo[a] = lo[a].min(b.centre[a] - b.half[a]);
                hi[a] = hi[a].max(b.centre[a] + b.half[a]);
                tint[a] += f64::from(waters[k].colour[a]) / slots.len() as f64;
            }
            mode |= c.mode;
            strength = strength.max(c.strength);
            reach = reach.max(c.reach);
        }
        let half = [0, 1, 2].map(|a| (hi[a] - lo[a]) * 0.5);
        let depth = if mode & SIDES == 0 { UP_DEPTH } else { half[1] };
        let [r, g, b] = colour(tint);
        let radius = (half[0] * half[0] + half[2] * half[2]).sqrt() + reach;
        [
            ((lo[0] + hi[0]) * 0.5) as f32,
            (hi[1] - depth.min(half[1].max(1.0))) as f32,
            ((lo[2] + hi[2]) * 0.5) as f32,
            strength as f32,
            r,
            g,
            b,
            radius as f32,
            half[0] as f32,
            half[2] as f32,
            half[1] as f32,
            -f32::from(mode),
            0.0,
            0.0,
            0.0,
            0.0,
        ]
    };
    groups.iter().map(|(_, slots)| row(slots)).collect()
}

/// The frame's caustic lights, worked out when the water changed.
#[derive(Default)]
pub struct Caustics {
    pub lights: Vec<[f32; 16]>,
    /// Moves when they change.
    pub version: u64,
}

impl Caustics {
    /// `waters`: the water shown. Returns whether the lights changed.
    pub fn sync(&mut self, waters: &[&Pane]) -> bool {
        let now = lights(waters);
        if now == self.lights {
            return false;
        }
        self.lights = now;
        self.version += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn water(centre: [f64; 3], size: [f64; 3], text: &str) -> Pane {
        let rec = fio_json::parse(text).unwrap();
        let Value::Object(rec) = &rec else { panic!() };
        Pane {
            handle: fio_world::Handle { slot: 0, gen: 0 },
            tris: Vec::new(),
            centre,
            size,
            convex: false,
            colour: [0.1, 0.7, 0.2],
            params: [0.0; 7],
            water: crate::see_through::Water {
                caustic: caustic_of(rec),
                ..Default::default()
            },
            volumetric: false,
        }
    }

    #[test]
    fn touching_water_casts_one_light() {
        let a = water([0.0, 0.0, 0.0], [100.0, 40.0, 100.0], r#"{"water_caustics": "top"}"#);
        let b = water(
            [100.0, -10.0, 0.0],
            [100.0, 60.0, 100.0],
            r#"{"water_caustics": "side", "caustic_strength": 3, "caustic_reach": 9999}"#,
        );
        let far = water([900.0, 0.0, 0.0], [100.0, 40.0, 100.0], r#"{"water_caustics": true}"#);
        let still = water([0.0, 0.0, 900.0], [100.0, 40.0, 100.0], "{}");
        let mut c = Caustics::default();
        assert!(c.sync(&[&a, &b, &far, &still]));
        assert_eq!(c.lights.len(), 2);
        let l = c.lights[0];
        // The body: x -50..150, y -40..20, half way down.
        assert_eq!(l[..4], [50.0, -10.0, 0.0, 3.0]);
        assert_eq!(l[8..11], [100.0, 50.0, 30.0]);
        assert_eq!(l[11], -3.0);
        assert!((l[7] - ((100.0f32 * 100.0 + 2500.0).sqrt() + 4096.0)).abs() < 1e-2);
        assert_eq!(l[5], 1.0);
        // Alone, just under its surface.
        assert_eq!(c.lights[1][..4], [900.0, 12.0, 0.0, 1.0]);
        assert_eq!(c.lights[1][11], -1.0);
        assert!(!c.sync(&[&a, &b, &far, &still]));
        assert!(c.sync(&[&still]) && c.lights.is_empty());
    }
}

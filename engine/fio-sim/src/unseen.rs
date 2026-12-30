//! Whether any player can see a place now: for what changes only while
//! nobody looks (`swaps`). Where it is not sure, it is seen.

use std::collections::HashSet;

use fio_geometry::{brush, faces, kinds};
use fio_json::{Map, Value};
use fio_math::Vec3;
use fio_world::{Handle, World};

use crate::session::{eye_of, Eye, PlaySession};

/// A box: its lowest corner and its highest.
pub(crate) type Bounds = [f64; 6];

/// What is more than so far from the middle of a view is not in it: 75
/// degrees, for a window of any shape, and a player who turns.
const EDGE: f64 = 0.258;
/// How far apart the points of a side are that are looked at, and how many
/// there are along it at most.
const APART: f64 = 64.0;
const MOST: f64 = 12.0;

/// Whether nothing is seen through the brush `rec`: the grid has its box, so
/// it has to be one, standing straight.
fn hides(rec: &Map, holes: &HashSet<String>) -> bool {
    let shader = rec.get("shader").and_then(Value::as_str).unwrap_or("");
    let turned = |k: &str| match rec.get(k) {
        Some(Value::Array(a)) => a.iter().any(|v| v.as_f64() != Some(0.0)),
        Some(v) => v.as_f64().is_some_and(|v| v != 0.0),
        None => false,
    };
    !(brush::brush_has_geometry(rec)
        || brush::is_curve(rec)
        || turned("rotation")
        || kinds::has_behaviour(rec)
        || kinds::is_water_or_fog(rec)
        || faces::is_clip(rec)
        || !matches!(shader, "" | "<None>" | "Default" | "Glow")
        || faces::face_textures(rec)
            .iter()
            .any(|t| holes.contains(t) || faces::is_tool_texture(t)))
}

/// Points on the sides of `b` that `eye` is before, a little off them.
fn points(b: &Bounds, eye: [f64; 3]) -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    for k in 0..3 {
        let at = match eye[k] {
            e if e < b[k] => b[k] - 1.0,
            e if e > b[k + 3] => b[k + 3] + 1.0,
            _ => continue,
        };
        let (u, v) = ((k + 1) % 3, (k + 2) % 3);
        let along = |a: usize| {
            let long = b[a + 3] - b[a];
            let n = (long / APART).ceil().clamp(2.0, MOST);
            // (Not at the very edge, where the next wall is.)
            (0..=n as usize).map(move |i| b[a] + long * (0.02 + 0.96 * i as f64 / n))
        };
        for i in along(u) {
            for j in along(v) {
                let mut p = [0.0; 3];
                (p[k], p[u], p[v]) = (at, i, j);
                out.push(p);
            }
        }
    }
    out
}

fn inside(b: &Bounds, p: [f64; 3]) -> bool {
    (0..3).all(|k| p[k] >= b[k] && p[k] <= b[k + 3])
}

impl PlaySession {
    /// What the players look from: where they are, and the camera that shows
    /// them their view.
    pub(crate) fn all_eyes(&self) -> Vec<Eye> {
        let mut out = Vec::new();
        for (place, p) in self.players.iter().enumerate() {
            out.push(eye_of(&p.body));
            // (Where the view is drawn between ticks each machine has its own.)
            if self.together.is_some() {
                continue;
            }
            out.push(self.view_of(place).eye);
            out.extend(self.gui_camera_of(place));
        }
        out
    }

    /// Whether anyone at `eyes` sees some of `b`.
    pub(crate) fn is_seen(&self, world: &World, eyes: &[Eye], b: &Bounds) -> bool {
        let v3 = |p: [f64; 3]| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        let holes = &self.see_through_textures;
        let through = |h: Handle| {
            let rec = world.brushes.record(h);
            !rec.is_some_and(|r| hides(r, holes))
        };
        eyes.iter().any(|eye| {
            if inside(b, eye.pos) {
                return true;
            }
            let look = eye.dir();
            points(b, eye.pos).into_iter().any(|p| {
                let to: [f64; 3] = std::array::from_fn(|k| p[k] - eye.pos[k]);
                let far = to.iter().map(|t| t * t).sum::<f64>().sqrt();
                let along: f64 = to.iter().zip(look).map(|(a, b)| a * b).sum();
                along > far * EDGE && self.grid.sight_past(v3(eye.pos), v3(p), true, through)
            })
        })
    }
}

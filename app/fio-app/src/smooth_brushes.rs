//! Smooth Shading for brushes (Phong shading): a brush with
//! [`KEY`] ticked is lit as if its flat faces were one rounded surface.
//!
//! Only the normals its corners are lit by change. Its shape, its collision,
//! its outline and its texture stay as they are, and so does every brush that
//! is not ticked. At a corner, the normals of all the smooth faces that meet
//! there are averaged, over every smooth brush of the map, so a wall built of
//! many brushes is rounded across the joins between them. Faces that meet at
//! more than [`LIMIT`] stay an edge, and faces two brushes press together
//! (nobody sees them) count for nothing.
//!
//! What meets where is kept by place ([`Smooth::points`]), and only a changed
//! brush's own corners are looked at again.

use fio_geometry::brush;
use fio_json::Map;
use fio_math::DVec3;
use fio_world::World;
use std::collections::{BTreeSet, HashMap};

/// The brush's own key ("Smooth Shading" on the Appearance tab).
pub const KEY: &str = "smooth_shading";

/// The cosine of the angle (75 degrees) past which two faces stay an edge.
const LIMIT: f64 = 0.258_819_045_102_520_74;

/// Corners closer than this are one: an eighth of a unit.
const PER_UNIT: f64 = 8.0;

/// Whether `rec` is lit as one rounded surface. A curve always is, by itself.
pub fn is_smooth(rec: &Map) -> bool {
    rec.get(KEY).is_some_and(fio_json::Value::truthy) && !brush::is_curve(rec)
}

type Place = [i32; 3];

fn place(p: DVec3) -> Place {
    [p.x, p.y, p.z].map(|v| (v * PER_UNIT).round() as i32)
}

/// A corner of a smooth face: whose, the face's normal, and how wide the
/// corner is (a face counts by its angle there, so cutting it into triangles
/// changes nothing).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Meets {
    slot: u32,
    normal: DVec3,
    angle: f64,
}

/// The corners of the smooth brushes, by place.
#[derive(Default)]
pub struct Smooth {
    points: HashMap<Place, Vec<Meets>>,
    /// What each smooth brush has in there.
    brushes: HashMap<u32, Vec<(Place, Meets)>>,
    /// By slot, the brush and the revision of its record that were read
    /// last: a record that has not been written says what it said.
    read: Vec<Option<(u32, u32)>>,
}

impl Smooth {
    /// Smooth brushes known (for tests and Debug Tables).
    pub fn len(&self) -> usize {
        self.brushes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.brushes.is_empty()
    }

    pub fn clear(&mut self) {
        self.points.clear();
        self.brushes.clear();
        self.read.clear();
    }

    /// The brushes at `slots` changed, came or went: the slots of the other
    /// smooth brushes that are lit differently now.
    pub fn update(&mut self, world: &World, slots: impl Iterator<Item = u32>) -> BTreeSet<u32> {
        let mut lit = BTreeSet::new();
        for slot in slots {
            let row = world.brushes.slot_row(slot);
            // One whose record is on the disk is as it was when it left.
            if row.is_some_and(|r| world.brushes.is_away(r)) {
                continue;
            }
            // One the streaming has only shown or hidden is named here too,
            // its record as it was: it is not solved again to find that out.
            let read = row.map(|r| (world.brushes.handle(r).gen, world.brushes.revision[r]));
            let at = slot as usize;
            if read.is_some() && self.read.get(at) == Some(&read) {
                continue;
            }
            if self.read.len() <= at {
                self.read.resize(at + 1, None);
            }
            self.read[at] = read;
            let rec = row.map(|r| &world.brushes.records[r]);
            let now = rec.filter(|r| is_smooth(r)).map(|r| corners(r, slot));
            if now.is_none() && !self.brushes.contains_key(&slot) {
                continue;
            }
            let now = now.unwrap_or_default();
            if self.brushes.get(&slot) == Some(&now) {
                continue;
            }
            for (at, _) in self.brushes.remove(&slot).unwrap_or_default() {
                if let Some(here) = self.points.get_mut(&at) {
                    here.retain(|m| m.slot != slot);
                    lit.extend(here.iter().map(|m| m.slot));
                    if here.is_empty() {
                        self.points.remove(&at);
                    }
                }
            }
            for &(at, m) in &now {
                let here = self.points.entry(at).or_default();
                lit.extend(here.iter().map(|m| m.slot).filter(|&s| s != slot));
                here.push(m);
            }
            if !now.is_empty() {
                self.brushes.insert(slot, now);
            }
        }
        lit
    }

    /// The normal the corner at `p` of a face looking along `n` is lit by.
    fn normal(&self, p: [f32; 3], n: [f32; 3]) -> [f32; 3] {
        let v = |a: [f32; 3]| DVec3::new(a[0].into(), a[1].into(), a[2].into());
        let own = v(n);
        let Some(here) = self.points.get(&place(v(p))) else {
            return n;
        };
        // Two brushes' faces against each other: inside the wall.
        let inside = |m: &Meets| {
            let against = |o: &Meets| o.slot != m.slot && o.normal.dot(m.normal) < -0.9;
            here.iter().any(against)
        };
        let sum = here
            .iter()
            .filter(|m| m.normal.dot(own) > LIMIT && !inside(m))
            .fold(DVec3::ZERO, |s, m| s + m.normal * m.angle);
        match sum.length() {
            l if l > 1e-6 => (sum / l).to_array().map(|x| x as f32),
            _ => n,
        }
    }

    /// Lights the corners `verts` of the brush at `slot` smoothly, when it is
    /// a smooth one.
    pub fn light(&self, slot: u32, verts: &mut [crate::mapview::Vertex]) {
        if !self.brushes.contains_key(&slot) {
            return;
        }
        for v in verts {
            let n = self.normal([v[0], v[1], v[2]], [v[3], v[4], v[5]]);
            v[3..6].copy_from_slice(&n);
        }
    }
}

/// The corners of `rec`'s faces.
fn corners(rec: &Map, slot: u32) -> Vec<(Place, Meets)> {
    let Some(shape) = brush::get_shape(rec, &brush::Solve).filter(|s| s.is_valid()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for face in shape.faces().filter(|f| f.indices.len() >= 3) {
        let p: Vec<DVec3> = face
            .indices
            .iter()
            .map(|&i| shape.mesh.verts[i as usize])
            .collect();
        for (i, &at) in p.iter().enumerate() {
            let to = |q: DVec3| (q - at).normalize_or_zero();
            let (a, b) = (to(p[(i + p.len() - 1) % p.len()]), to(p[(i + 1) % p.len()]));
            let angle = a.dot(b).clamp(-1.0, 1.0).acos();
            let normal = DVec3::new(face.normal.x, face.normal.y, face.normal.z);
            out.push((
                place(at),
                Meets {
                    slot,
                    normal,
                    angle,
                },
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: [[f32; 3]; 2] = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];

    fn world(brushes: &str) -> World {
        let text = format!(r#"{{"brushes": [{brushes}], "things": []}}"#);
        let doc = fio_json::parse(&text).unwrap();
        World::from_level(&doc).unwrap()
    }

    /// A wedge standing on y 0..64 whose sloped face looks between +x and +y,
    /// from (x, 64) down to (x + 64, y0).
    fn boxes(smooth: bool, tilt: f64) -> String {
        let (s, c) = tilt.to_radians().sin_cos();
        let plane = |n: [f64; 3], d: f64| {
            format!(
                r#"{{"n": [{}, {}, {}], "d": {d}, "texture": "a.png"}}"#,
                n[0], n[1], n[2]
            )
        };
        // Two slabs that meet along x = 0: one flat on top, the other's top
        // tilted by `tilt`, down towards +x.
        let flat = [
            plane([0.0, 1.0, 0.0], 32.0),
            plane([0.0, -1.0, 0.0], 32.0),
            plane([1.0, 0.0, 0.0], 32.0),
            plane([-1.0, 0.0, 0.0], 32.0),
            plane([0.0, 0.0, 1.0], 32.0),
            plane([0.0, 0.0, -1.0], 32.0),
        ];
        let sloped = [
            plane([s, c, 0.0], -32.0 * s + 32.0 * c),
            plane([0.0, -1.0, 0.0], 32.0),
            plane([1.0, 0.0, 0.0], 32.0),
            plane([-1.0, 0.0, 0.0], 32.0),
            plane([0.0, 0.0, 1.0], 32.0),
            plane([0.0, 0.0, -1.0], 32.0),
        ];
        let b = |id: &str, x: f64, planes: &[String]| {
            format!(
                r#"{{"id": "{id}", "name": "{id}", "pos": [{x}, 0, 0], "size": [64, 64, 64],
                "{KEY}": {smooth}, "geometry": {{"planes": [{}]}}}}"#,
                planes.join(",")
            )
        };
        format!("{},{}", b("a", -32.0, &flat), b("b", 32.0, &sloped))
    }

    fn all(w: &World) -> (Smooth, BTreeSet<u32>) {
        let mut s = Smooth::default();
        let lit = s.update(w, (0..w.brushes.len()).map(|r| w.brushes.handle(r).slot));
        (s, lit)
    }

    #[test]
    fn two_brushes_that_meet_are_lit_as_one_round_surface() {
        let w = world(&boxes(true, 30.0));
        let (s, _) = all(&w);
        assert_eq!(s.len(), 2);
        let up = [0.0, 1.0, 0.0];
        let slope = [0.5, 0.866_025_4, 0.0];
        // At the join both tops are lit by the same normal, half way between.
        let (a, b) = (
            s.normal([0.0, 32.0, 32.0], up),
            s.normal([0.0, 32.0, 32.0], slope),
        );
        for k in 0..3 {
            assert!((a[k] - b[k]).abs() < 1e-6, "{a:?} {b:?}");
        }
        let half = 15f32.to_radians();
        assert!(
            (a[0] - half.sin()).abs() < 1e-3 && (a[1] - half.cos()).abs() < 1e-3,
            "{a:?}"
        );
        // Away from it the flat top stays flat: its sides are at a right angle.
        assert_eq!(s.normal([-64.0, 32.0, 32.0], up), up);
    }

    #[test]
    fn a_sharp_corner_stays_an_edge() {
        let w = world(&boxes(true, 80.0));
        let (s, _) = all(&w);
        let up = [0.0, 1.0, 0.0];
        let n = s.normal([0.0, 32.0, 32.0], up);
        assert!(n[1] > 0.999, "{n:?}");
    }

    #[test]
    fn a_brush_that_is_not_ticked_costs_and_changes_nothing() {
        let w = world(&boxes(false, 30.0));
        let (s, lit) = all(&w);
        assert!(s.is_empty() && lit.is_empty() && s.points.is_empty());
        let mut v = [[0.0f32; 16]; 2];
        for (v, n) in v.iter_mut().zip(N) {
            v[3..6].copy_from_slice(&n);
        }
        let was = v;
        s.light(w.brushes.handle(0).slot, &mut v);
        assert_eq!(v, was);
    }

    #[test]
    fn only_the_neighbours_of_a_changed_brush_are_lit_again() {
        let far = boxes(true, 30.0)
            .replace(
                r#""id": "a", "name": "a", "pos": [-32"#,
                r#""id": "c", "name": "c", "pos": [4064"#,
            )
            .replace(
                r#""id": "b", "name": "b", "pos": [32"#,
                r#""id": "d", "name": "d", "pos": [4128"#,
            );
        let mut w = world(&format!("{},{far}", boxes(true, 30.0)));
        let (mut s, _) = all(&w);
        assert_eq!(s.len(), 4);
        let slot = |w: &World, r: usize| w.brushes.handle(r).slot;
        let one = [slot(&w, 0)];
        assert!(s.update(&w, one.into_iter()).is_empty(), "nothing changed");
        let mut rec = w.brushes.records[0].clone();
        rec.insert(KEY, fio_json::Value::Bool(false));
        let h = w.brushes.handle(0);
        w.replace_brush_record(h, rec);
        assert_eq!(s.update(&w, one.into_iter()), BTreeSet::from([slot(&w, 1)]));
        assert_eq!(s.len(), 3);
        let n = s.normal([0.0, 32.0, 32.0], [0.5, 0.866_025_4, 0.0]);
        assert!(
            (n[0] - 0.5).abs() < 1e-6,
            "nobody left to share the corner with: {n:?}"
        );
    }
}

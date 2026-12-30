//! Whether a light's reach comes into a view, exactly: for the System
//! Monitor's lights and shadows, a few rows of a dense table in a measured
//! frame. (The culling's test, `cull.rs`, may keep what is just outside a
//! corner; a figure may not count it.) Walls are not asked about.

use crate::lightgrid::{reach_of, Plan, Reach};

type V = [f64; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// What a camera sees: the solid between its six planes, and no farther than
/// the view distance.
pub struct Seen {
    /// `(n, d)`, `dot(n, p) + d >= 0` inside.
    planes: [(V, f64); 6],
    /// Its six sides, the corners of each in order around it.
    sides: [[V; 4]; 6],
    eye: V,
    far: f64,
}

/// A side's corners; bit 0: right, bit 1: top, bit 2: far.
const SIDES: [[usize; 4]; 6] = [
    [0, 2, 6, 4],
    [1, 3, 7, 5],
    [0, 1, 5, 4],
    [2, 3, 7, 6],
    [0, 1, 3, 2],
    [4, 5, 7, 6],
];

impl Seen {
    /// Of a view-projection, from `eye`, to the view distance `far`.
    pub fn new(view_proj: &[f32; 16], eye: [f32; 3], far: f32) -> Seen {
        let planes = crate::cull::planes_of(view_proj).map(|p| {
            let n = [p[0], p[1], p[2]].map(f64::from);
            let long = dot(n, n).sqrt();
            (n.map(|v| v / long), f64::from(p[3]) / long)
        });
        // Where three planes meet.
        let corner = |i: usize| {
            let [a, b, c] = [i & 1, 2 + (i >> 1 & 1), 4 + (i >> 2)].map(|k| planes[k]);
            let (bc, ca, ab) = (cross(b.0, c.0), cross(c.0, a.0), cross(a.0, b.0));
            let by = dot(a.0, bc);
            [0, 1, 2].map(|k| -(a.1 * bc[k] + b.1 * ca[k] + c.1 * ab[k]) / by)
        };
        let corners: [V; 8] = std::array::from_fn(corner);
        Seen {
            planes,
            sides: SIDES.map(|side| side.map(|i| corners[i])),
            eye: eye.map(f64::from),
            far: f64::from(far),
        }
    }

    /// Whether the light of a packed row (`scene::LightRow`) reaches into it.
    pub fn lit_by(&self, row: &[f32; 16]) -> bool {
        match reach_of(row) {
            Reach::Nowhere => false,
            Reach::Everywhere => true,
            // (A volume's.)
            Reach::Box(lo, hi) if row[15] > 0.0 => {
                self.meets_box(lo.map(f64::from), hi.map(f64::from))
            }
            Reach::Turned(lo, hi, plan) => {
                let (dy, half) = ((hi[1] - lo[1]) * 0.5, plan.half);
                let half = [half[0], dy, half[1]].map(f64::from);
                self.beside(&plan, lo[1] + dy)
                    .meets_box(half.map(|h| -h), half)
            }
            Reach::Box(..) | Reach::Cone(..) => {
                let at = [row[0], row[1], row[2]].map(f64::from);
                self.meets_ball(at, f64::from(row[7].abs()))
            }
        }
    }

    /// The same as a box at an angle has it: from its middle, along its sides.
    fn beside(&self, plan: &Plan, y: f32) -> Seen {
        let [c, s] = plan.turn.map(f64::from);
        let at = [plan.at[0], y, plan.at[1]].map(f64::from);
        let way = |v: V| [v[0] * c - v[2] * s, v[1], v[0] * s + v[2] * c];
        let place = |p: V| way(sub(p, at));
        Seen {
            planes: self.planes.map(|(n, d)| (way(n), d + dot(n, at))),
            sides: self.sides.map(|side| side.map(place)),
            eye: place(self.eye),
            far: self.far,
        }
    }

    fn holds(&self, p: V) -> bool {
        self.planes.iter().all(|(n, d)| dot(*n, p) + d >= 0.0)
    }

    /// Whether any of a ball is in it.
    pub fn meets_ball(&self, at: V, r: f64) -> bool {
        let from_eye = sub(at, self.eye);
        let near = dot(from_eye, from_eye).sqrt() - r < self.far;
        let touches = |side: &[V; 4]| distance(at, side) < r;
        r > 0.0 && near && (self.holds(at) || self.sides.iter().any(touches))
    }

    fn meets_box(&self, lo: V, hi: V) -> bool {
        let gap = |k: usize| (lo[k] - self.eye[k]).max(self.eye[k] - hi[k]).max(0.0);
        let near = [0, 1, 2].map(gap);
        let middle = [0, 1, 2].map(|k| (lo[k] + hi[k]) * 0.5);
        // A side goes through the box, or the box is wholly in or out.
        dot(near, near) < self.far * self.far
            && (self.sides.iter().any(|s| goes_through(s, lo, hi)) || self.holds(middle))
    }
}

/// How far `p` is from a flat convex `side`.
fn distance(p: V, side: &[V; 4]) -> f64 {
    let n = cross(sub(side[1], side[0]), sub(side[2], side[0]));
    let edges = || (0..4).map(|i| (side[i], side[(i + 1) % 4]));
    let turns = |(a, b): (V, V)| dot(n, cross(sub(b, a), sub(p, a)));
    if edges().all(|e| turns(e) >= 0.0) || edges().all(|e| turns(e) <= 0.0) {
        return dot(n, sub(p, side[0])).abs() / dot(n, n).sqrt();
    }
    let to_edge = |(a, b): (V, V)| {
        let (along, to) = (sub(b, a), sub(p, a));
        let t = (dot(to, along) / dot(along, along)).clamp(0.0, 1.0);
        let off = sub(to, along.map(|v| v * t));
        dot(off, off).sqrt()
    };
    edges().map(to_edge).fold(f64::INFINITY, f64::min)
}

/// Whether anything of `side` is in the box: what the box's planes leave of it.
fn goes_through(side: &[V; 4], lo: V, hi: V) -> bool {
    let mut left = side.to_vec();
    for k in 0..3 {
        for (at, way) in [(lo[k], 1.0), (hi[k], -1.0)] {
            let within = |p: &V| (p[k] - at) * way;
            let mut cut = Vec::with_capacity(left.len() + 1);
            for i in 0..left.len() {
                let (a, b) = (left[i], left[(i + 1) % left.len()]);
                let (da, db) = (within(&a), within(&b));
                if da >= 0.0 {
                    cut.push(a);
                }
                if (da >= 0.0) != (db >= 0.0) {
                    let t = da / (da - db);
                    cut.push([0, 1, 2].map(|j| a[j] + (b[j] - a[j]) * t));
                }
            }
            left = cut;
        }
    }
    !left.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From the origin along -z, 90 degrees each way, from 1 to 1000.
    fn seen() -> Seen {
        let (near, far) = (1.0f32, 1000.0f32);
        let a = far / (near - far);
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[11], m[14]) = (1.0, 1.0, a, -1.0, a * near);
        Seen::new(&m, [0.0; 3], far)
    }

    fn lamp(at: [f32; 3], r: f32) -> [f32; 16] {
        let mut row = [0.0; 16];
        row[..3].copy_from_slice(&at);
        (row[3], row[7]) = (1.0, r);
        row
    }

    fn volume(at: [f32; 3], half: [f32; 3]) -> [f32; 16] {
        let mut row = lamp(at, 5000.0);
        row[8..11].copy_from_slice(&at);
        // (It shines 16 past its box.)
        row[12..15].copy_from_slice(&half.map(|h| h - 16.0));
        row[15] = 1.0;
        row
    }

    #[test]
    fn a_lamp_is_in_view_when_its_reach_is() {
        let s = seen();
        for (at, r, lit) in [
            ([0.0, 0.0, -100.0], 1.0, true),
            ([0.0, 0.0, 100.0], 100.5, false),
            ([0.0, 0.0, 100.0], 101.5, true),
            // Beside the left side, which leans by 45 degrees: 100 / sqrt 2.
            ([-300.0, 0.0, -200.0], 70.0, false),
            ([-300.0, 0.0, -200.0], 71.5, true),
            // By the edge of two sides: each plane is 70.7 off, the edge 81.6.
            ([-300.0, 300.0, -200.0], 75.0, false),
            ([-300.0, 300.0, -200.0], 82.0, true),
            // Past the view distance, all in front.
            ([0.0, 0.0, -1100.0], 99.0, false),
            ([0.0, 0.0, -1100.0], 101.0, true),
            ([0.0, 0.0, -100.0], 0.0, false),
            ([0.0, 0.0, -100.0], f32::NAN, false),
            ([0.0, 0.0, 9e9], f32::INFINITY, true),
        ] {
            assert_eq!(s.lit_by(&lamp(at, r)), lit, "{at:?} reaching {r}");
        }
    }

    #[test]
    fn a_light_volume_is_in_view_when_its_box_is() {
        let s = seen();
        for (at, half, lit) in [
            ([0.0, 0.0, -100.0], [20.0; 3], true),
            ([0.0, 0.0, 100.0], [98.0; 3], false),
            // All of the view is in it.
            ([0.0; 3], [4000.0; 3], true),
            // A corner of it over the left side, then not.
            ([-300.0, 0.0, -200.0], [51.0, 20.0, 51.0], true),
            ([-300.0, 0.0, -200.0], [49.0, 20.0, 49.0], false),
            // A thin one right through.
            ([0.0, 0.0, -500.0], [3000.0, 17.0, 17.0], true),
        ] {
            assert_eq!(s.lit_by(&volume(at, half)), lit, "{at:?} {half:?}");
        }
        // Turned by 45 degrees, flat along the left side or square on to it.
        for (half, turn, lit) in [
            ([69.0, 20.0, 20.0], 1.0, false),
            ([72.0, 20.0, 20.0], 1.0, true),
            ([20.0, 20.0, 69.0], -1.0, false),
            ([20.0, 20.0, 72.0], -1.0, true),
            ([20.0, 20.0, 300.0], 1.0, false),
        ] {
            let mut row = volume([-300.0, 0.0, -200.0], half);
            row[11] = turn * (std::f32::consts::PI / 8.0).tan();
            assert_eq!(s.lit_by(&row), lit, "{half:?} {turn}");
        }
    }
}

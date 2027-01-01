//! Smoke in the air (Rust only; owner, 2027-01-01): nothing is stopped by it,
//! and nobody sees far through it.

/// How far one sees in the thickest smoke there is, world units: then 95%
/// is hidden. (How thick that looks is the owner's choice, by pictures.)
pub const SEES: f64 = 400.0;
/// As much of that between two, and the one does not make out the other: 80%
/// is hidden.
const HIDES: f64 = 0.53;
/// Places looked at along a line.
const LOOKS: usize = 16;
/// Half of a cloud's width and height, world units, where it has all spread.
pub const HALF: [f64; 3] = [420.0, 240.0, 420.0];
/// Within so much of where it is cut off it thins: a wall hides that, and a
/// corner shows no edge.
const EDGE: f64 = 40.0;

/// A cloud: round, thinner towards its edge, and cut off by the walls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Smoke {
    pub at: [f64; 3],
    /// How far it may go along each axis, towards less and towards more.
    pub reach: [[f64; 2]; 3],
    /// How far out it has spread, of [`HALF`] (more
    /// than 1: two clouds in one).
    pub spread: f64,
    /// How thick it is, of the thickest (0 to 1).
    pub thick: f64,
}

fn step(from: f64, to: f64, v: f64) -> f64 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Smoke {
    /// Whether a place is in what it may come to fill.
    pub fn holds(&self, p: [f64; 3]) -> bool {
        (0..3).all(|k| {
            let d = p[k] - self.at[k];
            -self.reach[k][0] < d && d < self.reach[k][1]
        })
    }

    /// How thick it is at a place, of its thickest: as the renderer has it
    /// (`passes/fog_volumes.rs`, `smoke_at`), but for the curls.
    fn thick_at(&self, p: [f64; 3]) -> f64 {
        let (mut out, mut whole) = (0.0, 1.0);
        for k in 0..3 {
            let d = p[k] - self.at[k];
            let far = d / (HALF[k] * self.spread);
            out += far * far;
            let [low, high] = self.reach[k];
            whole *= step(0.0, EDGE, d + low) * step(0.0, EDGE, high - d);
        }
        whole * (1.0 - step(0.3, 0.92, out.sqrt()))
    }

    /// How much of it is between two places, in world units of the thickest.
    fn between(&self, a: [f64; 3], b: [f64; 3]) -> f64 {
        let d: [f64; 3] = std::array::from_fn(|k| b[k] - a[k]);
        // The part of the way that is in its box.
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for k in 0..3 {
            let far = HALF[k] * self.spread;
            let low = self.at[k] - self.reach[k][0].min(far) - a[k];
            let high = self.at[k] + self.reach[k][1].min(far) - a[k];
            if d[k].abs() < 1e-9 {
                if low > 0.0 || high < 0.0 {
                    return 0.0;
                }
                continue;
            }
            let (s, e) = (low / d[k], high / d[k]);
            (from, to) = (from.max(s.min(e)), to.min(s.max(e)));
        }
        if from >= to {
            return 0.0;
        }
        let thick = |i: usize| {
            let t = from + (to - from) * (i as f64 + 0.5) / LOOKS as f64;
            self.thick_at(std::array::from_fn(|k| a[k] + d[k] * t))
        };
        let len = (to - from) * (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        (0..LOOKS).map(thick).sum::<f64>() / LOOKS as f64 * len * self.thick
    }
}

/// Whether the smoke hides `b` from `a`, as it does from a person.
pub fn hides(smoke: &[Smoke], a: [f64; 3], b: [f64; 3]) -> bool {
    !smoke.is_empty() && smoke.iter().map(|s| s.between(a, b)).sum::<f64>() > SEES * HIDES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thick_smoke_hides_and_thin_smoke_does_not() {
        let s = |thick| Smoke {
            at: [0.0; 3],
            reach: [[420.0, 420.0], [100.0, 240.0], [420.0, 100.0]],
            spread: 1.0,
            thick,
        };
        let (a, b) = ([-900.0, 0.0, 0.0], [900.0, 0.0, 0.0]);
        assert!(hides(&[s(1.0)], a, b) && hides(&[s(1.0)], b, a));
        assert!(!hides(&[s(0.25)], a, b) && !hides(&[], a, b));
        assert!(hides(&[s(0.25), s(0.25)], a, b));
        // (A long look does not miss it.)
        assert!(hides(&[s(1.0)], [-9000.0, 0.0, 0.0], [9000.0, 0.0, 0.0]));
        // Who stands in it is hidden, by a wall too, but not from who stands
        // beside them.
        assert!(hides(&[s(1.0)], a, [0.0; 3]));
        assert!(hides(&[s(1.0)], [-900.0, 0.0, 50.0], [0.0, 0.0, 50.0]));
        assert!(!hides(&[s(1.0)], [60.0, 0.0, 0.0], [0.0; 3]));
        // Past it, over it, and beyond the wall that stopped it.
        for (y, z) in [(0.0, 500.0), (0.0, -430.0), (0.0, 110.0), (250.0, 0.0)] {
            assert!(!hides(&[s(1.0)], [-900.0, y, z], [900.0, y, z]), "{y} {z}");
        }
        // While it is small, it hides what is right behind it.
        let small = Smoke {
            spread: 0.4,
            ..s(1.0)
        };
        let over = ([-900.0, 120.0, 0.0], [900.0, 120.0, 0.0]);
        assert!(hides(&[s(1.0)], over.0, over.1) && !hides(&[small], over.0, over.1));
    }
}

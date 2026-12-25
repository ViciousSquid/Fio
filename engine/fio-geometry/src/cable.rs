//! How a cable between two PathNodes hangs (Rust only): its sag by its
//! `cable_tension`, how long it is, and how it hangs when one of its ends is
//! moved and it stays as long as it was.
//!
//! It is a parabola: over a level `span` its middle is `deep` below the
//! straight line between its ends, whatever they differ in height.

use crate::py::py_round;
use fio_json::{Map, Value};
use fio_math::{det, DVec3};

/// How a PathNode is joined to its Next Node: [`CABLE`], or by nothing but
/// the path (the default, and the key is then left out).
pub const LINK: &str = "link";
pub const CABLE: &str = "cable";
/// From [`LOOSEST`] to 1, a straight line ([`sag`]).
pub const TENSION: &str = "cable_tension";
/// How long one is that hangs deeper than [`LOOSEST`] says, its ends having
/// been brought together. Nothing to one with more tension than that.
pub const LENGTH: &str = "cable_length";

pub const LOOSEST: f64 = 0.1;
pub const DEFAULT_TENSION: f64 = 0.8;

/// How far below the straight line between its ends the middle of a cable
/// hangs, over the ground between them: nothing at a tension of 1, a fortieth
/// at 0.8 (a telephone wire), a sixth at 0.5 and half at [`LOOSEST`].
pub fn sag(tension: f64) -> f64 {
    let loose = (1.0 - tension.clamp(LOOSEST, 1.0)) / (1.0 - LOOSEST);
    0.5 * loose * loose
}

fn span(a: DVec3, b: DVec3) -> f64 {
    det::hypot(b.x - a.x, b.z - a.z)
}

/// How long the cable from `a` to `b` is that hangs `deep`.
pub fn length(a: DVec3, b: DVec3, deep: f64) -> f64 {
    let (s, rise) = (span(a, b), b.y - a.y);
    if deep <= 1e-9 {
        return (b - a).length();
    }
    // Its slope goes evenly from the one of these to the other.
    let (v0, v1) = (rise - 4.0 * deep, rise + 4.0 * deep);
    if s < 1e-6 {
        // Straight down and up again.
        return (v1 * v1.abs() - v0 * v0.abs()) / (16.0 * deep);
    }
    let f = |v: f64| {
        let r = det::hypot(s, v);
        // (asinh, without losing its digits to a steep way down.)
        let up = det::ln((v.abs() + r) / s) * v.signum();
        (v * r + s * s * up) / 2.0
    };
    (f(v1) - f(v0)) / (8.0 * deep)
}

/// How deep a cable `long` hangs from `a` to `b`: not at all if it does not
/// even reach.
pub fn deep(a: DVec3, b: DVec3, long: f64) -> f64 {
    if long <= (b - a).length() {
        return 0.0;
    }
    let (mut lo, mut hi) = (0.0, long);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if length(a, b, mid) < long {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.0
}

fn number(p: &Map, key: &str) -> Option<f64> {
    p.get(key).and_then(Value::as_f64).filter(|v| v.is_finite())
}

/// How deep one hangs of this tension and, if it is as loose as it can be,
/// this length.
pub fn hangs(a: DVec3, b: DVec3, tension: f64, long: Option<f64>) -> f64 {
    let by = sag(tension) * span(a, b);
    match long.filter(|_| tension <= LOOSEST) {
        Some(long) => by.max(deep(a, b, long)),
        None => by,
    }
}

/// Whether a PathNode with these properties has a cable to its Next Node,
/// and that node's name.
pub fn to(p: &Map) -> Option<&str> {
    let text = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").trim();
    let next = text("next_node");
    (text(LINK).eq_ignore_ascii_case(CABLE) && !next.is_empty()).then_some(next)
}

/// How long the cable of the PathNode with the properties `p` is.
pub fn long(p: &Map, a: DVec3, b: DVec3) -> f64 {
    let t = number(p, TENSION).unwrap_or(DEFAULT_TENSION);
    length(a, b, hangs(a, b, t, number(p, LENGTH)))
}

/// Its ends are at `a` and `b` now and it is still `long`: its tension, and
/// its length if it hangs deeper than any tension says. Pulled further than
/// it reaches it is a straight line.
pub fn keep(p: &mut Map, a: DVec3, b: DVec3, long: f64) {
    let down = deep(a, b, long);
    let share = down / span(a, b).max(1e-9);
    let t = 1.0 - (1.0 - LOOSEST) * (2.0 * share).sqrt();
    if t < LOOSEST {
        p.insert(TENSION, Value::Float(LOOSEST));
        p.insert(LENGTH, Value::Float(py_round(long, 3)));
    } else {
        p.insert(TENSION, Value::Float(py_round(t, 4)));
        p.remove(LENGTH);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: DVec3 = DVec3::from_array([10.0, 300.0, -20.0]);

    /// As long as the many short pieces it can be cut into.
    #[test]
    fn its_length_is_that_of_the_curve() {
        for b in [
            [410.0, 300.0, 280.0],
            [110.0, 40.0, -20.0],
            [10.0, 500.0, -20.0],
        ] {
            let b = DVec3::from_array(b);
            for deep in [0.0, 0.5, 30.0, 400.0] {
                let at = |i: usize| {
                    let t = i as f64 / 20000.0;
                    A + (b - A) * t - DVec3::new(0.0, 4.0 * deep * t * (1.0 - t), 0.0)
                };
                let cut: f64 = (0..20000).map(|i| (at(i + 1) - at(i)).length()).sum();
                let l = length(A, b, deep);
                assert!((l - cut).abs() < 0.01, "{b:?} {deep}: {l} {cut}");
                // (One that goes straight up is as long however little it hangs.)
                if span(A, b) > 1.0 {
                    assert!((super::deep(A, b, l) - deep).abs() < 0.05, "{b:?} {deep}");
                }
            }
        }
    }

    /// One end goes about: the cable is as long as it was wherever it
    /// reaches, straight where it does not, and as it was back home.
    #[test]
    fn it_stays_as_long_as_it_was() {
        let home = DVec3::new(410.0, 300.0, -20.0);
        let mut p = Map::new();
        p.insert(TENSION, Value::Float(0.6));
        let l = long(&p, A, home);
        for (to, taut) in [
            ([310.0, 250.0, -20.0], false),
            ([60.0, 300.0, -20.0], false),
            ([10.0, 290.0, -20.0], false),
            ([10.0, 300.0, 900.0], true),
            ([410.0, 300.0, -20.0], false),
        ] {
            let b = DVec3::from_array(to);
            keep(&mut p, A, b, l);
            if taut {
                assert_eq!(number(&p, TENSION), Some(1.0));
            } else {
                assert!(
                    (long(&p, A, b) - l).abs() < 0.3,
                    "{to:?} {}",
                    long(&p, A, b)
                );
            }
        }
        assert!((number(&p, TENSION).unwrap() - 0.6).abs() < 1e-3 && !p.contains_key(LENGTH));
    }

    /// The loosest is never tighter for having been given a length.
    #[test]
    fn a_length_only_makes_the_loosest_looser() {
        let b = DVec3::new(410.0, 300.0, -20.0);
        assert_eq!(hangs(A, b, LOOSEST, Some(1.0)), hangs(A, b, LOOSEST, None));
        assert_eq!(hangs(A, b, 0.5, Some(5000.0)), hangs(A, b, 0.5, None));
        assert!(hangs(A, b, LOOSEST, Some(5000.0)) > 2000.0);
    }
}

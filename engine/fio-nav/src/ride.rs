//! Riding: where a mover stops, and how long a trip on it takes.

use crate::{distance, length, paths, P3};
use fio_json::{Map, Value};
use fio_world::World;

/// How fast a monster walks, in units a second: what a second of waiting or
/// riding counts for in a route.
pub const WALKS: f64 = 90.0;

/// A mover whose path has more stops than this is not ridden.
const MOST_STOPS: usize = 1_000;

/// Where a mover goes, and when.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    /// The places it stops at (its centre there), the one it starts at
    /// first; one that goes to and fro for ever, its two ends.
    pub stops: Vec<P3>,
    /// The seconds from each stop to the next, the wait there included; the
    /// last one's is the way on to `back_to`.
    secs: Vec<f64>,
    /// The stop the last leads back to; `None`: it ends there.
    back_to: Option<usize>,
}

fn number(m: &Map, key: &str, or: f64) -> f64 {
    m.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(or)
}

impl Line {
    /// Of the mover `rec`, its centre at `centre` to start with.
    pub fn of(world: &World, rec: &Map, centre: P3) -> Line {
        let speed = number(rec, "speed", 64.0).abs();
        let text = |key: &str| rec.get(key).and_then(Value::as_str).unwrap_or("");
        if speed <= 0.0 {
            return Line { stops: vec![centre], secs: vec![0.0], back_to: None };
        }
        if !text("path_target").is_empty() {
            let (stops, back) = paths::stops_from(world, text("path_target"));
            if stops.len() > MOST_STOPS {
                return Line { stops: vec![centre], secs: vec![0.0], back_to: None };
            }
            let mut line = Line { stops: vec![centre], secs: Vec::new(), back_to: back.map(|b| b + 1) };
            // The speed on a leg is the node's it goes to.
            let secs = |from: P3, to: &paths::Stop| distance(from, to.pos) / (speed * to.speed.max(0.01)) + to.wait;
            for s in &stops {
                let from = line.stops[line.stops.len() - 1];
                line.secs.push(secs(from, s));
                line.stops.push(s.pos);
            }
            line.secs.push(back.map_or(0.0, |b| secs(line.stops[line.stops.len() - 1], &stops[b])));
            return line;
        }
        let far = number(rec, "distance", 128.0);
        let d = rec.get("direction").and_then(Value::as_vec3).unwrap_or([0.0, 1.0, 0.0]);
        let len = length(d);
        if rec.get("rotate").is_some_and(Value::truthy) || far <= 0.0 || len == 0.0 {
            return Line { stops: vec![centre], secs: vec![0.0], back_to: None };
        }
        let end = [centre[0] + d[0] / len * far, centre[1] + d[1] / len * far, centre[2] + d[2] / len * far];
        Line { stops: vec![centre, end], secs: vec![far / speed; 2], back_to: Some(0) }
    }

    /// From being at stop `i` to being at the first stop after it that is
    /// one of `to` (of several at one moment, the first of the line): the
    /// seconds, and which. `None`: it does not go that way (again), or not
    /// in less than `most`.
    fn trip(&self, i: usize, to: &[bool], most: f64) -> Option<(f64, usize)> {
        // One that starts off its ring is there once, before anybody is.
        if self.back_to.is_some_and(|b| i < b) {
            return None;
        }
        let (mut at, mut secs) = (i, 0.0);
        let mut found: Option<(f64, usize)> = None;
        for _ in 0..self.stops.len() {
            secs += self.secs[at];
            if secs >= most || found.is_some_and(|f| secs > f.0) {
                break;
            }
            at = match (at + 1 < self.stops.len(), self.back_to) {
                (true, _) => at + 1,
                (false, Some(b)) => b,
                (false, None) => break,
            };
            if at != i && to[at] && found.is_none_or(|f| at < f.1) {
                found = Some((secs, at));
            }
        }
        found
    }

    /// The way from the stop at `from` to the one at `to`, over those between
    /// them: each with the seconds from the one before. `None`: one of the
    /// two is no stop of the line, or it does not go that way.
    pub fn way(&self, from: P3, to: P3) -> Option<Vec<(P3, f64)>> {
        let is = |p: P3| move |s: &P3| distance(*s, p) <= 1.0;
        let i = self.stops.iter().position(is(from))?;
        let there: Vec<bool> = self.stops.iter().map(is(to)).collect();
        let (_, j) = self.trip(i, &there, f64::INFINITY)?;
        let mut way = vec![(self.stops[i], 0.0)];
        let mut at = i;
        while at != j {
            let next = if at + 1 < self.stops.len() { at + 1 } else { self.back_to? };
            way.push((self.stops[next], self.secs[at]));
            at = next;
        }
        Some(way)
    }

    /// The same as one sees it who stands `up`.
    pub fn turned(&self, up: u8) -> Line {
        Line { stops: self.stops.iter().map(|p| crate::turn::local(up, *p)).collect(), ..self.clone() }
    }

    /// The seconds until it is where it was again.
    pub fn round(&self) -> f64 {
        self.secs[self.back_to.unwrap_or(0)..].iter().sum()
    }

    /// The quickest trip from a stop for which `from` holds to one for which
    /// `to` does: the two stops, and what it counts for in a route, the wait
    /// for it (half its round) included.
    pub fn between(&self, from: impl Fn(P3) -> bool, to: impl Fn(P3) -> bool) -> Option<(P3, P3, f64)> {
        let mut best: Option<(f64, P3, P3)> = None;
        let to: Vec<bool> = self.stops.iter().map(|p| to(*p)).collect();
        if !to.contains(&true) {
            return None;
        }
        for (i, &a) in self.stops.iter().enumerate().filter(|(_, p)| from(**p)) {
            if let Some((secs, j)) = self.trip(i, &to, best.map_or(f64::INFINITY, |b| b.0)) {
                best = Some((secs, a, self.stops[j]));
            }
        }
        best.map(|(secs, a, b)| (a, b, (secs + self.round() * 0.5) * WALKS))
    }
}

/// Whether someone with their feet at `at` is beside a mover, or on it, when
/// its centre is at `stop`: within `reach` of its edge, and level with its
/// top. `half`: half its size.
pub fn beside(half: P3, stop: P3, at: P3, reach: f64, step_up: f64) -> bool {
    (at[1] - (stop[1] + half[1])).abs() <= step_up.max(16.0) && (at[0] - stop[0]).abs() <= half[0] + reach && (at[2] - stop[2]).abs() <= half[2] + reach
}

/// How far from a mover's edge a node for a body `wide` may be.
pub fn reach(wide: f64) -> f64 {
    wide.max(64.0) * 1.5
}

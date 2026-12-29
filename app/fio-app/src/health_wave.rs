//! The Mexican wave of Sml health (owner, 2026-12-29): those lying near each
//! other find each other as play starts, and rise one after the other, from the
//! farthest to the nearest as the player sees them. One alone bobs gently.
//! Only the picture rises; what is picked up stays where it is.

use std::collections::BTreeMap;

/// As near as this, from one to the next, they are of one group.
const NEAR: f64 = 160.0;
/// How high one rises, for how long, how long after its neighbour, and how
/// often the wave goes through.
pub const HIGH: f64 = 16.0;
const RISES: f64 = 0.55;
const AFTER: f64 = 0.14;
const EVERY: f64 = 2.0;
/// One alone: how high it bobs and how long that takes.
const BOBS: f64 = 7.0;
const BOB: f64 = 2.6;
/// So far to the side of a group's middle its wave has turned round whole.
const TURNS: f64 = 96.0;

/// One of a group.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    at: [f64; 3],
    middle: [f64; 3],
    /// Along the group, over the way from one to the next: `None` alone.
    along: Option<[f64; 3]>,
}

/// All Sml health in play, by row.
#[derive(Default)]
pub struct Waves(BTreeMap<u32, Place>);

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| a[k] * b[k]).sum()
}

fn from(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| b[k] - a[k])
}

impl Waves {
    pub fn rows(&self) -> impl Iterator<Item = &u32> {
        self.0.keys()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn renumber(&mut self, now: impl Fn(u32) -> Option<u32>) {
        let was = std::mem::take(&mut self.0);
        self.0 = was
            .into_iter()
            .filter_map(|(row, p)| Some((now(row)?, p)))
            .collect();
    }

    /// `row` has gone. The others keep their time.
    pub fn forget(&mut self, row: u32) {
        self.0.remove(&row);
    }

    /// `row` lies at `at`. True when it is new there: the groups are to be
    /// found again ([`Waves::find`]). (One taken and come back is not.)
    pub fn put(&mut self, row: u32, at: [f64; 3]) -> bool {
        if self.0.get(&row).is_some_and(|p| p.at == at) {
            return false;
        }
        let alone = Place {
            at,
            middle: at,
            along: None,
        };
        self.0.insert(row, alone);
        true
    }

    /// Who lies near whom.
    pub fn find(&mut self) {
        let all: Vec<(u32, [f64; 3])> = self.0.iter().map(|(&r, p)| (r, p.at)).collect();
        let far = |i: usize, j: usize| {
            let d = from(all[i].1, all[j].1);
            dot(d, d).sqrt()
        };
        let mut left: Vec<usize> = (0..all.len()).collect();
        while let Some(first) = left.pop() {
            let mut group = vec![first];
            let mut seen = 0;
            while let Some(&i) = group.get(seen) {
                seen += 1;
                left.retain(|&j| {
                    let near = far(i, j) <= NEAR;
                    if near {
                        group.push(j);
                    }
                    !near
                });
            }
            // It runs along the line of the two farthest from each other.
            let (mut ends, mut long) = ((first, first), 0.0);
            for (n, &i) in group.iter().enumerate() {
                for &j in &group[n + 1..] {
                    if far(i, j) > long {
                        (ends, long) = ((i, j), far(i, j));
                    }
                }
            }
            let n = group.len() as f64;
            let middle =
                std::array::from_fn(|k| group.iter().map(|&i| all[i].1[k]).sum::<f64>() / n);
            let step = long / (n - 1.0);
            let line = from(all[ends.0].1, all[ends.1].1);
            let along = (long > 0.0).then(|| line.map(|v| v / long / step));
            for i in group {
                let (row, at) = all[i];
                self.0.insert(row, Place { at, middle, along });
            }
        }
    }

    /// How far `row`'s picture is up at `clock`, seen from `eye`.
    pub fn rise(&self, row: u32, clock: f64, eye: [f64; 3]) -> f64 {
        let Some(p) = self.0.get(&row) else {
            return 0.0;
        };
        let Some(along) = p.along else {
            // (Two far from each other not at the same time.)
            let t = clock / BOB + (p.at[0] + p.at[2]) / 700.0;
            return BOBS * (0.5 - 0.5 * (std::f64::consts::TAU * t).cos());
        };
        let length = dot(along, along).sqrt();
        // Which end the player is at: 1 the far one of the line, -1 the near.
        let side = dot(from(p.middle, eye), along) / length / TURNS;
        let turn = dot(from(p.middle, p.at), along) * side.clamp(-1.0, 1.0);
        let t = (clock - turn * AFTER).rem_euclid(EVERY) / RISES;
        match t < 1.0 {
            true => HIGH * (std::f64::consts::PI * t).sin().powi(2),
            false => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_of(n: u32) -> Waves {
        let mut w = Waves::default();
        for i in 0..n {
            assert!(w.put(i, [f64::from(i) * 60.0, 20.0, 0.0]));
        }
        w.find();
        w
    }

    /// When each is at its highest in the wave that goes through at 10 s.
    fn tops(w: &Waves, rows: &[u32], eye: [f64; 3]) -> Vec<i32> {
        let up = |row: u32, ms: i32| w.rise(row, f64::from(ms) / 1000.0, eye);
        let top = |&row: &u32| {
            let best = |a: &i32, b: &i32| up(row, *a).total_cmp(&up(row, *b));
            (9_300..11_300).max_by(best).unwrap()
        };
        rows.iter().map(top).collect()
    }

    /// From the farthest to the nearest, from whichever end one looks.
    #[test]
    fn a_wave_runs_towards_who_looks() {
        for n in [4, 5] {
            let w = row_of(n);
            let rows: Vec<u32> = (0..n).collect();
            let right = tops(&w, &rows, [900.0, 60.0, 0.0]);
            assert!(right.windows(2).all(|w| w[1] - w[0] == 140), "{right:?}");
            let left = tops(&w, &rows, [-900.0, 60.0, 0.0]);
            assert!(left.windows(2).all(|w| w[0] - w[1] == 140), "{left:?}");
        }
    }

    /// Nobody goes below where they lie, nor leaps as the player walks past.
    #[test]
    fn it_rises_softly_from_where_it_lies() {
        let w = row_of(5);
        for row in 0..5 {
            let mut was = None;
            for i in 0..4000 {
                let t = f64::from(i) / 60.0;
                let up = w.rise(row, t, [f64::from(i) - 1500.0, 60.0, 30.0]);
                assert!((0.0..=HIGH).contains(&up));
                if let Some(was) = was.replace(up) {
                    assert!((up - was).abs() < 3.0, "{row} at {t}: {was} to {up}");
                }
            }
        }
    }

    /// Taking one changes nothing for the others, nor does its coming back;
    /// one alone bobs, softly and all the time.
    #[test]
    fn who_is_left_keeps_time() {
        let eye = [900.0, 60.0, 0.0];
        let mut w = row_of(5);
        assert!(w.put(9, [5000.0, 20.0, 0.0]));
        w.find();
        let bob: Vec<f64> = (0..160)
            .map(|i| w.rise(9, f64::from(i) / 60.0, eye))
            .collect();
        assert!(bob.windows(2).all(|w| (w[1] - w[0]).abs() < 0.2));
        assert!(bob.iter().all(|&up| (0.0..=BOBS).contains(&up)));
        assert!(bob.iter().any(|&up| up > 0.99 * BOBS) && bob.iter().any(|&up| up < 0.1));
        let was = tops(&w, &[0, 1, 3, 4], eye);
        assert!(!w.put(2, [120.0, 20.0, 0.0]));
        w.forget(2);
        assert_eq!(tops(&w, &[0, 1, 3, 4], eye), was);
    }
}

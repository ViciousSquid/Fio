//! The nearest enemy of a monster.
//!
//! `_nearest_enemy_rows(pos, team_id, alive, max_range)`: a row's nearest
//! living enemy row (`f32` distances; the earliest row on a tie, as `argmin`).
//! Python measures every pair. Here a search goes outward from where the
//! monster stands ([`crate::crowd::Crowd::outward`]) until whoever is left is
//! further than the best it has: among hundreds of monsters it looks at some
//! dozens. Nothing nearer, or as near, is passed over, so the answer is that of
//! all pairs, to the bit.
//!
//! Who is whose enemy is [`crate::props::hostile`]'s to say.

/// Monsters asking at once from which their searches are split across cores.
/// Below it they are cheaper than handing work to the pool.
pub const PARALLEL_MIN: usize = 4096;

/// The least distance found from a place, and the first row at it.
#[derive(Clone, Copy, Debug)]
pub struct Best {
    at: [f32; 3],
    d: f32,
    row: u32,
    /// What rounding a place to `f32` can make of a distance here.
    slack: f64,
}

impl Best {
    /// Nobody yet, of those within `range` of `at`.
    pub fn within(at: [f64; 3], range: f64) -> Best {
        Best {
            at: at.map(|v| v as f32),
            d: range as f32 * range as f32,
            row: u32::MAX,
            slack: 0.01 + (at[0].abs() + at[2].abs()) * 1e-6,
        }
    }

    /// `row`, at `pos`, if it is nearer and `counts`: which is asked only then,
    /// as few are. (NaN and infinity are never taken.)
    #[inline]
    pub fn offer(&mut self, pos: [f64; 3], row: u32, counts: impl FnOnce() -> bool) {
        let dx = self.at[0] - pos[0] as f32;
        let dy = self.at[1] - pos[1] as f32;
        let dz = self.at[2] - pos[2] as f32;
        let d = (dx * dx + dy * dy) + dz * dz;
        let nearer = d < self.d || (d == self.d && row < self.row);
        if nearer && d < f32::INFINITY && counts() {
            (self.d, self.row) = (d, row);
        }
    }

    /// Whether one `least` away or further may be as near as the best.
    #[inline]
    pub fn reaches(&self, least: f64) -> bool {
        let least = (least - self.slack - least * 1e-6).max(0.0);
        least * least <= f64::from(self.d)
    }

    pub fn row(self) -> Option<usize> {
        (self.row != u32::MAX).then_some(self.row as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crowd::{Crowd, Here};
    use crate::props::{hostile, Side, Whom};

    /// The original loop: every active row against every active row in row
    /// order, `d < best`.
    fn reference(
        pos: &[[f64; 3]],
        side: &[Side<u32>],
        non_hostile: &[bool],
        alive: &[bool],
        max_range: f64,
    ) -> Vec<Option<usize>> {
        let count = pos.len();
        let mut nearest = vec![None; count];
        let limit = max_range as f32 * max_range as f32;
        let p: Vec<[f32; 3]> = pos.iter().map(|p| p.map(|v| v as f32)).collect();
        for r in (0..count).filter(|&r| alive[r] && side[r] != Side::None) {
            let (mut best, mut best_row) = (f32::INFINITY, None);
            for c in (0..count).filter(|&c| alive[c]) {
                let foe = if side[r] == Side::Player {
                    side[c] != Side::Player && !(side[c] == Side::None && non_hostile[c])
                } else {
                    side[c] != Side::None && side[c] != side[r]
                };
                if !foe {
                    continue;
                }
                let (dx, dy, dz) = (p[r][0] - p[c][0], p[r][1] - p[c][1], p[r][2] - p[c][2]);
                let d = (dx * dx + dy * dy) + dz * dz;
                if d < best {
                    (best, best_row) = (d, Some(c));
                }
            }
            if best <= limit {
                nearest[r] = best_row;
            }
        }
        nearest
    }

    fn search(
        pos: &[[f64; 3]],
        side: &[Side<u32>],
        calm: &[bool],
        alive: &[bool],
        range: f64,
    ) -> Vec<Option<usize>> {
        // (Of a monster's row alone, which is its side's number here.)
        let mut crowd = Crowd::new(256.0);
        crowd.clear(pos.len());
        for r in (0..pos.len()).filter(|&r| alive[r]) {
            crowd.put(Here {
                pos: pos[r],
                row: r as u32,
                side: 0,
                non_hostile: calm[r],
                hidden: false,
            });
        }
        let one = |r: usize| {
            if !alive[r] || side[r] == Side::None {
                return None;
            }
            let mut best = Best::within(pos[r], range);
            crowd.outward(
                pos[r],
                &mut best,
                |_| false,
                |best, h| {
                    let whom = Whom::Monster {
                        side: side[h.row as usize],
                        non_hostile: h.non_hostile,
                    };
                    best.offer(h.pos, h.row, || hostile(side[r], whom));
                },
                |best, least| best.reaches(least),
            );
            best.row()
        };
        (0..pos.len()).map(one).collect()
    }

    #[test]
    fn nearest_enemy_matches_the_reference_on_any_layout() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..280 {
            let n = [0, 1, 2, 7, 8, 9, 31, 64, 300, 700][case % 10];
            let teams = [1, 2, 3, 5, 8, 9, 40][case % 7] as u64;
            // Integer positions on a small grid: many exact ties. (No place
            // in the World is no number.)
            let pos: Vec<[f64; 3]> = (0..n)
                .map(|_| {
                    let long = [[90, 9, 9], [9, 9, 90], [90, 9, 90]][case / 7 % 3];
                    // Far from the origin, `f32` is coarse.
                    let off = [0.0, -700.0, 4e6 + 0.3][case / 5 % 3];
                    long.map(|long| (next() % long) as f64 * 16.0 + off)
                })
                .collect();
            // Every other round of the cases with the player's allies.
            let allies = case / 10 % 2 == 1;
            let side: Vec<Side<u32>> = (0..n)
                .map(|_| match (next() % (teams + 1)) as u32 {
                    0 => Side::None,
                    1 if allies => Side::Player,
                    t => Side::Team(t),
                })
                .collect();
            let calm: Vec<bool> = (0..n).map(|_| next() % 5 == 0).collect();
            let alive: Vec<bool> = (0..n).map(|_| next() % 7 != 0).collect();
            let range = [1e9, 64.0, 0.0, f64::INFINITY, 1024.0][case / 3 % 5];
            let want = reference(&pos, &side, &calm, &alive, range);
            let found = search(&pos, &side, &calm, &alive, range);
            assert_eq!(found, want, "case {case}");
        }
    }

    #[test]
    fn nearest_enemy_is_the_first_minimum_within_range() {
        let pos = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [-10.0, 0.0, 0.0],
            [5.0, 0.0, 0.0],
            [5000.0, 0.0, 0.0],
        ];
        let side = [0, 1, 1, 0, 1].map(Side::Team);
        let near = search(&pos, &side, &[false; 5], &[true; 5], 1024.0);
        assert_eq!(near, [Some(1), Some(3), Some(0), Some(1), None]);
    }
}

//! The nearest enemy of a monster, and of every monster.
//!
//! `_nearest_enemy_rows(pos, team_id, alive, max_range)`: each row's nearest
//! living enemy row, or -1 (float32 distances; the earliest row on a tie, as
//! `argmin`). Python measures every pair. Here the candidates lie sorted along
//! the wider of the two level axes, and a search walks outward from its own
//! place, both ways, until what is left is further along that axis alone than
//! the best it has: among hundreds of monsters it looks at some dozens. The
//! distance along one axis, squared, is never more than the whole (rounding
//! keeps the order), so nothing nearer, or as near, is passed over: the answer
//! is that of all pairs, to the bit.
//!
//! Who is whose enemy is [`hostile`]'s to say.

use crate::props::{hostile, Side, Whom};

/// Rows at which [`nearest_enemy_rows`] splits its rows across cores. Below
/// it the whole search is cheaper than handing work to the pool.
pub const NEAREST_PARALLEL_MIN_ROWS: usize = 4096;

/// Candidates measured at a time.
const LANES: usize = 8;

/// With more sides than this the teams search one list, each its own team
/// masked, not a list each.
const LISTS: usize = 8;

/// The monsters' columns a search reads.
#[derive(Clone, Copy)]
pub struct Field<'a> {
    pub pos: &'a [[f64; 3]],
    pub side: &'a [Side<i32>],
    pub non_hostile: &'a [bool],
    pub alive: &'a [bool],
}

impl Field<'_> {
    fn place(&self, r: usize) -> [f32; 3] {
        self.pos[r].map(|v| v as f32)
    }

    fn foe(&self, me: Side<i32>, r: usize) -> bool {
        let whom = Whom::Monster {
            side: self.side[r],
            non_hostile: self.non_hostile[r],
        };
        self.alive[r] && hostile(me, whom)
    }
}

/// The least distance found, and the first row at it.
#[derive(Clone, Copy)]
struct Best {
    d: f32,
    row: u32,
}

impl Best {
    fn within(max_range: f64) -> Best {
        Best {
            d: max_range as f32 * max_range as f32,
            row: u32::MAX,
        }
    }

    /// (NaN and infinity are never taken.)
    #[inline]
    fn offer(&mut self, d: f32, row: u32) {
        if d < f32::INFINITY && (d < self.d || (d == self.d && row < self.row)) {
            *self = Best { d, row };
        }
    }

    /// The row, or -1.
    fn answer(self) -> i32 {
        self.row as i32
    }
}

/// The candidates one search runs over (structure of arrays), sorted along
/// x, or z if `Z`; and, for a mixed list, their teams.
struct Candidates<const Z: bool> {
    /// The place on the axis they are sorted by, up, and on the third.
    along: Vec<f32>,
    up: Vec<f32>,
    across: Vec<f32>,
    team: Vec<i32>,
    row: Vec<u32>,
}

impl<const Z: bool> Candidates<Z> {
    fn of(rows: impl Iterator<Item = (u32, [f32; 3], i32)>, n: usize) -> Self {
        let mut c = Candidates {
            along: Vec::with_capacity(n),
            up: Vec::with_capacity(n),
            across: Vec::with_capacity(n),
            team: Vec::with_capacity(n),
            row: Vec::with_capacity(n),
        };
        for (row, p, team) in rows {
            let [along, up, across] = turned::<Z>(p);
            c.along.push(along);
            c.up.push(up);
            c.across.push(across);
            c.team.push(team);
            c.row.push(row);
        }
        c
    }

    /// The nearest candidate's row, none of team `skip` when that is asked
    /// (`MASK`).
    fn nearest<const MASK: bool>(&self, me: [f32; 3], skip: i32, mut best: Best) -> i32 {
        let me = turned::<Z>(me);
        let n = self.along.len();
        let from = self.along.partition_point(|&a| a < me[0]);
        // (`>`: one as far as the best is still looked at. What is no number
        // never ends a walk.)
        let past = |at: f32, best: &Best| (me[0] - at) * (me[0] - at) > best.d;
        let (mut top, mut bottom) = (from, from);
        let (mut rising, mut falling) = (top < n, bottom > 0);
        while rising || falling {
            if rising {
                let end = (top + LANES).min(n);
                self.measure::<MASK>(me, top, end, skip, &mut best);
                top = end;
                rising = top < n && !past(self.along[top], &best);
            }
            if falling {
                let end = bottom.saturating_sub(LANES);
                self.measure::<MASK>(me, end, bottom, skip, &mut best);
                bottom = end;
                falling = bottom > 0 && !past(self.along[bottom - 1], &best);
            }
        }
        best.answer()
    }

    /// Candidates `from..to`, [`LANES`] at most: a whole block compiles to
    /// vector arithmetic, and is looked through only if it holds something as
    /// near as the best.
    #[inline(always)]
    fn measure<const MASK: bool>(
        &self,
        me: [f32; 3],
        from: usize,
        to: usize,
        skip: i32,
        best: &mut Best,
    ) {
        let mut d = [f32::INFINITY; LANES];
        let (a, b, c) = (
            &self.along[from..to],
            &self.up[from..to],
            &self.across[from..to],
        );
        let whole = (
            <&[f32; LANES]>::try_from(a),
            <&[f32; LANES]>::try_from(b),
            <&[f32; LANES]>::try_from(c),
        );
        if let (Ok(a), Ok(b), Ok(c)) = whole {
            for l in 0..LANES {
                d[l] = squared::<Z>(me, [a[l], b[l], c[l]]);
            }
        } else {
            for (l, ((&a, &b), &c)) in a.iter().zip(b).zip(c).enumerate() {
                d[l] = squared::<Z>(me, [a, b, c]);
            }
        }
        if !d.iter().fold(false, |any, &d| any | (d <= best.d)) {
            return;
        }
        for l in 0..to - from {
            if !(MASK && self.team[from + l] == skip) {
                best.offer(d[l], self.row[from + l]);
            }
        }
    }
}

/// x, y, z as (along, up, across), and back: x and z change places.
#[inline(always)]
fn turned<const Z: bool>([x, y, z]: [f32; 3]) -> [f32; 3] {
    if Z {
        [z, y, x]
    } else {
        [x, y, z]
    }
}

/// `(dx * dx + dy * dy) + dz * dz`, of two turned places.
#[inline(always)]
fn squared<const Z: bool>(me: [f32; 3], at: [f32; 3]) -> f32 {
    let [dx, dy, dz] = turned::<Z>([me[0] - at[0], me[1] - at[1], me[2] - at[2]]);
    (dx * dx + dy * dy) + dz * dz
}

/// Each living row's nearest enemy row, or -1. Every row's answer is worked
/// out alone, so it is the same on any number of threads.
pub fn nearest_enemy_rows(f: Field<'_>, max_range: f64) -> Vec<i32> {
    let count = f.pos.len();
    let active: Vec<usize> = (0..count)
        .filter(|&r| f.alive[r] && f.side[r] != Side::None)
        .collect();
    let mut sides: Vec<Side<i32>> = active.iter().map(|&r| f.side[r]).collect();
    sides.sort_unstable();
    sides.dedup();
    if sides.is_empty() || (sides.len() < 2 && !sides.contains(&Side::Player)) {
        return vec![-1; count]; // nobody has an enemy
    }
    let spread = |axis: usize| {
        let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
        for r in (0..count).filter(|&r| f.alive[r]) {
            least = least.min(f.pos[r][axis]);
            most = most.max(f.pos[r][axis]);
        }
        most - least
    };
    if spread(2) > spread(0) {
        search::<true>(f, max_range, &active, sides)
    } else {
        search::<false>(f, max_range, &active, sides)
    }
}

fn search<const Z: bool>(
    f: Field<'_>,
    max_range: f64,
    active: &[usize],
    mut sides: Vec<Side<i32>>,
) -> Vec<i32> {
    let count = f.pos.len();
    let mut order: Vec<(u32, [f32; 3])> = (0..count)
        .filter(|&r| f.alive[r])
        .map(|r| (r as u32, f.place(r)))
        .collect();
    let key = |p: [f32; 3]| turned::<Z>(p)[0];
    order.sort_unstable_by(|a, b| key(a.1).total_cmp(&key(b.1)).then(a.0.cmp(&b.0)));
    let team = |r: usize| match f.side[r] {
        Side::Team(t) => t,
        _ => -1,
    };
    let enemies_of = |me: Side<i32>| {
        let foes = order.iter().filter(|(r, _)| f.foe(me, *r as usize));
        Candidates::<Z>::of(foes.map(|&(r, p)| (r, p, team(r as usize))), order.len())
    };
    // Few sides: a list each, of its enemies only. Many: one of what any team
    // fights (code -1 is no team's), and the player's allies, who fight the
    // teamless too, their own.
    let shared = (sides.len() > LISTS).then(|| enemies_of(Side::Team(-1)));
    if shared.is_some() {
        sides.retain(|&s| s == Side::Player);
    }
    let lists: Vec<Candidates<Z>> = sides.iter().map(|&s| enemies_of(s)).collect();
    let best = Best::within(max_range);
    let answer: Vec<i32> = fio_par::map(active, NEAREST_PARALLEL_MIN_ROWS, |&r| {
        let me = f.place(r);
        match (sides.iter().position(|&s| s == f.side[r]), &shared) {
            (Some(k), _) => lists[k].nearest::<false>(me, 0, best),
            (None, Some(list)) => list.nearest::<true>(me, team(r), best),
            (None, None) => unreachable!("every side has a list"),
        }
    });
    let mut nearest = vec![-1; count];
    for (&r, &a) in active.iter().zip(&answer) {
        nearest[r] = a;
    }
    nearest
}

/// [`nearest_enemy_rows`] for one living row.
pub fn nearest_enemy_of(f: Field<'_>, row: usize, max_range: f64) -> i32 {
    let (me, mine) = (f.place(row), f.side[row]);
    let mut best = Best::within(max_range);
    for r in 0..f.pos.len() {
        if f.foe(mine, r) {
            best.offer(squared::<false>(me, f.place(r)), r as u32);
        }
    }
    best.answer()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The original loop: every active row against every active row in row
    /// order, `d < best`.
    fn reference(
        pos: &[[f64; 3]],
        side: &[Side<i32>],
        non_hostile: &[bool],
        alive: &[bool],
        max_range: f64,
    ) -> Vec<i32> {
        let count = pos.len();
        let mut nearest = vec![-1i32; count];
        let active: Vec<usize> = (0..count)
            .filter(|&r| alive[r] && side[r] != Side::None)
            .collect();
        let limit = max_range as f32 * max_range as f32;
        let p: Vec<[f32; 3]> = pos
            .iter()
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
            .collect();
        for &r in &active {
            let (mut best, mut best_row, mut first) = (f32::INFINITY, -1i32, false);
            for c in (0..count).filter(|&c| alive[c]) {
                let foe = if side[r] == Side::Player {
                    side[c] != Side::Player && !non_hostile[c]
                } else {
                    side[c] != Side::None && side[c] != side[r]
                };
                if !foe {
                    continue;
                }
                first = true;
                let (dx, dy, dz) = (p[r][0] - p[c][0], p[r][1] - p[c][1], p[r][2] - p[c][2]);
                let d = (dx * dx + dy * dy) + dz * dz;
                if d < best {
                    best = d;
                    best_row = c as i32;
                }
            }
            if first && best <= limit {
                nearest[r] = best_row;
            }
        }
        nearest
    }

    #[test]
    fn nearest_enemy_matches_the_reference_on_any_layout_and_thread_count() {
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
            // Integer positions on a small grid: many exact ties.
            let pos: Vec<[f64; 3]> = (0..n)
                .map(|_| {
                    let mut v = [0.0; 3];
                    // (Longer one way or the other: sorted by x, or by z.)
                    let long = [[90, 9, 9], [9, 9, 90]][case / 7 % 2];
                    for (x, long) in v.iter_mut().zip(long) {
                        *x = (next() % long) as f64 * 16.0;
                    }
                    if next() % 97 == 0 {
                        v[(next() % 3) as usize] = f64::NAN;
                    }
                    v
                })
                .collect();
            // Every other round of the cases with the player's allies.
            let allies = case / 10 % 2 == 1;
            let side: Vec<Side<i32>> = (0..n)
                .map(|_| match (next() % (teams + 1)) as i32 - 1 {
                    -1 => Side::None,
                    0 if allies => Side::Player,
                    t => Side::Team(t),
                })
                .collect();
            let calm: Vec<bool> = (0..n).map(|_| next() % 5 == 0).collect();
            let alive: Vec<bool> = (0..n).map(|_| next() % 7 != 0).collect();
            let range = [1e9, 64.0, 0.0, f64::INFINITY][case / 3 % 4];
            let want = reference(&pos, &side, &calm, &alive, range);
            let f = Field {
                pos: &pos,
                side: &side,
                non_hostile: &calm,
                alive: &alive,
            };
            assert_eq!(nearest_enemy_rows(f, range), want, "case {case}");
            for r in (0..n).filter(|&r| alive[r]) {
                assert_eq!(nearest_enemy_of(f, r, range), want[r], "case {case}");
            }
            let four = fio_par::with_threads(4, || nearest_enemy_rows(f, range));
            assert_eq!(four, want, "case {case}, 4 threads");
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
        let f = Field {
            pos: &pos,
            side: &side,
            non_hostile: &[false; 5],
            alive: &[true; 5],
        };
        let near = nearest_enemy_rows(f, 1024.0);
        assert_eq!(near, vec![1, 3, 0, 1, -1]);
    }
}

#[cfg(test)]
mod nearest_cost {
    use super::*;

    /// `cargo test --release -p fio-ai --lib nearest_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn nearest_kernel_cost() {
        for &n in &[256usize, 512, 1024, 4096] {
            let pos: Vec<[f64; 3]> = (0..n)
                .map(|i| [(i % 37) as f64 * 40.0, 160.0, (i / 37) as f64 * 40.0])
                .collect();
            let side: Vec<Side<i32>> = (0..n).map(|i| Side::Team((i % 2) as i32)).collect();
            let calm = vec![false; n];
            let alive = vec![true; n];
            let f = Field {
                pos: &pos,
                side: &side,
                non_hostile: &calm,
                alive: &alive,
            };
            let time = |threads: usize| {
                fio_par::with_threads(threads, || {
                    let mut best = f64::INFINITY;
                    for _ in 0..30 {
                        let t = std::time::Instant::now();
                        std::hint::black_box(nearest_enemy_rows(f, 1024.0));
                        best = best.min(t.elapsed().as_secs_f64() * 1e3);
                    }
                    best
                })
            };
            let (one, four) = (time(1), time(4));
            println!(
                "{n:6} rows  1 thread {one:8.3} ms  4 threads {four:8.3} ms  {:.2}x",
                one / four
            );
        }
    }
}

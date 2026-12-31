//! The bodies by where they are: a grid of their boxes, so that what lies on
//! or against a thing that moves is found without a look at the others.
//!
//! Nothing is kept until it is first asked for. From then on a body whose
//! origin is written ([`Soma::set_origin`], its one writer), or that is moved
//! without that (each such place says so to `BodyCells::moved`), is filed again
//! at the next question, if there is one: while nothing asks, the notes stop
//! as soon as there is one a body. Rows taken out or renumbered (once a
//! batch, as every other column) have all filed again.

use fio_world::fasthash::FastMap;

use super::Soma;

/// The side of a cell, over the ground.
const CELL: f64 = 128.0;
/// A body over more cells than this is looked at each time.
const MOST_CELLS: i64 = 64;

/// The cells a box is over: from, to. None: `from` past `to`.
type Range = [i64; 4];
const NOWHERE: Range = [0, 0, -1, -1];

#[derive(Debug, Default)]
pub(crate) struct BodyCells {
    /// Asked for, and every row but `stale` filed as it is.
    kept: bool,
    cells: FastMap<(i64, i64), Vec<u32>>,
    range: Vec<Range>,
    lo: Vec<[f64; 3]>,
    hi: Vec<[f64; 3]>,
    /// Those over too many cells to file.
    wide: Vec<u32>,
    stale: Vec<u32>,
    /// Boxes looked at so far, and bodies filed, for tests and measurements.
    pub looked: u64,
    pub filed: u64,
}

fn range_of(lo: [f64; 3], hi: [f64; 3]) -> Range {
    let ends = [lo[0], lo[2], hi[0], hi[2]];
    if !ends.iter().all(|v| v.is_finite()) {
        return NOWHERE;
    }
    ends.map(|v| (v / CELL).floor() as i64)
}

fn count(r: &Range) -> i64 {
    (r[2].saturating_sub(r[0]).saturating_add(1))
        .max(0)
        .saturating_mul((r[3].saturating_sub(r[1]).saturating_add(1)).max(0))
}

fn meet(a: ([f64; 3], [f64; 3]), b: ([f64; 3], [f64; 3])) -> bool {
    (0..3).all(|k| a.0[k] <= b.1[k] && a.1[k] >= b.0[k])
}

impl BodyCells {
    /// The body in `row` is somewhere else.
    #[inline]
    pub fn moved(&mut self, row: usize) {
        if self.kept {
            self.stale.push(row as u32);
            if self.stale.len() > self.range.len() {
                self.renumbered();
            }
        }
    }

    /// The rows are others now.
    pub fn renumbered(&mut self) {
        self.kept = false;
    }

    fn take_out(&mut self, row: usize) {
        let r = std::mem::replace(&mut self.range[row], NOWHERE);
        if count(&r) > MOST_CELLS {
            self.wide.retain(|&w| w as usize != row);
            return;
        }
        for x in r[0]..=r[2] {
            for z in r[1]..=r[3] {
                if let Some(of) = self.cells.get_mut(&(x, z)) {
                    of.retain(|&w| w as usize != row);
                }
            }
        }
    }

    fn put_in(&mut self, row: usize, (lo, hi): ([f64; 3], [f64; 3])) {
        self.filed += 1;
        (self.lo[row], self.hi[row]) = (lo, hi);
        let r = range_of(lo, hi);
        if r == self.range[row] {
            return;
        }
        self.take_out(row);
        self.range[row] = r;
        if count(&r) > MOST_CELLS {
            self.wide.push(row as u32);
            return;
        }
        for x in r[0]..=r[2] {
            for z in r[1]..=r[3] {
                self.cells.entry((x, z)).or_default().push(row as u32);
            }
        }
    }
}

impl Soma {
    /// Every body filed where it is.
    fn file_bodies(&mut self) {
        let n = self.len();
        let mut c = std::mem::take(&mut self.cells);
        if !c.kept {
            c.cells.values_mut().for_each(Vec::clear);
            c.wide.clear();
            c.range.clear();
            c.stale.clear();
            c.kept = true;
        }
        let from = c.range.len();
        c.range.resize(n, NOWHERE);
        c.lo.resize(n, [0.0; 3]);
        c.hi.resize(n, [0.0; 3]);
        let mut stale = std::mem::take(&mut c.stale);
        for row in stale.drain(..).map(|r| r as usize).chain(from..n) {
            c.put_in(row, self.world_box(row));
        }
        c.stale = stale;
        self.cells = c;
    }

    /// The rows whose box meets `lo..hi`, ascending, added to `out`.
    pub(crate) fn rows_near(&mut self, lo: [f64; 3], hi: [f64; 3], out: &mut Vec<usize>) {
        self.file_bodies();
        let c = &mut self.cells;
        let from = out.len();
        let want = range_of(lo, hi);
        let mut looked = 0;
        let mut look = |rows: &[u32]| {
            looked += rows.len() as u64;
            let near = |r: &usize| meet((c.lo[*r], c.hi[*r]), (lo, hi));
            out.extend(rows.iter().map(|&r| r as usize).filter(near));
        };
        look(&c.wide);
        if count(&want) > c.cells.len() as i64 {
            let within = |(x, z): (i64, i64)| {
                (want[0]..=want[2]).contains(&x) && (want[1]..=want[3]).contains(&z)
            };
            // (In whatever order: they are sorted below.)
            for (_, rows) in c.cells.iter().filter(|(&at, _)| within(at)) {
                look(rows);
            }
        } else {
            for x in want[0]..=want[2] {
                for z in want[1]..=want[3] {
                    if let Some(rows) = c.cells.get(&(x, z)) {
                        look(rows);
                    }
                }
            }
        }
        c.looked += looked;
        let found = &mut out[from..];
        found.sort_unstable();
        let mut last = usize::MAX;
        let mut at = 0;
        out.retain(|&r| {
            at += 1;
            at <= from || std::mem::replace(&mut last, r) != r
        });
        debug_assert!(
            range_of(lo, hi) == NOWHERE
                || (0..self.len())
                    .filter(|&r| meet(self.world_box(r), (lo, hi)))
                    .eq(out[from..].iter().copied()),
            "a body moved and was not filed again"
        );
    }

    /// The box a row was last filed with ([`rows_near`](Self::rows_near) has
    /// just found it).
    pub(crate) fn filed_box(&self, row: usize) -> ([f64; 3], [f64; 3]) {
        (self.cells.lo[row], self.cells.hi[row])
    }

    /// Boxes looked at and bodies filed so far, of the live and the parked
    /// ones: what finding those near a mover has cost.
    pub fn cells_cost(&self) -> [u64; 2] {
        let of = |c: &BodyCells| [c.looked, c.filed];
        let [a, b] = of(&self.cells);
        let [c, d] = self.stash.as_ref().map_or([0; 2], |s| of(&s.cells));
        [a + c, b + d]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soma::tests::desc;

    /// What is found is what looking at every body finds, however they came,
    /// moved and went (a debug build compares each answer too).
    #[test]
    fn the_same_bodies_as_by_looking_at_every_one() {
        let mut seed = 0x1234_5678_9ABC_DEF1u64;
        let mut roll = move |lo: f64, hi: f64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            lo + (hi - lo) * ((seed >> 11) as f64 / (1u64 << 53) as f64)
        };
        let mut s = Soma::new();
        let mut found = 0;
        for round in 0..400 {
            for _ in 0..(roll(0.0, 4.0) as usize) {
                let size = if roll(0.0, 1.0) < 0.05 { 900.0 } else { 20.0 };
                let at = std::array::from_fn(|_| roll(-900.0, 900.0));
                s.register(&desc(at, std::array::from_fn(|_| roll(2.0, size))));
            }
            for _ in 0..(roll(0.0, 6.0) as usize) {
                let r = roll(0.0, s.len() as f64) as usize;
                if r < s.len() {
                    let at = std::array::from_fn(|_| roll(-900.0, 900.0));
                    s.take_placement(r, Some(at), Some([0.0, roll(0.0, 90.0), 0.0]));
                }
            }
            if round % 9 == 8 && !s.is_empty() {
                s.stow(&[roll(0.0, s.len() as f64) as usize]);
            }
            let at: [f64; 3] = std::array::from_fn(|_| roll(-900.0, 900.0));
            let r = if round % 20 == 0 {
                1e9
            } else {
                roll(1.0, 300.0)
            };
            let (lo, hi) = (at.map(|v| v - r), at.map(|v| v + r));
            let mut out = vec![7];
            s.rows_near(lo, hi, &mut out);
            let all = (0..s.len()).filter(|&i| meet(s.world_box(i), (lo, hi)));
            assert_eq!(out[1..], all.collect::<Vec<_>>());
            found += out.len() - 1;
        }
        assert!(found > 1000, "{found}");
    }

    /// One that lay still, was knocked awake in a step and put out of what
    /// struck it is found where it is, before the next step too.
    #[test]
    fn one_knocked_awake_is_filed_where_it_went() {
        let mut s = Soma::new();
        s.gravity = 0.0;
        for x in [0.0, 40.0] {
            s.register(&desc([x, 8.0, 0.0], [8.0; 3]));
        }
        let grid = crate::grid::SpatialGrid::new();
        let step = |s: &mut Soma| {
            let (mut writes, mut audit) = (Vec::new(), Vec::new());
            let at = |_| (None, None);
            let intact = |_| (true, true);
            s.fixed_step(&grid, None, &mut [], at, intact, &mut writes, &mut audit);
        };
        // (What the first step has to do with new bodies is done.)
        step(&mut s);
        s.rows.awake.copy_from_slice(&[true, false]);
        s.rows.velocity[0] = [900.0, 0.0, 0.0];
        // From now on they are kept filed.
        s.rows_near([-99.0; 3], [99.0; 3], &mut Vec::new());
        let was = s.rows.position[1];
        for _ in 0..9 {
            if !s.rows.awake[1] {
                step(&mut s);
            }
        }
        assert!(s.rows.awake[1], "it is struck");
        assert_ne!(s.rows.position[1], was, "and pushed in that very step");
        s.file_bodies();
        for r in 0..2 {
            assert_eq!(s.filed_box(r), s.world_box(r), "row {r}");
        }
    }

    /// A turn that is no number is made none, and the body found again; one
    /// put at no place is found nowhere.
    #[test]
    fn one_whose_turn_was_lost_is_filed_again() {
        let mut s = Soma::new();
        s.register(&desc([0.0, 8.0, 0.0], [8.0; 3]));
        s.rows.orientation[0] = [f64::NAN; 4];
        s.rows_near([-99.0; 3], [99.0; 3], &mut Vec::new());
        s.stop_lost(&mut vec![0]);
        let mut out = Vec::new();
        s.rows_near([-99.0; 3], [99.0; 3], &mut out);
        assert_eq!(out, [0]);
        s.take_placement(0, Some([f64::NAN; 3]), None);
        out.clear();
        s.rows_near([-99.0; 3], [99.0; 3], &mut out);
        assert!(out.is_empty());
    }

    /// Among many far away, a few are looked at.
    #[test]
    fn those_elsewhere_are_not_looked_at() {
        let mut s = Soma::new();
        for k in 0..5000 {
            let at = [(k % 70) as f64 * 32.0, 8.0, (k / 70) as f64 * 32.0];
            s.register(&desc(at, [8.0; 3]));
        }
        let mut out = Vec::new();
        s.rows_near([-300.0, 0.0, -300.0], [-200.0, 9.0, -200.0], &mut out);
        assert_eq!((out.len(), s.cells_cost()), (0, [0, 5000]));
        s.rows_near([0.0; 3], [100.0, 9.0, 100.0], &mut out);
        let [looked, filed] = s.cells_cost();
        assert!(out.len() == 16 && looked <= 40 && filed == 5000, "{looked}");
    }
}

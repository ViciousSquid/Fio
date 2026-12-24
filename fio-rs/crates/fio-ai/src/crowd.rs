//! Where the monsters are, by the cell they stand in: what "who is near
//! this?" is asked of, so that nobody goes over all of them to find out.
//!
//! A row is filed again when it moved or what is noted of it changed, and only
//! then ([`Crowd::put`]). The cells hold what a search looks at first, side
//! and place, so it opens nothing else for those it passes over.

use fio_world::fasthash::FastMap;

type At = (i64, i64);

/// One monster, as it is filed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Here {
    pub pos: [f64; 3],
    pub row: u32,
    /// Its side, by the roll's numbering ([`crate::roll`]).
    pub side: u32,
    pub non_hostile: bool,
    /// By its record (one the streaming has parked is not filed).
    pub hidden: bool,
}

/// Those in one cell.
#[derive(Debug, Default)]
struct Cell {
    list: Vec<Here>,
    /// Whether they are all of the first one's side.
    one_side: bool,
}

impl Cell {
    fn look(&mut self) {
        let first = self.list.first().map(|h| h.side);
        self.one_side = self.list.iter().all(|h| Some(h.side) == first);
    }
}

/// Where a row is filed: its cell, and its place there.
type Filed = Option<(At, u32)>;

#[derive(Debug, Default)]
pub struct Crowd {
    size: f64,
    cells: FastMap<At, Cell>,
    filed: Vec<Filed>,
    /// By side, how many are filed.
    sides: Vec<u32>,
    len: usize,
}

impl Crowd {
    /// Cells `size` units a side.
    pub fn new(size: f64) -> Self {
        Crowd {
            size,
            ..Default::default()
        }
    }

    /// Nobody, and room for `rows`.
    pub fn clear(&mut self, rows: usize) {
        self.cells.clear();
        self.filed.clear();
        self.filed.resize(rows, None);
        self.sides.clear();
        self.len = 0;
    }

    /// The sides of which somebody is filed.
    pub fn sides(&self) -> impl Iterator<Item = u32> + '_ {
        let some = self.sides.iter().enumerate().filter(|(_, &n)| n != 0);
        some.map(|(side, _)| side as u32)
    }

    fn count(&mut self, side: u32) -> &mut u32 {
        let side = side as usize;
        if self.sides.len() <= side {
            self.sides.resize(side + 1, 0);
        }
        &mut self.sides[side]
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn holds(&self, row: usize) -> bool {
        self.filed[row].is_some()
    }

    /// As the row is filed.
    pub fn get(&self, row: usize) -> Option<&Here> {
        let (cell, at) = self.filed[row]?;
        Some(&self.cells[&cell].list[at as usize])
    }

    fn cell(&self, x: f64, z: f64) -> At {
        (
            (x / self.size).floor() as i64,
            (z / self.size).floor() as i64,
        )
    }

    /// File the row, or file it again.
    pub fn put(&mut self, here: Here) {
        let row = here.row as usize;
        let to = self.cell(here.pos[0], here.pos[2]);
        if let Some((cell, at)) = self.filed[row] {
            if cell == to {
                let cell = self.cells.get_mut(&cell).expect("filed");
                let was = std::mem::replace(&mut cell.list[at as usize], here);
                if was.side != here.side {
                    cell.look();
                    *self.count(was.side) -= 1;
                    *self.count(here.side) += 1;
                }
                return;
            }
            self.take(row);
        }
        let cell = self.cells.entry(to).or_default();
        let first = cell.list.first().map_or(here.side, |h| h.side);
        cell.one_side = (cell.one_side || cell.list.is_empty()) && here.side == first;
        cell.list.push(here);
        self.filed[row] = Some((to, cell.list.len() as u32 - 1));
        *self.count(here.side) += 1;
        self.len += 1;
    }

    /// Take the row out; false if it was not in.
    pub fn take(&mut self, row: usize) -> bool {
        let Some((cell, at)) = self.filed[row].take() else {
            return false;
        };
        let from = self.cells.get_mut(&cell).expect("filed");
        let gone = from.list.swap_remove(at as usize);
        if let Some(moved) = from.list.get(at as usize) {
            self.filed[moved.row as usize] = Some((cell, at));
        }
        if from.list.is_empty() {
            self.cells.remove(&cell);
        } else if !from.one_side {
            from.look();
        }
        *self.count(gone.side) -= 1;
        self.len -= 1;
        true
    }

    /// Everybody in the cells that `lo..=hi` (x and z) touches, in no order
    /// that means anything.
    pub fn each(&self, lo: [f64; 2], hi: [f64; 2], mut f: impl FnMut(&Here)) {
        if self.len == 0 {
            return;
        }
        let (a, b) = (self.cell(lo[0], lo[1]), self.cell(hi[0], hi[1]));
        // (More cells than there are filled ones: those, then.)
        let across = |a: i64, b: i64| b.saturating_sub(a).saturating_add(1).max(0) as u64;
        if across(a.0, b.0).saturating_mul(across(a.1, b.1)) > self.cells.len() as u64 {
            for (&(x, z), cell) in &self.cells {
                if a.0 <= x && x <= b.0 && a.1 <= z && z <= b.1 {
                    fio_prof::tally::rows(cell.list.len());
                    cell.list.iter().for_each(&mut f);
                }
            }
            return;
        }
        for x in a.0..=b.0 {
            for z in a.1..=b.1 {
                if let Some(cell) = self.cells.get(&(x, z)) {
                    fio_prof::tally::rows(cell.list.len());
                    cell.list.iter().for_each(&mut f);
                }
            }
        }
    }

    /// Everybody in the cells within `reach` of `at`, along x and z, and a
    /// little further: whoever asks measures for itself.
    pub fn near(&self, at: [f64; 3], reach: f64, f: impl FnMut(&Here)) {
        // (Past what rounding to `f32` can make of a place.)
        let reach = reach + 1.0 + (at[0].abs() + at[2].abs()) * 1e-6;
        self.each(
            [at[0] - reach, at[2] - reach],
            [at[0] + reach, at[2] + reach],
            f,
        );
    }

    /// Outward from `at`, ring by ring of cells, `to` finding what it is after
    /// as it goes, while `more` says so: it is given how far away, at least,
    /// whoever is in the next ring is. A cell all of a side that `skips` says
    /// is passed over whole.
    pub fn outward<T>(
        &self,
        at: [f64; 3],
        to: &mut T,
        skips: impl Fn(u32) -> bool,
        f: impl Fn(&mut T, &Here),
        more: impl Fn(&T, f64) -> bool,
    ) {
        if self.len == 0 {
            return;
        }
        let (cx, cz) = self.cell(at[0], at[2]);
        let (x, z) = (at[0] - cx as f64 * self.size, at[2] - cz as f64 * self.size);
        let edge = x.min(z).min(self.size - x).min(self.size - z);
        let mut left = self.len;
        let mut visit = |cell: At, to: &mut T| {
            if let Some(cell) = self.cells.get(&cell) {
                left -= cell.list.len();
                if !(cell.one_side && skips(cell.list[0].side)) {
                    fio_prof::tally::rows(cell.list.len());
                    cell.list.iter().for_each(|h| f(to, h));
                }
            }
            left > 0
        };
        if !visit((cx, cz), to) {
            return;
        }
        let mut k = 1i64;
        while more(to, edge + (k - 1) as f64 * self.size) {
            // (All met: nobody is further out.)
            for d in -k..=k {
                if !(visit((cx + d, cz - k), to) && visit((cx + d, cz + k), to)) {
                    return;
                }
            }
            for d in 1 - k..k {
                if !(visit((cx - k, cz + d), to) && visit((cx + k, cz + d), to)) {
                    return;
                }
            }
            k += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::PyRandom;

    fn here(row: u32, x: f64, z: f64) -> Here {
        Here {
            pos: [x, 0.0, z],
            row,
            side: 0,
            non_hostile: false,
            hidden: false,
        }
    }

    #[test]
    fn whoever_is_near_is_found_wherever_all_went() {
        let mut rng = PyRandom::new(5);
        let mut place = || (rng.random() - 0.5) * 3000.0;
        let mut crowd = Crowd::new(256.0);
        crowd.clear(60);
        let mut at: Vec<Option<[f64; 2]>> = vec![None; 60];
        for turn in 0..2000 {
            let row = turn * 7 % 60;
            let was = at[row].is_some();
            at[row] = (turn % 5 != 0).then(|| [place(), place()]);
            match at[row] {
                Some([x, z]) => crowd.put(here(row as u32, x, z)),
                None => assert_eq!(crowd.take(row), was),
            }
            assert_eq!(crowd.len(), at.iter().flatten().count());
            let ([x, z], reach) = ([place(), place()], place().abs());
            let far = |p: &[f64; 2]| fio_math::det::hypot(p[0] - x, p[1] - z);
            let within = |row: usize| at[row].as_ref().is_some_and(|p| far(p) <= reach);
            let mut found = Vec::new();
            crowd.near([x, 0.0, z], reach, |h| {
                assert_eq!(at[h.row as usize], Some([h.pos[0], h.pos[2]]));
                found.push(h.row as usize);
            });
            found.sort_unstable();
            found.dedup();
            let want: Vec<usize> = (0..60).filter(|&r| within(r)).collect();
            found.retain(|&r| within(r));
            assert_eq!(found, want);
            // The nearest, looking no further than it has to.
            let mut best = f64::INFINITY;
            crowd.outward(
                [x, 0.0, z],
                &mut best,
                |_| false,
                |best, h| *best = best.min(far(&[h.pos[0], h.pos[2]])),
                |best, least| least <= *best,
            );
            let nearest = at.iter().flatten().map(far).fold(f64::INFINITY, f64::min);
            assert_eq!(best, nearest);
        }
    }
}

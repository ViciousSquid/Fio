//! What a player might reach, by cell: the doors a use key opens and the
//! level changers, filed once where they stand. A tick reads the one cell the
//! player is in, however many doors the map has.

use fio_world::fasthash::FastMap;
use fio_world::spatial::{cell_of_point, cell_range, Cell, Range, CELL_SIZE};

/// One that covers more cells than this is in a list of its own, read
/// wherever the player is.
const WIDE: i64 = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Filed {
    #[default]
    Nowhere,
    In(Range),
    Wide,
}

/// Rows of some table by the cells their boxes (in X and Z) cover.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reach {
    /// Each list ascending.
    cells: FastMap<Cell, Vec<u32>>,
    wide: Vec<u32>,
    filed: Vec<Filed>,
    /// What [`Reach::at`] gave last, and for which cell.
    last: Option<Cell>,
    here: Vec<u32>,
}

fn put_in(list: &mut Vec<u32>, row: u32) {
    if let Err(at) = list.binary_search(&row) {
        list.insert(at, row);
    }
}

fn take_out(list: &mut Vec<u32>, row: u32) {
    if let Ok(at) = list.binary_search(&row) {
        list.remove(at);
    }
}

impl Reach {
    /// `row` can be reached within `half` of `middle` (X, Z). Nowhere, where
    /// that is no box.
    pub fn file(&mut self, row: u32, middle: [f64; 2], half: [f64; 2]) {
        let i = row as usize;
        if self.filed.len() <= i {
            self.filed.resize(i + 1, Filed::Nowhere);
        }
        // (A unit more: the test is made in another order of sums.)
        let lo = [0, 1].map(|k| middle[k] - half[k] - 1.0);
        let hi = [0, 1].map(|k| middle[k] + half[k] + 1.0);
        let new = if !(lo[0] <= hi[0] && lo[1] <= hi[1]) {
            Filed::Nowhere
        } else {
            let r = cell_range(lo[0], lo[1], hi[0], hi[1], CELL_SIZE);
            match (r.2 - r.0 + 1).saturating_mul(r.3 - r.1 + 1) {
                n if n > WIDE => Filed::Wide,
                _ => Filed::In(r),
            }
        };
        let old = std::mem::replace(&mut self.filed[i], new);
        if old == new {
            return;
        }
        self.last = None;
        self.each(old, |list| take_out(list, row));
        self.each(new, |list| put_in(list, row));
        if let Filed::In(r) = old {
            for c in fio_world::spatial::cells_in(r) {
                if self.cells.get(&c).is_some_and(Vec::is_empty) {
                    self.cells.remove(&c);
                }
            }
        }
    }

    fn each(&mut self, at: Filed, mut f: impl FnMut(&mut Vec<u32>)) {
        match at {
            Filed::Nowhere => {}
            Filed::Wide => f(&mut self.wide),
            Filed::In(r) => {
                fio_world::spatial::cells_in(r).for_each(|c| f(self.cells.entry(c).or_default()))
            }
        }
    }

    /// The rows that may be reached from `(x, z)`, ascending: looked up when
    /// that is in another cell than the last time.
    pub fn at(&mut self, x: f64, z: f64) -> &[u32] {
        let cell = cell_of_point(x, z, CELL_SIZE);
        if self.last != Some(cell) {
            self.last = Some(cell);
            self.here.clear();
            self.here
                .extend(self.cells.get(&cell).into_iter().flatten());
            self.here.extend(&self.wide);
            self.here.sort_unstable();
        }
        &self.here
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_box_that_holds_the_point_is_found_in_order() {
        // Boxes of all sizes, moved about, against looking at every one.
        let mut n = 7u64;
        let mut draw = |to: f64| {
            n = n
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (n >> 33) as f64 / (1u64 << 31) as f64 * to
        };
        let mut reach = Reach::default();
        let mut boxes = vec![([0.0; 2], [-1.0; 2]); 200];
        for step in 0..4000 {
            let row = draw(200.0) as usize;
            let size = if step % 50 == 0 { 60000.0 } else { 700.0 };
            let half = [draw(size) - 20.0, draw(size) - 20.0];
            boxes[row] = ([draw(8000.0) - 4000.0, draw(8000.0) - 4000.0], half);
            reach.file(row as u32, boxes[row].0, half);
            let p = [draw(8000.0) - 4000.0, draw(8000.0) - 4000.0];
            let inside = |r: &u32| {
                let (c, h) = boxes[*r as usize];
                (0..2).all(|k| (c[k] - p[k]).abs() < h[k])
            };
            let want: Vec<u32> = (0..200).filter(inside).collect();
            let near: Vec<u32> = reach.at(p[0], p[1]).to_vec();
            assert!(near.windows(2).all(|w| w[0] < w[1]));
            assert_eq!(near.into_iter().filter(inside).collect::<Vec<_>>(), want);
        }
        for r in 0..200 {
            reach.file(r, [0.0; 2], [f64::NAN; 2]);
        }
        assert!(reach.cells.is_empty() && reach.wide.is_empty());
    }
}

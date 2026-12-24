//! Where on the map something can be used, filed by cell: asked at a point,
//! it names the rows whose box may hold it, and nobody goes over the rest.

use fio_world::fasthash::FastMap;

/// A cell's side.
const CELL: f64 = 256.0;
/// A box over more cells than this is looked at wherever one asks.
const MOST_CELLS: f64 = 64.0;
/// Room for the last bit of whoever tests the row itself.
const MARGIN: f64 = 1.0;

/// The rows of a table by the cells their boxes (along x and z) touch.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reach {
    cells: FastMap<(i64, i64), Vec<u32>>,
    wide: Vec<u32>,
}

fn cell(v: f64) -> f64 {
    (v / CELL).floor()
}

impl Reach {
    /// Every row's box, `(centre, half)`, in the table's order.
    pub fn file(&mut self, boxes: impl Iterator<Item = ([f64; 2], [f64; 2])>) {
        self.cells.clear();
        self.wide.clear();
        for ((centre, half), row) in boxes.zip(0..) {
            let lo = [0, 1].map(|k| cell(centre[k] - half[k] - MARGIN));
            let hi = [0, 1].map(|k| cell(centre[k] + half[k] + MARGIN));
            let n = (hi[0] - lo[0] + 1.0) * (hi[1] - lo[1] + 1.0);
            // (No number at all is wide too; one inside out is nowhere.)
            if !lo.iter().chain(&hi).all(|v| v.abs() < 1e15) || n > MOST_CELLS {
                self.wide.push(row);
                continue;
            }
            for x in lo[0] as i64..=hi[0] as i64 {
                for z in lo[1] as i64..=hi[1] as i64 {
                    self.cells.entry((x, z)).or_default().push(row);
                }
            }
        }
    }

    /// The first row, in the table's order, that may hold the point and that
    /// `is` says does.
    pub fn first(&self, [x, z]: [f64; 2], mut is: impl FnMut(usize) -> bool) -> Option<usize> {
        fio_prof::tally::lookup();
        let here = self.cells.get(&(cell(x) as i64, cell(z) as i64));
        let mut here = here.map_or(&[][..], |rows| rows);
        let mut wide = &self.wide[..];
        loop {
            let list = match (here.first(), wide.first()) {
                (Some(h), Some(w)) if h < w => &mut here,
                (Some(_), None) => &mut here,
                (_, Some(_)) => &mut wide,
                (None, None) => return None,
            };
            let row = list[0] as usize;
            *list = &list[1..];
            fio_prof::tally::rows(1);
            if is(row) {
                return Some(row);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against going over every row, at points all about.
    #[test]
    fn it_finds_what_going_over_all_of_them_finds() {
        let mut seed = 7u64;
        let mut some = |of: f64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64 * of
        };
        let mut boxes: Vec<([f64; 2], [f64; 2])> = (0..200)
            .map(|_| {
                (
                    [some(8000.0) - 4000.0, some(8000.0) - 4000.0],
                    [some(300.0), some(300.0)],
                )
            })
            .collect();
        boxes[17].1 = [f64::INFINITY, 40.0];
        boxes[40].1 = [9000.0, 9000.0];
        boxes[90].0 = [f64::NAN, 0.0];
        boxes[91].1 = [-80.0, 10.0];
        let mut reach = Reach::default();
        reach.file(boxes.iter().copied());
        for _ in 0..2000 {
            let p = [some(9000.0) - 4500.0, some(9000.0) - 4500.0];
            let is = |row: usize| {
                let (c, h) = boxes[row];
                (0..2).all(|k| (c[k] - p[k]).abs() < h[k]) && row % 3 != 0
            };
            assert_eq!(reach.first(p, is), (0..200).find(|&row| is(row)));
        }
    }
}

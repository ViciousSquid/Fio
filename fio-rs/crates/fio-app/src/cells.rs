//! Things filed by the square of the ground they stand on, for a stage that
//! wants those within some distance and is not to look at the others.

use std::collections::HashMap;

/// A square of the ground, [`SIDE`] a side.
pub type Cell = (i32, i32);
pub const SIDE: f64 = 512.0;

pub fn cell_of(x: f64, z: f64) -> Cell {
    ((x / SIDE).floor() as i32, (z / SIDE).floor() as i32)
}

#[derive(Clone, Debug)]
pub struct Cells<K> {
    cells: HashMap<Cell, Vec<K>>,
}

impl<K> Default for Cells<K> {
    fn default() -> Self {
        Cells {
            cells: HashMap::new(),
        }
    }
}

impl<K: Copy + PartialEq> Cells<K> {
    pub fn clear(&mut self) {
        self.cells.clear();
    }

    pub fn insert(&mut self, cell: Cell, key: K) {
        self.cells.entry(cell).or_default().push(key);
    }

    /// `key` out of the square it was filed in.
    pub fn remove(&mut self, cell: Cell, key: K) {
        let Some(keys) = self.cells.get_mut(&cell) else {
            return;
        };
        if let Some(at) = keys.iter().position(|k| *k == key) {
            keys.swap_remove(at);
        }
        if keys.is_empty() {
            self.cells.remove(&cell);
        }
    }

    /// Add to `out`, in no order, what is filed in the squares that `reach`
    /// about `x`, `z` touches: all that is within it, and some that is not.
    pub fn near(&self, x: f64, z: f64, reach: f64, out: &mut Vec<K>) {
        let from = out.len();
        let (lo, hi) = (cell_of(x - reach, z - reach), cell_of(x + reach, z + reach));
        let across = |lo: i32, hi: i32| hi.abs_diff(lo) as usize + 1;
        if across(lo.0, hi.0).saturating_mul(across(lo.1, hi.1)) > self.cells.len() {
            // Fewer squares hold anything than there are in reach.
            for (c, keys) in &self.cells {
                if (lo.0..=hi.0).contains(&c.0) && (lo.1..=hi.1).contains(&c.1) {
                    out.extend(keys);
                }
            }
        } else {
            for x in lo.0..=hi.0 {
                for z in lo.1..=hi.1 {
                    out.extend(self.cells.get(&(x, z)).into_iter().flatten());
                }
            }
        }
        fio_prof::count::rows(out.len() - from);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_that_is_near_is_found_and_little_else() {
        let at = |i: u32| {
            let (a, r) = (f64::from(i) * 2.399, f64::from(i) * 13.0);
            (r * a.cos(), r * a.sin())
        };
        let mut cells = Cells::default();
        for i in 0..1000u32 {
            let (x, z) = at(i);
            cells.insert(cell_of(x, z), i);
        }
        for i in (0..1000).step_by(3) {
            let (x, z) = at(i);
            cells.remove(cell_of(x, z), i);
        }
        for (x, z, reach) in [
            (0.0, 0.0, 700.0),
            (-4000.0, 3000.0, 1500.0),
            (0.0, 0.0, 1e12),
            (9e9, 0.0, 10.0),
        ] {
            let mut found = Vec::new();
            cells.near(x, z, reach, &mut found);
            found.sort_unstable();
            for i in 0..1000 {
                let (px, pz) = at(i);
                let far = (px - x).abs().max((pz - z).abs());
                let filed = i % 3 != 0;
                let got = found.binary_search(&i).is_ok();
                assert!(!(filed && far <= reach) || got, "{i} is missed");
                assert!(!got || (filed && far <= reach + SIDE * 1.01), "{i}");
            }
        }
    }
}

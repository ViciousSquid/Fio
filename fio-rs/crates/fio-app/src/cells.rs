//! Things filed by where they are, for finding those near a place without
//! going over them all: the shadow casters a light reaches, the lights that
//! reach a pick-up, the pick-ups a light reaches.
//!
//! Each is in one cell, that of its centre, of a grid whose cells are no
//! smaller than its own reach: so one that moves is filed again at no more
//! cost than two looks, and whoever asks looks one cell further than it
//! reaches itself.

use fio_world::fasthash::FastMap;

/// The side of the smallest cells.
const SIDE: f64 = 512.0;

/// A cell: how many times `SIDE` is doubled for it, and its place.
type Cell = (u8, [i32; 3]);

fn side(level: u8) -> f64 {
    SIDE * f64::from(level).exp2()
}

fn cell_of(centre: [f64; 3], half: f64) -> Cell {
    let mut level = 0;
    while side(level) < half && level < 40 {
        level += 1;
    }
    (level, centre.map(|c| (c / side(level)).floor() as i32))
}

#[derive(Clone, Debug)]
pub struct Cells<K> {
    cells: FastMap<Cell, Vec<K>>,
    /// How many are filed at each level.
    levels: Vec<usize>,
}

impl<K> Default for Cells<K> {
    fn default() -> Self {
        Cells {
            cells: FastMap::default(),
            levels: Vec::new(),
        }
    }
}

impl<K: Copy + PartialEq> Cells<K> {
    pub fn clear(&mut self) {
        self.cells.clear();
        self.levels.clear();
    }

    /// File `key`, about `centre` and reaching `half` from it.
    pub fn insert(&mut self, centre: [f64; 3], half: f64, key: K) {
        let cell = cell_of(centre, half);
        self.cells.entry(cell).or_default().push(key);
        let level = usize::from(cell.0);
        self.levels.resize(self.levels.len().max(level + 1), 0);
        self.levels[level] += 1;
    }

    /// Take out `key`, filed with this `centre` and `half`.
    pub fn remove(&mut self, centre: [f64; 3], half: f64, key: K) {
        let cell = cell_of(centre, half);
        let Some(there) = self.cells.get_mut(&cell) else {
            return;
        };
        if let Some(i) = there.iter().position(|k| *k == key) {
            there.swap_remove(i);
            self.levels[usize::from(cell.0)] -= 1;
        }
        if there.is_empty() {
            self.cells.remove(&cell);
        }
    }

    /// Hand over, cell by cell and in no order, at least those that reach to
    /// within `reach` of `at`. Returns how many cells were looked at.
    pub fn near(&self, at: [f64; 3], reach: f64, mut look: impl FnMut(&[K])) -> usize {
        let mut looked = 0;
        for (level, _) in (0..).zip(&self.levels).filter(|(_, n)| **n > 0) {
            let far = reach + side(level);
            let cell = |v: f64| (v / side(level)).floor();
            let (lo, hi) = (at.map(|v| cell(v - far)), at.map(|v| cell(v + far)));
            let cells: f64 = (0..3).map(|a| hi[a] - lo[a] + 1.0).product();
            // (One that reaches far: there are fewer cells than it spans.)
            if !(cells <= self.cells.len() as f64) {
                looked += self.cells.len();
                let here = self.cells.iter().filter(|(c, _)| c.0 == level);
                here.for_each(|(_, keys)| look(keys));
                continue;
            }
            looked += cells as usize;
            let [xs, ys, zs] = [0, 1, 2].map(|a| lo[a] as i32..=hi[a] as i32);
            for x in xs {
                for y in ys.clone() {
                    for z in zs.clone() {
                        if let Some(keys) = self.cells.get(&(level, [x, y, z])) {
                            look(keys);
                        }
                    }
                }
            }
        }
        looked
    }
}

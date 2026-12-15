//! World locality: the 512-unit XZ cell convention (`engine/spatial.py`).
//!
//! There is exactly one definition of "which cell is this in", and every
//! spatial consumer (collision grid, Big World streaming, culling) uses it.

use crate::fasthash::{FastMap as HashMap, FastSet as HashSet};

/// Cell edge length in world units.
pub const CELL_SIZE: f64 = 512.0;

/// Simulation tiers (`engine/spatial.py` TIER_*). An unstamped object is NEAR.
pub const TIER_NEAR: u8 = 0;
pub const TIER_ACTIVE: u8 = 1;
pub const TIER_DISTANT: u8 = 2;
pub const TIER_DORMANT: u8 = 3;
pub const TIER_NAMES: [&str; 4] = ["NEAR", "ACTIVE", "DISTANT", "DORMANT"];

/// Property keys the streaming layer stashes authored flags under.
pub const PARKED_HIDDEN_KEY: &str = "_bw_parked_hidden";
pub const PARKED_DISABLED_KEY: &str = "_bw_parked_disabled";
pub const SIM_TIER_KEY: &str = "_sim_tier";

pub type Cell = (i64, i64);

/// Python's `int(math.floor(v))`, saturating instead of raising on huge values
/// (validation keeps coordinates within 1e7, so saturation is never reached
/// for a valid map).
#[inline]
fn floor_i(v: f64) -> i64 {
    v.floor() as i64
}

/// The cell containing world point `(x, z)`.
#[inline]
pub fn cell_of_point(x: f64, z: f64, cell_size: f64) -> Cell {
    let inv = 1.0 / cell_size;
    (floor_i(x * inv), floor_i(z * inv))
}

/// Inclusive `(cx0, cz0, cx1, cz1)` cell range of an XZ box.
#[inline]
pub fn cell_range(min_x: f64, min_z: f64, max_x: f64, max_z: f64, cell_size: f64) -> (i64, i64, i64, i64) {
    let inv = 1.0 / cell_size;
    (floor_i(min_x * inv), floor_i(min_z * inv), floor_i(max_x * inv), floor_i(max_z * inv))
}

/// Every cell an XZ box overlaps, both edges inclusive, x-major order.
pub fn cells_for_aabb(min_x: f64, min_z: f64, max_x: f64, max_z: f64, cell_size: f64) -> Vec<Cell> {
    let (cx0, cz0, cx1, cz1) = cell_range(min_x, min_z, max_x, max_z, cell_size);
    let mut out = Vec::new();
    for cx in cx0..=cx1 {
        for cz in cz0..=cz1 {
            out.push((cx, cz));
        }
    }
    out
}

/// World-space XZ bounds of a cell.
#[inline]
pub fn cell_bounds(cx: i64, cz: i64, cell_size: f64) -> (f64, f64, f64, f64) {
    (cx as f64 * cell_size, cz as f64 * cell_size, (cx + 1) as f64 * cell_size, (cz + 1) as f64 * cell_size)
}

/// Squared distance from `(px, pz)` to the nearest edge of a cell (0 inside).
pub fn cell_distance_sq(cx: i64, cz: i64, px: f64, pz: f64, cell_size: f64) -> f64 {
    let (min_x, min_z, max_x, max_z) = cell_bounds(cx, cz, cell_size);
    let dx = if px < min_x {
        min_x - px
    } else if px > max_x {
        px - max_x
    } else {
        0.0
    };
    let dz = if pz < min_z {
        min_z - pz
    } else if pz > max_z {
        pz - max_z
    } else {
        0.0
    };
    dx * dx + dz * dz
}

/// Which occupied cells the circle `(px, pz, radius)` reaches
/// (`engine.spatial.cells_within`). Never panics: a NaN/negative radius or a
/// non-finite centre reaches nothing; an infinite radius reaches everything.
pub fn cells_within<V>(cells: &HashMap<Cell, V>, px: f64, pz: f64, radius: f64, cell_size: f64) -> HashSet<Cell> {
    let mut out = HashSet::default();
    if cells.is_empty() || radius.is_nan() || radius < 0.0 || !px.is_finite() || !pz.is_finite() {
        return out;
    }
    if radius == f64::INFINITY {
        return cells.keys().copied().collect();
    }
    let r2 = radius * radius;
    let span = radius / cell_size + 1.0;
    if 2.0 * span + 3.0 > (cells.len() as f64).sqrt() {
        for &c in cells.keys() {
            if cell_distance_sq(c.0, c.1, px, pz, cell_size) <= r2 {
                out.insert(c);
            }
        }
        return out;
    }
    let reach = (radius / cell_size).ceil() as i64 + 1;
    let (bx, bz) = cell_of_point(px, pz, cell_size);
    for dx in -reach..=reach {
        for dz in -reach..=reach {
            let c = (bx + dx, bz + dz);
            if cells.contains_key(&c) && cell_distance_sq(c.0, c.1, px, pz, cell_size) <= r2 {
                out.insert(c);
            }
        }
    }
    out
}

/// Objects (by `T`, typically a row handle) bucketed into XZ cells by footprint.
#[derive(Clone, Debug)]
pub struct CellIndex<T> {
    pub cell_size: f64,
    pub cells: HashMap<Cell, Vec<T>>,
}

impl<T: Copy + PartialEq> Default for CellIndex<T> {
    fn default() -> Self {
        Self::new(CELL_SIZE)
    }
}

impl<T: Copy + PartialEq> CellIndex<T> {
    pub fn new(cell_size: f64) -> Self {
        Self { cell_size, cells: HashMap::default() }
    }
    pub fn clear(&mut self) {
        self.cells.clear();
    }
    /// File `obj` under every cell its XZ footprint overlaps.
    pub fn insert(&mut self, obj: T, min_x: f64, min_z: f64, max_x: f64, max_z: f64) {
        let (cx0, cz0, cx1, cz1) = cell_range(min_x, min_z, max_x, max_z, self.cell_size);
        for cx in cx0..=cx1 {
            for cz in cz0..=cz1 {
                self.cells.entry((cx, cz)).or_default().push(obj);
            }
        }
    }
    pub fn insert_point(&mut self, obj: T, x: f64, z: f64) -> Cell {
        let c = cell_of_point(x, z, self.cell_size);
        self.cells.entry(c).or_default().push(obj);
        c
    }
    /// Unfile from the cell it was filed under (by identity).
    pub fn remove_point(&mut self, obj: T, coord: Cell) -> bool {
        let Some(bucket) = self.cells.get_mut(&coord) else { return false };
        let Some(i) = bucket.iter().position(|e| *e == obj) else { return false };
        bucket.remove(i);
        if bucket.is_empty() {
            self.cells.remove(&coord);
        }
        true
    }
    pub fn cell(&self, coord: Cell) -> &[T] {
        self.cells.get(&coord).map(|v| v.as_slice()).unwrap_or(&[])
    }
    pub fn cells_within(&self, px: f64, pz: f64, radius: f64) -> HashSet<Cell> {
        cells_within(&self.cells, px, pz, radius, self.cell_size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_convention() {
        assert_eq!(cell_of_point(0.0, 0.0, CELL_SIZE), (0, 0));
        assert_eq!(cell_of_point(-0.1, 511.9, CELL_SIZE), (-1, 0));
        assert_eq!(cell_of_point(512.0, -512.0, CELL_SIZE), (1, -1));
    }

    #[test]
    fn aabb_cells_inclusive_edges() {
        let c = cells_for_aabb(-1.0, 0.0, 512.0, 10.0, CELL_SIZE);
        assert_eq!(c, vec![(-1, 0), (0, 0), (1, 0)]);
    }

    #[test]
    fn distance_to_cell() {
        assert_eq!(cell_distance_sq(0, 0, 100.0, 100.0, CELL_SIZE), 0.0);
        assert_eq!(cell_distance_sq(0, 0, -3.0, 516.0, CELL_SIZE), 9.0 + 16.0);
    }

    #[test]
    fn within_radius_both_paths_agree() {
        let mut idx: CellIndex<u32> = CellIndex::default();
        for i in 0..40 {
            for j in 0..40 {
                idx.insert_point(i * 40 + j, i as f64 * 512.0 + 1.0, j as f64 * 512.0 + 1.0);
            }
        }
        // Small radius → square scan; huge radius → key scan. Both must equal brute force.
        for radius in [0.0, 300.0, 1000.0, 5000.0, 40000.0] {
            let got = idx.cells_within(5000.0, 7000.0, radius);
            let brute: HashSet<Cell> =
                idx.cells.keys().copied().filter(|c| cell_distance_sq(c.0, c.1, 5000.0, 7000.0, CELL_SIZE) <= radius * radius).collect();
            assert_eq!(got, brute, "radius {radius}");
        }
        assert!(idx.cells_within(f64::NAN, 0.0, 10.0).is_empty());
        assert!(idx.cells_within(0.0, 0.0, -1.0).is_empty());
        assert_eq!(idx.cells_within(0.0, 0.0, f64::INFINITY).len(), 1600);
    }

    #[test]
    fn remove_by_identity() {
        let mut idx: CellIndex<u32> = CellIndex::default();
        let c = idx.insert_point(7, 10.0, 10.0);
        idx.insert_point(8, 10.0, 10.0);
        assert!(idx.remove_point(7, c));
        assert!(!idx.remove_point(7, c));
        assert_eq!(idx.cell(c), &[8]);
        assert!(idx.remove_point(8, c));
        assert!(idx.cells.is_empty());
    }
}

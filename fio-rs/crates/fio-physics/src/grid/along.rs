//! The brushes a line may meet, for who asks the brushes themselves: a shot,
//! a projectile, the ray to a screen. What they ask of a brush (its box,
//! whether it stops a shot) is in the grid's columns, written when the brush
//! changes. Only the few the grid has no row of, or is behind with, are read
//! from their records.

use fio_world::journal::VISIBILITY;
use fio_world::World;

use super::{SpatialGrid, CURVE_SLOT};
use crate::num::floor_i;

/// How far beside the line a box may lie and still be named: more than any
/// rounding of a place in a world of 1e7 units.
const BESIDE: f64 = 8.0;
/// The same for each unit of the line's length: who tests a box takes a line
/// this nearly square to an axis for one that is.
const BESIDE_ALONG: f64 = 2e-6;
/// The most cells a line may go over, along and across.
const MOST_SPAN: i64 = 1024;

/// A brush a line may meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Along {
    /// Its row in the world's store.
    pub row: usize,
    /// The grid's row of it, whose columns say what its record does now.
    /// `None`: its record is to be read.
    pub filed: Option<u32>,
}

/// Whether the line comes within `beside` of the box.
fn comes_near(b: &[f64; 6], o: [f64; 3], d: [f64; 3], reach: f64, beside: f64) -> bool {
    let (mut near, mut far) = (0.0f64, reach);
    for k in 0..3 {
        let (lo, hi) = (b[k] - beside, b[k + 3] + beside);
        if d[k].abs() < 1e-9 {
            if o[k] < lo || o[k] > hi {
                return false;
            }
            continue;
        }
        let (a, c) = ((lo - o[k]) / d[k], (hi - o[k]) / d[k]);
        near = near.max(a.min(c));
        far = far.min(a.max(c));
    }
    near <= far
}

impl SpatialGrid {
    /// `world`'s brushes in order, each once: every one whose box, as it is
    /// now, the line from `o` along `d` meets within `reach` is among them
    /// (`reach` 0: the point), with some that it does not. Hidden ones, fog,
    /// water, triggers, gravity volumes and curves need not be. `movers`:
    /// the generation of the table of where the movers are.
    ///
    /// `None`: the grid cannot say, and every brush is to be looked at. (A
    /// brush came or went since it was last brought up to date, or the line
    /// is very long.)
    pub fn brushes_along(
        &self,
        world: &World,
        movers: u64,
        o: [f64; 3],
        d: [f64; 3],
        reach: f64,
    ) -> Option<Vec<Along>> {
        let numbers = o.iter().chain(&d).all(|v| v.is_finite()) && reach.is_finite();
        if !numbers || reach < 0.0 || world.brush_epoch() != self.world_epoch {
            return None;
        }
        // What the grid is behind with is looked at whatever its box here.
        let behind = world.pending_brushes(self.cursor?)?;
        let store = &world.brushes;
        let beside = BESIDE + BESIDE_ALONG * reach;
        let mut out: Vec<Along> = Vec::new();
        // (Read, where it is both.)
        let read = |row: usize| Along { row, filed: None };
        let mut take = |row: u32| {
            let r = row as usize;
            let h = self.handles[r];
            if h.slot < CURVE_SLOT && comes_near(&self.aabb[r], o, d, reach, beside) {
                let filed = Some(row);
                out.extend(store.row(h).map(|row| Along { row, filed }));
            }
        };
        self.cells_beside(o, d, reach, beside, |rows| {
            rows.iter().for_each(|&row| take(row))
        })?;
        if self.mover_generation == Some(movers) {
            self.off_range.iter().for_each(|&row| take(row));
        } else {
            let all = self.movers.iter().map(|m| self.handles[m.row as usize]);
            out.extend(all.filter_map(|h| store.row(h)).map(read));
        }
        out.extend(self.apart.iter().filter_map(|&h| store.row(h)).map(read));
        let slots = self.awaited.iter().copied();
        // (One the streaming has switched is where it was.)
        let behind = behind.iter().filter(|c| c.1 != VISIBILITY).map(|c| c.0);
        let slots = slots.chain(behind);
        out.extend(slots.filter_map(|slot| store.slot_row(slot)).map(read));
        out.sort_unstable();
        out.dedup_by_key(|a| a.row);
        Some(out)
    }

    /// `f` of the rows of each cell the line comes within `beside` of.
    fn cells_beside(
        &self,
        o: [f64; 3],
        d: [f64; 3],
        reach: f64,
        beside: f64,
        mut f: impl FnMut(&[u32]),
    ) -> Option<()> {
        let cs = self.cell_size;
        let (dx, dz) = (d[0] * reach, d[2] * reach);
        let cell = |v: f64| floor_i(v / cs);
        let span = |from: f64, by: f64| {
            let (a, b) = (from.min(from + by), from.max(from + by));
            (cell(a - beside), cell(b + beside))
        };
        let ((x0, x1), (z0, z1)) = (span(o[0], dx), span(o[2], dz));
        if (x1 - x0) + (z1 - z0) > MOST_SPAN {
            return None;
        }
        for cx in x0..=x1 {
            // The part of the line over this column of cells.
            let part = if dx.abs() < 1.0 {
                (0.0, 1.0)
            } else {
                let at = |x: f64| ((x - o[0]) / dx).clamp(0.0, 1.0);
                let (a, b) = (
                    at(cx as f64 * cs - beside),
                    at((cx + 1) as f64 * cs + beside),
                );
                (a.min(b), a.max(b))
            };
            let (a, b) = (o[2] + dz * part.0, o[2] + dz * part.1);
            for cz in cell(a.min(b) - beside)..=cell(a.max(b) + beside) {
                f(self.index.cell((cx, cz)));
            }
        }
        Some(())
    }
}

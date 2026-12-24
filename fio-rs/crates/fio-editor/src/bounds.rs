//! Brush bounds, cached and indexed for the 2D views and picking.
//!
//! `pick::brush_bounds` solves a brush's shape; doing that for every brush
//! on every click (or every frame of a 2D view) is O(N) shape solves. This
//! index keeps each brush's derived world bounds keyed by its handle slot
//! and refreshes only the slots the World's brush journal reports changed
//! (edits, undo/redo, Play's runtime writes alike). Each view plane also has
//! a coarse cell grid, so a view or a click visits the brushes near it.
//!
//! Exactness: a cached entry is the same `brush_bounds` value, recomputed
//! whenever the journal names its slot; queries return candidates only, and
//! callers apply the same exact tests (and row order) as the brute-force
//! functions, which the tests compare against.

use crate::grid::ViewKind;
use crate::pick::brush_bounds;
use fio_world::journal::{Cursor, Drained, ALL, VISIBILITY};
use fio_world::{Handle, World};
use std::collections::HashMap;

/// Grid cell edge in world units (the World's streaming cell size).
pub const CELL: f64 = 512.0;
/// A brush covering more cells than this in a plane is kept in that plane's
/// "big" list instead (returned by every query).
const BIG_CELLS: i64 = 1024;

type CellKey = (i64, i64);

#[derive(Clone, Debug)]
struct Entry {
    gen: u32,
    lo: [f64; 3],
    hi: [f64; 3],
    /// Per plane: inclusive cell range, or `None` when in the big list.
    cells: [Option<(i64, i64, i64, i64)>; 3],
}

#[derive(Default)]
pub struct BoundsIndex {
    cursor: Option<Cursor>,
    entries: Vec<Option<Entry>>,
    grids: [HashMap<CellKey, Vec<u32>>; 3],
    big: [Vec<u32>; 3],
    /// Dedupe stamps per slot for queries.
    stamp: Vec<u32>,
    stamp_now: u32,
    /// Slots recomputed by the last refresh (and in total).
    pub refreshed_last: usize,
    pub refreshed_total: usize,
}

fn plane(view: ViewKind) -> usize {
    match view {
        ViewKind::Top => 0,
        ViewKind::Front => 1,
        ViewKind::Side => 2,
    }
}

fn cell_range(a0: f64, b0: f64, a1: f64, b1: f64) -> (i64, i64, i64, i64) {
    let f = |v: f64| {
        let c = (v / CELL).floor();
        if c.is_finite() {
            c.clamp(-1e15, 1e15) as i64
        } else if c > 0.0 {
            i64::MAX / 4
        } else {
            i64::MIN / 4
        }
    };
    (f(a0), f(b0), f(a1), f(b1))
}

impl BoundsIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bring the index up to date with `world` (subscribing to its brush
    /// journal on first use; a journal overflow rebuilds everything).
    pub fn refresh(&mut self, world: &mut World) {
        self.refreshed_last = 0;
        match self.cursor {
            None => {
                self.cursor = Some(world.subscribe_brushes(ALL & !VISIBILITY));
                self.rebuild(world);
            }
            Some(c) => match world.drain_brushes(c) {
                Drained::Overflow => self.rebuild(world),
                Drained::Rows(rows) => {
                    for (slot, _) in rows {
                        self.update_slot(world, slot);
                    }
                }
            },
        }
        self.refreshed_total += self.refreshed_last;
    }

    fn rebuild(&mut self, world: &World) {
        for i in 0..self.entries.len() {
            self.unfile(i as u32);
        }
        self.entries.clear();
        for g in &mut self.grids {
            g.clear();
        }
        for b in &mut self.big {
            b.clear();
        }
        for row in 0..world.brushes.len() {
            self.update_slot(world, world.brushes.handle(row).slot);
        }
    }

    fn unfile(&mut self, slot: u32) {
        let Some(Some(e)) = self.entries.get(slot as usize) else {
            return;
        };
        let cells = e.cells;
        for (p, c) in cells.iter().enumerate() {
            match c {
                Some((x0, y0, x1, y1)) => {
                    for x in *x0..=*x1 {
                        for y in *y0..=*y1 {
                            if let Some(v) = self.grids[p].get_mut(&(x, y)) {
                                if let Some(i) = v.iter().position(|s| *s == slot) {
                                    v.swap_remove(i);
                                }
                                if v.is_empty() {
                                    self.grids[p].remove(&(x, y));
                                }
                            }
                        }
                    }
                }
                None => {
                    if let Some(i) = self.big[p].iter().position(|s| *s == slot) {
                        self.big[p].swap_remove(i);
                    }
                }
            }
        }
        self.entries[slot as usize] = None;
    }

    fn update_slot(&mut self, world: &World, slot: u32) {
        self.unfile(slot);
        let Some(row) = world.brushes.slot_row(slot) else {
            return;
        };
        let h = world.brushes.handle(row);
        let (lo, hi) = brush_bounds(&world.brushes.records[row]);
        let mut cells = [None; 3];
        for view in ViewKind::ALL {
            let p = plane(view);
            let (i1, i2) = view.axes();
            let r = cell_range(lo[i1], lo[i2], hi[i1], hi[i2]);
            let n = (r.2 - r.0 + 1).saturating_mul(r.3 - r.1 + 1);
            if !(0..=BIG_CELLS).contains(&n) || !lo[i1].is_finite() || !hi[i1].is_finite() {
                self.big[p].push(slot);
            } else {
                for x in r.0..=r.2 {
                    for y in r.1..=r.3 {
                        self.grids[p].entry((x, y)).or_default().push(slot);
                    }
                }
                cells[p] = Some(r);
            }
        }
        let i = slot as usize;
        if self.entries.len() <= i {
            self.entries.resize(i + 1, None);
        }
        self.entries[i] = Some(Entry {
            gen: h.gen,
            lo,
            hi,
            cells,
        });
        self.refreshed_last += 1;
    }

    /// A brush's cached world bounds (current as of the last `refresh`).
    pub fn bounds(&self, h: Handle) -> Option<([f64; 3], [f64; 3])> {
        match self.entries.get(h.slot as usize)? {
            Some(e) if e.gen == h.gen => Some((e.lo, e.hi)),
            _ => None,
        }
    }

    /// Slots of the brushes whose bounds may meet the closed view-plane box
    /// `[a, b]` (any corner order), each once, in no particular order.
    pub fn query(&mut self, view: ViewKind, a: [f64; 2], b: [f64; 2], out: &mut Vec<u32>) {
        out.clear();
        let p = plane(view);
        self.stamp_now = self.stamp_now.wrapping_add(1);
        if self.stamp_now == 0 {
            self.stamp.iter_mut().for_each(|s| *s = 0);
            self.stamp_now = 1;
        }
        if self.stamp.len() < self.entries.len() {
            self.stamp.resize(self.entries.len(), 0);
        }
        let now = self.stamp_now;
        let take = |slot: u32, stamp: &mut Vec<u32>, out: &mut Vec<u32>| {
            let s = &mut stamp[slot as usize];
            if *s != now {
                *s = now;
                out.push(slot);
            }
        };
        for &slot in &self.big[p] {
            take(slot, &mut self.stamp, out);
        }
        let r = cell_range(
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[0].max(b[0]),
            a[1].max(b[1]),
        );
        let n = (r.2 - r.0 + 1).saturating_mul(r.3 - r.1 + 1);
        if n > self.grids[p].len() as i64 {
            // A huge window: walk the occupied cells instead.
            for (&(x, y), v) in &self.grids[p] {
                if x >= r.0 && x <= r.2 && y >= r.1 && y <= r.3 {
                    for &slot in v {
                        take(slot, &mut self.stamp, out);
                    }
                }
            }
        } else {
            for x in r.0..=r.2 {
                for y in r.1..=r.3 {
                    if let Some(v) = self.grids[p].get(&(x, y)) {
                        for &slot in v {
                            take(slot, &mut self.stamp, out);
                        }
                    }
                }
            }
        }
    }

    /// Rows (current World rows) of the candidates `query` returns,
    /// ascending.
    pub fn query_rows(
        &mut self,
        world: &World,
        view: ViewKind,
        a: [f64; 2],
        b: [f64; 2],
    ) -> Vec<usize> {
        let mut slots = Vec::new();
        self.query(view, a, b, &mut slots);
        let mut rows: Vec<usize> = slots
            .into_iter()
            .filter_map(|s| world.brushes.slot_row(s))
            .collect();
        rows.sort_unstable();
        rows
    }
}

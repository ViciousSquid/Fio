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
use crate::marks::Shapes;
use crate::pick::brush_bounds;
use fio_math::DVec3;
use fio_world::journal::{Cursor, Drained, ALL, STATE, VISIBILITY};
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
    /// The Top view's occupied cells lie within these (they may be fewer).
    span: Option<(i64, i64, i64, i64)>,
    /// Dedupe stamps per slot for queries.
    stamp: Vec<u32>,
    stamp_now: u32,
    /// By slot, how far from its place in the 2D views an entity can be hit
    /// for its shape ([`crate::marks::reach`]); its icon's pixels come to that.
    reach: Vec<f64>,
    things: Option<(Cursor, (u64, usize))>,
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

    /// Bring what the entities reach up to date with `world` and the models
    /// decoded.
    pub fn refresh_things(&mut self, world: &mut World, shapes: &Shapes) {
        let known = self.things.filter(|&(c, _)| world.owns_thing_cursor(c));
        let cursor = known.map_or_else(|| world.subscribe_things(STATE), |k| k.0);
        let drained = world.drain_things(cursor);
        // (A model put in by hand counts too.)
        let decoded = (shapes.version, shapes.models.len());
        self.things = Some((cursor, decoded));
        let t = &world.things;
        let mut read = |slot: u32, r: usize| {
            let s = slot as usize;
            if self.reach.len() <= s {
                self.reach.resize(s + 1, f64::INFINITY);
            }
            self.reach[s] = crate::marks::reach(&t.kind[r], &t.props[r], shapes);
        };
        match drained {
            Drained::Rows(rows) if known.is_some_and(|k| k.1 == decoded) => {
                for (slot, _) in rows {
                    if let Some(r) = t.slot_row(slot) {
                        read(slot, r);
                    }
                }
            }
            _ => (0..t.len()).for_each(|r| read(t.handle(r).slot, r)),
        }
    }

    /// Whether a click at `d` from the place of the entity in `slot` may be
    /// on it, `px` being a pixel in world units.
    pub(crate) fn may_hit(&self, slot: u32, d: [f64; 2], px: f64) -> bool {
        let reach = self.reach.get(slot as usize).copied();
        let far = reach.unwrap_or(f64::INFINITY) * (1.0 + 1e-9) + crate::marks::REACH_PX * px;
        d[0].abs() <= far && d[1].abs() <= far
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
        self.span = None;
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
                if view == ViewKind::Top {
                    let s = self.span.unwrap_or(r);
                    self.span = Some((s.0.min(r.0), s.1.min(r.1), s.2.max(r.2), s.3.max(r.3)));
                }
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
        let now = self.next_stamp();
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

    /// The brushes a world ray may meet, each once, with their bounds: the
    /// far-reaching ones, then those of the Top view's cells in the order the
    /// ray comes to them. `visit` says how far the ray has met something (in
    /// lengths of `d`): no cell beyond that is looked in.
    pub fn along(
        &mut self,
        o: DVec3,
        d: DVec3,
        mut visit: impl FnMut(u32, ([f64; 3], [f64; 3])) -> Option<f64>,
    ) {
        /// How far beside the ray a cell is still looked in, for rounding.
        const PAD: f64 = 1.0;
        let now = self.next_stamp();
        let (stamp, entries) = (&mut self.stamp, &self.entries);
        let mut met = None;
        let mut look = |slots: &[u32]| {
            for &slot in slots {
                if std::mem::replace(&mut stamp[slot as usize], now) == now {
                    continue;
                }
                if let Some(e) = &entries[slot as usize] {
                    met = visit(slot, (e.lo, e.hi));
                }
            }
            met
        };
        let p = plane(ViewKind::Top);
        let mut met = look(&self.big[p]);
        let Some(span) = self.span else { return };
        // Column by column of the axis it goes along the more.
        let (i, j) = ViewKind::Top.axes();
        let turned = d[i].abs() < d[j].abs();
        let (u, v) = if turned { (j, i) } else { (i, j) };
        let (first, last, low, high) = if turned {
            (span.1, span.3, span.0, span.2)
        } else {
            (span.0, span.2, span.1, span.3)
        };
        let cell = |x: f64| (x / CELL).floor() as i64;
        let steep = d[u].abs() <= 1e-9 * d.length();
        // From where it starts, or comes into the columns there are.
        let (mut column, end, step) = if steep {
            (cell(o[u] - PAD).max(first), cell(o[u] + PAD).min(last), 1)
        } else if d[u] < 0.0 {
            (cell(o[u] + PAD).min(last), first, -1)
        } else {
            (cell(o[u] - PAD).max(first), last, 1)
        };
        while (end - column) * step >= 0 {
            // The ray's stay in the column.
            let (from, to) = if steep {
                (0.0, f64::INFINITY)
            } else {
                let (a, b) = (column as f64 * CELL - PAD, (column + 1) as f64 * CELL + PAD);
                let (a, b) = ((a - o[u]) / d[u], (b - o[u]) / d[u]);
                (a.min(b).max(0.0), a.max(b))
            };
            if met.is_some_and(|t| t < from) {
                return;
            }
            let (a, b) = if steep {
                (o[v], o[v])
            } else {
                (o[v] + d[v] * from, o[v] + d[v] * to)
            };
            let rows = cell(a.min(b) - PAD).max(low)..=cell(a.max(b) + PAD).min(high);
            for row in rows {
                let key = if turned { (row, column) } else { (column, row) };
                if let Some(slots) = self.grids[p].get(&key) {
                    met = look(slots);
                }
            }
            column += step;
        }
    }

    /// A stamp no slot carries.
    fn next_stamp(&mut self) -> u32 {
        self.stamp_now = self.stamp_now.wrapping_add(1);
        if self.stamp_now == 0 {
            self.stamp.iter_mut().for_each(|s| *s = 0);
            self.stamp_now = 1;
        }
        if self.stamp.len() < self.entries.len() {
            self.stamp.resize(self.entries.len(), 0);
        }
        self.stamp_now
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

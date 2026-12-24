//! A few brushes hidden, shown, moved or written to in Play, movers and doors
//! among them: their rows alone are taken out and put in, and the grid is
//! then what filing every brush of the map again would make it, to the order
//! inside each cell. Debug builds file it again and compare.

use fio_world::spatial::{cell_range, cells_in};
use fio_world::World;

use super::*;
use crate::grid_prep::{BrushPrep, Prepared};

/// The most brushes put in place one by one: filing all of a map's costs
/// what some hundreds do.
const MOST: usize = 16;

impl SpatialGrid {
    /// The grid brought up to `prep`'s entries, of which those of the slots
    /// `renewed` are others than it was filed from. `false`, and nothing is
    /// done: one of them is (or was) water or a gravity volume, or they are
    /// many, or the grid holds what a filing would not give it.
    pub(super) fn refile_some(
        &mut self,
        world: &World,
        movers: &dyn MoverRuntime,
        solver: &dyn Solver,
        prep: &BrushPrep,
        renewed: &[u32],
    ) -> bool {
        if !self.filed_whole || self.world_epoch != world.brush_epoch() || renewed.len() > MOST {
            return false;
        }
        let solid = |slot: &u32| self.solid_or_none(world, prep, *slot);
        if !renewed.iter().all(solid) {
            return false;
        }
        fio_prof::scope!("grid refiled");
        if std::mem::take(&mut self.filed_still) {
            self.mover_generation = None;
        }
        if self.mover_generation != Some(movers.generation()) {
            self.refresh_movers(movers);
        }
        // A mover is filed for its travel and for where it is.
        if !self.movers.iter().all(|m| self.filed_as_now(m)) {
            return false;
        }
        for &slot in renewed {
            self.refile_one(world, movers, solver, prep, slot);
        }
        self.recompute_off_range();
        self.any_doors = self.movers.iter().any(|m| {
            let r = m.row as usize;
            self.kinds[r] & kind::DOOR != 0
                && self.passes[r] as u32 & PASS_SHOTS == 0
                && self.filed_at[r].0 != i64::MAX
        });
        // Water that moves is where its runtime has it.
        for w in &mut self.water {
            let kept = prep.get(w.handle).map(|p| &p.data);
            if let (Some(Data::Water { bounds: None, .. }), Some(rec)) =
                (kept, world.brushes.record(w.handle))
            {
                let rt = movers.runtime(w.handle);
                w.bounds = placement::world_bounds(rec, solver, rt.as_ref());
            }
        }
        self.refile_after = false;
        self.awaited.clear();
        self.gravity_epoch += 1;
        self.populations += 1;
        true
    }

    /// Whether a solid that never moves is too large to file, and is left out.
    pub(super) fn too_large(&self, b: &Bounds) -> bool {
        let too_large = travel_cells(b, self.cell_size) > MAX_STATIC_CELLS;
        if too_large {
            eprintln!(
                "[SpatialGrid] a brush covering {:.0} x {:.0} units is too large to collide with and was left out",
                b[3] - b[0],
                b[5] - b[2]
            );
        }
        too_large
    }

    /// How a brush of these kept data is filed.
    pub(super) fn filing_of(&self, h: Handle, kept: &Prepared) -> Filing {
        // `brush.get('_physics_body')`, after the hidden and fog test
        // (both skip): a body is Soma's.
        match kept.filing[self.opts.physics_bodies as usize] {
            Filing::Skip => Filing::Skip,
            _ if self.bodies.contains(&h) => Filing::Skip,
            f => f,
        }
    }

    /// Whether the brush is, and was, a solid or nothing to the grid.
    fn solid_or_none(&self, world: &World, prep: &BrushPrep, slot: u32) -> bool {
        let was = !self.water_of_slot.contains_key(&slot);
        let Some(r) = world.brushes.slot_row(slot).filter(|_| was) else {
            return false;
        };
        let h = world.brushes.handle(r);
        let is = prep.get(h).map(|kept| self.filing_of(h, kept));
        matches!(is, Some(Filing::Skip | Filing::Static | Filing::Moving))
            && !self.gravity_handles.contains(&h)
    }

    /// Whether filing `m` now would file it as it is filed.
    fn filed_as_now(&self, m: &MoverRow) -> bool {
        let now = self.bounds[m.row as usize];
        let (lo, hi, reach) = (m.travel.lo, m.travel.hi, m.travel.reach);
        let mut filed: Bounds = std::array::from_fn(|k| match k {
            0..=2 => now[k].min(lo[k] - reach[k]),
            _ => now[k].max(hi[k - 3] + reach[k - 3]),
        });
        if travel_cells(&filed, self.cell_size) > MAX_TRAVEL_CELLS {
            if !m.always_off {
                return false;
            }
            filed = now;
        }
        filed == m.filed
    }

    fn refile_one(
        &mut self,
        world: &World,
        movers: &dyn MoverRuntime,
        solver: &dyn Solver,
        prep: &BrushPrep,
        slot: u32,
    ) {
        let store = &world.brushes;
        let r = store.slot_row(slot).expect("looked at above");
        let h = store.handle(r);
        let kept = prep.get(h).expect("looked at above");
        let row = self.row_of_slot.get(&slot).copied();
        self.apart.retain(|&a| a != h);
        let filing = self.filing_of(h, kept);
        if filing == Filing::Skip && (kept.body || self.bodies.contains(&h)) {
            self.apart.push(h);
        }
        let mut now = match (&kept.data, filing) {
            (Data::Static(c), Filing::Static) => Some((c.clone(), None)),
            (_, Filing::Moving) => {
                let rt = movers.runtime(h);
                let (c, m) = self.moving(h, &store.records[r], solver, rt, kept.passes);
                Some((c, Some(m)))
            }
            _ => None,
        };
        let large =
            |(c, m): &(Collider, Option<MoverRow>)| m.is_none() && self.too_large(&c.bounds);
        if now.as_ref().is_some_and(large) {
            self.apart.push(h);
            now = None;
        }
        if let Some(row) = row {
            self.unfile(row);
            self.drop_row(row);
        }
        let Some((c, mover)) = now else {
            return;
        };
        // Among the brushes' rows, as they are in the store; the curves' and
        // the scenery's come after.
        let row = self.handles.partition_point(|&other| {
            other.slot < CURVE_SLOT && store.row(other).is_some_and(|o| o < r)
        }) as u32;
        let b = mover.as_ref().map_or(c.bounds, |m| m.filed);
        self.make_room(row);
        self.put_row(row, h, c, kept.passes, kept.shots);
        self.filed_at.insert(row as usize, (i64::MAX, i64::MAX, 0));
        self.number_unfiled();
        if store.is_parked(r) {
            let live = &mut self.live[row as usize];
            *live = live::now(*live & live::SOLID != 0, true);
        }
        if let Some(mut m) = mover {
            m.row = row;
            let at = self.movers.partition_point(|m| m.row < row);
            self.movers.insert(at, m);
            self.number_movers();
        }
        self.file_among(row, &b);
    }

    /// `row` is out of the cells it is filed in, and is nothing to sight.
    fn unfile(&mut self, row: u32) {
        let mover = self.mover_of_row.get(&row).map(|&i| &self.movers[i]);
        let b = mover.map_or(self.bounds[row as usize], |m| m.filed);
        for c in cells_in(cell_range(b[0], b[2], b[3], b[5], self.cell_size)) {
            if let Some(rows) = self.index.cells.get_mut(&c) {
                rows.retain(|&o| o != row);
                if rows.is_empty() {
                    self.index.cells.remove(&c);
                }
            }
            self.recell(c);
        }
        self.los_static_rows.retain(|&o| o != row);
    }

    /// `row` is in every cell `b` touches, among
    /// the others in order.
    fn file_among(&mut self, row: u32, b: &Bounds) {
        let range = cell_range(b[0], b[2], b[3], b[5], self.cell_size);
        let (cx0, cz0, cx1, cz1) = range;
        if cx0 > cx1 || cz0 > cz1 {
            return;
        }
        self.filed_at[row as usize] = (cx0, cz0, 0);
        for c in cells_in(range) {
            let rows = self.index.cells.entry(c).or_default();
            let at = rows.partition_point(|&o| o < row);
            rows.insert(at, row);
            self.recell(c);
        }
        let r = row as usize;
        if self.passes[r] as u32 & PASS_SHOTS == 0 && self.kinds[r] & kind::MOVING == 0 {
            // In the order of the first cell each is in, and its place there.
            let filed_at = &self.filed_at;
            let mine = filed_at[row as usize];
            let rows = &mut self.los_static_rows;
            let at = rows.partition_point(|&o| filed_at[o as usize] < mine);
            rows.insert(at, row);
        }
    }

    /// The rows of cell `c` are others: the places of those first filed
    /// there, what moves in it and what sight meets.
    fn recell(&mut self, c: Cell) {
        for (at, &row) in self.index.cell(c).iter().enumerate() {
            let filed = &mut self.filed_at[row as usize];
            if (filed.0, filed.1) == c {
                filed.2 = at;
            }
        }
        let moves = |&r: &u32| self.kinds[r as usize] & kind::MOVING != 0;
        let moving: Vec<u32> = self.index.cell(c).iter().copied().filter(moves).collect();
        if moving.is_empty() {
            self.movers_by_cell.remove(&c);
        } else {
            self.movers_by_cell.insert(c, moving);
        }
        if self.index.cell(c).is_empty() {
            self.los.remove(&c);
        } else {
            let cell = self.los_cell(c);
            self.los.insert(c, cell);
        }
    }

    /// The columns without `row`, which is in no cell any more.
    fn drop_row(&mut self, row: u32) {
        self.ground_stamp += 1;
        let r = row as usize;
        self.row_of_slot.remove(&self.handles[r].slot);
        self.handles.remove(r);
        self.bounds.remove(r);
        self.aabb.remove(r);
        self.shape.remove(r);
        self.kinds.remove(r);
        self.passes.remove(r);
        self.live.remove(r);
        self.shots.remove(r);
        self.row_mesh.remove(r);
        self.filed_at.remove(r);
        self.movers.retain(|m| m.row != row);
        self.off_range.retain(|&o| o != row);
        self.renumber(|o| if o > row { o - 1 } else { o });
        self.number_unfiled();
    }

    /// The rows from `row` on are one further.
    fn make_room(&mut self, row: u32) {
        self.renumber(|o| if o >= row { o + 1 } else { o });
    }

    fn renumber(&mut self, to: impl Fn(u32) -> u32) {
        let all = |rows: &mut Vec<u32>| rows.iter_mut().for_each(|o| *o = to(*o));
        self.row_of_slot.values_mut().for_each(|o| *o = to(*o));
        self.index.cells.values_mut().for_each(all);
        self.movers_by_cell.values_mut().for_each(all);
        for cell in self.los.values_mut() {
            all(&mut cell.statics);
            all(&mut cell.moving);
            all(&mut cell.doors);
        }
        all(&mut self.los_static_rows);
        all(&mut self.off_range);
        self.scenery_from = to(self.scenery_from);
        self.movers.iter_mut().for_each(|m| m.row = to(m.row));
        self.number_movers();
    }

    fn number_movers(&mut self) {
        self.mover_of_row.clear();
        let rows = self.movers.iter().enumerate();
        self.mover_of_row.extend(rows.map(|(i, m)| (m.row, i)));
    }

    /// A row in no cell says its own number.
    fn number_unfiled(&mut self) {
        for (r, filed) in self.filed_at.iter_mut().enumerate() {
            if filed.0 == i64::MAX {
                filed.2 = r;
            }
        }
    }
}

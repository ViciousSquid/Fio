//! Soma and the monsters: what `engine/monster_physics.py` asks of the
//! bodies, and how it moves them.
//!
//! Python reference: `engine/physics/soma.py::Soma` -- `meet_box`,
//! `box_in_world`, `heavy_in_box`, `meet_monster`, `pushed_by_monster`,
//! `_shift_rows`, `_into_world`, `blame_player`.
//!
//! Soma knows nothing of monsters: the monster side brings their boxes and
//! asks these. A body moved here hands its new pose back through
//! [`Soma::sync`] (`writes`, with the caller's `intact`). Not here:
//! `_publish` (the player's colliders of the moved bodies, and brushes
//! made `prop_physics`: the session's).

use super::query::ddot;
use super::{Soma, SyncWrite};
use crate::grid::SpatialGrid;
use crate::rigid;
use fio_geometry::kinds::PASS_MONSTERS;

/// `CONTACT_SKIN`: how far clear of the player (or a monster) a body it
/// walks into is put.
pub const CONTACT_SKIN: f64 = 0.03125;

impl Soma {
    /// `meet_box(rows, centre, extent)`: `(normal, depth)` of each row
    /// against the upright box `centre +- extent` (the normal from the body
    /// toward the box; depth zero or less is apart), into `out`.
    pub fn meet_box(
        &mut self,
        rows: &[usize],
        centre: [f64; 3],
        extent: [f64; 3],
        out: &mut Vec<([f64; 3], f64)>,
    ) {
        self.rows.rotations_of(rows.iter().copied(), &mut self.rot);
        let b = &self.rows;
        rigid::pairs::overlap_box(
            &b.kind,
            &b.half,
            &b.position,
            &self.rot,
            rows,
            centre,
            extent,
            out,
        );
    }

    /// `box_in_world(lo, hi, passes)`: whether the box is in anything solid
    /// of the world, to the actor `passes` names (`PASS_MONSTERS` by
    /// default: a clip brush may not block it).
    pub fn box_in_world(
        grid: &SpatialGrid,
        lo: [f64; 3],
        hi: [f64; 3],
        passes: Option<u32>,
    ) -> bool {
        let mut met = false;
        grid.visit_box_pairs(&[lo], &[hi], passes.unwrap_or(PASS_MONSTERS), |_, r| {
            let b = grid.row_bounds(r);
            met |= (0..3).all(|k| b[3 + k] > lo[k] && b[k] < hi[k]);
        });
        met
    }

    /// `heavy_in_box(lo, hi, exclude)`: whether a body a monster cannot
    /// move (but row `exclude`) is in the box.
    pub fn heavy_in_box(&mut self, lo: [f64; 3], hi: [f64; 3], exclude: Option<usize>) -> bool {
        let mut found = std::mem::take(&mut self.picked);
        self.rows_in_box(lo, hi, &mut found);
        let heavy = found
            .iter()
            .any(|&i| Some(i) != exclude && self.heavy_to_player(i));
        self.picked = found;
        heavy
    }

    /// `meet_monster(row, normal, keep, depth)`: the body met a monster
    /// along `normal` (from the body toward it): its speed along `normal`
    /// becomes `keep` (if it was closing faster), and it is put back out of
    /// the monster by `depth`, unless that would put it into the world.
    #[allow(clippy::too_many_arguments)]
    pub fn meet_monster(
        &mut self,
        grid: &SpatialGrid,
        row: usize,
        normal: [f64; 3],
        keep: f64,
        depth: f64,
        intact: impl FnMut(usize) -> (bool, bool),
        writes: &mut Vec<SyncWrite>,
    ) {
        let v = self.rows.velocity[row];
        let closing = ddot(&v, &normal);
        if closing > keep {
            let k = closing - keep;
            self.rows.velocity[row] = [
                v[0] - normal[0] * k,
                v[1] - normal[1] * k,
                v[2] - normal[2] * k,
            ];
        }
        self.wake(row, None);
        if depth > 0.0 {
            let s = depth + CONTACT_SKIN;
            self.shift_rows(
                grid,
                row,
                [-normal[0] * s, -normal[1] * s, -normal[2] * s],
                intact,
                writes,
            );
        }
    }

    /// `pushed_by_monster(row, direction, target, depth)`: a monster walked
    /// into the light body: pushed along `direction` (unit, from the
    /// monster) toward `target` units a second, and put out of the monster
    /// by `depth`.
    #[allow(clippy::too_many_arguments)]
    pub fn pushed_by_monster(
        &mut self,
        grid: &SpatialGrid,
        row: usize,
        direction: [f64; 3],
        target: f64,
        depth: f64,
        intact: impl FnMut(usize) -> (bool, bool),
        writes: &mut Vec<SyncWrite>,
    ) {
        let v = self.rows.velocity[row];
        let moving = ddot(&v, &direction);
        if target > moving {
            let k = target - moving;
            self.rows.velocity[row] = [
                v[0] + direction[0] * k,
                v[1] + direction[1] * k,
                v[2] + direction[2] * k,
            ];
        }
        self.wake(row, None);
        if depth > 0.0 {
            let s = depth + CONTACT_SKIN;
            self.shift_rows(grid, row, direction.map(|d| d * s), intact, writes);
        }
    }

    /// `_shift_rows([row], [shift])`: move the row by `shift` unless that
    /// puts it deeper into the world, and hand its pose back.
    pub fn shift_rows(
        &mut self,
        grid: &SpatialGrid,
        row: usize,
        shift: [f64; 3],
        intact: impl FnMut(usize) -> (bool, bool),
        writes: &mut Vec<SyncWrite>,
    ) {
        if self.into_world(grid, row, shift) {
            return;
        }
        let p = self.rows.position[row];
        self.rows.position[row] = [p[0] + shift[0], p[1] + shift[1], p[2] + shift[2]];
        self.forget_boxes();
        self.sync(&[row], intact, writes);
        self.publish(&[row]);
    }

    /// `_into_world([row], [shift])`: whether moving the row by `shift`
    /// would put any of its points deeper into the world than they are.
    pub fn into_world(&mut self, grid: &SpatialGrid, row: usize, shift: [f64; 3]) -> bool {
        let rotation = rigid::qmat(self.rows.orientation[row]);
        self.local.clear();
        rigid::world::points(
            self.rows.kind[row],
            self.rows.half[row],
            &rotation,
            [0.0, 1.0, 0.0],
            &mut self.local,
        );
        let p = self.rows.position[row];
        self.points.clear();
        for l in &self.local {
            let w = rigid::world::mat_vec_np(&rotation, *l);
            self.points.push([p[0] + w[0], p[1] + w[1], p[2] + w[2]]);
        }
        // `after`, kept in `local` (the points' own frame is done with).
        self.local.clear();
        self.local.extend(
            self.points
                .iter()
                .map(|b| [b[0] + shift[0], b[1] + shift[1], b[2] + shift[2]]),
        );
        let mut c = std::mem::take(&mut self.contacts);
        rigid::world::world_contacts(grid, &self.points, &self.points, None, &mut c);
        let mut depths = std::mem::take(&mut self.sx);
        depths.clear();
        depths.extend_from_slice(&c.depth);
        rigid::world::world_contacts(grid, &self.local, &self.points, None, &mut c);
        let walled = c
            .depth
            .iter()
            .zip(depths.iter())
            .any(|(now, before)| *now > *before + rigid::pairs::EDGE);
        self.sx = depths;
        self.contacts = c;
        walled
    }

    /// `blame_player(entity)`: the player is to blame for the body moving
    /// now (a blast the player set off threw it).
    pub fn blame_player(&mut self, row: usize) {
        if row < self.len() {
            self.blame[row] = true;
            self.blamer[row] = self.acting;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soma::tests::desc;

    /// A monster closing on a body stops it along the normal, wakes it and
    /// pushes it out by the depth and the skin.
    #[test]
    fn a_monster_meets_a_body() {
        let grid = SpatialGrid::new();
        let mut s = Soma::new();
        s.register(&desc([0.0, 100.0, 0.0], [10.0, 10.0, 10.0]));
        s.rows.velocity[0] = [50.0, 0.0, 0.0];
        let mut w = Vec::new();
        s.meet_monster(
            &grid,
            0,
            [1.0, 0.0, 0.0],
            0.0,
            2.0,
            |_| (true, true),
            &mut w,
        );
        assert_eq!(s.rows.velocity[0], [0.0, 0.0, 0.0]);
        assert!(s.rows.awake[0]);
        assert_eq!(s.rows.position[0], [-2.03125, 100.0, 0.0]);
        assert_eq!(w.len(), 1);
        s.pushed_by_monster(
            &grid,
            0,
            [0.0, 0.0, 1.0],
            30.0,
            0.0,
            |_| (true, true),
            &mut w,
        );
        assert_eq!(s.rows.velocity[0], [0.0, 0.0, 30.0]);
        assert!(!s.heavy_in_box([-50.0; 3], [50.0, 150.0, 50.0], None));
        s.mass[0] = 500.0;
        assert!(s.heavy_in_box([-50.0; 3], [50.0, 150.0, 50.0], None));
        assert!(!s.heavy_in_box([-50.0; 3], [50.0, 150.0, 50.0], Some(0)));
    }
}

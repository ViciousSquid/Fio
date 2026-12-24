//! What a line meets first in the grid, and where: line of sight's rows
//! (sight passes clip brushes), each by its shape where it has one.

use fio_world::fasthash::FastSet as HashSet;
use fio_world::Handle;

use super::{kind, world_plane, Shape, SpatialGrid};

/// Where the unit ray is inside the box: from, to.
fn through_box(b: &[f64; 6], o: [f64; 3], d: [f64; 3], reach: f64) -> Option<(f64, f64)> {
    let (mut enter, mut leave) = (0.0f64, reach);
    for k in 0..3 {
        if d[k].abs() < 1e-12 {
            if o[k] < b[k] || o[k] > b[k + 3] {
                return None;
            }
            continue;
        }
        let (a, c) = ((b[k] - o[k]) / d[k], (b[k + 3] - o[k]) / d[k]);
        enter = enter.max(a.min(c));
        leave = leave.min(a.max(c));
    }
    (enter <= leave).then_some((enter, leave))
}

/// The same with the shape's planes cut away.
fn through_shape(shape: &Shape, o: [f64; 3], d: [f64; 3], inside: (f64, f64)) -> Option<(f64, f64)> {
    let (mut enter, mut leave) = inside;
    let count = shape.planes.len();
    for p in &shape.planes {
        let [x, y, z, w] = world_plane(p, shape.frame.as_ref(), count);
        let along = x * d[0] + y * d[1] + z * d[2];
        let out = x * o[0] + y * o[1] + z * o[2] - w;
        if along.abs() < 1e-12 {
            if out > 0.0 {
                return None;
            }
        } else if along < 0.0 {
            enter = enter.max(-out / along);
        } else {
            leave = leave.min(-out / along);
        }
    }
    (enter <= leave).then_some((enter, leave))
}

impl SpatialGrid {
    /// The first row the unit ray from `o` along `d` meets within `reach`,
    /// and how far off (0: it starts inside). Rows of triangles (curves,
    /// Mesh models) are the `MeshWorld`'s to answer for, and those `skip`
    /// answers for are passed.
    pub fn raycast(
        &self,
        o: [f64; 3],
        d: [f64; 3],
        reach: f64,
        skip: impl Fn(Handle) -> bool,
    ) -> Option<(f64, Handle)> {
        let mut best: Option<(f64, Handle)> = None;
        let mut seen: HashSet<u32> = HashSet::default();
        let mut test = |row: u32| {
            let r = row as usize;
            if self.kinds[r] & kind::PROXY != 0 || !seen.insert(row) || skip(self.handles[r]) {
                return;
            }
            let far = best.map_or(reach, |b| b.0);
            let mut inside = through_box(&self.bounds[r], o, d, far);
            if let (Some(within), Some(shape)) = (inside, &self.shape[r]) {
                if !shape.planes.is_empty() {
                    inside = through_shape(shape, o, d, within);
                }
            }
            if let Some((at, _)) = inside.filter(|i| best.is_none_or(|b| i.0 < b.0)) {
                best = Some((at, self.handles[r]));
            }
        };
        for cell in self.cells_along_ray(o, d, reach) {
            if let Some(cell) = self.los.get(&cell) {
                cell.statics.iter().chain(&cell.moving).for_each(|&row| test(row));
            }
        }
        self.off_range.iter().for_each(|&row| test(row));
        best
    }
}

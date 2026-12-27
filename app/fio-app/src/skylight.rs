//! Advanced's sky light, GPU-free: the sky light volume
//! (`engine/renderer/hd_high/skylight.py`) and the view's openness
//! (`openness.py`).
//!
//! The volume: the map's standing shadow casters are voxelised into cells;
//! a cell with nothing above it has all of the sky's light, which then
//! spreads from open cell to open cell (through windows, doors, down a
//! stairwell), losing `exp(-cell / SPREAD)` a cell, never through a solid
//! one. The texture holds two numbers a cell, the light (0 where solid) and
//! whether the cell is open; the shaders divide one filtered value by the
//! other (`fioSkyVisible`), so a wall is lit by its own side.
//!
//! Python's casters are the render table's boxes and convex records; here
//! they are the shadow casters' world triangles ([`Caster`]): a caster
//! whose faces are the six axis planes is a box (`_mark_boxes`), any other
//! is its faces' planes (`_mark_shape`, grown by a third of a cell). The
//! grow is in world units where Python's is in the brush record's anchor
//! units (the same for an unscaled record).

use crate::shadow_maps::Caster;

/// `SPREAD`: world units over which spreading sky light falls to 1/e.
pub const SPREAD: f64 = 220.0;
/// `CELL_SIZES`, `MAX_CELLS`.
pub const CELL_SIZES: [f64; 3] = [16.0, 24.0, 32.0];
pub const MAX_CELLS: i64 = 1_400_000;
/// A map too large for that has them all the same as long as it can be had
/// whole with these: a window is worked out anew as the view goes, and what
/// lies outside it, through a portal, is lit as if under the open sky.
pub const LARGE_CELL_SIZES: [f64; 2] = [32.0, 48.0];
pub const LARGE_MAX_CELLS: i64 = 4_000_000;
/// `FOLLOW_CELLS`, `FOLLOW_LAYERS`, `FOLLOW_STEP`.
pub const FOLLOW_CELLS: i64 = 160;
pub const FOLLOW_LAYERS: i64 = 48;
pub const FOLLOW_STEP: i64 = 8;
/// `MARGIN`: open cells kept around the casters.
pub const MARGIN: f64 = 3.0;
/// `OPEN_LOW`, `OPEN_HIGH` (the shaders have the same).
pub const OPEN_LOW: f64 = 0.02;
pub const OPEN_HIGH: f64 = 0.2;
/// `SURFACE_OFFSET`: cells off a surface, along its normal, it is read at.
pub const SURFACE_OFFSET: f64 = 0.75;
/// `MAX_PASSES`.
pub const MAX_PASSES: usize = 6;

/// `Grid`: the volume's corner, cell size, cell counts, and whether it is a
/// window on a larger map that follows the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub origin: [f64; 3],
    pub cell: f64,
    pub shape: [usize; 3],
    pub follows: bool,
}

impl Grid {
    pub fn extent(&self) -> [f64; 3] {
        [0, 1, 2].map(|a| self.shape[a] as f64 * self.cell)
    }
    fn len(&self) -> usize {
        self.shape[0] * self.shape[1] * self.shape[2]
    }
    /// Index of cell `[x, y, z]` (x fastest: the texture's order).
    fn at(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.shape[1] + y) * self.shape[0] + x
    }
}

/// `grid_for`: the grid for casters bounded by `low` .. `high`, seen from
/// `camera` (used only when the map is too large for one grid).
pub fn grid_for(low: [f64; 3], high: [f64; 3], camera: Option<[f64; 3]>) -> Grid {
    let usual = CELL_SIZES.map(|cell| (cell, MAX_CELLS));
    let large = LARGE_CELL_SIZES.map(|cell| (cell, LARGE_MAX_CELLS));
    for (cell, most) in usual.into_iter().chain(large) {
        let first = low.map(|v| (v / cell).floor() - MARGIN);
        let last = high.map(|v| (v / cell).ceil() + MARGIN);
        let shape: [i64; 3] = [0, 1, 2].map(|a| (last[a] - first[a]) as i64);
        if shape[0] * shape[1] * shape[2] <= most {
            return Grid {
                origin: first.map(|v| v * cell),
                cell,
                shape: shape.map(|v| v as usize),
                follows: false,
            };
        }
    }
    let cell = CELL_SIZES[2];
    let mut first = low.map(|v| (v / cell).floor() - MARGIN);
    let last = high.map(|v| (v / cell).ceil() + MARGIN);
    let mut shape: [i64; 3] = [0, 1, 2].map(|a| (last[a] - first[a]) as i64);
    let centre = camera.unwrap_or([0, 1, 2].map(|a| (low[a] + high[a]) * 0.5));
    for (axis, limit) in [(0, FOLLOW_CELLS), (1, FOLLOW_LAYERS), (2, FOLLOW_CELLS)] {
        if shape[axis] <= limit {
            continue;
        }
        let step = FOLLOW_STEP as f64;
        let middle = (centre[axis] / (cell * step) + 0.5).floor() * step;
        let mut start = middle - (limit / 2) as f64;
        if axis == 1 {
            start = first[axis].max(start.min(last[axis] - limit as f64));
        }
        first[axis] = start;
        shape[axis] = limit;
    }
    Grid {
        origin: first.map(|v| v * cell),
        cell,
        shape: shape.map(|v| v as usize),
        follows: true,
    }
}

/// A caster as the voxeliser takes it: a box, or the planes of a convex
/// solid (outward normals, `n . p <= d` inside) with its bounds.
#[derive(Clone, Debug, PartialEq)]
pub enum Solid {
    Box {
        lo: [f64; 3],
        hi: [f64; 3],
    },
    Planes {
        planes: Vec<([f64; 3], f64)>,
        lo: [f64; 3],
        hi: [f64; 3],
    },
}

/// What a caster's triangles describe (see the module's doc).
pub fn solid_of(c: &Caster) -> Option<Solid> {
    let lo = c.lo.map(f64::from);
    let hi = c.hi.map(f64::from);
    if !(0..3).all(|a| lo[a].is_finite() && hi[a] >= lo[a]) {
        return None;
    }
    let n = c.tris.len() as f64;
    let centroid: [f64; 3] =
        [0, 1, 2].map(|a| c.tris.iter().map(|v| f64::from(v[a])).sum::<f64>() / n.max(1.0));
    let mut planes: Vec<([f64; 3], f64)> = Vec::new();
    for t in c.tris.chunks_exact(3) {
        let p = |i: usize| t[i].map(f64::from);
        let (a, b, cc) = (p(0), p(1), p(2));
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [cc[0] - a[0], cc[1] - a[1], cc[2] - a[2]];
        let mut nrm = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let len = (nrm[0] * nrm[0] + nrm[1] * nrm[1] + nrm[2] * nrm[2]).sqrt();
        if len < 1e-9 {
            continue;
        }
        nrm = nrm.map(|x| x / len);
        let mut d = nrm[0] * a[0] + nrm[1] * a[1] + nrm[2] * a[2];
        if nrm[0] * centroid[0] + nrm[1] * centroid[1] + nrm[2] * centroid[2] > d {
            nrm = nrm.map(|x| -x);
            d = -d;
        }
        let same = planes.iter().any(|(m, e)| {
            (m[0] * nrm[0] + m[1] * nrm[1] + m[2] * nrm[2]) > 1.0 - 1e-6 && (e - d).abs() < 1e-3
        });
        if !same {
            planes.push((nrm, d));
        }
    }
    if planes.is_empty() {
        return None;
    }
    let axis_aligned = planes.len() == 6
        && planes
            .iter()
            .all(|(m, _)| m.iter().filter(|x| x.abs() > 1.0 - 1e-6).count() == 1);
    Some(if axis_aligned {
        Solid::Box { lo, hi }
    } else {
        Solid::Planes { planes, lo, hi }
    })
}

/// `_mark_boxes` for one box.
fn mark_box<T: Copy>(solid: &mut [T], mark: T, grid: &Grid, lo: [f64; 3], hi: [f64; 3]) {
    let mut first = [0i64; 3];
    let mut last = [0i64; 3];
    let mut thin = 0;
    for a in 0..3 {
        let glo = (lo[a] - grid.origin[a]) / grid.cell;
        let ghi = (hi[a] - grid.origin[a]) / grid.cell;
        let (f, l) = ((glo - 0.5).ceil() as i64, (ghi - 0.5).floor() as i64);
        if l < f {
            // Thin: the two cells it lies between the centres of.
            let before = (glo - 0.5).floor() as i64;
            first[a] = before;
            last[a] = before + 1;
            thin += 1;
        } else {
            first[a] = f;
            last[a] = l;
        }
    }
    let shape = grid.shape.map(|v| v as i64);
    if thin > 1 || (0..3).any(|a| last[a] < 0 || first[a] >= shape[a]) {
        return;
    }
    let r = |a: usize| {
        (
            first[a].clamp(0, shape[a] - 1) as usize,
            (last[a].clamp(0, shape[a] - 1) + 1) as usize,
        )
    };
    let ((x0, x1), (y0, y1), (z0, z1)) = (r(0), r(1), r(2));
    for z in z0..z1 {
        for y in y0..y1 {
            for x in x0..x1 {
                solid[grid.at(x, y, z)] = mark;
            }
        }
    }
}

/// `_mark_shape`: the cells whose centre is inside the solid's planes,
/// grown by a third of a cell.
fn mark_planes<T: Copy>(
    solid: &mut [T],
    mark: T,
    grid: &Grid,
    planes: &[([f64; 3], f64)],
    lo: [f64; 3],
    hi: [f64; 3],
) {
    let shape = grid.shape.map(|v| v as i64);
    let first: [i64; 3] = [0, 1, 2]
        .map(|a| (((lo[a] - grid.origin[a]) / grid.cell).floor() as i64 - 1).clamp(0, shape[a]));
    let last: [i64; 3] = [0, 1, 2]
        .map(|a| (((hi[a] - grid.origin[a]) / grid.cell).ceil() as i64 + 1).clamp(0, shape[a]));
    if (0..3).any(|a| last[a] <= first[a]) {
        return;
    }
    let grow = grid.cell / 3.0;
    for z in first[2]..last[2] {
        let pz = grid.origin[2] + (z as f64 + 0.5) * grid.cell;
        for y in first[1]..last[1] {
            let py = grid.origin[1] + (y as f64 + 0.5) * grid.cell;
            for x in first[0]..last[0] {
                let px = grid.origin[0] + (x as f64 + 0.5) * grid.cell;
                if planes
                    .iter()
                    .all(|(n, d)| n[0] * px + n[1] * py + n[2] * pz - d <= grow)
                {
                    solid[grid.at(x as usize, y as usize, z as usize)] = mark;
                }
            }
        }
    }
}

/// `voxelise`: which cells the solids fill.
pub fn voxelise<'a>(solids: impl IntoIterator<Item = &'a Solid>, grid: &Grid) -> Vec<bool> {
    let mut solid = vec![false; grid.len()];
    for s in solids {
        mark(&mut solid, true, grid, s);
    }
    solid
}

/// [`voxelise`], saying which fills a cell: 0 none, else 1 + the number the
/// last of them comes with.
pub fn voxelise_by<'a>(
    solids: impl IntoIterator<Item = (u32, &'a Solid)>,
    grid: &Grid,
) -> Vec<u32> {
    let mut by = vec![0; grid.len()];
    for (row, s) in solids {
        mark(&mut by, row + 1, grid, s);
    }
    by
}

fn mark<T: Copy>(cells: &mut [T], with: T, grid: &Grid, s: &Solid) {
    match s {
        Solid::Box { lo, hi } => mark_box(cells, with, grid, *lo, *hi),
        Solid::Planes { planes, lo, hi } => mark_planes(cells, with, grid, planes, *lo, *hi),
    }
}

/// Light handed on along `axis`, both ways, `keep` of it a cell, never into
/// a solid one: along x a line at a time, else a row or a layer of lines
/// side by side, as they lie in memory.
fn hand_on(light: &mut [f32], is_open: &[f32], count: [usize; 3], axis: usize, keep: f32) {
    let step = count[..axis].iter().product::<usize>();
    let n = count[axis];
    if axis == 0 {
        for (line, open) in light.chunks_exact_mut(n).zip(is_open.chunks_exact(n)) {
            for i in 1..n {
                line[i] = line[i].max(line[i - 1] * keep) * open[i];
            }
            for i in (0..n - 1).rev() {
                line[i] = line[i].max(line[i + 1] * keep) * open[i];
            }
        }
        return;
    }
    let on = |to: &mut [f32], from: &[f32], open: &[f32]| {
        for ((t, f), o) in to.iter_mut().zip(from).zip(open) {
            *t = t.max(f * keep) * o;
        }
    };
    for (cells, open) in light
        .chunks_exact_mut(n * step)
        .zip(is_open.chunks_exact(n * step))
    {
        for i in 1..n {
            let (before, at) = cells.split_at_mut(i * step);
            on(
                &mut at[..step],
                &before[(i - 1) * step..],
                &open[i * step..],
            );
        }
        for i in (0..n - 1).rev() {
            let (at, after) = cells.split_at_mut((i + 1) * step);
            on(&mut at[i * step..], &after[..step], &open[i * step..]);
        }
    }
}

/// `spread_reference`: sky light in every cell, 0..1 (f32 as NumPy's).
pub fn spread(solid: &[bool], grid: &Grid, reach: f64) -> Vec<f32> {
    let [nx, ny, nz] = grid.shape;
    let is_open: Vec<f32> = solid.iter().map(|&s| if s { 0.0 } else { 1.0 }).collect();
    // Lit from straight above: open, and so is everything over it.
    let mut light = vec![0f32; solid.len()];
    for z in 0..nz {
        for x in 0..nx {
            let mut open = true;
            for y in (0..ny).rev() {
                let i = grid.at(x, y, z);
                open = open && !solid[i];
                light[i] = if open { 1.0 } else { 0.0 };
            }
        }
    }
    let direct = light.clone();
    let keep = (-(grid.cell) / reach.max(1e-3)).exp() as f32;
    let stride = [1, nx, nx * ny];
    let count = [nx, ny, nz];
    let mut before: Option<f64> = None;
    for _ in 0..MAX_PASSES {
        for axis in [0usize, 2, 1] {
            hand_on(&mut light, &is_open, count, axis, keep);
        }
        let total: f64 = light.iter().map(|&v| f64::from(v)).sum();
        if let Some(b) = before {
            if total - b <= 1e-3 * b.max(1.0) {
                break;
            }
        }
        before = Some(total);
    }
    // Rounded off: each open cell averaged with its open neighbours.
    let mut out = vec![0f32; light.len()];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let i = grid.at(x, y, z);
                let mut total = light[i] * 2.0;
                let mut weight = is_open[i] * 2.0;
                let p = [x, y, z];
                for a in 0..3 {
                    if p[a] > 0 {
                        total += light[i - stride[a]];
                        weight += is_open[i - stride[a]];
                    }
                    if p[a] + 1 < count[a] {
                        total += light[i + stride[a]];
                        weight += is_open[i + stride[a]];
                    }
                }
                let v = if weight > 0.0 { total / weight } else { total };
                out[i] = (v * is_open[i]).max(direct[i]);
            }
        }
    }
    out
}

/// `texels`: two numbers a cell, `[x fastest, then y, then z]`: the light
/// (0 where solid) and whether the cell is open.
pub fn texels(light: &[f32], solid: &[bool]) -> Vec<[f32; 2]> {
    light
        .iter()
        .zip(solid)
        .map(|(&l, &s)| [l.clamp(0.0, 1.0), if s { 0.0 } else { 1.0 }])
        .collect()
}

/// `sample`: the light at world `point` as the shader reads it.
pub fn sample(light: &[f32], solid: &[bool], grid: &Grid, point: [f64; 3]) -> f64 {
    let shape = grid.shape.map(|v| v as f64);
    let g: [f64; 3] = [0, 1, 2].map(|a| (point[a] - grid.origin[a]) / grid.cell - 0.5);
    if g[0] < -0.5
        || g[2] < -0.5
        || g[0] > shape[0] - 0.5
        || g[2] > shape[2] - 0.5
        || g[1] > shape[1] - 0.5
    {
        return 1.0;
    }
    let g: [f64; 3] = [0, 1, 2].map(|a| g[a].clamp(0.0, shape[a] - 1.0));
    let base: [usize; 3] =
        [0, 1, 2].map(|a| (g[a].floor() as usize).min(grid.shape[a].saturating_sub(2)));
    let frac: [f64; 3] = [0, 1, 2].map(|a| g[a] - base[a] as f64);
    let (mut total, mut weight) = (0.0, 0.0);
    for d in 0..8usize {
        let o = [d & 1, d >> 1 & 1, d >> 2 & 1];
        let w: f64 = (0..3)
            .map(|a| if o[a] == 1 { frac[a] } else { 1.0 - frac[a] })
            .product();
        let c = grid.at(base[0] + o[0], base[1] + o[1], base[2] + o[2]);
        if !solid[c] {
            total += w * f64::from(light[c]);
            weight += w;
        }
    }
    if weight <= OPEN_LOW {
        return 0.0;
    }
    let trust = ((weight - OPEN_LOW) / (OPEN_HIGH - OPEN_LOW)).min(1.0);
    total / weight * trust * trust * (3.0 - 2.0 * trust)
}

/// `OPENNESS_RAYS`: straight up and two rings.
pub fn openness_rays() -> Vec<[f64; 3]> {
    let mut rays = vec![[0.0, 1.0, 0.0]];
    for i in 0..6 {
        let a = 2.0 * std::f64::consts::PI * i as f64 / 6.0;
        rays.push([a.cos() * 0.5, 0.866, a.sin() * 0.5]);
    }
    for i in 0..8 {
        let a = 0.3 + (2.0 * std::f64::consts::PI) * i as f64 / 8.0;
        rays.push([a.cos() * 0.819, 0.574, a.sin() * 0.819]);
    }
    rays
}

/// `sky_share_reference`: the share of the openness rays from `origin`
/// that no box (`lo`, `hi`, world) stands in the way of; a box the view
/// point is inside does not count.
pub fn sky_share(boxes: &[([f64; 3], [f64; 3])], origin: [f64; 3]) -> f64 {
    let rays = openness_rays();
    let rel: Vec<([f64; 3], [f64; 3])> = boxes
        .iter()
        .filter(|(lo, hi)| (0..3).any(|a| origin[a] < lo[a] || origin[a] > hi[a]))
        .map(|(lo, hi)| {
            (
                [0, 1, 2].map(|a| lo[a] - origin[a]),
                [0, 1, 2].map(|a| hi[a] - origin[a]),
            )
        })
        .filter(|(_, hi)| hi[1] > 0.0)
        .collect();
    if rel.is_empty() {
        return 1.0;
    }
    let blocked = rays
        .iter()
        .filter(|r| {
            rel.iter().any(|(lo, hi)| {
                let (mut enter, mut leave) = (f64::NEG_INFINITY, f64::INFINITY);
                for a in 0..3 {
                    if r[a] == 0.0 {
                        if lo[a] > 0.0 || hi[a] < 0.0 {
                            return false;
                        }
                    } else {
                        let (t0, t1) = (lo[a] / r[a], hi[a] / r[a]);
                        enter = enter.max(t0.min(t1));
                        leave = leave.min(t0.max(t1));
                    }
                }
                leave >= enter.max(0.0) && leave > 0.0
            })
        })
        .count();
    1.0 - blocked as f64 / rays.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed box room 256 wide with a 64-unit window in its +x wall:
    /// open sky outside, light inside only through the window, falling
    /// off with distance from it; nothing inside a wall.
    #[test]
    fn light_spreads_in_through_a_window() {
        let wall = |lo: [f64; 3], hi: [f64; 3]| Solid::Box { lo, hi };
        let mut solids = vec![
            wall([-128.0, 0.0, -128.0], [128.0, 8.0, 128.0]), // floor
            wall([-128.0, 192.0, -128.0], [128.0, 200.0, 128.0]), // roof
            wall([-136.0, 0.0, -128.0], [-128.0, 200.0, 128.0]), // -x wall
            wall([-128.0, 0.0, -136.0], [128.0, 200.0, -128.0]), // -z
            wall([-128.0, 0.0, 128.0], [128.0, 200.0, 136.0]), // +z
        ];
        // +x wall with a hole from z -32..32, y 64..128.
        solids.push(wall([128.0, 0.0, -128.0], [136.0, 200.0, -32.0]));
        solids.push(wall([128.0, 0.0, 32.0], [136.0, 200.0, 128.0]));
        solids.push(wall([128.0, 0.0, -32.0], [136.0, 64.0, 32.0]));
        solids.push(wall([128.0, 128.0, -32.0], [136.0, 200.0, 32.0]));
        let grid = grid_for([-136.0, 0.0, -136.0], [136.0, 200.0, 136.0], None);
        assert_eq!(grid.cell, 16.0);
        let solid = voxelise(&solids, &grid);
        let light = spread(&solid, &grid, SPREAD);
        let at = |p: [f64; 3]| sample(&light, &solid, &grid, p);
        assert!((at([300.0, 100.0, 0.0]) - 1.0).abs() < 1e-9, "outside");
        assert_eq!(
            (grid.origin, grid.shape),
            ([-192.0, -48.0, -192.0], [24, 19, 24])
        );
        // skylight.sample of Python's build of the same boxes.
        for (p, want) in [
            ([100.0, 96.0, 0.0], 0.7904029041528702),
            ([-100.0, 96.0, 0.0], 0.3184495195746422),
            ([0.0, 96.0, 0.0], 0.5017834007740021),
            ([120.0, 100.0, 10.0], 0.8642534613609314),
        ] {
            assert!((at(p) - want).abs() < 1e-6, "{p:?}: {} vs {want}", at(p));
        }
        // A sealed room gets none.
        let sealed: Vec<Solid> = solids[..5]
            .iter()
            .cloned()
            .chain([wall([128.0, 0.0, -128.0], [136.0, 200.0, 128.0])])
            .collect();
        let solid = voxelise(&sealed, &grid);
        let light = spread(&solid, &grid, SPREAD);
        assert_eq!(sample(&light, &solid, &grid, [0.0, 96.0, 0.0]), 0.0);
    }

    /// `openness.sky_share_reference`: under a roof none, in the open all,
    /// beside a tall wall the rays leaning over it blocked.
    #[test]
    fn sky_share_counts_the_rays_that_reach_the_sky() {
        let roof = ([-500.0, 100.0, -500.0], [500.0, 110.0, 500.0]);
        assert_eq!(sky_share(&[roof], [0.0, 0.0, 0.0]), 0.0);
        assert_eq!(sky_share(&[roof], [0.0, 200.0, 0.0]), 1.0);
        assert_eq!(sky_share(&[], [0.0, 0.0, 0.0]), 1.0);
        let wall = ([10.0, -10.0, -500.0], [20.0, 1000.0, 500.0]);
        let s = sky_share(&[wall], [0.0, 0.0, 0.0]);
        assert!(s > 0.5 && s < 1.0, "{s}");
        // Inside a box: it does not count.
        assert_eq!(sky_share(&[([-1.0; 3], [1.0; 3])], [0.0; 3]), 1.0);
    }

    #[test]
    fn a_rotated_caster_is_planes_a_plain_one_a_box() {
        let tris = crate::shadow_maps::box_tris([0.0; 3], [10.0, 20.0, 30.0]);
        let (lo, hi) = ([-10.0f32, -20.0, -30.0], [10.0f32, 20.0, 30.0]);
        let c = Caster {
            center: [0.0; 3],
            reach: 30.0,
            lo,
            hi,
            tris,
            picture: Vec::new(),
        };
        assert_eq!(
            solid_of(&c),
            Some(Solid::Box {
                lo: [-10.0, -20.0, -30.0],
                hi: [10.0, 20.0, 30.0]
            })
        );
        let turned: Vec<[f32; 3]> = c
            .tris
            .iter()
            .map(|p| [p[0] * 0.8 - p[2] * 0.6, p[1], p[0] * 0.6 + p[2] * 0.8])
            .collect();
        let c2 = Caster { tris: turned, ..c };
        assert!(
            matches!(solid_of(&c2), Some(Solid::Planes { ref planes, .. }) if planes.len() == 6)
        );
    }

    /// The light handed on a layer of cells at a time is, to the bit, what
    /// a line at a time gives (`_spread` as Python has it).
    #[test]
    fn rows_side_by_side_are_lines_one_by_one() {
        let grid = Grid {
            origin: [0.0; 3],
            cell: 16.0,
            shape: [23, 11, 17],
            follows: false,
        };
        let [nx, ny, _] = grid.shape;
        let mut at = 12345u32;
        // (A roof with a hole, and a third of what is under it solid.)
        let solid: Vec<bool> = (0..grid.len())
            .map(|i| {
                at = at.wrapping_mul(1664525).wrapping_add(1013904223);
                let (x, y) = (i % nx, i / nx % ny);
                if y == ny - 1 {
                    x > 3
                } else {
                    at >> 16 & 3 == 0
                }
            })
            .collect();
        let is_open: Vec<f32> = solid.iter().map(|&s| if s { 0.0 } else { 1.0 }).collect();
        let (stride, count, keep) = ([1, nx, nx * ny], grid.shape, 0.9f32);
        let mut light: Vec<f32> = (0..solid.len())
            .map(|i| is_open[i] * (i * 7919 % 101) as f32 / 101.0)
            .collect();
        let mut rows = light.clone();
        for axis in [0usize, 2, 1] {
            hand_on(&mut rows, &is_open, count, axis, keep);
            // Every line along `axis`, both ways.
            let (oa, ob) = match axis {
                0 => (1, 2),
                1 => (0, 2),
                _ => (0, 1),
            };
            for j in 0..count[ob] {
                for k in 0..count[oa] {
                    let base = j * stride[ob] + k * stride[oa];
                    let s = stride[axis];
                    for i in 1..count[axis] {
                        let at = base + i * s;
                        let v = light[at - s] * keep;
                        let here = light[at].max(v);
                        light[at] = here * is_open[at];
                    }
                    for i in (0..count[axis].saturating_sub(1)).rev() {
                        let at = base + i * s;
                        let v = light[at + s] * keep;
                        let here = light[at].max(v);
                        light[at] = here * is_open[at];
                    }
                }
            }
            assert!(
                rows.iter()
                    .zip(&light)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "axis {axis}"
            );
        }
    }
}

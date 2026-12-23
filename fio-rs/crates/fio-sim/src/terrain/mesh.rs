//! A chunk's ground as it is drawn: the bordered height grid
//! (`Terrain._grid_heights`, `TerrainTable.store`), the index list the grid
//! is drawn with (`heightfield_indices`), the Blocks look's columns
//! (`terrain_style.build_block_mesh`) and the sides of the terrain's edge
//! (`TerrainGL.edge_sides`).

use super::look::TILING_SCALE;
use super::{TerraceMode, Terrain};

/// `GRID_BORDER`: samples past each edge of the drawn grid, for the smooth
/// normals only.
pub const BORDER: usize = 1;

/// One chunk's heights: `(res + 3)²` samples, `[ix][iz]`, the drawn grid's
/// point `(i, k)` at `[i + 1][k + 1]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// Quads a side.
    pub res: u32,
    pub heights: Vec<f32>,
    /// Lowest and highest of the drawn grid (its border left out).
    pub low: f32,
    pub high: f32,
}

impl Grid {
    /// Samples a side, border included.
    pub fn side(res: u32) -> usize {
        res as usize + 1 + 2 * BORDER
    }
}

/// A Blocks chunk's vertex: position, normal, colour, uv, smooth normal.
pub type BlockVertex = [f32; 14];

impl Terrain {
    /// World `(x, z)` of a chunk's low corner.
    pub fn chunk_origin(&self, (cx, cz): (i64, i64)) -> [f64; 2] {
        [
            cx as f64 * self.chunk_size + self.offset_x,
            cz as f64 * self.chunk_size + self.offset_z,
        ]
    }

    /// `_grid_heights(base_x, base_z, size, res)` of the chunk at `coord`.
    pub fn grid(&self, coord: (i64, i64), res: u32) -> Grid {
        let [x0, z0] = self.chunk_origin(coord);
        let side = Grid::side(res);
        // NumPy's `base + ix * step` is float32 throughout.
        let step = (self.chunk_size / res as f64) as f32;
        let at = |base: f64, i: usize| base as f32 + (i as f32 - BORDER as f32) * step;
        let mut heights = Vec::with_capacity(side * side);
        for i in 0..side {
            for k in 0..side {
                heights.push(self.heights_f32(at(x0, i), at(z0, k)));
            }
        }
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        for i in BORDER..side - BORDER {
            for &h in &heights[i * side + BORDER..(i + 1) * side - BORDER] {
                low = low.min(h);
                high = high.max(h);
            }
        }
        Grid {
            res,
            heights,
            low,
            high,
        }
    }

    /// The side of a block as drawn.
    pub fn block_cell(&self) -> f64 {
        let cell = self.shape.block_size * self.mesh_scale;
        // `max_cells`.
        if self.chunk_size / cell > 128.0 {
            self.chunk_size / 128.0
        } else {
            cell
        }
    }

    /// `_block_mesh(slot)`: the land columns whose centres the chunk holds,
    /// two triangles a face, walls where the neighbour is lower. `range`:
    /// the terrain's `_layer_height_range()`. With `strata`, the foot of the
    /// rock at the terrain's edge, the walls there come last: how many
    /// vertices they are, each with the top of its column in its smooth
    /// normal.
    pub fn block_mesh(
        &self,
        coord: (i64, i64),
        range: [f64; 2],
        strata: Option<f64>,
    ) -> (Vec<BlockVertex>, u32) {
        let [wx, wz] = self.chunk_origin(coord);
        let size = self.chunk_size;
        let cell = self.block_cell();
        let (ox, oz) = (self.offset_x, self.offset_z);
        let first = |w: f64, o: f64| ((w - o) / cell - 0.5).ceil() as i64;
        let (k0x, k1x) = (first(wx, ox), first(wx + size, ox));
        let (k0z, k1z) = (first(wz, oz), first(wz + size, oz));
        if k1x <= k0x || k1z <= k0z {
            return (Vec::new(), 0);
        }
        let (nx, nz) = ((k1x - k0x) as usize, (k1z - k0z) as usize);
        let stride = nz + 2;
        let r = self.rect();
        // Heights on a grid padded by one block, for the neighbours.
        let mut heights = Vec::with_capacity((nx + 2) * stride);
        let mut outside = Vec::with_capacity((nx + 2) * stride);
        let mut lowest = f64::INFINITY;
        for i in 0..nx + 2 {
            let cx = ox + ((k0x - 1 + i as i64) as f64 + 0.5) * cell;
            for k in 0..nz + 2 {
                let cz = oz + ((k0z - 1 + k as i64) as f64 + 0.5) * cell;
                let h = self.heights_f32(cx as f32, cz as f32) as f64;
                lowest = lowest.min(h);
                heights.push(h);
                outside.push(cx < r[0] || cx > r[1] || cz < r[2] || cz > r[3]);
            }
        }
        // Past the terrain: its foot (solid sides), or nothing to face.
        let beyond = if self.look.appearance.skirt {
            lowest.min(range[0] - 2.0 * self.terrace_step())
        } else {
            f64::INFINITY
        };
        for (h, out) in heights.iter_mut().zip(&outside) {
            if *out {
                *h = beyond;
            }
        }
        let span = (range[1] - range[0]).max(1e-3) as f32;
        let color = |h: f64| -> [f32; 3] {
            if self.look.flat_mode {
                return [0.7; 3];
            }
            self.look.gradient_at((h as f32 - range[0] as f32) / span)
        };
        let mut out: Vec<BlockVertex> = Vec::new();
        let mut cliffs: Vec<BlockVertex> = Vec::new();
        let mut quad = |corners: [[f64; 3]; 6],
                        uv: [[f64; 2]; 6],
                        n: [f32; 3],
                        c: [f32; 3],
                        cliff: Option<f64>| {
            let out = if cliff.is_some() { &mut cliffs } else { &mut out };
            let s = cliff.map_or(n, |top| [0.0, top as f32, 0.0]);
            for (p, t) in corners.iter().zip(&uv) {
                out.push([
                    p[0] as f32,
                    p[1] as f32,
                    p[2] as f32,
                    n[0],
                    n[1],
                    n[2],
                    c[0],
                    c[1],
                    c[2],
                    (t[0] / TILING_SCALE) as f32,
                    (t[1] / TILING_SCALE) as f32,
                    s[0],
                    s[1],
                    s[2],
                ]);
            }
        };
        let cells =
            || (0..nx).flat_map(move |i| (0..nz).map(move |k| (i, k, (i + 1) * stride + k + 1)));
        let edges = |i: usize, k: usize| {
            let x0 = ox + (k0x + i as i64) as f64 * cell;
            let z0 = oz + (k0z + k as i64) as f64 * cell;
            (x0, z0, x0 + cell, z0 + cell)
        };
        for (i, k, at) in cells().filter(|c| !outside[c.2]) {
            let (x0, z0, x1, z1) = edges(i, k);
            let y = heights[at];
            let xz = [[x0, z0], [x1, z0], [x0, z1], [x1, z0], [x1, z1], [x0, z1]];
            quad(xz.map(|p| [p[0], y, p[1]]), xz, [0.0, 1.0, 0.0], color(y), None);
        }
        // +x, -x, +z, -z, each wall's foot run anticlockwise from outside.
        for side in 0..4 {
            let normal = [
                [1.0, 0.0, 0.0],
                [-1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, -1.0],
            ][side];
            for (i, k, at) in cells().filter(|c| !outside[c.2]) {
                let next = [at + stride, at - stride, at + 1, at - 1][side];
                let top = heights[at];
                let foot = strata.filter(|_| outside[next] && !self.joined(side ^ 1, edges(i, k)));
                let nb = foot.map_or(heights[next], |f| f.min(top - 1.0));
                if !(nb.is_finite() && nb < top - 1e-6) {
                    continue;
                }
                let (x0, z0, x1, z1) = edges(i, k);
                let [a, b] = [
                    [[x1, z0], [x1, z1]],
                    [[x0, z1], [x0, z0]],
                    [[x1, z1], [x0, z1]],
                    [[x0, z0], [x1, z0]],
                ][side];
                let (ua, ub) = (a[0] + a[1], b[0] + b[1]);
                quad(
                    [
                        [a[0], nb, a[1]],
                        [b[0], nb, b[1]],
                        [a[0], top, a[1]],
                        [b[0], nb, b[1]],
                        [b[0], top, b[1]],
                        [a[0], top, a[1]],
                    ],
                    [
                        [ua, nb],
                        [ub, nb],
                        [ua, top],
                        [ub, nb],
                        [ub, top],
                        [ua, top],
                    ],
                    normal,
                    color(top),
                    foot.map(|_| top),
                );
            }
        }
        let n = cliffs.len() as u32;
        out.append(&mut cliffs);
        (out, n)
    }

    /// Whether another terrain is joined to this one's side (low x, high x,
    /// low z, high z) where the block `(x0, z0, x1, z1)` meets it.
    fn joined(&self, side: usize, b: (f64, f64, f64, f64)) -> bool {
        self.joined_at(side, 0.5 * if side < 2 { b.1 + b.3 } else { b.0 + b.2 })
    }

    /// The same, at `at` along the side.
    pub(super) fn joined_at(&self, side: usize, at: f64) -> bool {
        let mut on = self.joins.iter().filter(|j| j.0 as usize == side);
        on.any(|&(_, lo, hi)| lo <= at && at <= hi)
    }

    /// Whether the chunk at `coord` lies wholly inside a hole
    /// (`_hole_chunks`): it is not made.
    pub fn hole_chunk(&self, coord: (i64, i64)) -> bool {
        let cs = self.chunk_size;
        let [x0, z0] = self.chunk_origin(coord);
        let eps = (cs * 1e-5).max(1e-3);
        self.holes.iter().any(|h| {
            x0 >= h[0] - eps && x0 + cs <= h[1] + eps && z0 >= h[2] - eps && z0 + cs <= h[3] + eps
        })
    }

    /// `_joined_edge_slots`: whether the chunk lies along a joined edge or a
    /// hole. It keeps the finest detail, as the other side of the join
    /// does, so the two edges are the same points.
    pub fn joined_edge(&self, coord: (i64, i64)) -> bool {
        if self.joins.is_empty() && self.holes.is_empty() {
            return false;
        }
        let size = self.chunk_size;
        let [cx, cz] = self.chunk_origin(coord);
        let eps = (size * 1e-4).max(1e-3);
        let r = self.rect();
        self.joins.iter().any(|&(side, lo, hi)| {
            let (edge, along) = match side {
                0 => ((cx - r[0]).abs() <= eps, cz),
                1 => ((cx + size - r[1]).abs() <= eps, cz),
                2 => ((cz - r[2]).abs() <= eps, cx),
                _ => ((cz + size - r[3]).abs() <= eps, cx),
            };
            edge && along < hi && along + size > lo
        }) || self.holes.iter().any(|h| {
            cx < h[1] + eps && cx + size > h[0] - eps && cz < h[3] + eps && cz + size > h[2] - eps
        })
    }

    /// `TerrainGL.edge_sides` for one chunk: which of its sides (0 -x, 1 +x,
    /// 2 -z, 3 +z) are the terrain's edge with no other terrain over it.
    pub fn edge_sides(&self, coord: (i64, i64)) -> [bool; 4] {
        if self.shape.mode == TerraceMode::Blocks {
            return [false; 4];
        }
        let size = self.chunk_size;
        let [x0, z0] = self.chunk_origin(coord);
        let eps = (size * 1e-4).max(1e-3);
        let r = self.rect();
        let mut sides = [
            (x0 - r[0]).abs() <= eps,
            (x0 + size - r[1]).abs() <= eps,
            (z0 - r[2]).abs() <= eps,
            (z0 + size - r[3]).abs() <= eps,
        ];
        for &(side, lo, hi) in &self.joins {
            let along = if side < 2 { z0 } else { x0 };
            if along >= lo - eps && along + size <= hi + eps {
                sides[side as usize] = false;
            }
        }
        sides
    }
}

/// `heightfield_indices(res)`: the grid drawn over two layers of its
/// `(res + 1)²` points, each triangle's flat normal and colour carried by
/// the one vertex WGSL takes them from -- its first (GL's, and so Python's,
/// its last: the same triangles, turned). Layer 0's point `(i, k)` is `i *
/// (res + 1) + k`.
pub fn grid_indices(res: u32) -> Vec<u32> {
    let side = res + 1;
    let at = |i: u32, k: u32, layer: u32| layer * side * side + i * side + k;
    let mut out = Vec::with_capacity(6 * (res * res) as usize);
    for i in 0..res {
        for k in 0..res {
            out.extend([at(i, k, 0), at(i + 1, k, 0), at(i, k + 1, 0)]);
            out.extend([at(i + 1, k + 1, 1), at(i, k + 1, 0), at(i + 1, k, 0)]);
        }
    }
    out
}

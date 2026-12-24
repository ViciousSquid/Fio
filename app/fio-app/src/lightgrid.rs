//! The light grid: world-space light clusters for the 3D view's lighting,
//! as Advanced's Forward+ grid (`engine/renderer/hd_high/environment.py`,
//! `light_grid`): boxes of the world, `CELLS` x `CELLS` over the floor plan
//! in `LAYERS` layers of height, each listing the lights whose reach
//! touches it. A fragment walks its cell's lights instead of every light.
//!
//! The grid is of the world, not the view: it is built from the light
//! table when the lights change (`scene.lights_version`) and never when
//! the camera moves. Nothing here runs on a frame whose lights stand.
//!
//! A cell's list is a 128-bit mask (one bit per packed light), walked
//! lowest bit first, so lights are added in the full loop's order; a light
//! a cell does not list adds exactly zero to any fragment in it (a point
//! light past its radius, a light volume past its box and its 16-unit
//! edge), so Classic's pixels are unchanged. Bounds are widened a little so
//! a fragment on a cell's edge never misses a light.

/// Cells across the floor plan (x and z), as Python's `LIGHT_GRID_CELLS`.
pub const CELLS: u32 = 32;
/// Layers of height, as Python's `LIGHT_GRID_LAYERS`.
pub const LAYERS: u32 = 4;
/// Lights a mask holds (the shader's `MAX_LIGHTS`).
pub const MASK_LIGHTS: usize = 128;

/// Where a light can contribute: a world-space box, everywhere (a
/// non-finite bound) or nowhere (a NaN radius: `d^2 < NaN` never holds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    Box([f32; 3], [f32; 3]),
    Everywhere,
    Nowhere,
}

/// The reach of one packed light row (`scene::LightRow`).
pub fn reach_of(row: &[f32; 16]) -> Reach {
    let volume = row[15] > 0.0;
    let (c, h) = if volume {
        // fioVolumeFalloff: zero once 16 past every face of the box.
        let h = [12, 13, 14].map(|i| row[i].max(1.0) + 16.0);
        ([row[8], row[9], row[10]], h)
    } else {
        // Lit only where d^2 < r^2.
        let r = row[7];
        if r.is_nan() {
            return Reach::Nowhere;
        }
        let r = r.abs();
        ([row[0], row[1], row[2]], [r; 3])
    };
    if !(c.iter().chain(h.iter()).all(|v| v.is_finite())) {
        return Reach::Everywhere;
    }
    Reach::Box([0, 1, 2].map(|k| c[k] - h[k]), [0, 1, 2].map(|k| c[k] + h[k]))
}

/// The grid of the packed lights.
#[derive(Clone, Debug, PartialEq)]
pub struct LightGrid {
    /// The grid's low corner, and one over a cell's side / a layer's height.
    pub corner: [f32; 3],
    pub inv_size: f32,
    pub inv_height: f32,
    pub cells: u32,
    pub layers: u32,
    /// `[layer][z][x]`, four words of light bits each.
    pub masks: Vec<[u32; 4]>,
}

impl Default for LightGrid {
    fn default() -> Self {
        LightGrid { corner: [0.0; 3], inv_size: 0.0, inv_height: 0.0, cells: 1, layers: 1, masks: vec![[0; 4]] }
    }
}

impl LightGrid {
    /// Bin the first `MASK_LIGHTS` lights' reach.
    pub fn build(reach: &[Reach]) -> LightGrid {
        let reach = &reach[..reach.len().min(MASK_LIGHTS)];
        let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for r in reach {
            if let Reach::Box(lo, hi) = r {
                for k in 0..3 {
                    low[k] = low[k].min(lo[k]);
                    high[k] = high[k].max(hi[k]);
                }
            }
        }
        let mut g = LightGrid::default();
        let boxed = low[0].is_finite();
        if boxed {
            // Square cells over the floor plan; the far edges fall inside.
            let size = (high[0] - low[0]).max(high[2] - low[2]).max(1.0) / CELLS as f32 * 1.0001;
            let height = (high[1] - low[1]).max(1.0) / LAYERS as f32 * 1.0001;
            g = LightGrid {
                corner: low,
                inv_size: 1.0 / size,
                inv_height: 1.0 / height,
                cells: CELLS,
                layers: LAYERS,
                masks: vec![[0; 4]; (CELLS * CELLS * LAYERS) as usize],
            };
        }
        let (n, l) = (g.cells, g.layers);
        for (k, r) in reach.iter().enumerate() {
            let (x0, x1, y0, y1, z0, z1) = match *r {
                Reach::Nowhere => continue,
                Reach::Everywhere => (0, n - 1, 0, l - 1, 0, n - 1),
                Reach::Box(lo, hi) => {
                    // The cells a box touches, a hundredth of a cell wider
                    // each way than the shader's floor() could stray.
                    let span = |a: f32, b: f32, c: f32, inv: f32, m: u32| {
                        let i = |v: f32| (((v - c) * inv).floor().max(0.0) as u32).min(m - 1);
                        (i(a - 0.01 / inv), i(b + 0.01 / inv))
                    };
                    let (x0, x1) = span(lo[0], hi[0], g.corner[0], g.inv_size, n);
                    let (y0, y1) = span(lo[1], hi[1], g.corner[1], g.inv_height, l);
                    let (z0, z1) = span(lo[2], hi[2], g.corner[2], g.inv_size, n);
                    (x0, x1, y0, y1, z0, z1)
                }
            };
            let (word, bit) = (k >> 5, 1u32 << (k & 31));
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let row = ((y * n + z) * n) as usize;
                    for m in &mut g.masks[row + x0 as usize..=row + x1 as usize] {
                        m[word] |= bit;
                    }
                }
            }
        }
        g
    }

    /// The shader's two uniform rows: `(corner, 1 / size)` and
    /// `(1 / height, cells, layers, 0)`.
    pub fn params(&self) -> [f32; 8] {
        let c = self.corner;
        let c = if c[0].is_finite() { c } else { [0.0; 3] };
        [c[0], c[1], c[2], self.inv_size, self.inv_height, self.cells as f32, self.layers as f32, 0.0]
    }

    /// The cell a world point falls in, as the shader finds it.
    pub fn cell_of(&self, p: [f32; 3]) -> usize {
        let i = |v: f32, c: f32, inv: f32, m: u32| (((v - c) * inv).floor().max(0.0) as u32).min(m - 1);
        let x = i(p[0], self.corner[0], self.inv_size, self.cells);
        let y = i(p[1], self.corner[1], self.inv_height, self.layers);
        let z = i(p[2], self.corner[2], self.inv_size, self.cells);
        ((y * self.cells + z) * self.cells + x) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(c: [f32; 3], r: f32) -> [f32; 16] {
        let mut row = [0.0; 16];
        row[..3].copy_from_slice(&c);
        row[3] = 1.0;
        row[7] = r;
        row
    }

    #[test]
    fn reach_of_points_and_volumes() {
        assert_eq!(reach_of(&point([1.0, 2.0, 3.0], 10.0)), Reach::Box([-9.0, -8.0, -7.0], [11.0, 12.0, 13.0]));
        assert_eq!(reach_of(&point([0.0; 3], f32::NAN)), Reach::Nowhere);
        assert_eq!(reach_of(&point([0.0; 3], f32::INFINITY)), Reach::Everywhere);
        let mut v = point([100.0, 0.0, 0.0], 500.0);
        v[8..11].copy_from_slice(&[0.0, 0.0, 0.0]);
        v[12..15].copy_from_slice(&[64.0, 0.5, 8.0]);
        v[15] = 1.0;
        assert_eq!(reach_of(&v), Reach::Box([-80.0, -17.0, -24.0], [80.0, 17.0, 24.0]));
    }

    /// Every point a light reaches lies in a cell that lists it: sampled
    /// densely over a scatter of lights, as the shader would look it up.
    #[test]
    fn every_reached_point_finds_its_light() {
        let mut rows = Vec::new();
        let mut seed = 7u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        for _ in 0..100 {
            let c = [rnd() * 4000.0 - 2000.0, rnd() * 600.0, rnd() * 3000.0 - 1000.0];
            rows.push(point(c, 20.0 + rnd() * 400.0));
        }
        let reach: Vec<Reach> = rows.iter().map(reach_of).collect();
        let g = LightGrid::build(&reach);
        for (k, row) in rows.iter().enumerate() {
            let (c, r) = ([row[0], row[1], row[2]], row[7]);
            for i in 0..400 {
                let t = [rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0];
                let p = [0, 1, 2].map(|a| c[a] + t[a] * r);
                let d2: f32 = (0..3).map(|a| (p[a] - c[a]).powi(2)).sum();
                if d2 < r * r || i == 0 {
                    let m = g.masks[g.cell_of(p)];
                    assert!(m[k >> 5] & (1 << (k & 31)) != 0, "light {k} missing at {p:?}");
                }
            }
        }
        // The grid lists far fewer than every light per cell.
        let mean = g.masks.iter().map(|m| m.iter().map(|w| w.count_ones()).sum::<u32>()).sum::<u32>() as f32
            / g.masks.len() as f32;
        assert!(mean < 20.0, "mean lights per cell {mean}");
    }

    #[test]
    fn unbounded_lights_are_in_every_cell() {
        let reach = [reach_of(&point([0.0; 3], 10.0)), Reach::Everywhere, Reach::Nowhere];
        let g = LightGrid::build(&reach);
        assert!(g.masks.iter().all(|m| m[0] & 2 == 2 && m[0] & 4 == 0));
        // Points outside the grid clamp to an edge cell: still lit by it.
        assert!(g.masks[g.cell_of([1e6, -1e6, 1e6])][0] & 2 == 2);
        // With no bounded light the grid is one cell.
        let g = LightGrid::build(&[Reach::Everywhere]);
        assert_eq!((g.cells, g.layers, g.masks.len()), (1, 1, 1));
        assert_eq!(g.masks[g.cell_of([5.0, 5.0, 5.0])][0], 1);
    }
}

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
//! A cell's list is a 512-bit mask (one bit per packed light), walked
//! lowest bit first, so lights are added in the full loop's order; a light
//! a cell does not list adds exactly zero to any fragment in it (a point
//! light past its radius, a light volume past its box and its 16-unit
//! edge), so Classic's pixels are unchanged. Bounds are widened a little so
//! a fragment on a cell's edge never misses a light. A light volume at an
//! angle is binned by its own turned box, not by the bigger world box round
//! it, so that fragments beside it do not walk it.

/// Cells across the floor plan (x and z). (Python's `LIGHT_GRID_CELLS` was
/// 32, over the reach of every light.)
pub const CELLS: u32 = 48;
/// Layers of height (Python's `LIGHT_GRID_LAYERS` was 4): with [`WIDE`], a
/// storey of a building of a few floors has a layer of its own.
pub const LAYERS: u32 = 8;
/// A light that reaches further than this from its middle, any way, does not
/// say how large the grid is (Rust only): it is listed in the cells it
/// reaches like any other, and a fragment beyond the grid looks in the cell
/// at its edge, so nothing is lit otherwise. A few lamps doing a sun's work,
/// 2,000 to 9,000 units of reach each, had the unfinished office's cells 586
/// units across and 4,500 high: every floor in one layer, and a fragment
/// walking some thirty lights of which ten reached it.
pub const WIDE: f32 = 1024.0;
/// Lights a mask holds (the shader's `MAX_LIGHTS`).
pub const MASK_LIGHTS: usize = 512;
/// The words of a mask, 32 lights each.
pub const WORDS: usize = MASK_LIGHTS / 32;

/// Where a light can contribute: a world-space box, everywhere (a
/// non-finite bound) or nowhere (a NaN radius: `d^2 < NaN` never holds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    Box([f32; 3], [f32; 3]),
    /// A light volume at an angle: the world box round it, and itself.
    Turned([f32; 3], [f32; 3], Plan),
    Everywhere,
    Nowhere,
}

/// The floor plan of a box at an angle: its middle, its half size along its
/// own sides, and the cosine and sine it is turned by (all x, then z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub at: [f32; 2],
    pub half: [f32; 2],
    pub turn: [f32; 2],
}

impl Plan {
    /// From the lowest to the highest x it has where z is `from` to `to`.
    fn across(&self, from: f32, to: f32) -> Option<(f32, f32)> {
        let ([c, s], [hx, hz]) = (self.turn, self.half);
        let corner = |x: f32, z: f32| [self.at[0] + x * c + z * s, self.at[1] - x * s + z * c];
        let corners = [
            corner(-hx, -hz),
            corner(hx, -hz),
            corner(hx, hz),
            corner(-hx, hz),
        ];
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut meet = |x: f32| (lo, hi) = (lo.min(x), hi.max(x));
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            if (from..=to).contains(&a[1]) {
                meet(a[0]);
            }
            for z in [from, to] {
                if (a[1] < z) != (b[1] < z) {
                    meet(a[0] + (b[0] - a[0]) * ((z - a[1]) / (b[1] - a[1])));
                }
            }
        }
        (lo <= hi).then_some((lo, hi))
    }
}

/// The cosine and sine a light volume's box is turned by: its row keeps the
/// tangent of half the angle, never more than 45 degrees either way, where a
/// lamp has its cookie (`scene::LightRow`).
pub fn turn_of(row: &[f32; 16]) -> [f32; 2] {
    let (t, over) = (row[11], 1.0 + row[11] * row[11]);
    [(1.0 - t * t) / over, 2.0 * t / over]
}

/// The reach of one packed light row (`scene::LightRow`).
pub fn reach_of(row: &[f32; 16]) -> Reach {
    if crate::portal_lights::is_portal(row) {
        let (lo, hi) = crate::portal_lights::reach(row);
        return Reach::Box(lo, hi);
    }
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
    if volume && row[11] != 0.0 {
        let [cos, sin] = turn_of(row);
        let wide = [
            h[0] * cos + h[2] * sin.abs(),
            h[1],
            h[0] * sin.abs() + h[2] * cos,
        ];
        let plan = Plan {
            at: [c[0], c[2]],
            half: [h[0], h[2]],
            turn: [cos, sin],
        };
        return Reach::Turned(
            [0, 1, 2].map(|k| c[k] - wide[k]),
            [0, 1, 2].map(|k| c[k] + wide[k]),
            plan,
        );
    }
    Reach::Box(
        [0, 1, 2].map(|k| c[k] - h[k]),
        [0, 1, 2].map(|k| c[k] + h[k]),
    )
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
    /// `[layer][z][x]`, [`WORDS`] words of light bits each.
    pub masks: Vec<[u32; WORDS]>,
}

impl Default for LightGrid {
    fn default() -> Self {
        LightGrid {
            corner: [0.0; 3],
            inv_size: 0.0,
            inv_height: 0.0,
            cells: 1,
            layers: 1,
            masks: vec![[0; WORDS]],
        }
    }
}

/// `FIO_LIGHT_GRID=old`: the grid as it was, 32 cells by 4 layers over the
/// reach of every light, to hold a frame's time against.
fn as_it_was() -> bool {
    static OLD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OLD.get_or_init(|| std::env::var("FIO_LIGHT_GRID").is_ok_and(|v| v.trim() == "old"))
}

impl LightGrid {
    /// Bin the first `MASK_LIGHTS` lights' reach.
    pub fn build(reach: &[Reach]) -> LightGrid {
        Self::build_as(reach, as_it_was())
    }

    /// [`Self::build`], or (`old`) the grid as it was before [`WIDE`].
    fn build_as(reach: &[Reach], old: bool) -> LightGrid {
        let (cells, layers) = if old { (32, 4) } else { (CELLS, LAYERS) };
        let reach = &reach[..reach.len().min(MASK_LIGHTS)];
        // The grid is over the lights of an ordinary reach: where the lights
        // are. With none of those, over them all.
        let bounds = |wide: bool| {
            let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
            for r in reach {
                if let Reach::Box(lo, hi) | Reach::Turned(lo, hi, _) = r {
                    if !wide && (0..3).any(|k| hi[k] - lo[k] > 2.0 * WIDE) {
                        continue;
                    }
                    for k in 0..3 {
                        low[k] = low[k].min(lo[k]);
                        high[k] = high[k].max(hi[k]);
                    }
                }
            }
            (low, high)
        };
        let (mut low, mut high) = bounds(old);
        if !low[0].is_finite() {
            (low, high) = bounds(true);
        }
        let mut g = LightGrid::default();
        let boxed = low[0].is_finite();
        if boxed {
            // Square cells over the floor plan; the far edges fall inside.
            let size = (high[0] - low[0]).max(high[2] - low[2]).max(1.0) / cells as f32 * 1.0001;
            let height = (high[1] - low[1]).max(1.0) / layers as f32 * 1.0001;
            g = LightGrid {
                corner: low,
                inv_size: 1.0 / size,
                inv_height: 1.0 / height,
                cells,
                layers,
                masks: vec![[0; WORDS]; (cells * cells * layers) as usize],
            };
        }
        let (n, l) = (g.cells, g.layers);
        for (k, r) in reach.iter().enumerate() {
            // The cells a box touches, a hundredth of a cell wider each way
            // than the shader's floor() could stray.
            let span = |a: f32, b: f32, c: f32, inv: f32, m: u32| {
                let i = |v: f32| (((v - c) * inv).floor().max(0.0) as u32).min(m - 1);
                (i(a - 0.01 / inv), i(b + 0.01 / inv))
            };
            let (x0, x1, y0, y1, z0, z1) = match *r {
                Reach::Nowhere => continue,
                Reach::Everywhere => (0, n - 1, 0, l - 1, 0, n - 1),
                Reach::Box(lo, hi) | Reach::Turned(lo, hi, _) => {
                    let (x0, x1) = span(lo[0], hi[0], g.corner[0], g.inv_size, n);
                    let (y0, y1) = span(lo[1], hi[1], g.corner[1], g.inv_height, l);
                    let (z0, z1) = span(lo[2], hi[2], g.corner[2], g.inv_size, n);
                    (x0, x1, y0, y1, z0, z1)
                }
            };
            let (word, bit) = (k >> 5, 1u32 << (k & 31));
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let (mut x0, mut x1) = (x0, x1);
                    if let Reach::Turned(_, _, plan) = r {
                        // What of it is in this row of cells.
                        let near = |z: f32| g.corner[2] + z / g.inv_size;
                        let Some((lo, hi)) =
                            plan.across(near(z as f32 - 0.01), near(z as f32 + 1.01))
                        else {
                            continue;
                        };
                        (x0, x1) = span(lo, hi, g.corner[0], g.inv_size, n);
                    }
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
        [
            c[0],
            c[1],
            c[2],
            self.inv_size,
            self.inv_height,
            self.cells as f32,
            self.layers as f32,
            0.0,
        ]
    }

    /// The cell a world point falls in, as the shader finds it.
    pub fn cell_of(&self, p: [f32; 3]) -> usize {
        let i =
            |v: f32, c: f32, inv: f32, m: u32| (((v - c) * inv).floor().max(0.0) as u32).min(m - 1);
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
        assert_eq!(
            reach_of(&point([1.0, 2.0, 3.0], 10.0)),
            Reach::Box([-9.0, -8.0, -7.0], [11.0, 12.0, 13.0])
        );
        assert_eq!(reach_of(&point([0.0; 3], f32::NAN)), Reach::Nowhere);
        assert_eq!(reach_of(&point([0.0; 3], f32::INFINITY)), Reach::Everywhere);
        let mut v = point([100.0, 0.0, 0.0], 500.0);
        v[8..11].copy_from_slice(&[0.0, 0.0, 0.0]);
        v[12..15].copy_from_slice(&[64.0, 0.5, 8.0]);
        v[15] = 1.0;
        assert_eq!(
            reach_of(&v),
            Reach::Box([-80.0, -17.0, -24.0], [80.0, 17.0, 24.0])
        );
    }

    /// A light volume's row, its box turned by `yaw` degrees (up to 45).
    fn volume(at: [f32; 3], half: [f32; 3], yaw: f32) -> [f32; 16] {
        let mut row = point(at, 900.0);
        row[8..11].copy_from_slice(&at);
        row[11] = (yaw.to_radians() / 2.0).tan();
        row[12..15].copy_from_slice(&half);
        row[15] = 2.0;
        row
    }

    #[test]
    fn a_volume_at_an_angle_is_in_its_own_cells() {
        assert_eq!(turn_of(&volume([0.0; 3], [9.0; 3], 0.0)), [1.0, 0.0]);
        // 35 degrees: its x runs to (cos, -sin), as everything that is turned.
        let row = volume([100.0, 0.0, 50.0], [284.0, 84.0, 24.0], 35.0);
        let [c, s] = turn_of(&row);
        assert!((c - 0.819152).abs() < 1e-6 && (s - 0.573576).abs() < 1e-6);
        let reach = reach_of(&row);
        let Reach::Turned(lo, hi, _) = reach else {
            panic!("{reach:?}")
        };
        let wide = [300.0 * c + 40.0 * s, 100.0, 300.0 * s + 40.0 * c];
        for (k, at) in [100.0, 0.0, 50.0].into_iter().enumerate() {
            assert!((lo[k] - (at - wide[k])).abs() < 1e-3 && (hi[k] - (at + wide[k])).abs() < 1e-3);
        }
        let g = LightGrid::build(&[reach, reach_of(&point([600.0, 0.0, 600.0], 100.0))]);
        let listed = |x: f32, z: f32| {
            let p = [100.0 + x * c + z * s, 0.0, 50.0 - x * s + z * c];
            g.masks[g.cell_of(p)][0] & 1 == 1
        };
        // All of it finds it, and what is well beside it does not, though the
        // world box round it goes there.
        for i in -30..=30 {
            for j in -4..=4 {
                assert!(listed(i as f32 * 9.99, j as f32 * 9.99), "{i} {j}");
            }
        }
        assert!(!listed(0.0, 110.0) && !listed(-200.0, -110.0));
        let cells = g.masks.iter().filter(|m| m[0] & 1 == 1).count();
        let boxed = LightGrid::build(&[
            Reach::Box(lo, hi),
            reach_of(&point([600.0, 0.0, 600.0], 100.0)),
        ]);
        let round = boxed.masks.iter().filter(|m| m[0] & 1 == 1).count();
        assert!(cells * 2 < round, "{cells} of {round}");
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
            let c = [
                rnd() * 4000.0 - 2000.0,
                rnd() * 600.0,
                rnd() * 3000.0 - 1000.0,
            ];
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
                    assert!(
                        m[k >> 5] & (1 << (k & 31)) != 0,
                        "light {k} missing at {p:?}"
                    );
                }
            }
        }
        // The grid lists far fewer than every light per cell.
        let mean = g
            .masks
            .iter()
            .map(|m| m.iter().map(|w| w.count_ones()).sum::<u32>())
            .sum::<u32>() as f32
            / g.masks.len() as f32;
        assert!(mean < 20.0, "mean lights per cell {mean}");
    }

    /// A few lamps with a sun's reach do not say how large the grid is: the
    /// cells stay the size the others give them, and every point any light
    /// reaches, within the grid or far beyond it, still finds that light.
    #[test]
    fn lights_of_a_great_reach_do_not_stretch_the_grid() {
        let mut seed = 11u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let mut rows = Vec::new();
        for _ in 0..150 {
            let c = [rnd() * 4000.0 - 2000.0, rnd() * 900.0, rnd() * 4000.0];
            rows.push(point(c, 100.0 + rnd() * 500.0));
        }
        let only: Vec<Reach> = rows.iter().map(reach_of).collect();
        let small = LightGrid::build(&only);
        // Three suns: one in the middle, one high above, one far to a side.
        rows.push(point([0.0, 400.0, 2000.0], 9000.0));
        rows.push(point([500.0, 6000.0, 1000.0], 5700.0));
        rows.push(point([-12000.0, 200.0, 2000.0], 5200.0));
        let reach: Vec<Reach> = rows.iter().map(reach_of).collect();
        let g = LightGrid::build(&reach);
        assert_eq!(
            (g.corner, g.inv_size, g.inv_height),
            (small.corner, small.inv_size, small.inv_height)
        );
        assert!(1.0 / g.inv_size < 120.0 && 1.0 / g.inv_height < 260.0);
        for (k, row) in rows.iter().enumerate() {
            let (c, r) = ([row[0], row[1], row[2]], row[7]);
            for i in 0..600 {
                let t = [rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0];
                let p = [0, 1, 2].map(|a| c[a] + t[a] * r);
                let d2: f32 = (0..3).map(|a| (p[a] - c[a]).powi(2)).sum();
                if d2 < r * r || i == 0 {
                    let m = g.masks[g.cell_of(p)];
                    assert!(
                        m[k >> 5] & (1 << (k & 31)) != 0,
                        "light {k} missing at {p:?}"
                    );
                }
            }
        }
        // As it was: over the reach of them all.
        let was = LightGrid::build_as(&reach, true);
        assert!((was.cells, was.layers) == (32, 4) && 1.0 / was.inv_size > 500.0);
        // With nothing but suns, the grid is over them, as it was.
        let suns = LightGrid::build(&reach[150..]);
        assert!(suns.corner[0] < -17000.0 && 1.0 / suns.inv_size > 300.0);
    }

    #[test]
    fn unbounded_lights_are_in_every_cell() {
        let reach = [
            reach_of(&point([0.0; 3], 10.0)),
            Reach::Everywhere,
            Reach::Nowhere,
        ];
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

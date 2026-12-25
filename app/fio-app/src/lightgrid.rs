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
//! it, so that fragments beside it do not walk it. A Spotlight is binned by
//! its cone, not by the ball round it: beside the cone `spot_lit` is exactly
//! zero, and a lamp of a great reach shining down a hall was walked by every
//! fragment of every room within that reach.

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
    /// A Spotlight: the box round its whole radius, and its cone.
    Cone([f32; 3], [f32; 3], Cone),
    Everywhere,
    Nowhere,
}

/// Where a Spotlight shines (`spot_lit` in gfx.rs): from `at` along `way`
/// (of length 1), no further than `reach`, within the angle whose cosine and
/// sine these are. The angle is a thousandth of a radian wider than the
/// shader's, so that rounding never leaves a lit fragment out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    pub at: [f32; 3],
    pub way: [f32; 3],
    pub reach: f32,
    pub cos: f32,
    pub sin: f32,
}

impl Cone {
    /// The cone of a packed row that is a Spotlight's, if it is narrower than
    /// half of everything (a wider one is binned by its ball).
    fn of(row: &[f32; 16]) -> Option<Cone> {
        // The shader: a code strictly between 0 and 1 is a cone's edge,
        // `code * 4 - 2`; lit where `dot(from, way) / |from| > edge`.
        let code = row[11];
        if !(code > 0.0 && code < 1.0) {
            return None;
        }
        let way = [row[12], row[13], row[14]].map(f64::from);
        let long = way.iter().map(|v| v * v).sum::<f64>().sqrt();
        if !(long.is_finite() && long > 1e-6) {
            return None;
        }
        let edge = (f64::from(code) * 4.0 - 2.0) / long;
        let angle = edge.min(1.0).acos() + 1e-3;
        if !(angle < 1.5) {
            return None;
        }
        Some(Cone {
            at: [row[0], row[1], row[2]],
            way: way.map(|v| (v / long) as f32),
            reach: row[7].abs(),
            cos: angle.cos() as f32,
            sin: angle.sin() as f32,
        })
    }

    /// The box round it, within `lo` to `hi` (the box round its ball): from
    /// where it starts to as far as it goes along each way and against it.
    fn around(&self, lo: [f32; 3], hi: [f32; 3]) -> ([f32; 3], [f32; 3]) {
        let angle = f64::from(self.sin).atan2(f64::from(self.cos));
        // How far along a way at `cos` to its own it gets, of its reach.
        let far = |cos: f64| {
            let off = (cos.clamp(-1.0, 1.0).acos() - angle).max(0.0);
            if off < std::f64::consts::FRAC_PI_2 {
                off.cos()
            } else {
                0.0
            }
        };
        let slack = self.reach * 1e-3 + 0.01;
        let side = |k: usize, sign: f32| {
            let far = far(f64::from(self.way[k] * sign)) as f32;
            self.at[k] + sign * (self.reach * far + slack)
        };
        (
            [0, 1, 2].map(|k| side(k, -1.0).max(lo[k])),
            [0, 1, 2].map(|k| side(k, 1.0).min(hi[k])),
        )
    }

    /// The same cone `more` radians wider (what is read of a Spotlight's
    /// shadow map: its filter looks a little beside what it lights), or
    /// nothing where that is all but half of everything.
    pub fn wider(&self, more: f32) -> Option<Cone> {
        let angle = f64::from(self.sin).atan2(f64::from(self.cos)) + f64::from(more);
        (angle < 1.45).then(|| Cone {
            cos: angle.cos() as f32,
            sin: angle.sin() as f32,
            ..*self
        })
    }

    /// How far outside it `p` is, at least (below zero: how deep in it, at
    /// least): outside the cone's side, or outside its ball. Both change by
    /// no more than a unit for a unit moved.
    pub fn out(&self, p: [f32; 3]) -> f64 {
        // (Written out: this is asked some thousands of times a Spotlight.)
        let (x, y, z) = (
            f64::from(p[0]) - f64::from(self.at[0]),
            f64::from(p[1]) - f64::from(self.at[1]),
            f64::from(p[2]) - f64::from(self.at[2]),
        );
        let far2 = x * x + y * y + z * z;
        let w = self.way;
        let along = x * f64::from(w[0]) + y * f64::from(w[1]) + z * f64::from(w[2]);
        let beside = (far2 - along * along).max(0.0).sqrt();
        let side = beside * f64::from(self.cos) - along * f64::from(self.sin);
        side.max(far2.sqrt() - f64::from(self.reach))
    }

    /// Whether any of it may be in the box `lo` to `hi` (never false where
    /// it is): the box is halved along its longest side until a piece is
    /// clear of the cone, or has its middle in it, or is no longer than
    /// `grain` or an eighth of how far off it is (which counts as in: a cone
    /// is as much wider as it is further, and what lies beyond the grid is
    /// one long cell).
    fn meets(&self, lo: [f32; 3], hi: [f32; 3], grain: f32) -> bool {
        let (half, mid, r) = middle(lo, hi);
        let out = self.out(mid);
        if out > f64::from(r) {
            return false;
        }
        let k = longest(half, [true; 3]).unwrap_or(0);
        let (x, y, z) = (
            mid[0] - self.at[0],
            mid[1] - self.at[1],
            mid[2] - self.at[2],
        );
        let off = (x * x + y * y + z * z).sqrt();
        if out <= 0.0 || half[k] * 2.0 <= grain.max(off * 0.125) {
            return true;
        }
        let (mut upper, mut lower) = (lo, hi);
        upper[k] = mid[k];
        lower[k] = mid[k];
        self.meets(lo, lower, grain) || self.meets(upper, hi, grain)
    }
}

/// A box's half size, its middle, and how far its corners are from that.
fn middle(lo: [f32; 3], hi: [f32; 3]) -> ([f32; 3], [f32; 3], f32) {
    let h = [
        (hi[0] - lo[0]) * 0.5,
        (hi[1] - lo[1]) * 0.5,
        (hi[2] - lo[2]) * 0.5,
    ];
    let mid = [lo[0] + h[0], lo[1] + h[1], lo[2] + h[2]];
    (h, mid, (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt())
}

/// The longest of a box's ways among those that `may` be taken.
fn longest(half: [f32; 3], may: [bool; 3]) -> Option<usize> {
    let mut best = None;
    for k in 0..3 {
        if may[k] && best.is_none_or(|b: usize| half[k] > half[b]) {
            best = Some(k);
        }
    }
    best
}

/// The cells of a grid from `from` to `to` (each way, both counted).
type Cells = ([u32; 3], [u32; 3]);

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

/// The cone of a packed light row that is a Spotlight's (not a light
/// volume's, a portal's or a cookie's, nor one wider than half of everything).
pub fn spot_cone(row: &[f32; 16]) -> Option<Cone> {
    match reach_of(row) {
        Reach::Cone(_, _, cone) => Some(cone),
        _ => None,
    }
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
    let (lo, hi) = (
        [0, 1, 2].map(|k| c[k] - h[k]),
        [0, 1, 2].map(|k| c[k] + h[k]),
    );
    match Cone::of(row) {
        Some(cone) if !volume => Reach::Cone(lo, hi, cone),
        _ => Reach::Box(lo, hi),
    }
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

/// How a grid is made: as it is, or one of the ways to hold a frame's time
/// against (`FIO_LIGHT_GRID`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    Now,
    /// `round`: a Spotlight binned by the ball round it, as before its cone.
    Round,
    /// `old`: 32 cells by 4 layers over the reach of every light, and round.
    Old,
    /// `none`: no cell lists any light, so that what is left of a frame is
    /// what the lights do not cost.
    Dark,
}

fn how() -> How {
    static HOW: std::sync::OnceLock<How> = std::sync::OnceLock::new();
    *HOW.get_or_init(
        || match std::env::var("FIO_LIGHT_GRID").as_deref().map(str::trim) {
            Ok("old") => How::Old,
            Ok("round") => How::Round,
            Ok("none") => How::Dark,
            _ => How::Now,
        },
    )
}

/// A cone is followed into a cell down to pieces this much of a cell's
/// smaller side. (The unfinished office's 26 Spotlights: 47,340 listings
/// with no following at all, 41,354 at 1, 41,127 at a half and 40,976 at an
/// eighth, each halving costing as much again to make.)
const GRAIN: f32 = 1.0;

/// Where a grid's cells are: its low corner, one over a cell's size and how
/// many cells, each along x, y and z.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    corner: [f32; 3],
    inv: [f32; 3],
    cells: [u32; 3],
}

impl Shape {
    /// The box of the cells `from` to `to` along `k`, a hundredth of a cell
    /// wider than they are (as the builder's `span`). The grid's first and
    /// last cells are also all that lies beyond them, as far as `reach`.
    fn side(&self, k: usize, from: u32, to: u32, reach: (f32, f32)) -> (f32, f32) {
        let at = |v: f32| self.corner[k] + v / self.inv[k];
        let (a, b) = (at(from as f32 - 0.01), at(to as f32 + 1.01));
        (
            if from == 0 { a.min(reach.0) } else { a },
            if to == self.cells[k] - 1 {
                b.max(reach.1)
            } else {
                b
            },
        )
    }

    /// Call `list` with each cell of `cells` that `cone` may shine into
    /// (`reach`: the box round its ball). The cells are halved, the longest
    /// way first, until a block of them is clear of the cone or wholly in it.
    fn cone(
        &self,
        cone: &Cone,
        reach: ([f32; 3], [f32; 3]),
        cells: Cells,
        list: &mut impl FnMut(usize),
    ) {
        let (from, to) = cells;
        let (mut lo, mut hi) = ([0.0; 3], [0.0; 3]);
        for k in 0..3 {
            (lo[k], hi[k]) = self.side(k, from[k], to[k], (reach.0[k], reach.1[k]));
        }
        let (half, mid, r) = middle(lo, hi);
        let r = f64::from(r);
        let out = cone.out(mid);
        if out > r {
            return;
        }
        // The longest way that has more than one cell.
        let split = longest(half, [to[0] > from[0], to[1] > from[1], to[2] > from[2]]);
        let Some(k) = split.filter(|_| out > -r) else {
            // Wholly in it, or one cell: followed into, if it is not in it.
            let grain = GRAIN / self.inv[0].max(self.inv[1]);
            if out <= -r || cone.meets(lo, hi, grain) {
                let [nx, _, nz] = self.cells;
                for y in from[1]..=to[1] {
                    for z in from[2]..=to[2] {
                        let row = (y * nz + z) * nx;
                        (from[0]..=to[0]).for_each(|x| list((row + x) as usize));
                    }
                }
            }
            return;
        };
        let middle = from[k] + (to[k] - from[k]) / 2;
        let (mut lower, mut upper) = (to, from);
        lower[k] = middle;
        upper[k] = middle + 1;
        self.cone(cone, reach, (from, lower), list);
        self.cone(cone, reach, (upper, to), list);
    }
}

/// What the grids made so far found: the cells of each Spotlight, for as long
/// as the grid's cells stay where they are and the Spotlight as it is. A lamp
/// that moves has every light binned again; the cones are most of that work.
#[derive(Default)]
pub struct Memory {
    shape: Option<Shape>,
    cones: std::collections::HashMap<[u32; 14], (bool, Vec<u32>)>,
}

impl Memory {
    fn begin(&mut self, shape: &Shape) {
        if self.shape.as_ref() != Some(shape) {
            self.shape = Some(*shape);
            self.cones.clear();
        }
    }

    /// The cells `cone` may shine into, found now or known from before.
    fn cells(
        &mut self,
        shape: &Shape,
        cone: &Cone,
        reach: ([f32; 3], [f32; 3]),
        all: Cells,
    ) -> &[u32] {
        let c = cone;
        let mut key = [0; 14];
        let floats = (c.at.iter().chain(&c.way))
            .chain([&c.reach, &c.cos])
            .chain(reach.0.iter().chain(&reach.1));
        for (k, v) in key.iter_mut().zip(floats) {
            *k = v.to_bits();
        }
        let found = self.cones.entry(key).or_insert_with(|| {
            let mut cells = Vec::new();
            shape.cone(cone, reach, all, &mut |cell| cells.push(cell as u32));
            (true, cells)
        });
        found.0 = true;
        &found.1
    }

    /// Forget the Spotlights the grid just made had none of.
    fn end(&mut self) {
        self.cones.retain(|_, (used, _)| std::mem::take(used));
    }
}

impl LightGrid {
    /// Bin the first `MASK_LIGHTS` lights' reach.
    pub fn build(reach: &[Reach]) -> LightGrid {
        Self::build_as(reach, how(), None)
    }

    /// [`Self::build`] by one who makes grid after grid: a Spotlight that
    /// stands as it stood is not followed through the cells again.
    pub fn build_again(reach: &[Reach], memory: &mut Memory) -> LightGrid {
        let g = Self::build_as(reach, how(), Some(memory));
        memory.end();
        g
    }

    /// [`Self::build`], or one of the ways it is held against.
    fn build_as(reach: &[Reach], how: How, mut memory: Option<&mut Memory>) -> LightGrid {
        let old = how == How::Old;
        let (cells, layers) = if old { (32, 4) } else { (CELLS, LAYERS) };
        let reach = &reach[..reach.len().min(MASK_LIGHTS)];
        // The grid is over the lights of an ordinary reach: where the lights
        // are. With none of those, over them all.
        let bounds = |wide: bool| {
            let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
            for r in reach {
                if let Reach::Box(lo, hi) | Reach::Turned(lo, hi, _) | Reach::Cone(lo, hi, _) = r {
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
        if how == How::Dark {
            return g;
        }
        let shape = Shape {
            corner: g.corner,
            inv: [g.inv_size, g.inv_height, g.inv_size],
            cells: [n, l, n],
        };
        if let Some(memory) = memory.as_deref_mut() {
            memory.begin(&shape);
        }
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
                Reach::Box(lo, hi) | Reach::Turned(lo, hi, _) | Reach::Cone(lo, hi, _) => {
                    let (x0, x1) = span(lo[0], hi[0], g.corner[0], g.inv_size, n);
                    let (y0, y1) = span(lo[1], hi[1], g.corner[1], g.inv_height, l);
                    let (z0, z1) = span(lo[2], hi[2], g.corner[2], g.inv_size, n);
                    (x0, x1, y0, y1, z0, z1)
                }
            };
            let (word, bit) = (k >> 5, 1u32 << (k & 31));
            if let (Reach::Cone(lo, hi, cone), true, How::Now) = (r, boxed, how) {
                let mut list = |cell: usize| g.masks[cell][word] |= bit;
                // (The cells of the box round the cone, not round its ball.)
                let (lo, hi) = &cone.around(*lo, *hi);
                let (x0, x1) = span(lo[0], hi[0], g.corner[0], g.inv_size, n);
                let (y0, y1) = span(lo[1], hi[1], g.corner[1], g.inv_height, l);
                let (z0, z1) = span(lo[2], hi[2], g.corner[2], g.inv_size, n);
                let all = ([x0, y0, z0], [x1, y1, z1]);
                match memory.as_deref_mut() {
                    None => shape.cone(cone, (*lo, *hi), all, &mut list),
                    Some(memory) => {
                        let found = memory.cells(&shape, cone, (*lo, *hi), all);
                        found.iter().for_each(|&cell| list(cell as usize));
                    }
                }
                continue;
            }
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

    /// How many times a light is listed, over every cell.
    pub fn listed(&self) -> usize {
        let ones = |m: &[u32; WORDS]| m.iter().map(|w| w.count_ones() as usize).sum::<usize>();
        self.masks.iter().map(ones).sum()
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
        let was = LightGrid::build_as(&reach, How::Old, None);
        assert!((was.cells, was.layers) == (32, 4) && 1.0 / was.inv_size > 500.0);
        // With nothing but suns, the grid is over them, as it was.
        let suns = LightGrid::build(&reach[150..]);
        assert!(suns.corner[0] < -17000.0 && 1.0 / suns.inv_size > 300.0);
    }

    /// A Spotlight's row: from `at` along `way`, `angle` degrees across.
    fn spot(at: [f32; 3], r: f32, way: [f32; 3], angle: f32) -> [f32; 16] {
        let mut row = point(at, r);
        let long = way.iter().map(|v| v * v).sum::<f32>().sqrt();
        row[11] = ((angle / 2.0).to_radians().cos() + 2.0) / 4.0;
        for k in 0..3 {
            row[12 + k] = way[k] / long;
        }
        row
    }

    /// A Spotlight is listed wherever the shader finds it lit (`spot_lit`
    /// above zero, within its radius), in the grid and beyond it, and in far
    /// fewer cells than the ball round it.
    #[test]
    fn a_spotlight_is_listed_where_its_cone_goes() {
        let mut seed = 99u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        // Rooms' worth of lamps, which say how large the grid is ...
        let mut rows: Vec<[f32; 16]> = (0..60)
            .map(|_| {
                let at = [rnd() * 4000.0, rnd() * 600.0, rnd() * 4000.0];
                point(at, 150.0 + rnd() * 300.0)
            })
            .collect();
        // ... and Spotlights among them: narrow and wide, short and far past
        // the grid, along the axes and askew.
        let first = rows.len();
        let ways = [
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0],
            [0.6, -0.5, 0.3],
            [-1.0, 0.2, -1.0],
            [0.01, 1.0, 0.02],
        ];
        for (i, way) in ways.iter().enumerate() {
            for (angle, r) in [
                (4.0, 6000.0),
                (45.0, 5600.0),
                (90.0, 700.0),
                (169.0, 2500.0),
            ] {
                let at = [
                    500.0 + 600.0 * i as f32,
                    rnd() * 600.0,
                    3500.0 - 500.0 * i as f32,
                ];
                rows.push(spot(at, r, *way, angle));
            }
        }
        let reach: Vec<Reach> = rows.iter().map(reach_of).collect();
        assert!(reach[first..].iter().all(|r| matches!(r, Reach::Cone(..))));
        let g = LightGrid::build_as(&reach, How::Now, None);
        let round = LightGrid::build_as(&reach, How::Round, None);
        for (k, row) in rows.iter().enumerate().skip(first) {
            let (c, r) = ([row[0], row[1], row[2]], row[7]);
            let (edge, way) = (row[11] * 4.0 - 2.0, [row[12], row[13], row[14]]);
            let mut lit = 0;
            for i in 0..6000 {
                // All through its ball, and thick about its cone.
                let mut t = [rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0];
                if i % 2 == 0 {
                    let far = rnd();
                    t = [0, 1, 2].map(|a| (way[a] + t[a] * (1.0 - edge * edge).sqrt()) * far);
                }
                let p = [0, 1, 2].map(|a| c[a] + t[a] * r);
                // As the shader has it.
                let from = [0, 1, 2].map(|a| p[a] - c[a]);
                let d2: f32 = from.iter().map(|v| v * v).sum();
                let cos = (0..3).map(|a| from[a] * way[a]).sum::<f32>() / d2.sqrt().max(0.001);
                if d2 < r * r && cos > edge {
                    lit += 1;
                    let m = g.masks[g.cell_of(p)];
                    assert!(
                        m[k >> 5] & (1 << (k & 31)) != 0,
                        "spot {k} missing at {p:?}"
                    );
                }
            }
            assert!(lit > 200, "spot {k}: {lit} lit");
        }
        // No cell lists what the ball did not, and the narrow ones far fewer.
        for (a, b) in g.masks.iter().zip(&round.masks) {
            assert!((0..WORDS).all(|w| a[w] & !b[w] == 0));
        }
        let cells = |g: &LightGrid, k: usize| {
            let has = |m: &&[u32; WORDS]| m[k >> 5] & (1 << (k & 31)) != 0;
            g.masks.iter().filter(has).count()
        };
        for k in (first..rows.len()).step_by(4) {
            assert!(cells(&g, k) * 20 < cells(&round, k), "narrow {k}");
            assert!(
                cells(&g, k + 1) * 3 < cells(&round, k + 1),
                "45 degrees {k}"
            );
        }
        assert!(g.listed() * 2 < round.listed());
        // Made again with what the first found, and again with a lamp moved
        // and with the grid moved: each as a grid made from nothing.
        let mut memory = Memory::default();
        let mut moved = reach.clone();
        moved[first + 5] = reach_of(&spot([900.0, 80.0, 700.0], 3000.0, [0.3, -1.0, 0.1], 30.0));
        let mut wider = moved.clone();
        wider[0] = reach_of(&point([-900.0, 0.0, 5200.0], 300.0));
        for reach in [&reach, &reach, &moved, &moved, &wider, &reach] {
            let again = LightGrid::build_as(reach, How::Now, Some(&mut memory));
            memory.end();
            assert!(again == LightGrid::build_as(reach, How::Now, None));
            assert_eq!(memory.cones.len(), rows.len() - first);
        }
        // Nothing is listed where the lights are held not to count.
        assert_eq!(LightGrid::build_as(&reach, How::Dark, None).listed(), 0);
    }

    /// A cone wider than half of everything, a volume and a cookie keep their
    /// box.
    #[test]
    fn only_a_spotlights_cone_is_a_cone() {
        let down = [0.0, -1.0, 0.0];
        let mut row = spot([0.0; 3], 100.0, down, 45.0);
        assert!(matches!(reach_of(&row), Reach::Cone(..)));
        // (A code the shader reads as a wider cone than any Spotlight has.)
        row[11] = 0.5;
        assert!(matches!(reach_of(&row), Reach::Box(..)));
        for code in [0.0, 1.0, 3.5, -1.0, -2.0, f32::NAN] {
            row[11] = code;
            assert!(matches!(reach_of(&row), Reach::Box(..)), "{code}");
        }
        let mut turned = volume([0.0; 3], [50.0, 10.0, 20.0], 30.0);
        assert!(matches!(reach_of(&turned), Reach::Turned(..)));
        turned[11] = 0.0;
        assert!(matches!(reach_of(&turned), Reach::Box(..)));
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

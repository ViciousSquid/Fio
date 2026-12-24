//! A terrain's vertices, edges and faces, for the editor's Vertex, Edge and
//! Face modes (Rust-only): the points of a grid laid on the ground, what
//! joins two of them, and the squares between four. A terrain is one height
//! for each place, so they go up and down. What moves is the sculpt.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use super::sculpt::{tiles_of, Cells};
use super::{TerraceMode, Terrain};

/// Sculpt cells to a grid square's side, at most.
const MOST: i64 = 128;
/// The finest a chunk is drawn: squares to its side.
const FINEST: f64 = 48.0;

/// The grid parts are on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// The world distance between two vertices, and in sculpt cells.
    pub step: f64,
    cells: i64,
    /// The cell of its point (0, 0): where the terrain was moved to.
    origin: (i64, i64),
    /// Blocks: a face goes up by itself, its sides upright.
    upright: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Vertex,
    Edge { along_z: bool },
    Face,
}

/// One of them: the grid point it is at, or starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Part {
    pub kind: Kind,
    pub at: (i64, i64),
}

impl Part {
    /// The grid points it has: a face's go round it.
    pub fn points(self) -> Vec<(i64, i64)> {
        let (x, z) = self.at;
        match self.kind {
            Kind::Vertex => vec![(x, z)],
            Kind::Edge { along_z: false } => vec![(x, z), (x + 1, z)],
            Kind::Edge { along_z: true } => vec![(x, z), (x, z + 1)],
            Kind::Face => vec![(x, z), (x + 1, z), (x + 1, z + 1), (x, z + 1)],
        }
    }
}

impl Grid {
    /// `size`: the editor's grid. No finer than the ground is drawn, or
    /// than a block.
    pub fn new(t: &Terrain, size: f64) -> Grid {
        let res = t.sculpt_grid_resolution;
        let blocks = t.shape.mode == TerraceMode::Blocks;
        let block = t.shape.block_size * t.mesh_scale;
        let least = if blocks { block } else { t.chunk_size / FINEST };
        let cells = (size.max(least) / res).round().clamp(1.0, MOST as f64) as i64;
        let from = |offset: f64| ((offset / res).round() as i64).rem_euclid(cells);
        Grid {
            step: cells as f64 * res,
            cells,
            origin: (from(t.offset_x), from(t.offset_z)),
            upright: blocks && block >= 2.0 * res,
        }
    }

    /// Whether a face goes up by itself.
    pub fn upright(&self) -> bool {
        self.upright
    }

    /// The grid point nearest `(x, z)`, and the square it is in.
    pub fn nearest(&self, x: f64, z: f64) -> (i64, i64) {
        let (x, z) = self.squares(x, z);
        (x.round() as i64, z.round() as i64)
    }
    pub fn square(&self, x: f64, z: f64) -> (i64, i64) {
        let (x, z) = self.squares(x, z);
        (x.floor() as i64, z.floor() as i64)
    }
    fn squares(&self, x: f64, z: f64) -> (f64, f64) {
        let n = self.cells as f64;
        (
            x / self.step - self.origin.0 as f64 / n,
            z / self.step - self.origin.1 as f64 / n,
        )
    }
    fn cell(&self, (gx, gz): (i64, i64)) -> (i64, i64) {
        (
            gx * self.cells + self.origin.0,
            gz * self.cells + self.origin.1,
        )
    }
    /// Where a grid point is across the ground.
    pub fn place(&self, at: (i64, i64)) -> [f64; 2] {
        let (x, z) = self.cell(at);
        let res = self.step / self.cells as f64;
        [x as f64 * res, z as f64 * res]
    }

    /// Where a grid point is on the ground; none off the terrain.
    pub fn point(&self, t: &Terrain, at: (i64, i64)) -> Option<[f64; 3]> {
        let [x, z] = self.place(at);
        let r = t.rect();
        if x < r[0] || x > r[1] || z < r[2] || z > r[3] {
            return None;
        }
        // The far edges are the next terrain's.
        let near = |v: f64, lo: f64, hi: f64| v.clamp(lo, hi - 0.01);
        let on =
            |dx: f64, dz: f64| t.height_at_safe(near(x + dx, r[0], r[1]), near(z + dz, r[2], r[3]));
        // Where blocks meet, the top of the highest.
        let y = if self.upright {
            [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                .into_iter()
                .filter_map(|(a, b)| on(a, b))
                .reduce(f64::max)
        } else {
            on(0.0, 0.0)
        };
        Some([x, y?, z])
    }

    /// The middle of a part; none when some of it is off the terrain.
    pub fn middle(&self, t: &Terrain, p: Part) -> Option<[f64; 3]> {
        let pts: Vec<[f64; 3]> = p
            .points()
            .into_iter()
            .map(|q| self.point(t, q))
            .collect::<Option<_>>()?;
        let n = pts.len() as f64;
        let mut m: [f64; 3] = std::array::from_fn(|k| pts.iter().map(|q| q[k]).sum::<f64>() / n);
        if p.kind == Kind::Face {
            m[1] = t.height_at_safe(m[0], m[2])?;
        }
        Some(m)
    }

    /// The parts of `like`'s kind within `reach` squares of the square at
    /// `(x, z)` that lie wholly on the terrain.
    pub fn around(&self, t: &Terrain, kind: Kind, x: f64, z: f64, reach: i64) -> Vec<Part> {
        let (cx, cz) = self.square(x, z);
        let kinds: &[Kind] = match kind {
            Kind::Edge { .. } => &[Kind::Edge { along_z: false }, Kind::Edge { along_z: true }],
            Kind::Vertex => &[Kind::Vertex],
            Kind::Face => &[Kind::Face],
        };
        let r = t.rect();
        let on = |at: (i64, i64)| {
            let [x, z] = self.place(at);
            x >= r[0] && x <= r[1] && z >= r[2] && z <= r[3]
        };
        let mut out = Vec::new();
        for gx in cx - reach..=cx + reach + 1 {
            for gz in cz - reach..=cz + reach + 1 {
                out.extend(kinds.iter().map(|&kind| Part { kind, at: (gx, gz) }));
            }
        }
        out.retain(|p| p.points().into_iter().all(on));
        out
    }
}

/// Parts in hand.
pub struct Drag {
    /// How the ground was.
    before: Arc<Cells>,
    /// Each cell they move, and how much of the way it goes.
    share: Vec<((i64, i64), f64)>,
    /// What the drag reaches: the tiles, and the world rectangle.
    pub touched: BTreeSet<(i64, i64)>,
    pub rect: [f64; 4],
    /// How many world units one unit of sculpt is: the terrain's Scale and
    /// height gain multiply it.
    unit: f64,
}

impl Drag {
    pub fn new(t: &Terrain, grid: &Grid, parts: &[Part]) -> Drag {
        let n = grid.cells;
        let mut share: HashMap<(i64, i64), f64> = HashMap::new();
        if grid.upright && parts.iter().all(|p| p.kind == Kind::Face) {
            for p in parts {
                let (cx, cz) = grid.cell(p.at);
                for x in 0..=n {
                    for z in 0..=n {
                        share.insert((cx + x, cz + z), 1.0);
                    }
                }
            }
        } else {
            // Each point carries the ground a square round it, less and
            // less: between two that move it moves as they do.
            let points: BTreeSet<(i64, i64)> = parts.iter().flat_map(|p| p.points()).collect();
            for (cx, cz) in points.into_iter().map(|p| grid.cell(p)) {
                for x in 1 - n..n {
                    for z in 1 - n..n {
                        let by =
                            (1.0 - x.abs() as f64 / n as f64) * (1.0 - z.abs() as f64 / n as f64);
                        *share.entry((cx + x, cz + z)).or_insert(0.0) += by;
                    }
                }
            }
        }
        let mut share: Vec<_> = share.into_iter().map(|(k, v)| (k, v.min(1.0))).collect();
        share.sort_unstable_by_key(|s| s.0);
        let span = |f: fn(&(i64, i64)) -> i64| {
            let it = share.iter().map(|s| f(&s.0));
            [it.clone().min().unwrap_or(0), it.max().unwrap_or(0)]
        };
        let (x, z) = (span(|k| k.0), span(|k| k.1));
        let at = |v: i64| v as f64 * t.sculpt_grid_resolution;
        Drag {
            before: t.sculpt_cells().clone(),
            touched: share
                .iter()
                .flat_map(|s| tiles_of([s.0 .0, s.0 .0, s.0 .1, s.0 .1]))
                .collect(),
            rect: [at(x[0] - 1), at(x[1] + 1), at(z[0] - 1), at(z[1] + 1)],
            share,
            unit: Some(t.mesh_scale * t.height_gain)
                .filter(|k| k.is_finite() && k.abs() > 1e-9)
                .unwrap_or(1.0),
        }
    }

    /// The sculpt with them `by` world units higher than they were.
    pub fn raised(&self, by: f64) -> Cells {
        let by = by / self.unit;
        self.each(|was, share| was + by * share)
    }

    /// The sculpt gone from under them.
    pub fn cleared(&self) -> Cells {
        self.each(|was, share| was * (1.0 - share))
    }

    fn each(&self, f: impl Fn(f64, f64) -> f64) -> Cells {
        let mut cells = (*self.before).clone();
        for &(k, share) in &self.share {
            let v = f(cells.get(&k).copied().unwrap_or(0.0), share);
            if v.abs() < 1e-9 {
                cells.remove(&k);
            } else {
                cells.insert(k, v);
            }
        }
        cells
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(more: &str) -> Terrain {
        let doc = format!(
            r#"{{"enabled":true,"chunk_size":256,"mesh_scale":1,"min_chunk_x":-1,"max_chunk_x":0,"min_chunk_z":-1,"max_chunk_z":0,"custom_biome":{{"base_height":0,"height_scale":0,"mountains_enabled":false,"valleys_enabled":false,"plateaus_enabled":false}}{more}}}"#
        );
        Terrain::from_dict(fio_json::parse(&doc).unwrap().as_object().unwrap()).unwrap()
    }
    const BLOCKS: &str =
        r#","appearance":{"terrace_mode":"blocks","block_size":32,"terrace_step":4}"#;

    fn after(t: &Terrain, g: &Grid, parts: &[Part], by: f64) -> Terrain {
        t.with_cells(Drag::new(t, g, parts).raised(by))
    }

    #[test]
    fn a_vertex_an_edge_and_a_face_go_up() {
        let t = flat("");
        let g = Grid::new(&t, 64.0);
        assert_eq!((g.step, g.cells), (64.0, 16));
        let h = |t: &Terrain, x: f64, z: f64| t.height_at_safe(x, z).unwrap();
        let base = h(&t, 0.0, 0.0);
        let near = |t: &Terrain, x: f64, z: f64, up: f64| {
            let got = h(t, x, z) - base;
            assert!((got - up).abs() < 1e-3, "({x}, {z}): {got} for {up}");
        };
        let v = after(
            &t,
            &g,
            &[Part {
                kind: Kind::Vertex,
                at: (1, 1),
            }],
            40.0,
        );
        for (x, z, up) in [
            (64.0, 64.0, 40.0),
            (96.0, 64.0, 20.0),
            (128.0, 64.0, 0.0),
            (0.0, 64.0, 0.0),
        ] {
            near(&v, x, z, up);
        }
        let e = after(
            &t,
            &g,
            &[Part {
                kind: Kind::Edge { along_z: true },
                at: (0, 0),
            }],
            -40.0,
        );
        for (x, z, up) in [
            (0.0, 0.0, -40.0),
            (0.0, 32.0, -40.0),
            (0.0, 64.0, -40.0),
            (32.0, 32.0, -20.0),
            (64.0, 32.0, 0.0),
        ] {
            near(&e, x, z, up);
        }
        let face = Part {
            kind: Kind::Face,
            at: (0, 0),
        };
        let beside = Part {
            kind: Kind::Face,
            at: (1, 0),
        };
        let f = after(&t, &g, &[face, beside], 40.0);
        // Two side by side are one level top.
        for (x, z, up) in [
            (1.0, 1.0, 40.0),
            (64.0, 32.0, 40.0),
            (127.0, 63.0, 40.0),
            (160.0, 32.0, 20.0),
            (-64.0, 32.0, 0.0),
        ] {
            near(&f, x, z, up);
        }
        // Down again is as it was.
        assert!(Drag::new(&f, &g, &[face, beside]).raised(-40.0).is_empty());
        let c = f.with_cells(Drag::new(&f, &g, &[face, beside]).cleared());
        near(&c, 64.0, 32.0, 0.0);
        near(&c, 0.0, 0.0, 0.0);
    }

    #[test]
    fn a_block_goes_up_by_itself() {
        let t = flat(BLOCKS);
        // The finest grid there is: a block.
        let g = Grid::new(&t, 8.0);
        assert_eq!(g.step, 32.0);
        let was = t.height_at_safe(16.0, 16.0).unwrap();
        let up = after(
            &t,
            &g,
            &[Part {
                kind: Kind::Face,
                at: (0, 0),
            }],
            64.0,
        );
        assert_eq!(up.height_at_safe(16.0, 16.0).unwrap(), was + 64.0);
        assert_eq!(up.height_at_safe(1.0, 31.0).unwrap(), was + 64.0);
        for (x, z) in [
            (-1.0, 16.0),
            (33.0, 16.0),
            (16.0, -1.0),
            (16.0, 33.0),
            (33.0, 33.0),
        ] {
            assert_eq!(up.height_at_safe(x, z).unwrap(), was, "({x}, {z})");
        }
        assert_eq!(g.point(&up, (0, 0)).unwrap(), [0.0, was + 64.0, 0.0]);
    }

    #[test]
    fn the_grid_goes_with_a_moved_terrain() {
        let t = flat(&format!(r#"{BLOCKS},"offset_x":104,"offset_z":-40"#));
        let g = Grid::new(&t, 32.0);
        // A block's corner, and all of that block alone.
        assert_eq!(g.place((0, 0)), [8.0, 24.0]);
        assert_eq!(g.square(39.0, 25.0), (0, 0));
        assert_eq!(g.nearest(39.0, 25.0), (1, 0));
        let was = t.height_at_safe(20.0, 40.0).unwrap();
        let up = after(
            &t,
            &g,
            &[Part {
                kind: Kind::Face,
                at: (0, 0),
            }],
            64.0,
        );
        for (x, z, by) in [
            (9.0, 25.0, 64.0),
            (39.0, 55.0, 64.0),
            (7.0, 40.0, 0.0),
            (41.0, 40.0, 0.0),
            (20.0, 23.0, 0.0),
        ] {
            assert_eq!(up.height_at_safe(x, z).unwrap(), was + by, "({x}, {z})");
        }
    }

    #[test]
    fn parts_stay_on_the_terrain() {
        let t = flat("");
        let g = Grid::new(&t, 64.0);
        let n = |kind| g.around(&t, kind, 250.0, 250.0, 2).len();
        // Up to and along the edge at 256, none past it.
        assert_eq!(
            (
                n(Kind::Vertex),
                n(Kind::Edge { along_z: false }),
                n(Kind::Face)
            ),
            (16, 24, 9)
        );
        let last = Part {
            kind: Kind::Face,
            at: (3, 3),
        };
        assert!(g.middle(&t, last).is_some());
        assert!(g
            .middle(
                &t,
                Part {
                    kind: Kind::Face,
                    at: (4, 3)
                }
            )
            .is_none());
        // The drawn ground's own fineness is the least.
        assert!(Grid::new(&t, 1.0).step >= 256.0 / FINEST - 4.0);
    }
}

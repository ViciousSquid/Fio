//! What drawing a terrain needs beside its chunks (`Terrain.publish`'s
//! `skirt`, `weld` and `holes`, `_layer_height_range`, `_gradient_range`):
//! worked out once when the terrain changes, not once a frame.

use super::set::overlaps;
use super::{linspace48, TerraceMode, Terrain, TerrainSet};

/// `Terrain.SKIRT_MIN_DEPTH`, `SKIRT_DEPTH_SHARE`.
const SKIRT_MIN_DEPTH: f64 = 320.0;
const SKIRT_DEPTH_SHARE: f64 = 0.25;
/// `TerrainGL.SKIRT_MIN_BED`, `SKIRT_LEAN`.
const SKIRT_MIN_BED: f64 = 4.0;
pub const SKIRT_LEAN: f64 = 0.6;
/// `Terrain.LOD_RESOLUTIONS[0]`.
const FINEST: f64 = 48.0;

/// The strata walls at a terrain's edge (`_published_skirt`,
/// `TerrainGL.strata_levels`, `bed_thickness`, `soil_scale`).
#[derive(Clone, Debug, PartialEq)]
pub struct Skirt {
    /// The terrain's `(x0, x1, z0, z1)`.
    pub edge: [f64; 4],
    /// The walls' foot, and the terrain's lowest and highest ground.
    pub floor: f64,
    pub low: f64,
    pub high: f64,
    /// Tops of the crystalline basement and the metamorphic band.
    pub basement: f64,
    pub meta: f64,
    /// A sedimentary bed's mean thickness; how deep the soil runs.
    pub band: f64,
    pub soil: f64,
}

/// A welded neighbour's look, blended over this terrain near their join
/// (one entry of `_published_weld`).
#[derive(Clone, Debug, PartialEq)]
pub struct WeldLook {
    /// Which terrain of the set.
    pub terrain: usize,
    pub rect: [f64; 4],
    /// Its hole by this terrain, and this terrain's by it (Big World's
    /// fill).
    pub hole: Option<[f64; 4]>,
    pub own_hole: Option<[f64; 4]>,
    pub waves: [[f64; 4]; 3],
}

/// `_published_weld()`.
#[derive(Clone, Debug, PartialEq)]
pub struct WeldFrame {
    /// Half the blend's width, and how far past an edge it can reach.
    pub band: f64,
    pub reach: f64,
    pub waves: [[f64; 4]; 3],
    pub looks: Vec<WeldLook>,
}

/// One terrain's.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// `_layer_height_range()`: the ground's lowest and highest (welded:
    /// the group's).
    pub range: [f64; 2],
    /// Joined to a neighbour: `range` is its whole group's.
    pub welded: bool,
    pub skirt: Option<Skirt>,
    pub weld: Option<WeldFrame>,
    /// `_published_holes()`: how far in from its edge a hole is cut.
    pub hole_inset: f64,
    /// `_grass_active()`.
    pub grass: bool,
}

impl Terrain {
    /// Where other terrains stand in it (Big World's fill): `x0, x1, z0, z1`.
    pub fn holes(&self) -> &[[f64; 4]] {
        &self.holes
    }

    /// `own_height_range()`: the lowest and highest raw ground (no weld),
    /// on a 48 x 48 grid over the bounds the map gave it.
    pub fn own_range(&self) -> [f64; 2] {
        let r = self.authored_rect();
        let (xs, zs) = (linspace48(r[0], r[1]), linspace48(r[2], r[3]));
        let rows = fio_par::map(&xs, 8, |&x| {
            let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
            for &z in &zs {
                let (x, z) = (x as f32, z as f32);
                let h = self.cut_f32(x, z, self.surface_f32(x, z, true));
                lo = lo.min(h);
                hi = hi.max(h);
            }
            (lo, hi)
        });
        let (lo, hi) = rows
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |a, r| {
                (a.0.min(r.0), a.1.max(r.1))
            });
        let (lo, hi) = (lo as f64, hi as f64);
        [lo, if hi - lo < 1.0 { lo + 1.0 } else { hi }]
    }

    /// `(x0, x1, z0, z1)` of the bounds the map gave it, whatever Big
    /// World's fill made them (`terrain_set.authored_rect`).
    pub fn authored_rect(&self) -> [f64; 4] {
        let Some(b) = self.authored else {
            return self.rect();
        };
        let cs = self.chunk_size;
        [
            b[0] as f64 * cs + self.offset_x,
            (b[1] + 1) as f64 * cs + self.offset_x,
            b[2] as f64 * cs + self.offset_z,
            (b[3] + 1) as f64 * cs + self.offset_z,
        ]
    }

    fn skirt(&self, range: [f64; 2]) -> Option<Skirt> {
        let a = &self.look.appearance;
        let on = match self.shape.mode {
            TerraceMode::Blocks => a.strata_blocks,
            _ => a.strata,
        };
        if !on {
            return None;
        }
        let [low, high] = range;
        let floor = low - (SKIRT_MIN_DEPTH * self.mesh_scale).max(SKIRT_DEPTH_SHARE * (high - low));
        let depth = (low - floor).max(1.0);
        Some(Skirt {
            edge: self.rect(),
            floor,
            low,
            high,
            basement: floor + 0.30 * depth,
            meta: floor + 0.58 * depth,
            band: SKIRT_MIN_BED.max((high - floor) / a.strata_layers.max(1) as f64),
            soil: ((high - floor) / 1500.0).max(1.0),
        })
    }
}

impl TerrainSet {
    /// Every terrain's [`Frame`].
    pub fn frames(&self) -> Vec<Frame> {
        let own: Vec<[f64; 2]> = self.terrains.iter().map(Terrain::own_range).collect();
        self.terrains
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let Some(w) = &t.weld else {
                    return Frame {
                        range: own[i],
                        welded: false,
                        skirt: t.skirt(own[i]),
                        weld: None,
                        hole_inset: 0.5 * t.chunk_size / FINEST,
                        grass: t.look.grass.enabled,
                    };
                };
                let g = &w.group;
                // The group's range, so layers run on across a join.
                let range = g
                    .index
                    .iter()
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |r, &j| {
                        [r[0].min(own[j][0]), r[1].max(own[j][1])]
                    });
                let rect = t.rect();
                let reach = g.reach();
                let hole_by = |holes: &[[f64; 4]], r: [f64; 4]| {
                    holes.iter().copied().find(|&h| overlaps(h, r))
                };
                let looks: Vec<WeldLook> = g
                    .members
                    .iter()
                    .enumerate()
                    .filter(|&(m, _)| m != w.own)
                    .filter(|(_, m)| {
                        let o = m.rect();
                        o[0] - reach < rect[1]
                            && o[1] + reach > rect[0]
                            && o[2] - reach < rect[3]
                            && o[3] + reach > rect[2]
                    })
                    .map(|(j, m)| WeldLook {
                        terrain: g.index[j],
                        rect: m.rect(),
                        hole: hole_by(&m.holes, rect),
                        own_hole: hole_by(&t.holes, m.rect()),
                        waves: g.waves(j),
                    })
                    .collect();
                Frame {
                    range,
                    welded: true,
                    skirt: t.skirt(range),
                    weld: (!looks.is_empty()).then(|| WeldFrame {
                        band: g.band(),
                        reach,
                        waves: g.waves(w.own),
                        looks,
                    }),
                    hole_inset: 0.5 * t.chunk_size / FINEST,
                    grass: t.look.grass.enabled || super::grass::grows_over_join(g, w.own),
                }
            })
            .collect()
    }
}

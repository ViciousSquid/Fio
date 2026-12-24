//! The terrains in the 2D views (`View2D.draw_terrain`): from above, the
//! ground they cover with its chunks; from the front and the side, the
//! profile along their middle. Marks under the brushes (marks_gfx.rs),
//! made a view's width past its edges, and again
//! only when it moves out of that or a terrain changes.

use std::sync::Arc;

use fio_editor::ViewKind;
use fio_sim::terrain::{Terrain, TerrainSet};
use fio_world::World;

use crate::view_marks::{shape, Mark, DASH, VIEWS};

const fn brown(a: f32) -> [f32; 4] {
    [139.0 / 255.0, 90.0 / 255.0, 43.0 / 255.0, a / 255.0]
}
/// Python samples 64 heights across the view, a kink every 20 pixels; this
/// many are smooth.
const SAMPLES: usize = 512;
/// More chunks than this across is a terrain without an end.
const ENDLESS: i64 = 100_000;

/// What one view shows of the ground.
#[derive(Clone, Default)]
pub struct Ground {
    pub marks: Vec<Mark>,
    /// Moves when `marks` does.
    pub version: u64,
    /// From above, each terrain's label, its near corner and its far one.
    pub labels: Vec<([[f64; 2]; 2], &'static str)>,
    seen: Option<Seen>,
}

#[derive(Clone)]
struct Seen {
    stamp: u64,
    lo: [f64; 2],
    hi: [f64; 2],
}

impl Ground {
    /// Bring it up to date for a view of `kind` showing `lo..hi` at `zoom`;
    /// whether it changed.
    pub fn sync(&mut self, world: &World, held: &mut Held, kind: ViewKind, lo: [f64; 2], hi: [f64; 2], zoom: f64) -> bool {
        let stamp = world.terrain_stamp();
        if stamp == 0 {
            if self.seen.is_none() {
                return false;
            }
            *self = Ground { version: self.version + 1, ..Ground::default() };
            return true;
        }
        let covers = |s: &Seen| {
            s.stamp == stamp && (0..2).all(|k| s.lo[k] <= lo[k] && hi[k] <= s.hi[k] && s.hi[k] - s.lo[k] <= (hi[k] - lo[k]) * 6.0)
        };
        if self.seen.as_ref().is_some_and(covers) {
            return false;
        }
        let size = [hi[0] - lo[0], hi[1] - lo[1]];
        let (lo, hi) = ([lo[0] - size[0], lo[1] - size[1]], [hi[0] + size[0], hi[1] + size[1]]);
        self.seen = Some(Seen { stamp, lo, hi });
        self.marks.clear();
        self.labels.clear();
        for t in held.get(world, stamp).iter().flat_map(|s| &s.terrains).filter(|t| t.enabled) {
            if kind == ViewKind::Top {
                from_above(t, lo, hi, zoom, &mut self.marks, &mut self.labels);
            } else {
                profile(t, kind, lo, hi, &mut self.marks);
            }
        }
        self.version += 1;
        true
    }
}

/// The map's terrains, held between frames (`TerrainSet::shared` keeps a
/// set only while somebody has it).
#[derive(Default)]
pub struct Held {
    stamp: u64,
    set: Option<Arc<TerrainSet>>,
}

impl Held {
    fn get(&mut self, world: &World, stamp: u64) -> Option<Arc<TerrainSet>> {
        if self.stamp != stamp {
            *self = Held { stamp, set: TerrainSet::shared(world) };
        }
        self.set.clone()
    }
}

fn pen(t: &Terrain) -> (f32, u32) {
    if t.solid {
        (2.0, 0)
    } else {
        (1.0, DASH)
    }
}

fn from_above(t: &Terrain, lo: [f64; 2], hi: [f64; 2], zoom: f64, out: &mut Vec<Mark>, labels: &mut Vec<([[f64; 2]; 2], &'static str)>) {
    let [x0, x1, z0, z1] = t.rect();
    let (a, b) = ([x0.max(lo[0]), z0.max(lo[1])], [x1.min(hi[0]), z1.min(hi[1])]);
    if a[0] >= b[0] || a[1] >= b[1] {
        return;
    }
    let at = |x: f64, z: f64| [x as f32, 0.0, z as f32];
    let (w, dash) = pen(t);
    let fill = Mark {
        a: at((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0),
        b: at((b[0] - a[0]) / 2.0, (b[1] - a[1]) / 2.0),
        colour: brown(40.0),
        kind: shape::BOX | VIEWS[0],
        ..Mark::default()
    };
    out.push(fill);
    out.push(Mark { size: w, colour: brown(180.0), kind: shape::FRAME | dash | VIEWS[0], ..fill });
    let cs = t.chunk_size;
    if cs * zoom >= 4.0 {
        let mut line = |p: [f64; 2], q: [f64; 2]| {
            out.push(Mark { a: at(p[0], p[1]), b: at(q[0], q[1]), size: 1.0, colour: brown(60.0), kind: shape::LINE | VIEWS[0], ..Mark::default() });
        };
        // The borders between chunks in view, not the terrain's own edge.
        let inside = |offset: f64, lo: f64, hi: f64, min: i64, max: i64| {
            let (i0, i1) = (((lo - offset) / cs).floor() as i64, ((hi - offset) / cs).ceil() as i64);
            (i0.max(min + 1)..=i1.min(max)).map(move |i| i as f64 * cs + offset)
        };
        for x in inside(t.offset_x, a[0], b[0], t.min_chunk_x as i64, t.max_chunk_x as i64) {
            line([x, a[1]], [x, b[1]]);
        }
        for z in inside(t.offset_z, a[1], b[1], t.min_chunk_z as i64, t.max_chunk_z as i64) {
            line([a[0], z], [b[0], z]);
        }
    }
    let endless = t.max_chunk_x as i64 - t.min_chunk_x as i64 > ENDLESS;
    labels.push(([[x0, z0], [x1, z1]], if endless { "TERRAIN (∞)" } else { "TERRAIN" }));
}

fn profile(t: &Terrain, kind: ViewKind, lo: [f64; 2], hi: [f64; 2], out: &mut Vec<Mark>) {
    let [x0, x1, z0, z1] = t.rect();
    let front = kind == ViewKind::Front;
    let (across, middle) = if front { ([x0, x1], (z0 + z1) / 2.0) } else { ([z0, z1], (x0 + x1) / 2.0) };
    let (s0, s1) = (across[0].max(lo[0]), across[1].min(hi[0]));
    if s0 >= s1 {
        return;
    }
    let view = VIEWS[usize::from(!front) + 1];
    let at = |s: f64, y: f32| if front { [s as f32, y, 0.0] } else { [0.0, y, s as f32] };
    let height = |s: f64| if front { t.heights_f32(s as f32, middle as f32) } else { t.heights_f32(middle as f32, s as f32) };
    let points: Vec<[f32; 3]> = (0..=SAMPLES)
        .map(|i| {
            let s = s0 + (s1 - s0) * i as f64 / SAMPLES as f64;
            at(s, height(s))
        })
        .collect();
    let (w, dash) = pen(t);
    for p in points.windows(2) {
        out.push(Mark { a: p[0], b: p[1], extra: t.offset_y as f32, colour: brown(40.0), kind: shape::SLOPE | view, ..Mark::default() });
    }
    // A dash is longer than a piece of the line: every other few of them.
    for (i, p) in points.windows(2).enumerate() {
        if dash == 0 || i % 3 != 2 {
            out.push(Mark { a: p[0], b: p[1], size: w, colour: brown(180.0), kind: shape::LINE | view, ..Mark::default() });
        }
    }
}

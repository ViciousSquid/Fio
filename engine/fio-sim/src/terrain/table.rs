//! Which chunks of the map's terrains exist, at what detail, and what is
//! built of them: `engine/terrain_table.py`'s `TerrainTable` (residency,
//! streaming, the detail schedule, culling) and the half of
//! `Terrain.advance` that asks for builds.
//!
//! Nothing here builds on the caller's thread. [`Ground::advance`] says
//! what is due ([`Job`]s, nearest first); [`build`] makes it, on any
//! thread, from immutable data; [`Ground::store`] takes it in, unless the
//! chunk changed meanwhile. What a job makes depends on the job alone, so
//! neither the threads nor the order they finish in show.
//!
//! # Edits
//!
//! [`Ground::adopt`] compares the terrains it is handed with those it
//! holds and marks only what differs: a sculpted cell the chunks whose
//! samples can read it, a painted tile that tile, a look nothing but the
//! look (its colours are the shader's), bounds the chunks they add or drop.
//! The same terrains again -- Play starting, Play stopping -- mark nothing.

use std::collections::HashMap;
use std::sync::Arc;

use super::frame::Frame;
use super::grass::{self, Blade};
use super::look::{ColorMode, Rgb};
use super::mesh::{BlockVertex, Grid};
use super::paint::Paint;
use super::{TerraceMode, Terrain, TerrainSet};

/// `Terrain.NEAR_DETAIL_RADIUS`, `LOD_DISTANCES_SQ` (roots),
/// `LOD_RESOLUTIONS`, `LOD_HYSTERESIS_FRAMES`.
const NEAR_DETAIL_RADIUS: f64 = 4096.0;
const LOD_DISTANCES: [f64; 4] = [4608.0, 6144.0, 8192.0, 12288.0];
pub const LOD_RESOLUTIONS: [u32; 4] = [48, 32, 16, 8];
const LOD_HYSTERESIS_FRAMES: u32 = 10;
/// `Terrain.stream_evict_padding`.
const EVICT_PADDING: f64 = 512.0;
/// `TerrainTable.MAX_ENSURED_CHUNKS`.
const MAX_ENSURED_CHUNKS: i64 = 256 * 256;
/// Grass is grown this much before it can be drawn.
const GRASS_AHEAD: f64 = 256.0;

/// What a chunk has built. Each product has an id of its own, never used
/// again: a renderer uploads an id it has not seen and nothing else.
#[derive(Clone, Debug)]
pub struct Built<T> {
    pub id: u64,
    pub data: Arc<T>,
}

/// One chunk.
#[derive(Clone, Debug, Default)]
pub struct Chunk {
    /// When it was made (ties in the build queue go by it).
    order: u64,
    /// Its ground has changed `edits` times; built as of `built_at`.
    edits: u32,
    grass_edits: u32,
    /// Detail it is waiting to change to, and for how many frames.
    target: u32,
    held: u32,
    /// A build is out for it: (detail, `edits` then).
    asked: Option<(u32, u32)>,
    grass_asked: Option<u32>,
    built_at: Option<u32>,
    grass_at: Option<u32>,
    /// Its detail (`0` before the first build).
    pub res: u32,
    /// Lowest and highest ground drawn.
    pub low: f64,
    pub high: f64,
    pub grid: Option<Built<Grid>>,
    pub blocks: Option<Built<Vec<BlockVertex>>>,
    /// How many of its blocks' vertices, the last, are walls of strata.
    pub cliffs: u32,
    pub grass: Option<Built<Vec<Blade>>>,
}

impl Chunk {
    pub fn is_built(&self) -> bool {
        self.built_at.is_some()
    }

    /// Its ground, and its grass, are to be built (again).
    pub fn dirty(&self) -> [bool; 2] {
        [
            self.built_at != Some(self.edits),
            self.grass_at != Some(self.grass_edits),
        ]
    }

    /// When it was made, the detail it waits to change to and for how long
    /// (`order`, `target_res`, `stable`).
    pub fn waiting(&self) -> (u64, u32, u32) {
        (self.order, self.target, self.held)
    }
}

/// Chunks kept only near the camera (`Terrain.set_streaming`): the radius.
pub type Stream = Option<f64>;

/// Something to build: a chunk's ground at a detail, or its grass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Job {
    pub terrain: usize,
    pub coord: (i64, i64),
    pub what: What,
    edits: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Ground {
        res: u32,
    },
    /// Its grass.
    Grass,
}

/// What a [`Job`] made.
pub enum Product {
    Grid(Grid),
    /// A Blocks chunk: its columns, how many of their vertices are walls of
    /// strata, and its lowest and highest ground.
    Blocks(Vec<BlockVertex>, u32, [f64; 2]),
    Grass(Vec<Blade>),
}

/// The immutable data jobs are built from. Cheap to clone.
#[derive(Clone)]
pub struct Source {
    pub set: Arc<TerrainSet>,
    /// By terrain.
    pub frames: Arc<Vec<Frame>>,
    pub paint: Arc<Vec<Paint>>,
    /// Mean colours of the sand, grass, rock and snow textures.
    pub averages: Option<Arc<[Rgb; 4]>>,
    /// The textures' means are not known yet: grass that takes them waits,
    /// rather than be grown twice.
    awaited: bool,
}

impl Source {
    /// The terrains of `set` ready to draw.
    pub fn new(set: Arc<TerrainSet>, paint: Vec<Paint>, averages: Option<Arc<[Rgb; 4]>>) -> Source {
        let frames = Arc::new(set.frames());
        let mut src = Source {
            set,
            frames,
            paint: Arc::new(paint),
            awaited: averages.is_none(),
            averages,
        };
        src.awaited &= src.reads_averages();
        src
    }

    /// Whether some grass takes its colour from the ground's textures.
    fn reads_averages(&self) -> bool {
        let reads = |t: &Terrain| {
            t.look.textures_active() && t.look.appearance.color_mode == ColorMode::Natural
        };
        let grass = self.frames.iter().any(|f| f.grass);
        grass && self.set.terrains.iter().any(|t| t.enabled && reads(t))
    }

    /// Whether its grass waits for [`Ground::set_averages`].
    pub fn needs_averages(&self) -> bool {
        self.awaited
    }
}

/// Make what `job` asks for.
pub fn build(src: &Source, job: &Job) -> Product {
    let t = &src.set.terrains[job.terrain];
    let frame = &src.frames[job.terrain];
    match job.what {
        What::Ground { .. } if t.shape.mode == TerraceMode::Blocks => {
            let foot = frame.skirt.as_ref().map(|s| s.floor);
            let (mesh, cliffs) = t.block_mesh(job.coord, frame.range, foot);
            let y = mesh
                .iter()
                .fold([f64::INFINITY, f64::NEG_INFINITY], |y, v| {
                    [y[0].min(v[1] as f64), y[1].max(v[1] as f64)]
                });
            Product::Blocks(mesh, cliffs, if y[0] <= y[1] { y } else { [0.0; 2] })
        }
        What::Ground { res } => Product::Grid(t.grid(job.coord, res)),
        What::Grass => Product::Grass(t.grass_blades(
            job.coord,
            // No range of the chunk's own (Python's): untextured blades take
            // the ground's colour, and that is by the whole terrain's.
            [0.0; 2],
            &grass::Ground {
                frame,
                paint: &src.paint[job.terrain],
                averages: src.averages.as_deref(),
            },
        )),
    }
}

/// [`build`] of every job, on every core, in the jobs' order.
pub fn build_all(src: &Source, jobs: &[Job]) -> Vec<Product> {
    fio_par::map(jobs, 2, |j| build(src, j))
}

/// One terrain's chunks.
#[derive(Clone, Debug, Default)]
pub struct Table {
    pub chunks: HashMap<(i64, i64), Chunk>,
    next_order: u64,
}

/// What an edit left stale.
#[derive(Clone, Debug, PartialEq)]
enum Dirty {
    None,
    /// World rectangles `(x0, x1, z0, z1)` whose heights moved.
    Rects(Vec<[f64; 4]>),
    All,
}

/// The map's terrains as they are drawn.
#[derive(Default)]
pub struct Ground {
    source: Option<Source>,
    pub tables: Vec<Table>,
    next_id: u64,
    /// Moves whenever what would be drawn does.
    pub version: u64,
    /// By how much nearer the ground gets coarser than it is made to: 0.5 at
    /// half the distance, under 0 farther off.
    pub less_detail: f64,
}

impl Ground {
    pub fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    /// The ground's textures have been read: the grass that waits for their
    /// colours grows.
    pub fn set_averages(&mut self, averages: Arc<[Rgb; 4]>) {
        if let Some(s) = &mut self.source {
            s.averages = Some(averages);
            s.awaited = false;
        }
    }

    /// They cannot be read: the grass takes the biome's colours.
    pub fn without_averages(&mut self) {
        if let Some(s) = &mut self.source {
            s.awaited = false;
        }
    }

    /// Draw `next` from now on, keeping every chunk that is still right.
    pub fn adopt(&mut self, next: Option<Source>) {
        self.version += 1;
        let Some(new) = next else {
            self.source = None;
            self.tables.clear();
            return;
        };
        let old = self.source.take();
        // A terrain keeps its chunks by its id, wherever it stands in the
        // map's list.
        let mut held: Vec<Option<Table>> = std::mem::take(&mut self.tables)
            .into_iter()
            .map(Some)
            .collect();
        for (i, t) in new.set.terrains.iter().enumerate() {
            let before = old.as_ref().and_then(|o| {
                let k = o.set.terrains.iter().position(|b| b.id == t.id)?;
                Some((o, k, held.get_mut(k)?.take()?))
            });
            let Some((o, k, mut table)) = before else {
                self.tables.push(Table::default());
                continue;
            };
            let b = &o.set.terrains[k];
            if t.chunk_size != b.chunk_size || t.offset_x != b.offset_x || t.offset_z != b.offset_z
            {
                // `prune_stale_geometry`.
                table.chunks.clear();
            }
            let ground = changed(b, t);
            table.mark(&ground, t);
            // Grass reads more than the heights.
            let (fo, fnew) = (&o.frames[k], &new.frames[i]);
            let grass_all = grass_look_changed(b, t, fo, fnew)
                || o.averages != new.averages
                || o.frames[k].grass != new.frames[i].grass;
            if grass_all {
                for c in table.chunks.values_mut() {
                    c.grass_edits += 1;
                }
            } else {
                table.mark_painted(&o.paint[k], &new.paint[i]);
            }
            // The Blocks look's colours are in its mesh.
            if t.shape.mode == TerraceMode::Blocks
                && (fo.range != fnew.range
                    || b.look.gradient != t.look.gradient
                    || b.look.flat_mode != t.look.flat_mode
                    || b.look.appearance.skirt != t.look.appearance.skirt
                    || fo.skirt.as_ref().map(|s| s.floor) != fnew.skirt.as_ref().map(|s| s.floor)
                    || b.rect() != t.rect())
            {
                table.mark(&Dirty::All, t);
            }
            table
                .chunks
                .retain(|&c, _| in_bounds(t, c) && !t.hole_chunk(c));
            self.tables.push(table);
        }
        self.source = Some(new);
    }

    /// Every chunk is to be built again.
    pub fn rebuild(&mut self) {
        let Some(src) = &self.source else {
            return;
        };
        for (t, table) in src.set.terrains.iter().zip(&mut self.tables) {
            table.mark(&Dirty::All, t);
        }
    }

    /// The terrains while one of them is sculpted or painted: what is drawn
    /// as it was (the ranges the look is spread over with it), but for the
    /// ground inside `rects` and the grass on the painted tiles that
    /// changed. A stroke costs what it touches, whatever the map's size.
    pub fn retouch(&mut self, set: Arc<TerrainSet>, paint: Option<Vec<Paint>>, rects: &[[f64; 4]]) {
        let Some(src) = &mut self.source else {
            return;
        };
        if set.terrains.len() != src.set.terrains.len() {
            return;
        }
        self.version += 1;
        let paint = paint.map_or_else(|| src.paint.clone(), Arc::new);
        let dirty = match rects {
            [] => Dirty::None,
            r => Dirty::Rects(r.to_vec()),
        };
        for (i, (t, table)) in set.terrains.iter().zip(&mut self.tables).enumerate() {
            table.mark(&dirty, t);
            if !Arc::ptr_eq(&paint, &src.paint) {
                table.mark_painted(&src.paint[i], &paint[i]);
            }
        }
        src.set = set;
        src.paint = paint;
    }

    /// Bring the chunks up to date for a camera at `(x, z)`: which exist
    /// (`stream`: only those near it), at what detail, and what is due, the
    /// most urgent first. `planes`: what the camera sees, which only orders
    /// the work. Call it once a frame.
    pub fn advance(
        &mut self,
        cam: [f64; 2],
        stream: Stream,
        planes: Option<&[[f64; 4]; 6]>,
    ) -> Vec<Job> {
        let Some(src) = &self.source else {
            return Vec::new();
        };
        let mut due: Vec<(DueKey, Job)> = Vec::new();
        let detail = (1.0 - self.less_detail).max(0.0);
        for (i, (t, table)) in src.set.terrains.iter().zip(&mut self.tables).enumerate() {
            if !t.enabled {
                if !table.chunks.is_empty() {
                    table.chunks.clear();
                    self.version += 1;
                }
                continue;
            }
            if table.reside(t, cam, stream) {
                self.version += 1;
            }
            let near = match stream {
                Some(r) if r > 0.0 => (NEAR_DETAIL_RADIUS * detail).min(r),
                _ => NEAR_DETAIL_RADIUS * detail,
            };
            table.schedule(
                i,
                t,
                &src.frames[i],
                !src.awaited,
                cam,
                [near, detail],
                planes,
                &mut due,
            );
        }
        due.sort_by(|a, b| a.0.total_cmp(&b.0));
        due.into_iter().map(|d| d.1).collect()
    }

    /// Whether anything is asked for and not yet built.
    pub fn building(&self) -> bool {
        self.tables.iter().any(|t| {
            t.chunks
                .values()
                .any(|c| c.asked.is_some() || c.grass_asked.is_some())
        })
    }

    /// Whether a chunk waits out [`LOD_HYSTERESIS_FRAMES`]: another
    /// [`Ground::advance`] would do something with nothing moved.
    pub fn settling(&self) -> bool {
        self.tables
            .iter()
            .any(|t| t.chunks.values().any(|c| c.held > 0))
    }

    /// Take in what `job` made. Dropped when its chunk has gone, or its
    /// ground changed since: its new build is due already, and a chunk a
    /// step ahead of its neighbour would part from it (a seam). Grass only
    /// stands on the ground: a field newer than what grows there is shown
    /// until its own next comes, so that it follows a stroke.
    pub fn store(&mut self, job: &Job, made: Product) {
        let Some(chunk) = self
            .tables
            .get_mut(job.terrain)
            .and_then(|t| t.chunks.get_mut(&job.coord))
        else {
            return;
        };
        self.next_id += 1;
        let id = self.next_id;
        match (made, job.what) {
            (Product::Grass(blades), _) => {
                if chunk.grass_asked == Some(job.edits) {
                    chunk.grass_asked = None;
                } else if !newer(job.edits, chunk.grass_at, chunk.grass_edits) {
                    return;
                }
                chunk.grass_at = Some(job.edits);
                chunk.grass = Some(Built {
                    id,
                    data: Arc::new(blades),
                });
            }
            (ground, What::Ground { res }) => {
                if chunk.asked != Some((res, job.edits)) {
                    return;
                }
                chunk.asked = None;
                chunk.built_at = Some(job.edits);
                chunk.res = res;
                match ground {
                    Product::Grid(g) => {
                        (chunk.low, chunk.high) = (g.low as f64, g.high as f64);
                        chunk.blocks = None;
                        chunk.grid = Some(Built {
                            id,
                            data: Arc::new(g),
                        });
                    }
                    Product::Blocks(mesh, cliffs, [low, high]) => {
                        chunk.cliffs = cliffs;
                        (chunk.low, chunk.high) = (low, high);
                        chunk.grid = None;
                        chunk.blocks = Some(Built {
                            id,
                            data: Arc::new(mesh),
                        });
                    }
                    Product::Grass(_) => {}
                }
            }
            _ => return,
        }
        self.version += 1;
    }

    /// Forget what was asked for and never came (its worker was stopped).
    pub fn recall(&mut self) {
        for c in self.tables.iter_mut().flat_map(|t| t.chunks.values_mut()) {
            c.asked = None;
            c.grass_asked = None;
        }
    }
}

/// Whether grass of the chunk's edit `made` is worth showing where `held` is
/// shown and `now` is due.
fn newer(made: u32, held: Option<u32>, now: u32) -> bool {
    made < now && held.is_none_or(|h| h < made)
}

/// `schedule`'s `lexsort`: ground before grass, changed before new, seen
/// before unseen, nearest first, then as they were made.
type Rank = (bool, bool, bool);
#[derive(Clone, Copy)]
struct DueKey {
    rank: Rank,
    dist: f64,
    terrain: usize,
    order: u64,
}

impl DueKey {
    fn total_cmp(&self, o: &DueKey) -> std::cmp::Ordering {
        self.rank
            .cmp(&o.rank)
            .then(self.dist.total_cmp(&o.dist))
            .then((self.terrain, self.order).cmp(&(o.terrain, o.order)))
    }
}

fn in_bounds(t: &Terrain, (x, z): (i64, i64)) -> bool {
    (t.min_chunk_x..=t.max_chunk_x).contains(&x) && (t.min_chunk_z..=t.max_chunk_z).contains(&z)
}

/// Squared XZ distance from `(x, z)` to the nearest point of a square.
fn nearest_sq([x0, z0]: [f64; 2], size: f64, [x, z]: [f64; 2]) -> f64 {
    let dx = x.max(x0).min(x0 + size) - x;
    let dz = z.max(z0).min(z0 + size) - z;
    dx * dx + dz * dz
}

/// `TerrainTable.visible` for one chunk of ground from `low` to `high`
/// (`None`: not built, any height) whose low corner is `origin`.
pub fn visible(origin: [f64; 2], size: f64, y: Option<[f64; 2]>, planes: &[[f64; 4]; 6]) -> bool {
    let half = size / 2.0;
    let (cx, cz) = (origin[0] + half, origin[1] + half);
    let (cy, hy) = match y {
        Some([lo, hi]) => ((lo + hi) / 2.0, (hi - lo) / 2.0 + 10.0),
        None => (0.0, 1.0e6),
    };
    planes.iter().all(|&[a, b, c, d]| {
        let s = |n: f64, h: f64| if n >= 0.0 { h } else { -h };
        a * (cx + s(a, half)) + b * (cy + s(b, hy)) + c * (cz + s(c, half)) + d >= 0.0
    })
}

impl Table {
    fn ensure(&mut self, coord: (i64, i64)) -> bool {
        let mut made = false;
        let next = &mut self.next_order;
        self.chunks.entry(coord).or_insert_with(|| {
            made = true;
            *next += 1;
            Chunk {
                order: *next,
                ..Chunk::default()
            }
        });
        made
    }

    /// `TerrainTable.stream` or `ensure_bounds`. Whether anything went.
    fn reside(&mut self, t: &Terrain, cam: [f64; 2], stream: Stream) -> bool {
        let cs = t.chunk_size;
        let dist = |c: (i64, i64)| nearest_sq(t.chunk_origin(c), cs, cam);
        let Some(radius) = stream else {
            let (w, d) = (
                t.max_chunk_x - t.min_chunk_x + 1,
                t.max_chunk_z - t.min_chunk_z + 1,
            );
            let count = w.saturating_mul(d);
            // Bounds this wide are meant to be streamed.
            if count > MAX_ENSURED_CHUNKS || self.chunks.len() as i64 == count {
                return false;
            }
            for z in t.min_chunk_z..=t.max_chunk_z {
                for x in t.min_chunk_x..=t.max_chunk_x {
                    if !t.hole_chunk((x, z)) {
                        self.ensure((x, z));
                    }
                }
            }
            return false;
        };
        let (cx, cz) = ((cam[0] - t.offset_x) / cs, (cam[1] - t.offset_z) / cs);
        let (cx, cz) = (cx.floor() as i64, cz.floor() as i64);
        let reach = (radius / cs).ceil() as i64 + 1;
        for x in t.min_chunk_x.max(cx - reach)..=t.max_chunk_x.min(cx + reach) {
            for z in t.min_chunk_z.max(cz - reach)..=t.max_chunk_z.min(cz + reach) {
                if dist((x, z)) <= radius * radius && !t.hole_chunk((x, z)) {
                    self.ensure((x, z));
                }
            }
        }
        let before = self.chunks.len();
        let keep = (radius + EVICT_PADDING) * (radius + EVICT_PADDING);
        self.chunks.retain(|&c, _| dist(c) <= keep);
        self.chunks.len() != before
    }

    /// `TerrainTable.schedule`: each chunk's detail, and what is due.
    #[allow(clippy::too_many_arguments)]
    fn schedule(
        &mut self,
        terrain: usize,
        t: &Terrain,
        frame: &Frame,
        grass_ready: bool,
        cam: [f64; 2],
        [near, detail]: [f64; 2],
        planes: Option<&[[f64; 4]; 6]>,
        due: &mut Vec<(DueKey, Job)>,
    ) {
        let size = t.chunk_size;
        let blocks = t.shape.mode == TerraceMode::Blocks;
        let grass_reach = grass::MAX_DISTANCE + GRASS_AHEAD;
        for (&coord, c) in &mut self.chunks {
            let origin = t.chunk_origin(coord);
            let real = nearest_sq(origin, size, cam);
            // Along a join both sides are at the finest detail.
            let dist = if t.joined_edge(coord) { 0.0 } else { real };
            let prewarm = near + size;
            let protected = dist <= prewarm * prewarm;
            let target = if blocks || protected {
                LOD_RESOLUTIONS[0]
            } else {
                let band = LOD_DISTANCES.map(|d| d * detail);
                let band = band.iter().filter(|d| *d * *d <= dist).count();
                LOD_RESOLUTIONS[band.min(LOD_RESOLUTIONS.len() - 1)]
            };
            let dirty = c.built_at.is_some_and(|at| at != c.edits);
            let mut needs = dirty || c.built_at.is_none();
            if needs || c.res == target {
                c.held = 0;
            } else if protected || c.target != target {
                needs = protected;
                c.target = target;
                // One frame more than none: it is waiting from here on.
                c.held = u32::from(!protected);
            } else {
                c.held += 1;
                if c.held > LOD_HYSTERESIS_FRAMES {
                    c.held = 0;
                    needs = true;
                }
            }
            let grass_due = frame.grass
                && grass_ready
                && real <= grass_reach * grass_reach
                && c.built_at == Some(c.edits)
                && c.grass_at != Some(c.grass_edits);
            let (built, y, order) = (c.is_built(), [c.low, c.high], c.order);
            let key = |grass: bool| {
                let seen = planes.is_none_or(|p| visible(origin, size, built.then_some(y), p));
                DueKey {
                    rank: (grass, !dirty, !seen),
                    dist,
                    terrain,
                    order,
                }
            };
            if needs && c.asked != Some((target, c.edits)) {
                due.push((
                    key(false),
                    Job {
                        terrain,
                        coord,
                        what: What::Ground { res: target },
                        edits: c.edits,
                    },
                ));
                c.asked = Some((target, c.edits));
            }
            if grass_due && c.grass_asked != Some(c.grass_edits) {
                due.push((
                    key(true),
                    Job {
                        terrain,
                        coord,
                        what: What::Grass,
                        edits: c.grass_edits,
                    },
                ));
                c.grass_asked = Some(c.grass_edits);
            }
        }
    }

    /// Mark the grass of the chunks whose painted tiles differ.
    fn mark_painted(&mut self, before: &Paint, after: &Paint) {
        for (coord, c) in &mut self.chunks {
            // A blade may stand a tuft's radius over the edge.
            let near = |p: &Paint| {
                let mut found = Vec::new();
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(t) = p.tiles.get(&(coord.0 + dx, coord.1 + dz)) {
                            found.push((dx, dz, Arc::as_ptr(t)));
                        }
                    }
                }
                found
            };
            if near(before) != near(after) {
                c.grass_edits += 1;
            }
        }
    }

    /// Mark the chunks an edit left stale, their grass with them.
    fn mark(&mut self, dirty: &Dirty, t: &Terrain) {
        for (&coord, c) in &mut self.chunks {
            let hit = match dirty {
                Dirty::None => false,
                Dirty::All => true,
                Dirty::Rects(rects) => {
                    // The samples round the chunk's edge read past it, at
                    // the coarsest detail the furthest.
                    let step = t.chunk_size / LOD_RESOLUTIONS[LOD_RESOLUTIONS.len() - 1] as f64;
                    let pad = match t.shape.mode {
                        TerraceMode::Blocks => step.max(t.shape.block_size * t.mesh_scale * 2.0),
                        _ => step,
                    }
                    .max(4.0);
                    let [x, z] = t.chunk_origin(coord);
                    let (x0, x1) = (x - pad, x + t.chunk_size + pad);
                    let (z0, z1) = (z - pad, z + t.chunk_size + pad);
                    rects
                        .iter()
                        .any(|r| r[0] <= x1 && r[1] >= x0 && r[2] <= z1 && r[3] >= z0)
                }
            };
            if hit {
                c.edits += 1;
                c.grass_edits += 1;
            }
        }
    }
}

/// Whether a terrain's grass grows or is coloured differently, its heights
/// aside.
fn grass_look_changed(b: &Terrain, a: &Terrain, fb: &Frame, fa: &Frame) -> bool {
    let same = |b: &Terrain, a: &Terrain| {
        if Arc::ptr_eq(&b.look, &a.look) {
            return true;
        }
        let (x, y) = (&b.look, &a.look);
        let (gx, gy) = (&x.grass, &y.grass);
        x.layers == y.layers
            && x.gradient == y.gradient
            && x.textures_active() == y.textures_active()
            && x.flat_mode == y.flat_mode
            && x.appearance.color_mode == y.appearance.color_mode
            && x.appearance.palette == y.appearance.palette
            && x.appearance.band_height == y.appearance.band_height
            && x.appearance.layer_blend == y.appearance.layer_blend
            && x.appearance.slope_rock == y.appearance.slope_rock
            && gx.enabled == gy.enabled
            && gx.density == gy.density
            && gx.color_custom == gy.color_custom
            && gx.height_range == gy.height_range
    };
    if !same(b, a) || fb.range != fa.range {
        return true;
    }
    // Welded, a blade carries its neighbours' colour and height too.
    match (&b.weld, &a.weld) {
        (None, None) => false,
        (Some(x), Some(y)) if Arc::ptr_eq(&x.group, &y.group) => false,
        (Some(x), Some(y)) => {
            let (x, y) = (&x.group.members, &y.group.members);
            x.len() != y.len()
                || x.iter().zip(y).any(|(p, q)| {
                    let (gp, gq) = (&p.look.grass, &q.look.grass);
                    !same(p, q) || gp.color != gq.color || gp.height != gq.height
                })
        }
        _ => true,
    }
}

/// Where the ground of `a` differs from `b`'s, the same terrain before.
fn changed(b: &Terrain, a: &Terrain) -> Dirty {
    let own = own_changed(b, a);
    if own == Dirty::All {
        return own;
    }
    let mut rects = match own {
        Dirty::Rects(r) => r,
        _ => Vec::new(),
    };
    if b.holes != a.holes {
        // A hole welds the ground round it, both the old and the new.
        rects.extend(b.holes.iter().chain(&a.holes).copied());
    }
    // The surface a weld gives: from where each other member stands.
    let around = |t: &Terrain, i: usize| -> [f64; 4] {
        let Some(w) = &t.weld else { return [0.0; 4] };
        let (r, pad) = (w.group.members[i].rect(), w.group.reach());
        [r[0] - pad, r[1] + pad, r[2] - pad, r[3] + pad]
    };
    let others = |t: &Terrain| -> Vec<usize> {
        t.weld.as_ref().map_or_else(Vec::new, |w| {
            (0..w.group.members.len()).filter(|&i| i != w.own).collect()
        })
    };
    match (&b.weld, &a.weld) {
        (None, None) => {}
        (Some(x), Some(y)) if Arc::ptr_eq(&x.group, &y.group) => {}
        (Some(x), Some(y)) if x.group.same_shape(&y.group) && x.own == y.own => {
            for i in others(a) {
                match own_changed(&x.group.members[i], &y.group.members[i]) {
                    Dirty::None => {}
                    Dirty::Rects(r) => rects.extend(r),
                    Dirty::All => rects.push(around(a, i)),
                }
            }
        }
        _ => {
            rects.extend(others(b).into_iter().map(|i| around(b, i)));
            rects.extend(others(a).into_iter().map(|i| around(a, i)));
        }
    }
    if rects.is_empty() {
        Dirty::None
    } else {
        Dirty::Rects(rects)
    }
}

/// [`changed`], of the terrains' own surfaces, without weld or holes.
fn own_changed(b: &Terrain, a: &Terrain) -> Dirty {
    let same = b.seed == a.seed
        && b.biome == a.biome
        && b.chunk_size == a.chunk_size
        && b.mesh_scale == a.mesh_scale
        && (b.offset_x, b.offset_y, b.offset_z) == (a.offset_x, a.offset_y, a.offset_z)
        && b.height_rect == a.height_rect
        && (b.height_gain, b.height_bias) == (a.height_gain, a.height_bias)
        && b.shape == a.shape
        && b.csg_subtractions == a.csg_subtractions
        && b.sculpt_grid_resolution == a.sculpt_grid_resolution
        && match (&b.heightmap, &a.heightmap) {
            (None, None) => true,
            (Some(x), Some(y)) => {
                (Arc::ptr_eq(x, y) || x == y) && b.heightmap_rect() == a.heightmap_rect()
            }
            _ => false,
        };
    if !same {
        return Dirty::All;
    }
    if Arc::ptr_eq(&b.sculpt_offsets, &a.sculpt_offsets) {
        return Dirty::None;
    }
    // The cells that differ, gathered in tiles of 32 so that a brush
    // stroke is a few rectangles.
    let mut tiles: HashMap<(i64, i64), [i64; 4]> = HashMap::new();
    let mut hit = |(x, z): (i64, i64)| {
        let r = tiles.entry((x >> 5, z >> 5)).or_insert([x, x, z, z]);
        *r = [r[0].min(x), r[1].max(x), r[2].min(z), r[3].max(z)];
    };
    for (k, v) in b.sculpt_offsets.iter() {
        if a.sculpt_offsets.get(k) != Some(v) {
            hit(*k);
        }
    }
    for k in a.sculpt_offsets.keys() {
        if !b.sculpt_offsets.contains_key(k) {
            hit(*k);
        }
    }
    if tiles.is_empty() {
        return Dirty::None;
    }
    let res = a.sculpt_grid_resolution;
    let mut rects: Vec<[f64; 4]> = tiles
        .into_values()
        .map(|r| {
            // A cell reaches the samples a cell either side of it.
            let at = |v: i64| v as f64 * res;
            [at(r[0] - 1), at(r[1] + 1), at(r[2] - 1), at(r[3] + 1)]
        })
        .collect();
    rects.sort_by(|x, y| x[0].total_cmp(&y[0]).then(x[2].total_cmp(&y[2])));
    Dirty::Rects(rects)
}

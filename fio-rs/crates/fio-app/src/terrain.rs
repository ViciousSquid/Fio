//! The map's terrains as the 3D view draws them: which are there (the
//! editor's, Big World's fill applied; in Play the session's), their
//! chunks (`fio_sim::terrain::table`) built in the background, and the
//! ground's textures. The renderer's pass (`passes/terrain.rs`) uploads
//! what is new.
//!
//! Nothing here is made twice. The editor and Play hold the same parsed
//! terrains (`TerrainSet::shared`); a chunk is built again only when an
//! edit reaches it; F5 and Stop change nothing the view draws. The parsing
//! apart, the work is done off the UI thread: the painted tiles and the
//! terrains' ranges are prepared by a worker, and the chunks built on
//! every core of the background pool, the nearest in view first. A
//! scripted run ([`TerrainView::wait`]) builds where asked, so that every
//! run draws the same frames.

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

use fio_sim::streaming::Config;
use fio_sim::terrain::look::Rgb;
use fio_sim::terrain::paint::Paint;
use fio_sim::terrain::table::{build, build_all, Ground, Job, Product, Source, What};
use fio_sim::terrain::{kept, records, TerrainSet};
use fio_world::World;

use crate::textures::Textures;

/// The ground's textures, as faces name them, in the shader's order: sand,
/// grass, rock, snow (`TERRAIN_TEXTURE_FILES`).
pub const LAYERS: [&str; 4] = [
    "terrain/sand.jpg",
    "terrain/grass.jpg",
    "terrain/rock.jpg",
    "terrain/snow.jpg",
];
/// `BigWorldSession.INFINITE_HALF_EXTENT`.
const INFINITE: f64 = 1.0e7;

/// Chunks waiting to be built, for the worker.
#[derive(Default)]
struct Queue {
    jobs: VecDeque<(Source, Job)>,
    closed: bool,
}

/// The thread that hands chunks to the background pool, a few at a time so
/// that what turns urgent (the ground just sculpted) waits for no more than
/// those.
struct Worker {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    done: Mutex<Receiver<(Job, Product)>>,
}

impl Worker {
    fn new() -> Worker {
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let (tx, done) = channel();
        let own = queue.clone();
        std::thread::Builder::new()
            .name("fio-terrain".into())
            .spawn(move || run(&own, &tx))
            .expect("spawn the terrain builder");
        Worker {
            queue,
            done: Mutex::new(done),
        }
    }

    /// `jobs`, the most urgent first, before whatever still waits.
    fn push(&self, src: &Source, jobs: Vec<Job>) {
        let mut q = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
        if !q.jobs.is_empty() {
            // Ground that changed again (a stroke) is built once, as it is
            // now.
            let slot = |j: &Job| (j.terrain, j.coord, j.what == What::Grass);
            let due: HashSet<_> = jobs.iter().map(slot).collect();
            q.jobs.retain(|(_, j)| !due.contains(&slot(j)));
        }
        for j in jobs.into_iter().rev() {
            q.jobs.push_front((src.clone(), j));
        }
        self.queue.1.notify_one();
    }

    fn clear(&self) {
        self.queue
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .jobs
            .clear();
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let mut q = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
        q.jobs.clear();
        q.closed = true;
        self.queue.1.notify_one();
    }
}

fn run(queue: &(Mutex<Queue>, Condvar), tx: &Sender<(Job, Product)>) {
    let few = 4 * std::thread::available_parallelism().map_or(1, |n| n.get());
    loop {
        let batch: Vec<(Source, Job)> = {
            let mut q = queue.0.lock().unwrap_or_else(|e| e.into_inner());
            while q.jobs.is_empty() && !q.closed {
                q = queue.1.wait(q).unwrap_or_else(|e| e.into_inner());
            }
            if q.closed {
                return;
            }
            let n = q.jobs.len().min(few);
            q.jobs.drain(..n).collect()
        };
        fio_prof::scope!("terrain chunks");
        fio_par::background(|| {
            fio_par::map(&batch, 2, |(src, job)| {
                let _ = tx.send((*job, build(src, job)));
            })
        });
    }
}

/// What the terrains on screen were taken from.
#[derive(Clone, Copy, PartialEq)]
struct Fill {
    stamp: u64,
    extent: [f64; 4],
}

#[derive(Default)]
pub struct TerrainView {
    /// The chunks and what is built of them.
    pub ground: Ground,
    /// Left out by Filter > Terrain.
    pub hidden: bool,
    /// The terrains the Terrain Editor's W/F draws as lines, by their key
    /// (never saved, as Python's), and a count of its changes.
    pub lines: std::collections::BTreeSet<String>,
    pub lines_version: u64,
    /// Grass sways in view: every frame is another picture.
    pub animating: bool,
    /// How much of the grass's distance is left out (`Knob::Grass`): 0 none,
    /// 1 all of it.
    pub less_grass: f32,
    /// Build where asked (scripted runs: every run draws the same frames).
    pub wait: bool,
    /// The texture ids of [`LAYERS`], once a terrain wants them.
    pub layers: Option<[u32; 4]>,
    /// Chunks (ground and grass) built since the start.
    pub builds: u64,
    /// The set asked for last (drawn, or being prepared).
    set: Option<Arc<TerrainSet>>,
    /// Big World's fill over the editor's terrains, and what it was made of.
    filled: Option<(Fill, Arc<TerrainSet>)>,
    /// The map's own set while a fill of it is drawn (kept so that Play
    /// finds it parsed).
    parsed: Option<Arc<TerrainSet>>,
    /// The decoded paint and the terrain data it came from.
    paint: Option<(u64, Vec<Paint>)>,
    /// A stroke is shown that the map does not hold ([`TerrainView::touch`]).
    touched: bool,
    preparing: Option<Mutex<Receiver<(u64, Source)>>>,
    worker: Option<Worker>,
    /// The switch entity's configuration, read again when the scene moves.
    config: Option<(u64, Option<Config>)>,
}

/// Where the view is drawn from this frame.
#[derive(Clone, Copy)]
pub struct Eye {
    pub pos: [f64; 3],
    /// The way it looks: what is before it is built first.
    pub forward: [f64; 3],
}

impl TerrainView {
    /// Whether anything is still being made (the view is to be drawn again).
    pub fn loading(&self) -> bool {
        self.preparing.is_some() || self.ground.building() || self.ground.settling()
    }

    /// The chunks held now, of all the terrains (`streamed_chunks`).
    pub fn chunks(&self) -> usize {
        self.ground.tables.iter().map(|t| t.chunks.len()).sum()
    }

    /// Whether a terrain is on (`TerrainFrame.enabled`).
    pub fn enabled(&self) -> bool {
        self.ground
            .source()
            .is_some_and(|s| s.set.terrains.iter().any(|t| t.enabled))
    }

    /// Bring the terrains up to date: a few compares when nothing changed.
    /// `scene`: a number that moves with the map's objects; `bounds`: the
    /// drawn brushes'.
    pub fn sync(
        &mut self,
        world: &World,
        session: Option<&fio_sim::session::PlaySession>,
        eye: &Eye,
        scene: u64,
        bounds: ([f64; 3], [f64; 3]),
        textures: Option<&mut Textures>,
    ) {
        let (set, stream) = match session {
            Some(s) => {
                // As far as the world is live round a player: their overhead
                // screen may ask for less than the map does.
                let config = s.streaming.as_ref().map(|st| {
                    let live = (0..s.players.len()).map(|p| st.cells.radii(p).0);
                    Config {
                        activation_radius: live.fold(0.0, f64::max),
                        ..st.config
                    }
                });
                let set = s.terrain.clone();
                let stream = set.as_deref().and_then(|t| radius(config.as_ref()?, t));
                (set, stream)
            }
            None => self.editors(world, scene, bounds),
        };
        let same = match (&set, &self.set) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.set = set;
            self.prepare(world);
        }
        if self.set.is_none() {
            return;
        }
        self.receive();
        self.textures(textures);
        self.advance(eye, stream);
        self.animating = !self.hidden && self.less_grass < 1.0 && self.blades_near(eye.pos);
    }

    /// Whether grass that sways is near enough to be drawn.
    fn blades_near(&self, [x, _, z]: [f64; 3]) -> bool {
        let Some(src) = self.ground.source() else {
            return false;
        };
        let far = fio_sim::terrain::grass::MAX_DISTANCE * f64::from(1.0 - self.less_grass);
        fio_prof::tally::rows(self.chunks());
        src.set
            .terrains
            .iter()
            .zip(&self.ground.tables)
            .any(|(t, table)| {
                table.chunks.iter().any(|(&coord, c)| {
                    let grown = c.grass.as_ref().is_some_and(|g| !g.data.is_empty());
                    grown && {
                        let [x0, z0] = t.chunk_origin(coord);
                        let dx = (x0 - x).max(x - x0 - t.chunk_size).max(0.0);
                        let dz = (z0 - z).max(z - z0 - t.chunk_size).max(0.0);
                        dx * dx + dz * dz <= far * far
                    }
                })
            })
    }

    /// The editor's terrains: the map's, Big World's fill over them.
    fn editors(
        &mut self,
        world: &World,
        scene: u64,
        bounds: ([f64; 3], [f64; 3]),
    ) -> (Option<Arc<TerrainSet>>, Option<f64>) {
        let stamp = world.terrain_stamp();
        if stamp == 0 {
            return (None, None);
        }
        // The set is held by `self.set` or `self.filled`'s source: asking
        // the shared one again is a compare.
        let Some(set) = TerrainSet::shared(world) else {
            return (None, None);
        };
        if self.config.as_ref().map(|c| c.0) != Some(scene) {
            self.config = Some((scene, Config::of(world)));
        }
        // `sync_bigworld_terrain`: only the fill shows in the editor.
        let Some(config) = self
            .config
            .and_then(|c| c.1)
            .filter(|c| c.enabled && c.terrain_fill)
        else {
            (self.filled, self.parsed) = (None, None);
            return (Some(set), None);
        };
        let r = radius(&config, &set).unwrap_or(config.activation_radius);
        let extent = if config.terrain_infinite {
            [-INFINITE, -INFINITE, INFINITE, INFINITE]
        } else {
            match extent(world, bounds, r.max(512.0)) {
                Some(e) => e,
                None => return (Some(set), None),
            }
        };
        let fill = Fill { stamp, extent };
        match &self.filled {
            Some((f, t)) if *f == fill => (Some(t.clone()), Some(r)),
            _ => {
                let mut filled = (*set).clone();
                filled.fill_world(extent);
                let filled = Arc::new(filled);
                self.filled = Some((fill, filled.clone()));
                self.parsed = Some(set);
                (Some(filled), Some(r))
            }
        }
    }

    /// Ready the set asked for, off this thread.
    fn prepare(&mut self, world: &World) {
        self.preparing = None;
        let Some(set) = self.set.clone() else {
            self.stop_building();
            self.ground.adopt(None);
            return;
        };
        let stamp = world.terrain_stamp();
        let averages = self.ground.source().and_then(|s| s.averages.clone());
        // The paint of the same terrain data is what it was.
        let held = self.paint.as_ref().map(|p| p.1.clone());
        let fresh = self.paint.as_ref().is_some_and(|p| p.0 == stamp);
        let packed: Vec<fio_json::Map> = if fresh {
            Vec::new()
        } else {
            let keep = ["texture_paint", "texture_paint_resolution"];
            kept(&records(world))
                .iter()
                .map(|r| {
                    keep.iter()
                        .filter_map(|k| Some((k.to_string(), r.get(k)?.clone())))
                        .collect()
                })
                .collect()
        };
        let work = move || {
            let paint = match (held, fresh) {
                (Some(p), true) => p,
                (held, _) => packed
                    .iter()
                    .enumerate()
                    .map(|(i, r)| Paint::from_dict(r, held.as_ref().and_then(|h| h.get(i))))
                    .collect(),
            };
            (stamp, Source::new(set, paint, averages))
        };
        if self.wait {
            let (stamp, src) = work();
            self.adopt(stamp, src);
            return;
        }
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("fio-terrain-set".into())
            .spawn(move || {
                let _ = tx.send(fio_par::background(work));
            })
            .expect("spawn the terrain loader");
        self.preparing = Some(Mutex::new(rx));
    }

    fn adopt(&mut self, stamp: u64, src: Source) {
        self.paint = Some((stamp, src.paint.to_vec()));
        self.touched = false;
        self.stop_building();
        self.ground.adopt(Some(src));
    }

    /// Build every chunk again (the Terrain Editor's Regenerate).
    pub fn regenerate(&mut self) {
        self.ground.rebuild();
    }

    /// Ready to be painted and sculpted: what is drawn is the map as it is
    /// now. Waits for a set still being prepared (the stroke before this
    /// one's).
    pub fn settle(&mut self, world: &World) -> bool {
        if let Some(rx) = self.preparing.take() {
            let rx = rx.into_inner().unwrap_or_else(|e| e.into_inner());
            if let Ok((stamp, src)) = rx.recv() {
                self.adopt(stamp, src);
            }
        }
        let stamp = world.terrain_stamp();
        self.ground.source().is_some() && self.paint.as_ref().is_some_and(|p| p.0 == stamp)
    }

    /// The painted tiles on screen, a terrain each.
    pub fn painted(&self) -> &[Paint] {
        self.paint.as_ref().map_or(&[], |p| &p.1)
    }

    /// Show a stroke while it is made: the terrains as `set` has them, their
    /// ground inside `rects` moved, `paint` theirs. The map does not hold it
    /// yet: when it does ([`fio_world::World::terrain_stamp`] moves), it is
    /// read again, and what is already drawn is kept.
    pub fn touch(&mut self, set: Arc<TerrainSet>, paint: Option<Vec<Paint>>, rects: &[[f64; 4]]) {
        if let Some(p) = &paint {
            // Not the map's data: only tiles to keep.
            self.paint = Some((0, p.clone()));
        }
        self.touched = true;
        self.ground.retouch(set, paint, rects);
    }

    /// A stroke came to nothing: draw the map again.
    pub fn untouch(&mut self) {
        if std::mem::take(&mut self.touched) {
            self.set = None;
            if let Some(p) = &mut self.paint {
                p.0 = 0;
            }
        }
    }

    fn stop_building(&mut self) {
        if let Some(w) = &self.worker {
            w.clear();
        }
        self.ground.recall();
    }

    /// Take in what the workers made.
    fn receive(&mut self) {
        let ready = match &mut self.preparing {
            Some(rx) => match rx.get_mut().unwrap_or_else(|e| e.into_inner()).try_recv() {
                Ok(r) => Some(r),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.preparing = None;
                    None
                }
            },
            None => None,
        };
        if let Some((stamp, src)) = ready {
            self.preparing = None;
            self.adopt(stamp, src);
        }
        if let Some(w) = &mut self.worker {
            let done = w.done.get_mut().unwrap_or_else(|e| e.into_inner());
            while let Ok((job, made)) = done.try_recv() {
                self.builds += 1;
                self.ground.store(&job, made);
            }
        }
    }

    /// The ground's textures, once a terrain shows them; and their mean
    /// colours, which the grass on textured ground takes.
    fn textures(&mut self, textures: Option<&mut Textures>) {
        let Some(src) = self.ground.source() else {
            return;
        };
        let Some(t) = textures else { return };
        let wants = src
            .set
            .terrains
            .iter()
            .any(|t| t.enabled && t.look.textures_active());
        if wants && self.layers.is_none() {
            t.preload(LAYERS);
            if self.wait {
                t.wait();
            }
            self.layers =
                Some(LAYERS.map(|n| t.lookup(n).map_or(crate::textures::MISSING, |l| l.0)));
        }
        if src.averages.is_none() && src.needs_averages() {
            let Some(ids) = self.layers else { return };
            let means: Option<Vec<Rgb>> = ids.iter().map(|id| t.mean(*id)).collect();
            if let Some(m) = means.and_then(|m| <[Rgb; 4]>::try_from(m).ok()) {
                self.ground.set_averages(Arc::new(m));
            } else if !t.loading() {
                // One does not read: the grass takes the biome's colours.
                self.ground.without_averages();
            }
        }
    }

    fn advance(&mut self, eye: &Eye, stream: Option<f64>) {
        let at = [eye.pos[0], eye.pos[2]];
        fio_prof::tally::rows(self.chunks());
        let ([x, y, z], [a, b, c]) = (eye.pos, eye.forward);
        let ahead = [[a, b, c, -(a * x + b * y + c * z)]; 6];
        let planes = Some(&ahead);
        if !self.wait {
            let mut jobs = self.ground.advance(at, stream, planes);
            if self.touched {
                // The ground under the brush, all of it in this frame: it
                // follows the hand, and no chunk shows a move its neighbour
                // does not.
                let tables = &self.ground.tables;
                let (now, later): (Vec<Job>, Vec<Job>) = jobs.into_iter().partition(|j| {
                    let chunk = tables[j.terrain].chunks.get(&j.coord);
                    j.what != What::Grass && chunk.is_some_and(|c| c.is_built() && c.dirty()[0])
                });
                if let Some(src) = self.ground.source() {
                    fio_prof::scope!("terrain stroke");
                    let made = build_all(src, &now);
                    self.builds += now.len() as u64;
                    for (job, made) in now.iter().zip(made) {
                        self.ground.store(job, made);
                    }
                }
                jobs = later;
            }
            if let (false, Some(src)) = (jobs.is_empty(), self.ground.source()) {
                self.worker.get_or_insert_with(Worker::new).push(src, jobs);
            }
            return;
        }
        // Ground, then the grass on it.
        loop {
            let jobs = self.ground.advance(at, stream, planes);
            let Some(src) = self.ground.source().filter(|_| !jobs.is_empty()) else {
                return;
            };
            let made = build_all(src, &jobs);
            self.builds += jobs.len() as u64;
            for (job, made) in jobs.iter().zip(made) {
                self.ground.store(job, made);
            }
        }
    }
}

/// How far around the camera chunks are kept, when the map streams its
/// terrain (`_setup_terrain`, `_setup_terrain_stream`).
fn radius(c: &Config, set: &TerrainSet) -> Option<f64> {
    if !c.enabled || !(c.terrain_fill || c.terrain_stream) {
        return None;
    }
    if c.terrain_stream_radius > 0.0 {
        return Some(c.terrain_stream_radius);
    }
    let more = if c.terrain_fill {
        0.0
    } else {
        set.first()?.chunk_size
    };
    Some(c.activation_radius + more)
}

/// `_bigworld_world_extent(pad)`: the rectangle around every brush and
/// thing.
fn extent(world: &World, (lo, hi): ([f64; 3], [f64; 3]), pad: f64) -> Option<[f64; 4]> {
    let mut e = [lo[0], lo[2], hi[0], hi[2]];
    for r in 0..world.things.len() {
        let p = world.things.pos[r];
        e = [e[0].min(p.x), e[1].min(p.z), e[2].max(p.x), e[3].max(p.z)];
    }
    (e[0] <= e[2] && e[1] <= e[3]).then(|| [e[0] - pad, e[1] - pad, e[2] + pad, e[3] + pad])
}

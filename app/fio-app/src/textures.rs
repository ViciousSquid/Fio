//! Brush textures for the renderer: a face's texture name to a layer of a
//! texture array, decoded once per name per session.
//!
//! Textures are grouped by size: each goes into the array of its size class
//! ([`BUCKETS`], 64 to 2048 pixels square, the power of two nearest its
//! larger side), so a 1024 px texture keeps its detail and a 128 px one
//! costs a 128 px layer. Most shipped textures are already a power-of-two
//! square and are stored as they are. A texture keeps its own pixel size
//! for the UV maths (natural scale), so the square layer never moves its
//! placement. The world still draws in one call: the vertex carries the
//! texture id (bucket in the high bits, layer in the low 16) and the shader
//! picks the array.
//!
//! Names resolve as Python's `load_texture` does, under `assets/textures`
//! (loose files or `.fiopak` archives). A name that does not load is white,
//! as Python's 1 x 1 fallback.
//!
//! A map's textures load without making anyone wait
//! ([`Textures::preload`]): the files are read in turn, their headers parsed
//! on every core (a texture's pixel size is all its brushes' UVs need), and
//! each gets its texture id at once. Its pixels are decoded, scaled and
//! mip-mapped on the worker pool in the background; until the renderer has
//! uploaded them the id draws a question mark (`map`), so the map opens and
//! edits at once and its textures appear as they arrive. Scripted runs wait
//! for them ([`Textures::wait`]) so every run draws the same frame. Later
//! textures (an edit naming a new one) load on first use, at once.

use crate::monster_looks;
use crate::texture_budget::{trim, Budget, Places};
use std::collections::{BTreeSet, HashMap};

/// The size classes, in pixels (one texture array each).
pub const BUCKETS: [u32; 6] = [64, 128, 256, 512, 1024, 2048];
/// Layers a bucket may hold. (A graphics card that holds fewer has those
/// past its own limit a size smaller: [`Textures::hold_to`].)
pub const MAX_LAYERS: u32 = 2048;

/// The texture id of `layer` in `bucket`.
pub fn texture_id(bucket: usize, layer: u32) -> u32 {
    ((bucket as u32) << 16) | layer
}

/// How far a `w` x `h` picture is stretched to fill its square layer, as
/// [`texture_id`]'s top byte: sixteenths of a doubling, down (the picture
/// is wide) or, negative, across (it is tall); 0 for a square one. The
/// shaders pick the detail level by the picture's own texels with it
/// (`fit_grad` in gfx.rs), where the stretched side alone would blur the
/// other.
pub fn stretch_bits(w: u32, h: u32) -> u32 {
    let n = ((f64::from(w.max(1)) / f64::from(h.max(1))).log2() * 16.0)
        .round()
        .clamp(-127.0, 127.0);
    (n as i8 as u8 as u32) << 24
}

/// Mip levels of a `side` x `side` layer (down to 1 x 1).
pub fn mips_of(side: u32) -> u32 {
    32 - side.leading_zeros()
}

/// One decoded texture (where it is kept: [`Textures::places`]).
pub struct Layer {
    /// Each mip level's RGBA8 pixels, level 0 first (emptied once uploaded).
    pub mips: Vec<Vec<u8>>,
}

pub struct Textures {
    assets: fio_sim::assets::Assets,
    /// Texture name (as the face names it) -> texture id.
    by_name: HashMap<String, u32>,
    /// Project-relative image path (a sprite's) -> texture id, or None when
    /// it does not load.
    by_path: HashMap<String, Option<u32>>,
    /// Texture id -> source pixel size (`_texture_pixel_size`).
    sizes: Vec<(u32, u32)>,
    /// Texture id -> its pixels' mean colour, 0..1, once decoded.
    means: Vec<Option<[f64; 3]>>,
    /// Texture id -> whether its picture has holes ([`HOLE`]), once decoded.
    holes: Vec<Option<bool>>,
    /// Moves with every picture that comes ([`Textures::brush_holes`]).
    pub holes_version: u64,
    /// Texture id -> the layer drawn for it (`texture_id(bucket, layer)`):
    /// the question mark until its pixels are on the GPU. Meshes and sprites
    /// carry texture ids, so a texture arriving later changes one entry
    /// here, never a mesh.
    pub map: Vec<u32>,
    /// Bumped whenever `map` changes (the renderer rewrites its copy).
    pub map_version: u64,
    /// The bucket and the layer of each, by what they may take together: past
    /// it the largest are kept smaller, and the console says so.
    pub places: Places,
    /// What this machine can give ([`Textures::set_budget`]).
    pub budget: Budget,
    /// Advanced has drawn: its material maps have a share.
    with_maps: bool,
    /// What those take, and how many are kept smaller than they are.
    pub maps_use: (u64, usize),
    /// Every layer, in the order allocated (pixels may still be decoding).
    pub layers: Vec<Layer>,
    /// Layers whose pixels are ready to upload, with the texture id each
    /// stands for (the renderer drains this, uploads, then maps the id).
    pub ready: Vec<(usize, u32)>,
    /// Background decode batches not fully received yet.
    pending: Vec<Pending>,
    /// Pictures that have an id and may wait for their pixels
    /// ([`Textures::load_rest`]): what nobody sees when a map opens.
    waiting: Vec<Job>,
    /// While a map opens: the pictures of what is not shown yet wait
    /// ([`Textures::preload_some_now`]; whoever asks says which those are).
    pub shown_first: bool,
    /// Told as each picture comes, for a thread that has nothing else to do.
    pub wake: Option<std::sync::mpsc::Sender<()>>,
    /// Of those loading: how many were asked for, how many have come, and
    /// the last that came.
    asked: usize,
    come: usize,
    last: u32,
    /// Every brush texture loaded by name, `(texture id, asset path)`, in
    /// the order named; append-only (Advanced's material maps,
    /// `hd_material::Materials::sync`, resolve what is new).
    pub named: Vec<(u32, String)>,
    /// The images inside models that a model is drawn in, with their files
    /// (shared with the model); append-only (their maps are made from them).
    pub pictures: Vec<(u32, std::sync::Arc<[u8]>)>,
    /// The textures of models listed in either.
    of_models: BTreeSet<u32>,
    /// The textures painted while they are shown ([`Textures::canvas`]).
    canvases: Vec<u32>,
    /// Texture names whose file is not there, noted as each was looked for
    /// (with the path looked at): the console's Missing list drains it.
    pub missed: Vec<(String, String)>,
    /// The ones that scroll (`hd_material::sidecar_scroll`): how fast, and
    /// how far each has now ([`Textures::scrolled`]).
    speeds: Vec<[f64; 2]>,
    scrolled: Vec<(u32, [f32; 2])>,
    pub scrolls_version: u64,
    /// How many of `named` have been asked whether they do.
    scrolls_asked: usize,
    /// The animated ones (`gif_textures`).
    pub gifs: crate::gif_textures::GifTextures,
    /// Image paths (`resolve_path`) whose file is not there.
    absent: std::collections::HashSet<String>,
}

/// The white layer and texture id 0. Python draws a texture that does not
/// load white (its 1 x 1 fallback), and an untextured brush is its colour
/// on white.
pub const MISSING: u32 = 0;

/// What a new brush's faces are given: plain white, whatever the file of
/// that name shows (`resources.py::load_texture`).
const PLAIN: &str = "default.png";

/// Texture id 1: the question mark ([`QUESTION`]) drawn for a picture that
/// is still loading (owner). Python draws a sprite nowhere until then.
pub const LOADING: u32 = 1;

/// The icon of [`LOADING`]: `ui/controls/question.svg`, whose 64 pixel file
/// lacks the dot. (Nothing is drawn should it be missing.)
const QUESTION: &str = "assets/sprites/pickup.png";

/// The alpha under which a texel is a hole: the lit pass discards what is
/// under 0.1 (gfx.rs), of 255.
const HOLE: u8 = 26;

/// A picture's file, or the two that one is put together from
/// (`monster_looks`), read but not decoded.
enum File {
    Plain(Vec<u8>),
    Made {
        body: Vec<u8>,
        head: Option<(Vec<u8>, u32)>,
        marks: Option<u8>,
    },
}

impl File {
    /// The picture's size in pixels, by the headers.
    fn size(&self) -> Option<(u32, u32)> {
        match self {
            File::Plain(b) => image_size(b),
            File::Made { body, head, .. } => {
                let size = image_size(body)?;
                // (A head as tall as the body is the whole picture.)
                match head {
                    Some((h, _)) => image_size(h).map(|h| if h.1 == size.1 { h } else { size }),
                    None => Some(size),
                }
            }
        }
    }

    fn image(&self) -> Option<image::RgbaImage> {
        match self {
            File::Plain(b) => Some(fio_sim::pictures::load(b).ok()?.into_rgba8()),
            File::Made { body, head, marks } => {
                let head = head.as_ref().map(|(h, up)| (h.as_slice(), *up));
                monster_looks::compose(body, head, *marks)
            }
        }
    }

    fn is_gif(&self) -> bool {
        matches!(self, File::Plain(b) if crate::gif_textures::is_gif(b))
    }
}

/// A [`File`] whose archive members are not inflated yet.
enum Raw {
    Plain(fio_sim::assets::Deferred),
    Made {
        body: fio_sim::assets::Deferred,
        head: Option<(fio_sim::assets::Deferred, u32)>,
        marks: Option<u8>,
    },
}

impl Raw {
    fn finish(self) -> Option<File> {
        Some(match self {
            Raw::Plain(d) => File::Plain(d.finish()?),
            Raw::Made { body, head, marks } => File::Made {
                body: body.finish()?,
                head: head.and_then(|(h, up)| Some((h.finish()?, up))),
                marks,
            },
        })
    }
}

/// A decode to do: `(layer, id, file, its own bucket, the one it is kept in)`.
type Job = (usize, u32, File, usize, usize);

/// A decoded texture before it has a layer.
struct Decoded {
    bucket: usize,
    mips: Vec<Vec<u8>>,
    size: (u32, u32),
    mean: [f64; 3],
    /// Whether some of it is not there ([`HOLE`]).
    holes: bool,
}

/// Decodes running on the worker pool, reporting `(layer, id, pixels)`.
struct Pending {
    // In a Mutex only so `&Textures` can be shared (the brushes look ids
    // up on the pool); received through `&mut`, it is never locked.
    rx: std::sync::Mutex<std::sync::mpsc::Receiver<(usize, u32, Option<Decoded>)>>,
    left: usize,
    /// Set when the table is dropped (another project, the app closing):
    /// decodes not started yet are skipped.
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Textures {
    /// The project folder the textures are read from.
    pub fn root(&self) -> &std::path::Path {
        self.assets.root()
    }

    pub fn new(root: &std::path::Path) -> Textures {
        let mut t = Textures {
            assets: fio_sim::assets::Assets::new(root),
            by_name: HashMap::new(),
            by_path: HashMap::new(),
            sizes: Vec::new(),
            means: Vec::new(),
            holes: Vec::new(),
            holes_version: 0,
            map: Vec::new(),
            map_version: 0,
            places: Places::new(1, MAX_LAYERS),
            budget: Budget::default(),
            with_maps: false,
            maps_use: (0, 0),
            layers: Vec::new(),
            ready: Vec::new(),
            pending: Vec::new(),
            waiting: Vec::new(),
            shown_first: false,
            wake: None,
            asked: 0,
            come: 0,
            last: 0,
            named: Vec::new(),
            pictures: Vec::new(),
            of_models: BTreeSet::new(),
            canvases: Vec::new(),
            missed: Vec::new(),
            speeds: Vec::new(),
            scrolled: Vec::new(),
            scrolls_version: 0,
            scrolls_asked: 0,
            gifs: Default::default(),
            absent: Default::default(),
        };
        let side = BUCKETS[0];
        let white = Decoded {
            bucket: 0,
            mips: mip_chain(vec![255; (side * side * 4) as usize], side),
            mean: [1.0; 3],
            holes: false,
            size: crate::mapview::UNLOADED_SIZE,
        };
        let id = t.add_decoded(white, MISSING);
        debug_assert_eq!(id, MISSING);
        let icon = t
            .assets
            .bytes(QUESTION)
            .and_then(|b| decode(&File::Plain(b), 0, 0))
            .filter(|d| d.bucket == 0);
        let icon = icon.unwrap_or_else(|| Decoded {
            bucket: 0,
            mips: mip_chain(vec![0; (side * side * 4) as usize], side),
            mean: [0.0; 3],
            holes: true,
            size: crate::mapview::UNLOADED_SIZE,
        });
        let id = t.add_decoded(icon, MISSING);
        debug_assert_eq!(id, LOADING);
        // Its own layer at once: what is asked for before the renderer's
        // first upload waits as this, and was white boxes until it had come.
        t.map[LOADING as usize] = texture_id(0, LOADING);
        t.by_name.insert(PLAIN.to_string(), MISSING);
        t
    }

    /// `(texture id, source pixel size)` of texture `name`, loading it on
    /// first use (here, at once: an edit naming a new texture).
    pub fn resolve(&mut self, name: &str) -> (u32, (u32, u32)) {
        let id = match self.by_name.get(name) {
            Some(&id) => id,
            None => {
                let path = asset_path(name);
                let bytes = path.as_ref().and_then(|p| self.assets.bytes(p));
                if let (None, Some(p)) = (&bytes, &path) {
                    self.missed.push((name.to_string(), p.clone()));
                }
                let file = bytes.map(File::Plain);
                let decoded = file.as_ref().and_then(decode_whole);
                let id = match decoded {
                    Some(d) if !self.places.full(d.bucket) => self.add_decoded(d, LOADING),
                    _ => MISSING,
                };
                if let (true, Some(File::Plain(b))) = (id != MISSING, file) {
                    self.note_gif(id, self.layers.len() - 1, b);
                }
                self.by_name.insert(name.to_string(), id);
                if let (true, Some(p)) = (id != MISSING, path) {
                    self.named.push((id, p));
                }
                id
            }
        };
        (id, self.sizes[id as usize])
    }

    /// The texture of the image at project-relative `path` (a sprite's,
    /// `assets/sprites/light.png`), loading it on first use; None when it
    /// does not load (Python draws such a sprite nowhere, not white).
    pub fn resolve_path(&mut self, path: &str) -> Option<u32> {
        if let Some(&id) = self.by_path.get(path) {
            return id;
        }
        let file = self.deferred(path).and_then(Raw::finish);
        if file.is_none() {
            self.absent.insert(path.to_string());
        }
        let id = match file.and_then(|f| decode_whole(&f)) {
            Some(d) if !self.places.full(d.bucket) => Some(self.add_decoded(d, LOADING)),
            _ => None,
        };
        self.by_path.insert(path.to_string(), id);
        id
    }

    /// A model row's own `texture` (`_manual_model_texture_id`): one that is
    /// in no folder of the assets but is a project path
    /// (`assets/sprites/red_flag.png`) is that file; any other is a face's
    /// texture of that name.
    pub fn resolve_manual(&mut self, name: &str) -> u32 {
        let name = name.trim().trim_matches('"');
        let in_assets = ["textures", "models"]
            .iter()
            .filter_map(|folder| crate::model_obj::join_confined(&["assets", folder, name]))
            .any(|p| self.has(&p));
        if !in_assets {
            let path = crate::model_obj::project_path(name).filter(|p| self.has(p));
            if let Some((id, p)) = path.and_then(|p| Some((self.resolve_path(&p)?, p))) {
                self.note_model(id, &p, None);
                return id;
            }
        }
        self.resolve(name).0
    }

    /// A model is drawn in texture `id`, the image at `path` or, inside the
    /// model, `file`: Advanced looks for its material maps.
    pub fn note_model(&mut self, id: u32, path: &str, file: Option<&std::sync::Arc<[u8]>>) {
        if id <= LOADING || !self.of_models.insert(id) {
            return;
        }
        match file {
            Some(f) => self.pictures.push((id, f.clone())),
            None => self.named.push((id, path.to_string())),
        }
    }

    /// Whether the image at `path` was looked for and is not there (one that
    /// is there and does not decode is not missing).
    pub fn is_absent(&self, path: &str) -> bool {
        self.absent.contains(path)
    }

    /// `missing clear`: every name and path that was not there is looked for
    /// again when next asked for.
    pub fn forget_missing(&mut self) {
        self.by_name.retain(|n, id| *id != MISSING || n == PLAIN);
        self.by_path.retain(|_, id| id.is_some());
        self.missed.clear();
        self.absent.clear();
    }

    /// The files `gone` names are other files now (a game package's archive
    /// came or went), and what was missing may be there: read when next
    /// asked for.
    pub fn forget(&mut self, gone: impl Fn(&str) -> bool) {
        self.by_name
            .retain(|name, _| !asset_path(name).is_some_and(|p| gone(&p)));
        self.by_path.retain(|path, _| !gone(path));
        self.forget_missing();
    }

    /// A project file's bytes (loose or in a `.fiopak`): what the effect
    /// pass decodes its animations and sheets from.
    pub fn asset_bytes(&mut self, path: &str) -> Option<Vec<u8>> {
        self.assets.bytes(path)
    }

    /// Start loading every one of `names` not known yet, without waiting
    /// for their pixels. The files are read in turn and their headers
    /// parsed on every core, so each name has its texture id and pixel
    /// size (all the brushes' UVs need) when this returns; the pixels are
    /// decoded on the background pool and drawn as a question mark until they arrive
    /// ([`Textures::poll`]).
    pub fn preload<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        self.preload_some_now(names, |_| true);
    }

    /// [`Textures::preload`], the pixels of what is not wanted `now` left
    /// for [`Textures::load_rest`]. Ids are given in the same order whatever
    /// is wanted, so what each picture is given does not depend on it.
    pub fn preload_some_now<'a>(
        &mut self,
        names: impl IntoIterator<Item = &'a str>,
        now: impl Fn(&str) -> bool,
    ) {
        let (known, todo): (BTreeSet<&str>, BTreeSet<&str>) = names
            .into_iter()
            .partition(|n| self.by_name.contains_key(*n));
        self.load_now(
            known
                .into_iter()
                .filter(|n| now(n))
                .map(|n| self.by_name[n])
                .collect(),
        );
        if todo.is_empty() {
            return;
        }
        let todo: Vec<&str> = todo.into_iter().collect();
        let paths: Vec<Option<String>> = todo.iter().map(|n| asset_path(n)).collect();
        let raw = self.read(&paths);
        for ((name, path), read) in todo.iter().zip(&paths).zip(&raw) {
            if let (Some(p), None) = (path, read) {
                self.missed.push((name.to_string(), p.clone()));
            }
        }
        let ids = self.start_raw(raw, LOADING, |i| now(todo[i]));
        for ((name, id), path) in todo.into_iter().zip(ids).zip(paths) {
            self.by_name.insert(name.to_string(), id.unwrap_or(MISSING));
            if let (Some(id), Some(p)) = (id, path) {
                self.named.push((id, p));
            }
        }
    }

    /// Whether there is an image at `path` (asked without it counting as
    /// missing when there is none).
    pub fn has(&mut self, path: &str) -> bool {
        if self.by_path.contains_key(path) {
            return true;
        }
        if monster_looks::is_made(path) {
            return self.assets.exists(&monster_looks::parts(path).body);
        }
        self.assets.exists(path)
    }

    /// [`Textures::resolve_path`] for many images at once (a map's sprites):
    /// each gets its id now and draws nothing until its pixels arrive.
    pub fn preload_paths<'a>(&mut self, paths: impl IntoIterator<Item = &'a str>) {
        self.preload_paths_some_now(paths, |_| true);
    }

    /// As [`Textures::preload_some_now`].
    pub fn preload_paths_some_now<'a>(
        &mut self,
        paths: impl IntoIterator<Item = &'a str>,
        now: impl Fn(&str) -> bool,
    ) {
        let (known, todo): (BTreeSet<&str>, BTreeSet<&str>) = paths
            .into_iter()
            .partition(|p| self.by_path.contains_key(*p));
        self.load_now(
            known
                .into_iter()
                .filter(|p| now(p))
                .filter_map(|p| self.by_path[p])
                .collect(),
        );
        if todo.is_empty() {
            return;
        }
        let todo: Vec<&str> = todo.into_iter().collect();
        let paths: Vec<Option<String>> = todo.iter().map(|p| Some(p.to_string())).collect();
        let raw = self.read(&paths);
        for (path, read) in todo.iter().zip(&raw) {
            if read.is_none() {
                self.absent.insert(path.to_string());
            }
        }
        let ids = self.start_raw(raw, LOADING, |i| now(todo[i]));
        for (path, id) in todo.into_iter().zip(ids) {
            self.by_path.insert(path.to_string(), id);
        }
    }

    /// Read `paths` in turn (None: the file is not there), for
    /// [`Textures::start_raw`].
    fn read(&mut self, paths: &[Option<String>]) -> Vec<Option<Raw>> {
        paths
            .iter()
            .map(|p| p.as_deref().and_then(|p| self.deferred(p)))
            .collect()
    }

    fn deferred(&mut self, path: &str) -> Option<Raw> {
        if !monster_looks::is_made(path) {
            return self.assets.bytes_deferred(path).map(Raw::Plain);
        }
        let parts = monster_looks::parts(path);
        let body = self.assets.bytes_deferred(&parts.body)?;
        // A picture the other head does not change has none of its own.
        let head = parts.head.filter(|(p, _)| self.assets.exists(p));
        let head = head.and_then(|(p, up)| Some((self.assets.bytes_deferred(&p)?, up)));
        let marks = monster_looks::marks_of(path);
        Some(Raw::Made { body, head, marks })
    }

    /// [`Textures::preload_paths`] for images already in memory (a GLB's
    /// embedded ones), each under its own `key` (looked up as a path).
    pub fn preload_bytes(&mut self, items: Vec<(String, Vec<u8>)>) {
        let mut todo: Vec<(String, Vec<u8>)> = Vec::new();
        for (key, bytes) in items {
            if !self.by_path.contains_key(&key) && !todo.iter().any(|(k, _)| *k == key) {
                todo.push((key, bytes));
            }
        }
        if todo.is_empty() {
            return;
        }
        let (keys, raw): (Vec<String>, Vec<_>) = todo
            .into_iter()
            .map(|(k, b)| (k, Some(Raw::Plain(fio_sim::assets::Deferred::Ready(b)))))
            .unzip();
        let ids = self.start_raw(raw, LOADING, |_| true);
        for (key, id) in keys.into_iter().zip(ids) {
            self.by_path.insert(key, id);
        }
    }

    /// The picture at `path`, to be read and decoded wherever what this
    /// gives is called (a thread).
    pub fn picture(
        &mut self,
        path: &str,
    ) -> Option<impl FnOnce() -> Option<image::RgbaImage> + Send + 'static> {
        let raw = self.deferred(path)?;
        Some(move || raw.finish()?.image())
    }

    /// The `n`th texture that is painted while it is shown (`melting`), its
    /// pixels to come ([`Textures::paint`]). None: no room for it.
    pub fn canvas(&mut self, n: usize) -> Option<u32> {
        let side = crate::melting::SIDE;
        while self.canvases.len() <= n {
            let bucket = bucket_of(side, side);
            if self.places.full(bucket) {
                return None;
            }
            let (_, id) = self.allocate(bucket, (side, side), LOADING);
            self.settle();
            self.canvases.push(id);
        }
        Some(self.canvases[n])
    }

    /// `px` (RGBA, `melting::SIDE` square) is what canvas `id` shows now.
    pub fn paint(&mut self, id: u32, px: Vec<u8>) {
        // (A layer is made with each id, and only then.)
        let layer = id as usize;
        let mut mips = mip_chain(px, crate::melting::SIDE);
        trim(&mut mips, self.places.at(layer).bucket);
        self.layers[layer].mips = mips;
        if !self.ready.contains(&(layer, id)) {
            self.ready.push((layer, id));
        }
    }

    /// The texture preloaded under `key` ([`Textures::preload_bytes`]).
    pub fn lookup_path(&self, key: &str) -> Option<u32> {
        self.by_path.get(key).copied().flatten()
    }

    /// Parse the headers of files read ([`Textures::read`], not yet
    /// inflated) on every core, give each that reads an id (drawn as
    /// `placeholder` meanwhile) and decode them on the background pool, those
    /// that are wanted `now`. None: the file is missing, unreadable, or its
    /// bucket is full.
    fn start_raw(
        &mut self,
        raw: Vec<Option<Raw>>,
        placeholder: u32,
        now: impl Fn(usize) -> bool,
    ) -> Vec<Option<u32>> {
        // Inflate and read each header on every core: (file, pixel size).
        let headed = fio_par::map_owned(raw, 2, |r| {
            let file = r?.finish()?;
            let size = file.size()?;
            Some((file, size))
        });
        let mut asked: Vec<(bool, usize, u32, File, usize)> = Vec::new();
        let mut gifs: Vec<(usize, u32, Vec<u8>)> = Vec::new();
        let ids = headed
            .into_iter()
            .enumerate()
            .map(|(i, h)| {
                let (file, size) = h?;
                let bucket = bucket_of(size.0, size.1);
                if self.places.full(bucket) {
                    return None;
                }
                let (layer, id) = self.allocate(bucket, size, placeholder);
                match &file {
                    File::Plain(bytes) if file.is_gif() => gifs.push((layer, id, bytes.clone())),
                    _ => {}
                }
                asked.push((now(i), layer, id, file, bucket));
                Some(id)
            })
            .collect();
        // All of them have a place before any is decoded for it.
        self.settle();
        let mut jobs: Vec<Job> = Vec::new();
        for (now, layer, id, file, own) in asked {
            let to = if now { &mut jobs } else { &mut self.waiting };
            to.push((layer, id, file, own, self.places.at(layer).bucket));
        }
        self.start(jobs);
        for (layer, id, bytes) in gifs {
            self.note_gif(id, layer, bytes);
        }
        ids
    }

    /// Decode what was left waiting, now that nothing is waited for.
    pub fn load_rest(&mut self) {
        let jobs = std::mem::take(&mut self.waiting);
        self.start(jobs);
    }

    /// Decode those of `ids` that were left waiting: they are wanted now.
    fn load_now(&mut self, ids: std::collections::HashSet<u32>) {
        if !self.waiting.is_empty() && !ids.is_empty() {
            let (jobs, waiting) = std::mem::take(&mut self.waiting)
                .into_iter()
                .partition(|j| ids.contains(&j.1));
            self.waiting = waiting;
            self.start(jobs);
        }
    }

    /// Decode `jobs` on the background pool.
    fn start(&mut self, jobs: Vec<Job>) {
        if jobs.is_empty() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let left = jobs.len();
        if self.pending.is_empty() {
            (self.asked, self.come) = (0, 0);
        }
        self.asked += left;
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = cancel.clone();
        let wake = self.wake.clone();
        std::thread::Builder::new()
            .name("fio-textures".into())
            .spawn(move || {
                // On the background pool: the editor's own stages (brushes,
                // headers of the next map) never wait behind these.
                fio_par::background(|| {
                    fio_par::map_owned(jobs, 2, |(layer, id, file, own, bucket)| {
                        if stop.load(std::sync::atomic::Ordering::Relaxed) {
                            return;
                        }
                        let _ = tx.send((layer, id, decode(&file, own, bucket)));
                        if let Some(w) = &wake {
                            let _ = w.send(());
                        }
                    })
                });
            })
            .expect("spawn the texture loader");
        self.pending.push(Pending {
            rx: std::sync::Mutex::new(rx),
            left,
            cancel,
        });
    }

    /// Texture `id` was just given `layer`: if `bytes` are a GIF's, it plays.
    fn note_gif(&mut self, id: u32, layer: usize, bytes: Vec<u8>) {
        if crate::gif_textures::is_gif(&bytes) {
            let side = BUCKETS[self.places.at(layer).bucket];
            self.gifs.add(id, layer, side, std::sync::Arc::new(bytes));
        }
    }

    /// The textures that scroll, and by how much of the picture what is drawn
    /// of each is moved now.
    pub fn scrolled(&self) -> &[(u32, [f32; 2])] {
        &self.scrolled
    }

    /// Whether those named since the last call scroll: their sidecars say.
    fn ask_scrolls(&mut self) {
        for (id, path) in &self.named[self.scrolls_asked..] {
            let base = crate::hd_material::splitext(path).0;
            let sidecar = format!("{base}{}", crate::hd_material::SIDECAR_SUFFIX);
            if !self.assets.exists(&sidecar) {
                continue;
            }
            let bytes = self.assets.bytes(&sidecar);
            if let Some(s) = bytes.and_then(|b| crate::hd_material::sidecar_scroll(&b)) {
                self.speeds.push(s);
                self.scrolled.push((*id, [0.0; 2]));
            }
        }
        self.scrolls_asked = self.named.len();
    }

    /// Move those that scroll to where they are at `clock`.
    fn scroll(&mut self, clock: Option<f64>) {
        let t = clock.unwrap_or(0.0);
        let mut moved = false;
        for ((_, at), speed) in self.scrolled.iter_mut().zip(&self.speeds) {
            // (The picture goes on: what is read of it goes back. A whole
            // picture further is the same again, and stays exact.)
            let to = speed.map(|v| (-v * t).rem_euclid(1.0) as f32);
            moved |= *at != to;
            *at = to;
        }
        self.scrolls_version += u64::from(moved);
    }

    /// Show each animated texture's frame, and each that scrolls where it is,
    /// at `clock` seconds of unpaused Play; `None` (not playing): as authored.
    pub fn animate(&mut self, clock: Option<f64>) {
        self.ask_scrolls();
        self.scroll(clock);
        for (layer, id, mut mips) in self.gifs.animate(clock) {
            trim(&mut mips, self.places.at(layer).bucket);
            // Its still has to be uploaded first.
            self.layers[layer].mips = mips;
            if !self.ready.contains(&(layer, id)) {
                self.ready.push((layer, id));
            }
        }
    }

    /// The texture of a name already known (`resolve` without loading):
    /// what the brushes look up once [`Textures::preload`] has run.
    pub fn lookup(&self, name: &str) -> Option<(u32, (u32, u32))> {
        let id = *self.by_name.get(name)?;
        Some((id, self.sizes[id as usize]))
    }

    /// Take the background decodes that have finished (a few compares when
    /// none has). Returns whether any arrived.
    pub fn poll(&mut self) -> bool {
        let mut got = Vec::new();
        for p in &mut self.pending {
            let rx = p.rx.get_mut().unwrap_or_else(|e| e.into_inner());
            while p.left > 0 {
                match rx.try_recv() {
                    Ok(done) => {
                        p.left -= 1;
                        got.push(done);
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    // The loader ended without sending them all (a decode
                    // panicked): those stay question marks.
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => p.left = 0,
                }
            }
        }
        self.pending.retain(|p| p.left > 0);
        let any = !got.is_empty();
        for done in got {
            self.come += 1;
            self.last = done.1;
            self.receive(done);
        }
        any
    }

    /// Wait for every background decode (scripted runs, which must draw
    /// the same frame every time).
    pub fn wait(&mut self) {
        self.load_rest();
        let mut got = Vec::new();
        for p in &mut self.pending {
            let rx = p.rx.get_mut().unwrap_or_else(|e| e.into_inner());
            while p.left > 0 {
                match rx.recv() {
                    Ok(done) => {
                        p.left -= 1;
                        got.push(done);
                    }
                    Err(_) => p.left = 0,
                }
            }
        }
        self.pending.clear();
        for done in got {
            self.receive(done);
        }
    }

    /// Whether pixels are still decoding.
    pub fn loading(&self) -> bool {
        !self.pending.is_empty()
    }

    /// What is loading: how many have come, of how many, and the last one's
    /// file. None: nothing is.
    pub fn progress(&self) -> Option<(usize, usize, &str)> {
        let last = (self.come > 0).then_some(self.last);
        let named = self
            .by_name
            .iter()
            .find(|(_, id)| Some(**id) == last)
            .map(|(n, _)| n.as_str());
        let name = named.or_else(|| {
            self.by_path
                .iter()
                .find(|(_, id)| id.is_some() && **id == last)
                .map(|(p, _)| p.as_str())
        });
        self.loading()
            .then(|| (self.come, self.asked, name.unwrap_or_default()))
    }

    fn receive(&mut self, (layer, id, d): (usize, u32, Option<Decoded>)) {
        // A header that read but pixels that did not decode: it stays a question mark (and
        // its layer unused), as a texture that does not load.
        let bucket = self.places.at(layer).bucket;
        let Some(mut d) = d.filter(|d| d.bucket >= bucket) else {
            return;
        };
        // (It may have been given a smaller place meanwhile.)
        trim(&mut d.mips, bucket);
        self.told(id, d.mean, d.holes);
        self.layers[layer].mips = d.mips;
        self.ready.push((layer, id));
    }

    /// What the pixels of texture `id` say of it.
    fn told(&mut self, id: u32, mean: [f64; 3], holes: bool) {
        self.means[id as usize] = Some(mean);
        self.holes[id as usize] = Some(holes);
        self.holes_version += 1;
    }

    /// Whether the picture of texture `id` has holes, which a brush is not
    /// drawn in; None while it decodes, or when it does not.
    pub fn holes(&self, id: u32) -> Option<bool> {
        self.holes.get(id as usize).copied().flatten()
    }

    /// Whether the picture a face calls `name` has holes: it is looked at
    /// here if it was not yet.
    pub fn has_holes(&mut self, name: &str) -> bool {
        let known = self.lookup(name).and_then(|(id, _)| self.holes(id));
        known.unwrap_or_else(|| {
            let bytes = asset_path(name).and_then(|p| self.assets.bytes(&p));
            bytes.is_some_and(|b| sees_through(&b))
        })
    }

    /// Whether any texture of the brushes' has: another answer only when
    /// `holes_version` has moved.
    pub fn brush_holes(&self) -> bool {
        self.named
            .iter()
            .any(|(id, _)| self.holes(*id) == Some(true))
    }

    /// The source pixel size of texture `id`'s image.
    pub fn size_of(&self, id: u32) -> (u32, u32) {
        self.sizes.get(id as usize).copied().unwrap_or((1, 1))
    }

    /// The mean colour (0..1) of texture `id`'s pixels; None while they
    /// decode, or when they do not.
    pub fn mean(&self, id: u32) -> Option<[f64; 3]> {
        self.means.get(id as usize).copied().flatten()
    }

    /// [`Textures::mean`] of every texture, by id.
    pub fn means(&self) -> &[Option<[f64; 3]>] {
        &self.means
    }

    /// What this machine can give, once it is known, or when it is less than
    /// was thought. (More, once a texture has been made smaller, is for the
    /// next start.)
    pub fn set_budget(&mut self, budget: Budget) {
        self.budget = budget;
        self.share();
    }

    /// An array of this card's holds `most` pictures: those past that are kept
    /// a size smaller.
    pub fn hold_to(&mut self, most: u32) {
        if self.places.hold_to(most) {
            self.settle();
        }
    }

    /// Bytes: what the map's textures take, and Advanced's material maps. The
    /// one count of textures' memory, by the budget's places.
    pub fn held(&self) -> [u64; 2] {
        [self.places.held(), self.maps_use.0]
    }

    /// How many there are, and how many are kept smaller than they are.
    pub fn how_many(&self) -> (usize, usize) {
        // (Less the white and the question mark.)
        (self.places.len().saturating_sub(2), self.places.smaller())
    }

    /// Advanced draws: from now on its material maps have a share.
    pub fn share_with_maps(&mut self) {
        if !self.with_maps {
            self.with_maps = true;
            self.share();
        }
    }

    fn share(&mut self) {
        let most = self.budget.for_the_map(self.with_maps);
        self.places.allow(most, self.budget.smallest);
        self.settle();
    }

    /// The driver refused the room for `places`: less for all, and whether it
    /// is worth asking again.
    pub fn refused(&mut self) -> bool {
        let Some(most) = self.places.refused() else {
            return false;
        };
        self.lower_to(most);
        self.settle();
        true
    }

    /// The driver gives no more than `most` to the map's textures, or none
    /// to Advanced's maps past what makes `most` in all.
    pub fn lower_to(&mut self, most: u64) {
        self.budget.total = self.budget.total.min(most);
        self.budget.lowered = true;
        fio_sim::pictures::tell(
            "The graphics driver refused the memory for the textures: they are kept smaller".into(),
        );
    }

    /// Fit the textures in what they may take, those added last included:
    /// nothing when they do. Those on the GPU already are cut down there
    /// (`tex_arrays.rs`), the rest here.
    fn settle(&mut self) {
        let before = self.places.smaller();
        if !self.places.settle() {
            return;
        }
        for (layer, at) in self.layers.iter_mut().zip(self.places.all()) {
            trim(&mut layer.mips, at.bucket);
        }
        for gif in self.gifs.sides() {
            *gif.1 = BUCKETS[self.places.at(gif.0).bucket];
        }
        // (No news at the least there is, where that is Fio's own choice: Low.)
        let told = self.budget.by_hand || self.budget.total > crate::texture_budget::LEAST;
        if before == 0 && told {
            fio_sim::pictures::tell(format!(
                "The textures take the {} they may: the largest are shown smaller than they are (Settings > Advanced)",
                crate::texture_budget::size(self.places.most()),
            ));
        }
    }

    /// A texture id for a new layer of `bucket` (pixels to come), drawn as
    /// `placeholder`'s layer until they are uploaded. [`Textures::settle`] is
    /// to follow.
    fn allocate(&mut self, bucket: usize, size: (u32, u32), placeholder: u32) -> (usize, u32) {
        self.places.add(bucket);
        self.layers.push(Layer { mips: Vec::new() });
        let id = self.map.len() as u32;
        let shown = self
            .map
            .get(placeholder as usize)
            .copied()
            .unwrap_or(texture_id(0, 0));
        self.map.push(shown);
        self.means.push(None);
        self.holes.push(None);
        self.sizes.push(size);
        self.map_version += 1;
        (self.layers.len() - 1, id)
    }

    /// A texture id for pixels decoded already (ready to upload).
    fn add_decoded(&mut self, d: Decoded, until: u32) -> u32 {
        let (layer, id) = self.allocate(d.bucket, d.size, until);
        self.told(id, d.mean, d.holes);
        self.layers[layer].mips = d.mips;
        self.settle();
        trim(&mut self.layers[layer].mips, self.places.at(layer).bucket);
        self.ready.push((layer, id));
        id
    }

    /// The picture at `path`, drawn from this frame on whatever is still
    /// loading: one the background has not decoded yet is decoded here (a
    /// few milliseconds, once). For what must never be missing: the players.
    pub fn show_now(&mut self, path: &str) -> Option<u32> {
        let id = self.resolve_path(path)?;
        // (A layer is made with each id, and only then.)
        let layer = id as usize;
        if !self.is_shown(id) && !self.ready.contains(&(layer, id)) {
            let file = self.deferred(path).and_then(Raw::finish);
            self.receive((layer, id, file.and_then(|f| decode_whole(&f))));
        }
        Some(id)
    }

    /// Whether texture `id`'s own pixels are what is drawn for it.
    pub fn is_shown(&self, id: u32) -> bool {
        !matches!(id, MISSING | LOADING)
            && self.map[id as usize] != self.map[MISSING as usize]
            && self.map[id as usize] != self.map[LOADING as usize]
    }

    /// The renderer uploaded `layer` for texture `id`: draw it from now on.
    pub fn uploaded(&mut self, layer: usize, id: u32) {
        let at = self.places.at(layer);
        let (w, h) = self.sizes[id as usize];
        self.map[id as usize] = texture_id(at.bucket, at.index) | stretch_bits(w, h);
        self.map_version += 1;
    }
}

/// Whether an image has holes ([`Textures::holes`]).
pub fn sees_through(bytes: &[u8]) -> bool {
    // (A JPEG has none, and need not be decoded for that.)
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    image::load_from_memory(bytes).is_ok_and(|i| i.to_rgba8().pixels().any(|p| p.0[3] < HOLE))
}

/// An image's pixel size from its header, without decoding it.
pub(crate) fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

/// The bucket of a `w` x `h` texture: the power of two nearest its larger
/// side, within [`BUCKETS`].
pub fn bucket_of(w: u32, h: u32) -> usize {
    let side = w.max(h).max(1) as f64;
    let exp = side.log2().round() as i32;
    let first = BUCKETS[0].trailing_zeros() as i32;
    (exp - first).clamp(0, BUCKETS.len() as i32 - 1) as usize
}

/// [`decode`] at the picture's own size.
fn decode_whole(file: &File) -> Option<Decoded> {
    let (w, h) = file.size()?;
    let own = bucket_of(w, h);
    decode(file, own, own)
}

/// Decode one image into the square of its `own` bucket, with mips, less the
/// levels larger than the bucket it is `kept` in: the same pixels, whenever
/// it is made smaller.
fn decode(file: &File, own: usize, kept: usize) -> Option<Decoded> {
    let _large = match file {
        File::Plain(b) => fio_sim::pictures::one_at_a_time(&[b]),
        File::Made { .. } => None,
    };
    let img = file.image()?;
    let size = img.dimensions();
    let side = BUCKETS[own];
    let img = if size == (side, side) {
        img
    } else {
        crate::resample::resize(&img, side, side, crate::resample::Kernel::Triangle)
    };
    let holes = img.pixels().any(|p| p.0[3] < HOLE);
    let mut mips = mip_chain(img.into_raw(), side);
    unstretch(&mut mips, side, size);
    trim(&mut mips, kept);
    Some(Decoded {
        bucket: own.min(kept),
        mean: mean_of(&mips),
        holes,
        mips,
        size,
    })
}

/// The mean colour of a mip chain, off its largest level of at most 64
/// texels a side (`terrain_style.texture_average` scales to that).
fn mean_of(mips: &[Vec<u8>]) -> [f64; 3] {
    let level = mips.iter().find(|m| m.len() <= 64 * 64 * 4);
    let mut sum = [0u64; 3];
    let texels = level.map_or(&[][..], |m| m).chunks_exact(4);
    let n = texels.len().max(1) as f64;
    for t in texels {
        for c in 0..3 {
            sum[c] += t[c] as u64;
        }
    }
    sum.map(|s| s as f64 / n / 255.0)
}

/// `assets/textures/<name>` for a face's texture name (leading `/`, `./`,
/// `assets/` and `textures/` dropped, backslashes as slashes).
pub fn asset_path(name: &str) -> Option<String> {
    let mut n = name.replace('\\', "/");
    loop {
        let lower = n.to_lowercase();
        let Some(p) = ["/", "./", "assets/", "textures/"]
            .iter()
            .find(|p| lower.starts_with(**p))
        else {
            break;
        };
        n = n[p.len()..].to_string();
    }
    (!n.is_empty()).then(|| format!("assets/textures/{n}"))
}

/// Level 0 (`side` square) and each box-filtered half below it, down to
/// 1 x 1.
pub fn mip_chain(level0: Vec<u8>, side: u32) -> Vec<Vec<u8>> {
    let mut out = vec![level0];
    let mut side = side as usize;
    while side > 1 {
        let prev = out.last().unwrap();
        let half = side / 2;
        let mut next = vec![0u8; half * half * 4];
        for (y, row) in next.chunks_exact_mut(half * 4).enumerate() {
            let a = &prev[2 * y * side * 4..(2 * y + 1) * side * 4];
            let b = &prev[(2 * y + 1) * side * 4..(2 * y + 2) * side * 4];
            for (x, px) in row.chunks_exact_mut(4).enumerate() {
                let i = 2 * x * 4;
                for c in 0..4 {
                    let s = a[i + c] as u32
                        + a[i + 4 + c] as u32
                        + b[i + c] as u32
                        + b[i + 4 + c] as u32;
                    px[c] = ((s + 2) / 4) as u8;
                }
            }
        }
        out.push(next);
        side = half;
    }
    out
}

/// Give the smaller levels of a stretched picture's chain what the
/// picture's own would hold: along its stretched side a level's texel
/// covers `ratio` times less of the picture than a mip's should, so each is
/// averaged over that many (the texture repeats).
pub fn unstretch(mips: &mut [Vec<u8>], side: u32, size: (u32, u32)) {
    let (w, h) = (size.0.max(1), size.1.max(1));
    if w == h {
        return;
    }
    let ratio = f64::from(w.max(h)) / f64::from(w.min(h));
    for (k, level) in mips.iter_mut().enumerate().skip(1) {
        let n = (side >> k).max(1) as usize;
        // Half the reach past the texel's own middle.
        let reach = ((ratio.min(n as f64) - 1.0) * 0.5) as f32;
        let whole = reach.floor() as usize;
        let part = reach - whole as f32;
        if reach <= 0.0 {
            continue;
        }
        let (step, line) = if w > h { (n * 4, 4) } else { (4, n * 4) };
        let mut own = vec![0f32; n];
        for l in 0..n {
            for c in 0..4 {
                let at = |i: usize| l * line + i * step + c;
                for (i, o) in own.iter_mut().enumerate() {
                    *o = f32::from(level[at(i)]);
                }
                let near = |i: isize| own[i.rem_euclid(n as isize) as usize];
                let r = whole as isize;
                let mut sum: f32 = (-r..=r).map(near).sum();
                for i in 0..n as isize {
                    let v =
                        (sum + part * (near(i - r - 1) + near(i + r + 1))) / (2.0 * reach + 1.0);
                    level[at(i as usize)] = (v + 0.5) as u8;
                    sum += near(i + r + 1) - near(i - r);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(side: u32, seed: u8) -> Vec<u8> {
        let mut png = Vec::new();
        image::GrayImage::from_fn(side, side, |x, y| {
            image::Luma([(x as u8).wrapping_mul(7) ^ (y as u8).wrapping_add(seed)])
        })
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
        png
    }

    /// A model's own picture may lie anywhere in the project, not only with
    /// the textures (the flags on their stands, whom a Player Start is for).
    #[test]
    fn a_models_own_picture_is_found_by_its_path() {
        let root = std::env::temp_dir().join(format!("fio-own-picture-{}", std::process::id()));
        for (folder, seed) in [("sprites", 1), ("models", 2), ("textures", 3)] {
            let dir = root.join("assets").join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{folder}.png")), png(8, seed)).unwrap();
        }
        let mut t = Textures::new(&root);
        let paths = ["assets/sprites/sprites.png", "assets/models/models.png"];
        for name in paths
            .into_iter()
            .chain(["textures.png", "assets/textures/textures.png"])
        {
            assert_ne!(t.resolve_manual(name), MISSING, "{name}");
        }
        assert_eq!(t.resolve_manual("assets/sprites/none.png"), MISSING);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A map of many large pictures does not take all the memory: those past
    /// the limit are kept smaller, step by step, and show.
    #[test]
    fn textures_have_a_total() {
        use crate::texture_budget::layer_bytes;
        let png = png(1024, 0);
        // The white and the question mark, then `n` of 1024 pixels, the rest
        // of 512, then of 256.
        let sides = |most: u64| {
            let mut t = Textures::new(&std::env::temp_dir());
            // (Set by hand: one that small is told only then.)
            let mut budget = Budget::of(most + 2 * layer_bytes(0));
            budget.by_hand = true;
            t.set_budget(budget);
            t.preload_bytes((0..5).map(|i| (format!("{i}"), png.clone())).collect());
            t.wait();
            [0, 1, 2, 3, 4].map(|i| {
                let id = t.lookup_path(&i.to_string()).unwrap();
                assert_eq!(t.size_of(id), (1024, 1024), "laid out by its own size");
                let side = BUCKETS[t.places.at(id as usize).bucket];
                let l = &t.layers[id as usize];
                assert_eq!(l.mips[0].len(), (side as usize).pow(2) * 4);
                assert!(t.ready.contains(&(id as usize, id)), "it shows");
                side
            })
        };
        let [small, middle, large] = [2, 3, 4].map(layer_bytes);
        assert_eq!(sides(5 * large), [1024; 5]);
        assert_eq!(sides(2 * large + 3 * middle), [1024, 1024, 512, 512, 512]);
        assert_eq!(sides(middle + 4 * small), [512, 256, 256, 256, 256]);
        assert_eq!(sides(0), [256; 5], "none below 256 pixels");
        assert!(fio_sim::pictures::told()
            .iter()
            .any(|l| l.contains("are shown smaller than they are")));
    }

    /// The budget falls after the pictures were asked for, or decoded, or is
    /// small from the start: the same pixels in the same places.
    #[test]
    fn it_does_not_matter_when_the_budget_is_known() {
        let of = |when: usize| {
            let mut t = Textures::new(&std::env::temp_dir());
            let small = || Budget::of(14 << 20);
            if when == 0 {
                t.set_budget(small());
            }
            let sides = [1024, 256, 2000, 512, 100, 1024];
            let files = sides.iter().enumerate();
            t.preload_bytes(
                files
                    .map(|(i, &s)| (format!("{i}"), png(s, i as u8)))
                    .collect(),
            );
            if when == 1 {
                t.set_budget(small());
            }
            t.wait();
            if when == 2 {
                t.set_budget(small());
            }
            let mips: Vec<_> = t.layers.iter().map(|l| l.mips.clone()).collect();
            (t.places.all().to_vec(), mips)
        };
        let first = of(0);
        assert!(first.0.iter().any(|p| p.bucket == 4) && first.0.iter().any(|p| p.bucket == 3));
        assert!(of(1) == first && of(2) == first);
    }

    /// A strip's smaller levels are averaged along its stretched side and
    /// keep what varies along the other.
    #[test]
    fn a_strips_mips_are_its_own() {
        assert_eq!((stretch_bits(640, 88) >> 24) as i8, 46);
        assert_eq!((stretch_bits(88, 640) >> 24) as i8, -46);
        assert_eq!(stretch_bits(300, 300), 0);
        // 64 x 64 from 64 x 8: columns black and white by eights, rows by ones.
        let px = |f: &dyn Fn(usize, usize) -> bool| -> Vec<u8> {
            (0..64 * 64)
                .flat_map(|i| [if f(i % 64, i / 64) { 200 } else { 0 }, 0, 0, 255])
                .collect()
        };
        let mut m = mip_chain(px(&|x, _| x / 8 % 2 == 0), 64);
        let whole = m.clone();
        unstretch(&mut m, 64, (64, 8));
        assert_eq!(m, whole, "nothing varies along the stretched side");
        let mut m = mip_chain(px(&|_, y| y / 8 % 2 == 0), 64);
        unstretch(&mut m, 64, (64, 8));
        assert_eq!(m[0][0], 200, "the largest level stands");
        assert!(m[1]
            .chunks_exact(4)
            .all(|p| (75..=125).contains(&p[0]) && p[3] == 255));
        let mut t = mip_chain(px(&|x, _| x / 8 % 2 == 0), 64);
        unstretch(&mut t, 64, (8, 64));
        assert!(t[1].chunks_exact(4).all(|p| (75..=125).contains(&p[0])));
    }

    #[test]
    fn asset_paths() {
        assert_eq!(
            asset_path("Dev/256.jpg").unwrap(),
            "assets/textures/Dev/256.jpg"
        );
        assert_eq!(
            asset_path("/assets/textures/tools/nodraw.jpg").unwrap(),
            "assets/textures/tools/nodraw.jpg"
        );
        assert_eq!(
            asset_path("textures\\default.png").unwrap(),
            "assets/textures/default.png"
        );
        assert!(asset_path("").is_none());
    }

    #[test]
    fn mips_reach_one_pixel() {
        let m = mip_chain(vec![255; 512 * 512 * 4], 512);
        assert_eq!(m.len() as u32, mips_of(512));
        assert_eq!(mips_of(512), 10);
        assert_eq!(m.last().unwrap(), &vec![255; 4]);
        // A 2 x 2 checker averages to grey.
        let m = mip_chain(
            vec![
                0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0,
            ],
            2,
        );
        assert_eq!(m[1], vec![128, 128, 128, 128]);
    }

    #[test]
    fn buckets_are_the_nearest_power_of_two() {
        assert_eq!(BUCKETS[bucket_of(512, 512)], 512);
        assert_eq!(BUCKETS[bucket_of(384, 576)], 512);
        assert_eq!(BUCKETS[bucket_of(1254, 1254)], 1024);
        assert_eq!(BUCKETS[bucket_of(100, 96)], 128);
        assert_eq!(BUCKETS[bucket_of(1, 1)], 64);
        assert_eq!(BUCKETS[bucket_of(8192, 8192)], 2048);
        assert_eq!(texture_id(3, 7), 3 << 16 | 7);
    }

    #[test]
    fn preload_matches_lazy_loading() {
        let root = std::path::PathBuf::from(format!("{}/../..", env!("CARGO_MANIFEST_DIR")));
        let names = [
            "Dev/256.jpg",
            "tools/nodraw.jpg",
            "default.png",
            "no/such.png",
            "Dev/256.jpg",
        ];
        let mut a = Textures::new(&root);
        a.preload(names);
        // Ids and sizes are known at once; the pixels come later.
        assert_eq!(a.lookup("Dev/256.jpg").unwrap().1, (256, 256));
        a.wait();
        assert!(!a.loading());
        let mut b = Textures::new(&root);
        for n in names {
            let (ia, sa) = a.resolve(n);
            let (ib, sb) = b.resolve(n);
            assert_eq!(sa, sb, "{n}");
            assert_eq!(ia == MISSING, ib == MISSING, "{n}");
        }
        assert_eq!(
            a.resolve("no/such.png"),
            (MISSING, crate::mapview::UNLOADED_SIZE)
        );
        a.forget_missing();
        assert_eq!(a.resolve("default.png").0, MISSING, "white");
        assert_eq!(a.resolve("Dev/256.jpg").1, (256, 256));
        assert_eq!(a.layers.len(), b.layers.len());
    }

    #[test]
    fn a_picture_loading_is_a_question_mark_even_before_the_first_upload() {
        let root = std::path::PathBuf::from(format!("{}/../..", env!("CARGO_MANIFEST_DIR")));
        let mut t = Textures::new(&root);
        let l = t.places.at(LOADING as usize);
        assert_eq!(t.map[LOADING as usize], texture_id(l.bucket, l.index));
        let path = "assets/sprites/monsters/human/idle_1.png";
        t.preload_paths([path]);
        let id = t.lookup_path(path).unwrap();
        assert_eq!(t.map[id as usize], t.map[LOADING as usize]);
        assert_ne!(t.map[id as usize], t.map[MISSING as usize]);
    }

    #[test]
    fn a_texture_is_a_question_mark_until_its_layer_is_uploaded() {
        let root = std::path::PathBuf::from(format!("{}/../..", env!("CARGO_MANIFEST_DIR")));
        let mut t = Textures::new(&root);
        t.preload(["Dev/256.jpg"]);
        let (id, size) = t.lookup("Dev/256.jpg").unwrap();
        assert_ne!(id, MISSING);
        assert_eq!(size, (256, 256));
        assert_eq!(
            t.map[id as usize], t.map[LOADING as usize],
            "while decoding"
        );
        t.wait();
        // The renderer drains `ready`, uploads, then maps the id.
        let ready = std::mem::take(&mut t.ready);
        let &(layer, rid) = ready.iter().find(|(_, r)| *r == id).expect("decoded");
        assert!(!t.layers[layer].mips.is_empty());
        assert_eq!(
            t.map[id as usize], t.map[LOADING as usize],
            "until uploaded"
        );
        let v = t.map_version;
        t.uploaded(layer, rid);
        assert_eq!(
            t.map[id as usize],
            texture_id(t.places.at(layer).bucket, t.places.at(layer).index)
        );
        assert!(t.map_version > v);
    }
}

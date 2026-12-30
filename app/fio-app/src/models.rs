//! The model pass's data (`renderer/forward/passes.py::draw_models_instanced`,
//! `_model_plan`, `instancing.py::_fill_model_instance_stream`,
//! `core/entity_rows.py::_entity_visible`, `core/resources.py::load_model`;
//! Advanced's the same): every entity row drawn as a model -- a Prop, a
//! prop_physics, a monster or editor model, debris -- from the entity
//! table's columns, its model loaded once per path in the background.
//!
//! * **Models** ([`ModelCache`]): a recipe's `model_path` is read, parsed
//!   and laid out on the background pool, each model by itself from its file
//!   to its mesh (its file parsed once for this and for collision:
//!   `fio_sim::model_file`), once per path for the session, as
//!   `ResourcesMixin.load_model` caches them (OBJ by `model_obj`, glTF by
//!   `model_glb`); the GPU copy is made once
//!   (`passes/models.rs`), and the CPU vertices dropped with it.
//! * **Materials**: per model recipe (`(model_path, manual_texture,
//!   colour, tint)`), its draw groups' values as `_model_plan` resolves
//!   them -- texture or colour, tint, opacity, emission, Advanced's surface
//!   -- appended once to [`Models::materials`].
//! * **Instances**: the rows of each class -- opaque, the editor's own
//!   (drawn after them, never from inside), fading (`render_alpha` below
//!   1, drawn blended later) -- sorted into runs of one recipe
//!   (`sort_into_runs`), one [`ModelInstance`] each. Only the rows the
//!   entity table says it wrote (`EntityTable::changes_since`: the things
//!   journal's rows, a body's blended pose, a fade) are looked at, and only
//!   they are uploaded. One that joins or leaves a class or changes recipe
//!   has the runs it leaves and joins laid out again, and no other. All are
//!   planned again when a model arrives, things come or go or Edit/Play
//!   toggles. An idle frame does three compares.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::mpsc;

use fio_sim::entity_rows::{render_kind, ENT_EDITOR_MODEL, ENT_MONSTER, KIND_MODEL};
use fio_sim::entity_table::EntityTable;
use fio_sim::model_file::{self, Model as Model3d, Parsed, Reader};

use crate::model_glb;
use crate::model_obj::{self, Mesh, ModelVertex, TexRef};
use crate::model_wire::Wire;

/// One model instance as the shader reads it: the model matrix (its
/// rotation and scale, the row's position in its last column), the normal
/// matrix's three columns (`normal[0][3]`: the row's opacity), and its
/// recipe's materials (first index, and a mask: all ones to index them by
/// the vertex's group, zero for a recipe drawn whole in one material).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ModelInstance {
    pub model: [[f32; 4]; 4],
    pub normal: [[f32; 4]; 3],
    pub mat: [u32; 2],
    /// Orange selection tint and its blend amount (zero when not picked).
    pub pick: [f32; 4],
}

/// One draw group's material as the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuMaterial {
    /// rgb: the colour (already tinted) of an untextured group, or the
    /// tint of a textured one (white for none); a: the group's opacity.
    pub colour: [f32; 4],
    /// The classic renderer's emission (rgb).
    pub emissive: [f32; 4],
    /// Advanced's emission (rgb); w: 1 where the group has its own surface.
    pub hd_emissive: [f32; 4],
    /// Advanced's roughness and metalness (where w above is 1).
    pub surface: [f32; 4],
    /// The texture (a texture id, as a brush face's), and whether the group
    /// is textured.
    pub tex: u32,
    pub textured: u32,
    /// The colour a textured group is shaded in where nothing is textured
    /// (the Solid Lit display), as `unpack4x8unorm` reads it.
    pub solid: u32,
    pub _pad: u32,
}

/// The classes the model pass draws, in draw order.
pub const OPAQUE: u8 = 0;
/// The editor's own models (the spawn sign's clear acrylic): after the
/// other opaque models.
pub const EDITOR: u8 = 1;
/// Rows fading (`render_alpha` below 1): blended, without depth writes,
/// after the opaque world.
pub const FADING: u8 = 2;
/// Not drawn by the model pass.
const NONE: u8 = u8::MAX;

/// A run: the instances of one recipe in one class.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub class: u8,
    /// The recipe of its rows; the runs of a class are in recipe order.
    recipe: i32,
    /// The room it has from its first instance on.
    room: u32,
    /// [`ModelCache`] id of its model.
    pub model: u32,
    /// Its instances in [`Models::instances`].
    pub instances: Range<u32>,
    /// Vertices drawn opaque, then those drawn blended (clear groups).
    pub opaque: Range<u32>,
    pub clear: Range<u32>,
    /// Its back faces are not drawn.
    pub one_sided: bool,
}

/// What an instance is of: its model ([`ModelCache`] id), and whether it is
/// a monster (which a reflection probe leaves out).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kind {
    pub model: u32,
    pub monster: bool,
    /// Seen from as far as the view goes, however small and whatever the
    /// quality: someone to meet, or something to take.
    pub keep: bool,
}

impl Kind {
    fn of(table: &EntityTable, row: usize, model: u32) -> Kind {
        Kind {
            model,
            monster: table.class_bits(row) & ENT_MONSTER != 0,
            keep: table.class_bits(row) & ENT_MONSTER != 0 || table.to_take(row),
        }
    }
}

/// `PLAYER_HULL_SIZE / 2`: the spawn sign's world half size.
const HULL_HALF: [f64; 3] = [32.0, 64.0, 32.0];

/// `editor_models_around`: whether an editor model at `pos` holds the eye.
pub fn editor_model_around(pos: [f64; 3], eye: [f64; 3]) -> bool {
    (0..3).all(|a| (pos[a] - eye[a]).abs() <= HULL_HALF[a] + 1.0)
}

// -- the model cache --------------------------------------------------------------

/// A model's state in the cache.
#[derive(Debug)]
pub enum Model {
    Loading,
    /// Loaded: its groups, vertex count and (until the GPU has them) its
    /// vertices.
    Ready {
        mesh: Mesh,
        count: u32,
    },
    /// Missing or unreadable: never drawn (Python retries a failed path
    /// after a while; a session here does not).
    Failed,
}

/// Models by `model_path`, loaded on a background thread.
pub struct ModelCache {
    root: std::path::PathBuf,
    ids: HashMap<String, u32>,
    pub models: Vec<Model>,
    /// Each model's edges for the 2D views (None: loading, or it has none
    /// to draw).
    pub wires: Vec<Option<std::sync::Arc<Wire>>>,
    tx: Option<mpsc::Sender<Vec<(u32, String)>>>,
    rx: Option<mpsc::Receiver<Loaded>>,
    /// Asked for together, and not sent to the loader yet ([`Self::send`]).
    batch: Vec<(u32, String)>,
    /// Models with an id that may wait ([`Self::load_rest`]): nothing that
    /// is seen when the map opens is drawn with them.
    waiting: Vec<(u32, String)>,
    /// As `Textures::wake`.
    pub wake: Option<mpsc::Sender<()>>,
    loading: usize,
    /// Of those loading: how many were asked for, and the last that came.
    asked: usize,
    last: u32,
    /// The paths whose model file is not there, as the loader found out (the
    /// console's Missing list drains it).
    pub missed: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Bumped whenever a model finishes loading (or fails).
    pub version: u64,
}

impl ModelCache {
    pub fn new(root: &std::path::Path) -> ModelCache {
        ModelCache {
            root: root.to_path_buf(),
            ids: HashMap::new(),
            models: Vec::new(),
            wires: Vec::new(),
            tx: None,
            rx: None,
            batch: Vec::new(),
            waiting: Vec::new(),
            wake: None,
            loading: 0,
            asked: 0,
            last: 0,
            missed: Default::default(),
            version: 0,
        }
    }

    /// The id of the model at `path`, starting its load the first time.
    pub fn request(&mut self, path: &str) -> u32 {
        let id = self.ask(path, true);
        self.send();
        id
    }

    /// The id of the model at `path`; if it is new, or was left waiting and
    /// is wanted `now`, its load starts at the next [`Self::send`].
    fn ask(&mut self, path: &str, now: bool) -> u32 {
        if let Some(&id) = self.ids.get(path) {
            let at = self.waiting.iter().position(|w| now && w.0 == id);
            self.batch.extend(at.map(|i| self.waiting.remove(i)));
            return id;
        }
        let id = self.models.len() as u32;
        self.ids.insert(path.to_string(), id);
        self.models.push(Model::Loading);
        self.wires.push(None);
        let to = if now {
            &mut self.batch
        } else {
            &mut self.waiting
        };
        to.push((id, path.to_string()));
        id
    }

    /// Load what was left waiting.
    pub fn load_rest(&mut self) {
        self.batch.append(&mut self.waiting);
        self.send();
    }

    /// Start the loads asked for.
    fn send(&mut self) {
        let batch = std::mem::take(&mut self.batch);
        if batch.is_empty() {
            return;
        }
        if self.tx.is_none() {
            let (tx, jobs) = mpsc::channel();
            let (done, rx) = mpsc::channel();
            let root = self.root.clone();
            let missed = self.missed.clone();
            let wake = self.wake.clone();
            std::thread::Builder::new()
                .name("fio-models".into())
                .spawn(move || loader(root, jobs, done, wake, missed))
                .expect("spawn the model loader");
            self.tx = Some(tx);
            self.rx = Some(rx);
        }
        let n = batch.len();
        match self.tx.as_ref().map(|tx| tx.send(batch)) {
            Some(Err(mpsc::SendError(batch))) => {
                for (id, _) in batch {
                    self.models[id as usize] = Model::Failed;
                }
            }
            _ => {
                self.asked = if self.loading == 0 { n } else { self.asked + n };
                self.loading += n;
            }
        }
    }

    /// As `Textures::forget`: read again when next asked for.
    pub fn forget(&mut self, gone: impl Fn(&str) -> bool) {
        let models = &self.models;
        self.ids
            .retain(|path, id| !gone(path) && !matches!(models[*id as usize], Model::Failed));
    }

    /// Take the models that finished; whether any did.
    pub fn poll(&mut self) -> bool {
        let mut got = Vec::new();
        if let Some(rx) = &self.rx {
            while self.loading > 0 {
                match rx.try_recv() {
                    Ok(done) => {
                        self.loading -= 1;
                        got.push(done);
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.loading = 0;
                        break;
                    }
                }
            }
        }
        let any = !got.is_empty();
        for (id, mesh, wire) in got {
            self.last = id;
            self.finish(id, mesh);
            self.wires[id as usize] = wire;
        }
        any
    }

    /// Wait for every model requested (scripted runs draw the same frame
    /// every time).
    pub fn wait(&mut self) {
        self.load_rest();
        let mut got = Vec::new();
        if let Some(rx) = &self.rx {
            while self.loading > 0 {
                match rx.recv() {
                    Ok(done) => {
                        self.loading -= 1;
                        got.push(done);
                    }
                    Err(_) => self.loading = 0,
                }
            }
        }
        for (id, mesh, wire) in got {
            self.finish(id, mesh);
            self.wires[id as usize] = wire;
        }
        // A model the loader never answered for (it stopped): failed.
        for m in &mut self.models {
            if matches!(m, Model::Loading) {
                *m = Model::Failed;
            }
        }
    }

    pub fn loading(&self) -> bool {
        self.loading > 0
    }

    /// As `Textures::progress`.
    pub fn progress(&self) -> Option<(usize, usize, &str)> {
        let come = self.asked - self.loading.min(self.asked);
        let name = self
            .ids
            .iter()
            .find(|(_, id)| come > 0 && **id == self.last);
        self.loading()
            .then(|| (come, self.asked, name.map_or("", |(p, _)| p.as_str())))
    }

    /// Every model read: its path and, unless it has too much of one, its
    /// wireframe.
    pub fn paths(&self) -> impl Iterator<Item = (&str, Option<&std::sync::Arc<Wire>>)> {
        self.ids
            .iter()
            .map(|(p, &id)| (p.as_str(), self.wires[id as usize].as_ref()))
    }

    fn finish(&mut self, id: u32, mesh: Option<Mesh>) {
        self.models[id as usize] = match mesh {
            Some(mesh) => {
                let count = mesh.vertices.len() as u32;
                Model::Ready { mesh, count }
            }
            None => Model::Failed,
        };
        self.version += 1;
    }

    /// The vertices of model `id` for the GPU, once (the CPU copy is
    /// dropped).
    pub fn take_vertices(&mut self, id: u32) -> Option<Vec<ModelVertex>> {
        match self.models.get_mut(id as usize)? {
            Model::Ready { mesh, .. } if !mesh.vertices.is_empty() => {
                Some(std::mem::take(&mut mesh.vertices))
            }
            _ => None,
        }
    }
}

impl Drop for ModelCache {
    fn drop(&mut self) {
        // Closing the job channel ends the loader once its batch is done.
        self.tx = None;
    }
}

/// What the loader sends back: the model, and its edges.
type Loaded = (u32, Option<Mesh>, Option<std::sync::Arc<Wire>>);

/// What a model's materials are drawn with.
enum Looks {
    /// An OBJ's materials and their textures.
    Obj(Vec<(String, model_obj::MtlMaterial)>, Vec<Option<TexRef>>),
    /// A glTF's materials' textures; the model itself where it was read
    /// again, with the files beside it.
    Gltf(Vec<Option<TexRef>>, Option<fio_format::gltf::Gltf>),
}

/// The loader thread: takes the paths asked for in batches, and hands each
/// model to a core of the background pool, which takes it from its file to
/// its mesh and sends it: none waits for another.
fn loader(
    root: std::path::PathBuf,
    jobs: mpsc::Receiver<Vec<(u32, String)>>,
    done: mpsc::Sender<Loaded>,
    wake: Option<mpsc::Sender<()>>,
    missed: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    let mut assets = fio_sim::assets::Assets::new(&root);
    // One reader for each core that is reading, kept for the next model (it
    // holds the archives open; their indexes are shared).
    let readers = std::sync::Mutex::new(Vec::new());
    while let Ok(batch) = jobs.recv() {
        // Looked for in turn: the Missing list is in the order asked.
        let files: Vec<(u32, Option<String>)> = batch
            .into_iter()
            .map(|(id, path)| {
                let file = model_obj::model_file(&mut assets, &root, &path);
                if file.is_none() {
                    missed.lock().unwrap_or_else(|e| e.into_inner()).push(path);
                }
                (id, file)
            })
            .collect();
        fio_par::background(|| {
            fio_par::map_owned(files, 1, |(id, file)| {
                let mesh = file.and_then(|file| {
                    let lock = || readers.lock().unwrap_or_else(|e| e.into_inner());
                    let kept = lock().pop();
                    let mut assets = kept.unwrap_or_else(|| fio_sim::assets::Assets::new(&root));
                    let mesh = load_file(&mut assets, &file);
                    lock().push(assets);
                    mesh
                });
                let wire = mesh.as_ref().and_then(Wire::of).map(std::sync::Arc::new);
                let _ = done.send((id, mesh, wire));
                if let Some(w) = &wake {
                    let _ = w.send(());
                }
            })
        });
    }
}

/// Read what the model at `file` is drawn with; None for one not drawn.
fn looks(assets: &mut fio_sim::assets::Assets, file: &str, parsed: &Parsed) -> Option<Looks> {
    match parsed.model.as_ref()? {
        Model3d::Obj(d) => {
            if d.too_many_materials {
                return None;
            }
            let materials = model_obj::load_materials(assets, file, d);
            let refs = materials
                .iter()
                .map(|(_, m)| {
                    let name = m.texture.as_deref()?;
                    Some(model_obj::resolve_texture(assets, &m.mtl_dir, name))
                })
                .collect();
            Some(Looks::Obj(materials, refs))
        }
        Model3d::Gltf { model, beside } => {
            let whole = if *beside {
                let bytes = assets.bytes(file)?;
                Some(model_glb::parse(assets, file, &bytes)?)
            } else {
                None
            };
            let textures = model_glb::textures(assets, file, whole.as_ref().unwrap_or(model));
            Some(Looks::Gltf(textures, whole))
        }
    }
}

/// The model's vertices and draw groups; None when it draws nothing.
fn lay_out(parsed: &Parsed, looks: Looks) -> Option<Mesh> {
    let mesh = match (parsed.model.as_ref()?, looks) {
        (Model3d::Gltf { model, .. }, Looks::Gltf(textures, whole)) => {
            model_glb::build_mesh(whole.as_ref().unwrap_or(model), &textures)
        }
        (Model3d::Obj(d), Looks::Obj(materials, refs)) => {
            model_obj::build_mesh(d, &materials, |dir, name| {
                materials
                    .iter()
                    .zip(&refs)
                    .find_map(|((_, m), r)| {
                        (m.mtl_dir == dir && m.texture.as_deref() == Some(name)).then(|| r.clone())
                    })
                    .flatten()
                    .unwrap_or(TexRef {
                        direct: None,
                        name: name.to_string(),
                        embedded: None,
                    })
            })
        }
        _ => return None,
    };
    (!mesh.vertices.is_empty()).then_some(mesh)
}

/// [`crate::model_obj::AssetSource`] for loads made on this thread (tests, tools).
pub fn load_now(
    assets: &mut fio_sim::assets::Assets,
    root: &std::path::Path,
    path: &str,
) -> Option<Mesh> {
    let file = model_obj::model_file(assets, root, path)?;
    load_file(assets, &file)
}

/// The model in the project file `file`.
fn load_file(assets: &mut fio_sim::assets::Assets, file: &str) -> Option<Mesh> {
    let held = model_file::open(assets, file, Reader::Drawing)?;
    // (A glTF's size is its parser's to refuse.)
    if !model_glb::is_gltf(file) && held.stamp().size() > model_obj::MAX_OBJ_FILE_BYTES as u64 {
        return None;
    }
    held.read(assets);
    // Collision comes later, when this is dropped: what it wants is made now.
    fio_sim::model_cache::note(&held);
    let looks = looks(assets, file, held.parsed())?;
    lay_out(held.parsed(), looks)
}

// -- the pass's data ------------------------------------------------------------

/// What a recipe draws with, once its model is loaded.
#[derive(Clone, Debug)]
struct RecipeDraw {
    model: u32,
    mat: [u32; 2],
    opaque: Range<u32>,
    clear: Range<u32>,
}

/// Python's `_tinted(colour, tint)`.
fn tinted(c: [f32; 3], tint: Option<[f32; 3]>) -> [f32; 3] {
    match tint {
        Some(t) => [c[0] * t[0], c[1] * t[1], c[2] * t[2]],
        None => c,
    }
}

/// A colour packed for the shader's `unpack4x8unorm`.
fn unorm8(c: [f32; 3]) -> u32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    b(c[0]) | b(c[1]) << 8 | b(c[2]) << 16 | 255 << 24
}

pub struct Models {
    pub cache: ModelCache,
    /// Scripted runs: wait for every model (and its textures) as soon as
    /// it is asked for, so every run draws the same frame.
    pub blocking: bool,
    /// Models only what is not shown is drawn with wait for
    /// [`ModelCache::load_rest`] (a map being opened: what is parked by the
    /// streaming, or hidden, is seen later or never).
    pub shown_first: bool,
    /// Per model recipe: its model id (requested when first seen).
    recipe_model: Vec<u32>,
    /// Per recipe: how it draws, once its model is loaded and its
    /// textures resolved.
    recipe_draw: Vec<Option<RecipeDraw>>,
    /// Every recipe's materials, appended as recipes resolve.
    pub materials: Vec<GpuMaterial>,
    /// Bumped when `materials` grows.
    pub materials_version: u64,
    /// The table version, Edit/Play and cache version the plan was made
    /// at; the editor models the eye was inside of.
    seen: Option<(u64, bool, u64, Option<u32>)>,
    /// Rows the editor's view filters leave out ([`Self::leave_out`]).
    left_out: std::collections::HashSet<u32>,
    inside: Vec<u32>,
    /// The editor-model rows (the only ones the eye can hide), and the eye
    /// `inside` was found from.
    editor_rows: Vec<u32>,
    eye: [f64; 3],
    /// Per table row: its class and recipe as planned, and its instance
    /// (u32::MAX: none).
    row_class: Vec<u8>,
    row_recipe: Vec<i32>,
    row_instance: Vec<u32>,
    /// By class and recipe, in draw order.
    pub runs: Vec<Run>,
    /// By run, each with the room it once needed; one that outgrew its room
    /// left it empty. `live`: how many are drawn.
    pub instances: Vec<ModelInstance>,
    /// Each instance's row.
    rows: Vec<u32>,
    live: usize,
    #[cfg(debug_assertions)]
    checks: crate::light_table::Checks,
    /// Scratch: the rows that change runs.
    moved: Vec<u32>,
    /// What each instance is of.
    pub kinds: Vec<Kind>,
    /// Bumped when the runs and every instance are rebuilt.
    pub plan_version: u64,
    /// Bumped when some runs are laid out again.
    pub runs_version: u64,
    /// Instances rewritten since the GPU last took them (a plan rebuild
    /// uploads all of them instead).
    pub dirty: Vec<u32>,
    /// Bumped by any change to what the pass draws (its redraw key).
    pub version: u64,
    /// Rows looked at by the last update (tests: 0 on an idle frame).
    pub rows_read: usize,
}

impl Models {
    /// The table row instance `i` is of (`u32::MAX`: of none).
    pub fn row_of(&self, i: usize) -> u32 {
        self.rows.get(i).copied().unwrap_or(u32::MAX)
    }

    pub fn new(root: &std::path::Path) -> Models {
        Models {
            cache: ModelCache::new(root),
            blocking: false,
            shown_first: false,
            recipe_model: Vec::new(),
            recipe_draw: Vec::new(),
            materials: Vec::new(),
            materials_version: 0,
            seen: None,
            left_out: Default::default(),
            inside: Vec::new(),
            editor_rows: Vec::new(),
            eye: [f64::NAN; 3],
            row_class: Vec::new(),
            row_recipe: Vec::new(),
            row_instance: Vec::new(),
            runs: Vec::new(),
            kinds: Vec::new(),
            instances: Vec::new(),
            rows: Vec::new(),
            live: 0,
            #[cfg(debug_assertions)]
            checks: Default::default(),
            moved: Vec::new(),
            plan_version: 0,
            runs_version: 0,
            dirty: Vec::new(),
            version: 0,
            rows_read: 0,
        }
    }

    /// Another map: what was made for this one's entity table goes, the
    /// models loaded stay (as Python's renderer keeps `loaded_models`).
    pub fn reset(&mut self) {
        self.recipe_model.clear();
        self.recipe_draw.clear();
        self.materials.clear();
        self.materials_version += 1;
        self.seen = None;
        self.inside.clear();
        self.editor_rows.clear();
        self.row_class.clear();
        self.row_recipe.clear();
        self.row_instance.clear();
        self.runs.clear();
        self.instances.clear();
        self.rows.clear();
        self.kinds.clear();
        self.live = 0;
        self.dirty.clear();
        self.plan_version += 1;
        self.version += 1;
    }

    /// The model a recipe draws (`EntityTable::model_recipe_id`).
    pub fn model_of(&self, recipe: i32) -> Option<u32> {
        self.recipe_model
            .get(usize::try_from(recipe).ok()?)
            .copied()
    }

    /// Bring the runs and instances up to date with `table` (Play or Edit)
    /// seen from `eye`. `textures` resolves the models' textures (None:
    /// every textured group draws white). Returns whether anything the
    /// pass draws changed.
    pub fn update(
        &mut self,
        table: &EntityTable,
        play: bool,
        eye: [f64; 3],
        textures: Option<&mut crate::textures::Textures>,
    ) -> bool {
        self.update_picked(table, play, eye, textures, None)
    }

    /// `Models::update` with the Play object picked by the console (its
    /// entity-table slot). Changing it rewrites the instance plan.
    pub fn update_picked(
        &mut self,
        table: &EntityTable,
        play: bool,
        eye: [f64; 3],
        mut textures: Option<&mut crate::textures::Textures>,
        picked_slot: Option<u32>,
    ) -> bool {
        let _stage = fio_prof::tally::within("models (scene)");
        self.rows_read = 0;
        // Recipes seen for the first time: their models are asked for.
        let recipes = table.model_recipes();
        if self.recipe_model.len() < recipes.len() {
            let mut shown = vec![!self.shown_first; recipes.len()];
            let slots = table.visible_slots().take_while(|_| self.shown_first);
            for row in slots.filter(|&row| !table.hidden(row)) {
                if let Some(s) = shown.get_mut(table.model_recipe_id(row) as usize) {
                    *s = true;
                }
            }
            for r in self.recipe_model.len()..recipes.len() {
                let id = self.cache.ask(&recipes[r].path, shown[r]);
                self.recipe_model.push(id);
                self.recipe_draw.push(None);
            }
            self.cache.send();
        }
        if self.blocking && self.cache.loading() {
            self.cache.wait();
        }
        self.cache.poll();
        if !self.cache.loading() && self.cache.waiting.is_empty() {
            // Every model of this map is here: none is kept for it.
            model_file::drawing_settled();
        }
        let cache_version = self.cache.version;
        let replan = match self.seen {
            Some((_, p, c, picked)) => p != play || c != cache_version || picked != picked_slot,
            None => true,
        };
        let version = table.version();
        let mut full = replan;
        // The runs that rows leave or join, by class and recipe.
        let mut stale: Vec<(u8, i32)> = Vec::new();
        if !full {
            let (seen_version, _, _, _) = self.seen.expect("seen");
            match table.changes_since(seen_version) {
                None => full = true,
                // (Quicker planned again than run by run.)
                Some(rows) if rows.len() > table.count().max(1024) => full = true,
                Some(rows) => {
                    // (Those of things that came.)
                    self.row_class.resize(table.count(), NONE);
                    self.row_recipe.resize(table.count(), -1);
                    self.row_instance.resize(table.count(), u32::MAX);
                    for &row in rows {
                        let row = row as usize;
                        self.rows_read += 1;
                        fio_prof::tally::rows(1);
                        let class = self.classify(table, row, play);
                        let recipe = table.model_recipe_id(row);
                        let was = (self.row_class[row], self.row_recipe[row]);
                        if (class, recipe) != was {
                            // The editor's own are found by the eye too, and
                            // a new recipe has no materials yet.
                            let ready =
                                |r: i32| matches!(self.recipe_draw.get(r as usize), Some(Some(_)));
                            if was.0 == EDITOR || class == EDITOR || class != NONE && !ready(recipe)
                            {
                                full = true;
                                break;
                            }
                            let keys = [was, (class, recipe)].into_iter();
                            stale.extend(keys.filter(|k| k.0 != NONE && ready(k.1)));
                            (self.row_class[row], self.row_recipe[row]) = (class, recipe);
                            self.moved.push(row as u32);
                            continue;
                        }
                        let at = self.row_instance[row];
                        if at != u32::MAX {
                            let mat = self.instances[at as usize].mat;
                            let inst = instance(table, row, mat, picked_slot == Some(row as u32));
                            if self.instances[at as usize] != inst {
                                self.instances[at as usize] = inst;
                                self.dirty.push(at);
                            }
                        }
                    }
                }
            }
        }
        // The editor models the eye is inside of (never drawn from there).
        if !full && eye != self.eye && !self.editor_rows.is_empty() {
            let inside = self.editor_inside(table, eye);
            if inside != self.inside {
                full = true;
            }
        }
        self.eye = eye;
        self.seen = Some((version, play, cache_version, picked_slot));
        if full {
            // Recipes whose model has arrived (or that are new) get their
            // materials before the runs are made.
            self.resolve_recipes(table, textures.as_deref_mut());
            self.plan(table, play, eye, picked_slot);
            self.version += 1;
            return true;
        }
        if !stale.is_empty() {
            stale.sort_unstable();
            stale.dedup();
            let mut moved = std::mem::take(&mut self.moved);
            moved.sort_unstable();
            moved.dedup();
            for (class, recipe) in stale {
                self.lay_out(table, class, recipe, &moved, picked_slot);
            }
            moved.clear();
            self.moved = moved;
            self.runs_version += 1;
            // (More room than rows: laid out tightly.)
            if self.instances.len() > 1024 + 2 * self.live {
                self.plan(table, play, eye, picked_slot);
            }
            #[cfg(debug_assertions)]
            if self.checks.due() {
                fio_prof::tally::aside(|| self.check(table, play, picked_slot));
            }
            self.version += 1;
            return true;
        }
        if !self.dirty.is_empty() {
            self.version += 1;
            return true;
        }
        false
    }

    /// Take the models that have come since the last update, and have their
    /// pictures loaded; the next update draws them. With none: a compare.
    pub fn take(&mut self, table: &EntityTable, textures: Option<&mut crate::textures::Textures>) {
        if self.cache.loading() && self.cache.poll() {
            self.resolve_recipes(table, textures);
        }
    }

    /// The runs and instances are what a plan would make them (but for where
    /// each run lies).
    #[cfg(debug_assertions)]
    fn check(&self, table: &EntityTable, play: bool, picked_slot: Option<u32>) {
        let mut want: Vec<(u8, i32, u32)> = (0..table.count())
            .map(|row| {
                (
                    self.classify(table, row, play),
                    table.model_recipe_id(row),
                    row as u32,
                )
            })
            .filter(|k| k.0 < EDITOR || k.0 == FADING)
            .filter(|k| matches!(self.recipe_draw.get(k.1 as usize), Some(Some(_))))
            .collect();
        want.sort_unstable();
        let runs = self.runs.iter().filter(|r| r.class != EDITOR);
        let have: Vec<_> = runs
            .flat_map(|r| {
                r.instances
                    .clone()
                    .map(|i| (r.class, r.recipe, self.rows[i as usize]))
            })
            .collect();
        assert_eq!(have, want, "the models' runs");
        for &(_, recipe, row) in &want {
            let at = self.row_instance[row as usize] as usize;
            let mat = self.recipe_draw[recipe as usize]
                .as_ref()
                .expect("drawn")
                .mat;
            let fresh = instance(table, row as usize, mat, picked_slot == Some(row));
            assert_eq!(self.instances[at], fresh, "row {row}'s instance");
        }
    }

    /// Lay out one run again: its rows but those of `moved` that left it, and
    /// those that joined it, in table order. In its old place where it fits;
    /// what lies before the first change stands.
    fn lay_out(
        &mut self,
        table: &EntityTable,
        class: u8,
        recipe: i32,
        moved: &[u32],
        picked_slot: Option<u32>,
    ) {
        let key = |r: &Run| (r.class, r.recipe);
        let found = self.runs.binary_search_by(|r| key(r).cmp(&(class, recipe)));
        let (old, room) = found.map_or((0..0, 0), |i| {
            (self.runs[i].instances.clone(), self.runs[i].room)
        });
        let of = |row: &u32| {
            let row = *row as usize;
            (self.row_class[row], self.row_recipe[row]) == (class, recipe)
        };
        let gone = |row: &u32| moved.binary_search(row).is_ok();
        let stays = self.rows[old.start as usize..old.end as usize].iter();
        let mut rows: Vec<u32> = stays.filter(|r| !gone(r)).copied().collect();
        rows.extend(moved.iter().filter(|r| of(r)));
        rows.sort_unstable();
        self.rows_read += rows.len();
        fio_prof::tally::rows(rows.len());
        let n = rows.len() as u32;
        let (start, room) = if n <= room {
            (old.start, room)
        } else {
            (self.instances.len() as u32, n + n / 4)
        };
        self.live = self.live + rows.len() - old.len();
        for &row in moved.iter().filter(|r| !of(r)) {
            let at = self.row_instance[row as usize];
            if old.contains(&at) {
                self.row_instance[row as usize] = u32::MAX;
            }
        }
        let draw = self.recipe_draw[recipe as usize].clone().expect("drawn");
        let place = |i: u32| (start + i) as usize;
        if place(room) > self.instances.len() {
            let blank = bytemuck::Zeroable::zeroed();
            self.instances.resize(place(room), blank);
            self.rows.resize(place(room), u32::MAX);
            self.kinds.resize(place(room), Kind::default());
        }
        for (i, &row) in (0..n).zip(&rows) {
            let at = place(i);
            if self.rows[at] == row && self.row_instance[row as usize] == at as u32 && !gone(&row) {
                continue;
            }
            self.rows[at] = row;
            self.row_instance[row as usize] = at as u32;
            self.kinds[at] = Kind::of(table, row as usize, draw.model);
            self.instances[at] = instance(table, row as usize, draw.mat, picked_slot == Some(row));
            self.dirty.push(at as u32);
        }
        let run = Run {
            class,
            recipe,
            room,
            model: draw.model,
            instances: start..start + n,
            opaque: draw.opaque,
            clear: draw.clear,
            one_sided: table.model_recipes()[recipe as usize].one_sided,
        };
        match found {
            Ok(i) if n == 0 => {
                self.runs.remove(i);
            }
            Ok(i) => self.runs[i] = run,
            Err(i) if n > 0 => self.runs.insert(i, run),
            Err(_) => {}
        }
    }

    /// Draw none of `rows`: what the editor's view filters hide.
    pub fn leave_out(&mut self, rows: &std::collections::HashSet<u32>) {
        if self.left_out != *rows {
            self.left_out.clone_from(rows);
            self.seen = None;
        }
    }

    /// `_entity_visible`'s class of one visible row: not a model row
    /// (`classify_slots`), no recipe, or fading / editor / opaque.
    fn classify(&self, table: &EntityTable, row: usize, play: bool) -> u8 {
        if !table.visible(row) || self.left_out.contains(&(row as u32)) {
            return NONE;
        }
        let bits = table.class_bits(row);
        if render_kind(bits, table.hidden(row), !play) & KIND_MODEL == 0
            || table.model_recipe_id(row) < 0
        {
            return NONE;
        }
        let alpha = table.render_alpha(row);
        if alpha <= 0.0 {
            NONE
        } else if alpha < 1.0 {
            FADING
        } else if bits & ENT_EDITOR_MODEL != 0 {
            EDITOR
        } else {
            OPAQUE
        }
    }

    fn editor_inside(&self, table: &EntityTable, eye: [f64; 3]) -> Vec<u32> {
        fio_prof::tally::rows(self.editor_rows.len());
        let around = |row: &&u32| editor_model_around(table.pos(**row as usize), eye);
        self.editor_rows.iter().filter(around).copied().collect()
    }

    /// The materials of every recipe whose model has loaded and that has
    /// none yet (`_model_plan`'s draws): a manual texture draws the whole
    /// model in it; otherwise each group in its own material.
    fn resolve_recipes(
        &mut self,
        table: &EntityTable,
        mut textures: Option<&mut crate::textures::Textures>,
    ) {
        let recipes = table.model_recipes();
        fio_prof::tally::rows(recipes.len());
        let grown_from = self.materials.len();
        // The groups' image files, decoded together in the background.
        if let Some(t) = textures.as_deref_mut() {
            let mut paths = Vec::new();
            let mut embedded = Vec::new();
            for (r, draw) in self.recipe_draw.iter().enumerate() {
                if draw.is_some() || recipes[r].texture.is_some() {
                    continue;
                }
                if let Model::Ready { mesh, .. } = &self.cache.models[self.recipe_model[r] as usize]
                {
                    paths.extend(
                        mesh.groups
                            .iter()
                            .filter_map(|g| g.texture.as_ref()?.direct.clone()),
                    );
                    embedded.extend(
                        mesh.groups
                            .iter()
                            .filter_map(|g| g.texture.as_ref()?.embedded.as_ref())
                            .map(|e| (e.key.clone(), e.bytes.to_vec())),
                    );
                }
            }
            if !paths.is_empty() || !embedded.is_empty() {
                t.preload_paths(paths.iter().map(String::as_str));
                t.preload_bytes(embedded);
                if self.blocking {
                    t.wait();
                }
            }
        }
        for r in 0..self.recipe_draw.len() {
            if self.recipe_draw[r].is_some() {
                continue;
            }
            let model = self.recipe_model[r];
            let Model::Ready { mesh, count } = &self.cache.models[model as usize] else {
                continue;
            };
            let recipe = &recipes[r];
            let tint = recipe.tint.map(|t| t.map(|b| f64::from_bits(b) as f32));
            let base = self.materials.len() as u32;
            let white = [1.0f32; 3];
            let manual = recipe.texture.as_ref().map(|manual| {
                textures
                    .as_deref_mut()
                    .map_or(crate::textures::MISSING, |t| t.resolve_manual(manual))
            });
            let framed = mesh.groups.iter().any(|g| g.picture);
            if let Some(tex) = manual.filter(|_| !framed) {
                self.materials.push(GpuMaterial {
                    colour: [
                        tint.unwrap_or(white)[0],
                        tint.unwrap_or(white)[1],
                        tint.unwrap_or(white)[2],
                        1.0,
                    ],
                    emissive: [0.0; 4],
                    hd_emissive: [0.0; 4],
                    surface: [0.0; 4],
                    tex,
                    textured: 1,
                    solid: unorm8(tinted(
                        mesh.groups.first().map_or([0.8; 3], |g| g.colour),
                        tint,
                    )),
                    _pad: 0,
                });
                self.recipe_draw[r] = Some(RecipeDraw {
                    model,
                    mat: [base, 0],
                    opaque: 0..*count,
                    clear: *count..*count,
                });
                continue;
            }
            for g in &mesh.groups {
                let own = manual.filter(|_| g.picture);
                let (colour, tex, textured) = match &g.texture {
                    // The stand's picture; its plastic stays as it is.
                    _ if own.is_some() => (tint.unwrap_or(white), own.unwrap_or_default(), 1),
                    Some(TexRef {
                        embedded: Some(e), ..
                    }) => {
                        // An image inside the model, preloaded above (white
                        // when it does not decode).
                        let tex = textures
                            .as_deref()
                            .and_then(|t| t.lookup_path(&e.key))
                            .unwrap_or(crate::textures::MISSING);
                        if let Some(t) = textures.as_deref_mut() {
                            t.note_model(tex, &e.key, Some(&e.bytes));
                        }
                        (tint.unwrap_or(white), tex, 1)
                    }
                    Some(TexRef {
                        direct,
                        name,
                        embedded: None,
                    }) => {
                        let tex = match textures.as_deref_mut() {
                            None => crate::textures::MISSING,
                            Some(t) => match direct.as_deref() {
                                Some(p) => match t.resolve_path(p) {
                                    Some(id) => {
                                        t.note_model(id, p, None);
                                        id
                                    }
                                    None => t.resolve(name).0,
                                },
                                None => t.resolve(name).0,
                            },
                        };
                        (tint.unwrap_or(white), tex, 1)
                    }
                    None => (tinted(g.colour, tint), crate::textures::MISSING, 0),
                };
                let e = g.emissive;
                let h = g.hd_emissive;
                let s = g.surface;
                self.materials.push(GpuMaterial {
                    colour: [
                        colour[0],
                        colour[1],
                        colour[2],
                        if own.is_some() { 1.0 } else { g.alpha },
                    ],
                    emissive: [e[0], e[1], e[2], 0.0],
                    hd_emissive: [h[0], h[1], h[2], if s.is_some() { 1.0 } else { 0.0 }],
                    surface: s.map_or([0.0; 4], |s| [s[0], s[1], 0.0, 0.0]),
                    tex,
                    textured,
                    solid: unorm8(tinted(g.colour, tint)),
                    _pad: 0,
                });
            }
            self.recipe_draw[r] = Some(RecipeDraw {
                model,
                mat: [base, u32::MAX],
                opaque: 0..mesh.opaque_end,
                clear: mesh.opaque_end..*count,
            });
        }
        if self.materials.len() != grown_from {
            self.materials_version += 1;
        }
    }

    /// The runs and every instance, from scratch (`_entity_visible` +
    /// `_model_plan`): each class's rows sorted into runs by recipe
    /// (stable: table order within a run), runs in recipe order.
    fn plan(&mut self, table: &EntityTable, play: bool, eye: [f64; 3], picked_slot: Option<u32>) {
        let n = table.count();
        self.rows_read += n;
        fio_prof::tally::rows(n);
        self.moved.clear();
        self.row_class.clear();
        self.row_recipe.clear();
        self.row_instance.clear();
        self.row_instance.resize(n, u32::MAX);
        self.editor_rows.clear();
        let mut classes: [Vec<(i32, usize)>; 3] = Default::default();
        for row in 0..n {
            let class = self.classify(table, row, play);
            self.row_class.push(class);
            self.row_recipe.push(table.model_recipe_id(row));
            if class == EDITOR {
                self.editor_rows.push(row as u32);
                if editor_model_around(table.pos(row), eye) {
                    continue;
                }
            }
            if class != NONE {
                classes[class as usize].push((table.model_recipe_id(row), row));
            }
        }
        self.inside = self.editor_inside(table, eye);
        self.runs.clear();
        self.instances.clear();
        self.kinds.clear();
        self.rows.clear();
        self.live = 0;
        self.dirty.clear();
        for (class, rows) in classes.iter_mut().enumerate() {
            rows.sort_by_key(|&(recipe, _)| recipe);
            let mut i = 0;
            while i < rows.len() {
                let recipe = rows[i].0;
                let mut j = i;
                while j < rows.len() && rows[j].0 == recipe {
                    j += 1;
                }
                if let Some(Some(draw)) = self.recipe_draw.get(recipe as usize) {
                    let first = self.instances.len() as u32;
                    for &(_, row) in &rows[i..j] {
                        self.row_instance[row] = self.instances.len() as u32;
                        self.rows.push(row as u32);
                        self.kinds.push(Kind::of(table, row, draw.model));
                        self.instances.push(instance(
                            table,
                            row,
                            draw.mat,
                            picked_slot == Some(row as u32),
                        ));
                    }
                    self.runs.push(Run {
                        class: class as u8,
                        recipe,
                        room: self.instances.len() as u32 - first,
                        model: draw.model,
                        instances: first..self.instances.len() as u32,
                        opaque: draw.opaque.clone(),
                        clear: draw.clear.clone(),
                        one_sided: table.model_recipes()[recipe as usize].one_sided,
                    });
                }
                i = j;
            }
        }
        self.live = self.instances.len();
        self.plan_version += 1;
    }
}

/// One row's instance (`_fill_model_instance_stream`): its base matrix
/// with its position in the last column, the normal matrix
/// (`transpose(inverse(mat3(model)))`), its opacity.
fn instance(table: &EntityTable, row: usize, mat: [u32; 2], selected: bool) -> ModelInstance {
    let m = table.model_base_matrix(row);
    let p = table.pos(row);
    let model = [
        [m[0], m[1], m[2], m[3]],
        [m[4], m[5], m[6], m[7]],
        [m[8], m[9], m[10], m[11]],
        [p[0] as f32, p[1] as f32, p[2] as f32, m[15]],
    ];
    let n = normal_matrix([[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]]);
    ModelInstance {
        model,
        normal: [
            [n[0][0], n[0][1], n[0][2], table.render_alpha(row)],
            [n[1][0], n[1][1], n[1][2], 0.0],
            [n[2][0], n[2][1], n[2][2], 0.0],
        ],
        mat,
        pick: if selected {
            [1.0, 0.55, 0.1, 0.65]
        } else {
            [0.0; 4]
        },
    }
}

/// `transpose(inverse(m))` of a column-major 3x3 (identity when it cannot
/// be inverted).
pub fn normal_matrix(c: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    // Columns a, b, c: inverse = adjugate / det; its transpose's columns
    // are the cross products of the other two columns.
    let cross = |u: [f32; 3], v: [f32; 3]| {
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    };
    let r0 = cross(c[1], c[2]);
    let r1 = cross(c[2], c[0]);
    let r2 = cross(c[0], c[1]);
    let det = c[0][0] * r0[0] + c[0][1] * r0[1] + c[0][2] * r0[2];
    if det == 0.0 || !det.is_finite() {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let k = 1.0 / det;
    [r0.map(|v| v * k), r1.map(|v| v * k), r2.map(|v| v * k)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_matrix_is_inverse_transpose() {
        // Scale (2, 1, 4): normals scale by (1/2, 1, 1/4).
        let n = normal_matrix([[2.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 4.0]]);
        assert_eq!(n, [[0.5, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.25]]);
        // A rotation is its own inverse transpose.
        let (s, c) = (0.6f32, 0.8f32);
        let r = [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]];
        let n = normal_matrix(r);
        for i in 0..3 {
            for j in 0..3 {
                assert!((n[i][j] - r[i][j]).abs() < 1e-6);
            }
        }
    }

    fn world(things: &str) -> fio_world::World {
        let doc = fio_json::parse(&format!(
            r#"{{"version":5,"brushes":[],"things":[{things}]}}"#
        ))
        .unwrap();
        fio_world::World::from_level(&doc).unwrap()
    }

    /// The journal rule: an idle frame reads no row and uploads nothing; a
    /// moved prop rewrites its own instance only; the editor model is not
    /// drawn from inside it.
    #[test]
    fn idle_frames_do_nothing_and_a_move_rewrites_one_instance() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut w = world(
            r#"{"type":"playerstart","pos":[0,0,0],"properties":{"name":"S","id":"s"}},
               {"type":"prop_physics","pos":[100,0,0],"properties":{"name":"A","id":"a","render_mode":"model","model_path":"assets/models/Oil_Drum.obj"}},
               {"type":"prop_physics","pos":[200,0,0],"properties":{"name":"B","id":"b","render_mode":"model","model_path":"assets/models/Oil_Drum.obj"}}"#,
        );
        let mut t = EntityTable::default();
        t.begin_frame(&w, None);
        let mut m = Models::new(&root);
        m.blocking = true;
        let far = [0.0, 500.0, 0.0];
        assert!(m.update(&t, false, far, None));
        assert_eq!(m.instances.len(), 3, "the two drums and the start's sign");
        let drums = m
            .runs
            .iter()
            .find(|r| r.class == OPAQUE)
            .expect("an opaque run");
        assert_eq!(drums.instances, 0..2);
        let plan = m.plan_version;
        // Idle: nothing read, nothing to upload.
        t.begin_frame_changes(&w, None, &[]);
        assert!(!m.update(&t, false, far, None));
        assert_eq!((m.rows_read, m.dirty.len(), m.plan_version), (0, 0, plan));
        // B moves: its instance alone.
        let b = w.things.handle(2);
        w.set_thing_pos(b, fio_math::DVec3::from_array([250.0, 0.0, 0.0]));
        t.begin_frame_changes(&w, None, &[b.slot]);
        assert!(m.update(&t, false, far, None));
        assert_eq!((m.dirty.as_slice(), m.plan_version), (&[1u32][..], plan));
        assert_eq!(m.instances[1].model[3][0], 250.0);
        // The eye steps into the sign: it is no longer drawn.
        m.dirty.clear();
        assert!(m.update(&t, false, [0.0, 10.0, 0.0], None));
        assert_eq!(m.instances.len(), 2);
    }

    #[test]
    fn console_pick_tints_only_the_picked_model_and_tracks_changes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let w = world(
            r#"{ "type":"playerstart","pos":[0,0,0],"properties":{"name":"S","id":"s"}},
               { "type":"prop_physics","pos":[100,0,0],"properties":{"name":"A","id":"a","render_mode":"model","model_path":"assets/models/Oil_Drum.obj"}},
               { "type":"prop_physics","pos":[200,0,0],"properties":{"name":"B","id":"b","render_mode":"model","model_path":"assets/models/Oil_Drum.obj"}}"#,
        );
        let mut table = EntityTable::default();
        table.begin_frame(&w, None);
        let mut models = Models::new(&root);
        models.blocking = true;

        assert!(models.update_picked(&table, false, [0.0, 500.0, 0.0], None, Some(2)));
        let a = models.row_instance[1] as usize;
        let b = models.row_instance[2] as usize;
        assert_ne!(a, u32::MAX as usize);
        assert_ne!(b, u32::MAX as usize);
        assert_eq!(models.instances[a].pick, [0.0; 4]);
        assert_eq!(models.instances[b].pick, [1.0, 0.55, 0.1, 0.65]);

        // Switching the pick moves the tint to A without rebuilding model
        // geometry or changing the underlying entity table.
        assert!(models.update_picked(&table, false, [0.0, 500.0, 0.0], None, Some(1)));
        assert_eq!(models.instances[a].pick, [1.0, 0.55, 0.1, 0.65]);
        assert_eq!(models.instances[b].pick, [0.0; 4]);

        assert!(models.update_picked(&table, false, [0.0, 500.0, 0.0], None, None));
        assert_eq!(models.instances[a].pick, [0.0; 4]);
        assert_eq!(models.instances[b].pick, [0.0; 4]);
    }

    #[test]
    fn the_spawn_sign_is_not_drawn_from_inside() {
        assert!(editor_model_around([0.0, 0.0, 0.0], [10.0, 60.0, -30.0]));
        assert!(!editor_model_around([0.0, 0.0, 0.0], [40.0, 0.0, 0.0]));
    }
}

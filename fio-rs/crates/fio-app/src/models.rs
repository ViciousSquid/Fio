//! The model pass's data (`renderer/forward/passes.py::draw_models_instanced`,
//! `_model_plan`, `instancing.py::_fill_model_instance_stream`,
//! `core/entity_rows.py::_entity_visible`, `core/resources.py::load_model`;
//! Advanced's the same): every entity row drawn as a model -- a Prop, a
//! prop_physics, a monster or editor model, debris -- from the entity
//! table's columns, its model loaded once per path in the background.
//!
//! * **Models** ([`ModelCache`]): a recipe's `model_path` is read, parsed
//!   and laid out on a loader thread (its files read in turn, parsed on the
//!   background pool), once per path for the session, as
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
//!   (`sort_into_runs`), one [`ModelInstance`] each. A frame re-plans only
//!   when a row joins or leaves a class or changes recipe, a model arrives
//!   or Edit/Play toggles; otherwise only the rows the entity table says it
//!   wrote (`EntityTable::changes_since`: the things journal's rows, a
//!   body's blended pose, a fade) are rewritten, and only they are
//!   uploaded. An idle frame does three compares.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::mpsc;

use fio_sim::entity_rows::{render_kind, ENT_EDITOR_MODEL, ENT_MONSTER, KIND_MODEL};
use fio_sim::entity_table::EntityTable;

use crate::model_glb;
use crate::model_obj::{self, AssetSource, Mesh, ModelVertex, TexRef};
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
    /// [`ModelCache`] id of its model.
    pub model: u32,
    /// Its instances in [`Models::instances`].
    pub instances: Range<u32>,
    /// Vertices drawn opaque, then those drawn blended (clear groups).
    pub opaque: Range<u32>,
    pub clear: Range<u32>,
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
    tx: Option<mpsc::Sender<(u32, String)>>,
    rx: Option<mpsc::Receiver<Loaded>>,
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
            loading: 0,
            asked: 0,
            last: 0,
            missed: Default::default(),
            version: 0,
        }
    }

    /// The id of the model at `path`, starting its load the first time.
    pub fn request(&mut self, path: &str) -> u32 {
        if let Some(&id) = self.ids.get(path) {
            return id;
        }
        let id = self.models.len() as u32;
        self.ids.insert(path.to_string(), id);
        self.models.push(Model::Loading);
        self.wires.push(None);
        if self.tx.is_none() {
            let (tx, jobs) = mpsc::channel();
            let (done, rx) = mpsc::channel();
            let root = self.root.clone();
            let missed = self.missed.clone();
            std::thread::Builder::new()
                .name("fio-models".into())
                .spawn(move || loader(root, jobs, done, missed))
                .expect("spawn the model loader");
            self.tx = Some(tx);
            self.rx = Some(rx);
        }
        let sent = self
            .tx
            .as_ref()
            .is_some_and(|tx| tx.send((id, path.to_string())).is_ok());
        if sent {
            self.asked = if self.loading == 0 { 1 } else { self.asked + 1 };
            self.loading += 1;
        } else {
            self.models[id as usize] = Model::Failed;
        }
        id
    }

    /// As `Textures::forget`: read again when next asked for.
    pub fn forget(&mut self, gone: impl Fn(&str) -> bool) {
        let models = &self.models;
        self.ids.retain(|path, id| !gone(path) && !matches!(models[*id as usize], Model::Failed));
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
        let name = self.ids.iter().find(|(_, id)| come > 0 && **id == self.last);
        self.loading().then(|| (come, self.asked, name.map_or("", |(p, _)| p.as_str())))
    }

    /// Every model read: its path and, unless it has too much of one, its
    /// wireframe.
    pub fn paths(&self) -> impl Iterator<Item = (&str, Option<&std::sync::Arc<Wire>>)> {
        self.ids.iter().map(|(p, &id)| (p.as_str(), self.wires[id as usize].as_ref()))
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

/// A model read on the loader thread, before its mesh is laid out.
enum Staged {
    /// An OBJ: its file, parsed text, materials and their textures.
    Obj(
        model_obj::ObjData,
        Vec<(String, model_obj::MtlMaterial)>,
        Vec<Option<TexRef>>,
    ),
    /// A glTF: parsed (its buffers read), its materials' textures resolved.
    Gltf(fio_format::gltf::Gltf, Vec<Option<TexRef>>),
}

/// The loader thread: takes the paths asked for in batches; reads each
/// model's files in turn (the archives are indexed once, here), parses and
/// lays out the batch on the background pool. A glTF is parsed as it is
/// read (the buffers and images it names are read beside it); an OBJ's
/// text is parsed on the pool, then its material library read.
fn loader(
    root: std::path::PathBuf,
    jobs: mpsc::Receiver<(u32, String)>,
    done: mpsc::Sender<Loaded>,
    missed: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    enum Read {
        Obj(String, String),
        Gltf(fio_format::gltf::Gltf, Vec<Option<TexRef>>),
    }
    let mut assets = fio_sim::assets::Assets::new(&root);
    while let Ok(first) = jobs.recv() {
        let mut batch = vec![first];
        batch.extend(jobs.try_iter());
        // The files, read in turn.
        let read: Vec<(u32, Option<Read>)> = batch
            .into_iter()
            .map(|(id, path)| {
                let file = model_obj::model_file(&mut assets, &root, &path);
                if file.is_none() {
                    missed
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(path.clone());
                }
                let read = file.and_then(|f| {
                    let bytes = assets.bytes(&f)?;
                    if model_glb::is_gltf(&f) {
                        let g = model_glb::parse(&mut assets, &f, &bytes)?;
                        let tex = model_glb::textures(&mut assets, &f, &g);
                        return Some(Read::Gltf(g, tex));
                    }
                    (bytes.len() <= model_obj::MAX_OBJ_FILE_BYTES).then_some(())?;
                    Some(Read::Obj(f, String::from_utf8(bytes).ok()?))
                });
                (id, read)
            })
            .collect();
        // The OBJ text parsed on every core.
        let parsed = fio_par::background(|| {
            fio_par::map_owned(read, 1, |(id, read)| {
                let parsed = read.and_then(|r| match r {
                    Read::Obj(file, text) => Some(Ok((file, model_obj::parse_obj(&text)?))),
                    Read::Gltf(g, tex) => Some(Err((g, tex))),
                });
                (id, parsed)
            })
        });
        // The OBJ material libraries and textures, read in turn.
        let staged: Vec<(u32, Option<Staged>)> = parsed
            .into_iter()
            .map(|(id, parsed)| {
                let staged = parsed.map(|p| match p {
                    Err((g, tex)) => Staged::Gltf(g, tex),
                    Ok((file, d)) => {
                        let materials = model_obj::load_materials(&mut assets, &file, &d);
                        let refs: Vec<Option<TexRef>> = materials
                            .iter()
                            .map(|(_, m)| {
                                m.texture
                                    .as_deref()
                                    .map(|t| model_obj::resolve_texture(&mut assets, &m.mtl_dir, t))
                            })
                            .collect();
                        Staged::Obj(d, materials, refs)
                    }
                });
                (id, staged)
            })
            .collect();
        // Laid out on every core.
        let meshes = fio_par::background(|| {
            fio_par::map_owned(staged, 1, |(id, staged)| {
                let mesh = staged.and_then(|staged| {
                    let mesh = match staged {
                        Staged::Gltf(g, tex) => model_glb::build_mesh(&g, &tex),
                        Staged::Obj(d, materials, refs) => {
                            model_obj::build_mesh(&d, &materials, |dir, name| {
                                materials
                                    .iter()
                                    .zip(&refs)
                                    .find_map(|((_, m), r)| {
                                        (m.mtl_dir == dir && m.texture.as_deref() == Some(name))
                                            .then(|| r.clone())
                                    })
                                    .flatten()
                                    .unwrap_or(TexRef {
                                        direct: None,
                                        name: name.to_string(),
                                        embedded: None,
                                    })
                            })
                        }
                    };
                    (!mesh.vertices.is_empty()).then_some(mesh)
                });
                let wire = mesh.as_ref().and_then(Wire::of).map(std::sync::Arc::new);
                (id, mesh, wire)
            })
        });
        for m in meshes {
            if done.send(m).is_err() {
                return;
            }
        }
    }
}

/// [`AssetSource`] for loads made on this thread (tests, tools).
pub fn load_now(
    assets: &mut fio_sim::assets::Assets,
    root: &std::path::Path,
    path: &str,
) -> Option<Mesh> {
    let file = model_obj::model_file(assets, root, path)?;
    if model_glb::is_gltf(&file) {
        return model_glb::load_glb(assets, &file);
    }
    model_obj::load_obj(assets as &mut dyn AssetSource, &file)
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
    /// The rows of some class, in order: all a plan goes over.
    live: Vec<u32>,
    /// The row of each instance.
    instance_row: Vec<u32>,
    pub runs: Vec<Run>,
    pub instances: Vec<ModelInstance>,
    /// Which instances are monsters (a reflection probe leaves them out).
    pub monsters: Vec<bool>,
    /// Bumped when the runs (and with them every instance) are rebuilt.
    pub plan_version: u64,
    /// Instances rewritten since the GPU last took them (a plan rebuild
    /// uploads all of them instead).
    pub dirty: Vec<u32>,
    /// Bumped by any change to what the pass draws (its redraw key).
    pub version: u64,
    /// Rows looked at by the last update (tests: 0 on an idle frame).
    pub rows_read: usize,
}

impl Models {
    pub fn new(root: &std::path::Path) -> Models {
        Models {
            cache: ModelCache::new(root),
            blocking: false,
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
            live: Vec::new(),
            instance_row: Vec::new(),
            runs: Vec::new(),
            monsters: Vec::new(),
            instances: Vec::new(),
            plan_version: 0,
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
        self.live.clear();
        self.instance_row.clear();
        self.runs.clear();
        self.instances.clear();
        self.dirty.clear();
        self.plan_version += 1;
        self.version += 1;
    }

    /// The model a recipe draws (`EntityTable::model_recipe_id`).
    pub fn model_of(&self, recipe: i32) -> Option<u32> {
        self.recipe_model.get(usize::try_from(recipe).ok()?).copied()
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
        let _stage = fio_prof::count::stage("models (scene)");
        self.rows_read = 0;
        // Recipes seen for the first time: their models are asked for.
        let recipes = table.model_recipes();
        while self.recipe_model.len() < recipes.len() {
            let r = &recipes[self.recipe_model.len()];
            let id = self.cache.request(&r.path);
            self.recipe_model.push(id);
            self.recipe_draw.push(None);
        }
        if self.blocking && self.cache.loading() {
            self.cache.wait();
        }
        self.cache.poll();
        let cache_version = self.cache.version;
        let version = table.version();
        // The rows written since the last plan; every one the first time, or
        // when Play starts or ends (another set of kinds is drawn).
        let seen = self.seen.filter(|s| s.1 == play);
        let mut full = seen.is_none_or(|(_, _, c, picked)| c != cache_version || picked != picked_slot);
        match seen.and_then(|s| table.changes_since(s.0)) {
            None => {
                self.find_rows(table, play);
                full = true;
            }
            Some(rows) => {
                fio_prof::count::rows(rows.len());
                for &row in rows {
                    let row = row as usize;
                    self.rows_read += 1;
                    full |= self.file_row(table, row, play);
                    let at = self.row_instance[row];
                    if at != u32::MAX && !full {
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
            self.plan(table, eye, picked_slot);
            self.version += 1;
            return true;
        }
        if !self.dirty.is_empty() {
            self.version += 1;
            return true;
        }
        false
    }

    /// `_entity_visible`'s class of one visible row: not a model row
    /// (`classify_slots`), no recipe, or fading / editor / opaque.
    /// Draw none of `rows`: what the editor's view filters hide.
    pub fn leave_out(&mut self, rows: &std::collections::HashSet<u32>) {
        if self.left_out != *rows {
            self.left_out.clone_from(rows);
            self.seen = None;
        }
    }

    /// Every row's class and recipe, and the live ones.
    fn find_rows(&mut self, table: &EntityTable, play: bool) {
        let n = table.count();
        fio_prof::count::rows(n);
        self.live.clear();
        self.instance_row.clear();
        self.row_class.clear();
        self.row_recipe.clear();
        self.row_instance.clear();
        self.row_instance.resize(n, u32::MAX);
        for row in 0..n {
            let class = self.classify(table, row, play);
            self.row_class.push(class);
            self.row_recipe.push(table.model_recipe_id(row));
            if class != NONE {
                self.live.push(row as u32);
            }
        }
    }

    /// The rows as filed, against every row gone over.
    #[cfg(debug_assertions)]
    pub(crate) fn check(&self, table: &EntityTable) {
        let Some((version, play, _, _)) = self.seen.filter(|s| s.0 == table.version()) else {
            return;
        };
        let mut live = Vec::new();
        for row in 0..table.count() {
            let class = self.classify(table, row, play);
            assert_eq!(self.row_class[row], class, "row {row} at {version}");
            assert_eq!(self.row_recipe[row], table.model_recipe_id(row));
            if class != NONE {
                live.push(row as u32);
            }
            let at = self.row_instance[row];
            assert!(at == u32::MAX || self.instance_row[at as usize] == row as u32);
        }
        assert_eq!(self.live, live, "the model rows");
        assert_eq!(self.instances.len(), self.instance_row.len());
        for (i, &row) in self.instances.iter().zip(&self.instance_row) {
            let row = row as usize;
            assert_eq!(*i, instance(table, row, i.mat, i.pick != [0.0; 4]), "row {row}");
        }
    }

    /// A written row's class and recipe; whether that is another run's.
    fn file_row(&mut self, table: &EntityTable, row: usize, play: bool) -> bool {
        let now = (self.classify(table, row, play), table.model_recipe_id(row));
        if now == (self.row_class[row], self.row_recipe[row]) {
            return false;
        }
        (self.row_class[row], self.row_recipe[row]) = now;
        match self.live.binary_search(&(row as u32)) {
            Ok(at) if now.0 == NONE => drop(self.live.remove(at)),
            Err(at) if now.0 != NONE => self.live.insert(at, row as u32),
            _ => {}
        }
        true
    }

    fn classify(&self, table: &EntityTable, row: usize, play: bool) -> u8 {
        if !table.is_visible(row) || self.left_out.contains(&(row as u32)) {
            return NONE;
        }
        let bits = table.class_bits(row);
        if render_kind(bits, table.hidden(row), !play) & KIND_MODEL == 0
            || table.model_recipe_id(row) < 0
        {
            return NONE;
        }
        if table.render_alpha(row) < 1.0 {
            FADING
        } else if bits & ENT_EDITOR_MODEL != 0 {
            EDITOR
        } else {
            OPAQUE
        }
    }

    fn editor_inside(&self, table: &EntityTable, eye: [f64; 3]) -> Vec<u32> {
        fio_prof::count::rows(self.editor_rows.len());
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
        fio_prof::count::rows(recipes.len());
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
            if let Some(manual) = &recipe.texture {
                let tex = textures
                    .as_deref_mut()
                    .map_or(crate::textures::MISSING, |t| t.resolve_manual(manual));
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
                let (colour, tex, textured) = match &g.texture {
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
                    colour: [colour[0], colour[1], colour[2], g.alpha],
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
    fn plan(&mut self, table: &EntityTable, eye: [f64; 3], picked_slot: Option<u32>) {
        fio_prof::count::rows(self.live.len());
        for row in self.instance_row.drain(..) {
            self.row_instance[row as usize] = u32::MAX;
        }
        self.editor_rows.clear();
        let mut classes: [Vec<(i32, usize)>; 3] = Default::default();
        for &row in &self.live {
            let row = row as usize;
            let class = self.row_class[row];
            if class == EDITOR {
                self.editor_rows.push(row as u32);
                if editor_model_around(table.pos(row), eye) {
                    continue;
                }
            }
            classes[class as usize].push((self.row_recipe[row], row));
        }
        self.inside = self.editor_inside(table, eye);
        self.runs.clear();
        self.instances.clear();
        self.monsters.clear();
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
                        self.instance_row.push(row as u32);
                        self.monsters.push(table.class_bits(row) & ENT_MONSTER != 0);
                        self.instances.push(instance(
                            table,
                            row,
                            draw.mat,
                            picked_slot == Some(row as u32),
                        ));
                    }
                    self.runs.push(Run {
                        class: class as u8,
                        model: draw.model,
                        instances: first..self.instances.len() as u32,
                        opaque: draw.opaque.clone(),
                        clear: draw.clear.clone(),
                    });
                }
                i = j;
            }
        }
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
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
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
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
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

//! The editor's view of models' collision (`engine/logic_collision.py`, the
//! parts the property editor and the collision overlay read): a model
//! file's triangles (`_model_file_mesh`), its simplified collision
//! (`simple_collision`: its collision file's pieces, else generated), the
//! pieces Edit starts from (`collision_edit._start_pieces`) and the
//! collision records of chosen Props (`build_model_collision_brushes`) as
//! the overlay's lines (`overlay_geometry.collision_wireframes`).
//!
//! Each model is read once per version of its file (and of its collision
//! file), as Python keys `_MODEL_MESHES` and `_SIMPLE_MESHES` on
//! `asset_stamp`; a Prop's lines are built again only when it or its
//! collision settings change.

use crate::collision::{self, Record, Source, Wire};
use fio_json::{Map, Value};
use fio_physics::collision_file as cf;
use fio_physics::collision_simplify::V3;
use fio_physics::collision_simplify::SimpleMesh;
use fio_physics::model_mesh::{model_mesh, simple_collision, ModelMesh, PlacedMesh, SimpleSource};
use fio_sim::assets::Assets;
use fio_sim::obj_bounds::ModelBounds;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

/// `simple_collision(model_path)`: the mesh a Simplified Prop collides as
/// (`None`: its model's own triangles), where it comes from, and the
/// candidate read or generated even when unusable (what Edit starts from).
#[derive(Clone, Debug, Default)]
pub struct Simple {
    pub mesh: Option<Arc<SimpleMesh>>,
    pub source: Source,
    pub candidate: Option<Arc<SimpleMesh>>,
}

/// Each Prop's records' lines by key, with the stamp they were built at.
type Built = HashMap<u64, ((u64, bool), Vec<collision::Lines>)>;

/// A file's version: its modification time when loose (an archive member
/// does not change while the editor runs).
type Stamp = Option<SystemTime>;

pub struct ModelCollision {
    assets: Assets,
    bounds: ModelBounds,
    meshes: HashMap<String, (Stamp, Option<Arc<ModelMesh>>)>,
    simple: HashMap<String, (Stamp, Stamp, Simple)>,
    /// Each Prop's records and lines, with what they were built from.
    built: Built,
    built_all: Built,
}

/// `model_file_path`: forward slashes.
pub fn model_file_path(model_path: &str) -> String {
    model_path.replace('\\', "/")
}

fn floats3(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array().filter(|a| a.len() >= 3)?;
    let f = |v: &Value| fio_geometry::py::py_float(v);
    Some([f(&a[0])?, f(&a[1])?, f(&a[2])?])
}

/// The Prop's `scale` as three numbers (a number is uniform).
fn scale_of(p: &Map) -> Option<[f64; 3]> {
    match p.get("scale") {
        None => Some([1.0; 3]),
        Some(v @ (Value::Int(_) | Value::Float(_))) => Some([fio_geometry::py::py_float(v)?; 3]),
        Some(v) => floats3(v),
    }
}

fn truthy(p: &Map, key: &str, default: bool) -> bool {
    p.get(key).map_or(default, Value::truthy)
}

fn text(p: &Map, key: &str, default: &str) -> String {
    match p.get(key) {
        None | Some(Value::Null) => default.to_string(),
        Some(v) => fio_logic::pystr::py_str(v),
    }
}

impl ModelCollision {
    pub fn new(root: &Path) -> ModelCollision {
        ModelCollision {
            assets: Assets::new(root),
            bounds: ModelBounds::default(),
            meshes: HashMap::new(),
            simple: HashMap::new(),
            built: HashMap::new(),
            built_all: HashMap::new(),
        }
    }

    pub fn root(&self) -> &Path {
        self.assets.root()
    }

    fn stamp(&self, rel: &str) -> Stamp {
        std::fs::metadata(self.assets.root().join(rel)).and_then(|m| m.modified()).ok()
    }

    /// `resolved_model_path(model_path)`: under `assets/models` when it
    /// names one there, as given otherwise.
    pub fn resolved_model_path(&mut self, model_path: &str) -> String {
        let path = model_file_path(model_path);
        let under = format!("assets/models/{path}");
        if self.assets.exists(&under) {
            under
        } else {
            path
        }
    }

    /// `collision_path(model_path)`: the model's collision file.
    pub fn collision_path(&mut self, model_path: &str) -> String {
        cf::collision_path_of(&self.resolved_model_path(model_path))
    }

    /// `_model_file_mesh(model_path)`: the model's triangles in its own
    /// space, or `None`.
    pub fn model_mesh(&mut self, model_path: &str) -> Option<Arc<ModelMesh>> {
        let path = model_file_path(model_path);
        if path.is_empty() {
            return None;
        }
        let full = self.resolved_model_path(&path);
        let stamp = self.stamp(&full);
        if let Some((s, m)) = self.meshes.get(&path) {
            if *s == stamp {
                return m.clone();
            }
        }
        let mesh = self.assets.bytes(&full).and_then(|b| model_mesh(&path, &b)).map(Arc::new);
        self.meshes.insert(path, (stamp, mesh.clone()));
        mesh
    }

    /// `simple_collision(model_path)`.
    pub fn simple_collision(&mut self, model_path: &str) -> Simple {
        let path = model_file_path(model_path);
        if path.is_empty() {
            return Simple::default();
        }
        let full = self.resolved_model_path(&path);
        let file = cf::collision_path_of(&full);
        let stamps = (self.stamp(&full), self.stamp(&file));
        if let Some((a, b, s)) = self.simple.get(&path) {
            if (*a, *b) == stamps {
                return s.clone();
            }
        }
        let found = self.read_simple(&path, &file);
        self.simple.insert(path, (stamps.0, stamps.1, found.clone()));
        found
    }

    /// `_read_simple_mesh`: the collision file's pieces, else the model
    /// simplified (`fio_physics::model_mesh::simple_collision`).
    fn read_simple(&mut self, path: &str, file: &str) -> Simple {
        let pieces = self.assets.bytes(file).and_then(|bytes| match cf::parse_pieces(&bytes) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[Collision] Cannot read {file}: {e}");
                None
            }
        });
        // The model is read only when the file gives no pieces.
        let model = if pieces.is_some() { None } else { self.model_mesh(path) };
        let s = simple_collision(pieces.as_deref(), model.as_deref());
        let source = match s.source {
            SimpleSource::File => Source::File,
            SimpleSource::Generated => Source::Generated,
            SimpleSource::Unusable => Source::Unusable,
            SimpleSource::None => Source::None,
        };
        Simple { mesh: s.mesh, source, candidate: s.candidate }
    }

    /// `(source, pieces)` for the Collision tab's status line.
    pub fn status(&mut self, model_path: &str) -> (Source, usize) {
        let s = self.simple_collision(model_path);
        (s.source, s.candidate.as_ref().map_or(0, |c| c.pieces.len()))
    }

    /// `_start_pieces`: the candidate's pieces, else one box around the
    /// model's vertices, else none.
    pub fn start_pieces(&mut self, model_path: &str) -> Vec<Vec<V3>> {
        let s = self.simple_collision(model_path);
        if let Some(c) = s.candidate.filter(|c| !c.pieces.is_empty()) {
            return c.pieces.clone();
        }
        let Some(model) = self.model_mesh(model_path).filter(|m| !m.vertices.is_empty()) else {
            return Vec::new();
        };
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for v in &model.vertices {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
        let corner = |b: usize| {
            [
                if b & 4 != 0 { hi[0] } else { lo[0] },
                if b & 2 != 0 { hi[1] } else { lo[1] },
                if b & 1 != 0 { hi[2] } else { lo[2] },
            ]
        };
        vec![(0..8).map(corner).collect()]
    }

    /// `build_model_collision_brushes(things=[thing])` in the editor, as
    /// the overlay reads its records. `kind` is the entity's type token,
    /// `edited` the Props whose pieces are in the scene.
    pub fn records(&mut self, kind: &str, pos: [f64; 3], p: &Map, edited: &HashSet<String>) -> Vec<Record> {
        let model_path = text(p, "model_path", "");
        if model_path.is_empty() || !p.get("model_path").is_some_and(Value::truthy) {
            return Vec::new();
        }
        // Only a prop_physics is ever a body (physics on, as the editor's
        // session runtime has it).
        let physics = (kind == "propphysics" || text(p, "type", "") == "prop_physics") && truthy(p, "physics_enabled", true);
        if truthy(p, "no_collision", false) && !physics {
            return Vec::new();
        }
        let Some(scale) = scale_of(p) else { return Vec::new() };
        if !pos.iter().chain(&scale).all(|v| v.is_finite()) {
            return Vec::new();
        }
        let rotation = match p.get("rotation") {
            None => Some([0.0; 3]),
            Some(v) => floats3(v),
        };
        let mut shape = text(p, "collision_shape", "aabb").to_lowercase();
        if shape != "mesh" && shape != "simple" {
            shape = "aabb".into();
        }
        if shape == "simple" && !physics && edited.contains(&collision::id_text(p)) {
            return Vec::new(); // its pieces' brushes collide instead
        }
        // A non-zero explicit collision_size always forces a custom AABB.
        let size = p
            .get("collision_size")
            .and_then(Value::as_array)
            .filter(|a| a.len() == 3)
            .and_then(|a| Some([fio_geometry::py::py_float(&a[0])?, fio_geometry::py::py_float(&a[1])?, fio_geometry::py::py_float(&a[2])?]))
            .filter(|s| s.iter().any(|v| *v != 0.0));
        if let Some(size) = size {
            return vec![Record::Aabb { pos, size }];
        }
        if text(p, "render_mode", "model").to_lowercase() == "billboard" {
            return Vec::new();
        }
        let path = model_file_path(&model_path);
        let basis = cf::model_basis(rotation, scale);
        if shape != "aabb" {
            let local = if shape == "simple" { self.simple_collision(&path).mesh } else { None };
            let placed = match &local {
                Some(m) => PlacedMesh::place(&m.vertices, &m.triangles, pos, &basis),
                None => self.model_mesh(&path).and_then(|m| PlacedMesh::of_model(&m, pos, &basis)),
            };
            // As the overlay reads them: `np.asarray(..., float32)`.
            let corners: Vec<[[f32; 3]; 3]> =
                placed.map(|m| m.corners.iter().map(|c| c.map(|p| p.map(|v| v as f32))).collect()).unwrap_or_default();
            if !corners.is_empty() {
                return vec![Record::Mesh { corners, simple: shape == "simple" && local.is_some() }];
            }
        }
        // AABB, or the fallback for a model with no triangles.
        let bounds = self.bounds.get(&mut self.assets, &path);
        let (centre, size) = model_world_box(bounds, pos, &basis);
        if !centre.iter().chain(&size).all(|v| v.is_finite()) {
            return Vec::new();
        }
        vec![Record::Aabb { pos: centre, size }]
    }

    /// The lines of `things` (`(key, stamp, kind, pos, properties)`: the
    /// key names the Prop between calls, the stamp moves whenever it
    /// changed), each Prop's records built again only when its stamp moved
    /// (the selected Props, the Properties' Show).
    pub fn wire<'a>(
        &mut self,
        things: impl IntoIterator<Item = (u64, u64, &'a str, [f64; 3], &'a Map)>,
        edited: &HashSet<String>,
        mode: collision::VisMode,
    ) -> Wire {
        let mut cache = std::mem::take(&mut self.built);
        let wire = self.wire_in(&mut cache, things, edited, mode);
        self.built = cache;
        wire
    }

    /// [`ModelCollision::wire`] for every Prop (the console's overlay), in
    /// a cache of its own.
    pub fn wire_all<'a>(
        &mut self,
        things: impl IntoIterator<Item = (u64, u64, &'a str, [f64; 3], &'a Map)>,
        edited: &HashSet<String>,
        mode: collision::VisMode,
    ) -> Wire {
        let mut cache = std::mem::take(&mut self.built_all);
        let wire = self.wire_in(&mut cache, things, edited, mode);
        self.built_all = cache;
        wire
    }

    fn wire_in<'a>(
        &mut self,
        cache: &mut Built,
        things: impl IntoIterator<Item = (u64, u64, &'a str, [f64; 3], &'a Map)>,
        edited: &HashSet<String>,
        mode: collision::VisMode,
    ) -> Wire {
        let mut wire = Wire::default();
        let mut seen = HashSet::new();
        for (key, stamp, kind, pos, p) in things {
            let stamp = (stamp, edited.contains(&collision::id_text(p)));
            if !matches!(cache.get(&key), Some((s, _)) if *s == stamp) {
                let lines =
                    self.records(kind, pos, p, edited).iter().filter_map(|r| collision::record_lines(r, collision::outline_lines)).collect();
                cache.insert(key, (stamp, lines));
            }
            if let Some((_, lines)) = cache.get(&key) {
                for l in lines.iter().filter(|l| mode.draws_kind(l.aabb)) {
                    wire.push(l);
                }
            }
            seen.insert(key);
        }
        cache.retain(|k, _| seen.contains(k));
        wire
    }

    /// Forget every Prop's records (a collision file was written).
    pub fn forget_built(&mut self) {
        self.built.clear();
        self.built_all.clear();
    }
}

/// `model_world_box(bounds, pos, rotation, scale)`: `(centre, size)` of the
/// world AABB around the model's turned bounds (the 64-unit cube when it
/// has none).
pub fn model_world_box(bounds: Option<([f64; 3], [f64; 3])>, pos: [f64; 3], basis: &cf::Mat3) -> ([f64; 3], [f64; 3]) {
    let (low, high) = bounds.unwrap_or(([-32.0; 3], [32.0; 3]));
    let mid: [f64; 3] = std::array::from_fn(|k| (low[k] + high[k]) * 0.5);
    let half: [f64; 3] = std::array::from_fn(|k| (high[k] - low[k]) * 0.5);
    let mut centre = [0.0; 3];
    let mut size = [0.0; 3];
    for i in 0..3 {
        centre[i] = pos[i] + (basis[i][0] * mid[0] + basis[i][1] * mid[1] + basis[i][2] * mid[2]);
        size[i] = (basis[i][0].abs() * half[0] + basis[i][1].abs() * half[1] + basis[i][2].abs() * half[2]) * 2.0;
    }
    (centre, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }

    fn drum(kind: &str, shape: &str) -> Map {
        let text = format!(
            r#"{{"type": "{kind}", "model_path": "assets/models/Oil_Drum.obj", "collision_shape": "{shape}",
                "physics_enabled": true, "rotation": [0.0, 30.0, 0.0], "scale": 1.5, "id": "d"}}"#
        );
        match fio_json::parse(&text).unwrap() {
            Value::Object(m) => m,
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_drum_has_generated_pieces_to_start_from() {
        let mut mc = ModelCollision::new(&root());
        assert_eq!(mc.resolved_model_path("Oil_Drum.obj"), "assets/models/Oil_Drum.obj");
        let (source, pieces) = mc.status("assets/models/Oil_Drum.obj");
        assert_eq!(source, Source::Generated);
        assert!(pieces > 0);
        assert_eq!(mc.start_pieces("assets/models/Oil_Drum.obj").len(), pieces);
    }

    #[test]
    fn records_follow_the_collision_shape() {
        let mut mc = ModelCollision::new(&root());
        let none = HashSet::new();
        let at = [0.0, 0.0, 280.0];
        let simple = mc.records("propphysics", at, &drum("prop_physics", "simple"), &none);
        assert!(matches!(simple.as_slice(), [Record::Mesh { simple: true, .. }]));
        let mesh = mc.records("propphysics", at, &drum("prop_physics", "mesh"), &none);
        assert!(matches!(mesh.as_slice(), [Record::Mesh { simple: false, .. }]));
        let aabb = mc.records("propphysics", at, &drum("prop_physics", "aabb"), &none);
        assert!(matches!(aabb.as_slice(), [Record::Aabb { .. }]));
        let mut sized = drum("prop_physics", "simple");
        sized.insert("collision_size", fio_json::parse("[10, 20, 30]").unwrap());
        assert!(matches!(mc.records("propphysics", at, &sized, &none).as_slice(),
            [Record::Aabb { pos, size }] if *pos == at && *size == [10.0, 20.0, 30.0]));
        // A plain Prop whose pieces are being edited: the pieces stand in.
        let edited: HashSet<String> = ["d".to_string()].into();
        assert!(mc.records("prop", at, &drum("prop", "simple"), &edited).is_empty());
        assert!(!mc.records("propphysics", at, &drum("prop_physics", "simple"), &edited).is_empty());
        let mut sprite = drum("prop", "aabb");
        sprite.insert("render_mode", Value::from("billboard"));
        assert!(mc.records("prop", at, &sprite, &none).is_empty());
    }

    #[test]
    fn the_wire_is_green_outlines_and_cached_by_stamp() {
        let mut mc = ModelCollision::new(&root());
        let p = drum("prop_physics", "simple");
        let none = HashSet::new();
        let a = mc.wire([(1, 7, "propphysics", [0.0; 3], &p)], &none, collision::VisMode::All);
        assert!(!a.is_empty());
        assert!(a.runs.iter().all(|r| r.2 == collision::SIMPLE_COLOUR));
        assert_eq!(mc.built.len(), 1);
        let b = mc.wire([(1, 7, "propphysics", [0.0; 3], &p)], &none, collision::VisMode::All);
        assert_eq!(a.lines, b.lines);
        let moved = mc.wire([(1, 8, "propphysics", [5.0, 0.0, 0.0], &p)], &none, collision::VisMode::All);
        assert_eq!(moved.lines[0][0], a.lines[0][0] + 5.0);
        assert!(mc.wire(std::iter::empty(), &none, collision::VisMode::All).is_empty());
        assert!(mc.built.is_empty());
    }
}

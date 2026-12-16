//! A play session's model collision geometry, read once per model: the
//! model file's triangles, its simplified collision, and a Prop's placed
//! mesh.
//!
//! Python reference: `engine/logic_collision.py::LogicCollision`
//! (`_model_file_mesh` / `_read_model_file_mesh`, `simple_mesh` /
//! `simple_collision` / `_read_simple_mesh`, `_placed_mesh`,
//! `compute_model_collision_mesh`) and `engine/collision_file.py`
//! (`resolved_model_path`, `collision_path`, `load_pieces`). The parsing
//! and the geometry are `fio_physics::{model_mesh, collision_simplify,
//! collision_file}`; this is where they meet the session's assets.
//!
//! Python keeps what it read across sessions per file stamp
//! (`_MODEL_MESHES`, `_SIMPLE_MESHES`); here a session reads each model
//! once, keyed by path (a model file does not change during Play).

use std::collections::HashMap;
use std::sync::Arc;

use fio_json::Map;
use fio_physics::collision_file::{self as cf, PropFrame};
use fio_physics::model_mesh::{self, ModelMesh, PlacedMesh, SimpleCollision};

use crate::assets::Assets;
use crate::obj_bounds::model_file_path;

/// The Collision Shape a model Prop asks for (`collision_shape`): `aabb`
/// (and anything else), `mesh` or `simple`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Aabb,
    Mesh,
    Simple,
}

impl Shape {
    /// `str(props.get('collision_shape', 'aabb')).lower()`.
    pub fn of(props: &Map) -> Shape {
        let s = props.get("collision_shape").map(fio_logic::pystr::py_str).unwrap_or_default().to_lowercase();
        match s.as_str() {
            "mesh" => Shape::Mesh,
            "simple" => Shape::Simple,
            _ => Shape::Aabb,
        }
    }
}

/// The session's cache of model collision geometry.
#[derive(Default)]
pub struct ModelCollision {
    meshes: HashMap<String, Option<Arc<ModelMesh>>>,
    simple: HashMap<String, SimpleCollision>,
}

impl ModelCollision {
    /// `resolved_model_path`: `assets/models/<path>` when that is an
    /// asset, else the path as given.
    pub fn resolved(assets: &mut Assets, path: &str) -> String {
        let nested = format!("assets/models/{path}");
        if assets.exists(&nested) {
            nested
        } else {
            path.to_string()
        }
    }

    /// `_model_file_mesh(model_path)`.
    pub fn model(&mut self, assets: &mut Assets, model_path: &str) -> Option<Arc<ModelMesh>> {
        let path = model_file_path(model_path);
        if let Some(found) = self.meshes.get(&path) {
            return found.clone();
        }
        let full = Self::resolved(assets, &path);
        let found = assets.bytes(&full).and_then(|b| model_mesh::model_mesh(&path, &b)).map(Arc::new);
        self.meshes.insert(path, found.clone());
        found
    }

    /// `simple_collision(model_path)`.
    pub fn simple(&mut self, assets: &mut Assets, model_path: &str) -> SimpleCollision {
        let path = model_file_path(model_path);
        if path.is_empty() {
            return SimpleCollision { mesh: None, source: model_mesh::SimpleSource::None, candidate: None };
        }
        if let Some(found) = self.simple.get(&path) {
            return found.clone();
        }
        let cpath = cf::collision_path_of(&Self::resolved(assets, &path));
        let pieces = match assets.bytes(&cpath).map(|b| cf::parse_pieces(&b)) {
            Some(Ok(p)) => p,
            Some(Err(e)) => {
                eprintln!("[Collision] Cannot read {cpath}: {e}");
                None
            }
            None => None,
        };
        let model = if pieces.is_some() { None } else { self.model(assets, &path) };
        let mut found = model_mesh::simple_collision(pieces.as_deref(), model.as_deref());
        if found.source == model_mesh::SimpleSource::None && pieces.is_some() {
            // Pieces that make no mesh: the model's own, simplified.
            let model = self.model(assets, &path);
            found = model_mesh::simple_collision(None, model.as_deref());
        }
        self.simple.insert(path, found.clone());
        found
    }

    /// `_placed_mesh(thing, model_path, pos, scale, rot, simple)`: the
    /// model's triangles -- or, for `Simple`, its simplified mesh when it
    /// has a usable one -- where the Prop is. `None` when there are none
    /// (the Prop then collides as its box).
    pub fn placed(&mut self, assets: &mut Assets, model_path: &str, shape: Shape, pos: [f64; 3], props: &Map) -> Option<PlacedMesh> {
        if shape == Shape::Aabb || model_file_path(model_path).is_empty() {
            return None;
        }
        let frame = PropFrame::of(pos, props);
        if shape == Shape::Simple {
            if let Some(mesh) = self.simple(assets, model_path).mesh {
                return PlacedMesh::place(&mesh.vertices, &mesh.triangles, pos, &frame.basis);
            }
        }
        let model = self.model(assets, model_path)?;
        PlacedMesh::of_model(&model, pos, &frame.basis)
    }
}

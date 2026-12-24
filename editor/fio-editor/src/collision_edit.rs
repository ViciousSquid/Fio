//! Editing a model's collision as brushes (`editor/collision_edit.py`).
//!
//! **Edit** (a model's Collision tab) puts the Prop's collision into the
//! scene as clip brushes (`fio_physics::collision_file::piece_brush`), one
//! per convex piece: the pieces of the model's collision file, else the
//! generated ones, else one box around the model (the app finds them: it
//! reads the model and its collision file). They are ordinary brushes:
//! every brush tool edits them, with the usual undo and redo. While any are
//! in the scene, they collide in the Prop's place (a Simplified Prop's own
//! collision stands aside: [`edited_props`]).
//!
//! **Save** takes them back into the model's space and writes the model's
//! collision file, then takes them out of the scene. **Discard** takes them
//! out and writes nothing. Each is one undo step, like Edit.

use crate::editor::Editor;
use fio_json::{Map, Value};
use fio_physics::collision_file::{self as cf, PropFrame, PIECE_KEY};
use fio_world::{Handle, ObjectRef, World};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// What an Edit, Save or Discard did: the toast Python shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// `level='info'` / `'success'`.
    Info(String),
    Success(String),
    /// `is_error=True`.
    Error(String),
    /// Nothing to say (Discard with nothing to discard).
    Quiet,
}

impl Note {
    pub fn text(&self) -> &str {
        match self {
            Note::Info(t) | Note::Success(t) | Note::Error(t) => t,
            Note::Quiet => "",
        }
    }
}

/// `prop_id(thing)`: the Prop's id as text ("" when it has none).
pub fn prop_id(props: &Map) -> String {
    match props.get("id") {
        Some(v) if v.truthy() => fio_logic_str(v),
        _ => String::new(),
    }
}

fn fio_logic_str(v: &Value) -> String {
    match v {
        Value::Str(s) => s.to_string(),
        other => fio_json::dumps_compact(other),
    }
}

/// The brushes that are pieces of the Prop with id `id`
/// (`editing_pieces`), in brush order.
pub fn pieces_of(w: &World, id: &str) -> Vec<Handle> {
    if id.is_empty() {
        return Vec::new();
    }
    pieces(w)
        .filter(|&r| cf::is_piece(&w.brushes.records[r], Some(id)))
        .map(|r| w.brushes.handle(r))
        .collect()
}

/// The rows of the brushes that are pieces of any Prop.
fn pieces(w: &World) -> impl Iterator<Item = usize> + '_ {
    let flags = w.brushes.flags.iter().enumerate();
    flags
        .filter(|(_, f)| *f & fio_world::store::brush_flags::PIECE != 0)
        .map(|(r, _)| r)
}

/// The ids of the Props whose collision is being edited (the build of the
/// model collision skips a Simplified Prop among them: its pieces collide
/// instead).
pub fn edited_props(w: &World) -> HashSet<String> {
    pieces(w)
        .filter_map(|r| w.brushes.records[r].get(PIECE_KEY).map(fio_logic_str))
        .collect()
}

/// `owner_of(brush)`: the Prop whose collision the brush is a piece of.
pub fn owner_of(w: &World, brush: &Map) -> Option<Handle> {
    let key = brush
        .get(PIECE_KEY)
        .filter(|v| v.truthy())
        .map(fio_logic_str)?;
    let row = w.things.ids.iter().position(|id| **id == *key);
    row.map(|r| w.things.handle(r))
}

/// `save_pieces`' names: the collision file of the model at `resolved`
/// (`resolved_model_path`, relative to the Fio root) and the model's base
/// name.
pub fn collision_file_of(resolved: &str) -> (String, String) {
    let rel = cf::collision_path_of(resolved);
    let name = resolved.rsplit('/').next().unwrap_or(resolved).to_string();
    (rel, name)
}

impl Editor {
    /// `editing_pieces(thing)`.
    pub fn collision_pieces(&self, thing: Handle) -> Vec<Handle> {
        let Some(r) = self.world.things.row(thing) else {
            return Vec::new();
        };
        pieces_of(&self.world, &prop_id(&self.world.things.props[r]))
    }

    /// `start(thing)`: the Prop's collision into the scene as selected clip
    /// brushes, one undo step. `pieces` are what Edit starts from, in the
    /// model's space (`_start_pieces`); when its pieces are already in the
    /// scene they are selected instead.
    pub fn collision_edit(&mut self, thing: Handle, pieces: &[Vec<[f64; 3]>]) -> Note {
        let Some(r) = self.world.things.row(thing) else {
            return Note::Quiet;
        };
        let props = self.world.things.props[r].clone();
        if !props.get("model_path").is_some_and(Value::truthy) {
            return Note::Error("Only a Prop showing a model has collision to edit".into());
        }
        let existing = self.collision_pieces(thing);
        if !existing.is_empty() {
            self.set_selection(existing.iter().map(|&h| ObjectRef::Brush(h)));
            return Note::Quiet;
        }
        if pieces.is_empty() {
            return Note::Error("This model has no shape to make collision from".into());
        }
        // The pieces collide in the Prop's place only while it is Simplified.
        let mut after = props.clone();
        if !after.get("id").is_some_and(Value::truthy) {
            let id = self.new_id();
            after.insert("id", Value::Str(id));
        }
        after.insert("collision_shape", Value::Str("simple".into()));
        after.insert("no_collision", Value::Bool(false));
        let id = prop_id(&after);
        let label = match after.get("name") {
            Some(v) if v.truthy() => fio_logic_str(v),
            _ => "model".to_string(),
        };
        let p = self.world.things.pos[r];
        let frame = PropFrame::of([p.x, p.y, p.z], &after);
        let mut brushes: Vec<Map> = pieces
            .iter()
            .enumerate()
            .filter_map(|(i, piece)| {
                cf::piece_brush(
                    &frame.to_world(piece),
                    &id,
                    Some(&format!("{label} collision {}", i + 1)),
                )
            })
            .collect();
        if brushes.is_empty() {
            return Note::Error("This model's collision could not be made into brushes".into());
        }
        self.begin("Edit Collision");
        self.edit_thing(thing, |rec| {
            rec.insert("properties", Value::Object(after));
        });
        let mut made = Vec::with_capacity(brushes.len());
        for mut b in brushes.drain(..) {
            // The solver's caches are not part of the record.
            b.retain(|k, _| !fio_geometry::GEO_RUNTIME_KEYS.contains(&k));
            if !b.contains_key("id") {
                let id = self.new_id();
                b.insert("id", Value::Str(id));
            }
            let row = self.world.brushes.len();
            made.push(ObjectRef::Brush(self.insert_brush(row, b)));
        }
        self.set_selection(made.iter().copied());
        self.commit();
        Note::Info(format!(
            "Editing collision: {} piece(s). Edit them like any brush; Save or Discard on the model's Collision tab.",
            made.len()
        ))
    }

    /// `save(thing)`: the pieces into the model's collision file (`rel`
    /// under `root`, the model's base name `model_name` in it), then out of
    /// the scene, as one undo step.
    pub fn collision_save(
        &mut self,
        thing: Handle,
        root: &Path,
        rel: &str,
        model_name: &str,
    ) -> Note {
        let brushes = self.collision_pieces(thing);
        if brushes.is_empty() {
            return Note::Error("No collision is being edited for this model".into());
        }
        let Some(pieces) = self.collision_save_pieces(thing) else {
            return Note::Error("The collision pieces enclose nothing: not saved".into());
        };
        let text = cf::pieces_text(model_name, &pieces);
        if let Err(e) = write_atomic(&fio_format::user_files::to_write(root, rel), &text) {
            return Note::Error(format!("Could not save the collision file: {e}"));
        }
        self.remove_pieces(thing, &brushes, "Save Collision");
        Note::Success(format!(
            "Saved collision ({} piece(s)): {rel}",
            pieces.len()
        ))
    }

    /// `brushes_to_pieces(editing_pieces(thing), thing)`: what Save would
    /// write, in the model's space (`None` when they enclose nothing).
    pub fn collision_save_pieces(&self, thing: Handle) -> Option<Vec<Vec<[f64; 3]>>> {
        let r = self.world.things.row(thing)?;
        let brushes = self.collision_pieces(thing);
        let p = self.world.things.pos[r];
        let frame = PropFrame::of([p.x, p.y, p.z], &self.world.things.props[r]);
        let recs: Vec<&Map> = brushes
            .iter()
            .filter_map(|&h| self.world.brushes.row(h))
            .map(|r| &self.world.brushes.records[r])
            .collect();
        let pieces = cf::brushes_to_pieces(&recs, &frame, &fio_geometry::brush::Solve);
        (!pieces.is_empty()).then_some(pieces)
    }

    /// `discard(thing)`: the pieces out of the scene, nothing written.
    pub fn collision_discard(&mut self, thing: Handle) -> Note {
        let brushes = self.collision_pieces(thing);
        if brushes.is_empty() {
            return Note::Quiet;
        }
        self.remove_pieces(thing, &brushes, "Discard Collision");
        Note::Info("Collision edit discarded".into())
    }

    /// `_remove`: the pieces out, the Prop selected, one step.
    fn remove_pieces(&mut self, thing: Handle, brushes: &[Handle], label: &str) {
        self.begin(label);
        let pieces: Vec<ObjectRef> = brushes.iter().map(|&h| ObjectRef::Brush(h)).collect();
        self.remove_objs(&pieces);
        self.set_selection([ObjectRef::Thing(thing)]);
        self.commit();
    }
}

/// `save_pieces`' write: the folder made, a temporary file, then replaced.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

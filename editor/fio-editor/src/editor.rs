//! The editor model: one authoritative [`World`] plus what the Python keeps
//! beside it in `EditorState` / `MainWindow` (selection, history, grid,
//! clipboard, naming counters).
//!
//! Every edit goes through a transaction ([`Editor::begin`] /
//! [`Editor::commit`]) and four row primitives (insert, remove, edit a brush
//! record, edit an entity record), which is what makes undo complete: there
//! is no other write path to the world from here. Play runs on the same
//! `World` (`fio_sim::session::PlaySession`); nothing is exported.

use crate::delta::Patch;
use crate::grid::{Grid, ViewKind};
use crate::history::{Change, History, Kind, SelEntry, Step};
use crate::level_delta::LevelDelta;
use crate::placement;
use crate::pynum::{self, float};
use fio_entities::{EntityContext, Registry};
use fio_format::terrain_stamp;
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::journal;

/// `brush_groups.GROUP_KEY`.
pub(crate) const GROUP_KEY: &str = "brush_group";
use fio_world::{Handle, ObjectRef, World};
use std::collections::{BTreeSet, HashMap, HashSet};

use std::path::{Path, PathBuf};

/// The six box-face tags in the order a drawn brush lists them.
pub const FACE_TAGS: [&str; 6] = ["north", "south", "east", "west", "top", "down"];
/// The texture a drawn brush gets on every face.
pub const DEFAULT_TEXTURE: &str = "default.png";
/// `engine.constants.PLAYER_HULL_SIZE` (TILE_SIZE = 50).
pub const PLAYER_HULL_SIZE: [f64; 3] = [50.0, 100.0, 50.0];

/// The entity classes the 2D view's "add" menu creates, in menu order
/// (`View2D.contextMenuEvent`). Model props need a file and are separate.
pub const PLACEABLE: &[&str] = &[
    "Light",
    "Effect",
    "PlayerStart",
    "Prop",
    "Monster",
    "Speaker",
    "LogicSpawner",
    "LevelChanger",
    "ReflectionProbe",
    "Shake",
    "LogicRelay",
    "LogicTimer",
    "LogicCommand",
    "LogicGate",
    "LogicState",
    "LogicCamera",
    "PathNode",
    "Portal",
];

#[derive(Debug)]
pub enum EditorError {
    Io(String),
    Load(String),
    Entity(String),
    Save(String),
    /// The map already has the only entity of this type it may have.
    OnlyOne,
}

/// What is said when the map has its only one of an entity already.
pub const ONLY_ONE: &str =
    "Only one of this entity is allowed per map - selected the existing one.";

impl std::fmt::Display for EditorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditorError::Io(s)
            | EditorError::Load(s)
            | EditorError::Entity(s)
            | EditorError::Save(s) => f.write_str(s),
            EditorError::OnlyOne => f.write_str(ONLY_ONE),
        }
    }
}
impl std::error::Error for EditorError {}

/// An operation in progress.
#[derive(Debug, Default)]
struct Txn {
    label: String,
    changes: Vec<Change>,
    sel_before: Vec<SelEntry>,
    /// Index into `changes` of the open `Edit` per row, while no structural
    /// change has happened since (consecutive edits of a row merge).
    open_edits: HashMap<(Kind, usize), usize>,
    depth: u32,
}

/// A 2D object drag (`View2D` press on an object, then moves).
#[derive(Clone, Debug)]
pub struct Drag {
    pub view: ViewKind,
    pub group: Vec<ObjectRef>,
    pub primary: ObjectRef,
    pub offset: [f64; 2],
    pub moved: bool,
    /// The cables that go along by one end.
    pub(crate) cables: Vec<crate::cable::Slack>,
}

/// A clipboard entry (`MainWindow._brush_clipboard`): deep copies.
#[derive(Clone, Debug, PartialEq)]
pub enum Clip {
    Brush(Map),
    Thing(Map),
}

/// The arrow keys the 2D views nudge with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

pub struct Editor {
    pub world: World,
    pub registry: Registry,
    pub cx: EntityContext,
    /// `state.selected_objects`: primary first.
    pub selection: Vec<ObjectRef>,
    pub grid: Grid,
    pub history: History,
    pub clipboard: Vec<Clip>,
    /// Entities the latest clone or paste left out: the map has its only one.
    pub copies_refused: usize,
    /// The file this map was opened from / last saved to.
    pub path: Option<PathBuf>,
    /// The map's navigation file as edited (`navigation.rs`): the app reads
    /// and writes it beside the map.
    pub navigation: crate::navigation::Held,
    txn: Option<Txn>,
    drag: Option<Drag>,
    /// A draw or marquee in progress (`gesture.rs`).
    pub(crate) gesture: Option<crate::gesture::Gesture2D>,
    /// The free-rotate drag, or the pivot the last one left (`rotate.rs`).
    pub(crate) rotate: Option<crate::rotate::RotateDrag>,
    /// The free-rotate tool is on (`MainWindow.rotate_mode`, Shift+R).
    pub rotate_mode: bool,
    /// Handles, components and the clip tool (`handles.rs`).
    pub manip: crate::handles::Manip,
    /// The icons and models the app has decoded, for the hit tests.
    pub shapes: crate::marks::Shapes,
    /// The bend in progress (`curve_bend.rs`).
    pub(crate) bend: Option<crate::curve_bend::Bend>,
    /// The control points chosen in the views (`curves.rs`).
    pub points: crate::curves::CurvePoints,
    /// The run that made the newest step, and its serial ([`Editor::burst`]).
    burst_step: Option<(u64, u64)>,
    /// See [`Editor::take_refusal`].
    refused: Option<String>,
    /// The map file's entities with no type: no part of the world, kept so
    /// that a save does not lose them (Python drops them).
    untyped: Vec<Value>,
    /// Textures go with their brush (`texture_lock.rs`).
    pub texture_lock: bool,
    /// The pixels of [`Editor::natural_textures`], from the app.
    pub texture_sizes: crate::texture_lock::Sizes,
    /// Textures with holes (leaves, a fence's mesh), as the brushes name
    /// them: what Autocaulk looks through. From the app.
    pub see_through_textures: HashSet<String>,
    /// The GUI Editor's open burst of edits and its step's serial (`gui_edit.rs`).
    pub(crate) gui_burst: Option<(u64, u64)>,
    pub(crate) saved_serial: u64,
    /// A top-level map value (visgroups, the cordon) changed since the
    /// last save: not an undo step, as in Python, but unsaved all the same.
    level_dirty: bool,
    /// The map is saved as minified JSON (`map_minified`): it was opened
    /// so, or Save As was asked for it.
    pub minified: bool,
    /// Bumped on every change to the world made here (undo/redo included),
    /// so views can tell cheaply that something changed.
    pub revision: u64,
    /// Brush bounds, journal-refreshed: picking, marquee and the 2D views.
    pub bounds: crate::bounds::BoundsIndex,
    /// What the collision grid derives from each brush, journal-refreshed
    /// ([`Editor::refresh_grid_prep`]) and handed to Play at F5, which
    /// gives it back at Stop (`fio_physics::grid_prep`). Empty while Play
    /// has it.
    pub grid_prep: fio_physics::grid_prep::BrushPrep,
    /// Objects the view filters leave out (Filter menu): not picked, not
    /// marquee-selected. The app keeps it, from its scene's cached groups.
    pub view_hidden: std::collections::HashSet<ObjectRef>,
    /// `[Display] locked_not_selectable_2d`: locked objects are left out of
    /// 2D picking, the marquee and the area selections. The app sets it.
    pub locked_not_selectable_2d: bool,
    /// Messages from the last load for the app's console, drained there:
    /// the physics models given the standard mass for want of their own.
    pub load_notices: Vec<String>,
    /// What of the map could not be loaded (its terrain paint).
    pub load_errors: Vec<String>,
    /// What was put right in the map's ids as it opened; `None`: not looked at.
    pub mended: Option<std::sync::Arc<crate::ids::Mended>>,
}

fn arr3(v: &Value) -> Option<&Vec<Value>> {
    v.as_array().filter(|a| a.len() >= 3)
}

/// The entity of a type a map has one of at most, when `ty` is such a type
/// and the map has it (`singleton_instance`): its Big World Settings.
fn singleton(w: &World, ty: &str) -> Option<ObjectRef> {
    let is = |t: &str| {
        matches!(
            fio_world::store::type_token(t).as_str(),
            "bigworld" | "bigworldsettings"
        )
    };
    let row = Some(ty)
        .filter(|t| is(t))
        .and_then(|_| w.things.kind.iter().position(|k| is(k)))?;
    Some(ObjectRef::Thing(w.things.handle(row)))
}

impl Editor {
    /// An editor over a world that went through the load pipeline
    /// (`fio_world::load::load_map`). Runs the rest of Python's
    /// `load_from_data`: the naming counters from every name in the level
    /// (`update_all_counters_from_entities`) and `settle_player_starts`.
    /// History starts empty.
    pub fn new(world: World, registry: Registry, cx: EntityContext) -> Self {
        let mut ed = Editor {
            world,
            registry,
            cx,
            selection: Vec::new(),
            grid: Grid::default(),
            history: History::default(),
            clipboard: Vec::new(),
            copies_refused: 0,
            path: None,
            navigation: None,
            txn: None,
            drag: None,
            gesture: None,
            rotate: None,
            rotate_mode: false,
            manip: Default::default(),
            shapes: Default::default(),
            bend: None,
            points: Default::default(),
            saved_serial: 0,
            burst_step: None,
            refused: None,
            untyped: Vec::new(),
            texture_lock: true,
            texture_sizes: Default::default(),
            see_through_textures: Default::default(),
            gui_burst: None,
            level_dirty: false,
            minified: false,
            revision: 0,
            bounds: crate::bounds::BoundsIndex::new(),
            grid_prep: Default::default(),
            view_hidden: Default::default(),
            locked_not_selectable_2d: false,
            load_notices: Vec::new(),
            load_errors: Vec::new(),
            mended: None,
        };
        ed.reset_counters();
        // Part of loading, not an undoable step.
        ed.begin("load");
        ed.settle_player_starts();
        ed.txn = None;
        ed.bounds.refresh(&mut ed.world);
        ed
    }

    /// Bring the bounds index up to date (call once per frame in an app).
    pub fn refresh_bounds(&mut self) {
        self.bounds.refresh(&mut self.world);
        self.bounds.refresh_things(&mut self.world, &self.shapes);
    }

    /// Bring the collision grid's per-brush data up to date: the brushes
    /// written since the last refresh are worked out again (all of them,
    /// on every core, the first time). Only in Edit: Play holds it.
    pub fn refresh_grid_prep(&mut self) {
        if self.world.mode == fio_world::Mode::Edit {
            self.grid_prep.refresh(&mut self.world);
        }
    }

    /// Load a map document through the full pipeline.
    pub fn load_doc(
        doc: &Value,
        registry: Registry,
        cx: EntityContext,
        now: impl FnOnce() -> String,
    ) -> Result<Self, EditorError> {
        Self::load_doc_owned(doc.clone(), registry, cx, now)
    }

    /// [`Editor::load_doc`] taking the document (its records move into the
    /// World).
    pub fn load_doc_owned(
        doc: Value,
        registry: Registry,
        mut cx: EntityContext,
        now: impl FnOnce() -> String,
    ) -> Result<Self, EditorError> {
        let mut ids = fio_format::ids::OsUuids;
        let untyped = fio_world::load::untyped_things(&doc);
        let (world, report) =
            fio_world::load::load_map_owned(doc, &registry, &mut cx, &mut ids, now)
                .map_err(|e| EditorError::Load(format!("{e:?}")))?;
        for w in report.warnings.iter().take(5) {
            eprintln!("map warning: {}", fio_format::user_files::said(&w));
        }
        let mut ed = Editor::new(world, registry, cx);
        ed.untyped = untyped;
        ed.load_notices = report
            .massless
            .iter()
            .map(|n| fio_entities::prop::no_mass_notice(n))
            .collect();
        Ok(ed)
    }

    /// Open a map file (`.json`).
    pub fn open(
        path: impl AsRef<Path>,
        registry: Registry,
        cx: EntityContext,
    ) -> Result<Self, EditorError> {
        Self::open_with(path.as_ref(), registry, cx, || {}, false)
    }

    /// [`Editor::open`] as the app does: every object is given a UUID of its
    /// own ([`crate::ids`]), and `parsed` is told when the file is read and
    /// the World is about to be made of it.
    pub fn open_staged(
        path: impl AsRef<Path>,
        registry: Registry,
        cx: EntityContext,
        parsed: impl FnOnce(),
    ) -> Result<Self, EditorError> {
        Self::open_with(path.as_ref(), registry, cx, parsed, true)
    }

    fn open_with(
        path: &Path,
        registry: Registry,
        cx: EntityContext,
        parsed: impl FnOnce(),
        mend: bool,
    ) -> Result<Self, EditorError> {
        let bytes = fio_format::pack_maps::read(path)
            .map_err(|e| EditorError::Io(format!("{}: {e}", path.display())))?;
        let mut doc = fio_json::parse_bytes(&bytes)
            .map_err(|e| EditorError::Load(format!("{}: {e:?}", path.display())))?;
        // `_is_minified_json`: all on one line.
        let minified = !bytes.trim_ascii().contains(&b'\n');
        drop(bytes);
        // The terrain's paint and stamps are kept beside the map.
        let paint = doc
            .as_object_mut()
            .and_then(|level| terrain_stamp::join_level(level, path));
        parsed();
        let mended = doc.as_object_mut().filter(|_| mend).map(crate::ids::mend);
        let mut ed = Editor::load_doc_owned(doc, registry, cx, now_iso)?;
        ed.load_errors.extend(paint);
        ed.take_mended(mended);
        ed.minified = minified;
        ed.path = Some(path.to_path_buf());
        Ok(ed)
    }

    /// A new, empty map (File > New).
    pub fn new_map(registry: Registry, cx: EntityContext) -> Result<Self, EditorError> {
        let doc = fio_json::parse(r#"{"brushes": [], "things": []}"#).unwrap();
        Editor::load_doc(&doc, registry, cx, now_iso)
    }

    /// The map's ids were put right before it was loaded.
    pub fn take_mended(&mut self, mended: Option<crate::ids::Mended>) {
        self.load_errors
            .extend(mended.as_ref().and_then(crate::ids::Mended::note));
        self.mended = mended.map(std::sync::Arc::new);
    }

    fn reset_counters(&mut self) {
        let mut names: Vec<Value> = Vec::new();
        for r in &self.world.brushes.records {
            if let Some(n) = r.get("name") {
                names.push(n.clone());
            }
        }
        for p in &self.world.things.props {
            if let Some(n) = p.get("name") {
                names.push(n.clone());
            }
        }
        self.registry
            .update_counters(&mut self.cx.namer, names.iter());
    }

    // ------------------------------------------------------------------
    // Saving
    // ------------------------------------------------------------------

    /// `EditorState.get_level_data()`.
    /// The Cutscene Wizard's actors are no part of the map.
    pub fn level_data(&self) -> Value {
        let mut level = self.world.to_level();
        let marked = |p: &Map| {
            p.get(crate::temporary::TEMPORARY)
                .is_some_and(Value::truthy)
        };
        if self.world.things.props.iter().any(marked) {
            if let Some(Value::Array(things)) =
                level.as_object_mut().and_then(|l| l.get_mut("things"))
            {
                things.retain(|t| {
                    !t.get("properties")
                        .and_then(Value::as_object)
                        .is_some_and(marked)
                });
            }
        }
        if let Some(Value::Array(things)) = level.as_object_mut().and_then(|l| l.get_mut("things"))
        {
            things.extend(self.untyped.iter().cloned());
        }
        if let Some(Value::Array(brushes)) =
            level.as_object_mut().and_then(|l| l.get_mut("brushes"))
        {
            for b in brushes.iter_mut().filter_map(Value::as_object_mut) {
                if b.contains_key("io_connections") {
                    *b = fio_world::saved_brush(std::mem::take(b));
                }
            }
        }
        // A visgroup is saved with the members there are; the group itself
        // keeps the ids of deleted ones, for an undo.
        if self.world.level_value("visgroups").is_some() {
            let live: HashSet<String> = level
                .get("brushes")
                .into_iter()
                .chain(level.get("things"))
                .filter_map(Value::as_array)
                .flatten()
                .filter_map(|o| o.get("properties").unwrap_or(o).get("id"))
                .filter(|v| v.truthy())
                .map(fio_entities::pyval::py_str)
                .collect();
            if let Some(Value::Array(groups)) =
                level.as_object_mut().and_then(|l| l.get_mut("visgroups"))
            {
                for g in groups.iter_mut().filter_map(Value::as_object_mut) {
                    if let Some(Value::Array(ids)) = g.get_mut("ids") {
                        ids.retain(|i| matches!(i, Value::Str(s) if live.contains(s.as_str())));
                    }
                }
            }
        }
        level
    }

    /// The map text as `MainWindow._map_texts` writes it (indent 4, or
    /// compact when `minified`).
    pub fn map_text(&self, minified: bool) -> Result<(String, Option<Map>), EditorError> {
        let Value::Object(level) = self.level_data() else {
            unreachable!()
        };
        fio_format::fileio::map_texts(&level, minified).map_err(EditorError::Save)
    }

    /// Save to `path` (`MainWindow._write_map`): atomic, paint file first.
    pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<(), EditorError> {
        self.end_operation();
        let path = path.as_ref();
        self.opens_again()?;
        let (text, stamps) = self.map_text(self.minified)?;
        keep_backup(path, text.as_bytes());
        if let Some(stamps) = &stamps {
            keep_backup(
                &path.with_extension("paint"),
                terrain_stamp::stamp_file_text(stamps).as_bytes(),
            );
        }
        fio_format::fileio::commit_map_texts(path, &text, stamps.as_ref())
            .map_err(|e| EditorError::Io(format!("{}: {e}", path.display())))?;
        self.path = Some(path.to_path_buf());
        self.saved_serial = self.history.top_serial();
        self.level_dirty = false;
        Ok(())
    }

    /// Whether the map as it is would be taken when opened: a file that
    /// would not be is never written over one that is. The brush or entity
    /// at fault is named.
    fn opens_again(&self) -> Result<(), EditorError> {
        let level = self.level_data();
        let Err(e) = fio_format::validation::validate_map(&level) else {
            return Ok(());
        };
        let mut why = e.message;
        for kind in ["brushes", "things"] {
            let row = why.strip_prefix(kind).and_then(|s| {
                s.strip_prefix('[')?
                    .split(']')
                    .next()?
                    .parse::<usize>()
                    .ok()
            });
            let Some(rec) = row.and_then(|r| level.get(kind)?.as_array()?.get(r)) else {
                continue;
            };
            let props = rec.get("properties").unwrap_or(rec);
            if let Some(name) = props
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
            {
                why = format!("'{name}': {why}");
            }
        }
        Err(EditorError::Save(format!(
            "not saved, as the map could not be opened again: {why}"
        )))
    }

    pub fn save(&mut self) -> Result<(), EditorError> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| EditorError::Save("no file name".into()))?;
        self.save_as(path)
    }

    /// Unsaved changes since the last save or load.
    pub fn is_modified(&self) -> bool {
        self.level_dirty || self.history.top_serial() != self.saved_serial
    }

    /// Hold the map as changed: one that was made, not read from a file
    /// (`unsaved_changes = file_path is None`).
    pub fn mark_unsaved(&mut self) {
        self.level_dirty = true;
    }

    /// The newest undo step's serial (`_undo_top`): any edit or undo
    /// changes it.
    pub fn undo_serial(&self) -> u64 {
        self.history.top_serial()
    }

    /// Set (or remove) a top-level map value that is not an undo step
    /// (`visgroups`, `cordon`); a change leaves the map modified.
    pub fn set_level_value(&mut self, key: &str, value: Option<fio_json::Value>) -> bool {
        let changed = self.world.set_level_value(key, value);
        self.level_dirty |= changed;
        changed
    }

    /// Set top-level map values as an undo step (the terrains'). Edits of
    /// one `run` (a slider's drag; 0: none) are one step while no other
    /// comes between. Whether anything changed.
    pub fn set_level_values(
        &mut self,
        label: &str,
        values: &[(String, Option<Value>)],
        run: u64,
    ) -> bool {
        let joins = run != 0
            && self.txn.is_none()
            && self.history.redo.is_empty()
            && self.history.undo.back().is_some_and(|s| s.run == run);
        if !joins {
            self.begin(label);
        }
        let mut changed = false;
        for (key, value) in values {
            let before = self.world.level_value(key).cloned();
            if !self.world.set_level_value(key, value.clone()) {
                continue;
            }
            changed = true;
            if !joins {
                let delta = LevelDelta::diff(before, value.clone());
                self.log(Change::Level {
                    key: key.clone(),
                    delta,
                });
                continue;
            }
            self.revision += 1;
            let Some(top) = self.history.undo.back_mut() else {
                continue;
            };
            // From where the run began to here.
            let held = top.changes.iter_mut().find_map(|c| match c {
                Change::Level { key: k, delta } if k == key => Some(delta),
                _ => None,
            });
            match held {
                Some(d) => {
                    let first = d.apply(before, false);
                    *d = LevelDelta::diff(first, value.clone());
                }
                None => top.changes.push(Change::Level {
                    key: key.clone(),
                    delta: LevelDelta::diff(before, value.clone()),
                }),
            }
        }
        if joins {
            if changed {
                self.history.renumber_top();
            }
        } else {
            let steps = self.history.next_serial();
            self.commit();
            if self.history.next_serial() != steps {
                if let Some(top) = self.history.undo.back_mut() {
                    top.run = run;
                }
            }
        }
        changed
    }

    // ------------------------------------------------------------------
    // Transactions
    // ------------------------------------------------------------------

    /// Start an operation (`save_state()` at the start of a gesture). Nested
    /// calls join the open operation.
    pub fn begin(&mut self, label: &str) {
        if let Some(t) = self.txn.as_mut() {
            t.depth += 1;
            return;
        }
        // `MainWindow.save_state` repairs sky ownership before checkpointing:
        // the repair belongs to the scene the step goes back *to*.
        self.amend_top(|ed| ed.canonicalize_sky(None));
        self.txn = Some(Txn {
            label: label.into(),
            sel_before: self.selection_entries(),
            depth: 1,
            ..Default::default()
        });
    }

    /// Abandon the open operation: every change it made is undone and the
    /// selection is as it was; no step is pushed (redo kept).
    pub fn abort(&mut self) {
        let Some(t) = self.txn.take() else { return };
        for c in t.changes.iter().rev() {
            self.apply_change(c, false);
        }
        self.selection.clear();
        self.restore_selection(&t.sel_before);
    }

    /// End an operation: the PlayerStart invariant is settled inside it
    /// (`update_all_ui`), and a step is pushed if anything changed.
    pub fn commit(&mut self) {
        let Some(t) = self.txn.as_mut() else { return };
        t.depth = t.depth.saturating_sub(1);
        if t.depth > 0 {
            return;
        }
        t.depth = 1;
        self.settle_player_starts();
        let t = self.txn.take().unwrap();
        if t.changes.is_empty() {
            return; // discard_last_checkpoint: no empty step, redo kept
        }
        let step = Step {
            label: t.label,
            changes: t.changes.into_iter().map(Change::compact).collect(),
            sel_before: t.sel_before,
            sel_after: Vec::new(),
            serial: 0,
            run: 0,
        };
        self.history.push(step);
    }

    /// [`Editor::commit`] for a drag worked out from its start: rows it
    /// left as they were are not in the step. Whether there is a step.
    pub(crate) fn commit_net(&mut self) -> bool {
        if let Some(t) = self.txn.as_mut().filter(|t| t.depth <= 1) {
            t.changes.retain(|c| !matches!(c, Change::Edit { patch: Patch::Whole { before, after }, .. } if before == after));
            t.open_edits.clear();
        }
        let top = self.history.top_serial();
        self.commit();
        self.history.top_serial() != top
    }

    /// Apply a write Python makes outside any checkpoint (just before one is
    /// taken, or after an operation, e.g. by the property panel). The change
    /// is folded into the newest undo step, which reproduces Python's whole-
    /// scene restore: undoing that step goes back to before it, redoing
    /// restores the scene as it was. With no step (fresh load) it is
    /// unrecorded, as in Python. Inside an open operation it is just part of it.
    pub fn amend_top(&mut self, f: impl FnOnce(&mut Self)) {
        if self.txn.is_some() {
            f(self);
            return;
        }
        self.txn = Some(Txn {
            label: "amend".into(),
            depth: 1,
            ..Default::default()
        });
        f(self);
        let t = self.txn.take().unwrap();
        if let Some(top) = self.history.undo.back_mut() {
            top.changes
                .extend(t.changes.into_iter().map(Change::compact));
        }
    }

    /// Edits that come one after another and are one step: the first of a
    /// `run` makes the step `label`, the rest are folded into it while it is
    /// still the newest one and the map was not saved since. `f` says
    /// whether it changed anything, which is what this returns.
    pub fn burst(&mut self, run: u64, label: &str, f: impl FnOnce(&mut Self) -> bool) -> bool {
        let top = self.history.top_serial();
        let ours = self.burst_step == Some((run, top)) && top != self.saved_serial;
        let nested = self.txn.is_some();
        if ours && !nested {
            let mut changed = false;
            self.amend_top(|ed| changed = f(ed));
            if changed {
                self.history.redo.clear();
            }
            return changed;
        }
        self.begin(label);
        let changed = f(self);
        self.commit();
        if !nested && self.history.top_serial() != top {
            self.burst_step = Some((run, self.history.top_serial()));
        }
        changed
    }

    /// Is an operation (a gesture) open?
    pub fn in_operation(&self) -> bool {
        self.txn.is_some()
    }

    /// Every write below is part of an operation: checked before the world
    /// is touched, so a change is never left with no step to undo it.
    fn in_step(&self) {
        assert!(self.txn.is_some(), "world edits happen inside an operation");
    }

    /// Whether `after` is too far out or too large for its map to be opened
    /// again, where `before` was not: the edit is refused, and why kept for
    /// [`Editor::take_refusal`].
    fn too_far(&mut self, before: Option<&Map>, after: &Map, is_brush: bool) -> bool {
        use fio_format::validation::beyond_world;
        let Some(why) = beyond_world(after, is_brush) else {
            return false;
        };
        if before.is_some_and(|b| beyond_world(b, is_brush).is_some()) {
            return false;
        }
        self.refused = Some(why);
        true
    }

    /// Why the last edit was refused, once.
    pub fn take_refusal(&mut self) -> Option<String> {
        self.refused.take()
    }

    pub(crate) fn log(&mut self, c: Change) {
        self.revision += 1;
        let t = self
            .txn
            .as_mut()
            .expect("world edits happen inside an operation");
        match &c {
            Change::Edit { kind, row, .. } => {
                if let Some(&i) = t.open_edits.get(&(*kind, *row)) {
                    if let (
                        Change::Edit {
                            patch: Patch::Whole { after, .. },
                            ..
                        },
                        Change::Edit {
                            patch:
                                Patch::Whole {
                                    after: new_after, ..
                                },
                            ..
                        },
                    ) = (&mut t.changes[i], c)
                    {
                        *after = new_after;
                    }
                    return;
                }
                t.open_edits.insert((*kind, *row), t.changes.len());
            }
            Change::Level { .. } | Change::Navigation { .. } => {}
            _ => t.open_edits.clear(),
        }
        t.changes.push(c);
    }

    // ------------------------------------------------------------------
    // Row primitives (the only writes to the world)
    // ------------------------------------------------------------------

    fn brush_flags(before: &Map, after: &Map) -> u8 {
        let mut f = journal::STATE;
        if before.get("pos") != after.get("pos") {
            f |= journal::MOVED;
        }
        if ["size", "geometry", "patch"]
            .iter()
            .any(|k| before.get(k) != after.get(k))
        {
            f |= journal::SHAPE;
        }
        if before.get("hidden") != after.get("hidden") {
            f |= journal::VISIBILITY;
        }
        f
    }

    fn write_brush(&mut self, row: usize, rec: Map) {
        let h = self.world.brushes.handle(row);
        let flags = Self::brush_flags(&self.world.brushes.records[row], &rec);
        if let Some(r) = self.world.brush_record_mut(h) {
            *r = rec;
        }
        self.world.commit_brush(h, flags);
    }

    /// Edit one brush record in place; logged only if it changed.
    pub fn edit_brush(&mut self, h: Handle, f: impl FnOnce(&mut Map)) -> bool {
        let Some(row) = self.world.brushes.row(h) else {
            return false;
        };
        let before = self.world.brushes.records[row].clone();
        let mut after = before.clone();
        f(&mut after);
        crate::ids::keep(&before, &mut after);
        if after == before || self.too_far(Some(&before), &after, true) {
            return false;
        }
        self.in_step();
        self.write_brush(row, after.clone());
        self.log(Change::Edit {
            kind: Kind::Brush,
            row,
            patch: Patch::Whole { before, after },
        });
        true
    }

    /// Edit one entity's map record (`type`/`pos`/`properties`/
    /// `io_connections`) in place; logged only if it changed.
    pub fn edit_thing(&mut self, h: Handle, f: impl FnOnce(&mut Map)) -> bool {
        let Some(row) = self.world.things.row(h) else {
            return false;
        };
        let before = self.world.thing_record(row);
        let mut after = before.clone();
        f(&mut after);
        if let (Some(b), Some(a)) = (
            before.get("properties").and_then(Value::as_object),
            after.get_mut("properties").and_then(Value::as_object_mut),
        ) {
            crate::ids::keep(b, a);
        }
        if after == before || self.too_far(Some(&before), &after, false) {
            return false;
        }
        self.in_step();
        self.world.replace_thing_record(h, &after);
        self.log(Change::Edit {
            kind: Kind::Thing,
            row,
            patch: Patch::Whole { before, after },
        });
        true
    }

    pub(crate) fn insert_brush(&mut self, row: usize, mut rec: Map) -> Handle {
        self.in_step();
        crate::ids::own(&self.world, &mut rec, || self.cx.ids.new_id());
        let row = row.min(self.world.brushes.len());
        let h = self.world.insert_brush_at(row, rec.clone());
        self.log(Change::Insert {
            kind: Kind::Brush,
            row,
            rec,
        });
        h
    }

    pub(crate) fn insert_thing(&mut self, row: usize, mut rec: Map) -> Handle {
        self.in_step();
        if let Some(p) = rec.get_mut("properties").and_then(Value::as_object_mut) {
            crate::ids::own(&self.world, p, || self.cx.ids.new_id());
        }
        let row = row.min(self.world.things.len());
        let h = self.world.insert_thing_record_at(row, &rec);
        self.log(Change::Insert {
            kind: Kind::Thing,
            row,
            rec,
        });
        h
    }

    pub(crate) fn remove_obj(&mut self, o: ObjectRef) -> bool {
        self.remove_objs(&[o]) == 1
    }

    /// Remove `objs` one after another (what the step says), those of one
    /// kind that follow each other in one pass over the store. How many
    /// there were.
    pub(crate) fn remove_objs(&mut self, objs: &[ObjectRef]) -> usize {
        self.in_step();
        let mut n = 0;
        for run in objs
            .chunk_by(|a, b| matches!(a, ObjectRef::Brush(_)) == matches!(b, ObjectRef::Brush(_)))
        {
            let hs: Vec<Handle> = run
                .iter()
                .map(|o| match *o {
                    ObjectRef::Brush(h) | ObjectRef::Thing(h) => h,
                })
                .collect();
            let (kind, gone) = match run[0] {
                ObjectRef::Brush(_) => (Kind::Brush, self.world.remove_brushes(&hs)),
                ObjectRef::Thing(_) => (Kind::Thing, self.world.remove_things(&hs)),
            };
            n += gone.len();
            for (row, rec) in gone {
                self.log(Change::Remove { kind, row, rec });
            }
        }
        if n > 0 && !self.selection.is_empty() {
            let gone: HashSet<&ObjectRef> = objs.iter().collect();
            self.selection.retain(|o| !gone.contains(o));
        }
        n
    }

    /// `changes` in the order given. Objects of one kind that come, or go,
    /// one after another do so in one pass over the store.
    fn apply_changes(&mut self, changes: &[&Change], forward: bool) {
        // Whether it comes, of which kind, and where.
        let moves = |c: &Change| match c {
            Change::Insert { kind, row, .. } => Some((forward, *kind, *row)),
            Change::Remove { kind, row, .. } => Some((!forward, *kind, *row)),
            _ => None,
        };
        let sort = |c: &Change| moves(c).map(|(comes, kind, _)| (comes, kind));
        for run in changes.chunk_by(|a, b| sort(a).is_some() && sort(a) == sort(b)) {
            let Some((comes, kind)) = sort(run[0]).filter(|_| run.len() > 1) else {
                run.iter().for_each(|c| self.apply_change(c, forward));
                continue;
            };
            if comes {
                let recs = run.iter().filter_map(|c| match c {
                    Change::Insert { row, rec, .. } | Change::Remove { row, rec, .. } => {
                        Some((*row, rec))
                    }
                    _ => None,
                });
                match kind {
                    Kind::Brush => {
                        let recs = recs.map(|(row, rec)| (row, rec.clone())).collect();
                        self.world.insert_brushes_at(recs);
                    }
                    Kind::Thing => {
                        self.world
                            .insert_thing_records_at(&recs.collect::<Vec<_>>());
                    }
                }
            } else {
                let rows = run.iter().filter_map(|c| moves(c)).map(|m| m.2);
                match kind {
                    Kind::Brush => {
                        self.world.remove_brushes(&self.world.brushes_in_turn(rows));
                    }
                    Kind::Thing => {
                        self.world.remove_things(&self.world.things_in_turn(rows));
                    }
                }
            }
            self.revision += run.len() as u64;
        }
    }

    fn apply_change(&mut self, c: &Change, forward: bool) {
        if let Change::Level { key, delta } = c {
            let held = self.world.level_value(key).cloned();
            self.world.set_level_value(key, delta.apply(held, forward));
            self.revision += 1;
            return;
        }
        if let Change::Navigation { before, after } = c {
            self.navigation = if forward { after } else { before }.clone();
            self.revision += 1;
            return;
        }
        let (kind, row) = match c {
            Change::Level { .. } | Change::Navigation { .. } => return,
            Change::Insert { kind, row, .. }
            | Change::Remove { kind, row, .. }
            | Change::Edit { kind, row, .. } => (*kind, *row),
        };
        let insert = match c {
            Change::Insert { rec, .. } if forward => Some(rec),
            Change::Remove { rec, .. } if !forward => Some(rec),
            _ => None,
        };
        let remove = matches!(c, Change::Insert { .. } if !forward)
            || matches!(c, Change::Remove { .. } if forward);
        if let Some(rec) = insert {
            match kind {
                Kind::Brush => {
                    self.world.insert_brush_at(row, rec.clone());
                }
                Kind::Thing => {
                    self.world.insert_thing_record_at(row, rec);
                }
            }
        } else if remove {
            match kind {
                Kind::Brush => {
                    let h = self.world.brushes.handle(row);
                    self.world.remove_brush(h);
                }
                Kind::Thing => {
                    let h = self.world.things.handle(row);
                    self.world.remove_thing(h);
                }
            }
        } else if let Change::Edit { patch, .. } = c {
            match kind {
                Kind::Brush => {
                    let rec = patch.apply(&self.world.brushes.records[row], forward);
                    self.write_brush(row, rec);
                }
                Kind::Thing => {
                    let rec = patch.apply(&self.world.thing_record(row), forward);
                    let h = self.world.things.handle(row);
                    self.world.replace_thing_record(h, &rec);
                }
            }
        }
        self.revision += 1;
    }

    /// `undo()`: back to the scene and selection before the last operation.
    pub fn undo(&mut self) -> bool {
        self.end_operation();
        let Some(mut step) = self.history.undo.pop_back() else {
            return false;
        };
        // The redo entry is the scene as it is now, selection included.
        step.sel_after = self.selection_entries_raw();
        self.apply_changes(&step.changes.iter().rev().collect::<Vec<_>>(), false);
        self.selection.clear();
        self.restore_selection(&step.sel_before);
        self.history.redo.push(step);
        self.prune_components();
        true
    }

    /// `redo()`.
    pub fn redo(&mut self) -> bool {
        self.end_operation();
        let Some(step) = self.history.redo.pop() else {
            return false;
        };
        self.apply_changes(&step.changes.iter().collect::<Vec<_>>(), true);
        self.restore_selection(&step.sel_after);
        self.history.undo.push_back(step);
        self.prune_components();
        true
    }

    /// End whatever operation is open (a drag's, a turn's, a nudge's): what
    /// it did so far is its step, and moving on does nothing.
    pub(crate) fn end_operation(&mut self) {
        self.drag = None;
        self.commit_rotate();
        self.commit_all();
    }

    fn commit_all(&mut self) {
        if let Some(t) = self.txn.as_mut() {
            t.depth = 1;
        }
        self.commit();
    }

    // ------------------------------------------------------------------
    // Selection
    // ------------------------------------------------------------------

    pub fn primary(&self) -> Option<ObjectRef> {
        self.selection.first().copied()
    }

    /// Drop handles that no longer name a live object.
    pub fn prune_selection(&mut self) {
        let w = &self.world;
        self.selection.retain(|o| match o {
            ObjectRef::Brush(h) => w.brushes.row(*h).is_some(),
            ObjectRef::Thing(h) => w.things.row(*h).is_some(),
        });
    }

    /// `set_selected_objects` (takes no undo step).
    pub fn set_selection(&mut self, objs: impl IntoIterator<Item = ObjectRef>) {
        let mut seen = HashSet::new();
        self.selection.clear();
        self.selection
            .extend(objs.into_iter().filter(|o| seen.insert(*o)));
        self.prune_selection();
    }

    /// Shift+click: toggle membership.
    pub fn toggle_selected(&mut self, o: ObjectRef) {
        if let Some(i) = self.selection.iter().position(|s| *s == o) {
            self.selection.remove(i);
        } else {
            self.selection.push(o);
        }
    }

    pub fn is_selected(&self, o: ObjectRef) -> bool {
        self.selection.contains(&o)
    }

    fn selection_entries_raw(&self) -> Vec<SelEntry> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for o in &self.selection {
            if !seen.insert(*o) {
                continue;
            }
            match *o {
                ObjectRef::Brush(h) => {
                    if let Some(r) = self.world.brushes.row(h) {
                        out.push(SelEntry {
                            kind: Kind::Brush,
                            row: r,
                            id: self.world.brushes.ids[r].to_string(),
                        });
                    }
                }
                ObjectRef::Thing(h) => {
                    if let Some(r) = self.world.things.row(h) {
                        out.push(SelEntry {
                            kind: Kind::Thing,
                            row: r,
                            id: self.world.things.ids[r].to_string(),
                        });
                    }
                }
            }
        }
        out
    }

    /// `_selection_identifiers`.
    pub fn selection_entries(&self) -> Vec<SelEntry> {
        self.selection_entries_raw()
    }

    /// `_restore_selection`: by id, else by row.
    pub fn restore_selection(&mut self, entries: &[SelEntry]) {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for e in entries {
            let by_id = if e.id.is_empty() {
                None
            } else {
                self.world.lookup_id(&e.id).filter(|o| match o {
                    ObjectRef::Brush(_) => e.kind == Kind::Brush,
                    ObjectRef::Thing(_) => e.kind == Kind::Thing,
                })
            };
            let found = by_id.or_else(|| match e.kind {
                Kind::Brush => (e.row < self.world.brushes.len())
                    .then(|| ObjectRef::Brush(self.world.brushes.handle(e.row))),
                Kind::Thing => (e.row < self.world.things.len())
                    .then(|| ObjectRef::Thing(self.world.things.handle(e.row))),
            });
            if let Some(o) = found {
                if seen.insert(o) {
                    out.push(o);
                }
            }
        }
        self.selection = out;
    }

    // ------------------------------------------------------------------
    // Object queries
    // ------------------------------------------------------------------

    /// The object's `pos` value as stored (a brush's `pos`, a thing's `pos`).
    pub fn pos_value(&self, o: ObjectRef) -> Option<Vec<Value>> {
        match o {
            ObjectRef::Brush(h) => self
                .world
                .brushes
                .record(h)?
                .get("pos")
                .and_then(arr3)
                .cloned(),
            ObjectRef::Thing(h) => {
                let r = self.world.things.row(h)?;
                let rec = self.world.thing_record(r);
                rec.get("pos").and_then(arr3).cloned()
            }
        }
    }

    pub fn is_locked(&self, o: ObjectRef) -> bool {
        let (b, t) = (&self.world.brushes, &self.world.things);
        match o {
            ObjectRef::Brush(h) => b.row(h).is_some_and(|r| b.locked(r)),
            ObjectRef::Thing(h) => t.row(h).is_some_and(|r| t.locked(r)),
        }
    }

    /// `state.get_all_entity_names()`: brush `name`s then thing names, empty
    /// names skipped.
    pub fn all_names(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        for r in &self.world.brushes.records {
            if let Some(Value::Str(n)) = r.get("name") {
                if !n.is_empty() {
                    out.insert(n.clone());
                }
            }
        }
        for n in &self.world.things.names {
            if !n.is_empty() {
                out.insert(n.to_string());
            }
        }
        out
    }

    pub(crate) fn new_id(&mut self) -> String {
        self.cx.ids.new_id()
    }

    // ------------------------------------------------------------------
    // Operations
    // ------------------------------------------------------------------

    /// Brush tool release (`View2D.mouseReleaseEvent`): a box brush spanning
    /// the snapped rectangle `a`-`b` in `view`. Too small (either side under
    /// one grid step): nothing, and no step. The new brush is selected.
    pub fn draw_box(&mut self, view: ViewKind, a: [f64; 2], b: [f64; 2]) -> Option<Handle> {
        let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
        let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
        let (w, h) = (x1 - x0, y1 - y0);
        let g = self.grid.size as f64;
        if !(w >= g && h >= g) {
            return None;
        }
        let (i1, i2) = view.axes();
        let mut pos = vec![Value::Int(0), Value::Int(0), Value::Int(0)];
        let mut size = vec![
            Value::Int(self.grid.size),
            Value::Int(128),
            Value::Int(self.grid.size),
        ];
        pos[i1] = Value::Float(x0 + w / 2.0);
        pos[i2] = Value::Float(y0 + h / 2.0);
        size[i1] = Value::Float(w);
        size[i2] = Value::Float(h);
        let mut tex = Map::new();
        for t in FACE_TAGS {
            tex.insert(t, Value::Str(DEFAULT_TEXTURE.into()));
        }
        let mut rec = Map::new();
        rec.insert("pos", Value::Array(pos));
        rec.insert("size", Value::Array(size));
        rec.insert("textures", Value::Object(tex));
        // Python gives it an id at the next checkpoint or save; same key order.
        let id = self.new_id();
        rec.insert("id", Value::Str(id));
        if self.too_far(None, &rec, true) {
            return None;
        }
        self.begin("Draw brush");
        let row = self.world.brushes.len();
        let hdl = self.insert_brush(row, rec);
        self.set_selection([ObjectRef::Brush(hdl)]);
        self.commit();
        Some(hdl)
    }

    /// `_translate_object_2d(obj, d1, d2, i1, i2)`.
    fn translate_2d(&mut self, o: ObjectRef, d1: &Value, d2: &Value, i1: usize, i2: usize) {
        match o {
            ObjectRef::Brush(h) => {
                self.reshape_brush(h, |rec| {
                    if fio_geometry::brush::brush_has_geometry(rec) {
                        let mut d = DVec3::ZERO;
                        d[i1] = float(d1).unwrap_or(0.0);
                        d[i2] = float(d2).unwrap_or(0.0);
                        fio_geometry::brush::translate_brush(rec, d);
                    } else if let Some(Value::Array(p)) = rec.get_mut("pos") {
                        if p.len() >= 3 {
                            p[i1] = pynum::add(&p[i1], d1);
                            p[i2] = pynum::add(&p[i2], d2);
                        }
                    }
                });
            }
            ObjectRef::Thing(h) => {
                self.edit_thing(h, |rec| {
                    if let Some(p) = rec.get("pos").and_then(arr3) {
                        let mut f: Vec<Value> = p[..3]
                            .iter()
                            .map(|v| Value::Float(float(v).unwrap_or(0.0)))
                            .collect();
                        f[i1] = pynum::add(&f[i1], d1);
                        f[i2] = pynum::add(&f[i2], d2);
                        rec.insert("pos", Value::Array(f));
                    }
                });
            }
        }
    }

    /// `MainWindow._translate_object(obj, delta)`: a world delta.
    pub(crate) fn translate_world(&mut self, o: ObjectRef, delta: &[Value; 3]) {
        match o {
            ObjectRef::Brush(h) => {
                self.reshape_brush(h, |rec| {
                    if fio_geometry::brush::brush_has_geometry(rec) {
                        let d = DVec3::new(
                            float(&delta[0]).unwrap_or(0.0),
                            float(&delta[1]).unwrap_or(0.0),
                            float(&delta[2]).unwrap_or(0.0),
                        );
                        fio_geometry::brush::translate_brush(rec, d);
                    } else if let Some(Value::Array(p)) = rec.get_mut("pos") {
                        for k in 0..3.min(p.len()) {
                            p[k] = pynum::add(&p[k], &delta[k]);
                        }
                    }
                });
            }
            ObjectRef::Thing(h) => {
                self.edit_thing(h, |rec| {
                    if let Some(p) = rec.get("pos").and_then(arr3) {
                        let f: Vec<Value> = (0..3)
                            .map(|k| {
                                pynum::add(&Value::Float(float(&p[k]).unwrap_or(0.0)), &delta[k])
                            })
                            .collect();
                        rec.insert("pos", Value::Array(f));
                    }
                });
            }
        }
    }

    /// `with_group_mates(objects)`: `objects` plus every brush and entity
    /// grouped with one of them, each once -- what a move carries. Their
    /// order is kept and the mates follow (brushes, then entities), so the
    /// first is still the one that was grabbed.
    pub fn with_mates(&self, objects: &[ObjectRef]) -> Vec<ObjectRef> {
        let mut out: Vec<ObjectRef> = objects.to_vec();
        let names: HashSet<String> = objects
            .iter()
            .map(|o| self.group_of(*o))
            .filter(|n| !n.is_empty())
            .collect();
        if names.is_empty() {
            return out;
        }
        let mut seen: HashSet<ObjectRef> = out.iter().copied().collect();
        let w = &self.world;
        let rows = |of: &dyn Fn(&str) -> Vec<usize>| -> BTreeSet<usize> {
            names.iter().flat_map(|n| of(n)).collect()
        };
        let brushes = rows(&|n| w.brushes.grouped(n)).into_iter();
        let things = rows(&|n| w.things.grouped(n)).into_iter();
        let every = brushes
            .map(|r| ObjectRef::Brush(w.brushes.handle(r)))
            .chain(things.map(|r| ObjectRef::Thing(w.things.handle(r))));
        for o in every {
            if !seen.contains(&o) && names.contains(&self.group_of(o)) {
                seen.insert(o);
                out.push(o);
            }
        }
        out
    }

    /// `movable_with_mates(group)`: the group and its brush-group mates,
    /// without the locked ones (a locked object does not move).
    pub fn movable(&self, group: &[ObjectRef]) -> Vec<ObjectRef> {
        self.with_mates(group)
            .into_iter()
            .filter(|o| !self.is_locked(*o))
            .collect()
    }

    /// Press on an object in a 2D view (no Shift): start a group drag. The
    /// group is the selection when the object is in it, else the object.
    /// `world` is the unsnapped cursor position in the view's axes.
    pub fn drag_begin(&mut self, view: ViewKind, clicked: ObjectRef, world: [f64; 2]) -> bool {
        if self.is_locked(clicked) {
            return false;
        }
        let group = if self.selection.contains(&clicked) {
            self.selection.clone()
        } else {
            vec![clicked]
        };
        let group = self.movable(&group);
        let (i1, i2) = view.axes();
        let Some(p) = self.pos_value(clicked) else {
            return false;
        };
        let offset = [
            float(&p[i1]).unwrap_or(0.0) - world[0],
            float(&p[i2]).unwrap_or(0.0) - world[1],
        ];
        self.drag = Some(Drag {
            view,
            cables: self.cables_of(&group),
            group,
            primary: clicked,
            offset,
            moved: false,
        });
        true
    }

    /// Cursor move during a drag: the primary lands on the snapped point,
    /// every member moves by the same delta. The step is opened at the first
    /// real move, so a click without a drag leaves no step.
    pub fn drag_to(&mut self, world: [f64; 2]) {
        let Some(d) = self.drag.clone() else { return };
        let (i1, i2) = d.view.axes();
        let Some(p_ref) = self.pos_value(d.primary) else {
            return;
        };
        let np = self
            .grid
            .snap2([world[0] + d.offset[0], world[1] + d.offset[1]]);
        let d1 = pynum::sub(&Value::Float(np[0]), &p_ref[i1]);
        let d2 = pynum::sub(&Value::Float(np[1]), &p_ref[i2]);
        if pynum::nonzero(&d1) || pynum::nonzero(&d2) {
            if !d.moved {
                self.begin("Move");
                self.drag.as_mut().unwrap().moved = true;
            }
            for o in &d.group {
                self.translate_2d(*o, &d1, &d2, i1, i2);
            }
            self.keep_cables(&d.cables);
        }
    }

    /// Release: close the drag's step, if it moved.
    pub fn drag_end(&mut self) {
        if let Some(d) = self.drag.take() {
            if d.moved {
                self.commit();
            }
        }
    }

    pub fn dragging(&self) -> Option<&Drag> {
        self.drag.as_ref()
    }

    /// The draw or marquee in progress, for the views to draw.
    pub fn gesture(&self) -> Option<crate::gesture::Gesture2D> {
        self.gesture
    }

    /// Arrow-key nudge in a 2D view (`View2D.keyPressEvent`). The caller
    /// groups a burst of nudges into one step with [`Editor::begin`] /
    /// [`Editor::commit`] (Python: a 500 ms idle timer); a lone call is its
    /// own step.
    pub fn nudge(&mut self, view: ViewKind, key: Arrow, shift: bool) -> bool {
        let Some(selected) = self.primary() else {
            return false;
        };
        let base = self.grid.nudge_step();
        let distance = if shift { base * 5 } else { base };
        let (dx, dy, dz) = match (view, key) {
            (ViewKind::Top, Arrow::Left) => (-1, 0, 0),
            (ViewKind::Top, Arrow::Right) => (1, 0, 0),
            (ViewKind::Top, Arrow::Up) => (0, 0, -1),
            (ViewKind::Top, Arrow::Down) => (0, 0, 1),
            (ViewKind::Front, Arrow::Left) => (-1, 0, 0),
            (ViewKind::Front, Arrow::Right) => (1, 0, 0),
            (ViewKind::Front, Arrow::Up) => (0, 1, 0),
            (ViewKind::Front, Arrow::Down) => (0, -1, 0),
            (ViewKind::Side, Arrow::Left) => (0, 0, -1),
            (ViewKind::Side, Arrow::Right) => (0, 0, 1),
            (ViewKind::Side, Arrow::Up) => (0, 1, 0),
            (ViewKind::Side, Arrow::Down) => (0, -1, 0),
        };
        let raw = [
            Value::Int(dx * distance),
            Value::Int(dy * distance),
            Value::Int(dz * distance),
        ];
        // The unlocked selection, then its group mates (unlocked).
        let unlocked: Vec<ObjectRef> = self
            .selection
            .iter()
            .copied()
            .filter(|o| !self.is_locked(*o))
            .collect();
        if unlocked.is_empty() {
            return false;
        }
        let group = self.movable(&unlocked);
        let primary = if group.contains(&selected) {
            selected
        } else {
            group[0]
        };
        let Some(p_ref) = self.pos_value(primary) else {
            return false;
        };
        let (a1, a2) = view.axes();
        let (mut d1, mut d2) = (raw[a1].clone(), raw[a2].clone());
        if self.grid.visible {
            let g = Value::Int(self.grid.size);
            let snap = |p: &Value, d: &Value| {
                pynum::sub(
                    &pynum::mul(&pynum::round(pynum::div(&pynum::add(p, d), &g)), &g),
                    p,
                )
            };
            d1 = snap(&p_ref[a1], &d1);
            d2 = snap(&p_ref[a2], &d2);
        }
        self.begin("Nudge");
        for o in &group {
            self.translate_2d(*o, &d1, &d2, a1, a2);
        }
        self.commit();
        true
    }

    /// Delete / Backspace: remove every selected object (no I/O scrub, as in
    /// Python). Afterwards nothing is selected.
    pub fn delete_selection(&mut self) -> usize {
        if self.selection.is_empty() {
            return 0;
        }
        self.begin("Delete");
        let primary_start = self.primary_start().map(ObjectRef::Thing);
        let sky = self.sky_image_path();
        let primary_deleted = primary_start.is_some_and(|p| self.selection.contains(&p));
        let n = self.remove_objs(&self.selection.clone());
        if primary_deleted {
            self.settle_player_starts();
            self.canonicalize_sky(Some(sky));
        }
        self.selection.clear();
        self.commit();
        n
    }

    /// Edit > Hide Selected (H, `MainWindow.hide_selected_brush`): every
    /// selected brush and entity gets `hidden = true`, as one step, and the
    /// selection is cleared (what is hidden cannot be seen selected).
    pub fn hide_selection(&mut self) -> usize {
        if self.selection.is_empty() {
            return 0;
        }
        self.begin("Hide");
        let mut n = 0;
        for o in self.selection.clone() {
            let changed = match o {
                ObjectRef::Brush(h) => self.edit_brush(h, |r| {
                    r.insert("hidden", Value::Bool(true));
                }),
                ObjectRef::Thing(h) => {
                    self.edit_thing(h, |r| set_property(r, "hidden", Value::Bool(true)))
                }
            };
            n += changed as usize;
        }
        self.selection.clear();
        self.commit();
        n
    }

    /// Edit > Unhide All (Shift+H, `MainWindow.unhide_all_brushes`): every
    /// hidden brush and entity gets `hidden = false`, as one step.
    pub fn unhide_all(&mut self) -> usize {
        let brushes: Vec<Handle> = (0..self.world.brushes.len())
            .filter(|&r| {
                self.world.brushes.records[r]
                    .get("hidden")
                    .is_some_and(Value::truthy)
            })
            .map(|r| self.world.brushes.handle(r))
            .collect();
        let things: Vec<Handle> = (0..self.world.things.len())
            .filter(|&r| {
                self.world.things.flags[r] & fio_world::store::thing_flags::HIDDEN_ITSELF != 0
            })
            .map(|r| self.world.things.handle(r))
            .collect();
        if brushes.is_empty() && things.is_empty() {
            return 0;
        }
        self.begin("Unhide All");
        for &h in &brushes {
            self.edit_brush(h, |r| {
                r.insert("hidden", Value::Bool(false));
            });
        }
        for &h in &things {
            self.edit_thing(h, |r| set_property(r, "hidden", Value::Bool(false)));
        }
        self.commit();
        brushes.len() + things.len()
    }

    /// `MainWindow._copy_name(base, taken)`: taken is every name of the map.
    pub fn copy_name(&self, base: &str) -> String {
        let mut name = format!("{base} (copy)");
        let mut counter = 2;
        while self.name_taken(&name) {
            name = format!("{base} (copy {counter})");
            counter += 1;
        }
        name
    }

    /// Whether a brush or an entity has this name.
    pub fn name_taken(&self, name: &str) -> bool {
        !self.world.brushes.named(name).is_empty() || !self.world.things.named(name).is_empty()
    }

    /// Whether a copy of an entity of type `ty` is to be left out: the map
    /// has its only one. Counted in [`Editor::copies_refused`].
    fn copy_refused(&mut self, ty: &str) -> bool {
        let refused = singleton(&self.world, ty).is_some();
        self.copies_refused += usize::from(refused);
        refused
    }

    /// Shift+Space clone, placed at once (`clone_selected_object` then
    /// `finish_clone_placement`): copies offset by one grid step along the
    /// view's two axes (none outside a 2D view), each with a fresh id and a
    /// `(copy)` name; the copies become the selection.
    pub fn clone_selection(&mut self, view: Option<ViewKind>) -> Vec<ObjectRef> {
        self.copies_refused = 0;
        let mut sources = self.selection.clone();
        sources.retain(|o| {
            let ObjectRef::Thing(h) = o else { return true };
            let r = self.world.things.row(*h).unwrap();
            let ty = self.world.things.props[r]
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            !self.copy_refused(&ty)
        });
        if sources.is_empty() {
            return vec![];
        }
        self.begin("Clone");
        let mut delta = [Value::Float(0.0), Value::Float(0.0), Value::Float(0.0)];
        if let Some(v) = view {
            let (a, b) = v.clone_axes();
            delta[a] = self.grid.value();
            delta[b] = self.grid.value();
        }
        let mut clones = Vec::new();
        let mut pairs = Vec::new();
        for src in sources {
            let was = self.id_of(src);
            let new_obj = match src {
                ObjectRef::Brush(h) => {
                    let mut rec = self.world.brushes.record(h).unwrap().clone();
                    rec.insert("id", Value::Str(self.new_id()));
                    if let Some(Value::Str(n)) = rec.get("name").cloned() {
                        if !n.is_empty() {
                            rec.insert("name", Value::Str(self.copy_name(&n)));
                        }
                    }
                    let row = self.world.brushes.len();
                    ObjectRef::Brush(self.insert_brush(row, rec))
                }
                ObjectRef::Thing(h) => {
                    let r = self.world.things.row(h).unwrap();
                    let rec = self.world.thing_record(r);
                    let Ok(Some(thing)) =
                        self.registry.from_dict(&Value::Object(rec), &mut self.cx)
                    else {
                        continue;
                    };
                    let w = &self.world;
                    let taken =
                        |n: &str| !w.brushes.named(n).is_empty() || !w.things.named(n).is_empty();
                    let dup = thing.duplicate_named(taken, &mut *self.cx.ids);
                    let Value::Object(m) = dup.to_dict() else {
                        continue;
                    };
                    let row = self.world.things.len();
                    ObjectRef::Thing(self.insert_thing(row, m))
                }
            };
            self.translate_world(new_obj, &delta);
            clones.push(new_obj);
            pairs.push((was, new_obj));
        }
        self.regroup_copies(&clones);
        self.swaps_of_copies(&pairs);
        self.set_selection(clones.clone());
        self.commit();
        clones
    }

    /// The console's `clone`: a copy of `o`, as Shift+Space makes one, at
    /// `at`. None when the map may have only the one.
    pub fn clone_object(&mut self, o: ObjectRef, at: [f64; 3]) -> Option<ObjectRef> {
        let from = self.position_of(o)?;
        self.set_selection(vec![o]);
        self.begin("Clone");
        let made = self.clone_selection(None).first().copied();
        if let Some(copy) = made {
            self.translate_world(
                copy,
                &std::array::from_fn(|k| Value::Float(at[k] - from[k])),
            );
        }
        self.commit();
        made
    }

    /// The UUID of `o`.
    fn id_of(&self, o: ObjectRef) -> String {
        let id = match o {
            ObjectRef::Brush(h) => {
                let row = self.world.brushes.row(h);
                row.map(|r| self.world.brushes.ids[r].to_string())
            }
            ObjectRef::Thing(h) => {
                let row = self.world.things.row(h);
                row.map(|r| self.world.things.ids[r].to_string())
            }
        };
        id.unwrap_or_default()
    }

    /// Where `o` stands: a thing's place, a brush's middle.
    pub fn position_of(&self, o: ObjectRef) -> Option<[f64; 3]> {
        match o {
            ObjectRef::Thing(h) => {
                Some(self.world.things.pos[self.world.things.row(h)?].to_array())
            }
            ObjectRef::Brush(h) => {
                let pos = self.world.brushes.record(h)?.get("pos")?.as_array()?;
                Some([
                    pos.first()?.as_f64()?,
                    pos.get(1)?.as_f64()?,
                    pos.get(2)?.as_f64()?,
                ])
            }
        }
    }

    /// Ctrl+C (`copy_selection`).
    pub fn copy_selection(&mut self) -> usize {
        self.clipboard.clear();
        for o in self.selection.clone() {
            match o {
                ObjectRef::Brush(h) => self
                    .clipboard
                    .push(Clip::Brush(self.world.brushes.record(h).unwrap().clone())),
                ObjectRef::Thing(h) => {
                    let r = self.world.things.row(h).unwrap();
                    self.clipboard.push(Clip::Thing(self.world.thing_record(r)));
                }
            }
        }
        self.clipboard.len()
    }

    /// Ctrl+V (`paste_selection`): fresh ids, `(copy)` names, offset by
    /// `[grid, 0.0, grid]`, I/O connections dropped; the pasted objects
    /// become the selection.
    pub fn paste(&mut self) -> Vec<ObjectRef> {
        self.copies_refused = 0;
        let mut sources = self.clipboard.clone();
        sources.retain(|c| {
            let Clip::Thing(rec) = c else { return true };
            let ty = rec
                .get("properties")
                .and_then(|p| p.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("");
            !self.copy_refused(ty)
        });
        if sources.is_empty() {
            return vec![];
        }
        self.begin("Paste");
        let g = self.grid.value();
        let delta = [g.clone(), Value::Float(0.0), g];
        let mut out = Vec::new();
        let mut from = Vec::new();
        for c in sources {
            let (Clip::Brush(rec) | Clip::Thing(rec)) = &c;
            let id = rec.get("properties").unwrap_or(&Value::Null).get("id");
            let id = id.or_else(|| rec.get("id")).and_then(Value::as_str);
            from.push(id.unwrap_or("").to_string());
            match c {
                Clip::Brush(mut rec) => {
                    rec.insert("id", Value::Str(self.new_id()));
                    let base = match rec.get("name") {
                        Some(Value::Str(s)) => s.clone(),
                        Some(_) => String::new(),
                        None => "Brush".into(),
                    };
                    if !base.is_empty() {
                        rec.insert("name", Value::Str(self.copy_name(&base)));
                    }
                    if fio_geometry::brush::brush_has_geometry(&rec) {
                        let d =
                            DVec3::new(float(&delta[0]).unwrap(), 0.0, float(&delta[2]).unwrap());
                        fio_geometry::brush::translate_brush(&mut rec, d);
                    } else if let Some(p) = rec.get("pos").and_then(arr3).cloned() {
                        rec.insert(
                            "pos",
                            Value::Array((0..3).map(|k| pynum::add(&p[k], &delta[k])).collect()),
                        );
                    }
                    rec.remove("_io_connections");
                    rec.remove("io_connections");
                    let row = self.world.brushes.len();
                    out.push(ObjectRef::Brush(self.insert_brush(row, rec)));
                }
                Clip::Thing(mut rec) => {
                    let id = self.new_id();
                    if let Some(Value::Object(p)) = rec.get_mut("properties") {
                        p.insert("id", Value::Str(id));
                        let base = match p.get("name") {
                            Some(Value::Str(s)) => s.clone(),
                            Some(other) => fio_entities::pyval::py_str(other),
                            None => "Entity".into(),
                        };
                        p.insert("name", Value::Str(self.copy_name(&base)));
                        p.remove("_io_connections");
                        p.remove("io_connections");
                    }
                    if let Some(p) = rec.get("pos").and_then(arr3).cloned() {
                        rec.insert(
                            "pos",
                            Value::Array((0..3).map(|k| pynum::add(&p[k], &delta[k])).collect()),
                        );
                    }
                    rec.insert("io_connections", Value::Array(vec![]));
                    let row = self.world.things.len();
                    out.push(ObjectRef::Thing(self.insert_thing(row, rec)));
                }
            }
        }
        self.regroup_copies(&out);
        let pairs: Vec<_> = from.into_iter().zip(out.iter().copied()).collect();
        self.swaps_of_copies(&pairs);
        self.set_selection(out.clone());
        self.commit();
        out
    }

    /// An object's `brush_group` (`brush_groups.group_of`): a brush keeps it
    /// on itself, an entity in its properties; `''` when ungrouped.
    pub fn group_of(&self, o: ObjectRef) -> String {
        let v = match o {
            ObjectRef::Brush(h) => self.world.brushes.record(h).and_then(|r| r.get(GROUP_KEY)),
            ObjectRef::Thing(h) => self
                .world
                .things
                .row(h)
                .and_then(|r| self.world.things.props[r].get(GROUP_KEY)),
        };
        match v {
            Some(v) if v.truthy() => fio_entities::pyval::py_str(v).trim().to_string(),
            _ => String::new(),
        }
    }

    /// Whether an object is in the group `name`.
    fn group_taken(&self, name: &str) -> bool {
        let w = &self.world;
        let brush = |r| self.group_of(ObjectRef::Brush(w.brushes.handle(r))) == name;
        let thing = |r| self.group_of(ObjectRef::Thing(w.things.handle(r))) == name;
        w.brushes.grouped(name).into_iter().any(brush)
            || w.things.grouped(name).into_iter().any(thing)
    }

    /// `brush_groups.regroup_copies(copies, scene)`: fresh copies (a clone,
    /// a paste) leave their originals' groups, or they would be attached to
    /// the originals (moved with them, carried by their mover in Play).
    /// Copies of two or more members of one group become a group of their
    /// own, `'<name> (copy)'` (numbered while taken); a lone copy is
    /// ungrouped. Part of the caller's undo step.
    fn regroup_copies(&mut self, copies: &[ObjectRef]) {
        let mut by_group: Vec<(String, Vec<ObjectRef>)> = Vec::new();
        for &c in copies {
            let name = self.group_of(c);
            if name.is_empty() {
                continue;
            }
            match by_group.iter_mut().find(|(n, _)| *n == name) {
                Some((_, v)) => v.push(c),
                None => by_group.push((name, vec![c])),
            }
        }
        if by_group.is_empty() {
            return;
        }
        for (name, copied) in by_group {
            let new = if copied.len() < 2 {
                String::new()
            } else {
                let (mut new, mut number) = (format!("{name} (copy)"), 2);
                while self.group_taken(&new) {
                    new = format!("{name} (copy {number})");
                    number += 1;
                }
                new
            };
            for o in copied {
                // `set_group`: the name set, or the key popped.
                let apply = |m: &mut Map| {
                    if new.is_empty() {
                        m.remove(GROUP_KEY);
                    } else {
                        m.insert(GROUP_KEY, Value::Str(new.clone()));
                    }
                };
                match o {
                    ObjectRef::Brush(h) => {
                        self.edit_brush(h, apply);
                    }
                    ObjectRef::Thing(h) => {
                        self.edit_thing(h, |rec| {
                            if let Some(Value::Object(p)) = rec.get_mut("properties") {
                                apply(p);
                            }
                        });
                    }
                }
            }
        }
    }

    /// Place a new entity of class `class` from a 2D view's "add" menu at the
    /// snapped click point `at` (in the view's axes): Python's `pos_3d` rules,
    /// the class tweaks, then `place_thing_clear` along the view's depth.
    pub fn place_entity(
        &mut self,
        class: &str,
        view: ViewKind,
        at: [f64; 2],
    ) -> Result<Handle, EditorError> {
        if let Some(only) = singleton(&self.world, class) {
            self.set_selection([only]);
            return Err(EditorError::OnlyOne);
        }
        self.place_with(class, view, at, class, &Map::new(), 0.0, None)
    }

    /// The same, with `props` over the class's own; `called` in the undo
    /// step's name. In the Top view it stands on `floor`, or floats that far
    /// over it.
    pub(crate) fn place_with(
        &mut self,
        class: &str,
        view: ViewKind,
        at: [f64; 2],
        called: &str,
        props: &Map,
        floor: f64,
        floats: Option<f64>,
    ) -> Result<Handle, EditorError> {
        let (i1, i2) = view.axes();
        let mut pos = vec![Value::Int(0), Value::Int(40), Value::Int(0)];
        pos[i1] = Value::Float(at[0]);
        pos[i2] = Value::Float(at[1]);
        if view == ViewKind::Top {
            pos[1] = Value::Int(40);
        }
        let feet_from = |pos: &Vec<Value>| {
            if view == ViewKind::Top {
                floor
            } else {
                float(&pos[1]).unwrap_or(0.0)
            }
        };
        if class == "PlayerStart" {
            let feet = placement::standing_feet(
                float(&pos[0]).unwrap(),
                float(&pos[2]).unwrap(),
                feet_from(&pos),
                PLAYER_HULL_SIZE[1],
                &self.world.brushes.records,
            );
            pos[1] = Value::Float(feet + PLAYER_HULL_SIZE[1] / 2.0);
        }
        if let Some(over) = floats.filter(|_| view == ViewKind::Top) {
            let [x, z] = [&pos[0], &pos[2]].map(|v| float(v).unwrap());
            let floor = placement::standing_feet(x, z, floor, over, &self.world.brushes.records);
            pos[1] = Value::Float(floor + over);
        }
        let pos_v = Value::Array(pos.clone());
        let mut thing = self
            .registry
            .construct(class, Some(&pos_v), None, &mut self.cx)
            .map_err(|e| EditorError::Entity(format!("{class}: {e}")))?;
        match class {
            "Monster" => {
                let h = thing
                    .properties
                    .get("sprite_height")
                    .and_then(float)
                    .unwrap_or(0.0);
                let centre = feet_from(&pos) + h / 2.0;
                thing.pos =
                    Value::Array(vec![pos[0].clone(), Value::Float(centre), pos[2].clone()]);
            }
            "LogicGate" => thing.set_property("logic_type", Value::Str("AND".into())),
            "LogicState" => thing.set_property("initial_data", Value::Object(Map::new())),
            "LevelChanger" => {
                thing.set_property("target_map", Value::Str(String::new()));
                // Named as the editor calls it (Rust only).
                if let Some(n) = thing
                    .properties
                    .get("name")
                    .and_then(Value::as_str)
                    .and_then(|n| n.strip_prefix("LevelChanger_"))
                {
                    let name = format!("WorldChanger_{n}");
                    thing.set_property("name", Value::Str(name));
                }
            }
            "Portal" => thing.set_property("rotation", Value::Array(vec![Value::Float(0.0); 3])),
            // Placed by hand it is a view of the map (`fio_sim::views`): one
            // made in code, or of an older map, only when it is ticked.
            "LogicCamera" => {
                for key in ["view_at_start", "view_for_spectators", "view_at_end"] {
                    thing.set_property(key, Value::Bool(true));
                }
                thing.set_property("rotation", Value::Array(vec![Value::Float(0.0); 3]));
            }
            _ => {}
        }
        for (k, v) in props.iter() {
            thing.set_property(k, v.clone());
        }
        let Value::Object(mut rec) = thing.to_dict() else {
            return Err(EditorError::Entity("to_dict".into()));
        };
        // place_clear_of_solid, before the checkpoint.
        if let Some(p) = rec.get("pos").and_then(arr3) {
            let p3 = [
                float(&p[0]).unwrap_or(0.0),
                float(&p[1]).unwrap_or(0.0),
                float(&p[2]).unwrap_or(0.0),
            ];
            let props = rec
                .get("properties")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let half = placement::thing_half_extents(&props);
            if let Some(moved) = placement::place_clear(
                p3,
                half,
                &self.world.brushes.records,
                Some(view.depth_axis()),
            ) {
                rec.insert("pos", Value::vec3(moved));
            }
        }
        self.begin(&format!("Add {called}"));
        let row = self.world.things.len();
        let h = self.insert_thing(row, rec);
        self.set_selection([ObjectRef::Thing(h)]);
        self.commit();
        Ok(h)
    }

    // ------------------------------------------------------------------
    // Primitives: each joins the open operation (or is one step of its
    // own), so what is wrapped in `begin`/`commit` undoes as one.
    // ------------------------------------------------------------------

    /// Append a brush record; an `id` is assigned when it has none.
    pub fn add_brush(&mut self, mut rec: Map) -> Handle {
        if !rec.contains_key("id") {
            let id = self.new_id();
            rec.insert("id", Value::Str(id));
        }
        self.begin("Add brush");
        let row = self.world.brushes.len();
        let h = self.insert_brush(row, rec);
        self.commit();
        h
    }

    /// Append an entity of `class` at `pos` (constructed through the
    /// registry, so the class's defaults apply), then `props` over them.
    pub fn add_entity(
        &mut self,
        class: &str,
        pos: [f64; 3],
        props: &Map,
    ) -> Result<Handle, EditorError> {
        let pos_v = Value::vec3(pos);
        let mut thing = self
            .registry
            .construct(class, Some(&pos_v), None, &mut self.cx)
            .map_err(|e| EditorError::Entity(format!("{class}: {e}")))?;
        for (k, v) in props.iter() {
            thing.set_property(k, v.clone());
        }
        let Value::Object(rec) = thing.to_dict() else {
            return Err(EditorError::Entity("to_dict".into()));
        };
        self.begin(&format!("Add {class}"));
        let row = self.world.things.len();
        let h = self.insert_thing(row, rec);
        self.commit();
        Ok(h)
    }

    /// What 2D picking and the marquee leave out: the view filters, and
    /// locked objects when `locked_not_selectable_2d` is on.
    pub fn skips_2d(&self, o: ObjectRef) -> bool {
        self.view_hidden.contains(&o) || (self.locked_not_selectable_2d && self.is_locked(o))
    }

    /// Remove one object (deselecting it).
    pub fn remove_object(&mut self, o: ObjectRef) -> bool {
        self.begin("Remove");
        let removed = self.remove_obj(o);
        self.commit();
        removed
    }

    /// The console's `_remove_entities` (`delete`, `delete all <type>`,
    /// `portal_delete`): every object of `objects` that still exists is
    /// removed, as one step named `label`. As Delete, the sky moves with a
    /// deleted primary PlayerStart. Returns how many went.
    pub fn remove_objects(&mut self, label: &str, objects: &[ObjectRef]) -> usize {
        self.begin(label);
        let primary_start = self.primary_start().map(ObjectRef::Thing);
        let sky = self.sky_image_path();
        let primary_deleted = primary_start.is_some_and(|p| objects.contains(&p));
        let n = self.remove_objs(objects);
        if primary_deleted && n > 0 {
            self.settle_player_starts();
            self.canonicalize_sky(Some(sky));
        }
        self.commit();
        n
    }

    /// The console's `connect` / `disconnect` (`add_connection`,
    /// `set_connections`): `o`'s I/O connections become `io`, as one step
    /// named `label`; the I/O tab's [`Editor::edit_connections`] with no
    /// target to name (a brush with none left loses the key, as Python
    /// writes it).
    pub fn set_connections(&mut self, o: ObjectRef, label: &str, io: Vec<Value>) -> bool {
        self.edit_connections(o, label, io, None)
    }

    /// The console's `spawn` and `portal_create`: each entity constructed
    /// through the registry (its class defaults, its name and id), its
    /// `props` written over, appended in order, all as one step named
    /// `label`. With `select`, they become the selection.
    pub fn add_entities(
        &mut self,
        label: &str,
        entities: &[crate::command::NewEntity],
        select: bool,
    ) -> Result<Vec<ObjectRef>, EditorError> {
        let mut recs = Vec::with_capacity(entities.len());
        for e in entities {
            let mut thing = self
                .registry
                .construct(&e.class, Some(&e.pos), e.ctor.clone(), &mut self.cx)
                .map_err(|err| EditorError::Entity(format!("{}: {err}", e.class)))?;
            for (k, v) in e.props.iter() {
                thing.set_property(k, v.clone());
            }
            let Value::Object(rec) = thing.to_dict() else {
                return Err(EditorError::Entity("to_dict".into()));
            };
            recs.push(rec);
        }
        self.begin(label);
        let mut made = Vec::with_capacity(recs.len());
        for rec in recs {
            let row = self.world.things.len();
            made.push(ObjectRef::Thing(self.insert_thing(row, rec)));
        }
        if select {
            self.set_selection(made.iter().copied());
        }
        self.commit();
        Ok(made)
    }

    /// A new entity's record, as `class(pos=pos)` makes it: the class's
    /// defaults, a name and an id. Nothing is added to the map.
    pub fn new_thing_record(&mut self, class: &str, pos: &Value) -> Result<Map, EditorError> {
        let thing = self
            .registry
            .construct(class, Some(pos), None, &mut self.cx)
            .map_err(|e| EditorError::Entity(format!("{class}: {e}")))?;
        match thing.to_dict() {
            Value::Object(rec) => Ok(rec),
            _ => Err(EditorError::Entity("to_dict".into())),
        }
    }

    /// Append these finished records, brushes and entities, as one step.
    pub fn add_records(&mut self, label: &str, brushes: &[Map], things: &[Map]) -> Vec<ObjectRef> {
        self.begin(label);
        let mut made = Vec::with_capacity(brushes.len() + things.len());
        for rec in brushes {
            let row = self.world.brushes.len();
            made.push(ObjectRef::Brush(self.insert_brush(row, rec.clone())));
        }
        for rec in things {
            let row = self.world.things.len();
            made.push(ObjectRef::Thing(self.insert_thing(row, rec.clone())));
        }
        self.commit();
        made
    }

    /// Set one brush field (the inspector), as one step.
    pub fn set_brush_field(&mut self, h: Handle, key: &str, value: Value) -> bool {
        self.begin(&format!("Set {key}"));
        let set = |r: &mut Map| {
            r.insert(key, value);
        };
        let changed = match crate::texture_lock::reshapes(key) {
            true => self.reshape_brush(h, set),
            false => self.edit_brush(h, set),
        };
        self.commit();
        changed
    }

    /// Replace a brush's whole record (the property editor's brush kinds),
    /// as one step named `label`.
    pub fn set_brush_record(&mut self, h: Handle, label: &str, record: Map) -> bool {
        self.begin(label);
        let changed = self.edit_brush(h, |r| *r = record);
        self.commit();
        changed
    }

    /// Replace an entity's properties (the property editor's grouped
    /// edits), as one step named `label`.
    pub fn set_thing_props(&mut self, h: Handle, label: &str, props: Map) -> bool {
        // The primary PlayerStart owns the map's HD sky and its sky image:
        // one set or cleared there leaves no other start with one
        // (`hd_sky_panel.store`, `canonicalize_sky_image_ownership`).
        let own = (self.primary_start() == Some(h))
            .then(|| self.world.things.row(h))
            .flatten()
            .map(|r| {
                let was = &self.world.things.props[r];
                (
                    HD_KEYS.iter().any(|k| was.get(k) != props.get(k)),
                    was.get("sky_image") != props.get("sky_image"),
                )
            });
        let hd: Vec<(&'static str, Value)> = match own {
            Some((true, _)) => HD_KEYS
                .iter()
                .filter_map(|k| props.get(k).map(|v| (*k, v.clone())))
                .collect(),
            _ => Vec::new(),
        };
        let sky = props
            .get("sky_image")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        self.begin(label);
        let changed = self.edit_thing(h, |rec| {
            rec.insert("properties", Value::Object(props));
        });
        match own {
            Some((true, image)) => {
                self.canonicalize_hd_sky(&hd);
                if image {
                    self.canonicalize_sky(Some(sky));
                }
            }
            Some((_, true)) => self.canonicalize_sky(Some(sky)),
            _ => {}
        }
        self.commit();
        changed
    }

    /// Set one entity property (the inspector), as one step.
    pub fn set_thing_property(&mut self, h: Handle, key: &str, value: Value) -> bool {
        self.begin(&format!("Set {key}"));
        let changed = self.edit_thing(h, |rec| {
            if let Some(Value::Object(p)) = rec.get_mut("properties") {
                p.insert(key, value);
            }
        });
        self.commit();
        changed
    }

    /// Move an entity to an absolute position (the inspector), as one step.
    pub fn set_thing_pos(&mut self, h: Handle, pos: [f64; 3]) -> bool {
        self.begin("Move");
        let changed = self.edit_thing(h, |rec| {
            rec.insert("pos", Value::vec3(pos));
        });
        self.commit();
        changed
    }

    /// Rows of the PlayerStarts, in list order (`state.player_starts()`).
    fn start_rows(&self) -> Vec<usize> {
        (self.world.things)
            .of_kind(fio_world::Kind::PlayerStart)
            .collect()
    }

    /// `resolve_player_start()`: the primary start (`pick_start(..., None)`).
    pub fn primary_start(&self) -> Option<Handle> {
        let rows = self.start_rows();
        let props: Vec<&Map> = rows.iter().map(|&r| &self.world.things.props[r]).collect();
        let key = |i: usize| match props[i].get("creation_index") {
            Some(Value::Int(c)) => (0, *c, i),
            _ => (1, 0, i),
        };
        let primaries: Vec<usize> = (0..props.len())
            .filter(|&i| props[i].get("primary") == Some(&Value::Bool(true)))
            .collect();
        let pool: Vec<usize> = if primaries.is_empty() {
            (0..props.len()).collect()
        } else {
            primaries
        };
        pool.into_iter()
            .min_by_key(|&i| key(i))
            .map(|i| self.world.things.handle(rows[i]))
    }

    /// `sky_image_path_from_map()`: the primary's `sky_image`, else the
    /// earliest-created start's, else any other start's, stripped.
    pub fn sky_image_path(&self) -> String {
        let rows = self.start_rows();
        let sky = |r: usize| match self.world.things.props[r].get("sky_image") {
            Some(Value::Str(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
            _ => None,
        };
        let primary = self.primary_start().and_then(|h| self.world.things.row(h));
        if let Some(v) = primary.and_then(sky) {
            return v;
        }
        let key = |r: usize| match self.world.things.props[r].get("creation_index") {
            Some(Value::Int(c)) => (0, *c, r),
            _ => (1, 0, r),
        };
        let earliest = rows.iter().copied().min_by_key(|&r| key(r));
        let mut ordered: Vec<usize> = earliest.into_iter().collect();
        ordered.extend(
            rows.iter()
                .copied()
                .filter(|&r| Some(r) != primary && Some(r) != earliest),
        );
        ordered.into_iter().find_map(sky).unwrap_or_default()
    }

    /// `canonicalize_sky_image_ownership(path)`: one panorama, on the primary
    /// PlayerStart; every other start loses its `sky_image`.
    pub fn canonicalize_sky(&mut self, path: Option<String>) {
        let path = path
            .unwrap_or_else(|| self.sky_image_path())
            .trim()
            .to_string();
        let primary = self.primary_start();
        if let Some(h) = primary {
            self.edit_thing(h, |rec| {
                if let Some(Value::Object(p)) = rec.get_mut("properties") {
                    if !path.is_empty() {
                        if p.get("sky_image") != Some(&Value::Str(path.clone())) {
                            p.insert("sky_image", Value::Str(path.clone()));
                        }
                    } else {
                        p.remove("sky_image");
                    }
                }
            });
        }
        for r in self.start_rows() {
            let h = self.world.things.handle(r);
            if Some(h) != primary && self.world.things.props[r].contains_key("sky_image") {
                self.edit_thing(h, |rec| {
                    if let Some(Value::Object(p)) = rec.get_mut("properties") {
                        p.remove("sky_image");
                    }
                });
            }
        }
    }

    /// `_player_starts_in_recovery_order()`: the starts other than the
    /// primary, the earliest created first.
    fn other_starts(&self) -> Vec<usize> {
        let rows = self.start_rows();
        let primary = self.primary_start().and_then(|h| self.world.things.row(h));
        let key = |r: usize| match self.world.things.props[r].get("creation_index") {
            Some(Value::Int(c)) => (0, *c, r),
            _ => (1, 0, r),
        };
        let earliest = rows.iter().copied().min_by_key(|&r| key(r));
        let mut ordered: Vec<usize> = earliest.into_iter().collect();
        ordered.extend(rows.iter().copied().filter(|&r| Some(r) != earliest));
        ordered.retain(|&r| Some(r) != primary);
        ordered
    }

    /// `hd_sky_properties_from_map()` (`hd_graphics.resolve_properties`):
    /// each `hd_*` key from the primary start, else the first other start
    /// that has it.
    pub fn hd_sky_properties(&self) -> Vec<(&'static str, Value)> {
        let present = |v: &Value| {
            !matches!(v, Value::Null) && !matches!(v, Value::Str(s) if s.trim().is_empty())
        };
        let mut order: Vec<usize> = self
            .primary_start()
            .and_then(|h| self.world.things.row(h))
            .into_iter()
            .collect();
        order.extend(self.other_starts());
        HD_KEYS
            .iter()
            .filter_map(|k| {
                order
                    .iter()
                    .find_map(|&r| {
                        self.world.things.props[r]
                            .get(k)
                            .filter(|v| present(v))
                            .cloned()
                    })
                    .map(|v| (*k, v))
            })
            .collect()
    }

    /// `canonicalize_hd_sky_ownership(resolved)`: the HD sky on the primary
    /// start, and no `hd_*` key on any other.
    pub fn canonicalize_hd_sky(&mut self, resolved: &[(&'static str, Value)]) {
        let Some(primary) = self.primary_start() else {
            return;
        };
        let r = self.world.things.row(primary).unwrap();
        let p = &self.world.things.props[r];
        let touched = HD_KEYS
            .iter()
            .any(|k| match resolved.iter().find(|(rk, _)| rk == k) {
                Some((_, v)) => p.get(k) != Some(v),
                None => p.contains_key(k),
            });
        if touched {
            self.edit_thing(primary, |rec| {
                if let Some(Value::Object(p)) = rec.get_mut("properties") {
                    for k in HD_KEYS {
                        match resolved.iter().find(|(rk, _)| *rk == k) {
                            Some((_, v)) => {
                                p.insert(k, v.clone());
                            }
                            None => {
                                p.remove(k);
                            }
                        }
                    }
                }
            });
        }
        for r in self.other_starts() {
            if HD_KEYS
                .iter()
                .any(|k| self.world.things.props[r].contains_key(k))
            {
                let h = self.world.things.handle(r);
                self.edit_thing(h, |rec| {
                    if let Some(Value::Object(p)) = rec.get_mut("properties") {
                        for k in HD_KEYS {
                            p.remove(k);
                        }
                    }
                });
            }
        }
    }

    /// `_make_primary_start(thing)`: `h` becomes the level's one primary
    /// PlayerStart, as one step; it takes the old primary's sky cycle when
    /// it has none (`sky_cycle_panel.move_to_primary`), and the sky image
    /// and HD sky stay the map's, now on it.
    pub fn make_primary_start(&mut self, h: Handle) -> bool {
        let Some(row) = self.world.things.row(h) else {
            return false;
        };
        if &*self.world.things.kind[row] != "playerstart"
            || self.world.things.props[row].get("primary") == Some(&Value::Bool(true))
        {
            return false;
        }
        let sky = self.sky_image_path();
        let hd = self.hd_sky_properties();
        let old = self.primary_start();
        self.begin("Make Primary Start");
        for r in self.start_rows() {
            let other = self.world.things.handle(r);
            let primary = Value::Bool(other == h);
            if self.world.things.props[r].get("primary") != Some(&primary) {
                self.edit_thing(other, |rec| {
                    if let Some(Value::Object(p)) = rec.get_mut("properties") {
                        p.insert("primary", primary);
                    }
                });
            }
        }
        if let Some(old) = old.filter(|o| *o != h) {
            let old_row = self.world.things.row(old).unwrap();
            if let Some(cycle) = sky_cycle_value(&self.world.things.props[old_row]) {
                let raw = self.world.things.props[old_row]
                    .get(SKY_CYCLE)
                    .cloned()
                    .unwrap_or(cycle);
                if sky_cycle_value(&self.world.things.props[row]).is_none() {
                    self.edit_thing(h, |rec| {
                        if let Some(Value::Object(p)) = rec.get_mut("properties") {
                            p.insert(SKY_CYCLE, raw);
                        }
                    });
                }
                self.edit_thing(old, |rec| {
                    if let Some(Value::Object(p)) = rec.get_mut("properties") {
                        p.remove(SKY_CYCLE);
                    }
                });
            }
        }
        self.canonicalize_sky(Some(sky));
        self.canonicalize_hd_sky(&hd);
        self.commit();
        true
    }

    /// The property panel shows the primary selection, and building its page
    /// writes some classes' defaults into the entity (`PropertyEditor`
    /// `_build_monster_groups`, `_build_pathnode_group`,
    /// `_build_spawner_group`). Call when the panel (re)shows the primary.
    pub fn show_in_panel(&mut self) {
        let Some(ObjectRef::Thing(h)) = self.primary() else {
            return;
        };
        let Some(r) = self.world.things.row(h) else {
            return;
        };
        let kind = self.world.things.kind[r].to_string();
        let defaults: Vec<(&str, Value)> = match kind.as_str() {
            "monster" => vec![
                ("sight", Value::Int(512)),
                ("triggered", Value::Bool(false)),
                ("wake_on_sight", Value::Bool(true)),
                ("can_hear", Value::Bool(false)),
                ("dead", Value::Bool(false)),
                ("non_hostile", Value::Bool(false)),
                ("portal_aware", Value::Bool(false)),
                ("team", Value::Str(String::new())),
                ("patrol", Value::Bool(false)),
                ("patrol_target", Value::Str(String::new())),
                ("patrol_mode", Value::Str("loop".into())),
            ],
            "pathnode" => vec![
                ("radius", Value::Float(256.0)),
                ("show_radius", Value::Bool(false)),
                ("affects_type", Value::Str("both".into())),
                ("next_node", Value::Str(String::new())),
                ("wait_time", Value::Float(0.0)),
                ("speed", Value::Float(1.0)),
            ],
            "logicspawner" => vec![("spawn_properties", Value::Object(Map::new()))],
            _ => return,
        };
        if defaults
            .iter()
            .all(|(k, _)| self.world.things.props[r].contains_key(k))
        {
            return;
        }
        self.amend_top(|ed| {
            ed.edit_thing(h, |rec| {
                if let Some(Value::Object(p)) = rec.get_mut("properties") {
                    for (k, v) in defaults {
                        if !p.contains_key(k) {
                            p.insert(k, v);
                        }
                    }
                }
            });
        });
    }

    /// `settle_player_starts()` inside the open operation: unique
    /// `creation_index`, exactly one `primary` (`engine/player_starts.py::settle`).
    fn settle_player_starts(&mut self) {
        let rows = self.start_rows();
        if rows.is_empty() {
            return;
        }
        let mut props: Vec<Map> = rows
            .iter()
            .map(|&r| self.world.things.props[r].clone())
            .collect();
        let is_index = |v: Option<&Value>| matches!(v, Some(Value::Int(_)));
        let mut next = props
            .iter()
            .filter_map(|p| match p.get("creation_index") {
                Some(Value::Int(i)) => Some(*i),
                _ => None,
            })
            .max()
            .unwrap_or(-1)
            + 1;
        let mut seen = HashSet::new();
        for p in props.iter_mut() {
            let idx = p.get("creation_index");
            let dup = match idx {
                Some(Value::Int(i)) => seen.contains(i),
                _ => false,
            };
            if !is_index(idx) || dup {
                p.insert("creation_index", Value::Int(next));
                next += 1;
            }
            if let Some(Value::Int(i)) = p.get("creation_index") {
                seen.insert(*i);
            }
        }
        let key = |pos: usize, p: &Map| match p.get("creation_index") {
            Some(Value::Int(i)) => (0, *i, pos),
            _ => (1, 0, pos),
        };
        let primaries: Vec<usize> = (0..props.len())
            .filter(|&i| props[i].get("primary") == Some(&Value::Bool(true)))
            .collect();
        let pool: Vec<usize> = if primaries.is_empty() {
            (0..props.len()).collect()
        } else {
            primaries
        };
        let keep = pool.into_iter().min_by_key(|&i| key(i, &props[i]));
        for (i, p) in props.iter_mut().enumerate() {
            let primary = Some(i) == keep;
            if p.get("primary") != Some(&Value::Bool(primary)) {
                p.insert("primary", Value::Bool(primary));
            }
        }
        for (k, &r) in rows.iter().enumerate() {
            if self.world.things.props[r] != props[k] {
                let h = self.world.things.handle(r);
                let new = props[k].clone();
                self.edit_thing(h, |rec| {
                    rec.insert("properties", Value::Object(new));
                });
            }
        }
    }
}

/// `datetime.now().isoformat(timespec='seconds')` (UTC here: no tz database).
pub fn now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// `_keep_backup(path, data)`: the previous file goes to `<path>.bak`
/// unless it already holds exactly `data`.
fn keep_backup(path: &Path, data: &[u8]) {
    if let Ok(old) = std::fs::read(path) {
        if old != data {
            let mut bak = path.as_os_str().to_owned();
            bak.push(".bak");
            let _ = fio_format::fileio::write_bytes_atomic(PathBuf::from(bak), &old);
        }
    }
}

/// Set `properties[key]` on an entity's map record (Python's
/// `set_live_flag` on a Thing), making the object if it is missing.
fn set_property(rec: &mut Map, key: &str, v: Value) {
    match rec.get_mut("properties") {
        Some(Value::Object(p)) => {
            p.insert(key, v);
        }
        _ => {
            let mut p = Map::new();
            p.insert(key, v);
            rec.insert("properties", Value::Object(p));
        }
    }
}

/// `engine.hd_graphics.KEYS`: the HD sky and look a map keeps on its
/// primary PlayerStart.
pub const HD_KEYS: [&str; 32] = [
    "hd_sky",
    "hd_sun",
    "hd_sun_azimuth",
    "hd_sun_elevation",
    "hd_sun_color",
    "hd_sun_intensity",
    "hd_shadow_strength",
    "hd_sun_classic",
    "hd_turbidity",
    "hd_rayleigh",
    "hd_mie",
    "hd_mie_g",
    "hd_clouds",
    "hd_cloud_cover",
    "hd_cloud_softness",
    "hd_wind_x",
    "hd_wind_z",
    "hd_cloud_shadows",
    "hd_ground_color",
    "hd_haze",
    "hd_haze_falloff",
    "hd_brightness",
    "hd_exposure",
    "hd_bloom",
    "hd_ao",
    "hd_tint",
    "hd_saturation",
    "hd_contrast",
    "hd_ambient_color",
    "hd_ambient",
    "hd_vignette",
    "hd_grain",
];

/// `engine.sky_cycle.PROPERTY`.
pub const SKY_CYCLE: &str = "sky_cycle";

/// `sky_cycle_panel.stored_value`: a start's `sky_cycle` as an object
/// (stored so, or as JSON text) when it is a non-empty one.
pub fn sky_cycle_value(props: &Map) -> Option<Value> {
    let v = match props.get(SKY_CYCLE)? {
        Value::Str(s) if s.trim().is_empty() => return None,
        Value::Str(s) => fio_json::parse(s).ok()?,
        v => v.clone(),
    };
    match &v {
        Value::Object(m) if !m.is_empty() => Some(v),
        _ => None,
    }
}

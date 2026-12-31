//! What the editor's user asks for, as data: the only way an app changes
//! the World while editing.
//!
//! The app does not call the editor's operations itself. It queues
//! [`Command`]s while it builds a frame (reading the World as it stands),
//! and the World's owner applies them in order at one point in the frame
//! ([`Editor::apply`]), on whichever thread owns the World then. What each
//! one did comes back as an [`Outcome`], which the app turns into its status
//! line. Undo and redo are commands like any other.
//!
//! Because a command is plain data and `apply` is the only entry, a run of
//! commands replays to the same World: the same saved text, selection and
//! history (`tests/commands.rs`).

use crate::area::AreaSelect;
use crate::editor::{Arrow, Editor, EditorError};
use crate::gesture::{Mods, Tool};
use crate::grid::ViewKind;
use fio_json::Value;
use fio_world::slots::Handle;
use fio_world::ObjectRef;
use std::path::PathBuf;

/// What a Save says while the map is played (Rust only: the app leaves Play
/// before it saves; this is for whatever else asks).
pub const SAVED_IN_PLAY: &str = "the world is being played: leave Play, then save";

/// One editor action.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Replace the selection (outliner click).
    Select(Vec<ObjectRef>),
    /// Add or remove one object (outliner Ctrl/Shift click).
    ToggleSelected(ObjectRef),
    /// Drop selected objects that no longer exist.
    PruneSelection,
    /// A 2D view's left button went down.
    Press2d {
        view: ViewKind,
        tool: Tool,
        at: [f64; 2],
        mods: Mods,
        zoom: f64,
    },
    /// The pointer moved with the button held.
    Move2d {
        at: [f64; 2],
    },
    /// The button came up: ends a drag, draw or marquee.
    Release2d {
        mods: Mods,
        zoom: f64,
    },
    /// Shift+R: the free-rotate tool on or off (`set_rotate_mode`); off,
    /// or Esc mid-drag ([`Command::CancelRotate`]), aborts a drag.
    SetRotateMode(bool),
    /// Esc during a rotate drag (`cancel_rotate`).
    CancelRotate,
    /// Object, Vertex, Edge or Face mode (`set_component_mode`).
    SetComponentMode(crate::ComponentMode),
    /// X: the clip tool on or off.
    SetClipMode(bool),
    /// Enter with the clip tool on; `split` (Shift) keeps both halves.
    ApplyClip {
        split: bool,
    },
    /// Esc with clip points placed: they go.
    ClearClip,
    /// The strip's Keep: a side of the cut whatever the cursor does, or both.
    KeepClip(crate::clip::Keep),
    /// Drags land on the grid, or go freely.
    ToggleSnap,
    /// Rotate 90° ([`Editor::quarter_turn`]).
    QuarterTurn {
        view: ViewKind,
        back: bool,
    },
    /// Drop to Floor, by [`Editor::drops`].
    Lower(Vec<(ObjectRef, f64)>),
    /// Snap what is selected ([`Editor::snap_selection`]).
    SnapSelection,
    /// The selected brushes into one ([`Editor::merge`]).
    Merge,
    /// The pointer moved over a 2D view with no button down
    /// ([`Editor::hover_2d`]).
    Hover2d {
        view: ViewKind,
        at: [f64; 2],
        zoom: f64,
    },
    /// Esc, or a right click, with something in hand: everything back.
    CancelHeld,
    /// R: the 3D gizmo's mode.
    SetGizmoMode(crate::gizmo::GizmoMode),
    /// The 3D view's left button went down on the gizmo or a component.
    Press3d {
        camera: crate::gizmo::Camera,
        at: [f64; 2],
        mods: Mods,
    },
    /// It went down on the end of a cable: on this PathNode.
    PressCable {
        node: Handle,
        camera: crate::gizmo::Camera,
        at: [f64; 2],
    },
    /// A Face Mode press became a drag of the face `face`.
    PressFace {
        brush: Handle,
        face: String,
        camera: crate::gizmo::Camera,
        at: [f64; 2],
        shear: bool,
    },
    Drag3d {
        camera: crate::gizmo::Camera,
        at: [f64; 2],
        ctrl: bool,
    },
    Release3d,
    /// Ctrl+K's drag let go on `target` ([`Editor::connect_entities`]).
    Link {
        source: ObjectRef,
        target: ObjectRef,
    },
    /// Shift+Space with the copies following the cursor until a click.
    CloneCarry {
        view: Option<ViewKind>,
    },
    /// Convert To > Light Volume.
    LightVolumeFromBrush(Handle),
    /// Convert To > Gravity Volume, or back to plain brushes.
    ToggleGravityVolumes(Vec<Handle>),
    /// Convert To > Section, or back to plain brushes.
    ToggleSections(Vec<Handle>),
    /// Select Inside: what is in the box, and the box goes.
    SelectInside {
        brush: Handle,
        view: ViewKind,
    },
    /// Portal > Portal Pair (linked).
    PlacePortalPair {
        view: ViewKind,
        at: [f64; 2],
    },
    /// Shift+wheel (radius) or Ctrl+wheel (intensity) over a 2D view with a
    /// light selected.
    LightWheel {
        up: bool,
        intensity: bool,
    },
    /// A click in the 3D view at a pixel; Alt goes on to what is behind.
    Pick3d {
        camera: crate::gizmo::Camera,
        at: [f64; 2],
        cycle: bool,
    },
    Nudge {
        view: ViewKind,
        arrow: Arrow,
        shift: bool,
    },
    Delete,
    Hide,
    UnhideAll,
    /// Shift+Space, offset along the view the pointer is over.
    Clone {
        view: Option<ViewKind>,
    },
    Copy,
    Paste,
    Undo,
    Redo,
    /// The 2D views' context menu: place an entity of `class` at `at`.
    PlaceEntity {
        class: String,
        view: ViewKind,
        at: [f64; 2],
    },
    /// The same menu's "Pickup", and a game's own: one that is ready to use.
    /// In the Top view it goes on the floor below the height `under`.
    PlaceReady {
        what: Box<crate::ready::Ready>,
        view: ViewKind,
        at: [f64; 2],
        under: f64,
    },
    /// The inspector: a brush field (`pos`, `size`, or any other).
    SetBrushField {
        brush: Handle,
        key: String,
        value: Value,
    },
    SetThingPos {
        thing: Handle,
        pos: [f64; 3],
    },
    SetThingProperty {
        thing: Handle,
        key: String,
        value: Value,
    },
    /// The property editor: the brush's whole record becomes `record`, as
    /// one step named `label` (a brush made a trigger, a door, water...).
    SetBrushRecord {
        brush: Handle,
        label: String,
        record: fio_json::Map,
    },
    /// The property editor: an entity's properties become `props`, as one
    /// step named `label` (a monster's type with its sprite size ...).
    SetThingProps {
        thing: Handle,
        label: String,
        props: fio_json::Map,
    },
    /// The property editor's I/O tab (`IOEditorWidget`): `object`'s output
    /// connections become `connections` (`OutputConnection.to_dict()`
    /// records), as one step named `label`; `name_target` names (and gives
    /// a UUID) a target picked unnamed from the dialog's drop-down
    /// ([`Editor::edit_connections`]).
    EditConnections {
        object: ObjectRef,
        label: String,
        connections: Vec<Value>,
        name_target: Option<(ObjectRef, String)>,
    },
    /// The GUI Editor: `face` of `object` gets the GUI `layout`; edits of
    /// one `burst` (not 0) are one step ([`Editor::edit_gui`]).
    EditGui {
        object: ObjectRef,
        face: String,
        layout: fio_json::Map,
        label: String,
        burst: u64,
    },
    /// The property editor's Primary box: `thing` becomes the primary
    /// PlayerStart (`_make_primary_start`).
    MakePrimaryStart(Handle),
    /// Several commands as one undo step named `label` (one `save_state`
    /// before a panel edit that writes more than one object).
    Together {
        label: String,
        commands: Vec<Command>,
    },
    /// As [`Command::Together`], but a run of them with the same `run`
    /// (nothing else done to the map between them) is one undo step: a spin
    /// box turned, a decal dragged, a key held ([`Editor::burst`]).
    Burst {
        run: u64,
        label: String,
        commands: Vec<Command>,
    },
    /// "Leaves flames behind", ticked or not ([`Editor::leave_flames`],
    /// [`Editor::clear_flames`]), and which fire ([`Editor::set_flames`]).
    Flames(Handle, bool),
    FlamesFire(Handle, String),
    /// CSG Subtract with this brush ([`Editor::subtract`]).
    Subtract(Handle),
    /// Hollow a box, or make it a room ([`Editor::hollow`],
    /// [`Editor::make_room`]).
    Hollow {
        brush: Handle,
        thickness: f64,
        room: bool,
    },
    /// Tools > Autocaulk ([`Editor::autocaulk`]).
    Autocaulk,
    /// Top-level map values changed as one undo step (the terrains'; `None`
    /// takes one away). Edits of one `run` that follow each other are one
    /// step (0: a step by itself).
    SetLevel {
        label: String,
        values: Vec<(String, Option<Value>)>,
        run: u64,
    },
    /// Ctrl+T / Ctrl+I / ...: select by the one selected brush's region.
    AreaSelect {
        op: AreaSelect,
        view: ViewKind,
        skip_locked: bool,
    },
    /// The property panel filled the shown entity's defaults.
    ShowInPanel,
    GridHalve,
    GridDouble,
    /// The console's `connect` / `disconnect`
    /// (`console_commands.cmd_connect_io` / `cmd_disconnect_io`): `object`'s
    /// I/O connections become `io` (records as saved), as one step.
    SetConnections {
        object: ObjectRef,
        label: String,
        io: Vec<Value>,
    },
    /// The console's `delete`, `delete all <type>` and `portal_delete`
    /// (`_remove_entities`): remove these objects, as one step named `label`.
    RemoveObjects {
        label: String,
        objects: Vec<ObjectRef>,
    },
    /// The console's `spawn` and `portal_create`: add these entities, in
    /// order, as one step named `label`; `select` makes them the selection.
    AddEntities {
        label: String,
        entities: Vec<NewEntity>,
        select: bool,
    },
    /// The Logic and Cutscene Wizards: these finished records (a brush's,
    /// an entity's) go at the end of the map, as one step named `label`.
    AddRecords {
        label: String,
        brushes: Vec<fio_json::Map>,
        things: Vec<fio_json::Map>,
    },
    /// The 2D views' "Swap these...": a LogicSwap with these objects as its
    /// targets, or they are added to the one among them.
    SwapThese(Vec<ObjectRef>),
    /// The 2D views' Convert To > Prop Physics / Prop: the Props among
    /// `things` made prop_physics (`physics`) or plain Props, as one step
    /// (`View2D.set_prop_physics`).
    ConvertProps {
        things: Vec<Handle>,
        physics: bool,
    },
    /// Convert To > Prop Physics on a brush, or Convert back to brush
    /// (`physics`; `None`: whichever it is not), as one step
    /// (`View2D.set_brush_physics`).
    SetBrushPhysics {
        brush: Handle,
        physics: Option<bool>,
    },
    /// A model's Collision tab (`editor/collision_edit.py`): Edit puts
    /// `thing`'s collision into the scene as clip brushes made of `pieces`
    /// (model space), or selects its pieces already there; Save writes them
    /// to the model's collision file (`rel` under `root`) and takes them
    /// out; Discard takes them out. Each one undo step.
    CollisionEdit {
        thing: Handle,
        pieces: Vec<Vec<[f64; 3]>>,
    },
    CollisionSave {
        thing: Handle,
        root: PathBuf,
        rel: String,
        model_name: String,
    },
    CollisionDiscard {
        thing: Handle,
    },
    /// The curve tools (`curves.rs`).
    Curve(crate::curves::CurveCommand),
    /// A patrol or a mover path (`paths.rs`): the stops it made.
    Path(crate::paths::PathEdit),
    /// The map's navigation as it is to be (`navigation.rs`). Edits of one
    /// `run` (0: none) are one undo step.
    Navigation {
        label: String,
        to: crate::navigation::Held,
        run: u64,
    },
    /// Save to the map's own file.
    Save,
    SaveAs(PathBuf),
}

/// An entity a command adds: `class` constructed at `pos` with `ctor`
/// handed to the constructor (Python's `Prop(pos=..., properties={...})`),
/// then each of `props` written into its properties in order (Python's
/// `thing.properties[key] = value` after it was made).
#[derive(Clone, Debug, PartialEq)]
pub struct NewEntity {
    pub class: String,
    /// As Python hands it over (`[0, 100, 0]` stays ints).
    pub pos: Value,
    pub ctor: Option<fio_json::Map>,
    pub props: fio_json::Map,
}

/// What a command did.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Nothing to report.
    Done,
    /// Whether it changed anything (nudge, release, set field ...); for a
    /// release, the step it committed.
    Changed(Option<String>),
    /// How many objects it acted on (delete, hide, copy ...).
    Count(usize),
    /// What a 3D click selected.
    Picked(Option<ObjectRef>),
    /// The objects it made (clone, paste).
    Made(Vec<ObjectRef>),
    /// The entity it placed, or why not.
    Placed(Result<Handle, String>),
    /// Undo / redo: the step's label when there was one to take.
    Stepped(Option<String>),
    /// How many objects an area selection found, or why it could not run.
    Area(Result<usize, &'static str>),
    /// The file it saved to, or why not.
    Saved(Result<PathBuf, String>),
    /// A conversion's toast (empty: nothing to convert), or why it was
    /// refused.
    Converted(Result<String, String>),
    /// A collision Edit / Save / Discard: what Python's toast says.
    Collision(crate::collision_edit::Note),
    /// What the editor's toast says (an error when `Err`).
    Toast(Result<String, String>),
}

fn err(e: EditorError) -> String {
    e.to_string()
}

impl Editor {
    /// Apply one command: the editor's only way in for an app.
    pub fn apply(&mut self, c: &Command) -> Outcome {
        self.take_refusal();
        let done = self.perform(c);
        match (self.take_refusal(), &done) {
            (Some(why), Outcome::Done | Outcome::Changed(None)) => Outcome::Toast(Err(why)),
            _ => done,
        }
    }

    fn perform(&mut self, c: &Command) -> Outcome {
        use Command as C;
        // A bend in progress has the mouse and the map until it is kept or
        // cancelled: the 2D views' presses do nothing, and any other edit
        // keeps the bend first.
        if self.bend.is_some() {
            match c {
                C::Press2d { .. } | C::Move2d { .. } | C::Release2d { .. } | C::Hover2d { .. } => {
                    return Outcome::Done
                }
                C::Curve(crate::curves::CurveCommand::Bend(_))
                | C::PruneSelection
                | C::ShowInPanel
                | C::GridHalve
                | C::GridDouble => {}
                C::Select(o) if *o == self.selection => {}
                _ => {
                    self.end_bend(true);
                }
            }
        }
        // Points held in a view are let go before anything else is done.
        if self.points.dragging()
            && !matches!(
                c,
                C::Curve(crate::curves::CurveCommand::Points(_))
                    | C::PruneSelection
                    | C::ShowInPanel
            )
        {
            self.apply(&C::Curve(crate::curves::CurveCommand::Points(
                crate::curves::PointCommand::Release,
            )));
        }
        self.settle_before(c);
        match c {
            C::Curve(c) => self.curve_command(c),
            C::Select(objs) => {
                self.set_selection(objs.iter().copied());
                Outcome::Done
            }
            C::ToggleSelected(o) => {
                self.toggle_selected(*o);
                Outcome::Done
            }
            C::PruneSelection => {
                self.prune_selection();
                self.check_bend();
                Outcome::Done
            }
            C::Press2d {
                view,
                tool,
                at,
                mods,
                zoom,
            } => {
                if let Some(o) = self.press_handles(*view, *tool, *at, *mods, *zoom) {
                    self.gesture = None;
                    return o;
                }
                if self.rotate_mode {
                    // `begin_rotate`: the free-rotate tool takes the press.
                    self.gesture = None;
                    return if self.begin_rotate(*view, *at) {
                        Outcome::Done
                    } else {
                        Outcome::Toast(Err("Rotate: select something first".into()))
                    };
                }
                self.press_2d(*view, *tool, *at, *mods, *zoom);
                Outcome::Done
            }
            C::SetRotateMode(on) => {
                self.cancel_held();
                self.cancel_rotate();
                if *on {
                    self.manip.clip = None;
                    self.leave_components();
                }
                self.rotate_mode = *on;
                Outcome::Toast(Ok(if *on {
                    "Rotate tool ON — hold and drag in a 2D view to spin (grid snap on = 15° steps, off = free; Esc exits)".into()
                } else {
                    "Rotate tool OFF".into()
                }))
            }
            C::CancelRotate => {
                self.cancel_rotate();
                Outcome::Done
            }
            C::SetComponentMode(mode) => Outcome::Toast(self.set_component_mode(*mode)),
            C::SetClipMode(on) => {
                let said = self.set_clip_mode(*on);
                if *on {
                    self.leave_components();
                }
                Outcome::Toast(Ok(said))
            }
            C::ApplyClip { split } => Outcome::Toast(self.apply_clip(*split)),
            C::ClearClip => {
                if self.manip.clip.is_some() {
                    self.manip.clip = Some(Default::default());
                }
                Outcome::Done
            }
            C::KeepClip(keep) => {
                self.keep_clip(*keep);
                Outcome::Done
            }
            C::ToggleSnap => {
                self.grid.snap = !self.grid.snap;
                self.clip_grid_changed();
                Outcome::Done
            }
            C::SnapSelection => {
                let n = self.snap_selection();
                self.clip_grid_changed();
                Outcome::Changed((n > 0).then(String::new))
            }
            C::QuarterTurn { view, back } => {
                Outcome::Changed((self.quarter_turn(*view, *back) > 0).then(String::new))
            }
            C::Lower(by) => Outcome::Changed((self.lower(by) > 0).then(String::new)),
            C::Merge => {
                Outcome::Toast(self.merge().map(|n| format!("Merged {n} brushes into one")))
            }
            C::Hover2d { view, at, zoom } => {
                self.hover_2d(*view, *at, *zoom);
                Outcome::Done
            }
            C::CancelHeld => {
                let carried = matches!(self.held(), Some(crate::handles::Held::Carry { .. }));
                self.cancel_held();
                if carried {
                    return Outcome::Toast(Ok("Clone cancelled".into()));
                }
                Outcome::Done
            }
            C::SetGizmoMode(m) => {
                self.cancel_held();
                self.manip.gizmo = *m;
                Outcome::Toast(Ok(format!("Gizmo: {}  (R to change)", m.name())))
            }
            C::Press3d { camera, at, mods } => {
                self.press_3d(camera, *at, *mods);
                Outcome::Done
            }
            C::PressCable { node, camera, at } => {
                self.press_cable_end(*node, camera, *at);
                Outcome::Done
            }
            C::PressFace {
                brush,
                face,
                camera,
                at,
                shear,
            } => {
                self.press_face(*brush, face, camera, *at, *shear);
                Outcome::Done
            }
            C::Drag3d { camera, at, ctrl } => {
                self.drag_3d(camera, *at, *ctrl);
                Outcome::Done
            }
            C::Release3d => self.finish_held(),
            C::Link { source, target } => Outcome::Toast(self.connect_entities(*source, *target)),
            C::CloneCarry { view } => Outcome::Made(self.carry_clones(*view)),
            C::LightVolumeFromBrush(h) => Outcome::Converted(self.light_volume_from_brush(*h)),
            C::ToggleGravityVolumes(b) => Outcome::Converted(self.toggle_gravity_volumes(b)),
            C::ToggleSections(b) => Outcome::Converted(self.toggle_sections(b)),
            C::SelectInside { brush, view } => Outcome::Toast(self.select_inside(*brush, *view)),
            C::PlacePortalPair { view, at } => {
                Outcome::Placed(self.place_portal_pair(*view, *at).map_err(err))
            }
            C::LightWheel { up, intensity } => match self.light_wheel(*up, *intensity) {
                Some(said) => Outcome::Toast(Ok(said)),
                None => Outcome::Done,
            },
            C::Move2d { at } => {
                if self.move_held(*at) {
                    return Outcome::Done;
                }
                if self.rotating().is_some_and(|r| r.dragging) {
                    self.update_rotate(*at);
                    return Outcome::Done;
                }
                self.move_2d(*at);
                Outcome::Done
            }
            // Copies being carried stay in hand: the click drops them.
            C::Release2d { .. }
                if matches!(self.held(), Some(crate::handles::Held::Carry { .. })) =>
            {
                Outcome::Done
            }
            C::Release2d { mods, zoom } if self.held().is_some() => self.release_held(*mods, *zoom),
            C::Release2d { .. } if self.rotating().is_some_and(|r| r.dragging) => {
                // `commit_rotate`: "Rotated 90°"; a drag back to no turn
                // leaves no step and says nothing.
                match self.commit_rotate() {
                    Some(a) if a.abs() >= 1e-6 => {
                        Outcome::Changed(Some(format!("Rotated {a:.0}°")))
                    }
                    _ => Outcome::Changed(None),
                }
            }
            C::Release2d { mods, zoom } => {
                let marquee = matches!(self.gesture, Some(crate::Gesture2D::Marquee { .. }));
                let flip = self.dragging().is_some_and(|d| !d.moved)
                    && std::mem::take(&mut self.manip.maybe_toggle);
                let changed = self.release_2d(*mods, *zoom);
                if flip && self.selection.len() >= 2 {
                    self.manip.group_rotate = !self.manip.group_rotate;
                    return Outcome::Toast(Ok(if self.manip.group_rotate {
                        "Group handles: ROTATE (drag a corner to spin)".into()
                    } else {
                        "Group handles: SCALE (drag a handle to resize)".into()
                    }));
                }
                if marquee && !self.selection.is_empty() {
                    return Outcome::Toast(Ok(format!(
                        "Selected {} object(s)",
                        self.selection.len()
                    )));
                }
                Outcome::Changed(
                    changed.then(|| self.history.undo_label().unwrap_or("").to_string()),
                )
            }
            C::Pick3d { camera, at, cycle } => {
                let o = self.under_3d(camera, *at, *cycle);
                if let Some(o) = o {
                    self.set_selection([o]);
                }
                Outcome::Picked(o)
            }
            C::Nudge { view, arrow, shift } => {
                let changed = self.nudge(*view, *arrow, *shift);
                Outcome::Changed(changed.then(String::new))
            }
            C::Delete => {
                if let Some(said) = self.delete_corners() {
                    return match said {
                        Some(s) => Outcome::Toast(Err(s)),
                        None => Outcome::Changed(Some("Delete corners".into())),
                    };
                }
                Outcome::Count(self.delete_selection())
            }
            C::Hide => Outcome::Count(self.hide_selection()),
            C::UnhideAll => Outcome::Count(self.unhide_all()),
            C::Clone { view } => Outcome::Made(self.clone_selection(*view)),
            C::Copy => Outcome::Count(self.copy_selection()),
            C::Paste => Outcome::Made(self.paste()),
            // Mid-drag, undo and redo only let go (`_undo` in main_window).
            C::Undo | C::Redo if self.cancel_held() => Outcome::Done,
            C::Undo => {
                let label = self.history.undo_label().map(str::to_string);
                Outcome::Stepped(self.undo().then(|| label.unwrap_or_default()))
            }
            C::Redo => {
                let label = self.history.redo_label().map(str::to_string);
                Outcome::Stepped(self.redo().then(|| label.unwrap_or_default()))
            }
            C::PlaceEntity { class, view, at } => {
                Outcome::Placed(self.place_entity(class, *view, *at).map_err(err))
            }
            C::PlaceReady {
                what,
                view,
                at,
                under,
            } => Outcome::Placed(self.place_ready(what, *view, *at, *under).map_err(err)),
            C::SetBrushField { brush, key, value } => Outcome::Changed(
                self.set_brush_field(*brush, key, value.clone())
                    .then(String::new),
            ),
            C::SetThingPos { thing, pos } => {
                Outcome::Changed(self.set_thing_pos(*thing, *pos).then(String::new))
            }
            C::SetBrushRecord {
                brush,
                label,
                record,
            } => Outcome::Changed(
                self.set_brush_record(*brush, label, record.clone())
                    .then(|| label.clone()),
            ),
            C::SetThingProps {
                thing,
                label,
                props,
            } => Outcome::Changed(
                self.set_thing_props(*thing, label, props.clone())
                    .then(|| label.clone()),
            ),
            C::EditConnections {
                object,
                label,
                connections,
                name_target,
            } => Outcome::Changed(
                self.edit_connections(*object, label, connections.clone(), name_target.clone())
                    .then(|| label.clone()),
            ),
            C::EditGui {
                object,
                face,
                layout,
                label,
                burst,
            } => Outcome::Changed(
                self.edit_gui(*object, face, layout, label, *burst)
                    .then(|| label.clone()),
            ),
            C::MakePrimaryStart(h) => Outcome::Changed(
                self.make_primary_start(*h)
                    .then(|| "Make Primary Start".to_string()),
            ),
            C::SetLevel { label, values, run } => Outcome::Changed(
                self.set_level_values(label, values, *run)
                    .then(|| label.clone()),
            ),
            C::Together { label, commands } => {
                self.begin(label);
                let mut changed = false;
                for c in commands {
                    changed |= matches!(self.apply(c), Outcome::Changed(Some(_)));
                }
                self.commit();
                Outcome::Changed(changed.then(|| label.clone()))
            }
            C::Burst {
                run,
                label,
                commands,
            } => {
                let changed = self.burst(*run, label, |ed| {
                    commands.iter().fold(false, |changed, c| {
                        changed | matches!(ed.apply(c), Outcome::Changed(Some(_)))
                    })
                });
                Outcome::Changed(changed.then(|| label.clone()))
            }
            C::Flames(h, true) => Outcome::Toast(self.leave_flames(*h).map_err(|e| e.to_string())),
            C::Flames(h, false) => Outcome::Changed(self.clear_flames(*h).then(String::new)),
            C::FlamesFire(h, texture) => {
                Outcome::Changed(self.set_flames(*h, texture).then(String::new))
            }
            C::Subtract(h) => Outcome::Changed(self.subtract(*h).map(|_| String::new())),
            C::Hollow {
                brush,
                thickness,
                room,
            } => Outcome::Toast(if *room {
                self.make_room(*brush, *thickness)
                    .map(|n| format!("Created room with {thickness} unit walls and {n} light(s)"))
            } else {
                self.hollow(*brush, *thickness)
                    .map(|_| format!("Hollowed with {thickness} unit walls"))
            }),
            C::Autocaulk => Outcome::Toast(Ok(self.autocaulk().text())),
            C::SetThingProperty { thing, key, value } => Outcome::Changed(
                self.set_thing_property(*thing, key, value.clone())
                    .then(String::new),
            ),
            C::AreaSelect {
                op,
                view,
                skip_locked,
            } => Outcome::Area(self.area_select(*op, *view, *skip_locked)),
            C::ShowInPanel => {
                self.show_in_panel();
                Outcome::Done
            }
            C::GridHalve => {
                self.grid.halve();
                self.grid_changed();
                self.bend_grid_changed();
                Outcome::Done
            }
            C::GridDouble => {
                self.grid.double();
                self.grid_changed();
                self.bend_grid_changed();
                Outcome::Done
            }
            C::SetConnections { object, label, io } => Outcome::Changed(
                self.set_connections(*object, label, io.clone())
                    .then(|| label.clone()),
            ),
            C::RemoveObjects { label, objects } => {
                Outcome::Count(self.remove_objects(label, objects))
            }
            C::AddRecords {
                label,
                brushes,
                things,
            } => Outcome::Made(self.add_records(label, brushes, things)),
            C::SwapThese(objects) => Outcome::Made(self.swap_these(objects).into_iter().collect()),
            C::AddEntities {
                label,
                entities,
                select,
            } => match self.add_entities(label, entities, *select) {
                Ok(made) => Outcome::Made(made),
                Err(e) => Outcome::Placed(Err(err(e))),
            },
            C::ConvertProps { things, physics } => {
                Outcome::Converted(self.convert_props(things, *physics))
            }
            C::SetBrushPhysics { brush, physics } => {
                Outcome::Converted(self.set_brush_physics(*brush, *physics))
            }
            C::CollisionEdit { thing, pieces } => {
                Outcome::Collision(self.collision_edit(*thing, pieces))
            }
            C::CollisionSave {
                thing,
                root,
                rel,
                model_name,
            } => Outcome::Collision(self.collision_save(*thing, root, rel, model_name)),
            C::CollisionDiscard { thing } => Outcome::Collision(self.collision_discard(*thing)),
            C::Path(e) => self
                .edit_path(e)
                .map_or(Outcome::Changed(None), Outcome::Made),
            C::Navigation { label, to, run } => Outcome::Changed(
                self.set_navigation(label, to.clone(), *run)
                    .then(|| label.clone()),
            ),
            // (While it is played the World holds the game, not the map.)
            C::Save | C::SaveAs(_) if self.world.mode == fio_world::Mode::Play => {
                Outcome::Saved(Err(SAVED_IN_PLAY.into()))
            }
            C::Save => Outcome::Saved(match &self.path {
                None => Err("the map has no file yet".into()),
                Some(p) => {
                    let p = p.clone();
                    self.save().map(|()| p).map_err(err)
                }
            }),
            C::SaveAs(p) => Outcome::Saved(self.save_as(p).map(|()| p.clone()).map_err(err)),
        }
    }

    /// What is in hand is let go, as its own step, before a command that is
    /// no part of the gesture changes the map.
    fn settle_before(&mut self, c: &Command) {
        use Command as C;
        let part = matches!(
            c,
            C::Press2d { .. }
                | C::Move2d { .. }
                | C::Release2d { .. }
                | C::Hover2d { .. }
                | C::CancelHeld
                | C::Undo
                | C::Redo
                | C::Press3d { .. }
                | C::PressCable { .. }
                | C::PressFace { .. }
                | C::Drag3d { .. }
                | C::Release3d
                | C::ShowInPanel
                | C::GridHalve
                | C::GridDouble
                | C::PruneSelection
                | C::SetGizmoMode(_)
                | C::SetComponentMode(_)
                | C::SetClipMode(_)
                | C::SetRotateMode(_)
                | C::CancelRotate
                | C::ClearClip
                | C::KeepClip(_)
                | C::ToggleSnap
        );
        if !part && self.held().is_some() {
            self.finish_held();
        }
    }

    /// The grid size changed: the clip preview and a rotate drag follow.
    fn grid_changed(&mut self) {
        self.clip_grid_changed();
        self.rotate_grid_changed();
    }

    /// Back to Object mode, saying nothing.
    fn leave_components(&mut self) {
        self.manip.mode = crate::ComponentMode::Object;
        self.manip.components.clear();
        self.manip.hover = None;
        self.edit_points(false);
    }

    /// Apply `commands` in order: each with what it did.
    pub fn apply_all(&mut self, commands: Vec<Command>) -> Vec<(Command, Outcome)> {
        commands
            .into_iter()
            .map(|c| {
                let o = self.apply(&c);
                (c, o)
            })
            .collect()
    }
}

// The World's owner may be another thread: the editor and its commands
// move there and back.
const _: () = {
    const fn send<T: Send>() {}
    send::<Editor>();
    send::<Command>();
    send::<Outcome>();
};

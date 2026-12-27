//! The GUI screens the 3D view draws: each GUI face of a brush and each
//! screen of a Prop's model, its picture and how it is lit by the aim.
//!
//! Python reference: `engine/gui_surface_gl.py` (`collect`,
//! `GuiSurfaceRenderer.draw`, `_draw_face`, `_draw_shared`,
//! `_layout_uniforms`, `_polygon`, `LIFT`) and `engine/play_passes.py`
//! (`GuiScreens.draw`, `GUI_DRAW_DISTANCE`).
//!
//! Data-oriented and change-driven: the screens (frames, layouts, their
//! triangles) are worked out again only for the carriers the world's
//! journals name; a picture is baked again only when its layout or the
//! values it shows changed (`GuiViews` hands out a new `Arc` then). Per
//! frame: which screens face the eye and are near enough to show their GUI,
//! and the aimed-at screen's hover and cursor. `version` moves only when
//! any of that changed, so a still view is not drawn again.
//!
//! An animated element (`animation_offset`) is a picture of its own over the
//! screen's, moved by its uniform; a split-flap board in Play is quads from
//! an atlas ([`gui_flap::board_quads`]), worked out again only while a flap
//! falls. Neither bakes anything per frame, and a screen without them has
//! one draw. (Python moves nothing on a GUI with nothing to use or bound on
//! it, a sign or a terminal's mail with its blinking cursor: here it moves.)
//!
//! What moves in Play: a brush's faces are placed where its mover has it
//! now, a model's screens where its model is drawn ([`GuiScreens::pose`]:
//! the Rotate animation's turn, a physics Prop's blended pose).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fio_json::{Map, Value};
use fio_physics::inputs::{Following, Moved};
use fio_sim::gui::{self, ElementView, FaceFrame};
use fio_sim::gui_edit;
use fio_sim::gui_models::{self, ModelScreens};
use fio_sim::gui_runtime::{GuiViews, Published};
use fio_sim::splitflap::BoardMotion;
use fio_sim::PlaySession;
use fio_world::journal::{Cursor, Drained, ALL};
use fio_world::{ObjectRef, World};

use crate::aux_lights::{self, GuiEmitter};
use crate::dice_draw::{self, Sheet, Throw};
use crate::gui_bake::{self, Baker, Picture};
use crate::gui_film::{Films, Shown as Pictures};
use crate::gui_flap;

/// `play_passes.GUI_DRAW_DISTANCE`: a screen further than this from the eye
/// shows the blank picture every such screen shares.
pub const GUI_DRAW_DISTANCE: f64 = 1024.0;
/// `GuiSurfaceRenderer.LIFT`: off its face towards the viewer, so the
/// screen wins the depth test against the face it lies on.
pub const LIFT: f64 = 0.05;
/// Bakes one sync may spend (`BAKES_PER_DRAW`, as time: Python's PIL bake
/// is a frame's worth on its own; these are quicker). At least one picture
/// is baked a sync; the nearest first.
const BAKE_BUDGET: Duration = Duration::from_millis(6);

/// `gui_models.dark_layout()` (dumped from the Python): what a model
/// screen with no GUI shows in Play, and a far screen's blank picture.
const DARK_LAYOUT: &str = r#"{"size": [564, 312], "background": "", "background_colour": [22, 26, 32], "border": [90, 160, 210], "border_width": 0, "rotation": 0, "cursor": false, "enabled": false, "params": {}, "style": "modern", "phosphor": "green", "columns": 48, "bezel": true, "bezel_colour": [40, 38, 35], "pages": [], "page": "", "elements": []}"#;

/// `gui_models._terminal_picture()` (dumped from the Python): the
/// built-in picture `screen_picture: terminal` names.
const TERMINAL_LAYOUT: &str = r#"{"size": [640, 480], "background": "", "background_colour": [22, 26, 32], "border": [90, 160, 210], "border_width": 0, "rotation": 0, "cursor": false, "enabled": true, "params": {}, "style": "terminal", "phosphor": "green", "columns": 80, "bezel": false, "bezel_colour": [40, 38, 35], "pages": [], "page": "", "elements": [{"type": "text", "name": "Title", "visible": true, "rect": [8.0, 0.0, 624.0, 20.0], "visible_if": "", "animation": "none", "anim_speed": 60.0, "page": "", "text": "HCMAIL V2.3   HALVERSON-CREE                           MESSAGE 1 OF 4", "font": "Fio UI", "size": 28, "colour": [235, 240, 245], "align": "left", "frame": false, "inverse": true, "large": false}, {"type": "text", "name": "Page", "visible": true, "rect": [16.0, 40.0, 608.0, 180.0], "visible_if": "", "animation": "none", "anim_speed": 60.0, "page": "", "text": "Date:    26 Oct 1978 0914-BST\nFrom:    ADMIN at HQ\nTo:      ALL STAFF\nSubject: WEEKLY BULLETIN\n----------------------------------------------------------------------------\nPlease note the canteen will close early on Friday.\nTimesheets are due with section heads by noon.\nThe lift in the north core is out of service.", "font": "Fio UI", "size": 28, "colour": [235, 240, 245], "align": "left", "frame": false, "inverse": false, "large": false}, {"type": "text", "name": "Commands", "visible": true, "rect": [8.0, 440.0, 624.0, 20.0], "visible_if": "", "animation": "none", "anim_speed": 60.0, "page": "", "text": " N=NEXT  P=PREV  R=REPLY  F=FORWARD  D=DELETE  Q=QUIT", "font": "Fio UI", "size": 28, "colour": [235, 240, 245], "align": "left", "frame": false, "inverse": true, "large": false}, {"type": "text", "name": "Prompt", "visible": true, "rect": [16.0, 460.0, 608.0, 20.0], "visible_if": "", "animation": "none", "anim_speed": 60.0, "page": "", "text": "MAIL> _", "font": "Fio UI", "size": 28, "colour": [235, 240, 245], "align": "left", "frame": false, "inverse": false, "large": false}]}"#;

fn parse_layout(text: &str) -> Arc<Map> {
    Arc::new(
        fio_json::parse(text)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default(),
    )
}

/// One corner of a screen's triangles: where it is and its place on the
/// picture (0..1, v down).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GuiVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    /// What its colour is multiplied by: a flap's light, a word's ink
    /// (1: as drawn).
    pub shade: [f32; 4],
}

/// `_FRAG`'s uniforms for one screen (`_draw_face`, `_layout_uniforms`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ScreenUniform {
    /// `hover`: the lit rectangle (u0, v0, u1, v1), x < 0 for none.
    pub hover: [f32; 4],
    /// `hover_cut` (corner code, size in canvas pixels), `pressed`,
    /// `brightness`.
    pub cut: [f32; 4],
    /// `cursor`: (u, v, on).
    pub cursor: [f32; 4],
    /// `canvas` (w, h), `lines` (a terminal's scanlines).
    pub canvas: [f32; 4],
    /// `term`: the phosphor and whether it is a terminal.
    pub term: [f32; 4],
    /// `glass`: (u0, v0, u1, v1).
    pub glass: [f32; 4],
    /// `quad`: where what is drawn lies on the face (u, v, w, h).
    pub quad: [f32; 4],
    /// `offset`, `alpha`: an animated element's scroll and fade; then
    /// 1: only the cursor is drawn, -1: an element over its screen.
    pub motion: [f32; 4],
}

/// Which picture a screen shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PictureKey {
    /// Its own GUI.
    Face(ObjectRef, String),
    /// The switched-off picture far screens and bare model screens share.
    Dark,
    /// `screen_picture: terminal`.
    Terminal,
    /// An animated element of a GUI, by its index.
    Element(ObjectRef, String, u32),
    /// The characters of a split-flap board: its flaps' colour and its ink.
    Flaps([u8; 3], [u8; 3]),
    /// Every die and letter of the dice ([`Sheet`]).
    Dice,
}

/// One screen to draw, or something on one: its picture, its triangles in
/// [`GuiScreens::verts`] (`flaps`: [`GuiScreens::flap_verts`]) and its
/// uniforms.
#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    pub picture: PictureKey,
    pub first: u32,
    pub count: u32,
    pub flaps: bool,
    pub uniform: ScreenUniform,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shows {
    Own,
    Terminal,
    Dark,
}

/// The values a face shows ([`fixed_views`]).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fixed {
    Own,
    None,
    Lock,
}

/// What a frame reads of a layout, read once for as long as the layout and
/// the values are the same.
struct Read {
    layout: Arc<Map>,
    views: Arc<Vec<ElementView>>,
    /// [`screen_uniform`] with nobody aiming at it.
    uniform: ScreenUniform,
    /// In Play, which image fills it (`gui::FULL_IMAGE_SERIAL`).
    showing: Option<i64>,
}

struct Face {
    carrier: ObjectRef,
    face: String,
    shows: Shows,
    /// The layout as the face was derived (its own GUI only), and the values
    /// it has whatever the GUI's are.
    layout: Option<Arc<Map>>,
    fixed: Fixed,
    frame: FaceFrame,
    /// An emissive screen's light: its strength and reach (`aux_lights`).
    light: Option<(f64, f64)>,
    /// Its triangles in `verts`: first vertex, count.
    range: (u32, u32),
    over: Over,
}

/// What is drawn over a face's own picture.
#[derive(Clone, Debug, Default)]
struct Over {
    /// Its animated elements, and their quads in `verts`.
    moving: Vec<(u32, (u32, u32))>,
    /// Its split-flap boards and its dice (in Play).
    boards: Vec<u32>,
    /// The face again, in front of those: for the cursor.
    front: (u32, u32),
}

impl Read {
    fn of(layout: &Arc<Map>, views: &Arc<Vec<ElementView>>, play: bool) -> Read {
        let filled = play && gui::full_image(layout).is_some();
        Read {
            layout: layout.clone(),
            views: views.clone(),
            uniform: screen_uniform(layout, views, None),
            showing: filled
                .then(|| layout.get(gui::FULL_IMAGE_SERIAL)?.as_i64())
                .flatten(),
        }
    }
}

impl Over {
    fn of(layout: Option<&Arc<Map>>, play: bool) -> Over {
        let Some(layout) = layout.filter(|l| l.get("enabled").is_none_or(Value::truthy)) else {
            return Over::default();
        };
        let board = |(i, e): (usize, &Value)| {
            let e = e.as_object()?;
            (gui::kind_of(e) == "flapboard" || gui::is_dice(e)).then_some(i as u32)
        };
        let elements = gui::elements(layout).iter().enumerate();
        Over {
            moving: gui_bake::moving_elements(layout)
                .into_iter()
                .map(|i| (i, (0, 0)))
                .collect(),
            boards: elements.filter(|_| play).filter_map(board).collect(),
            front: (0, 0),
        }
    }

    fn is_empty(&self) -> bool {
        self.moving.is_empty() && self.boards.is_empty()
    }
}

/// What a board's quads were worked out from.
#[derive(Clone, Debug, PartialEq)]
struct BoardState {
    carrier: ObjectRef,
    face: String,
    index: u32,
    place: [[f64; 3]; 3],
    since: f64,
    /// The clock and the eye, while a flap falls.
    turning: Option<(f64, [f64; 3])>,
}

/// A carrier's key in the journals: store and slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Slot {
    Brush(u32),
    Thing(u32),
}

/// The 3D view's GUI screens (see the module doc).
pub struct GuiScreens {
    /// Split screen: where Player 2 looks from.
    pub eye2: Option<[f64; 3]>,
    /// The time a sync has for its pictures ([`BAKE_BUDGET`]; a test that
    /// counts gives it no end, so that nothing hangs on the clock).
    pub bake_budget: Duration,
    brush_cursor: Option<Cursor>,
    thing_cursor: Option<Cursor>,
    /// Whether the faces were derived for Play (bare model screens dark).
    play: bool,
    /// How far the brush faces have followed Play's movers.
    moved: Following,
    solver: fio_geometry::brush::GeoCache,
    assets: fio_sim::assets::Assets,
    models: ModelScreens,
    carriers: HashMap<Slot, Vec<Face>>,
    /// Where the models that carry screens are drawn, by thing slot; those
    /// that moved since the last [`sync`](Self::sync); the table's version.
    poses: HashMap<u32, ([[f64; 3]; 3], [f64; 3])>,
    posed: Vec<Slot>,
    poses_seen: Option<u64>,
    /// Draw order of the carriers (stable between rebuilds).
    order: Vec<Slot>,
    /// Where each one's triangles are in `verts`.
    laid: HashMap<Slot, std::ops::Range<usize>>,
    /// Every screen's triangles; `verts_version` moves when they change.
    pub verts: Vec<GuiVertex>,
    pub verts_version: u64,
    /// The boards' flaps in view, and what they were worked out from.
    pub flap_verts: Vec<GuiVertex>,
    pub flaps_version: u64,
    boards: Vec<(BoardState, (u32, u32))>,
    /// The boards' characters: whether each colour's atlas is made yet.
    atlases: HashMap<PictureKey, bool>,
    /// The dice on the screens, by screen and element; what they are made of.
    throws: HashMap<(PictureKey, u32), Throw>,
    dice: Option<Sheet>,
    /// What was read of each picture's layout.
    reads: HashMap<PictureKey, Read>,
    /// The elements with a picture of their own, by their screen's picture.
    elements: HashMap<PictureKey, Vec<u32>>,
    /// The editor's values (authored stores); Play's come from the session.
    editor_views: GuiViews,
    baker: Baker,
    dark: Arc<Map>,
    terminal: Arc<Map>,
    terminal_views: Arc<Vec<ElementView>>,
    empty: Arc<Vec<ElementView>>,
    /// The views of every lock screen ([`gui::lock_screen`]).
    lock_views: Arc<Vec<ElementView>>,
    /// What each held picture was baked from.
    baked: HashMap<PictureKey, (Arc<Map>, Arc<Vec<ElementView>>)>,
    /// Pictures baked since the renderer last took them.
    pub uploads: Vec<(PictureKey, Arc<Picture>)>,
    /// The screens with GIFs on them, and whether one in view plays.
    films: Films,
    pub animating: bool,
    /// Where the editor last looked from, once nothing was left to do there:
    /// until something changes there is nothing to look at.
    settled: Option<([f64; 3], Option<[f64; 3]>, f64)>,
    /// Which showing of a full image each screen is at, and when it began.
    began: HashMap<PictureKey, (i64, f64)>,
    /// Pictures no screen shows any more, for the renderer to free.
    pub forget: Vec<PictureKey>,
    /// The emissive screens with a GUI on, however far; `emitters_version`
    /// moves when one changed.
    pub emitters: Vec<GuiEmitter>,
    pub emitters_version: u64,
    /// This frame's screens.
    pub draws: Vec<Draw>,
    /// Moves when anything drawn changed.
    pub version: u64,
}

impl GuiScreens {
    pub fn new(root: &std::path::Path) -> GuiScreens {
        let baker = Baker::new(root);
        GuiScreens {
            films: Films::new(baker.sharing()),
            animating: false,
            settled: None,
            began: HashMap::new(),
            eye2: None,
            bake_budget: BAKE_BUDGET,
            brush_cursor: None,
            thing_cursor: None,
            play: false,
            moved: Following::default(),
            solver: Default::default(),
            assets: fio_sim::assets::Assets::new(root),
            models: ModelScreens::default(),
            carriers: HashMap::new(),
            poses: HashMap::new(),
            posed: Vec::new(),
            poses_seen: None,
            order: Vec::new(),
            laid: HashMap::new(),
            verts: Vec::new(),
            verts_version: 0,
            flap_verts: Vec::new(),
            flaps_version: 0,
            boards: Vec::new(),
            atlases: HashMap::new(),
            throws: HashMap::new(),
            dice: None,
            reads: HashMap::new(),
            elements: HashMap::new(),
            editor_views: GuiViews::default(),
            baker,
            dark: parse_layout(DARK_LAYOUT),
            terminal: parse_layout(TERMINAL_LAYOUT),
            terminal_views: Arc::new(gui::resolve(&parse_layout(TERMINAL_LAYOUT), &gui::NoLookup)),
            empty: Arc::new(Vec::new()),
            lock_views: Arc::new(gui::resolve(
                &gui::lock_screen(&Map::new(), ""),
                &gui::NoLookup,
            )),
            baked: HashMap::new(),
            uploads: Vec::new(),
            forget: Vec::new(),
            emitters: Vec::new(),
            emitters_version: 0,
            draws: Vec::new(),
            version: 0,
        }
    }

    /// `gui_models.screen_names(thing)`: the GUI materials of the model a
    /// Prop shows, in file order (its OBJ read once, then cached).
    pub fn model_screen_names(&mut self, props: &Map) -> Vec<String> {
        let path = gui_models::model_path_of(props);
        if path.is_empty() {
            return Vec::new();
        }
        self.models
            .get(&mut self.assets, &path)
            .iter()
            .map(|s| s.material.clone())
            .collect()
    }

    /// The size of the Prop's screen `face` (`face_frame`'s width and
    /// height, turned by `layout`'s rotation); `None` when its model has no
    /// such screen.
    pub fn model_screen_size(
        &mut self,
        props: &Map,
        face: &str,
        layout: Option<&Map>,
    ) -> Option<(f64, f64)> {
        let path = gui_models::model_path_of(props);
        let screens = self.models.get(&mut self.assets, &path);
        let screen = screens.iter().find(|s| s.material == face)?;
        let (basis, pos) = gui_models::placement_of(props, [0.0; 3], Default::default());
        gui_models::screen_frame(screen, basis, pos, layout).map(|f| (f.width, f.height))
    }

    /// `collect` for one carrier: its screens and where they are.
    /// A brush's faces are placed where Play's `runtime` has it now (a
    /// mover, a door, a follower riding one), as `face_frame` does.
    fn derive(
        &mut self,
        world: &World,
        carrier: ObjectRef,
        runtime: Option<&dyn fio_physics::MoverRuntime>,
    ) -> Vec<Face> {
        let mut out = Vec::new();
        match carrier {
            ObjectRef::Brush(h) => {
                let Some(r) = world.brushes.row(h).filter(|&r| !world.brushes.hidden(r)) else {
                    return out;
                };
                let rec = &world.brushes.records[r];
                let now = runtime.and_then(|r| r.runtime(h));
                if self.play {
                    // A GUI face with no GUI made for it: a dark screen.
                    for face in ["north", "south", "east", "west", "top", "down"] {
                        if gui::layout_for(rec, face).is_some_and(|l| !on_screen(l))
                            || !gui::is_gui_texture(&gui::brush_face_texture(rec, face))
                        {
                            continue;
                        }
                        let frame =
                            gui::brush_face_frame(rec, face, None, &self.solver, now.as_ref());
                        if let Some(frame) = frame {
                            out.push(Face {
                                carrier,
                                face: face.into(),
                                shows: Shows::Dark,
                                layout: None,
                                fixed: Fixed::Own,
                                frame,
                                light: None,
                                range: (0, 0),
                                over: Over::default(),
                            });
                        }
                    }
                }
                if !gui::carries_layouts(rec) {
                    return out;
                }
                let light =
                    aux_lights::brush_screens_emit(rec).then(|| aux_lights::screen_settings(rec));
                for face in gui::brush_gui_faces(rec) {
                    let layout = gui::layout_for(rec, &face);
                    if self.play && layout.is_some_and(on_screen) {
                        continue;
                    }
                    let Some(frame) =
                        gui::brush_face_frame(rec, &face, layout, &self.solver, now.as_ref())
                    else {
                        continue;
                    };
                    let layout = layout.map(|l| shown_layout(l, self.play));
                    out.push(Face {
                        carrier,
                        face,
                        shows: Shows::Own,
                        over: Over::of(layout.as_ref(), self.play),
                        fixed: fixed_views(layout.as_deref(), self.play),
                        light: light.filter(|_| layout.as_deref().is_none_or(enabled)),
                        layout,
                        frame,
                        range: (0, 0),
                    });
                }
            }
            ObjectRef::Thing(h) => {
                let Some(r) = world.things.row(h).filter(|&r| !world.things.hidden(r)) else {
                    return out;
                };
                let props = &world.things.props[r];
                let path = gui_models::model_path_of(props);
                if path.is_empty() {
                    return out;
                }
                let screens = self.models.get(&mut self.assets, &path);
                if screens.is_empty() {
                    return out;
                }
                let held = gui::layouts(props);
                // `shared_screen(thing)`: only `terminal` is built in.
                let terminal = props
                    .get(gui_models_shared_key())
                    .filter(|v| v.truthy())
                    .is_some_and(|v| {
                        fio_geometry::py::py_str(v).trim().to_lowercase() == "terminal"
                    });
                let (basis, pos) = self.poses.get(&h.slot).copied().unwrap_or_else(|| {
                    gui_models::placement_of(
                        props,
                        world.things.pos[r].to_array(),
                        Default::default(),
                    )
                });
                for s in screens.iter() {
                    let layout = held
                        .and_then(|m| m.get(&s.material))
                        .and_then(Value::as_object)
                        .filter(|l| !(self.play && on_screen(l)));
                    let shows = match (layout, terminal, self.play) {
                        (Some(_), _, _) => Shows::Own,
                        (None, true, _) => Shows::Terminal,
                        (None, false, true) => Shows::Dark,
                        (None, false, false) => continue,
                    };
                    let Some(frame) = gui_models::screen_frame(s, basis, pos, layout) else {
                        continue;
                    };
                    let layout = layout.map(|l| shown_layout(l, self.play));
                    let light = aux_lights::prop_emits(props, s.emissive)
                        .then(|| aux_lights::screen_settings(props));
                    out.push(Face {
                        carrier,
                        face: s.material.clone(),
                        shows,
                        over: Over::of(layout.as_ref(), self.play),
                        fixed: fixed_views(layout.as_deref(), self.play),
                        light: light.filter(|_| layout.as_deref().is_none_or(enabled)),
                        layout,
                        frame,
                        range: (0, 0),
                    });
                }
            }
        }
        out
    }

    /// Take where the models that carry screens are drawn from the entity
    /// table, brought up to date for this frame (before [`sync`](Self::sync)).
    pub fn pose(&mut self, world: &World, table: &fio_sim::entity_table::EntityTable) {
        let things = &world.things;
        if table.len() != things.len() {
            self.poses.clear();
            self.poses_seen = None;
            return;
        }
        let version = table.version();
        if self.poses_seen == Some(version) {
            return;
        }
        let mut look = |row: usize| {
            let Some(slot) = table.handle(row).map(|h| h.slot) else {
                return;
            };
            if !self.carriers.contains_key(&Slot::Thing(slot)) {
                return;
            }
            let m = table.model_base_matrix(row);
            let column = |c: usize| [m[c * 4] as f64, m[c * 4 + 1] as f64, m[c * 4 + 2] as f64];
            let pose = ([column(0), column(1), column(2)], table.pos(row));
            if self.poses.insert(slot, pose) != Some(pose) {
                self.posed.push(Slot::Thing(slot));
            }
        };
        match self.poses_seen.and_then(|seen| table.changes_since(seen)) {
            Some(rows) => {
                fio_prof::tally::rows(rows.len());
                rows.iter().for_each(|&r| look(r as usize));
            }
            None => (0..table.count()).for_each(look),
        }
        self.poses_seen = Some(version);
    }

    /// Follow the world's journals: re-derive the carriers that changed.
    /// Returns whether any screen changed.
    fn follow(
        &mut self,
        world: &mut World,
        play: bool,
        runtime: Option<&dyn fio_physics::MoverRuntime>,
    ) -> bool {
        let _stage = fio_prof::tally::within("gui screens: follow");
        let mut full = play != self.play;
        self.play = play;
        let mut touched: Vec<Slot> = std::mem::take(&mut self.posed);
        // Play moved a brush: a carrier that is drawn elsewhere now is placed
        // again (a lift's panel is drawn on its face where the lift is).
        let brushes = |s: &Slot| matches!(s, Slot::Brush(_));
        match self.moved.look(runtime) {
            Moved::These(moved) => {
                let slots = moved.iter().map(|h| Slot::Brush(h.slot));
                touched.extend(slots.filter(|s| self.carriers.contains_key(s)));
            }
            Moved::Any => touched.extend(self.carriers.keys().filter(|s| brushes(s))),
        }
        // (These screens outlive a map: the cursor of the last one's World
        // is none on this one, which would answer "everything" for ever.)
        match self.brush_cursor.filter(|&c| world.owns_brush_cursor(c)) {
            None => {
                self.brush_cursor = Some(world.subscribe_brushes(ALL));
                full = true;
            }
            Some(c) => match world.drain_brushes(c) {
                Drained::Overflow => full = true,
                Drained::Rows(rows) => {
                    touched.extend(rows.into_iter().map(|(s, _)| Slot::Brush(s)))
                }
            },
        }
        match self.thing_cursor.filter(|&c| world.owns_thing_cursor(c)) {
            None => {
                self.thing_cursor = Some(world.subscribe_things(ALL));
                full = true;
            }
            Some(c) => match world.drain_things(c) {
                Drained::Overflow => full = true,
                Drained::Rows(rows) => {
                    touched.extend(rows.into_iter().map(|(s, _)| Slot::Thing(s)))
                }
            },
        }
        let refs = |world: &World, slot: Slot| match slot {
            Slot::Brush(s) => world
                .brushes
                .slot_row(s)
                .map(|r| ObjectRef::Brush(world.brushes.handle(r))),
            Slot::Thing(s) => world
                .things
                .slot_row(s)
                .map(|r| ObjectRef::Thing(world.things.handle(r))),
        };
        if full {
            self.poses_seen = None;
            self.carriers.clear();
            let slots: Vec<Slot> = (0..world.brushes.len())
                .map(|r| Slot::Brush(world.brushes.handle(r).slot))
                .chain((0..world.things.len()).map(|r| Slot::Thing(world.things.handle(r).slot)))
                .collect();
            for slot in slots {
                let Some(carrier) = refs(world, slot) else {
                    continue;
                };
                let faces = self.derive(world, carrier, runtime);
                if !faces.is_empty() {
                    self.carriers.insert(slot, faces);
                }
            }
            let carriers = &self.carriers;
            let shows = |s: u32| carriers.contains_key(&Slot::Thing(s));
            self.poses.retain(|&s, _| shows(s));
        } else if touched.is_empty() {
            return false;
        } else {
            let (mut changed, mut again) = (false, false);
            touched.sort_unstable_by_key(|s| match *s {
                Slot::Brush(i) => (0, i),
                Slot::Thing(i) => (1, i),
            });
            touched.dedup();
            fio_prof::tally::rows(touched.len());
            for slot in touched {
                let before = self.carriers.remove(&slot);
                let mut faces = match refs(world, slot) {
                    Some(carrier) => self.derive(world, carrier, runtime),
                    None => Vec::new(),
                };
                changed |= before.is_some() || !faces.is_empty();
                // (One that moved has as many triangles as it had: in their
                // place. Else all are laid out again.)
                if let Some(at) = self.laid.get(&slot).filter(|_| !again) {
                    let mut verts = Vec::with_capacity(at.len());
                    lay(&mut verts, at.start, &mut faces);
                    again = verts.len() != at.len();
                    if !again {
                        self.verts[at.clone()].copy_from_slice(&verts);
                    }
                } else {
                    again |= !faces.is_empty();
                }
                if !faces.is_empty() {
                    self.carriers.insert(slot, faces);
                } else if let Slot::Thing(s) = slot {
                    // (What takes its slot later is not where it was.)
                    self.poses.remove(&s);
                }
            }
            if !changed {
                return false;
            }
            if !again {
                self.verts_version += 1;
                return true;
            }
        }
        // The triangles, carriers in a stable order.
        fio_prof::tally::rows(3 * self.carriers.len());
        self.order.retain(|s| self.carriers.contains_key(s));
        for s in self.carriers.keys() {
            if !self.order.contains(s) {
                self.order.push(*s);
            }
        }
        self.verts.clear();
        self.laid.clear();
        for slot in &self.order {
            let first = self.verts.len();
            if let Some(faces) = self.carriers.get_mut(slot) {
                lay(&mut self.verts, 0, faces);
            }
            self.laid.insert(*slot, first..self.verts.len());
        }
        self.verts_version += 1;
        true
    }

    /// How many screens there are (drawn or not).
    pub fn len(&self) -> usize {
        self.faces().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every screen's picture key and the centre and normal of its face.
    pub fn screens(&self) -> Vec<(PictureKey, [f64; 3], [f64; 3])> {
        self.faces()
            .map(|f| {
                let key = match f.shows {
                    Shows::Own => PictureKey::Face(f.carrier, f.face.clone()),
                    Shows::Terminal => PictureKey::Terminal,
                    Shows::Dark => PictureKey::Dark,
                };
                (key, f.frame.centre(), f.frame.normal)
            })
            .collect()
    }

    fn faces(&self) -> impl Iterator<Item = &Face> {
        fio_prof::tally::rows(self.order.len());
        self.order
            .iter()
            .filter_map(|s| self.carriers.get(s))
            .flatten()
    }

    /// Bring the screens up to date for a frame seen from `eye`: in Play
    /// with `session` (its values and its aim), else as the editor shows
    /// them. `near`: [`GUI_DRAW_DISTANCE`] (0 or less: every screen shows
    /// its GUI). `now`: the clock GIFs and animations play by.
    pub fn sync(
        &mut self,
        world: &mut World,
        session: Option<&mut PlaySession>,
        eye: [f64; 3],
        near: f64,
        now: f64,
    ) {
        self.sync_with(world, session, None, eye, near, now);
    }

    /// The same; `preview`: the brushes the editor draws elsewhere.
    pub fn sync_with(
        &mut self,
        world: &mut World,
        session: Option<&mut PlaySession>,
        preview: Option<&dyn fio_physics::MoverRuntime>,
        eye: [f64; 3],
        near: f64,
        now: f64,
    ) {
        let _stage = fio_prof::tally::within("gui screens");
        let play = session.is_some();
        let changed = {
            let runtime = session.as_deref().map(|s| s.drawn_runtime());
            self.follow(
                world,
                play,
                runtime
                    .as_ref()
                    .map(|r| r as &dyn fio_physics::MoverRuntime)
                    .or(preview),
            )
        };
        let place = (eye, self.eye2, near);
        if !play && !changed && self.settled == Some(place) {
            return;
        }
        let world: &World = world;
        let clock = now;
        let board_eye = eye;
        // How far off a face is, squared (split screen: from whichever player
        // is nearer), and whether that is near enough for its GUI.
        let eyes = [Some(eye), self.eye2];
        let far2 = |f: &Face| {
            let to = |eye: [f64; 3]| {
                let d = sub(f.frame.centre(), eye);
                dot(d, d)
            };
            let all = eyes.into_iter().flatten().map(to);
            all.fold(f64::INFINITY, f64::min)
        };
        let within = |f: &Face| {
            let reach = near + 0.5 * (f.frame.width + f.frame.height);
            near <= 0.0 || far2(f) <= reach * reach
        };
        // The split-flap boards' motions (`draw_boards` wants them while the
        // session's values are borrowed).
        let mut motions: HashMap<(ObjectRef, String, u32), BoardMotion> = HashMap::new();
        if let Some(s) = session.as_deref() {
            for f in self.faces().filter(|f| within(f)) {
                for &i in &f.over.boards {
                    if let Some(b) = s.gui_board(f.carrier, &f.face, i as usize) {
                        motions.insert((f.carrier, f.face.clone(), i), b.clone());
                    }
                }
            }
        }
        let (views, focus): (&GuiViews, Option<Published>) = match session {
            Some(s) => {
                let focus = s.gui_focus();
                // The values of those near enough to be read, and of those
                // that give light by what they show.
                let own: Vec<(ObjectRef, String)> = self
                    .faces()
                    .filter(|f| f.shows == Shows::Own && f.fixed == Fixed::Own)
                    .filter(|f| f.light.is_some() || within(f))
                    .map(|f| (f.carrier, f.face.clone()))
                    .collect();
                (s.refresh_gui_views_of(world, &own), focus)
            }
            None => {
                if changed {
                    let own: Vec<(ObjectRef, String)> = self
                        .faces()
                        .filter(|f| f.shows == Shows::Own)
                        .map(|f| (f.carrier, f.face.clone()))
                        .collect();
                    let lookup = gui::WorldLookup {
                        world,
                        stores: None,
                        names: None,
                        live: &gui::Authored,
                        solver: &self.solver,
                    };
                    self.editor_views.refresh(world, &own, &lookup);
                }
                (&self.editor_views, None)
            }
        };
        let shown = |f: &Face| match f.fixed {
            Fixed::None => self.empty.clone(),
            Fixed::Lock => self.lock_views.clone(),
            Fixed::Own => {
                let held = views.faces.get(&(f.carrier, f.face.clone()));
                held.map_or_else(|| self.empty.clone(), |v| v.views.clone())
            }
        };
        // The emissive ones, for the light they give.
        fio_prof::tally::rows(self.order.len());
        let mut seen = 0;
        let mut fresh = changed;
        for f in self
            .order
            .iter()
            .filter_map(|s| self.carriers.get(s))
            .flatten()
        {
            let Some(settings) = f.light else { continue };
            let (layout, views) = match f.shows {
                Shows::Dark => continue,
                Shows::Terminal => (self.terminal.clone(), self.terminal_views.clone()),
                Shows::Own => {
                    let Some(layout) = f.layout.clone() else {
                        continue;
                    };
                    let views = shown(f);
                    (layout, views)
                }
            };
            let kept = self.emitters.get_mut(seen).filter(|_| !changed);
            match kept {
                Some(e) if Arc::ptr_eq(&e.layout, &layout) => {
                    if !Arc::ptr_eq(&e.views, &views) {
                        e.views = views;
                        fresh = true;
                    }
                }
                _ => {
                    fresh = true;
                    self.emitters.truncate(seen);
                    self.emitters.push(GuiEmitter {
                        frame: f.frame.clone(),
                        settings,
                        layout,
                        views,
                    });
                }
            }
            seen += 1;
        }
        if self.emitters.len() > seen {
            self.emitters.truncate(seen);
            fresh = true;
        }
        self.emitters_version += fresh as u64;
        // Which screens show, and what.
        struct Shown {
            key: PictureKey,
            layout: Arc<Map>,
            views: Arc<Vec<ElementView>>,
            range: (u32, u32),
            facing: bool,
            focused: bool,
            distance2: f64,
            /// Its frame and what is drawn over it.
            over: Option<(FaceFrame, Over)>,
        }
        let mut list: Vec<Shown> = Vec::new();
        for f in self.faces() {
            let fr = &f.frame;
            // (Split screen: whichever player is before it, or nearer.)
            let mut facing = false;
            for eye in eyes.into_iter().flatten() {
                facing |= dot(sub(eye, fr.origin), fr.normal) > 0.0;
            }
            let distance2 = far2(f);
            let (key, layout, views) = match f.shows {
                Shows::Dark => (PictureKey::Dark, self.dark.clone(), self.empty.clone()),
                Shows::Terminal => (
                    PictureKey::Terminal,
                    self.terminal.clone(),
                    self.terminal_views.clone(),
                ),
                Shows::Own => {
                    if !within(f) {
                        (PictureKey::Dark, self.dark.clone(), self.empty.clone())
                    } else {
                        let Some(layout) = f.layout.clone() else {
                            continue;
                        };
                        let v = shown(f);
                        (PictureKey::Face(f.carrier, f.face.clone()), layout, v)
                    }
                }
            };
            let focused = matches!(key, PictureKey::Face(..))
                && focus
                    .as_ref()
                    .is_some_and(|p| p.carrier == f.carrier && p.face == f.face);
            let over = (matches!(key, PictureKey::Face(..)) && !f.over.is_empty())
                .then(|| (f.frame.clone(), f.over.clone()));
            list.push(Shown {
                over,
                key,
                layout,
                views,
                range: f.range,
                facing,
                focused,
                distance2,
            });
        }
        // Bake what is drawn and changed (`collect` leaves out the faces
        // turned away; their pictures are kept), the nearest first, within
        // the budget. A stale picture is drawn until its new one is baked.
        let mut order: Vec<usize> = (0..list.len()).filter(|&i| list[i].facing).collect();
        order.sort_by(|&a, &b| list[a].distance2.total_cmp(&list[b].distance2));
        let started = Instant::now();
        let mut baked_any = false;
        for (key, atlas) in self.films.collect() {
            self.atlases.insert(key.clone(), true);
            self.uploads.push((key, atlas));
            baked_any = true;
        }
        self.animating = false;
        let mut all_baked = true;
        // What is read of the layouts, read again for those that are new.
        let mut reads = std::mem::take(&mut self.reads);
        for w in &list {
            let same =
                |r: &Read| Arc::ptr_eq(&r.layout, &w.layout) && Arc::ptr_eq(&r.views, &w.views);
            if !reads.get(&w.key).is_some_and(same) {
                reads.insert(w.key.clone(), Read::of(&w.layout, &w.views, play));
            }
        }
        for i in order {
            let w = &list[i];
            // A full image's GIF plays from when it was shown (or from when
            // it is decoded: it is the first frame until then).
            let now = match reads[&w.key].showing {
                Some(n) => {
                    let at = self.began.entry(w.key.clone()).or_insert((n, now));
                    if at.0 != n || self.films.decoding(&w.key) {
                        *at = (n, now);
                    }
                    now - at.1
                }
                None => {
                    self.began.remove(&w.key);
                    now
                }
            };
            self.baker.now = now;
            let same = |(l, v): &(Arc<Map>, Arc<Vec<ElementView>>)| {
                Arc::ptr_eq(l, &w.layout) && Arc::ptr_eq(v, &w.views)
            };
            let mut fresh = self.baked.get(&w.key).is_some_and(same);
            if !fresh && !self.films.plays(&w.key) {
                // Only a board's text changed: its flaps are drawn over it.
                let boards = w.over.as_ref().is_some_and(|(_, o)| !o.boards.is_empty());
                let held = self.baked.get_mut(&w.key).filter(|_| boards);
                if let Some(held) = held.filter(|(l, v)| but_for_boards(l, v, &w.layout, &w.views))
                {
                    *held = (w.layout.clone(), w.views.clone());
                    fresh = true;
                }
            }
            if fresh {
                self.animating |= self.films.plays(&w.key);
                if let Some(p) = self.films.turn(&w.key, now) {
                    put(&mut self.uploads, &w.key, p);
                    baked_any = true;
                }
                continue;
            }
            if baked_any && started.elapsed() >= self.bake_budget {
                all_baked = false;
                break;
            }
            let pictures = Arc::new(self.baker.pictures(&w.layout, &w.views, false));
            let made: Vec<u32> = pictures.elements.iter().map(|(i, _)| *i).collect();
            let before = if made.is_empty() {
                self.elements.remove(&w.key)
            } else {
                self.elements.insert(w.key.clone(), made.clone())
            };
            let gone = before.into_iter().flatten().filter(|i| !made.contains(i));
            for k in gone.filter_map(|i| element_key(&w.key, i)) {
                self.uploads.retain(|(u, _)| *u != k);
                self.forget.push(k);
            }
            put(&mut self.uploads, &w.key, pictures);
            let films = self.baker.films(&w.layout, &w.views);
            self.films
                .baked(&w.key, (w.layout.clone(), w.views.clone()), films, now);
            self.animating |= self.films.plays(&w.key);
            self.baked
                .insert(w.key.clone(), (w.layout.clone(), w.views.clone()));
            baked_any = true;
        }
        let mut draws: Vec<Draw> = Vec::new();
        let mut boards: Vec<BoardState> = Vec::new();
        let mut shown: std::collections::HashSet<PictureKey> = std::collections::HashSet::new();
        for w in &list {
            // Kept while in range, facing or not (`collect`'s `culled`).
            shown.insert(w.key.clone());
            if !w.facing || !self.baked.contains_key(&w.key) {
                continue;
            }
            let mut uniform = match &focus {
                Some(p) if w.focused => screen_uniform(&w.layout, &w.views, Some(p)),
                _ => reads[&w.key].uniform,
            };
            let draw = |picture, (first, count), flaps, uniform| Draw {
                picture,
                first,
                count,
                flaps,
                uniform,
            };
            let Some((frame, over)) = &w.over else {
                draws.push(draw(w.key.clone(), w.range, false, uniform));
                continue;
            };
            // The cursor over everything, what moves included.
            let cursor = std::mem::replace(&mut uniform.cursor, [0.0; 4]);
            draws.push(draw(w.key.clone(), w.range, false, uniform));
            uniform.hover = [-1.0; 4];
            let own = self.elements.get(&w.key);
            for &(i, range) in &over.moving {
                let e = gui::elements(&w.layout)
                    .get(i as usize)
                    .and_then(Value::as_object);
                let (Some(e), true) = (e, own.is_some_and(|o| o.contains(&i))) else {
                    continue;
                };
                self.animating |= moves(e);
                let (du, dv, alpha) = gui_edit::animation_offset(e, clock);
                if let (Some(k), true) = (element_key(&w.key, i), alpha > 0.0) {
                    let [u0, v0, u1, v1] = element_uv(&w.layout, e).map(|v| v as f32);
                    let mut u = uniform;
                    u.quad = [u0, v0, u1 - u0, v1 - v0];
                    u.motion = [du as f32, dv as f32, alpha as f32, -1.0];
                    draws.push(draw(k, range, false, u));
                }
            }
            for &i in &over.boards {
                let PictureKey::Face(carrier, face) = &w.key else {
                    continue;
                };
                let e = gui::elements(&w.layout)
                    .get(i as usize)
                    .and_then(Value::as_object);
                let shown = w.views.get(i as usize).is_some_and(|v| v.shown);
                // Dice, as they are now: again only while they fall.
                if let Some(e) = e.filter(|e| gui::is_dice(e)) {
                    let roll = w.views.get(i as usize).and_then(|v| v.dice.as_ref());
                    let (Some(gui::Shown::Roll(roll)), true) = (roll, shown) else {
                        continue;
                    };
                    let thrown = (w.key.clone(), i);
                    if !self
                        .throws
                        .get(&thrown)
                        .is_some_and(|t| Arc::ptr_eq(&t.rolled, roll))
                    {
                        self.throws
                            .insert(thrown.clone(), Throw::new(roll.clone(), clock));
                    }
                    let t = &self.throws[&thrown];
                    let sheet = self.dice.get_or_insert_with(|| {
                        let sheet = Sheet::new(self.assets.root());
                        self.uploads.push((PictureKey::Dice, sheet.picture.clone()));
                        sheet
                    });
                    let turning = (!t.rests(clock)).then_some((clock, [0.0; 3]));
                    self.animating |= turning.is_some();
                    let state = BoardState {
                        carrier: *carrier,
                        face: face.clone(),
                        index: i,
                        place: [frame.origin, frame.right, frame.down],
                        since: t.began(),
                        turning,
                    };
                    let n = boards.len();
                    if self.boards.get(n).is_none_or(|(b, _)| *b != state) {
                        let first = self.boards[..n].last().map_or(0, |(_, (f, c))| f + c);
                        self.boards.truncate(n);
                        self.flap_verts.truncate(first as usize);
                        dice_draw::on_face(
                            &mut self.flap_verts,
                            frame,
                            &w.layout,
                            e,
                            t,
                            sheet,
                            clock,
                        );
                        let count = self.flap_verts.len() as u32 - first;
                        self.boards.push((state.clone(), (first, count)));
                        self.flaps_version += 1;
                        baked_any = true;
                    }
                    let mut u = still_uniform(uniform);
                    u.motion[3] = -1.0;
                    draws.push(draw(PictureKey::Dice, self.boards[n].1, true, u));
                    boards.push(state);
                    continue;
                }
                let motion = motions.get(&(*carrier, face.clone(), i));
                let (Some(e), Some(motion), true) = (e, motion, shown) else {
                    continue;
                };
                let (flap, ink) = gui_bake::flap_colours(e);
                let atlas = PictureKey::Flaps(flap, ink);
                match self.atlases.get(&atlas) {
                    Some(true) => {}
                    // On its way: the text at rest shows until then.
                    Some(false) => {
                        self.animating = true;
                        continue;
                    }
                    None => {
                        self.films.ask_atlas(flap, ink);
                        self.atlases.insert(atlas, false);
                        self.animating = true;
                        continue;
                    }
                }
                let turning = motion.turning(clock).then_some((clock, board_eye));
                self.animating |= turning.is_some();
                let state = BoardState {
                    carrier: *carrier,
                    face: face.clone(),
                    index: i,
                    place: [frame.origin, frame.right, frame.down],
                    since: motion.since(),
                    turning,
                };
                let n = boards.len();
                if self.boards.get(n).is_none_or(|(b, _)| *b != state) {
                    // (Those after it are worked out again too.)
                    let first = self.boards[..n].last().map_or(0, |(_, (f, c))| f + c);
                    self.boards.truncate(n);
                    self.flap_verts.truncate(first as usize);
                    gui_flap::board_quads(
                        &mut self.flap_verts,
                        frame,
                        &w.layout,
                        e,
                        motion,
                        clock,
                        board_eye,
                    );
                    let count = self.flap_verts.len() as u32 - first;
                    self.boards.push((state.clone(), (first, count)));
                    self.flaps_version += 1;
                    baked_any = true;
                }
                draws.push(draw(atlas, self.boards[n].1, true, still_uniform(uniform)));
                boards.push(state);
            }
            if cursor[2] > 0.5 {
                uniform.cursor = cursor;
                uniform.motion[3] = 1.0;
                draws.push(draw(w.key.clone(), over.front, false, uniform));
            }
        }
        if boards.len() < self.boards.len() {
            self.boards.truncate(boards.len());
            let end = self.boards.last().map_or(0, |(_, (f, c))| f + c);
            self.flap_verts.truncate(end as usize);
        }
        reads.retain(|k, _| shown.contains(k));
        self.reads = reads;
        // Pictures nothing in range shows any more.
        fio_prof::tally::rows(2 * list.len() + self.baked.len());
        let gone: Vec<PictureKey> = self
            .baked
            .keys()
            .filter(|k| !shown.contains(*k))
            .cloned()
            .collect();
        for k in gone {
            self.baked.remove(&k);
            self.films.forget(&k);
            self.throws.retain(|(s, _), _| *s != k);
            self.began.remove(&k);
            for i in self.elements.remove(&k).into_iter().flatten() {
                if let Some(e) = element_key(&k, i) {
                    self.uploads.retain(|(u, _)| *u != e);
                    self.forget.push(e);
                }
            }
            self.uploads.retain(|(u, _)| *u != k);
            self.forget.push(k);
        }
        if changed || baked_any || draws != self.draws || !self.forget.is_empty() {
            self.draws = draws;
            self.version += 1;
        }
        let done = !play && all_baked && !self.animating && self.films.idle();
        self.settled = done.then_some(place);
    }
}

/// The picture of element `i` of the screen `key`.
fn element_key(key: &PictureKey, i: u32) -> Option<PictureKey> {
    match key {
        PictureKey::Face(c, f) => Some(PictureKey::Element(*c, f.clone(), i)),
        _ => None,
    }
}

/// `pictures` of the screen `key` for the renderer, in place of older ones.
fn put(uploads: &mut Vec<(PictureKey, Arc<Picture>)>, key: &PictureKey, pictures: Arc<Pictures>) {
    let elements = pictures.elements.iter();
    let elements = elements.filter_map(|(i, p)| Some((element_key(key, *i)?, p.clone())));
    for (k, p) in elements.chain([(key.clone(), pictures.screen.clone())]) {
        uploads.retain(|(u, _)| *u != k);
        uploads.push((k, p));
    }
}

/// Whether an animated element's animation goes anywhere.
fn moves(e: &Map) -> bool {
    gui::number(e.get("anim_speed"), 60.0, Some(0.0), Some(10000.0)) > 0.0
}

/// A flap is drawn as it is: no scanlines, no hover.
fn still_uniform(mut u: ScreenUniform) -> ScreenUniform {
    u.term = [0.0; 4];
    u
}

/// Where on its face an element is (u0, v0, u1, v1).
fn element_uv(layout: &Map, e: &Map) -> [f64; 4] {
    let (cw, ch) = gui::canvas_size(layout);
    let (cw, ch) = (cw as f64, ch as f64);
    let (x, y, w, h) = gui::element_rect(e);
    [x / cw, y / ch, (x + w) / cw, (y + h) / ch]
}

/// Whether two states of a screen are the same but for its boards' texts and
/// what its dice rolled.
fn but_for_boards(a: &Map, av: &[ElementView], b: &Map, bv: &[ElementView]) -> bool {
    let board = |e: &Value| {
        e.as_object()
            .is_some_and(|e| gui::kind_of(e) == "flapboard" || gui::is_dice(e))
    };
    let (ae, be) = (gui::elements(a), gui::elements(b));
    let without = |m: &Map| {
        let mut m = m.clone();
        m.remove("elements");
        m
    };
    let bare = |e: &Value| {
        let mut e = e.clone();
        if let Some(m) = e.as_object_mut() {
            m.remove("text");
        }
        e
    };
    ae.len() == be.len()
        && av.len() == bv.len()
        && ae
            .iter()
            .zip(be)
            .all(|(x, y)| x == y || (board(x) && board(y) && bare(x) == bare(y)))
        && ae
            .iter()
            .zip(av.iter().zip(bv))
            .all(|(e, (x, y))| x == y || (board(e) && x.shown == y.shown))
        && without(a) == without(b)
}

/// Which values a face with [`shown_layout`]'s `layout` shows: its own unless
/// an image fills it or it is locked.
fn fixed_views(layout: Option<&Map>, play: bool) -> Fixed {
    match layout.filter(|_| play) {
        Some(l) if gui::full_image(l).is_some() => Fixed::None,
        Some(l) if gui::key_needed(l).is_some() => Fixed::Lock,
        _ => Fixed::Own,
    }
}

fn enabled(layout: &Map) -> bool {
    layout.get("enabled").is_none_or(Value::truthy)
}

/// What a face with `layout` shows: in Play the image filling it, else a
/// locked one its lock screen (the editor shows the GUI itself, to be worked on).
fn shown_layout(layout: &Map, play: bool) -> Arc<Map> {
    if let Some(image) = gui::full_image(layout).filter(|_| play) {
        return Arc::new(gui::full_image_screen(layout, image));
    }
    Arc::new(match gui::key_needed(layout) {
        Some(key) if play => gui::lock_screen(layout, &key),
        _ if !play => gui_edit::to_work_on(layout.clone()),
        _ => layout.clone(),
    })
}

use fio_sim::gui_on_screen::is_on_screen as on_screen;

/// `gui_models.SHARED_SCREEN_KEY`.
fn gui_models_shared_key() -> &'static str {
    "screen_picture"
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `_polygon(frame, uv_rect)`: a rectangle of the face, its own uv 0..1.
fn push_quad(out: &mut Vec<GuiVertex>, frame: &FaceFrame, [u0, v0, u1, v1]: [f64; 4]) {
    let corner = |u: f64, v: f64, uv: [f32; 2]| {
        let p = frame.point(u, v);
        let at = |k: usize| (p[k] + frame.normal[k] * LIFT * 1.5) as f32;
        GuiVertex {
            pos: [at(0), at(1), at(2)],
            uv,
            shade: [1.0; 4],
        }
    };
    let c = [
        corner(u0, v0, [0.0, 0.0]),
        corner(u1, v0, [1.0, 0.0]),
        corner(u1, v1, [1.0, 1.0]),
        corner(u0, v1, [0.0, 1.0]),
    ];
    out.extend([c[0], c[1], c[2], c[0], c[2], c[3]]);
}

/// Lay a carrier's `faces` onto `verts`, whose first is vertex `base`.
fn lay(verts: &mut Vec<GuiVertex>, base: usize, faces: &mut [Face]) {
    let next = |verts: &Vec<GuiVertex>| (base + verts.len()) as u32;
    for f in faces {
        let first = next(verts);
        push_fan(verts, &f.frame, LIFT);
        let count = next(verts) - first;
        f.range = (first, count);
        if f.over.is_empty() {
            continue;
        }
        let layout = f.layout.as_deref();
        for (i, range) in &mut f.over.moving {
            let e = layout.and_then(|l| Some((l, gui::elements(l).get(*i as usize)?.as_object()?)));
            if let Some((l, e)) = e {
                *range = (next(verts), 6);
                push_quad(verts, &f.frame, element_uv(l, e));
            }
        }
        f.over.front = (next(verts), count);
        push_fan(verts, &f.frame, LIFT * 4.0);
    }
}

/// `_polygon(frame)` as triangles: the face's fan, `by` off it.
fn push_fan(out: &mut Vec<GuiVertex>, frame: &FaceFrame, by: f64) {
    let n = frame.polygon.len();
    if n < 3 || frame.uv.len() != n {
        return;
    }
    let lift = [
        frame.normal[0] * by,
        frame.normal[1] * by,
        frame.normal[2] * by,
    ];
    let v = |i: usize| {
        let p = frame.polygon[i];
        GuiVertex {
            pos: [
                (p[0] + lift[0]) as f32,
                (p[1] + lift[1]) as f32,
                (p[2] + lift[2]) as f32,
            ],
            uv: [frame.uv[i][0] as f32, frame.uv[i][1] as f32],
            shade: [1.0; 4],
        }
    };
    for i in 1..n - 1 {
        out.push(v(0));
        out.push(v(i));
        out.push(v(i + 1));
    }
}

/// `highlight_rect(layout, hit, lookup)` with the element's enabled state
/// as resolved (`views`).
fn hover_rect(
    layout: &Map,
    hit: Option<gui::Hit>,
    views: &[ElementView],
) -> Option<(f64, f64, f64, f64)> {
    let (index, row) = hit?;
    let e = gui::elements(layout).get(index)?.as_object()?;
    if !views.get(index).is_some_and(|v| v.enabled) {
        return None;
    }
    let (x, y, w, h) = gui::element_rect(e);
    if gui::kind_of(e) == "list" {
        if row < 0 {
            return None;
        }
        let rh = gui::list_row_height(e, Some(layout));
        return Some((
            x + 2.0,
            y + gui::list_top(e, Some(layout)) + row as f64 * rh,
            (w - 4.0).max(0.0),
            rh,
        ));
    }
    Some((x, y, w, h))
}

/// `_draw_face`'s and `_layout_uniforms`' values for a screen showing
/// `layout`; `focus` when it is the aimed-at one.
pub fn screen_uniform(
    layout: &Map,
    views: &[ElementView],
    focus: Option<&Published>,
) -> ScreenUniform {
    let (cw, ch) = gui::canvas_size(layout);
    let (cw, ch) = (cw as f64, ch as f64);
    let mut u = ScreenUniform {
        hover: [-1.0; 4],
        cut: [0.0, 0.0, 0.0, 1.0],
        cursor: [0.0; 4],
        canvas: [cw as f32, ch as f32, 0.0, -1.0],
        term: [0.0; 4],
        glass: [0.0; 4],
        quad: [0.0, 0.0, 1.0, 1.0],
        motion: [0.0, 0.0, 1.0, 0.0],
    };
    if gui::is_terminal(layout) {
        let (ink, glass) = Baker::phosphor(layout);
        let (gx, gy, gw, gh) = gui_bake::glass_rect(layout);
        u.term = [
            ink[0] as f32 / 255.0,
            ink[1] as f32 / 255.0,
            ink[2] as f32 / 255.0,
            1.0,
        ];
        u.glass = [
            (gx / cw) as f32,
            (gy / ch) as f32,
            ((gx + gw) / cw) as f32,
            ((gy + gh) / ch) as f32,
        ];
        u.canvas[2] = (ch / gui_bake::SCANLINE_PERIOD) as f32;
        if layout.get("enabled").map_or(true, Value::truthy) {
            // Whole to 24 bits in an f32.
            u.canvas[3] = u32::from_be_bytes([0, glass[0], glass[1], glass[2]]) as f32;
        }
    }
    // A still GUI, or one switched off: drawn as it is.
    let on = layout.get("enabled").map_or(true, Value::truthy) && gui::is_interactive(layout);
    let Some(p) = focus.filter(|_| on) else {
        return u;
    };
    if let Some((x, y, w, h)) = hover_rect(layout, p.hit, views) {
        u.hover = [
            (x / cw) as f32,
            (y / ch) as f32,
            ((x + w) / cw) as f32,
            ((y + h) / ch) as f32,
        ];
        if let Some((index, -1)) = p.hit {
            if let Some(e) = gui::elements(layout).get(index).and_then(Value::as_object) {
                let (code, size) = gui::cut_corner_size(e);
                u.cut[0] = code as f32;
                u.cut[1] = size as f32;
            }
        }
        u.cut[2] = if p.pressed { 1.0 } else { 0.0 };
    }
    if layout.get("cursor").map_or(true, Value::truthy) {
        u.cursor = [p.u as f32, p.v as f32, 1.0, 0.0];
    }
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(text: &str) -> World {
        World::from_level(&fio_json::parse(text).unwrap()).unwrap()
    }

    const PANEL: &str = r#"{"brushes": [
        {"id": "panel", "pos": [0, 100, 0], "size": [160, 120, 4], "textures": {"north": "tools/gui.png"},
         "gui_faces": {"north": {"size": [512, 384], "elements": [
            {"type": "button", "name": "Go", "rect": [100, 100, 200, 100], "text": "Go"}]}}}
    ], "things": []}"#;

    /// `ShowGuiImage` in Play: the image from edge to edge, a GIF from its
    /// first frame each time it is shown; `HideGuiImage`: the GUI again.
    #[test]
    fn an_input_fills_the_gui_with_a_gif_from_its_start() {
        let dir = std::env::temp_dir().join(format!("fio-full-image-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets/textures")).unwrap();
        let gif = crate::gui_film::tests::gif(&crate::gui_film::tests::COLOURS, 100, 8);
        std::fs::write(dir.join("assets/textures/three.gif"), gif).unwrap();
        let text = PANEL
            .replace(r#""id": "panel""#, r#""id": "panel", "name": "Panel""#)
            .replace(r#""size": [512, 384],"#, r#""size": [512, 384], "border_width": 8, "style": "terminal","#)
            .replace(
                r#""things": []"#,
                r#""things": [{"type": "playerstart", "pos": [0, 48, 230], "properties": {"name": "PlayerStart", "primary": true, "angle": 0}}]"#,
            );
        let mut w = world(&text);
        let mut p = PlaySession::start(&mut w).unwrap();
        let mut s = GuiScreens::new(&dir);
        let n = s.derive(&w, ObjectRef::Brush(w.brushes.handle(0)), None)[0]
            .frame
            .normal;
        let eye = [n[0] * 300.0, 100.0 + n[1] * 300.0, n[2] * 300.0];
        let mut shown = |w: &mut World, p: &mut PlaySession, now: f64, colour: Option<usize>| {
            let mut seen = false;
            for _ in 0..20_000 {
                s.sync(w, Some(p), eye, GUI_DRAW_DISTANCE, now);
                // (A GIF starts once its frames are decoded.)
                if seen && !s.films.any_decoding() {
                    s.sync(w, Some(p), eye, GUI_DRAW_DISTANCE, now);
                    return;
                }
                if let Some((_, pic)) = s.uploads.pop() {
                    let whole = |c: [u8; 3]| pic.px.chunks_exact(4).all(|q| q[..3] == c);
                    match colour {
                        Some(c) if whole(crate::gui_film::tests::COLOURS[c]) => seen = true,
                        None if !crate::gui_film::tests::COLOURS.iter().any(|c| whole(*c)) => {
                            seen = true
                        }
                        _ => {}
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            panic!("{colour:?} never shown at {now}");
        };
        shown(&mut w, &mut p, 50.0, None);
        p.fire_input(&mut w, "Panel", "ShowGuiImage", "three.gif");
        shown(&mut w, &mut p, 50.25, Some(0));
        // (Its frames are decoded meanwhile, and it starts then.)
        shown(&mut w, &mut p, 50.25 + 0.15, Some(1));
        shown(&mut w, &mut p, 50.25 + 0.25, Some(2));
        shown(&mut w, &mut p, 50.25 + 0.35, Some(0));
        p.fire_input(&mut w, "Panel", "ShowGuiImage", "three.gif");
        shown(&mut w, &mut p, 60.0, Some(0));
        shown(&mut w, &mut p, 60.15, Some(1));
        p.fire_input(&mut w, "Panel", "HideGuiImage", "");
        shown(&mut w, &mut p, 60.2, None);
        p.stop(&mut w);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_screen_is_drawn_facing_the_eye_and_baked_once() {
        let root = fio_sim::assets::default_project_root();
        let mut w = world(PANEL);
        let mut s = GuiScreens::new(&root);
        assert!(s.follow(&mut w, false, None));
        let faces: Vec<&Face> = s.faces().collect();
        assert_eq!(faces.len(), 1);
        let n = faces[0].frame.normal;
        let front = [n[0] * 300.0, 100.0 + n[1] * 300.0, n[2] * 300.0];
        let back = [-n[0] * 300.0, 100.0 - n[1] * 300.0, -n[2] * 300.0];
        let v0 = s.version;
        s.sync(&mut w, None, front, GUI_DRAW_DISTANCE, 0.0);
        assert_eq!(s.draws.len(), 1, "drawn from the front");
        assert_eq!(s.draws[0].count, 6, "a quad: two triangles");
        assert!(s.version > v0);
        let baked = s.uploads.len();
        assert_eq!(baked, 1);
        assert_eq!(s.uploads[0].1.w, 512);
        s.uploads.clear();
        // Nothing changed: nothing baked, nothing moves.
        let v1 = s.version;
        s.sync(&mut w, None, front, GUI_DRAW_DISTANCE, 0.0);
        assert_eq!(s.version, v1);
        assert!(s.uploads.is_empty());
        // From behind: not drawn, still held.
        s.sync(&mut w, None, back, GUI_DRAW_DISTANCE, 0.0);
        assert!(s.draws.is_empty());
        assert!(s.forget.is_empty());
        // Far away: the shared blank picture.
        let far = [n[0] * 5000.0, 100.0 + n[1] * 5000.0, n[2] * 5000.0];
        s.sync(&mut w, None, far, GUI_DRAW_DISTANCE, 0.0);
        assert_eq!(s.draws.len(), 1);
        assert_eq!(s.draws[0].picture, PictureKey::Dark);
        assert_eq!(s.forget.len(), 1, "its own picture let go");
        // The vertices lie LIFT in front of the face.
        let p = s.verts[0].pos;
        let o = faces_origin(&s);
        let off =
            (p[0] as f64 - o[0]) * n[0] + (p[1] as f64 - o[1]) * n[1] + (p[2] as f64 - o[2]) * n[2];
        assert!((off - LIFT).abs() < 1e-3, "{off}");
    }

    /// A screen of a turning model is drawn where its model is.
    #[test]
    fn a_turning_models_screen_turns_with_it() {
        let root = fio_sim::assets::default_project_root();
        let mut w = world(
            r#"{"version": 5, "brushes": [], "things": [
              {"type": "playerstart", "pos": [0, 0, 300], "properties": {"name": "S", "id": "s"}},
              {"type": "prop", "pos": [0, 50, 0], "properties": {"name": "T", "id": "t", "render_mode": "model",
               "model_path": "assets/models/1970s/Terminal_70s.obj", "screen_picture": "terminal",
               "rotate_enabled": true, "rotate_autostart": true, "rotate_axis": "y", "rotate_speed": 90.0}}]}"#,
        );
        let mut p = PlaySession::start(&mut w).unwrap();
        let mut table = fio_sim::entity_table::EntityTable::default();
        let mut s = GuiScreens::new(&root);
        let mut normals = Vec::new();
        for _ in 0..3 {
            table.begin_frame(&w, Some(&p));
            s.pose(&w, &table);
            s.sync(&mut w, Some(&mut p), [0.0; 3], 0.0, 0.0);
            let f = s.faces().next().expect("its screen");
            normals.push(f.frame.normal);
            let turn = p.gameplay.state.rotations.items()[0].turn();
            let props = &w.things.props[1];
            let want = gui_models::placement_of(props, [0.0, 50.0, 0.0], turn);
            let screens = s
                .models
                .get(&mut s.assets, "assets/models/1970s/Terminal_70s.obj");
            let want = gui_models::screen_frame(&screens[0], want.0, want.1, None).unwrap();
            if normals.len() > 1 {
                let f = s.faces().next().unwrap();
                assert!((0..3).all(|k| (f.frame.normal[k] - want.normal[k]).abs() < 1e-5));
            }
            for _ in 0..40 {
                p.tick(&mut w, Default::default());
            }
        }
        assert!(dot(normals[1], normals[2]) < 0.9, "{normals:?}");
        let still = s.verts_version;
        table.begin_frame(&w, Some(&p));
        s.pose(&w, &table);
        s.sync(&mut w, Some(&mut p), [0.0; 3], 0.0, 0.0);
        assert_eq!(s.verts_version, still + 1);
        s.pose(&w, &table);
        s.sync(&mut w, Some(&mut p), [0.0; 3], 0.0, 0.0);
        assert_eq!(s.verts_version, still + 1, "nothing moved");
        p.stop(&mut w);
    }

    /// One brush carried by Play: `generation` moves with it.
    struct Lift(fio_world::Handle, [f64; 3], u64);
    impl fio_physics::MoverRuntime for Lift {
        fn runtime(&self, brush: fio_world::Handle) -> Option<fio_geometry::placement::Runtime> {
            (brush == self.0).then(|| fio_geometry::placement::Runtime::moved(self.1))
        }
        fn generation(&self) -> u64 {
            self.2
        }
    }

    #[test]
    fn a_screen_on_a_moving_brush_is_drawn_where_the_brush_is() {
        let root = fio_sim::assets::default_project_root();
        let mut w = world(PANEL);
        let mut s = GuiScreens::new(&root);
        assert!(s.follow(&mut w, false, None));
        let home = faces_origin(&s);
        let v0 = s.verts[0].pos;
        let h = w.brushes.handle(0);
        // Play: the lift carries the panel up 200 (its centre was 0,100,0).
        let lift = Lift(h, [0.0, 300.0, 0.0], 1);
        assert!(s.follow(&mut w, true, Some(&lift)));
        let now = faces_origin(&s);
        assert_eq!([now[0], now[1] - 200.0, now[2]], home);
        assert_eq!(s.verts[0].pos[1], v0[1] + 200.0);
        // Nothing moved since: nothing placed again.
        assert!(!s.follow(&mut w, true, Some(&lift)));
        // Higher still.
        let lift = Lift(h, [0.0, 340.0, 0.0], 2);
        assert!(s.follow(&mut w, true, Some(&lift)));
        assert_eq!(faces_origin(&s)[1], home[1] + 240.0);
        // Stop: as authored again.
        assert!(s.follow(&mut w, false, None));
        assert_eq!(faces_origin(&s), home);
    }

    fn faces_origin(s: &GuiScreens) -> [f64; 3] {
        s.faces().next().unwrap().frame.origin
    }

    #[test]
    fn the_aimed_at_button_is_lit_with_the_cursor_over_it() {
        let layout = fio_json::parse(
            r#"{"size": [512, 384], "elements": [
                {"type": "button", "name": "Go", "rect": [100, 100, 200, 100], "cut_corner": "top_left"}]}"#,
        )
        .unwrap()
        .as_object()
        .unwrap()
        .clone();
        let views = gui::resolve(&layout, &gui::NoLookup);
        let p = Published {
            carrier: ObjectRef::Brush(fio_world::Handle { slot: 0, gen: 0 }),
            face: "north".into(),
            u: 0.25,
            v: 0.5,
            hit: Some((0, -1)),
            pressed: true,
        };
        let u = screen_uniform(&layout, &views, Some(&p));
        assert_eq!(
            u.hover,
            [100.0 / 512.0, 100.0 / 384.0, 300.0 / 512.0, 200.0 / 384.0]
        );
        assert_eq!(u.cut[0], 1.0);
        assert_eq!(u.cut[2], 1.0);
        assert_eq!(u.cursor, [0.25, 0.5, 1.0, 0.0]);
        assert_eq!(u.canvas[..2], [512.0, 384.0]);
        // Not aimed at: nothing lit.
        let still = screen_uniform(&layout, &views, None);
        assert_eq!(still.hover[0], -1.0);
        assert_eq!(still.cursor[2], 0.0);
    }
}

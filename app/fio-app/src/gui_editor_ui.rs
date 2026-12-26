//! The GUI Editor (`editor/gui_editor.py`): lay out the GUI on a brush face
//! painted with tools/gui, or on a screen of a Prop's model. The canvas
//! shows the GUI as Play bakes it (`gui_canvas`), the panel holds the
//! selected element's (or the screen's) properties and the list of
//! elements. Opened from Tools > GUI Editor and the property page's Edit
//! GUI...; a window per face.
//!
//! What an edit does to a layout is `fio_sim::gui_edit`; every edit goes
//! into the map at once (`Command::EditGui`), a run of edits one undo step
//! until a pause of [`UNDO_IDLE`]. The panel is `gui_editor_form.rs`, the
//! canvas `gui_editor_canvas.rs`.

use crate::qt::{self, ShowDialog};
use crate::App;
use egui::{pos2, vec2, Color32, Id, Key, Modifiers, Pos2, Rect, Sense};
use fio_app::gui_canvas::{CanvasBaker, Scene};
use fio_editor::Command;
use fio_json::{Map, Value};
use fio_sim::gui::{self, Authored, ElementView, Hit, WorldLookup};
use fio_sim::gui_edit::{self, AlignTo, Design};
use fio_world::{ObjectRef, World};
use std::time::{Duration, Instant};

/// `UNDO_IDLE_MS`.
const UNDO_IDLE: Duration = Duration::from_millis(600);
const SIZE: egui::Vec2 = vec2(940.0, 600.0);
const BAR_H: f32 = 28.0;
const FOOT_H: f32 = 24.0;
/// The panel's width at first, and the canvas's least.
const PANEL_W: f32 = 320.0;
const CANVAS_MIN: f32 = 240.0;
const TABS: [&str; 2] = ["Properties", "Elements"];
const NO_GUI: &str = "This face has no GUI.";

pub(crate) fn sid(salt: impl egui::AsIdSalt) -> Id {
    Id::NULL.with(salt)
}

/// Every open GUI Editor, and what they share.
#[derive(Default)]
pub(crate) struct GuiEditors {
    wins: Vec<Win>,
    /// `_CLIPBOARD`: Copy GUI's layout.
    clipboard: Option<Map>,
    /// The window the keys go to: the one last clicked.
    front: Option<u64>,
    /// Ids handed to windows and to bursts of edits.
    ids: u64,
    /// A refusal (`QMessageBox.information`): its title and text.
    message: Option<(String, String)>,
}

/// A question or a file dialog over a window.
enum Ask {
    AddPage(String),
    RenamePage(String),
    DeletePage,
    SaveAs(String),
    /// Save As... onto a file that is there.
    Replace(std::path::PathBuf),
    Load(Load),
    /// `offer_to_fit_brush`: the text, and the box to give the brush; the
    /// window closes after the answer.
    Fit(String, [f64; 3], [f64; 3]),
    /// The GUI is stretched and the brush cannot be reshaped.
    Shape(String),
}

/// Load GUI...: the `.fiogui` files and a picture of the chosen one.
struct Load {
    files: Vec<String>,
    path: String,
    /// The path the picture is of.
    of: String,
    baker: CanvasBaker,
    picture: Option<egui::TextureHandle>,
    said: String,
}

/// One canvas's textures.
#[derive(Default)]
pub(crate) struct Pictures {
    pub still: Option<egui::TextureHandle>,
    pub inverse: Option<egui::TextureHandle>,
    pub moving: Vec<(usize, egui::TextureHandle)>,
}

pub(crate) struct Win {
    pub id: u64,
    pub object: ObjectRef,
    /// The object's id in the map, and its name.
    ident: String,
    name: String,
    pub face: String,
    pub design: Design,
    /// The map holds this face's GUI (not after an undo of its making).
    pub live: bool,
    /// Preview's own copy: what is pressed and typed there is not the
    /// design's.
    pub trial: Option<Map>,
    pub hover: Option<Hit>,
    pub pressed: Option<Hit>,
    /// The handle held, where the pointer took it and the rectangle then.
    pub drag: Option<(&'static str, (f64, f64), (f64, f64, f64, f64))>,
    /// This run of edits, and its last edit.
    burst: Option<(u64, Instant)>,
    pub show_grid: bool,
    panel: bool,
    panel_w: f32,
    pub tab: usize,
    /// What the footer says instead of the usual.
    said: Option<String>,
    ask: Option<Ask>,
    /// The element's text field takes the keys on the next frame.
    pub focus_text: bool,
    /// Actions: the output shown (a list has several), the row chosen.
    pub output: String,
    pub connection: Option<usize>,
    io: Option<crate::io_ui::IoTab>,
    /// The shape a No to "Resize the brush?" was for.
    declined: Option<(i64, i64, f64, f64)>,
    pub baker: CanvasBaker,
    pub pictures: Pictures,
    pub started: Instant,
    /// When (since then) a GIF on the canvas is at its next frame.
    pub turn: Option<f64>,
    /// The world's revision an edit was queued at: until it moves, the
    /// design is ahead of the map.
    ahead: Option<u64>,
    /// The world revision last read, the views and the face's size then.
    revision: Option<u64>,
    pub views: Vec<ElementView>,
    pub frame: Option<(f64, f64)>,
    closed: bool,
}

/// What a window asked of the app this frame.
pub(crate) enum Act {
    /// The design changed: into the map, a step with this name; true for a
    /// run of edits that shares one.
    Edit(&'static str, bool),
    Run(Command),
    AddConnection(String),
}

fn record(w: &World, o: ObjectRef) -> Option<&Map> {
    match o {
        ObjectRef::Brush(h) => w.brushes.record(h),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| &w.things.props[r]),
    }
}

fn ident(w: &World, o: ObjectRef) -> Option<String> {
    match o {
        ObjectRef::Brush(h) => w.brushes.row(h).map(|r| w.brushes.ids[r].to_string()),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.ids[r].to_string()),
    }
}

/// Whether `face` of `o` shows a GUI: a brush's face painted with
/// tools/gui (a Prop's screens are of its model, checked by the caller).
pub(crate) fn painted(rec: &Map, face: &str) -> bool {
    gui::is_gui_texture(&gui::brush_face_texture(rec, face))
}

impl Win {
    pub fn is_model(&self) -> bool {
        matches!(self.object, ObjectRef::Thing(_))
    }

    pub fn page(&self) -> String {
        match &self.trial {
            Some(t) => gui::current_page(t),
            None => self.design.page(),
        }
    }

    /// `view_layout()`: what the canvas shows.
    pub fn shown(&self) -> Map {
        match &self.trial {
            Some(t) => t.clone(),
            None => gui_edit::shown_on(&self.design.layout, self.design.view.as_deref()),
        }
    }

    /// The canvas shows something else now: read the views again.
    pub fn touch(&mut self) {
        self.revision = None;
    }

    pub fn clear_said(&mut self) {
        self.said = None;
        self.touch();
    }

    /// The mouse took hold of something: what it does is a run of its own.
    pub fn new_drag(&mut self) {
        self.burst = None;
    }

    /// `element_at` in Preview, at canvas pixel `(x, y)`.
    pub fn hit(&self, x: f64, y: f64, world: &World) -> Option<Hit> {
        let trial = self.trial.as_ref()?;
        let (cw, ch) = gui::canvas_size(trial);
        let solver = fio_geometry::brush::GeoCache::default();
        gui::element_at(trial, x / cw as f64, y / ch as f64, &lookup(world, &solver))
    }

    /// `highlight_rect` for what Preview's cursor is on.
    pub fn lit(&self, layout: &Map) -> Option<(f64, f64, f64, f64)> {
        let (i, _) = self.hover?;
        if !self.views.get(i)?.enabled {
            return None;
        }
        // Greyed out is known from the views; the rest is geometry.
        let mut plain = layout.clone();
        if let Some(Value::Object(e)) = gui::elements_mut(&mut plain).and_then(|v| v.get_mut(i)) {
            e.insert("enabled", Value::Bool(true));
            e.insert("enabled_if", Value::Str(String::new()));
        }
        gui::highlight_rect(&plain, self.hover, &gui::NoLookup)
    }

    fn close_burst(&mut self) {
        self.burst = None;
    }

    fn set_preview(&mut self, on: bool) {
        self.trial =
            on.then(|| gui_edit::shown_on(&self.design.layout, self.design.view.as_deref()));
        self.hover = None;
        self.pressed = None;
        self.drag = None;
        self.said = None;
        self.touch();
    }

    /// `preview_activate(hit)`.
    pub fn press(&mut self, world: &World, hit: Hit) {
        let Some(trial) = &mut self.trial else { return };
        let solver = fio_geometry::brush::GeoCache::default();
        let lookup = lookup(world, &solver);
        let name = gui::elements(trial)
            .get(hit.0)
            .and_then(Value::as_object)
            .map(gui::name_of)
            .unwrap_or_default();
        let greyed = !self.views.get(hit.0).is_some_and(|v| v.enabled);
        let said = if greyed {
            format!("'{name}' is greyed out: pressing it fires nothing.")
        } else {
            let fired = gui::press_element(trial, hit.0, hit.1, &lookup);
            let page = gui::current_page(trial);
            if !page.is_empty() {
                self.design.view = Some(page);
            }
            let words: Vec<String> = fired
                .into_iter()
                .map(|(o, v)| match v.filter(|v| !v.is_empty()) {
                    Some(v) => format!("{o} ('{v}')"),
                    None => o,
                })
                .collect();
            if words.is_empty() {
                "Fires nothing.".into()
            } else {
                format!("Fires {}", words.join(", "))
            }
        };
        self.said = Some(said);
        self.touch();
    }

    /// `_refresh_status()`.
    fn status(&self) -> String {
        if let Some(s) = &self.said {
            return s.clone();
        }
        if self.trial.is_some() {
            return "Preview: hover and press as the player will. Buttons show what they fire."
                .into();
        }
        if !self.live {
            return NO_GUI.into();
        }
        match self.design.element() {
            None => {
                let (w, h) = gui::canvas_size(&self.design.layout);
                format!("Canvas {w} x {h}. Click an element to edit it, or add one with +.")
            }
            Some(e) => {
                let (x, y, w, h) = gui::element_rect(e);
                format!(
                    "{}: {}, {}  {} x {}   Arrows nudge (Shift: a grid step), Delete removes, Ctrl+D duplicates.",
                    gui::name_of(e),
                    x as i64,
                    y as i64,
                    w as i64,
                    h as i64
                )
            }
        }
    }

    /// `offer_to_fit_brush()`: the question to ask before closing, if any.
    fn shape_question(&mut self, world: &World) -> Option<Ask> {
        if self.is_model() || !self.live {
            return None;
        }
        let rec = record(world, self.object)?;
        let (fw, fh) = self.frame?;
        let layout = &self.design.layout;
        if !gui_edit::shape_mismatch(fw, fh, layout) {
            return None;
        }
        let (cw, ch) = gui::canvas_size(layout);
        let round = |v| fio_geometry::py::py_round(v, 3);
        let asked = (cw, ch, round(fw), round(fh));
        if self.declined == Some(asked) {
            return None;
        }
        let g = fio_sim::sky_cycle::py_g;
        let said = format!(
            "The GUI is {cw} x {ch} but the face is {} x {}, so the GUI is stretched on it.\n\n",
            g(fw),
            g(fh)
        );
        let solver = fio_geometry::brush::GeoCache::default();
        self.declined = Some(asked);
        Some(match gui_edit::fitted_box(rec, &self.face, layout, &solver) {
            None => Ask::Shape(
                said + "Only a box brush can be reshaped here; the screen's settings (click an empty part of \
                        the canvas) > Match the face's shape fits the GUI to the face instead.",
            ),
            Some((pos, size, axis)) => Ask::Fit(
                format!(
                    "{said}Resize the brush so the face is {} x {}? (Its width and depth stay the same.)",
                    g(fw),
                    g(size[axis])
                ),
                pos,
                size,
            ),
        })
    }
}

fn lookup<'a>(world: &'a World, solver: &'a fio_geometry::brush::GeoCache) -> WorldLookup<'a> {
    WorldLookup {
        world,
        stores: None,
        names: None,
        live: &Authored,
        solver,
    }
}

pub(crate) fn picture(
    ctx: &egui::Context,
    name: String,
    p: &fio_app::gui_bake::Picture,
) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.px);
    ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
}

// ---------------------------------------------------------------------------
// Opening and closing
// ---------------------------------------------------------------------------

impl App {
    /// The size of `face` of `o` in the world, and whether it is there.
    fn gui_face_size(
        &mut self,
        o: ObjectRef,
        face: &str,
        layout: Option<&Map>,
    ) -> Option<(f64, f64)> {
        let rec = record(&self.ed.world, o)?;
        match o {
            ObjectRef::Brush(_) => {
                let solver = fio_geometry::brush::GeoCache::default();
                gui::brush_face_frame(rec, face, layout, &solver, None).map(|f| (f.width, f.height))
            }
            ObjectRef::Thing(_) => self.gui_screens.model_screen_size(rec, face, layout),
        }
    }

    /// `open_gui_editor(editor, brush, face_key)`: open the editor for one
    /// face, or bring its window to the front. A face without a GUI gets a
    /// blank one (one undo step).
    pub(crate) fn open_gui_editor(&mut self, o: ObjectRef, face: &str) {
        self.sim_home();
        if self.playing() {
            return;
        }
        let Some(rec) = record(&self.ed.world, o) else {
            return;
        };
        let held = gui::layout_for(rec, face).cloned();
        let name = rec
            .get("name")
            .filter(|v| v.truthy())
            .map(fio_geometry::py::py_str);
        let model = matches!(o, ObjectRef::Thing(_));
        let name = name.unwrap_or_else(|| if model { "prop" } else { "brush" }.into());
        let ident = ident(&self.ed.world, o).unwrap_or_default();
        let e = &mut self.ui.gui_editor;
        if let Some(w) = e.wins.iter().find(|w| w.object == o && w.face == face) {
            let id = w.id;
            self.raise_gui_editor(id);
            return;
        }
        let blank = held.is_none();
        let layout = match held {
            Some(l) => l,
            None => gui_edit::blank_layout(self.gui_face_size(o, face, None), model),
        };
        if blank {
            self.edit(Command::EditGui {
                object: o,
                face: face.into(),
                layout: layout.clone(),
                label: "New GUI".into(),
                burst: 0,
            });
        }
        let baker = CanvasBaker::new(&self.root);
        let e = &mut self.ui.gui_editor;
        e.ids += 1;
        let id = e.ids;
        e.front = Some(id);
        e.wins.push(Win {
            id,
            object: o,
            ident,
            name,
            face: face.into(),
            design: Design::new(layout),
            live: true,
            trial: None,
            hover: None,
            pressed: None,
            drag: None,
            burst: None,
            show_grid: false,
            panel: true,
            panel_w: PANEL_W,
            tab: 0,
            said: None,
            ask: None,
            focus_text: false,
            output: String::new(),
            connection: None,
            io: None,
            declined: None,
            baker,
            pictures: Pictures::default(),
            started: Instant::now(),
            turn: None,
            ahead: blank.then_some(self.ed.revision),
            revision: None,
            views: Vec::new(),
            frame: None,
            closed: false,
        });
    }

    fn raise_gui_editor(&mut self, id: u64) {
        self.ui.gui_editor.front = Some(id);
        self.egui_ctx.move_to_top(layer(id));
    }

    /// `open_gui_editor_from_tools()`: bring an open GUI Editor to the
    /// front, else open one for the current GUI face: Face Mode's hovered
    /// face, the face last picked for a texture, else a GUI face of the
    /// selected brush. This port also takes a selected Prop's screen.
    pub(crate) fn open_gui_editor_from_tools(&mut self) {
        self.sim_home();
        if self.playing() {
            return;
        }
        if let Some(w) = self.ui.gui_editor.wins.last() {
            let id = w.id;
            self.raise_gui_editor(id);
            return;
        }
        let pointed = [
            self.ui.assets.hover_face.clone(),
            self.ui.assets.texture_pick.clone(),
        ];
        let mut target = None;
        let mut not_gui = false;
        for (h, face) in pointed.into_iter().flatten() {
            if let Some(rec) = self.ed.world.brushes.record(h) {
                if painted(rec, &face) {
                    target = Some((ObjectRef::Brush(h), face));
                    break;
                }
                not_gui = true;
            }
        }
        for o in self.ed.selection.clone() {
            if target.is_some() {
                break;
            }
            match o {
                ObjectRef::Brush(h) => {
                    let Some(rec) = self.ed.world.brushes.record(h) else {
                        continue;
                    };
                    target = fio_app::gui_props::painted_faces(rec)
                        .into_iter()
                        .next()
                        .map(|f| (o, f));
                    not_gui |= target.is_none();
                }
                ObjectRef::Thing(h) => {
                    let Some(r) = self.ed.world.things.row(h) else {
                        continue;
                    };
                    let names = self
                        .gui_screens
                        .model_screen_names(&self.ed.world.things.props[r]);
                    target = names.into_iter().next().map(|f| (o, f));
                }
            }
        }
        match target {
            Some((o, face)) => self.open_gui_editor(o, &face),
            None => {
                let (title, text) = if not_gui {
                    (
                        "Not a GUI face",
                        "The selected face is not painted with tools/gui. Paint it with tools/gui (or select \
                         one that is), then choose Tools > GUI Editor again.",
                    )
                } else {
                    (
                        "No face selected",
                        "Select a face painted with tools/gui, then choose Tools > GUI Editor again.",
                    )
                };
                self.ui.gui_editor.message = Some((title.into(), text.into()));
            }
        }
    }

    /// `--gui-editor FACE[:ELEMENT]`: the selected object's face, for
    /// screenshots; an element's name selects it.
    pub(crate) fn open_gui_editor_at(&mut self, spec: &str) {
        let (face, element) = spec.split_once(':').unwrap_or((spec, ""));
        let Some(&o) = self.ed.selection.iter().next() else {
            eprintln!("fio-app: --gui-editor needs --select-brush or --select-thing");
            return;
        };
        self.open_gui_editor(o, face);
        if let Some(w) = self.ui.gui_editor.wins.last_mut() {
            let i = gui::find_element(&w.design.layout, element);
            w.design.select(i);
        }
    }

    /// A map was loaded: its faces are other faces.
    pub(crate) fn close_gui_editors(&mut self) {
        self.ui.gui_editor.wins.clear();
        self.ui.gui_editor.front = None;
    }

    // -----------------------------------------------------------------------
    // Keys
    // -----------------------------------------------------------------------

    /// Whether the keys go to a GUI Editor (as they do to an active window
    /// of its own in Python).
    pub(crate) fn gui_editor_active(&self) -> bool {
        let e = &self.ui.gui_editor;
        !self.playing() && e.front.is_some_and(|f| e.wins.iter().any(|w| w.id == f))
    }

    /// The keys of the GUI Editor in front; true when there is one, so the
    /// level's own shortcuts do not act on them.
    pub(crate) fn gui_editor_keys(&mut self, ui: &mut egui::Ui) -> bool {
        let ctx = ui.ctx().clone();
        if let Some(p) = ctx.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        }) {
            // A press on a menu or a dialog of the window's leaves it active.
            if let Some(l) = ctx
                .layer_id_at(p)
                .filter(|l| l.order <= egui::Order::Middle)
            {
                let e = &mut self.ui.gui_editor;
                e.front = e.wins.iter().map(|w| w.id).find(|&id| l == layer(id));
            }
        }
        if !self.gui_editor_active() {
            return false;
        }
        let front = self.ui.gui_editor.front;
        let Some(at) = self
            .ui
            .gui_editor
            .wins
            .iter()
            .position(|w| Some(w.id) == front)
        else {
            return false;
        };
        let k = |m: Modifiers, key: Key| ctx.input_mut(|i| i.consume_key(m, key));
        let asking = {
            let w = &self.ui.gui_editor.wins[at];
            w.ask.is_some() || w.io.is_some()
        };
        if asking {
            return true;
        }
        let mut acts = Vec::new();
        if k(Modifiers::COMMAND, Key::D) {
            duplicate(&mut self.ui.gui_editor.wins[at], &mut acts);
        }
        if !ctx.egui_wants_keyboard_input() {
            // The level's Undo, Redo and Save, which Python leaves to the
            // main window.
            if k(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || k(Modifiers::COMMAND, Key::Y) {
                self.edit(Command::Redo);
            } else if k(Modifiers::COMMAND, Key::Z) {
                self.edit(Command::Undo);
            }
            if k(Modifiers::COMMAND, Key::S) {
                self.save();
            }
            let w = &mut self.ui.gui_editor.wins[at];
            let can = w.trial.is_none() && w.live && w.design.element().is_some();
            for (key, dx, dy) in [
                (Key::ArrowLeft, -1.0, 0.0),
                (Key::ArrowRight, 1.0, 0.0),
                (Key::ArrowUp, 0.0, -1.0),
                (Key::ArrowDown, 0.0, 1.0),
            ] {
                let by = if k(Modifiers::SHIFT, key) {
                    w.design.grid as f64
                } else if k(Modifiers::NONE, key) {
                    1.0
                } else {
                    continue;
                };
                if let Some(e) = w.design.element().filter(|_| can) {
                    let (x, y, ew, eh) = gui::element_rect(e);
                    if w.design.set_rect([x + dx * by, y + dy * by, ew, eh]) {
                        acts.push(Act::Edit("Nudge GUI Element", true));
                    }
                }
            }
            if (k(Modifiers::NONE, Key::Delete) || k(Modifiers::NONE, Key::Backspace)) && can {
                delete(w, &mut acts);
            }
        }
        self.gui_editor_acts(at, acts);
        true
    }

    /// Carry out what window `at` asked for.
    fn gui_editor_acts(&mut self, at: usize, acts: Vec<Act>) {
        for act in acts {
            let e = &mut self.ui.gui_editor;
            let w = &mut e.wins[at];
            match act {
                Act::Edit(label, run) => {
                    let now = Instant::now();
                    let held = w
                        .burst
                        .filter(|(_, t)| w.drag.is_some() || now.duration_since(*t) < UNDO_IDLE);
                    let burst = match held {
                        Some((id, _)) => id,
                        None => {
                            e.ids += 1;
                            e.ids
                        }
                    };
                    // An edit that is not of a run ends the one it joined.
                    w.burst = run.then_some((burst, now));
                    w.said = None;
                    w.live = true;
                    w.ahead = Some(self.ed.revision);
                    w.touch();
                    let c = Command::EditGui {
                        object: w.object,
                        face: w.face.clone(),
                        layout: w.design.layout.clone(),
                        label: label.into(),
                        burst,
                    };
                    self.edit(c);
                }
                Act::Run(c) => {
                    w.close_burst();
                    self.edit(c);
                }
                Act::AddConnection(output) => {
                    let mut tab = crate::io_ui::IoTab::build(&self.ed.world, w.object);
                    tab.open_add(&self.ed.world, &output);
                    w.io = Some(tab);
                }
            }
        }
    }
}

fn layer(id: u64) -> egui::LayerId {
    egui::LayerId::new(egui::Order::Middle, sid(("gui_editor", id)))
}

pub(crate) fn duplicate(w: &mut Win, acts: &mut Vec<Act>) {
    if w.live && w.trial.is_none() && w.design.duplicate() {
        acts.push(Act::Edit("Duplicate GUI Element", false));
    }
}

pub(crate) fn delete(w: &mut Win, acts: &mut Vec<Act>) {
    if w.live && w.trial.is_none() && w.design.delete() {
        acts.push(Act::Edit("Delete GUI Element", false));
    }
}

fn order(w: &mut Win, step: i64, acts: &mut Vec<Act>) {
    if w.live && w.trial.is_none() && w.design.order(step) {
        acts.push(Act::Edit("Order GUI Element", true));
    }
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

/// A toolbar button at the left of `at`; moves `at` past it.
fn tool(
    ui: &mut egui::Ui,
    at: &mut Pos2,
    id: Id,
    text: &str,
    on: bool,
    enabled: bool,
    tip: &str,
) -> egui::Response {
    let q = qt::p();
    let w = qt::text_width(ui, text, &qt::font(ui)) + 16.0;
    let r = Rect::from_min_size(*at, vec2(w, BAR_H - 4.0));
    at.x = r.max.x + 3.0;
    let resp = ui.interact(
        r,
        id.with(("tool", text)),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = match (on, enabled && resp.hovered()) {
        (true, _) => q.accent,
        (_, true) => q.field_hover,
        _ => q.field,
    };
    ui.painter().rect_filled(r, 0.0, fill);
    let ink = match (on, enabled) {
        (true, _) => Color32::WHITE,
        (_, true) => q.text,
        _ => q.dim.gamma_multiply(0.6),
    };
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        text,
        qt::font(ui),
        ink,
    );
    if enabled {
        resp.on_hover_text(tip)
    } else {
        resp
    }
}

fn menu(resp: &egui::Response, body: impl FnOnce(&mut egui::Ui)) {
    egui::Popup::menu(resp).show(|ui| {
        qt::menu(ui);
        body(ui);
        qt::menu_strip(ui, qt::MENU_STRIP);
    });
}

fn item(ui: &mut egui::Ui, enabled: bool, text: &str) -> bool {
    let hit = ui.add_enabled(enabled, egui::Button::new(text)).clicked();
    if hit {
        ui.close();
    }
    hit
}

fn check_item(ui: &mut egui::Ui, on: bool, text: &str) -> bool {
    let mut held = on;
    let hit = crate::ui::menu_check(ui, &mut held, text, "").clicked();
    if hit {
        ui.close();
    }
    hit
}

/// The square buttons under the panel: text, its fill, hovered, border.
fn square(
    ui: &mut egui::Ui,
    r: Rect,
    id: Id,
    text: &str,
    fill: [Color32; 3],
    ink: Color32,
) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let c = if resp.hovered() { fill[1] } else { fill[0] };
    ui.painter().rect_filled(r, 0.0, c);
    ui.painter().rect_stroke(
        r,
        0.0,
        egui::Stroke::new(1.0, fill[2]),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        text,
        qt::bold(ui),
        ink,
    );
    resp
}

impl App {
    /// The open GUI Editors (none are shown in Play; they come back after).
    pub(crate) fn gui_editor_windows(&mut self, ctx: &egui::Context) {
        self.gui_message(ctx);
        if self.playing() || self.ui.gui_editor.wins.is_empty() {
            return;
        }
        for at in 0..self.ui.gui_editor.wins.len() {
            self.gui_editor_window(ctx, at);
        }
        let e = &mut self.ui.gui_editor;
        e.wins.retain(|w| !w.closed);
        if e.front.is_some_and(|f| !e.wins.iter().any(|w| w.id == f)) {
            e.front = None;
        }
    }

    fn gui_message(&mut self, ctx: &egui::Context) {
        let Some((title, text)) = &self.ui.gui_editor.message else {
            return;
        };
        let mut done = false;
        egui::Window::new(title.as_str())
            .id(sid("gui_editor_message"))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show_dialog(ctx, |ui| {
                ui.set_width(400.0);
                ui.label(text);
                ui.add_space(6.0);
                done = ui.button("OK").clicked()
                    || ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Escape));
            });
        if done {
            self.ui.gui_editor.message = None;
        }
    }

    /// Read what the window shows from the world, when either changed.
    fn refresh_gui_editor(&mut self, at: usize) {
        let revision = self.ed.revision;
        let (o, face) = {
            let w = &self.ui.gui_editor.wins[at];
            if w.revision == Some(revision) {
                return;
            }
            (w.object, w.face.clone())
        };
        // `_live_brush()`: found again by its id after an undo replaced it.
        let world = &self.ed.world;
        let w = &self.ui.gui_editor.wins[at];
        let o = if ident(world, o).is_some() {
            o
        } else if w.ident.is_empty() {
            o
        } else {
            world.lookup_id(&w.ident).unwrap_or(o)
        };
        let held = record(world, o)
            .and_then(|r| gui::layout_for(r, &face))
            .cloned();
        let frame = self.gui_face_size(o, &face, held.as_ref());
        let world = &self.ed.world;
        let w = &mut self.ui.gui_editor.wins[at];
        w.object = o;
        w.frame = frame;
        let ahead = w.ahead == Some(revision);
        if !ahead {
            w.ahead = None;
            w.live = held.is_some();
        }
        if let Some(l) = held.filter(|_| !ahead) {
            if l != w.design.layout {
                w.design.adopt(l);
                w.said = None;
                if w.trial.is_some() {
                    w.set_preview(true);
                }
            }
        }
        let solver = fio_geometry::brush::GeoCache::default();
        let layout = w.shown();
        w.views = gui::resolve(&layout, &lookup(world, &solver));
        gui_edit::fill_unknown_bars(&layout, &mut w.views, &lookup(world, &solver));
        if w.live {
            w.baker.show(Scene {
                layout,
                views: w.views.clone(),
                now: w.started.elapsed().as_secs_f64(),
            });
        }
        w.revision = (!ahead).then_some(revision);
    }

    fn gui_editor_window(&mut self, ctx: &egui::Context, at: usize) {
        self.refresh_gui_editor(at);
        // The window works on itself and reads the world; the rest of the
        // app hears of it through `acts`.
        let mut wins = std::mem::take(&mut self.ui.gui_editor.wins);
        let mut acts = Vec::new();
        let w = &mut wins[at];
        let mut open = true;
        let title = format!("GUI Editor - {} / {}", w.name, w.face);
        let screen = ctx.content_rect();
        let size = SIZE.min(screen.size() - vec2(40.0, 90.0));
        let lid = sid(("gui_editor", w.id));
        egui::Window::new(title)
            .id(lid)
            .open(&mut open)
            .collapsible(false)
            // (Not beside the 3D view as the other tools: it is as big.)
            .default_pos(screen.center() - size * 0.5 - vec2(0.0, 14.0))
            .default_size(size)
            .min_size(vec2(560.0, 360.0))
            .show_dialog(ctx, |ui| {
                let (full, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
                self.gui_editor_body(ui, full, w, lid, &mut acts);
            });
        if !open {
            // `closeEvent`: the shape check first.
            match w.shape_question(&self.ed.world) {
                Some(q) => w.ask = Some(q),
                None => w.closed = true,
            }
        }
        self.gui_ask(ctx, w, &mut acts);
        if let Some(tab) = &mut w.io {
            if let Some(crate::io_ui::IoEdit::Apply(c)) =
                crate::io_ui::dialog(ctx, tab, &self.ed.world)
            {
                acts.push(Act::Run(c));
            }
            if !tab.dialog_open() {
                w.io = None;
            }
        }
        if w.baker.working() || w.revision.is_none() {
            ctx.request_repaint();
        }
        self.ui.gui_editor.wins = wins;
        self.gui_editor_acts(at, acts);
    }

    fn gui_editor_body(
        &mut self,
        ui: &mut egui::Ui,
        full: Rect,
        w: &mut Win,
        id: Id,
        acts: &mut Vec<Act>,
    ) {
        let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR_H));
        let foot = Rect::from_min_max(pos2(full.min.x, full.max.y - FOOT_H), full.max);
        let mid = Rect::from_min_max(
            pos2(full.min.x, bar.max.y + 4.0),
            pos2(full.max.x, foot.min.y - 2.0),
        );
        self.gui_toolbar(ui, bar, w, id, acts);
        let mut canvas = mid;
        if w.panel {
            w.panel_w = w
                .panel_w
                .clamp(200.0, (mid.width() - CANVAS_MIN).max(200.0));
            let x = mid.max.x - w.panel_w;
            canvas.max.x = x - 6.0;
            // The splitter.
            let grip = Rect::from_min_max(pos2(x - 6.0, mid.min.y), pos2(x, mid.max.y));
            let resp = ui.interact(grip, id.with("split"), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                ui.painter()
                    .rect_filled(grip.shrink2(vec2(2.0, 0.0)), 0.0, qt::p().accent);
            }
            if resp.dragged() {
                w.panel_w -= resp.drag_delta().x;
            }
            let panel = Rect::from_min_max(pos2(x, mid.min.y), mid.max);
            self.gui_panel(ui, panel, w, id, acts);
        }
        crate::gui_editor_canvas::draw(ui, canvas, w, id.with("canvas"), &self.ed.world, acts);
        ui.painter().with_clip_rect(foot).text(
            pos2(foot.min.x + 2.0, foot.center().y),
            egui::Align2::LEFT_CENTER,
            w.status(),
            qt::font(ui),
            qt::p().dim,
        );
    }

    fn gui_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        bar: Rect,
        w: &mut Win,
        id: Id,
        acts: &mut Vec<Act>,
    ) {
        let mut at = bar.min + vec2(0.0, 2.0);
        let edits = w.live && w.trial.is_none();
        let chosen = edits && w.design.element().is_some();
        if tool(
            ui,
            &mut at,
            id,
            "Dup",
            false,
            chosen,
            "Duplicate the element (Ctrl+D)",
        )
        .clicked()
        {
            duplicate(w, acts);
        }
        if tool(
            ui,
            &mut at,
            id,
            "Up",
            false,
            chosen,
            "Draw it later (over the others)",
        )
        .clicked()
        {
            order(w, 1, acts);
        }
        if tool(
            ui,
            &mut at,
            id,
            "Down",
            false,
            chosen,
            "Draw it sooner (under the others)",
        )
        .clicked()
        {
            order(w, -1, acts);
        }
        let align = tool(
            ui,
            &mut at,
            id,
            "Align",
            false,
            chosen,
            "Move the element to an edge or the middle of the screen",
        );
        menu(&align, |ui| {
            for (name, to) in [
                ("Left", AlignTo::Left),
                ("Centre", AlignTo::Centre),
                ("Right", AlignTo::Right),
                ("Top", AlignTo::Top),
                ("Middle", AlignTo::Middle),
                ("Bottom", AlignTo::Bottom),
            ] {
                if item(ui, chosen, name) {
                    let area = fio_app::gui_bake::glass_rect(&w.design.layout);
                    if let Some(r) = w.design.element().map(gui::element_rect) {
                        if w.design.set_rect(gui_edit::aligned(r, area, to)) {
                            acts.push(Act::Edit("Align GUI Element", false));
                        }
                    }
                }
            }
        });
        at.x += 6.0;
        let grid = tool(
            ui,
            &mut at,
            id,
            "Grid",
            false,
            true,
            "Snapping and the grid",
        );
        menu(&grid, |ui| {
            if check_item(ui, w.design.snap, "Snap to grid") {
                w.design.snap = !w.design.snap;
            }
            if check_item(ui, w.show_grid, "Show grid") {
                w.show_grid = !w.show_grid;
            }
            ui.separator();
            for step in [2, 4, 8, 16, 32] {
                if check_item(ui, w.design.grid == step, &format!("Step {step}")) {
                    w.design.grid = step;
                }
            }
        });
        at.x += 6.0;
        // The page looked at.
        let pages = gui::pages_of(&w.design.layout);
        let r = Rect::from_min_size(at, vec2(110.0, BAR_H - 4.0));
        at.x = r.max.x + 3.0;
        if pages.is_empty() {
            ui.painter().rect_filled(r, 0.0, qt::p().field);
            let ink = qt::p().dim.gamma_multiply(0.7);
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "(one page)",
                qt::font(ui),
                ink,
            );
        } else {
            let page = w.page();
            let mut i = pages.iter().position(|p| *p == page).unwrap_or(0);
            let labels: Vec<&str> = pages.iter().map(String::as_str).collect();
            if qt::combo(ui, r, id.with("pages"), &mut i, &labels) {
                w.design.look_at(&pages[i]);
                if let Some(t) = &mut w.trial {
                    gui::set_page(t, &pages[i]);
                }
                w.said = None;
                w.touch();
            }
        }
        ui.interact(r, id.with("pages_tip"), Sense::hover())
            .on_hover_text("The page you are looking at");
        let page = tool(
            ui,
            &mut at,
            id,
            "Page",
            false,
            edits,
            "Pages: screens of this GUI to move between",
        );
        menu(&page, |ui| {
            if item(ui, edits, "Add page...") {
                w.ask = Some(Ask::AddPage(gui_edit::next_page_name(&w.design.layout)));
            }
            if item(ui, edits && !pages.is_empty(), "Rename page...") {
                w.ask = Some(Ask::RenamePage(w.design.page()));
            }
            if item(ui, edits && !pages.is_empty(), "Delete page") {
                w.ask = Some(Ask::DeletePage);
            }
        });
        at.x += 6.0;
        let on = w.trial.is_some();
        if tool(
            ui,
            &mut at,
            id,
            "Preview",
            on,
            w.live,
            "Hover and press as the player will",
        )
        .clicked()
        {
            w.set_preview(!on);
        }
        let tip = "Start a new blank GUI, copy this GUI to another face, or save it as a .fiogui file to reuse";
        let files = tool(ui, &mut at, id, "GUI", false, true, tip);
        let there = record(&self.ed.world, w.object).is_some();
        menu(&files, |ui| {
            if item(ui, there, "New GUI") {
                let blank = gui_edit::blank_layout(
                    self.gui_face_size(w.object, &w.face, None),
                    w.is_model(),
                );
                put_gui(w, blank, "New GUI", acts);
                w.said = Some("New blank GUI. Undo brings the old one back.".into());
            }
            ui.separator();
            if item(ui, w.live, "Copy GUI") {
                self.ui.gui_editor.clipboard = Some(w.design.layout.clone());
                w.said = Some("GUI copied: Paste GUI on another face to use it there.".into());
            }
            if item(ui, there, "Paste GUI") {
                match self.ui.gui_editor.clipboard.clone() {
                    Some(l) => put_gui(w, l, "Paste GUI", acts),
                    None => w.said = Some("Nothing to paste: Copy GUI on a face first.".into()),
                }
            }
            ui.separator();
            if item(ui, w.live, "Save GUI As...") {
                let named = record(&self.ed.world, w.object)
                    .and_then(|r| r.get("name"))
                    .filter(|v| v.truthy());
                let file = gui_edit::gui_file_name(
                    &named.map(fio_geometry::py::py_str).unwrap_or_default(),
                );
                w.ask = Some(Ask::SaveAs(
                    self.root
                        .join(gui_edit::GUI_FOLDER)
                        .join(file)
                        .to_string_lossy()
                        .into(),
                ));
            }
            if item(ui, there, "Load GUI...") {
                let index = self.ui.assets.shared_index(&self.root, ui.ctx());
                let files: Vec<String> = index
                    .list_dir(gui_edit::GUI_FOLDER)
                    .into_iter()
                    .filter(|n| n.to_lowercase().ends_with(gui_edit::GUI_FILE_EXTENSION))
                    .map(|n| format!("{}/{n}", gui_edit::GUI_FOLDER))
                    .collect();
                w.ask = Some(Ask::Load(Load {
                    path: files.first().cloned().unwrap_or_default(),
                    files,
                    of: String::new(),
                    baker: CanvasBaker::new(&self.root),
                    picture: None,
                    said: String::new(),
                }));
            }
        });
        let mut right = pos2(
            bar.max.x - qt::text_width(ui, "Panel", &qt::font(ui)) - 16.0,
            at.y,
        );
        if tool(
            ui,
            &mut right,
            id,
            "Panel",
            w.panel,
            true,
            "Show or hide the Properties and Elements panel",
        )
        .clicked()
        {
            w.panel = !w.panel;
        }
    }

    fn gui_panel(&mut self, ui: &mut egui::Ui, r: Rect, w: &mut Win, id: Id, acts: &mut Vec<Act>) {
        let h = qt::tab_bar(ui, r.min, id.with("tabs"), &TABS, &mut w.tab);
        let foot = Rect::from_min_max(pos2(r.min.x, r.max.y - 34.0), r.max);
        let body = Rect::from_min_max(
            pos2(r.min.x, r.min.y + h + 4.0),
            pos2(r.max.x, foot.min.y - 2.0),
        );
        ui.painter().rect_filled(body, 0.0, qt::p().card);
        let mut inner = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("gui_panel", w.tab))
                .max_rect(body.shrink(4.0))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        inner.set_clip_rect(body.intersect(ui.clip_rect()));
        if w.live && w.tab == 0 {
            let fonts = fio_sim::decal_text::font_names_cached(&self.root);
            crate::gui_editor_form::draw(&mut inner, w, id.with("form"), &self.ed.world, &fonts, acts);
        } else if w.live {
            element_list(&mut inner, w, id.with("list"));
        } else {
            inner.colored_label(qt::p().dim, NO_GUI);
        }
        let edits = w.live && w.trial.is_none();
        let add = Rect::from_min_size(foot.min + vec2(4.0, 4.0), vec2(30.0, 26.0));
        let c = Color32::from_rgb;
        let green = [
            c(0x2E, 0x7D, 0x32),
            c(0x38, 0x8E, 0x3C),
            c(0x4C, 0xAF, 0x50),
        ];
        let resp = square(ui, add, id.with("add"), "+", green, Color32::WHITE)
            .on_hover_text("Add an element");
        menu(&resp, |ui| {
            for (label, kind) in [
                ("Text", "text"),
                ("Button", "button"),
                ("Image", "image"),
                ("List", "list"),
                ("Split-flap board", "flapboard"),
                ("Bar", gui::BAR),
                ("Dice", gui::DICE),
                ("Character", gui::CHARACTER),
            ] {
                if item(ui, edits, label) {
                    w.design.add(kind);
                    acts.push(Act::Edit("Add GUI Element", false));
                }
            }
        });
        let red = [
            c(0xC6, 0x28, 0x28),
            c(0xD3, 0x2F, 0x2F),
            c(0xB7, 0x1C, 0x1C),
        ];
        let less = add.translate(vec2(33.0, 0.0));
        let tip = "Delete the element (Delete)";
        if square(ui, less, id.with("less"), "-", red, Color32::WHITE)
            .on_hover_text(tip)
            .clicked()
        {
            delete(w, acts);
        }
        let orange = [
            c(0xF0, 0x80, 0x00),
            c(0xFF, 0x9A, 0x30),
            c(0xFF, 0xA0, 0x40),
        ];
        let apply = Rect::from_min_max(
            pos2(foot.max.x - 84.0, add.min.y),
            pos2(foot.max.x - 4.0, add.max.y),
        );
        let tip =
            "Finish: offers to reshape the brush to the GUI's proportions, then closes the editor \
                   (every edit is already on the brush)";
        if square(ui, apply, id.with("apply"), "Apply", orange, Color32::BLACK)
            .on_hover_text(tip)
            .clicked()
        {
            match w.shape_question(&self.ed.world) {
                Some(q) => w.ask = Some(q),
                None => w.closed = true,
            }
        }
    }

    // -----------------------------------------------------------------------
    // Questions and files
    // -----------------------------------------------------------------------

    fn gui_ask(&mut self, ctx: &egui::Context, w: &mut Win, acts: &mut Vec<Act>) {
        let Some(ask) = &mut w.ask else { return };
        let title = match ask {
            Ask::AddPage(_) => "Add page",
            Ask::RenamePage(_) => "Rename page",
            Ask::DeletePage => "Delete page",
            Ask::SaveAs(_) | Ask::Replace(_) => "Save GUI",
            Ask::Load(_) => "Load GUI",
            Ask::Fit(..) => "Resize the brush?",
            Ask::Shape(_) => "GUI shape",
        };
        // Some(true): the default button; Some(false): Cancel or No.
        let mut answer: Option<bool> = None;
        let aid = sid(("gui_editor_ask", w.id));
        let opened = ctx.data_mut(|d| {
            let seen: &mut bool = d.get_temp_mut_or_default(aid);
            !std::mem::replace(seen, true)
        });
        egui::Modal::new(aid).show_child_dialog(ctx, |ui| {
            ui.set_width(if matches!(ask, Ask::Load(_)) {
                560.0
            } else {
                420.0
            });
            ui.label(
                egui::RichText::new(title)
                    .strong()
                    .size(qt::font(ui).size + 2.0),
            );
            ui.add_space(8.0);
            let typed = |ui: &mut egui::Ui, text: &mut String| {
                let resp = ui.add(
                    egui::TextEdit::singleline(text)
                        .id(aid.with("text"))
                        .desired_width(f32::INFINITY),
                );
                if opened {
                    select_all(ui.ctx(), &resp, text);
                }
            };
            let (yes, no) = match ask {
                Ask::AddPage(t) | Ask::RenamePage(t) => {
                    ui.label("Page name:");
                    typed(ui, t);
                    ("OK", Some("Cancel"))
                }
                Ask::DeletePage => {
                    let page = w.design.page();
                    let n = gui_edit::only_on(&w.design.layout, &page);
                    ui.label(format!(
                        "Delete page '{page}' and the {n} element(s) only on it?"
                    ));
                    ("Yes", Some("No"))
                }
                Ask::SaveAs(t) => {
                    ui.label("File (.fiogui):");
                    typed(ui, t);
                    ("Save", Some("Cancel"))
                }
                Ask::Replace(p) => {
                    ui.label(format!(
                        "{} already exists.\nDo you want to replace it?",
                        file_name(p)
                    ));
                    ("Yes", Some("No"))
                }
                Ask::Load(l) => {
                    if load_list(
                        ui,
                        l,
                        &self.ui.assets.shared_index(&self.root, ui.ctx()),
                        aid,
                    ) {
                        answer = Some(true);
                    }
                    ("Load", Some("Cancel"))
                }
                Ask::Fit(t, ..) => {
                    ui.label(t.as_str());
                    ("Yes", Some("No"))
                }
                Ask::Shape(t) => {
                    ui.label(t.as_str());
                    ("OK", None)
                }
            };
            ui.add_space(10.0);
            let size = vec2(ui.available_width(), 28.0);
            ui.allocate_ui_with_layout(
                size,
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let b = |ui: &mut egui::Ui, text: &str, default: bool| {
                        let (r, _) = ui.allocate_exact_size(vec2(84.0, 28.0), Sense::hover());
                        qt::button(ui, r, aid.with(text), text, default).clicked()
                    };
                    if let Some(no) = no {
                        if b(ui, no, false) || ui.input(|i| i.key_pressed(Key::Escape)) {
                            answer = Some(false);
                        }
                    }
                    if b(ui, yes, true) || (!opened && ui.input(|i| i.key_pressed(Key::Enter))) {
                        answer = Some(true);
                    }
                },
            );
        });
        let Some(yes) = answer else { return };
        ctx.data_mut(|d| d.remove::<bool>(aid));
        let Some(ask) = w.ask.take() else { return };
        match (ask, yes) {
            (Ask::Fit(_, pos, size), true) => {
                if let ObjectRef::Brush(brush) = w.object {
                    let three =
                        |v: [f64; 3]| Value::Array(v.iter().map(|&x| Value::Float(x)).collect());
                    let set = |key: &str, v| Command::SetBrushField {
                        brush,
                        key: key.into(),
                        value: three(v),
                    };
                    acts.push(Act::Run(Command::Together {
                        label: "Fit Brush to GUI".into(),
                        commands: vec![set("pos", pos), set("size", size)],
                    }));
                    self.ui.status = "The brush now has the GUI's proportions.".into();
                }
                w.closed = true;
            }
            (Ask::Fit(..) | Ask::Shape(_), _) => w.closed = true,
            (_, false) => {}
            (Ask::AddPage(t), _) => {
                if w.design.add_page(&gui_edit::page_name(&t)) {
                    acts.push(Act::Edit("Add GUI Page", false));
                }
            }
            (Ask::RenamePage(t), _) => {
                if w.design.rename_page(&gui_edit::page_name(&t)) {
                    acts.push(Act::Edit("Rename GUI Page", false));
                }
            }
            (Ask::DeletePage, _) => {
                if w.design.delete_page() {
                    acts.push(Act::Edit("Delete GUI Page", false));
                }
            }
            (Ask::SaveAs(t), _) => {
                let t = t.trim();
                if t.is_empty() {
                    return;
                }
                let t = if t.to_lowercase().ends_with(gui_edit::GUI_FILE_EXTENSION) {
                    t.to_string()
                } else {
                    format!("{t}{}", gui_edit::GUI_FILE_EXTENSION)
                };
                let p = fio_format::user_files::to_write_chosen(&self.root, &t);
                if p.exists() {
                    w.ask = Some(Ask::Replace(p));
                } else {
                    save(w, &p);
                }
            }
            (Ask::Replace(p), _) => save(w, &p),
            (Ask::Load(l), _) => {
                let index = self.ui.assets.shared_index(&self.root, ctx);
                match read(&index, &l.path) {
                    Ok(layout) => {
                        put_gui(w, layout, "Load GUI", acts);
                        w.said = Some(format!(
                            "Loaded {}.",
                            file_name(std::path::Path::new(&l.path))
                        ));
                    }
                    Err(e) => w.said = Some(e),
                }
            }
        }
    }
}

/// The face's GUI becomes `layout`, a step of its own.
fn put_gui(w: &mut Win, mut layout: Map, label: &'static str, acts: &mut Vec<Act>) {
    if w.is_model() {
        gui_edit::for_model_screen(&mut layout);
    }
    w.design.replace(layout);
    w.trial = None;
    w.close_burst();
    acts.push(Act::Edit(label, false));
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into())
        .unwrap_or_default()
}

fn save(w: &mut Win, p: &std::path::Path) {
    w.said = Some(match gui_edit::save_gui_file(&w.design.layout, p) {
        Ok(()) => format!(
            "GUI saved as {}: Load GUI on any face to use it there.",
            file_name(p)
        ),
        Err(e) => format!("Could not save the GUI: {e}"),
    });
}

/// A `.fiogui` file: one of the project's (loose or in an archive), or any
/// path.
fn read(index: &fio_app::asset_index::AssetIndex, path: &str) -> Result<Map, String> {
    let failed = |e: String| {
        format!(
            "Could not load {}: {e}",
            file_name(std::path::Path::new(path))
        )
    };
    let own = fio_format::user_files::inside(path).then(|| index.bytes(path)).flatten();
    let data = match own {
        Some(b) => b,
        None => std::fs::read(fio_format::user_files::chosen(index.root(), path)).map_err(|e| failed(e.to_string()))?,
    };
    gui_edit::layout_from_gui_file(&data).map_err(failed)
}

/// Load GUI...: the files at the left, a picture of the chosen one, a path
/// to type. True for a double click.
fn load_list(
    ui: &mut egui::Ui,
    l: &mut Load,
    index: &fio_app::asset_index::AssetIndex,
    id: Id,
) -> bool {
    let mut go = false;
    if l.of != l.path {
        l.of = l.path.clone();
        l.picture = None;
        l.said.clear();
        match read(index, &l.path) {
            Ok(layout) => {
                let views = gui::resolve(&layout, &gui::NoLookup);
                l.baker.show(Scene { layout, views, now: 0.0 });
            }
            Err(e) if !l.path.is_empty() => l.said = e,
            Err(_) => {}
        }
    }
    while let Some(b) = l.baker.take() {
        l.picture = Some(picture(ui.ctx(), "gui_file".into(), &b.still));
    }
    if l.baker.working() {
        ui.ctx().request_repaint();
    }
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 300.0), Sense::hover());
    let [left, right] = qt::halves(r);
    ui.painter().rect_filled(left, 0.0, qt::p().card);
    let mut list = ui.new_child(egui::UiBuilder::new().max_rect(left.shrink(3.0)));
    egui::ScrollArea::vertical()
        .id_salt("gui_files")
        .auto_shrink([false, false])
        .show(&mut list, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if l.files.is_empty() {
                ui.label("No GUIs in assets/gui yet.");
            }
            for f in &l.files {
                let name = f
                    .rsplit('/')
                    .next()
                    .unwrap_or(f)
                    .trim_end_matches(gui_edit::GUI_FILE_EXTENSION);
                let resp = row(ui, name, *f == l.path);
                if resp.clicked() {
                    l.path = f.clone();
                }
                go |= resp.double_clicked();
            }
        });
    let right = right.shrink(3.0);
    ui.painter()
        .rect_filled(right, 0.0, Color32::from_rgb(38, 40, 44));
    if let Some(t) = &l.picture {
        let s = t.resolution_vec2();
        let k = (right.width() / s.x).min(right.height() / s.y).min(1.0) * 0.94;
        let at = Rect::from_center_size(right.center(), s * k);
        egui::Image::from_texture(t).paint_at(ui, at);
    }
    ui.add_space(6.0);
    ui.add(
        egui::TextEdit::singleline(&mut l.path)
            .id(id.with("text"))
            .desired_width(f32::INFINITY),
    );
    if !l.said.is_empty() {
        ui.colored_label(qt::p().accent, l.said.as_str());
    }
    go
}

/// A list's row, the width of `ui`.
pub(crate) fn row(ui: &mut egui::Ui, text: &str, chosen: bool) -> egui::Response {
    let q = qt::p();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    if chosen {
        ui.painter().rect_filled(r, 0.0, q.select);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 0.0, q.field_hover);
    }
    let ink = if chosen { Color32::WHITE } else { q.text };
    ui.painter()
        .with_clip_rect(r.intersect(ui.clip_rect()))
        .text(
            pos2(r.min.x + 6.0, r.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            qt::font(ui),
            ink,
        );
    resp
}

/// Give the text field `resp` the keys with all its text selected.
pub(crate) fn select_all(ctx: &egui::Context, resp: &egui::Response, text: &str) {
    resp.request_focus();
    let mut st = egui::TextEdit::load_state(ctx, resp.id).unwrap_or_default();
    let end = egui::text::CCursor::new(text.chars().count());
    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
        egui::text::CCursor::new(0),
        end,
    )));
    st.store(ctx, resp.id);
}

/// The Elements tab.
fn element_list(ui: &mut egui::Ui, w: &mut Win, id: Id) {
    ui.add(egui::Label::new(
        egui::RichText::new("Top of the list: drawn last. Double-click: its properties.")
            .color(qt::p().dim),
    ));
    let mut pick = None;
    egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, e) in gui::elements(&w.design.layout).iter().enumerate().rev() {
                let Some(e) = e.as_object() else { continue };
                let resp = row(ui, &list_text(e), w.design.selected == Some(i));
                if resp.clicked() {
                    pick = Some(i);
                }
                if resp.double_clicked() {
                    w.tab = 0;
                }
            }
        });
    if let Some(i) = pick {
        if w.design.selected != Some(i) {
            w.design.select(Some(i));
            w.said = None;
            w.touch();
        }
    }
}

/// `_refresh_list`'s row of an element.
fn list_text(e: &Map) -> String {
    let mut t = format!("{}   [{}]", gui::name_of(e), gui::kind_of(e));
    if let Some(p) = e.get("page").filter(|v| v.truthy()) {
        t += &format!("  @{}", fio_geometry::py::py_str(p));
    }
    let output = gui::element_output(e);
    if !output.is_empty() {
        t += &format!("  -> {output}");
        let rows = gui::row_outputs(e).len();
        if rows > 0 {
            t += &format!(" (+{rows} row outputs)");
        }
    }
    if gui_edit::is_animated(e) {
        t += "  ~";
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_says_what_an_element_is_and_fires() {
        let e = |t: &str| fio_json::parse(t).unwrap().as_object().unwrap().clone();
        assert_eq!(
            list_text(&e(r#"{"type": "text", "name": "Title"}"#)),
            "Title   [text]"
        );
        assert_eq!(
            list_text(&e(
                r#"{"type": "button", "name": "Go", "page": "Main", "animation": "blink"}"#
            )),
            format!("Go   [button]  @Main  -> {}  ~", gui::button_output("Go"))
        );
        assert_eq!(
            list_text(&e(
                r#"{"type": "list", "name": "L", "items": ["a", "b"], "row_outputs": true}"#
            )),
            format!("L   [list]  -> {} (+2 row outputs)", gui::list_output("L"))
        );
    }
}

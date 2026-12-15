//! The editor layout (egui, dark): menu bar, toolbar, outliner, inspector,
//! status bar, and a 2x2 view grid (3D, Top, Front, Side). Every scene
//! change goes through `fio_editor::Editor`, so undo/redo, selection and the
//! saved map follow the Python editor's rules (`fio-editor` tests).

use crate::gfx::{View2DUniform, ViewJob};
use crate::{frame_camera, new_context, start_camera, App};
use egui::{pos2, vec2, Color32, Key, Modifiers, PointerButton, Rect, Sense, Stroke, StrokeKind};
use fio_app::settings::{Settings, ViewLayout};
use fio_app::view2d::View2D;
use fio_editor::{Arrow, Editor, Gesture2D, Mods, Tool, ViewKind, PLACEABLE};
use fio_json::Value;
use fio_world::journal::{Cursor, Drained, STATE};
use fio_world::ObjectRef;

pub(crate) enum Dialog {
    None,
    Open { filter: String },
    SaveAs { path: String },
}

/// The inspector's edit buffers for the primary selection.
#[derive(Default)]
pub(crate) struct Inspector {
    target: Option<(ObjectRef, u32)>,
    pos: [f64; 3],
    size: [f64; 3],
    /// (key, text, was a string)
    fields: Vec<(String, String, bool)>,
}

pub(crate) struct UiState {
    pub tool: Tool,
    pub views: [View2D; 3],
    framed: [bool; 3],
    /// The 2D view with the left button down in it.
    pressing: Option<usize>,
    /// The 2D view under the pointer (arrow-key nudges go there).
    hovered_view: Option<usize>,
    /// Snapped right-click point per view (the add-entity menu).
    menu_at: [[f64; 2]; 3],
    pub status: String,
    filter: String,
    dialog: Dialog,
    insp: Inspector,
    pub quit: bool,
    pub frame_ms: f64,
    pub dt: f32,
    pub flying: bool,
    pub scene_visible: bool,
    pointer_world: Option<(ViewKind, [f64; 2])>,
    /// The 2D views shown this frame (rendered after the UI pass).
    pub jobs: Vec<ViewJob>,
    /// The shown 2D tab (tabbed layout), into `TAB_VIEWS`.
    pub tab: usize,
    pub settings: Settings,
    pub(crate) settings_win: Option<crate::settings_ui::SettingsWin>,
    show_tables: bool,
    pub outline: Outline,
    /// Bytes uploaded and views rendered by the previous frame.
    pub uploaded: usize,
    pub views_drawn: usize,
}

impl UiState {
    pub fn new(settings: Settings) -> Self {
        UiState {
            tool: Tool::Select,
            views: ViewKind::ALL.map(View2D::new),
            framed: [false; 3],
            pressing: None,
            hovered_view: None,
            menu_at: [[0.0; 2]; 3],
            status: "Ready".into(),
            filter: String::new(),
            dialog: Dialog::None,
            insp: Inspector::default(),
            quit: false,
            frame_ms: 0.0,
            dt: 0.016,
            flying: false,
            scene_visible: true,
            pointer_world: None,
            jobs: Vec::new(),
            tab: 0,
            settings,
            settings_win: None,
            show_tables: false,
            outline: Outline::default(),
            uploaded: 0,
            views_drawn: 0,
        }
    }
}

/// The 2D tab bar: height, labels, and the view each tab shows (indices
/// into `ViewKind::ALL`: Top, Front, Side).
const TAB_H: f32 = 35.0;
const TAB_LABELS: [&str; 3] = ["Top (XZ)", "Side (YZ)", "Front (XY)"];
const TAB_VIEWS: [usize; 3] = [0, 2, 1];

/// The Python 2D view's defaults (`[GridColours]` background #2b2b2b,
/// minor #404040, major #5a5a5a; the origin lines green).
const fn hex(r: u8, g: u8, b: u8) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}
const GRID_BG: [f32; 4] = hex(0x2b, 0x2b, 0x2b);
const GRID_MINOR: [f32; 4] = hex(0x40, 0x40, 0x40);
const GRID_MAJOR: [f32; 4] = hex(0x5a, 0x5a, 0x5a);
const GRID_ORIGIN: [f32; 4] = hex(0, 255, 0);
/// The Clean look's grid: the same steps on its slate background.
const CLEAN_GRID: [[f32; 4]; 3] = [hex(0x1b, 0x21, 0x2b), hex(0x29, 0x31, 0x3e), hex(0x3a, 0x44, 0x55)];

/// The outliner's rows and labels, rebuilt only when the journals report a
/// structural or naming change (STATE: adds, removes, field writes) or the
/// filter changes; movement (Play) and idle frames cost nothing.
#[derive(Default)]
pub(crate) struct Outline {
    cursors: Option<(Cursor, Cursor)>,
    filter: String,
    pub rows: Vec<(ObjectRef, String)>,
    pub rebuilt: usize,
}

impl Outline {
    fn refresh(&mut self, ed: &mut Editor, filter: &str) {
        let mut stale = self.filter != filter;
        match self.cursors {
            None => {
                self.cursors = Some((
                    ed.world.subscribe_things(STATE),
                    ed.world.subscribe_brushes(STATE),
                ));
                stale = true;
            }
            Some((t, b)) => {
                for d in [ed.world.drain_things(t), ed.world.drain_brushes(b)] {
                    stale |= !matches!(d, Drained::Rows(r) if r.is_empty());
                }
            }
        }
        if !stale {
            return;
        }
        self.filter = filter.to_string();
        let f = filter.to_lowercase();
        let w = &ed.world;
        self.rows = (0..w.things.len())
            .map(|r| ObjectRef::Thing(w.things.handle(r)))
            .chain((0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r))))
            .map(|o| (o, object_label(ed, o)))
            .filter(|(_, l)| f.is_empty() || l.to_lowercase().contains(&f))
            .collect();
        self.rebuilt += 1;
    }
}

fn object_label(ed: &Editor, o: ObjectRef) -> String {
    match o {
        ObjectRef::Brush(h) => {
            let Some(r) = ed.world.brushes.row(h) else {
                return "?".into();
            };
            let rec = &ed.world.brushes.records[r];
            match rec
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                Some(n) => format!("Brush {r}: {n}"),
                None => format!("Brush {r}"),
            }
        }
        ObjectRef::Thing(h) => {
            let Some(r) = ed.world.things.row(h) else {
                return "?".into();
            };
            let name = &*ed.world.things.names[r];
            let kind = ed.world.things.shape[r]
                .get("type")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| ed.world.things.kind[r].to_string());
            if name.is_empty() {
                kind
            } else {
                format!("{kind}: {name}")
            }
        }
    }
}

/// Keep an edited number's JSON type: an integral value stays an Int when
/// the field held an Int.
fn num_like(old: Option<&Value>, v: f64) -> Value {
    match old {
        Some(Value::Int(_)) if v.fract() == 0.0 && v.abs() < 9e15 => Value::Int(v as i64),
        _ => Value::Float(v),
    }
}

fn vec_like(old: Option<&Value>, v: [f64; 3]) -> Value {
    let olds = old.and_then(Value::as_array);
    Value::Array(
        (0..3)
            .map(|k| num_like(olds.and_then(|a| a.get(k)), v[k]))
            .collect(),
    )
}

fn text_of(v: &Value) -> (String, bool) {
    match v {
        Value::Str(s) => (s.clone(), true),
        other => (fio_json::dumps_compact(other), false),
    }
}

fn value_of(text: &str, was_str: bool) -> Value {
    if was_str {
        Value::Str(text.to_string())
    } else {
        fio_json::parse(text).unwrap_or_else(|_| Value::Str(text.to_string()))
    }
}

impl App {
    pub(crate) fn draw_ui(&mut self, ui: &mut egui::Ui) {
        self.shortcuts(ui);
        let look = crate::qt::p();
        if look.clean {
            let screen = ui.ctx().content_rect();
            ui.ctx().layer_painter(egui::LayerId::background()).rect_filled(screen, 0.0, look.backdrop);
        }
        let bar = |panel: egui::Panel| match crate::qt::bar_frame() {
            Some(f) => panel.frame(f),
            None => panel,
        };
        let card = |panel: egui::Panel| match crate::qt::panel_frame() {
            Some(f) => panel.frame(f),
            None => panel,
        };
        bar(egui::Panel::top("menu")).show(ui, |ui| self.menu_bar(ui));
        bar(egui::Panel::top("toolbar")).show(ui, |ui| self.toolbar(ui));
        bar(egui::Panel::bottom("status")).show(ui, |ui| self.status_bar(ui));
        let playing = self.playing();
        card(egui::Panel::left("outliner"))
            .default_size(220.0)
            .show(ui, |ui| {
                ui.add_enabled_ui(!playing, |ui| self.outliner(ui));
            });
        // Three panes keep the inspector in a side panel; the tabbed layout
        // (the Python editor's) puts it under the 2D view.
        if self.ui.settings.layout == ViewLayout::Hammer || playing {
            card(egui::Panel::right("inspector"))
                .default_size(280.0)
                .show(ui, |ui| {
                    ui.add_enabled_ui(!playing, |ui| self.inspector(ui));
                });
        }
        egui::CentralPanel::no_frame().show(ui, |ui| self.viewports(ui));
        self.dialogs(ui.ctx());
        self.settings_window(ui.ctx());
        self.debug_tables(ui.ctx());
    }

    fn shortcuts(&mut self, ui: &mut egui::Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let cmd = Modifiers::COMMAND;
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        if k(Modifiers::NONE, Key::F5) {
            self.toggle_play();
        }
        if self.playing() {
            return;
        }
        if k(cmd | Modifiers::SHIFT, Key::Z) || k(cmd, Key::Y) {
            self.redo();
        }
        if k(cmd, Key::Z) {
            self.undo();
        }
        if k(cmd, Key::C) {
            let n = self.ed.copy_selection();
            self.ui.status = format!("Copied {n}");
        }
        if k(cmd, Key::V) {
            let n = self.ed.paste().len();
            self.ui.status = format!("Pasted {n}");
        }
        if k(cmd, Key::S) {
            self.save();
        }
        if k(cmd, Key::O) {
            self.ui.dialog = Dialog::Open {
                filter: String::new(),
            };
        }
        if k(Modifiers::SHIFT, Key::Space) {
            self.clone_sel();
        }
        if k(Modifiers::NONE, Key::Delete) || k(Modifiers::NONE, Key::Backspace) {
            let n = self.ed.delete_selection();
            self.ui.status = format!("Deleted {n}");
        }
        if k(Modifiers::CTRL, Key::Tab) {
            // MainWindow.cycle_2d_view: the next 2D tab.
            self.ui.tab = (self.ui.tab + 1) % 3;
        }
        if k(Modifiers::NONE, Key::OpenBracket) {
            self.ed.grid.halve();
        }
        if k(Modifiers::NONE, Key::CloseBracket) {
            self.ed.grid.double();
        }
        if k(Modifiers::NONE, Key::Num1) {
            self.ui.tool = Tool::Select;
        }
        if k(Modifiers::NONE, Key::Num2) {
            self.ui.tool = Tool::Brush;
        }
        if let Some(v) = self.ui.hovered_view {
            let view = ViewKind::ALL[v];
            for (key, arrow) in [
                (Key::ArrowUp, Arrow::Up),
                (Key::ArrowDown, Arrow::Down),
                (Key::ArrowLeft, Arrow::Left),
                (Key::ArrowRight, Arrow::Right),
            ] {
                for shift in [false, true] {
                    let m = if shift {
                        Modifiers::SHIFT
                    } else {
                        Modifiers::NONE
                    };
                    if k(m, key) {
                        self.ed.nudge(view, arrow, shift);
                    }
                }
            }
        }
    }

    fn undo(&mut self) {
        let label = self.ed.history.undo_label().map(str::to_string);
        if self.ed.undo() {
            self.ui.status = format!("Undo {}", label.unwrap_or_default());
        }
    }

    fn redo(&mut self) {
        let label = self.ed.history.redo_label().map(str::to_string);
        if self.ed.redo() {
            self.ui.status = format!("Redo {}", label.unwrap_or_default());
        }
    }

    fn clone_sel(&mut self) {
        let view = self.ui.hovered_view.map(|v| ViewKind::ALL[v]);
        let n = self.ed.clone_selection(view).len();
        self.ui.status = format!("Cloned {n}");
    }

    pub(crate) fn save(&mut self) {
        if self.ed.path.is_none() {
            self.ui.dialog = Dialog::SaveAs {
                path: self
                    .root
                    .join("maps/untitled.json")
                    .to_string_lossy()
                    .into(),
            };
            return;
        }
        self.ui.status = match self.ed.save() {
            Ok(()) => format!("Saved {}", self.ed.path.as_ref().unwrap().display()),
            Err(e) => format!("Save failed: {e:?}"),
        };
    }

    fn open(&mut self, path: &std::path::Path) {
        if self.playing() {
            self.toggle_play();
        }
        match Editor::open(
            path,
            fio_editor::default_registry(Some(&self.root)),
            new_context(),
        ) {
            Ok(ed) => {
                self.ed = ed;
                self.after_load();
                self.ui.status = format!("Opened {}", path.display());
            }
            Err(e) => self.ui.status = format!("Open failed: {e:?}"),
        }
    }

    fn after_load(&mut self) {
        self.scene = fio_app::scene::Scene::new();
        self.scene.sync(&mut self.ed.world, &self.ed.selection);
        if let Some(g) = self.gfx.as_mut() {
            g.apply(&mut self.scene);
        }
        let (cam, speed) = start_camera(&self.ed, &self.scene);
        self.cam = cam;
        self.fly_speed = speed;
        self.ui.framed = [false; 3];
        self.ui.insp = Inspector::default();
        self.ui.outline = Outline::default();
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let playing = self.playing();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                ui.add_enabled_ui(!playing, |ui| {
                    if ui.button("New").clicked() {
                        match Editor::new_map(
                            fio_editor::default_registry(Some(&self.root)),
                            new_context(),
                        ) {
                            Ok(ed) => {
                                self.ed = ed;
                                self.after_load();
                                self.ui.status = "New map".into();
                            }
                            Err(e) => self.ui.status = format!("New failed: {e:?}"),
                        }
                    }
                    if ui.button("Open...  Ctrl+O").clicked() {
                        self.ui.dialog = Dialog::Open {
                            filter: String::new(),
                        };
                    }
                    if ui.button("Save  Ctrl+S").clicked() {
                        self.save();
                    }
                    if ui.button("Settings...").clicked() {
                        self.open_settings();
                    }
                    if ui.button("Save As...").clicked() {
                        let p = self
                            .ed
                            .path
                            .clone()
                            .unwrap_or_else(|| self.root.join("maps/untitled.json"));
                        self.ui.dialog = Dialog::SaveAs {
                            path: p.to_string_lossy().into(),
                        };
                    }
                });
                ui.separator();
                if ui.button("Quit").clicked() {
                    self.ui.quit = true;
                }
            });
            ui.menu_button("Edit", |ui| {
                ui.add_enabled_ui(!playing, |ui| {
                    let u = self
                        .ed
                        .history
                        .undo_label()
                        .map(|l| format!("Undo {l}  Ctrl+Z"));
                    if ui
                        .add_enabled(u.is_some(), egui::Button::new(u.unwrap_or("Undo".into())))
                        .clicked()
                    {
                        self.undo();
                    }
                    let r = self
                        .ed
                        .history
                        .redo_label()
                        .map(|l| format!("Redo {l}  Ctrl+Y"));
                    if ui
                        .add_enabled(r.is_some(), egui::Button::new(r.unwrap_or("Redo".into())))
                        .clicked()
                    {
                        self.redo();
                    }
                    ui.separator();
                    if ui.button("Copy  Ctrl+C").clicked() {
                        self.ed.copy_selection();
                    }
                    if ui.button("Paste  Ctrl+V").clicked() {
                        self.ed.paste();
                    }
                    if ui.button("Clone  Shift+Space").clicked() {
                        self.clone_sel();
                    }
                    if ui.button("Delete  Del").clicked() {
                        self.ed.delete_selection();
                    }
                    if ui.button("Select none").clicked() {
                        self.ed.set_selection([]);
                    }
                });
            });
            ui.menu_button("Debug", |ui| {
                if ui.button("Debug Tables").clicked() {
                    self.ui.show_tables = true;
                }
            });
            ui.menu_button("View", |ui| {
                if ui.button("Frame all").clicked() {
                    self.ui.framed = [false; 3];
                    let (cam, speed) = frame_camera(&self.scene);
                    self.cam = cam;
                    self.fly_speed = speed;
                }
                ui.checkbox(&mut self.ed.grid.visible, "Show grid");
                ui.checkbox(&mut self.ed.grid.snap, "Snap to grid");
            });
            let label = if playing { "Stop  F5" } else { "Play  F5" };
            if ui.button(label).clicked() {
                self.toggle_play();
            }
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let playing = self.playing();
        ui.add_enabled_ui(!playing, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.ui.tool, Tool::Select, "Select (1)");
                ui.selectable_value(&mut self.ui.tool, Tool::Brush, "Brush (2)");
                ui.separator();
                ui.label("Grid");
                if ui
                    .small_button("−")
                    .on_hover_text("Halve grid  [")
                    .clicked()
                {
                    self.ed.grid.halve();
                }
                ui.monospace(format!("{:>3}", self.ed.grid.size));
                if ui
                    .small_button("+")
                    .on_hover_text("Double grid  ]")
                    .clicked()
                {
                    self.ed.grid.double();
                }
                ui.checkbox(&mut self.ed.grid.snap, "Snap");
                ui.separator();
                let can_undo = self.ed.history.can_undo();
                if ui
                    .add_enabled(can_undo, egui::Button::new("Undo"))
                    .clicked()
                {
                    self.undo();
                }
                let can_redo = self.ed.history.can_redo();
                if ui
                    .add_enabled(can_redo, egui::Button::new("Redo"))
                    .clicked()
                {
                    self.redo();
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let path = self
                .ed
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "untitled".into());
            let star = if self.ed.is_modified() { " *" } else { "" };
            ui.label(format!("{path}{star}"));
            ui.separator();
            ui.label(format!(
                "{} brushes · {} things · {} selected · undo {} / redo {}",
                self.ed.world.brushes.len(),
                self.ed.world.things.len(),
                self.ed.selection.len(),
                self.ed.history.undo_len(),
                self.ed.history.redo_len()
            ));
            if let Some((v, w)) = self.ui.pointer_world {
                ui.separator();
                ui.monospace(format!("{} {:.0}, {:.0}", v.name(), w[0], w[1]));
            }
            ui.separator();
            if crate::qt::p().clean {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 5.0, Color32::from_rgb(0x3f, 0xb9, 0x50));
            }
            ui.label(&self.ui.status);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.monospace(format!(
                    "{:.1} ms · rebuilt {}/{} · uploaded {} B · views drawn {}",
                    self.ui.frame_ms,
                    self.scene.rebuilt_last,
                    self.scene.rebuilt_total,
                    self.ui.uploaded,
                    self.ui.views_drawn
                ));
            });
        });
    }

    fn outliner(&mut self, ui: &mut egui::Ui) {
        ui.heading("Outliner");
        ui.add(egui::TextEdit::singleline(&mut self.ui.filter).hint_text("Filter"));
        ui.separator();
        self.ui.outline.refresh(&mut self.ed, &self.ui.filter);
        let rows = &self.ui.outline.rows;
        let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        let mut clicked = None;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(
            ui,
            h,
            rows.len(),
            |ui, range| {
                for (o, text) in &rows[range] {
                    let sel = self.ed.is_selected(*o);
                    if ui
                        .add(egui::Button::selectable(sel, text.as_str()).truncate())
                        .clicked()
                    {
                        clicked = Some(*o);
                    }
                }
            },
        );
        if let Some(o) = clicked {
            if ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                self.ed.toggle_selected(o);
            } else {
                self.ed.set_selection([o]);
            }
        }
    }

    fn refresh_inspector(&mut self, focus_free: bool) {
        let target = self.ed.primary().and_then(|o| {
            let rev = match o {
                ObjectRef::Brush(h) => self
                    .ed
                    .world
                    .brushes
                    .row(h)
                    .map(|r| self.ed.world.brushes.revision[r]),
                ObjectRef::Thing(h) => self
                    .ed
                    .world
                    .things
                    .row(h)
                    .map(|r| self.ed.world.things.revision[r]),
            }?;
            Some((o, rev))
        });
        let new_object = target.map(|t| t.0) != self.ui.insp.target.map(|t| t.0);
        if new_object && target.is_some() {
            // Python's property panel fills defaults when it shows an entity.
            self.ed.show_in_panel();
        }
        if target == self.ui.insp.target || (!new_object && !focus_free) {
            return;
        }
        // Re-read the revision: show_in_panel may have written.
        let target = target.map(|(o, _)| {
            let rev = match o {
                ObjectRef::Brush(h) => self
                    .ed
                    .world
                    .brushes
                    .row(h)
                    .map(|r| self.ed.world.brushes.revision[r]),
                ObjectRef::Thing(h) => self
                    .ed
                    .world
                    .things
                    .row(h)
                    .map(|r| self.ed.world.things.revision[r]),
            };
            (o, rev.unwrap_or(0))
        });
        let mut insp = Inspector {
            target,
            ..Default::default()
        };
        match target.map(|t| t.0) {
            Some(ObjectRef::Brush(h)) => {
                let r = self.ed.world.brushes.row(h).unwrap();
                let rec = &self.ed.world.brushes.records[r];
                let p = self.ed.world.brushes.pos[r];
                let s = self.ed.world.brushes.size[r];
                insp.pos = [p.x, p.y, p.z];
                insp.size = [s.x, s.y, s.z];
                for (k, v) in rec.iter() {
                    if matches!(k.as_str(), "pos" | "size" | "id") {
                        continue;
                    }
                    let (t, was) = text_of(v);
                    insp.fields.push((k.clone(), t, was));
                }
            }
            Some(ObjectRef::Thing(h)) => {
                let r = self.ed.world.things.row(h).unwrap();
                let p = self.ed.world.things.pos[r];
                insp.pos = [p.x, p.y, p.z];
                for (k, v) in self.ed.world.things.props[r].iter() {
                    if k == "type" {
                        continue;
                    }
                    let (t, was) = text_of(v);
                    insp.fields.push((k.clone(), t, was));
                }
            }
            None => {}
        }
        self.ui.insp = insp;
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        ui.heading("Inspector");
        let focus_free = ui.ctx().memory(|m| m.focused().is_none());
        self.refresh_inspector(focus_free);
        let Some((o, _)) = self.ui.insp.target else {
            ui.label(if self.ed.selection.is_empty() {
                "Nothing selected"
            } else {
                "?"
            });
            return;
        };
        if self.ed.selection.len() > 1 {
            ui.label(format!(
                "{} selected (showing the primary)",
                self.ed.selection.len()
            ));
        }
        ui.strong(object_label(&self.ed, o));
        let id = match o {
            ObjectRef::Brush(h) => self
                .ed
                .world
                .brushes
                .row(h)
                .map(|r| self.ed.world.brushes.ids[r].to_string()),
            ObjectRef::Thing(h) => self
                .ed
                .world
                .things
                .row(h)
                .map(|r| self.ed.world.things.ids[r].to_string()),
        };
        if let Some(id) = id.filter(|s| !s.is_empty()) {
            ui.small(format!("id {id}"));
        }
        ui.separator();
        let mut commit_pos = false;
        let mut commit_size = false;
        egui::Grid::new("xform").num_columns(4).show(ui, |ui| {
            ui.label("Position");
            for k in 0..3 {
                let r = ui.add(egui::DragValue::new(&mut self.ui.insp.pos[k]).speed(1.0));
                commit_pos |= r.drag_stopped() || (r.changed() && !r.dragged());
            }
            ui.end_row();
            if matches!(o, ObjectRef::Brush(_)) {
                ui.label("Size");
                for k in 0..3 {
                    let r = ui.add(
                        egui::DragValue::new(&mut self.ui.insp.size[k])
                            .speed(1.0)
                            .range(1.0..=f64::MAX),
                    );
                    commit_size |= r.drag_stopped() || (r.changed() && !r.dragged());
                }
                ui.end_row();
            }
        });
        let mut commit_field: Option<usize> = None;
        ui.separator();
        ui.label(if matches!(o, ObjectRef::Brush(_)) {
            "Fields"
        } else {
            "Properties"
        });
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Grid::new("fields")
                    .num_columns(2)
                    .striped(true)
                    .show(ui, |ui| {
                        for (i, (k, text, _)) in self.ui.insp.fields.iter_mut().enumerate() {
                            ui.label(k.as_str());
                            let r = ui.add(egui::TextEdit::singleline(text).desired_width(150.0));
                            if r.lost_focus() {
                                commit_field = Some(i);
                            }
                            ui.end_row();
                        }
                    });
            });
        let insp = &self.ui.insp;
        match o {
            ObjectRef::Brush(h) => {
                let Some(r) = self.ed.world.brushes.row(h) else {
                    return;
                };
                if commit_pos {
                    let v = vec_like(self.ed.world.brushes.records[r].get("pos"), insp.pos);
                    if self.ed.world.brushes.records[r].get("pos") != Some(&v) {
                        self.ed.set_brush_field(h, "pos", v);
                    }
                }
                if commit_size {
                    let v = vec_like(self.ed.world.brushes.records[r].get("size"), insp.size);
                    if self.ed.world.brushes.records[r].get("size") != Some(&v) {
                        self.ed.set_brush_field(h, "size", v);
                    }
                }
                if let Some(i) = commit_field {
                    let (k, text, was) = &insp.fields[i];
                    let v = value_of(text, *was);
                    if self.ed.world.brushes.records[r].get(k) != Some(&v) {
                        let k = k.clone();
                        self.ed.set_brush_field(h, &k, v);
                    }
                }
            }
            ObjectRef::Thing(h) => {
                let Some(r) = self.ed.world.things.row(h) else {
                    return;
                };
                if commit_pos {
                    let p = self.ed.world.things.pos[r];
                    if [p.x, p.y, p.z] != insp.pos {
                        self.ed.set_thing_pos(h, insp.pos);
                    }
                }
                if let Some(i) = commit_field {
                    let (k, text, was) = &insp.fields[i];
                    let v = value_of(text, *was);
                    if self.ed.world.things.props[r].get(k) != Some(&v) {
                        let k = k.clone();
                        self.ed.set_thing_property(h, &k, v);
                    }
                }
            }
        }
    }

    fn viewports(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_rect_before_wrap();
        self.ui.hovered_view = None;
        self.ui.pointer_world = None;
        self.ui.scene_visible = true;
        if self.playing() {
            self.view3d(ui, full);
            return;
        }
        let look = crate::qt::p();
        let full = if look.clean { full.shrink(3.0) } else { full };
        ui.painter().rect_filled(
            full,
            0.0,
            if look.clean { look.backdrop } else { Color32::from_rgb(12, 13, 15) },
        );
        let gap = if look.clean { 3.0 } else { 2.0 };
        let (cx, cy) = (full.center().x, full.center().y);
        match self.ui.settings.layout {
            ViewLayout::Hammer => {
                let quads = [
                    Rect::from_min_max(full.min, pos2(cx - gap, cy - gap)),
                    Rect::from_min_max(pos2(cx + gap, full.min.y), pos2(full.max.x, cy - gap)),
                    Rect::from_min_max(pos2(full.min.x, cy + gap), pos2(cx - gap, full.max.y)),
                    Rect::from_min_max(pos2(cx + gap, cy + gap), full.max),
                ];
                self.view3d(ui, quads[0]);
                for v in 0..3 {
                    self.view2d(ui, quads[v + 1], v);
                }
            }
            ViewLayout::Radiant => {
                // The Python editor: the 3D view beside the "2D Views" tabs
                // (Top, Side, Front; one shown), the properties under them
                // (3D : right column 1:1; 2D : properties 600:300).
                self.view3d(ui, Rect::from_min_max(full.min, pos2(cx - gap, full.max.y)));
                let right = Rect::from_min_max(pos2(cx + gap, full.min.y), full.max);
                let split = right.min.y + right.height() * 2.0 / 3.0;
                let strip = Rect::from_min_max(right.min, pos2(right.max.x, right.min.y + TAB_H));
                self.tab_strip(ui, strip);
                let view = Rect::from_min_max(
                    pos2(right.min.x, strip.max.y),
                    pos2(right.max.x, split - gap),
                );
                self.view2d(ui, view, TAB_VIEWS[self.ui.tab]);
                let props = Rect::from_min_max(pos2(right.min.x, split + gap), right.max);
                ui.painter()
                    .rect_filled(props, look.r_panel, ui.visuals().panel_fill);
                let playing = self.playing();
                let inset = if look.clean { 12.0 } else { 6.0 };
                ui.scope_builder(egui::UiBuilder::new().max_rect(props.shrink(inset)), |ui| {
                    ui.add_enabled_ui(!playing, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("props")
                            .show(ui, |ui| self.inspector(ui));
                    });
                });
            }
        }
    }

    /// The "2D Views" tab bar, styled as the Python editor's `right_tabs`
    /// (selected #F08000 with white text; others #2b2b2b with #ccc text;
    /// hover #5a7a82; 35px high, at least 150px wide).
    fn tab_strip(&mut self, ui: &mut egui::Ui, strip: Rect) {
        let look = crate::qt::p();
        let painter = ui.painter_at(strip);
        if look.clean {
            // Clean: rounded tabs on the view's card, one accent.
            let r = look.r_panel as u8;
            painter.rect_filled(strip, egui::CornerRadius { nw: r, ne: r, sw: 0, se: 0 }, look.window);
            let inner = strip.shrink2(vec2(6.0, 5.0));
            let w = (inner.width() - 12.0) / 3.0;
            for (t, label) in TAB_LABELS.iter().enumerate() {
                let r = Rect::from_min_size(pos2(inner.min.x + (w + 6.0) * t as f32, inner.min.y), vec2(w, inner.height()));
                let resp = ui.interact(r, ui.scope_id().with(("tab2d", t)), Sense::click());
                if resp.clicked() {
                    self.ui.tab = t;
                }
                let sel = t == self.ui.tab;
                let fill = if sel { look.accent } else if resp.hovered() { look.field_hover } else { look.field };
                painter.rect_filled(r, look.r_field, fill);
                let f = if sel { crate::qt::bold(ui) } else { crate::qt::font(ui) };
                painter.text(r.center(), egui::Align2::CENTER_CENTER, *label, f, if sel { Color32::WHITE } else { look.dim });
            }
            return;
        }
        painter.rect_filled(strip, 0.0, Color32::from_rgb(0x2b, 0x2b, 0x2b));
        let w = (strip.width() / 3.0).max(150.0);
        for (t, label) in TAB_LABELS.iter().enumerate() {
            let r = Rect::from_min_size(
                pos2(strip.min.x + w * t as f32, strip.min.y),
                vec2(w, TAB_H),
            );
            let resp = ui.interact(r, ui.scope_id().with(("tab2d", t)), Sense::click());
            if resp.clicked() {
                self.ui.tab = t;
            }
            let (bg, fg) = if t == self.ui.tab {
                (Color32::from_rgb(0xF0, 0x80, 0x00), Color32::WHITE)
            } else if resp.hovered() {
                (
                    Color32::from_rgb(0x5a, 0x7a, 0x82),
                    Color32::from_rgb(0xcc, 0xcc, 0xcc),
                )
            } else {
                (
                    Color32::from_rgb(0x2b, 0x2b, 0x2b),
                    Color32::from_rgb(0xcc, 0xcc, 0xcc),
                )
            };
            painter.rect_filled(r.shrink2(vec2(0.5, 0.0)), 0.0, bg);
            painter.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                *label,
                egui::FontId::proportional(14.0),
                fg,
            );
        }
    }

    /// Debug > Debug Tables: the dense tables the views draw from, and what
    /// the last frames re-derived, uploaded and re-rendered (all zero while
    /// nothing moves or changes).
    fn debug_tables(&mut self, ctx: &egui::Context) {
        if !self.ui.show_tables {
            return;
        }
        let mut open = true;
        egui::Window::new("Debug Tables")
            .open(&mut open)
            .default_width(420.0)
            .show(ctx, |ui| {
                egui::Grid::new("tables")
                    .striped(true)
                    .num_columns(4)
                    .show(ui, |ui| {
                        for h in ["table", "elements", "bytes", "retired"] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for (name, n, b, r) in self.scene.pools.stats() {
                            ui.monospace(name);
                            ui.monospace(n.to_string());
                            ui.monospace(b.to_string());
                            ui.monospace(r.to_string());
                            ui.end_row();
                        }
                    });
                ui.separator();
                egui::Grid::new("work").num_columns(2).show(ui, |ui| {
                    let rows = [
                        ("scene generation", self.scene.generation.to_string()),
                        (
                            "objects re-derived (last / total)",
                            format!("{} / {}", self.scene.rebuilt_last, self.scene.rebuilt_total),
                        ),
                        ("bytes uploaded (last frame)", self.ui.uploaded.to_string()),
                        (
                            "views rendered (last frame)",
                            self.ui.views_drawn.to_string(),
                        ),
                        ("outliner rebuilds", self.ui.outline.rebuilt.to_string()),
                        (
                            "bounds index refreshes (last / total)",
                            format!(
                                "{} / {}",
                                self.ed.bounds.refreshed_last, self.ed.bounds.refreshed_total
                            ),
                        ),
                        (
                            "undo / redo steps",
                            format!(
                                "{} / {}",
                                self.ed.history.undo_len(),
                                self.ed.history.redo_len()
                            ),
                        ),
                    ];
                    for (k, v) in rows {
                        ui.label(k);
                        ui.monospace(v);
                        ui.end_row();
                    }
                });
            });
        self.ui.show_tables = open;
    }

    /// File > Settings...: the View section (2D layout), saved to the
    /// project's settings.ini (`[View] layout_2d`).
    /// The layout changed (Settings > Editor > Layout): frame the views
    /// shown anew.
    pub(crate) fn layout_changed(&mut self) {
        self.ui.framed = [false; 3];
    }

    fn view3d(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let ppp = ui.ctx().pixels_per_point();
        let Some(g) = self.gfx.as_mut() else { return };
        let tex = g.view_texture(0, (rect.width() * ppp) as u32, (rect.height() * ppp) as u32);
        let painter = ui.painter_at(rect);
        let radius = egui::CornerRadius::same(crate::qt::p().r_panel as u8);
        crate::qt::paint_view(&painter, tex, rect, radius);
        let resp = ui.interact(rect, ui.scope_id().with("view3d"), Sense::click_and_drag());
        let playing = self.playing();
        let label = if playing {
            "Play  (click to look · Esc frees the mouse · F5 stops)"
        } else {
            "3D"
        };
        crate::qt::view_label(
            &painter,
            rect.min + vec2(8.0, 6.0),
            label,
            egui::FontId::proportional(13.0),
            Color32::from_gray(200),
        );
        if playing {
            if let Some(s) = &self.session {
                painter.text(
                    rect.left_bottom() + vec2(8.0, -8.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("health {:.0} · tick {}", s.player_health(), s.ticks),
                    egui::FontId::monospace(13.0),
                    Color32::from_gray(220),
                );
            }
            if resp.clicked() {
                self.want_grab = true;
            }
            return;
        }
        self.ui.flying = false;
        if resp.dragged_by(PointerButton::Secondary) {
            let d = resp.drag_delta();
            self.cam.yaw += d.x * 0.005;
            self.cam.pitch = (self.cam.pitch - d.y * 0.005).clamp(-1.55, 1.55);
            let (f, s, _) = self.cam.basis();
            let dt = self.ui.dt;
            let speed = self.fly_speed
                * if ui.input(|i| i.modifiers.shift) {
                    3.0
                } else {
                    1.0
                };
            let keys = ui
                .input(|i| [Key::W, Key::S, Key::A, Key::D, Key::E, Key::Q].map(|k| i.key_down(k)));
            let dirs = [
                f,
                f.map(|v| -v),
                s.map(|v| -v),
                s,
                [0.0, 1.0, 0.0],
                [0.0, -1.0, 0.0],
            ];
            for (down, d) in keys.iter().zip(dirs) {
                if *down {
                    for k in 0..3 {
                        self.cam.pos[k] += d[k] * speed * dt;
                    }
                    self.ui.flying = true;
                }
            }
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let f = self.cam.forward();
                for k in 0..3 {
                    self.cam.pos[k] += f[k] * scroll * self.fly_speed * 0.01;
                }
            }
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                let ndc = [
                    (p.x - rect.min.x) / rect.width() * 2.0 - 1.0,
                    1.0 - (p.y - rect.min.y) / rect.height() * 2.0,
                ];
                let d = self.cam.ray(ndc, rect.width() / rect.height());
                let o = self.cam.pos;
                let hit = self.ed.click_3d(
                    fio_math::DVec3::new(o[0] as f64, o[1] as f64, o[2] as f64),
                    fio_math::DVec3::new(d[0] as f64, d[1] as f64, d[2] as f64),
                );
                if let Some(h) = hit {
                    self.ui.status = format!("Selected {}", object_label(&self.ed, h));
                }
            }
        }
    }

    fn view2d(&mut self, ui: &mut egui::Ui, rect: Rect, idx: usize) {
        let kind = ViewKind::ALL[idx];
        let (i1, i2) = kind.axes();
        let c = [rect.center().x as f64, rect.center().y as f64];
        if !self.ui.framed[idx] {
            let (lo, hi) = self.scene.bounds;
            if lo[0] <= hi[0] {
                let (a, b) = ([lo[i1], lo[i2]], [hi[i1], hi[i2]]);
                self.ui.views[idx].frame(a, b, [rect.width() as f64, rect.height() as f64]);
            }
            self.ui.framed[idx] = true;
        }
        let resp = ui.interact(
            rect,
            ui.scope_id().with(("view2d", idx)),
            Sense::click_and_drag(),
        );
        let v = self.ui.views[idx];
        let to_s = |w: [f64; 2]| {
            let s = v.to_screen(c, w);
            pos2(s[0] as f32, s[1] as f32)
        };
        let to_w = |p: egui::Pos2| v.to_world(c, [p.x as f64, p.y as f64]);
        let painter = ui.painter_at(rect);

        // The scene is drawn on the GPU from the scene's 2D pools (re-drawn
        // only when this camera or the scene changes); here only the image
        // and the gesture overlay.
        if let Some(g) = self.gfx.as_mut() {
            let ppp = ui.ctx().pixels_per_point();
            let tex = g.view_texture(
                1 + idx,
                (rect.width() * ppp).round() as u32,
                (rect.height() * ppp).round() as u32,
            );
            // Clean: rounded below the tab strip (tabbed) or all round.
            let r = crate::qt::p().r_panel as u8;
            let radius = if self.ui.settings.layout == ViewLayout::Radiant {
                egui::CornerRadius { nw: 0, ne: 0, sw: r, se: r }
            } else {
                egui::CornerRadius::same(r)
            };
            crate::qt::paint_view(&painter, tex, rect, radius);
            let grid = self.ed.grid.size;
            // View2D.draw_grid: no grid when its lines would be under 4px apart.
            let grid = if self.ed.grid.visible && grid as f64 * v.zoom >= 4.0 {
                grid as f32
            } else {
                0.0
            };
            self.ui.jobs.push(ViewJob::D2 {
                slot: 1 + idx,
                pool: idx,
                u: View2DUniform {
                    center: [v.center[0] as f32, v.center[1] as f32],
                    zoom: (v.zoom * ppp as f64) as f32,
                    ysign: if kind.y_up() { -1.0 } else { 1.0 },
                    grid,
                    background: if crate::qt::p().clean { CLEAN_GRID[0] } else { GRID_BG },
                    minor: if crate::qt::p().clean { CLEAN_GRID[1] } else { GRID_MINOR },
                    major: if crate::qt::p().clean { CLEAN_GRID[2] } else { GRID_MAJOR },
                    origin: GRID_ORIGIN,
                },
            });
        }
        match self.ed.gesture() {
            Some(Gesture2D::Draw {
                view,
                start,
                current,
            }) if view == kind => {
                let gr = Rect::from_two_pos(to_s(start), to_s(current));
                painter.rect_filled(gr, 0.0, Color32::from_rgba_unmultiplied(80, 160, 255, 40));
                painter.rect_stroke(
                    gr,
                    0.0,
                    Stroke::new(1.5, Color32::from_rgb(80, 160, 255)),
                    StrokeKind::Middle,
                );
            }
            Some(Gesture2D::Marquee {
                view,
                start,
                current,
            }) if view == kind => {
                let gr = Rect::from_two_pos(to_s(start), to_s(current));
                painter.rect_filled(gr, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 12));
                painter.rect_stroke(
                    gr,
                    0.0,
                    Stroke::new(1.0, Color32::from_gray(220)),
                    StrokeKind::Middle,
                );
            }
            _ => {}
        }
        crate::qt::view_label(
            &painter,
            rect.min + vec2(8.0, 6.0),
            &format!("{}   grid {}", kind.label(), self.ed.grid.size),
            egui::FontId::proportional(13.0),
            Color32::from_gray(200),
        );

        // Input.
        let (ptr, pressed, released, down, m, scroll, sec_pressed) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
                i.modifiers,
                i.smooth_scroll_delta.y,
                i.pointer.secondary_pressed(),
            )
        });
        let mods = Mods {
            shift: m.shift,
            alt: m.alt,
        };
        let hovered = resp.hovered() || resp.contains_pointer();
        if hovered {
            self.ui.hovered_view = Some(idx);
            if let Some(p) = ptr {
                self.ui.pointer_world = Some((kind, to_w(p)));
                if scroll != 0.0 {
                    self.ui.views[idx].zoom_at(
                        c,
                        [p.x as f64, p.y as f64],
                        (scroll as f64 * 0.0015).exp(),
                    );
                }
                if sec_pressed {
                    self.ui.menu_at[idx] = self.ed.grid.snap2(to_w(p));
                }
            }
        }
        if resp.dragged_by(PointerButton::Middle) {
            let d = resp.drag_delta();
            self.ui.views[idx].pan_pixels([d.x as f64, d.y as f64]);
        }
        let zoom = self.ui.views[idx].zoom;
        if pressed && hovered && self.ui.pressing.is_none() {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()).or(ptr) {
                self.ed.press_2d(kind, self.ui.tool, to_w(p), mods, zoom);
                self.ui.pressing = Some(idx);
            }
        }
        if self.ui.pressing == Some(idx) {
            if let Some(p) = ptr {
                if down {
                    self.ed.move_2d(to_w(p));
                }
            }
            if released || !down {
                if self.ed.release_2d(mods, zoom) {
                    self.ui.status = self.ed.history.undo_label().unwrap_or("").to_string();
                }
                self.ui.pressing = None;
            }
        }
        let at = self.ui.menu_at[idx];
        resp.context_menu(|ui| {
            ui.label(format!("Add entity at {:.0}, {:.0}", at[0], at[1]));
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show(ui, |ui| {
                    for class in PLACEABLE {
                        if ui.button(*class).clicked() {
                            self.ui.status = match self.ed.place_entity(class, kind, at) {
                                Ok(_) => format!("Placed {class}"),
                                Err(e) => format!("Place {class} failed: {e:?}"),
                            };
                            ui.close();
                        }
                    }
                });
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let mut close = false;
        let mut open: Option<std::path::PathBuf> = None;
        let mut save_to: Option<String> = None;
        match &mut self.ui.dialog {
            Dialog::None => return,
            Dialog::Open { filter } => {
                egui::Window::new("Open map")
                    .collapsible(false)
                    .default_size([420.0, 480.0])
                    .show(ctx, |ui| {
                        ui.add(egui::TextEdit::singleline(filter).hint_text("Filter"));
                        let dir = self.root.join("maps");
                        let mut files: Vec<_> = std::fs::read_dir(&dir)
                            .map(|d| {
                                d.filter_map(|e| e.ok().map(|e| e.path()))
                                    .filter(|p| p.extension().is_some_and(|x| x == "json"))
                                    .collect()
                            })
                            .unwrap_or_default();
                        files.sort();
                        let f = filter.to_lowercase();
                        egui::ScrollArea::vertical()
                            .max_height(380.0)
                            .show(ui, |ui| {
                                for p in files {
                                    let name = p.file_name().unwrap().to_string_lossy().to_string();
                                    if !f.is_empty() && !name.to_lowercase().contains(&f) {
                                        continue;
                                    }
                                    if ui.button(&name).clicked() {
                                        open = Some(p);
                                    }
                                }
                            });
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
            }
            Dialog::SaveAs { path } => {
                egui::Window::new("Save map as")
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.add(egui::TextEdit::singleline(path).desired_width(380.0));
                        ui.horizontal(|ui| {
                            if ui.button("Save").clicked() {
                                save_to = Some(path.clone());
                            }
                            if ui.button("Cancel").clicked() {
                                close = true;
                            }
                        });
                    });
            }
        }
        if let Some(p) = open {
            self.open(&p);
            close = true;
        }
        if let Some(p) = save_to {
            self.ui.status = match self.ed.save_as(&p) {
                Ok(()) => format!("Saved {p}"),
                Err(e) => format!("Save failed: {e:?}"),
            };
            close = true;
        }
        if close {
            self.ui.dialog = Dialog::None;
        }
    }
}

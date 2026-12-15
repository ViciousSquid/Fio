//! The editor layout (egui, dark): menu bar, toolbar, outliner, inspector,
//! status bar, and a 2x2 view grid (3D, Top, Front, Side). Every scene
//! change goes through `fio_editor::Editor`, so undo/redo, selection and the
//! saved map follow the Python editor's rules (`fio-editor` tests).

use crate::gfx::{View2DUniform, ViewJob};
use crate::{new_context, start_camera, App};
use egui::{pos2, vec2, Color32, Key, Modifiers, PointerButton, Rect, Sense, Stroke, StrokeKind};
use fio_app::settings::{Settings, ViewLayout};
use fio_app::view2d::View2D;
use fio_editor::{Arrow, Editor, Gesture2D, Mods, Tool, ViewKind};
use fio_json::Value;
use fio_world::journal::{Cursor, Drained, STATE};
use fio_world::ObjectRef;

#[path = "dock_ui.rs"]
mod dock_ui;
#[path = "menus.rs"]
mod menus;
#[path = "toolbar.rs"]
mod toolbar;

pub(crate) enum Dialog {
    None,
    Open { filter: String },
    SaveAs { path: String },
    /// View > Reset Layout's question.
    ResetLayout,
    /// "You have unsaved changes." before New, Open or Exit.
    Unsaved(menus::Pending),
    /// Help > Keys.
    Keys,
    /// Help > About.
    About,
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
    /// Play: wall time of the last batch of ticks on the simulation thread.
    pub sim_ms: f64,
    /// What the last frame cost the render thread (recording, submission
    /// and the GPU wait), in ms.
    pub render_ms: f64,
    /// When F11 last switched the renderer.
    pub renderer_cycled: Option<std::time::Instant>,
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
    /// The dock windows (`fio_app::docks`), drawn by `dock_ui`.
    pub docks: fio_app::docks::Docks,
    title_drag: Option<dock_ui::TitleDrag>,
    /// The rect the docks were laid out in last frame.
    dock_full: Rect,
    /// Each 2D view's label, remade only when the grid size changes.
    labels: [(i64, String); 3],
    /// The Filter menu's groups (edit only; Play shows everything).
    pub view_filters: fio_app::filters::ViewFilters,
    /// The tool strip's icons, decoded once.
    icons: toolbar::Icons,
    /// The tool strip being moved by its grip.
    tool_drag: Option<toolbar::GripDrag>,
    /// The scene's `filtered_version` the editor's pick set was copied at.
    pub filtered_seen: Option<u64>,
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
            sim_ms: 0.0,
            render_ms: 0.0,
            renderer_cycled: None,
            dt: 0.016,
            flying: false,
            scene_visible: true,
            pointer_world: None,
            jobs: Vec::new(),
            tab: 0,
            settings_win: None,
            show_tables: false,
            outline: Outline::default(),
            uploaded: 0,
            views_drawn: 0,
            docks: {
                let mut d = fio_app::docks::Docks::new(settings.layout);
                d.load_ini(&std::fs::read_to_string(&settings.path).unwrap_or_default());
                d
            },
            title_drag: None,
            dock_full: Rect::NOTHING,
            labels: Default::default(),
            view_filters: Default::default(),
            icons: Default::default(),
            tool_drag: None,
            filtered_seen: None,
            settings,
        }
    }
}

/// The 2D tab bar: height, labels, and the view each tab shows (indices
/// into `ViewKind::ALL`: Top, Front, Side).
const TAB_H: f32 = 35.0;
const TAB_LABELS: [&str; 3] = ["Top (XZ)", "Side (YZ)", "Front (XY)"];
const TAB_VIEWS: [usize; 3] = [0, 2, 1];

/// The 2D views' grid: the Python editor's steps (background, minor,
/// major; the origin lines green) on the editor's slate background.
const fn hex(r: u8, g: u8, b: u8) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}
const GRID_BG: [f32; 4] = hex(0x1b, 0x21, 0x2b);
const GRID_MINOR: [f32; 4] = hex(0x29, 0x31, 0x3e);
const GRID_MAJOR: [f32; 4] = hex(0x3a, 0x44, 0x55);
const GRID_ORIGIN: [f32; 4] = hex(0, 255, 0);

/// The Renderer box's tooltip (`editor/ui.py`).
const RENDERER_TIP: &str = "The renderer (also Settings > Display > Renderer). Classic is Fio's \
original renderer; HD_High is physically based (sun, sky, HDR);\n\
any other renderer added to Fio is listed here too.\n\
Changes at once; a renderer that cannot start or draw leaves the \
current one drawing.\nLow-power Mode always draws with Classic.\n\
F11 switches to the next one.";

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
        let screen = ui.ctx().content_rect();
        ui.ctx().layer_painter(egui::LayerId::background()).rect_filled(screen, 0.0, crate::qt::p().backdrop);
        let bar = |panel: egui::Panel| panel.frame(crate::qt::bar_frame());
        bar(egui::Panel::top("menu")).show(ui, |ui| self.menu_bar(ui));
        // Qt's order: the status bar spans the window; the tool strip runs
        // down the right between the menu and it.
        bar(egui::Panel::bottom("status")).show(ui, |ui| self.status_bar(ui));
        // The tool strip's toolbar areas (Python allows top, bottom, right).
        let area = ui.available_rect_before_wrap();
        self.tool_strip_panel(ui, fio_app::docks::ToolbarPlace::Top);
        self.tool_strip_panel(ui, fio_app::docks::ToolbarPlace::Bottom);
        self.tool_strip_panel(ui, fio_app::docks::ToolbarPlace::Right);
        egui::CentralPanel::no_frame().show(ui, |ui| self.dock_area(ui));
        self.tool_strip_floating(ui.ctx());
        self.tool_strip_drag(ui.ctx(), area);
        self.dialogs(ui.ctx());
        self.settings_window(ui.ctx());
        self.debug_tables(ui.ctx());
    }

    fn shortcuts(&mut self, ui: &mut egui::Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let cmd = Modifiers::COMMAND;
        // Cmd+Shift+Z redoes too (macOS's convention; Ctrl+Y is the menu's).
        if !self.playing() && ui.input_mut(|i| i.consume_key(cmd | Modifiers::SHIFT, Key::Z)) {
            self.redo();
        }
        self.menu_shortcuts(ui);
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        if k(Modifiers::NONE, Key::F5) {
            self.toggle_play();
        }
        // F11 (`key_cycle_renderer`, `cycle_renderer`): the next renderer,
        // in the editor and in Play; presses closer than half a second
        // apart are ignored.
        if k(Modifiers::NONE, Key::F11) {
            let now = std::time::Instant::now();
            if self.ui.renderer_cycled.is_none_or(|t| now.duration_since(t).as_secs_f64() >= 0.5) {
                self.ui.renderer_cycled = Some(now);
                let next = self.renderer.next();
                self.choose_renderer(next);
            }
        }
        if self.playing() {
            return;
        }
        if k(Modifiers::SHIFT, Key::Space) {
            self.clone_sel();
        }
        if k(Modifiers::NONE, Key::Delete) || k(Modifiers::NONE, Key::Backspace) {
            let n = self.ed.delete_selection();
            self.ui.status = format!("Deleted {n}");
        }
        if k(Modifiers::CTRL, Key::Tab) {
            // MainWindow.cycle_2d_view: the next 2D tab (Hammer: the next
            // 2D dock of the 2D area).
            match self.ui.settings.layout {
                ViewLayout::Radiant => self.ui.tab = (self.ui.tab + 1) % 3,
                ViewLayout::Hammer => self.ui.docks.cycle_2d(),
            }
        }
        if k(Modifiers::NONE, Key::P) {
            // The Properties dock's toggle action (shortcut P).
            let on = self.ui.docks.get(fio_app::docks::DockId::Properties).is_some_and(|d| d.visible);
            self.ui.docks.set_visible(fio_app::docks::DockId::Properties, !on);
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
        // The tool strip's shortcuts (Shift+S is the Surface Inspector's).
        if k(Modifiers::SHIFT, Key::A) {
            self.ui.tool = Tool::Select;
        }
        if k(Modifiers::SHIFT, Key::B) {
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
        self.sim_home();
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
            Ok(()) => {
                let p = self.ed.path.clone().unwrap();
                self.note_recent(&p);
                format!("Saved {}", p.display())
            }
            Err(e) => format!("Save failed: {e:?}"),
        };
    }

    fn open(&mut self, path: &std::path::Path) {
        self.sim_home();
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
                self.note_recent(path);
                self.ui.status = format!("Opened {}", path.display());
            }
            Err(e) => self.ui.status = format!("Open failed: {e:?}"),
        }
    }

    fn after_load(&mut self) {
        // The texture table (and the GPU layers it journals) outlives a map.
        let textures = self.scene.textures.take();
        self.scene = fio_app::scene::Scene::new();
        self.scene.textures = textures;
        self.ui.filtered_seen = None;
        self.sync_scene();
        let (cam, speed) = start_camera(&self.ed, &self.scene);
        self.cam = cam;
        self.fly_speed = speed;
        self.ui.framed = [false; 3];
        self.ui.insp = Inspector::default();
        self.ui.outline = Outline::default();
    }

    /// The status bar as Python's (`create_status_bar`): Grid Size (the
    /// world size), Cull Dist, Display, Cam and Renderer, then the message.
    /// The controls the native editor does not drive yet are shown disabled
    /// at Python's defaults; the frame counters are in Debug Tables.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let not_yet = "Not in the native editor yet";
            let spin = |ui: &mut egui::Ui, label: &str, v: i64, tip: &str| {
                ui.label(label);
                let mut v = v;
                ui.add_enabled(false, egui::DragValue::new(&mut v)).on_disabled_hover_text(format!("{tip}\n\n{not_yet}"));
                ui.add_space(8.0);
            };
            spin(ui, "Grid Size:", 1024, "The 2D views' world size");
            spin(ui, "Cull Dist:", 4096, "Maximum render distance");
            let combo = |ui: &mut egui::Ui, label: &str, id: &str, text: &str| {
                ui.label(label);
                ui.add_enabled_ui(false, |ui| {
                    egui::ComboBox::from_id_salt(id).selected_text(text).show_ui(ui, |_| {});
                })
                .response
                .on_disabled_hover_text(not_yet);
                ui.add_space(8.0);
            };
            combo(ui, "Display:", "bar-display", "Textured");
            combo(ui, "Cam:", "bar-cam", "First Person");
            // The renderer (`set_renderer_from_bar`): saved as `[Renderer]
            // renderer` and switched at once.
            ui.label("Renderer:");
            let now = self.renderer;
            let mut pick = now;
            egui::ComboBox::from_id_salt("bar-renderer")
                .selected_text(now.name())
                .show_ui(ui, |ui| {
                    for r in fio_app::renderers::RENDERERS {
                        ui.selectable_value(&mut pick, r, r.name());
                    }
                })
                .response
                .on_hover_text(RENDERER_TIP);
            if pick != now {
                self.choose_renderer(pick);
            }
            ui.add_space(8.0);
            ui.add_space(20.0);
            // The notification area: the rest of the bar, centred.
            ui.centered_and_justified(|ui| {
                ui.add(egui::Label::new(&self.ui.status).truncate());
            });
        });
    }

    /// Switch the 3D view to `r` now and save it as `[Renderer] renderer`
    /// (the bottom bar's box, F11; what Settings > Display shows).
    pub(crate) fn choose_renderer(&mut self, r: fio_app::renderers::Renderer) {
        self.set_renderer(r, None);
        match self.ui.settings.save_renderer(r) {
            Ok(()) => self.ui.status = format!("Renderer: {}", r.name()),
            Err(e) => self.ui.status = format!("Renderer setting not saved: {e}"),
        }
    }

    fn outliner(&mut self, ui: &mut egui::Ui) {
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
                    insp.fields.push((k.to_string(), t, was));
                }
            }
            Some(ObjectRef::Thing(h)) => {
                let r = self.ed.world.things.row(h).unwrap();
                let p = self.ed.world.things.pos[r];
                insp.pos = [p.x, p.y, p.z];
                for (k, v) in self.ed.world.things.props[r].iter() {
                    // The id is shown (read-only) under the name, as Python's
                    // ID field: I/O connections and BigWorld hold it, so it
                    // is never edited by hand.
                    if k == "type" || k == "id" {
                        continue;
                    }
                    let (t, was) = text_of(v);
                    insp.fields.push((k.to_string(), t, was));
                }
            }
            None => {}
        }
        self.ui.insp = insp;
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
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

    /// The "2D Views" tab bar (the Python editor's `right_tabs`: Top, Side,
    /// Front; 35 px high): tabs on the view's card, the current one the
    /// accent with white bold text.
    fn tab_strip(&mut self, ui: &mut egui::Ui, strip: Rect) {
        let look = crate::qt::p();
        let painter = ui.painter_at(strip);
        // Tabs on the view's card, one accent.
        painter.rect_filled(strip, 0.0, look.window);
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
            painter.rect_filled(r, 0.0, fill);
            let f = if sel { crate::qt::bold(ui) } else { crate::qt::font(ui) };
            painter.text(r.center(), egui::Align2::CENTER_CENTER, *label, f, if sel { Color32::WHITE } else { look.dim });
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
                        ("frame time (ms)", format!("{:.1}", self.ui.frame_ms)),
                        ("simulation (ms, own thread)", format!("{:.2}", self.ui.sim_ms)),
                        ("render (ms, own thread)", format!("{:.2}", self.ui.render_ms)),
                        ("scene generation", self.scene.generation.to_string()),
                        ("objects filtered out", self.scene.filtered.len().to_string()),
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
    /// The window's close button: as File > Exit (unsaved changes ask).
    pub(crate) fn request_close(&mut self) {
        if self.playing() {
            self.toggle_play();
        }
        self.guard_unsaved(menus::Pending::Exit);
    }

    pub(crate) fn layout_changed(&mut self) {
        self.ui.docks.set_layout(self.ui.settings.layout);
        self.ui.framed = [false; 3];
    }

    fn view3d(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let ppp = ui.ctx().pixels_per_point();
        let tex = self.view_texture(0, (rect.width() * ppp) as u32, (rect.height() * ppp) as u32);
        let painter = ui.painter_at(rect);
        crate::qt::paint_view(&painter, tex, rect);
        let resp = ui.interact(rect, ui.scope_id().with("view3d"), Sense::click_and_drag());
        let playing = self.playing();
        let label = if playing {
            "Play  (Esc: pause menu · F5 stops)"
        } else if self.looking() {
            "3D  (looking: WASD, Space, C · Shift runs · Z or Esc ends)"
        } else {
            "3D"
        };
        crate::qt::view_label(&painter, rect.min + vec2(8.0, 6.0), label, egui::FontId::proportional(13.0));
        if playing {
            if let Some((health, ticks)) = self.hud {
                painter.text(
                    rect.left_bottom() + vec2(8.0, -8.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("health {health:.0} · tick {ticks}"),
                    egui::FontId::monospace(13.0),
                    Color32::from_gray(220),
                );
            }
            if self.pause.is_none() && resp.clicked() {
                // The mouse was freed (focus went elsewhere): take it back.
                self.want_grab = true;
            }
            self.pause_overlay(ui, rect);
            return;
        }
        // A right drag in the view looks about while the button is held
        // (`_editor_right_mouse_held`); WASD, Space and C then move.
        if resp.drag_started_by(PointerButton::Secondary) && !self.rmb_look {
            self.rmb_look = true;
            self.sync_look();
        }
        self.ui.flying = self.looking();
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

    /// What the GPU draws a 2D view with: its camera at `ppp` physical
    /// pixels a point, and the grid.
    pub(crate) fn view2d_uniform(&self, kind: ViewKind, v: &View2D, ppp: f32) -> View2DUniform {
        let grid = self.ed.grid.size;
        // View2D.draw_grid: no grid when its lines would be under 4px apart.
        let grid = if self.ed.grid.visible && grid as f64 * v.zoom >= 4.0 {
            grid as f32
        } else {
            0.0
        };
        View2DUniform {
            center: [v.center[0] as f32, v.center[1] as f32],
            zoom: (v.zoom * ppp as f64) as f32,
            ysign: if kind.y_up() { -1.0 } else { 1.0 },
            grid,
            background: GRID_BG,
            minor: GRID_MINOR,
            major: GRID_MAJOR,
            origin: GRID_ORIGIN,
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
        {
            let ppp = ui.ctx().pixels_per_point();
            let tex = self.view_texture(
                1 + idx,
                (rect.width() * ppp).round() as u32,
                (rect.height() * ppp).round() as u32,
            );
            crate::qt::paint_view(&painter, tex, rect);
            let u = self.view2d_uniform(kind, &v, ppp);
            self.ui.jobs.push(ViewJob::D2 { slot: 1 + idx, pool: idx, u });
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
        let grid = self.ed.grid.size;
        let label = &mut self.ui.labels[idx];
        if label.0 != grid || label.1.is_empty() {
            *label = (grid, format!("{}   grid {}", kind.label(), grid));
        }
        crate::qt::view_label(&painter, rect.min + vec2(8.0, 6.0), &label.1, egui::FontId::proportional(13.0));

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
        // Python's empty-space menu (`View2D.contextMenuEvent`): the
        // standard Things, then Logic Entities, Nodes and Portal submenus;
        // Fio's orange strip along its top and green along every submenu's
        // (`CONTEXT_MENU_STYLE`). (label, class; None: not ported yet.)
        const THINGS: [(&str, Option<&str>); 11] = [
            ("Light", Some("Light")),
            ("Effect", Some("Effect")),
            ("PlayerStart", Some("PlayerStart")),
            ("Prop", Some("Prop")),
            ("Prop Physics", None),
            ("Monster", Some("Monster")),
            ("Speaker", Some("Speaker")),
            ("Spawner", Some("LogicSpawner")),
            ("LevelChanger", Some("LevelChanger")),
            ("Reflection Probe", Some("ReflectionProbe")),
            ("Shaker", Some("Shake")),
        ];
        const SUBMENUS: [(&str, &[(&str, Option<&str>)]); 3] = [
            (
                "Logic Entities",
                &[
                    ("LogicRelay", Some("LogicRelay")),
                    ("LogicTimer", Some("LogicTimer")),
                    ("LogicGate", Some("LogicGate")),
                    ("LogicCommand", Some("LogicCommand")),
                    ("State Store", Some("LogicState")),
                ],
            ),
            ("Nodes", &[("_Camera", Some("LogicCamera")), ("PathNode", Some("PathNode"))]),
            ("Portal", &[("Portal (single)", Some("Portal")), ("Portal Pair (linked)", None)]),
        ];
        let mut place: Option<&'static str> = None;
        let item = |ui: &mut egui::Ui, label: &str, class: Option<&'static str>, place: &mut Option<&'static str>| {
            if ui.add_enabled(class.is_some(), egui::Button::new(label)).clicked() {
                *place = class;
                ui.close();
            }
        };
        resp.context_menu(|ui| {
            for (label, class) in THINGS {
                item(ui, label, class, &mut place);
            }
            ui.separator();
            for (title, rows) in SUBMENUS {
                ui.menu_button(title, |ui| {
                    for (label, class) in rows.iter().copied() {
                        item(ui, label, class, &mut place);
                    }
                    crate::qt::menu_strip(ui, crate::qt::SUBMENU_STRIP);
                });
            }
            crate::qt::menu_strip(ui, crate::qt::MENU_STRIP);
        });
        if let Some(class) = place {
            self.ui.status = match self.ed.place_entity(class, kind, at) {
                Ok(_) => format!("Placed {class}"),
                Err(e) => format!("Place {class} failed: {e:?}"),
            };
        }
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
            Dialog::Unsaved(then) => {
                let then = then.clone();
                let mut choice = None;
                egui::Window::new("Unsaved Changes")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                    .show(ctx, |ui| {
                        ui.label(egui::RichText::new("You have unsaved changes.").strong());
                        ui.label("Do you want to save your changes?");
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("Save").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                                choice = Some(0);
                            }
                            if ui.button("Discard").clicked() {
                                choice = Some(1);
                            }
                            if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                                choice = Some(2);
                            }
                        });
                    });
                match choice {
                    Some(0) => {
                        self.ui.dialog = Dialog::None;
                        self.save();
                        // A map with no path asks where first (Save As);
                        // the pending action is dropped, as Python's
                        // cancelled file dialog does.
                        if !self.ed.is_modified() {
                            self.proceed(then);
                        }
                        return;
                    }
                    Some(1) => {
                        self.ui.dialog = Dialog::None;
                        self.proceed(then);
                        return;
                    }
                    Some(_) => close = true,
                    None => {}
                }
            }
            Dialog::Keys => {
                let mut open_ = true;
                egui::Window::new("Keys")
                    .open(&mut open_)
                    .collapsible(false)
                    .default_size([420.0, 480.0])
                    .show(ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            egui::Grid::new("keys").striped(true).num_columns(2).show(ui, |ui| {
                                for (label, key, _) in menus::bound() {
                                    ui.monospace(key);
                                    ui.label(label);
                                    ui.end_row();
                                }
                                for (key, what) in menus::OTHER_KEYS {
                                    ui.monospace(*key);
                                    ui.label(*what);
                                    ui.end_row();
                                }
                            });
                        });
                    });
                close = !open_;
            }
            Dialog::About => {
                let version = std::fs::read_to_string(self.root.join("editor/version.txt"))
                    .map(|v| v.trim().to_string())
                    .unwrap_or_else(|_| "Version not found".into());
                egui::Window::new("About Fio")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                    .show(ctx, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.heading("Fio");
                            ui.label(egui::RichText::new("Real-time world machine").strong().color(Color32::from_gray(0xcc)));
                            ui.label(&version);
                            ui.hyperlink_to("https://github.com/ViciousSquid/Fio", "https://github.com/ViciousSquid/Fio");
                            ui.hyperlink_to(egui::RichText::new("view the wiki").color(Color32::from_rgb(0xA7, 0xB4, 0x54)), "https://github.com/ViciousSquid/Fio/wiki");
                            ui.add_space(6.0);
                            if ui.button("OK").clicked() {
                                close = true;
                            }
                        });
                    });
            }
            Dialog::ResetLayout => {
                let mut reset = false;
                egui::Window::new("Reset Layout")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                    .show(ctx, |ui| {
                        ui.label("Reset dock and toolbar layout to the Fio default?");
                        ui.horizontal(|ui| {
                            reset = ui.button("Yes").clicked();
                            close = ui.button("No").clicked();
                        });
                    });
                if reset {
                    self.reset_layout();
                    close = true;
                }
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
                Ok(()) => {
                    self.note_recent(std::path::Path::new(&p));
                    format!("Saved {p}")
                }
                Err(e) => format!("Save failed: {e:?}"),
            };
            close = true;
        }
        if close {
            self.ui.dialog = Dialog::None;
        }
    }
}

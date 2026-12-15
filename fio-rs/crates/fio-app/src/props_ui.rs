//! The property editor's panel (`editor/property_editor.py`'s
//! `PropertyEditor`): the Properties tab of the Properties dock.
//!
//! A page is built from the object when it is selected or changes (its row
//! revision), not every frame; what a control does is sent as an editor
//! command, so it is undoable. The model is `fio_app::props`.
//!
//! The page as Python's: Name (purple), the ID button showing the UUID,
//! "Targeted by:" (green), then the tabs. A brush: General (Brush Type:
//! Shader, Lock, the six behaviours, which exclude each other as
//! `brush_kinds` says), then the tabs its kinds have. An entity: Properties
//! (its class's primary properties), Advanced, I/O.

use crate::App;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind};
use fio_app::props::{self, BrushTab, Row};
use fio_editor::Command;
use fio_json::{Map, Value};
use fio_logic::pystr::py_str;
use fio_world::ObjectRef;

const NAME_BORDER: Color32 = Color32::from_rgb(0x8B, 0x5A, 0xC2);
const NAME_FOCUS: Color32 = Color32::from_rgb(0xA8, 0x75, 0xD6);
const NAME_FILL: Color32 = Color32::from_rgb(0x3c, 0x3f, 0x41);
const UUID_FILL: Color32 = Color32::from_rgb(0x6C, 0x3B, 0xAA);
const TARGET_TEXT: Color32 = Color32::from_rgb(0x00, 0xFF, 0x00);
const TARGET_FILL: Color32 = Color32::from_rgb(0x1a, 0x3d, 0x1a);
const TARGET_BORDER: Color32 = Color32::from_rgb(0x00, 0xAA, 0x00);
const TAB_FILL: Color32 = Color32::from_rgb(0x42, 0x5f, 0x5d);
const TAB_HOVER: Color32 = Color32::from_rgb(0x5a, 0x7a, 0x82);
const TAB_BORDER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);
const GROUP_TITLE_FILL: Color32 = Color32::from_rgb(0x2b, 0x3d, 0x3b);
const BOX_OFF: Color32 = Color32::from_rgb(0x42, 0x5f, 0x5d);
const BOX_DISABLED: Color32 = Color32::from_rgb(0x2e, 0x38, 0x37);
const TEXT_DISABLED: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);

/// The page on show.
#[derive(Default)]
pub(crate) struct Page {
    target: Option<(ObjectRef, u32)>,
    name: String,
    uuid: String,
    show_id: bool,
    targeted: String,
    /// A brush's record as the page was built (the General tab reads it).
    brush: Option<Map>,
    curve: bool,
    /// The type token of an entity.
    kind: String,
    tabs: Vec<&'static str>,
    tab: &'static str,
    /// Rows by tab title (an entity's Properties / Advanced; a brush's kind
    /// tabs), and "Other Properties" under an entity's Properties.
    rows: Vec<(&'static str, Vec<Row>)>,
    other: Vec<Row>,
    other_open: bool,
    io: Vec<String>,
    /// The tab to show when the page is next built (a kind just made).
    next_tab: Option<&'static str>,
}

/// What the page's controls asked for this frame.
enum Edit {
    Prop(String, Value),
    Record(String, Map, Option<&'static str>),
    Refused(String),
}

impl App {
    /// The Properties tab.
    pub(crate) fn property_page(&mut self, ui: &mut egui::Ui) {
        let focus_free = ui.ctx().memory(|m| m.focused().is_none());
        self.refresh_page(focus_free);
        let Some((o, _)) = self.page.target else {
            ui.label(if self.ed.selection.is_empty() { "Nothing selected" } else { "?" });
            return;
        };
        let mut edits = Vec::new();
        self.page_header(ui, &mut edits);
        ui.add_space(4.0);
        self.page_tabs(ui);
        ui.add_space(6.0);
        let tab = self.page.tab;
        match (o, tab) {
            (ObjectRef::Brush(_), "General") => self.general_tab(ui, &mut edits),
            (_, "I/O") => {
                if self.page.io.is_empty() {
                    ui.label("No outputs");
                }
                for l in &self.page.io {
                    ui.label(egui::RichText::new(l).monospace());
                }
            }
            _ => {
                let mut rows = std::mem::take(&mut self.page.rows);
                if let Some((_, r)) = rows.iter_mut().find(|(t, _)| *t == tab) {
                    form(ui, ("rows", tab), r, &mut edits);
                }
                self.page.rows = rows;
                if tab == "Properties" && !self.page.other.is_empty() {
                    ui.add_space(8.0);
                    let n = self.page.other.len();
                    let open = self.page.other_open;
                    let head = format!("{} Other Properties ({n})", if open { "▼" } else { "▶" });
                    if ui.add(egui::Label::new(egui::RichText::new(head).color(ORANGE).strong()).sense(Sense::click())).clicked() {
                        self.page.other_open = !open;
                    }
                    if self.page.other_open {
                        let mut other = std::mem::take(&mut self.page.other);
                        form(ui, "other", &mut other, &mut edits);
                        self.page.other = other;
                    }
                }
            }
        }
        self.apply_edits(o, edits);
    }

    /// Build the page again when the primary object, or its row, changed
    /// (not while a field is being typed in, unless the object changed).
    fn refresh_page(&mut self, focus_free: bool) {
        let rev_of = |app: &App, o: ObjectRef| match o {
            ObjectRef::Brush(h) => app.ed.world.brushes.row(h).map(|r| app.ed.world.brushes.revision[r]),
            ObjectRef::Thing(h) => app.ed.world.things.row(h).map(|r| app.ed.world.things.revision[r]),
        };
        let target = self.ed.primary().and_then(|o| Some((o, rev_of(self, o)?)));
        let new_object = target.map(|t| t.0) != self.page.target.map(|t| t.0);
        if new_object && target.is_some() {
            // Python's panel fills an entity's defaults when it shows it.
            self.edit_now(Command::ShowInPanel);
        }
        if target == self.page.target || (!new_object && !focus_free) {
            return;
        }
        let target = target.and_then(|(o, _)| Some((o, rev_of(self, o)?)));
        let keep_tab = !new_object;
        let mut page = Page {
            target,
            show_id: self.page.show_id && keep_tab,
            other_open: self.page.other_open,
            ..Default::default()
        };
        let edits = self.edits_applied;
        match target {
            None => {}
            Some((o @ ObjectRef::Brush(h), _)) => {
                let w = &self.ed.world;
                let r = w.brushes.row(h).unwrap();
                let b = w.brushes.records[r].clone();
                page.name = b.get("name").map(py_str).unwrap_or_default();
                page.uuid = w.brushes.ids[r].to_string();
                page.curve = fio_geometry::patch::is_curve(&b);
                let tabs = props::brush_tabs(&b);
                page.tabs = tabs.iter().map(|t| t.title()).collect();
                for t in &tabs {
                    if !matches!(t, BrushTab::General | BrushTab::Io) {
                        page.rows.push((t.title(), props::brush_tab_rows(&b, *t)));
                    }
                }
                let conns = b.get("_io_connections").or_else(|| b.get("io_connections")).and_then(Value::as_array);
                page.io = connection_lines(conns.map(Vec::as_slice).unwrap_or(&[]));
                page.brush = Some(b);
                page.targeted = targeted_text(self.targets.sources(&self.ed.world, o, edits));
            }
            Some((o @ ObjectRef::Thing(h), _)) => {
                let w = &self.ed.world;
                let r = w.things.row(h).unwrap();
                let p = &w.things.props[r];
                let kind = w.things.kind[r].to_string();
                page.name = p.get("name").map(py_str).unwrap_or_default();
                page.uuid = w.things.ids[r].to_string();
                page.tabs.push("Properties");
                page.rows.push(("Properties", props::thing_rows(&kind, p, Some(props::primary_properties(&kind)))));
                if props::has_unported_groups(props::class_of(&kind)) || props::primary_properties(&kind).is_empty() {
                    page.other = props::other_rows(&kind, p);
                }
                let adv = props::advanced_properties(&kind);
                if !adv.is_empty() {
                    let rows = props::thing_rows(&kind, p, Some(adv));
                    if !rows.is_empty() {
                        page.tabs.push("Advanced");
                        page.rows.push(("Advanced", rows));
                    }
                }
                // `etype in IO_REGISTRY`.
                let etype = fio_logic::manager::entity_type_for_io(Some(fio_logic::manager::EntityKind::Thing), Some(p), None);
                if !etype.is_empty() && io_registry().is_registered_type(&etype) {
                    page.tabs.push("I/O");
                    page.io = connection_lines(&w.things.io[r]);
                }
                page.kind = kind;
                page.targeted = targeted_text(self.targets.sources(&self.ed.world, o, edits));
            }
        }
        page.tab = if keep_tab && page.tabs.contains(&self.page.tab) {
            self.page.tab
        } else {
            page.tabs.first().copied().unwrap_or("")
        };
        if let Some(t) = self.page.next_tab.take().filter(|t| page.tabs.contains(t)) {
            page.tab = t;
        }
        self.page = page;
    }

    /// Name, the ID button and the UUID it shows, "Targeted by:".
    fn page_header(&mut self, ui: &mut egui::Ui, edits: &mut Vec<Edit>) {
        let width = ui.available_width();
        let label_w = 86.0;
        ui.horizontal(|ui| {
            ui.add_sized(vec2(label_w, 26.0), egui::Label::new(egui::RichText::new("Name:").strong().color(Color32::from_gray(0xe0))));
            let id = ui.make_persistent_id("page-name");
            let focused = ui.memory(|m| m.has_focus(id));
            let field_w = (width - label_w - 32.0 - 16.0).max(60.0);
            let edit = egui::TextEdit::singleline(&mut self.page.name)
                .id(id)
                .hint_text("Enter name...")
                .text_color(Color32::WHITE)
                .background_color(if focused { Color32::from_rgb(0x7B, 0x4A, 0xB9) } else { NAME_FILL })
                .desired_width(field_w);
            let r = ui.add(edit);
            ui.painter().rect_stroke(r.rect, 0.0, Stroke::new(2.0, if focused { NAME_FOCUS } else { NAME_BORDER }), StrokeKind::Inside);
            if r.lost_focus() {
                edits.push(Edit::Prop("name".into(), Value::Str(self.page.name.clone())));
            }
            let (br, b) = ui.allocate_exact_size(vec2(32.0, r.rect.height()), Sense::click());
            let fill = if b.is_pointer_button_down_on() {
                Color32::from_rgb(0x5A, 0x2E, 0x96)
            } else if b.hovered() {
                Color32::from_rgb(0x7B, 0x4A, 0xB9)
            } else {
                NAME_FILL
            };
            ui.painter().rect_filled(br, 0.0, fill);
            ui.painter().rect_stroke(br, 0.0, Stroke::new(2.0, if b.hovered() { NAME_FOCUS } else { NAME_BORDER }), StrokeKind::Inside);
            ui.painter().text(br.center(), Align2::CENTER_CENTER, "ID", crate::qt::font(ui), Color32::WHITE);
            if b.on_hover_text("Show/hide UUID").clicked() {
                self.page.show_id = !self.page.show_id;
            }
        });
        if self.page.show_id {
            ui.horizontal(|ui| {
                ui.add_space(label_w + ui.spacing().item_spacing.x);
                let mut text = self.page.uuid.clone();
                let r = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .font(FontId::monospace(13.0))
                        .text_color(Color32::WHITE)
                        .background_color(UUID_FILL)
                        .margin(vec2(6.0, 6.0))
                        .desired_width((width - label_w - 12.0).max(60.0)),
                );
                ui.painter().rect_stroke(r.rect, 0.0, Stroke::new(2.0, NAME_BORDER), StrokeKind::Inside);
            });
        }
        if !self.page.targeted.is_empty() {
            ui.horizontal(|ui| {
                ui.add_sized(vec2(label_w, 22.0), egui::Label::new("Targeted by:"));
                let text = egui::RichText::new(&self.page.targeted).strong().color(TARGET_TEXT);
                egui::Frame::NONE
                    .fill(TARGET_FILL)
                    .stroke(Stroke::new(1.0, TARGET_BORDER))
                    .inner_margin(2.0)
                    .show(ui, |ui| {
                        ui.set_max_width((width - label_w - 16.0).max(60.0));
                        ui.add(egui::Label::new(text).wrap());
                    });
            });
        }
    }

    /// The page's tab bar (`_Style.TAB_BAR`).
    fn page_tabs(&mut self, ui: &mut egui::Ui) {
        let f = crate::qt::font(ui);
        let h = (f.size * 1.35 + 10.0).round();
        let avail = ui.available_width();
        let mut x = 0.0;
        let tabs = self.page.tabs.clone();
        let (strip, _) = ui.allocate_exact_size(vec2(avail, h), Sense::hover());
        for t in tabs {
            let w = crate::qt::text_width(ui, t, &f) + 20.0;
            let r = Rect::from_min_size(pos2(strip.min.x + x, strip.min.y), vec2(w, h));
            let resp = ui.interact(r, ui.make_persistent_id(("page-tab", t)), Sense::click());
            if resp.clicked() {
                self.page.tab = t;
            }
            let sel = self.page.tab == t;
            let fill = if sel { ORANGE } else if resp.hovered() { TAB_HOVER } else { TAB_FILL };
            ui.painter().rect_filled(r, 0.0, fill);
            ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, TAB_BORDER), StrokeKind::Inside);
            let colour = if sel { Color32::WHITE } else { Color32::from_gray(0xcc) };
            ui.painter().text(r.center(), Align2::CENTER_CENTER, t, f.clone(), colour);
            x += w;
        }
    }

    /// A brush's General tab: the Brush Type group (or a curve's own row).
    fn general_tab(&mut self, ui: &mut egui::Ui, edits: &mut Vec<Edit>) {
        let Some(b) = self.page.brush.clone() else { return };
        let locked = b.get("lock").is_some_and(Value::truthy);
        if self.page.curve {
            ui.horizontal(|ui| {
                let on = fio_geometry::patch::collides(&b);
                if check(ui, "Collision", on, true)
                    .on_hover_text(
                        "Whether the player, monsters, physics objects and shots collide with the curve: a rough mesh \
                         of its surface. Off: it is only seen.",
                    )
                    .clicked()
                {
                    edits.push(Edit::Record("Curve Collision".into(), props::set_curve_collision(&b, !on), None));
                }
                ui.add_space(28.0);
                if check(ui, "Lock", locked, true).on_hover_text("Prevent selection/editing").clicked() {
                    edits.push(Edit::Prop("lock".into(), Value::Bool(!locked)));
                }
            });
            return;
        }
        group(ui, "Brush Type", |ui| {
            ui.horizontal(|ui| {
                ui.label("Shader:");
                let current = props::shader_of(&b);
                let mut idx = props::SHADERS.iter().position(|s| *s == current).unwrap_or(0);
                let enabled = props::shader_enabled(&b);
                let (r, _) = ui.allocate_exact_size(vec2(130.0, 26.0), Sense::hover());
                let changed = ui
                    .add_enabled_ui(enabled, |ui| crate::qt::combo(ui, r, ui.make_persistent_id("shader"), &mut idx, &props::SHADERS))
                    .inner;
                if changed {
                    match props::set_shader(&b, props::SHADERS[idx]) {
                        Ok(rec) => {
                            let to = (idx > 0).then_some("Shader");
                            edits.push(Edit::Record(format!("Shader {}", props::SHADERS[idx]), rec, to));
                        }
                        Err(e) => edits.push(Edit::Refused(e)),
                    }
                }
                ui.add_space(12.0);
                if check(ui, "Lock", locked, true).on_hover_text("Prevent selection/editing").clicked() {
                    edits.push(Edit::Prop("lock".into(), Value::Bool(!locked)));
                }
            });
            section(ui, "Behaviours");
            egui::Grid::new("behaviours").num_columns(2).spacing(vec2(28.0, 6.0)).show(ui, |ui| {
                for (i, (key, label, tip)) in props::BEHAVIOURS.iter().enumerate() {
                    let on = props::behaviour_on(&b, key);
                    let enabled = props::behaviour_enabled(&b, key);
                    if check(ui, label, on, enabled).on_hover_text(*tip).clicked() && enabled {
                        match props::set_behaviour(&b, key, !on) {
                            Ok(rec) => {
                                let to = match (*key, !on) {
                                    ("is_trigger", true) => Some("Trigger"),
                                    ("is_mover", true) => Some("Mover"),
                                    ("is_door", true) => Some("Door"),
                                    ("is_physics", true) => Some("Physics"),
                                    ("is_gravity_volume", true) => Some("Gravity"),
                                    _ => None,
                                };
                                edits.push(Edit::Record(format!("Set {key}"), rec, to));
                            }
                            Err(e) => edits.push(Edit::Refused(e)),
                        }
                    }
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        });
    }

    /// Send the page's edits as editor commands: one per object reached
    /// (the primary, and the rest of the selection that has the key).
    fn apply_edits(&mut self, o: ObjectRef, edits: Vec<Edit>) {
        for e in edits {
            match e {
                Edit::Prop(key, value) => {
                    let mut targets = vec![o];
                    targets.extend(props::shared_targets(&self.ed.world, &self.ed.selection, o, &key));
                    for t in targets {
                        let unchanged = match t {
                            ObjectRef::Brush(h) => self.ed.world.brushes.row(h).map(|r| self.ed.world.brushes.records[r].get(&key) == Some(&value)),
                            ObjectRef::Thing(h) => self.ed.world.things.row(h).map(|r| self.ed.world.things.props[r].get(&key) == Some(&value)),
                        };
                        if unchanged != Some(false) {
                            continue;
                        }
                        let (key, value) = (key.clone(), value.clone());
                        self.cmds.push(match t {
                            ObjectRef::Brush(brush) => Command::SetBrushField { brush, key, value },
                            ObjectRef::Thing(thing) => Command::SetThingProperty { thing, key, value },
                        });
                    }
                }
                Edit::Record(label, record, to) => {
                    if let ObjectRef::Brush(brush) = o {
                        self.cmds.push(Command::SetBrushRecord { brush, label, record });
                        self.page.next_tab = to;
                    }
                }
                Edit::Refused(why) => {
                    self.ui.status = why.clone();
                    self.log("Error", why);
                }
            }
        }
    }
}

/// Python's `IO_REGISTRY` (the built-in types), built once.
fn io_registry() -> &'static fio_logic::registry::IoRegistry {
    static REG: std::sync::OnceLock<fio_logic::registry::IoRegistry> = std::sync::OnceLock::new();
    REG.get_or_init(fio_logic::registry::IoRegistry::with_defaults)
}

/// "name (label), ..." as the green label shows it.
fn targeted_text(sources: Vec<(String, String)>) -> String {
    sources.iter().map(|(n, t)| format!("{n} ({t})")).collect::<Vec<_>>().join(", ")
}

fn connection_lines(conns: &[Value]) -> Vec<String> {
    conns
        .iter()
        .map(|c| {
            let f = |k: &str| c.get(k).map(py_str).unwrap_or_default();
            let delay = c.get("delay").and_then(|d| match d {
                Value::Float(x) if *x > 0.0 => Some(format!("  (delay {x}s)")),
                Value::Int(x) if *x > 0 => Some(format!("  (delay {x}s)")),
                _ => None,
            });
            format!("{} → {}.{}{}", f("output"), f("target"), f("input"), delay.unwrap_or_default())
        })
        .collect()
}

/// Python's `_Style.CHECKBOX`: a 22 px square, orange when ticked; greyed
/// out when the brush's kind excludes it.
fn check(ui: &mut egui::Ui, label: &str, on: bool, enabled: bool) -> egui::Response {
    let f = crate::qt::font(ui);
    let tw = crate::qt::text_width(ui, label, &f);
    let (r, resp) = ui.allocate_exact_size(vec2(22.0 + 6.0 + tw, 24.0), if enabled { Sense::click() } else { Sense::hover() });
    let bx = Rect::from_min_size(pos2(r.min.x, r.center().y - 11.0), vec2(22.0, 22.0));
    let (fill, border, text) = if !enabled {
        (BOX_DISABLED, Color32::from_rgb(0x3a, 0x3a, 0x3a), TEXT_DISABLED)
    } else {
        (if on { ORANGE } else { BOX_OFF }, TAB_BORDER, Color32::from_gray(0xdd))
    };
    let p = ui.painter();
    p.rect_filled(bx, 0.0, fill);
    p.rect_stroke(bx, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
    if on {
        let c = bx.center();
        let pts = [c + vec2(-6.0, 0.0), c + vec2(-2.0, 5.0), c + vec2(7.0, -6.0)];
        p.line_segment([pts[0], pts[1]], Stroke::new(2.5, if enabled { Color32::WHITE } else { TEXT_DISABLED }));
        p.line_segment([pts[1], pts[2]], Stroke::new(2.5, if enabled { Color32::WHITE } else { TEXT_DISABLED }));
    }
    p.text(pos2(bx.max.x + 6.0, r.center().y), Align2::LEFT_CENTER, label, f, text);
    resp
}

/// `_Style.group_box('#F08000')`: an orange frame, its title on the line.
fn group(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(12.0);
    let out = egui::Frame::NONE
        .stroke(Stroke::new(1.0, ORANGE))
        .inner_margin(egui::Margin { left: 9, right: 9, top: 14, bottom: 9 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui)
        });
    let r = out.response.rect;
    let f = crate::qt::bold(ui);
    let tw = crate::qt::text_width(ui, title, &f);
    let t = Rect::from_min_size(pos2(r.min.x + 8.0, r.min.y - 8.0), vec2(tw + 8.0, 16.0));
    ui.painter().rect_filled(t, 0.0, GROUP_TITLE_FILL);
    ui.painter().text(t.center(), Align2::CENTER_CENTER, title, f, ORANGE);
}

/// `_Style.SECTION`: an orange bold heading over an orange rule.
fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    let r = ui.add(egui::Label::new(egui::RichText::new(text).strong().color(ORANGE)));
    let y = r.rect.max.y + 3.0;
    ui.painter().line_segment([pos2(r.rect.min.x, y), pos2(ui.max_rect().max.x, y)], Stroke::new(1.0, ORANGE));
    ui.add_space(6.0);
}

/// A `QFormLayout` of rows: label, control. Edits are pushed as they end
/// (a text field on losing focus; a number when its drag ends or it is typed).
fn form(ui: &mut egui::Ui, salt: impl std::hash::Hash + std::fmt::Debug, rows: &mut [Row], edits: &mut Vec<Edit>) {
    egui::Grid::new(salt).num_columns(2).spacing(vec2(8.0, 4.0)).show(ui, |ui| {
        for row in rows.iter_mut() {
            match row {
                Row::Angle { key, index } => {
                    ui.label("Angle:");
                    let (r, _) = ui.allocate_exact_size(vec2(110.0, 26.0), Sense::hover());
                    if crate::qt::combo(ui, r, ui.make_persistent_id(("angle", key.as_str())), index, &props::ANGLES) {
                        edits.push(Edit::Prop(key.clone(), Value::Float(*index as f64 * 45.0)));
                    }
                }
                Row::Check { key, label, on } => {
                    ui.label("");
                    if check(ui, label, *on, true).clicked() {
                        *on = !*on;
                        edits.push(Edit::Prop(key.clone(), Value::Bool(*on)));
                    }
                }
                Row::Int { key, label, value, min, max, step } => {
                    ui.label(format!("{label}:"));
                    let r = ui.add(egui::DragValue::new(value).range(*min..=*max).speed(*step as f64 * 0.25));
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        edits.push(Edit::Prop(key.clone(), Value::Int(*value)));
                    }
                }
                Row::Float { key, label, value, min, max, step, decimals } => {
                    ui.label(format!("{label}:"));
                    let r = ui.add(egui::DragValue::new(value).range(*min..=*max).speed(*step * 0.25).fixed_decimals(*decimals));
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        edits.push(Edit::Prop(key.clone(), Value::Float(*value)));
                    }
                }
                Row::Text { key, label, text } => {
                    ui.label(format!("{label}:"));
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width().max(120.0)));
                    if r.lost_focus() {
                        // As typed; a list keeps its shape (the panel's
                        // caller compares it before sending).
                        let v = match fio_json::parse_bytes(text.as_bytes()) {
                            Ok(v @ (Value::Array(_) | Value::Object(_))) => v,
                            _ => Value::Str(text.clone()),
                        };
                        edits.push(Edit::Prop(key.clone(), v));
                    }
                }
            }
            ui.end_row();
        }
    });
}

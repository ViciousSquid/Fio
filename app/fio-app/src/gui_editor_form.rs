//! The GUI Editor's Properties tab (`editor/gui_editor.py`'s
//! `_screen_properties`, `_element_properties`, `_element_rules` and
//! `_actions_box`): the selected element's fields, or the screen's.

use crate::gui_editor_ui::{painted, row, select_all, Act, Win};
use crate::props_ui::{check, group_in};
use crate::qt;
use egui::{pos2, vec2, Color32, Id, Rect, Sense};
use fio_editor::Command;
use fio_geometry::py::py_str;
use fio_json::{Map, Value};
use fio_logic::connection::OutputConnection;
use fio_sim::{gui, gui_edit};
use fio_world::{ObjectRef, World};

const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);
const LABEL: f32 = 122.0;
const ROW: f32 = 26.0;
const ALIGNS: [&str; 3] = ["left", "center", "right"];
const NAME: &str = "Edit GUI";

/// One change made in the form.
enum Set {
    Element(&'static str, Value),
    Screen(&'static str, Value),
    /// X, Y, W or H.
    Rect(usize, f64),
    MatchFace,
}

/// The form being laid out: where fields go and what they changed.
struct Form<'a> {
    ui: &'a mut egui::Ui,
    id: Id,
    out: &'a mut Vec<Set>,
}

fn s(v: impl Into<String>) -> Value {
    Value::Str(v.into())
}

fn text_of(m: &Map, key: &str) -> String {
    m.get(key)
        .filter(|v| !v.is_null())
        .map(py_str)
        .unwrap_or_default()
}

fn on(m: &Map, key: &str, default: bool) -> bool {
    m.get(key).map_or(default, Value::truthy)
}

fn num(m: &Map, key: &str, default: f64) -> f64 {
    gui::number(m.get(key), default, None, None)
}

impl Form<'_> {
    /// A row: its label, and the rectangle for its field.
    fn row(&mut self, label: &str, h: f32) -> Rect {
        let (r, _) = self
            .ui
            .allocate_exact_size(vec2(self.ui.available_width(), h), Sense::hover());
        let l = Rect::from_min_size(r.min, vec2(LABEL, ROW.min(h)));
        qt::label(self.ui, l, label, Color32::from_gray(0xdd));
        Rect::from_min_max(pos2(r.min.x + LABEL, r.min.y), r.max)
    }

    fn note(&mut self, text: &str) {
        self.ui
            .add(egui::Label::new(egui::RichText::new(text).color(qt::p().dim)).wrap());
    }

    /// A text field: what was typed, when it changed. While it has the
    /// keys it holds the text as typed (the map may hold it trimmed).
    fn text(
        &mut self,
        r: Rect,
        key: &str,
        held: &str,
        hint: &str,
        lines: bool,
    ) -> (egui::Response, Option<String>) {
        let id = self.id.with(key);
        let buf = id.with("typed");
        let typing = self.ui.memory(|m| m.has_focus(id));
        let mut t = self
            .ui
            .data(|d| d.get_temp::<String>(buf))
            .filter(|_| typing)
            .unwrap_or_else(|| held.to_string());
        let edit = if lines {
            egui::TextEdit::multiline(&mut t)
        } else {
            egui::TextEdit::singleline(&mut t)
        };
        let edit = edit
            .id(id)
            .hint_text(hint)
            .margin(vec2(6.0, 4.0))
            .desired_width(r.width());
        let resp = if lines {
            let mut inner = self
                .ui
                .new_child(egui::UiBuilder::new().id_salt(buf).max_rect(r));
            let rows = edit.desired_rows((r.height() / 18.0).floor().max(2.0) as usize);
            egui::ScrollArea::vertical()
                .id_salt(buf)
                .max_height(r.height())
                .show(&mut inner, |ui| ui.add(rows))
                .inner
        } else {
            self.ui.put(r, edit)
        };
        let changed = resp.changed().then(|| t.clone());
        if resp.has_focus() || resp.changed() {
            self.ui.data_mut(|d| d.insert_temp(buf, t));
        } else {
            self.ui.data_mut(|d| d.remove::<String>(buf));
        }
        (resp, changed)
    }

    /// A `QDoubleSpinBox`: takes what is typed while it is in range.
    fn number(
        &mut self,
        r: Rect,
        key: &str,
        v: f64,
        range: (f64, f64),
        decimals: usize,
        step: f64,
        arrows: bool,
    ) -> Option<f64> {
        let field = Rect::from_min_max(
            r.min,
            pos2(r.max.x - if arrows { 18.0 } else { 0.0 }, r.max.y),
        );
        let (_, typed) = self.text(field, key, &format!("{v:.decimals$}"), "", false);
        let fits = |v: &f64| (range.0..=range.1).contains(v);
        let whole = |v: f64| fio_geometry::py::py_round(v, decimals);
        let mut out = typed
            .and_then(|t| t.trim().parse::<f64>().ok())
            .filter(fits)
            .map(whole);
        if arrows {
            let x = field.max.x + 1.0;
            for up in [true, false] {
                let (y0, y1) = if up {
                    (r.min.y, r.center().y)
                } else {
                    (r.center().y, r.max.y)
                };
                let b = Rect::from_min_max(pos2(x, y0), pos2(r.max.x, y1));
                let resp = self.ui.interact(b, self.id.with((key, up)), Sense::click());
                let q = qt::p();
                self.ui.painter().rect_filled(
                    b,
                    0.0,
                    if resp.hovered() {
                        q.sub_button_hover
                    } else {
                        q.sub_button
                    },
                );
                qt::chevron(self.ui, b.center(), 9.0, up, q.dim);
                if resp.clicked() {
                    out = Some(whole(v + if up { step } else { -step }).clamp(range.0, range.1));
                }
            }
        }
        out
    }

    fn combo(&mut self, label: &str, options: &[&str], held: &str) -> Option<String> {
        let r = self.row(label, ROW);
        let mut i = options.iter().position(|o| *o == held).unwrap_or(0);
        qt::combo(self.ui, r, self.id.with(("combo", label)), &mut i, options)
            .then(|| options[i].to_string())
    }

    /// A combo that takes any text.
    fn open_combo(&mut self, label: &str, options: &[String], held: &str) -> Option<String> {
        let r = self.row(label, 28.0);
        let id = self.id.with(("open_combo", label));
        let buf = id.with("typed");
        let typing = self.ui.memory(|m| m.has_focus(id.with("edit")));
        let mut t = self
            .ui
            .data(|d| d.get_temp::<String>(buf))
            .filter(|_| typing)
            .unwrap_or_else(|| held.into());
        let before = t.clone();
        let mut inner = self
            .ui
            .new_child(egui::UiBuilder::new().id_salt(id).max_rect(r));
        crate::io_ui::editable_combo(&mut inner, id, &mut t, options, r.width(), false);
        self.ui.data_mut(|d| d.insert_temp(buf, t.clone()));
        (t != before).then_some(t)
    }

    fn check(&mut self, label: &str, held: bool) -> egui::Response {
        // Under the fields, or as far left as a long label needs.
        let w = 28.0 + qt::text_width(self.ui, label, &qt::font(self.ui));
        let left = LABEL.min(self.ui.available_width() - w).max(0.0);
        self.ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(left);
                check(ui, label, held, true)
            })
            .inner
    }

    fn colour(&mut self, label: &str, held: Option<&Value>, default: [u8; 3]) -> Option<Value> {
        let r = self.row(label, ROW);
        let mut c = gui::colour(held, default);
        let mut inner = self.ui.new_child(
            egui::UiBuilder::new()
                .id_salt((label, "colour"))
                .max_rect(r),
        );
        let tip = format!("{} {} {}", c[0], c[1], c[2]);
        let resp = qt::colour_button_high(&mut inner, &mut c, true, ROW - 2.0).on_hover_text(tip);
        resp.changed().then(|| gui_edit::rgb(c))
    }

    // -- fields that write the element or the screen ------------------------

    fn e_text(&mut self, label: &str, key: &'static str, e: &Map, hint: &str, trim: bool) {
        let r = self.row(label, ROW);
        if let Some(t) = self.text(r, key, &text_of(e, key), hint, false).1 {
            self.out
                .push(Set::Element(key, s(if trim { t.trim() } else { &t })));
        }
    }

    fn e_combo(&mut self, label: &str, key: &'static str, options: &[&str], held: &str) {
        if let Some(v) = self.combo(label, options, held) {
            self.out.push(Set::Element(key, s(v)));
        }
    }

    fn e_check(&mut self, label: &str, key: &'static str, held: bool) {
        if self.check(label, held).clicked() {
            self.out.push(Set::Element(key, Value::Bool(!held)));
        }
    }

    fn e_colour(&mut self, label: &str, key: &'static str, e: &Map, default: [u8; 3]) {
        if let Some(v) = self.colour(label, e.get(key), default) {
            self.out.push(Set::Element(key, v));
        }
    }

    fn e_int(&mut self, label: &str, key: &'static str, held: f64, range: (f64, f64)) {
        let r = self.row(label, ROW);
        if let Some(v) = self.number(r, key, held, range, 0, 1.0, true) {
            self.out.push(Set::Element(key, Value::Int(v as i64)));
        }
    }

    fn e_float(&mut self, label: &str, key: &'static str, held: f64, range: (f64, f64), step: f64) {
        let r = self.row(label, ROW);
        if let Some(v) = self.number(r, key, held, range, 1, step, true) {
            self.out.push(Set::Element(key, Value::Float(v)));
        }
    }

    fn s_combo(&mut self, label: &str, key: &'static str, options: &[&str], held: &str) {
        if let Some(v) = self.combo(label, options, held) {
            self.out.push(Set::Screen(key, s(v)));
        }
    }

    fn s_check(&mut self, label: &str, key: &'static str, held: bool) {
        if self.check(label, held).clicked() {
            self.out.push(Set::Screen(key, Value::Bool(!held)));
        }
    }

    fn s_colour(&mut self, label: &str, key: &'static str, l: &Map, default: [u8; 3]) {
        if let Some(v) = self.colour(label, l.get(key), default) {
            self.out.push(Set::Screen(key, v));
        }
    }

    fn s_int(&mut self, label: &str, key: &'static str, held: f64, range: (f64, f64)) {
        let r = self.row(label, ROW);
        if let Some(v) = self.number(r, key, held, range, 0, 1.0, true) {
            self.out.push(Set::Screen(key, Value::Int(v as i64)));
        }
    }
}

/// A group box of the form.
fn group(ui: &mut egui::Ui, id: Id, title: &str, out: &mut Vec<Set>, body: impl FnOnce(&mut Form)) {
    group_in(ui, title, ORANGE, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        body(&mut Form { ui, id, out });
    });
}

/// `_texture_choices()`: the brush's own textures but tools/gui.
fn textures(w: &Win, world: &World) -> Vec<String> {
    let mut out = vec![String::new()];
    let ObjectRef::Brush(h) = w.object else {
        return out;
    };
    let Some(rec) = world.brushes.record(h) else {
        return out;
    };
    let planes = rec
        .get("geometry")
        .and_then(|g| g.get("planes"))
        .and_then(Value::as_array);
    let names: Vec<String> = match (planes, rec.get("textures").and_then(Value::as_object)) {
        (Some(p), _) => p
            .iter()
            .filter_map(|p| p.get("texture")?.as_str().map(str::to_string))
            .collect(),
        (None, Some(t)) => t
            .values()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    };
    for n in names {
        if !out.contains(&n) && !gui::is_gui_texture(&n) {
            out.push(n);
        }
    }
    out
}

/// `fonts`: `decal_text.font_names()`.
pub(crate) fn draw(ui: &mut egui::Ui, w: &mut Win, id: Id, world: &World, fonts: &[String], acts: &mut Vec<Act>) {
    let fonts: Vec<&str> = fonts.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    let element = w.design.element().cloned();
    // Another element's fields are other fields.
    let id = id.with(w.design.selected);
    egui::ScrollArea::vertical()
        .id_salt(("gui_props", w.design.selected))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Room for the scroll bar.
            ui.set_max_width(ui.available_width() - 10.0);
            ui.add_enabled_ui(w.trial.is_none(), |ui| match &element {
                None => screen(ui, w, id, world, &fonts, &mut out),
                Some(e) => {
                    element_fields(ui, w, id, world, &fonts, e, &mut out);
                    rules(ui, id, e, &mut out);
                    if matches!(gui::kind_of(e), "button" | "list") {
                        actions(ui, w, world, e, acts);
                    }
                }
            });
            ui.add_space(8.0);
        });
    for set in out {
        let changed = match set {
            Set::Element(key, v) => w.design.set(key, v),
            // Zoom or Requires key off is no key at all, as every map without it.
            Set::Screen(key @ (gui::ZOOM_KEY | gui::NEEDS_KEY | gui::KEY_NAME), Value::Null) => {
                w.design.layout.remove(key).is_some()
            }
            Set::Screen(key, v) => w.design.set_screen(key, v),
            Set::Rect(i, v) => {
                let Some(e) = w.design.element() else {
                    continue;
                };
                let (x, y, ew, eh) = gui::element_rect(e);
                let mut r = [x, y, ew, eh];
                r[i] = v;
                w.design.set_rect(r)
            }
            Set::MatchFace => w.frame.is_some_and(|(fw, fh)| w.design.match_face(fw, fh)),
        };
        if changed {
            acts.push(Act::Edit(NAME, true));
        }
    }
}

fn screen(ui: &mut egui::Ui, w: &Win, id: Id, world: &World, fonts: &[&str], out: &mut Vec<Set>) {
    let l = &w.design.layout;
    let textures = textures(w, world);
    let terminal = gui::is_terminal(l);
    let pages = gui::pages_of(l);
    group(ui, id, "Screen", out, |f| {
        let (cw, ch) = gui::canvas_size(l);
        for (label, i, v) in [("Width", 0, cw), ("Height", 1, ch)] {
            let r = f.row(label, ROW);
            if let Some(v) = f.number(r, label, v as f64, (16.0, 4096.0), 0, 1.0, true) {
                let mut size = [cw, ch];
                size[i] = v as i64;
                f.out.push(Set::Screen(
                    "size",
                    Value::Array(size.iter().map(|&v| Value::Int(v)).collect()),
                ));
            }
        }
        let r = f.row("", ROW);
        if qt::button(f.ui, r, id.with("match"), "Match the face's shape", false).clicked() {
            f.out.push(Set::MatchFace);
        }
        f.s_combo("Style", "style", &gui::STYLES, gui::style_of(l));
        let image = |f: &mut Form| {
            if let Some(t) = f.open_combo("Background image", &textures, &text_of(l, "background"))
            {
                f.out.push(Set::Screen("background", s(t.trim())));
            }
        };
        if terminal {
            let held = text_of(l, "phosphor").to_lowercase();
            f.s_combo("Phosphor", "phosphor", &gui_edit::PHOSPHORS, &held);
            f.s_int(
                "Columns",
                "columns",
                num(l, "columns", gui::DEFAULT_COLUMNS),
                (8.0, 200.0),
            );
            let font = Some(text_of(l, "terminal_font"))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "VT323".into());
            f.s_combo("Font", "terminal_font", fonts, &font);
            f.s_check(
                "Vintage bezel round the glass",
                "bezel",
                on(l, "bezel", true),
            );
            f.s_colour("Bezel colour", "bezel_colour", l, [40, 38, 35]);
        }
        if !pages.is_empty() {
            let names: Vec<&str> = pages.iter().map(String::as_str).collect();
            f.s_combo("Start page", "page", &names, &gui::current_page(l));
        }
        if terminal {
            f.note(
                "Terminal: one phosphor colour; an element's colour sets only how bright it is. \
                 Columns set the text size.",
            );
            image(f);
            return;
        }
        f.s_colour("Background", "background_colour", l, [22, 26, 32]);
        image(f);
        f.s_colour("Border", "border", l, [90, 160, 210]);
        f.s_int(
            "Border width",
            "border_width",
            num(l, "border_width", 0.0),
            (0.0, 64.0),
        );
        let turned = (num(l, "rotation", 0.0) as i64).to_string();
        if let Some(v) = f.combo("Rotation", &["0", "90", "180", "270"], &turned) {
            f.out
                .push(Set::Screen("rotation", Value::Int(v.parse().unwrap_or(0))));
        }
    });
    group(ui, id, "Use", out, |f| {
        f.s_check(
            "Show a cursor while aimed at",
            "cursor",
            on(l, "cursor", true),
        );
        // This port's own (see fio_app::gui_props).
        let zoom = gui::zoom_of(l);
        let resp = f
            .check("Zoom", zoom)
            .on_hover_text(fio_app::gui_props::ZOOM_TIP);
        if resp.clicked() {
            f.out.push(Set::Screen(
                gui::ZOOM_KEY,
                if zoom { Value::Null } else { Value::Bool(true) },
            ));
        }
        let needs = gui::key_needed(l);
        let resp = f
            .check("Requires key", needs.is_some())
            .on_hover_text(fio_app::gui_props::KEY_TIP);
        let keys: Vec<&str> = fio_app::forms::KEYS.iter().map(|k| k.0).collect();
        let lock = |out: &mut Vec<Set>, key: Option<&str>| {
            let on = key.map_or(Value::Null, |_| Value::Bool(true));
            let name = key.map_or(Value::Null, |k| Value::Str(k.into()));
            out.push(Set::Screen(gui::NEEDS_KEY, on));
            out.push(Set::Screen(gui::KEY_NAME, name));
        };
        if resp.clicked() {
            lock(f.out, needs.is_none().then_some(keys[0]));
        } else if let Some(name) = &needs {
            if let Some(v) = f.combo("Key", &keys, name) {
                lock(f.out, Some(&v));
            }
        }
    });
    group(ui, id, "Parameters: {param.name} in any text", out, |f| {
        f.note(
            "One per line, name=value. Copy this GUI to other faces and give each its own values.",
        );
        let (r, _) =
            f.ui.allocate_exact_size(vec2(f.ui.available_width(), 90.0), Sense::hover());
        if let Some(t) = f.text(r, "params", &gui_edit::params_text(l), "", true).1 {
            f.out.push(Set::Screen("params", gui_edit::params_from(&t)));
        }
    });
    group(ui, id, "I/O", out, |f| {
        // Every output of the object's GUIs, this one as it is now.
        let rec = match w.object {
            ObjectRef::Brush(h) => world.brushes.record(h),
            ObjectRef::Thing(h) => world.things.row(h).map(|r| &world.things.props[r]),
        };
        let shows = w.is_model() || rec.is_some_and(|r| painted(r, &w.face));
        let mut faces: Vec<&Map> = Vec::new();
        for (k, v) in rec.and_then(gui::layouts).into_iter().flat_map(Map::iter) {
            if k.as_str() == w.face {
                if shows {
                    faces.push(l);
                }
            } else if let Some(v) = v
                .as_object()
                .filter(|_| w.is_model() || rec.is_some_and(|r| painted(r, k)))
            {
                faces.push(v);
            }
        }
        let outputs = gui::outputs_of(&faces);
        let said = if outputs.is_empty() {
            "(add a button or a list; paint the face with tools/gui)".into()
        } else {
            outputs.join(", ")
        };
        f.ui.add(egui::Label::new(format!("Outputs: {said}")).wrap());
        let inputs: Vec<&str> = gui::GUI_INPUTS.iter().map(|i| i.0).collect();
        f.ui.add(egui::Label::new(format!("Inputs: {}", inputs.join(", "))).wrap());
    });
}

fn element_fields(
    ui: &mut egui::Ui,
    w: &mut Win,
    id: Id,
    world: &World,
    fonts: &[&str],
    e: &Map,
    out: &mut Vec<Set>,
) {
    let kind = gui::kind_of(e);
    let mut title: Vec<char> = kind.chars().collect();
    if let Some(c) = title.first_mut() {
        c.make_ascii_uppercase();
    }
    let title: String = title.into_iter().collect();
    let textures = textures(w, world);
    let terminal = gui::is_terminal(&w.design.layout);
    let pages = gui::pages_of(&w.design.layout);
    let focus = std::mem::take(&mut w.focus_text);
    group(ui, id, &title, out, |f| {
        f.e_text("Name", "name", e, "", true);
        let (x, y, ew, eh) = gui::element_rect(e);
        let held = [x, y, ew, eh];
        for (label, pair) in [("X  Y", [0, 1]), ("W  H", [2, 3])] {
            let r = f.row(label, ROW);
            for (n, i) in pair.into_iter().enumerate() {
                let c = Rect::from_min_size(r.min + vec2(n as f32 * 62.0, 0.0), vec2(56.0, ROW));
                let low = if i < 2 { -4096.0 } else { 1.0 };
                let key = ["x", "y", "w", "h"][i];
                if let Some(v) = f.number(c, key, held[i], (low, 8192.0), 0, 1.0, false) {
                    f.out.push(Set::Rect(i, v));
                }
            }
        }
        if !pages.is_empty() {
            let every = "(every page)";
            let names: Vec<&str> = std::iter::once(every)
                .chain(pages.iter().map(String::as_str))
                .collect();
            if let Some(v) = f.combo("Page", &names, &text_of(e, "page")) {
                f.out
                    .push(Set::Element("page", s(if v == every { "" } else { &v })));
            }
        }
        if matches!(kind, "text" | "button") {
            let r = f.row("Text", 64.0);
            let held = text_of(e, "text");
            let (resp, typed) = f.text(r, "text", &held, "", true);
            if focus {
                select_all(f.ui.ctx(), &resp, &held);
            }
            if let Some(t) = typed {
                f.out.push(Set::Element("text", s(t)));
            }
        }
        if kind == "list" {
            let r = f.row("Rows", 90.0);
            let items = match e.get("items") {
                Some(Value::Array(v)) => v.iter().map(py_str).collect::<Vec<_>>().join("\n"),
                _ => String::new(),
            };
            if let Some(t) = f.text(r, "items", &items, "", true).1 {
                f.out.push(Set::Element(
                    "items",
                    Value::Array(t.lines().map(s).collect()),
                ));
            }
            f.e_int(
                "Selected row",
                "selected",
                num(e, "selected", -1.0),
                (-1.0, 999.0),
            );
            let held = on(e, "row_outputs", false);
            let tip = format!(
                "Each row also fires an output of its own, as well as {}, so each row can be wired to do \
                 something different.",
                gui::list_output(&gui::name_of(e))
            );
            if f.check("Output per row", held).on_hover_text(tip).clicked() {
                f.out.push(Set::Element("row_outputs", Value::Bool(!held)));
            }
        }
        if kind == "flapboard" {
            let r = f.row("Board text", 110.0);
            let (resp, typed) =
                f.text(r, "board", &text_of(e, "text").replace('|', "\n"), "", true);
            resp.on_hover_text(format!(
                "One line a row. In play, SetGuiText \"<name>,<text>\" changes it (rows split by |): every cell \
                 turns round its drum to its new letter. Shows: {}",
                gui_edit::drum()
            ));
            if let Some(t) = typed {
                f.out.push(Set::Element(
                    "text",
                    s(t.lines().collect::<Vec<_>>().join("|")),
                ));
            }
            f.e_int("Rows", "rows", num(e, "rows", 6.0), (1.0, 32.0));
            f.e_int("Columns", "cols", num(e, "cols", 24.0), (1.0, 96.0));
            f.e_combo("Align", "align", &ALIGNS, &or(e, "align", "left"));
            f.e_float(
                "Flaps a second",
                "flip_rate",
                num(e, "flip_rate", 10.0),
                (2.0, 60.0),
                0.5,
            );
            f.e_colour("Flaps", "flap_colour", e, [26, 26, 28]);
            f.e_colour("Letters", "ink", e, [238, 238, 232]);
            f.e_colour("Case", "housing", e, [10, 10, 11]);
            f.e_check("Clatter as it turns", "sound", on(e, "sound", true));
        }
        if kind == gui::BAR {
            f.e_text("Value", "text", e, "{player.health}", true);
            f.e_text("Full at", "full", e, "100", true);
            f.note("{player.health}, {store.key} of a LogicState, or a number. SetGuiText <name>,<number> sets it from a wire.");
            f.e_combo("Fills to the", "way", &gui_edit::BAR_WAYS, &or(e, "way", "right"));
            f.e_int("Parts (0: smooth)", "parts", num(e, "parts", 0.0), (0.0, 100.0));
            f.e_int("Low at (percent)", "low", num(e, "low", 0.0), (0.0, 100.0));
            let held = on(e, gui::DRAGGED, false);
            if f.check("The player drags it", held).on_hover_text(DRAG_TIP).clicked() {
                f.out.push(Set::Element(gui::DRAGGED, Value::Bool(!held)));
            }
            if held {
                f.e_text("Player's option", gui::OPTION, e, "", false);
                f.e_float("In steps of", gui::STEP, num(e, gui::STEP, 1.0), (0.0, 1e6), 1.0);
                f.note(&format!("Fires {} with its value as it moves. Value is where it starts. With sound or music as the player's option it sets that volume instead: give it {{options.music}} as its value.", gui::slider_output(&gui::name_of(e))));
            }
            if terminal {
                f.e_colour("Brightness", "colour", e, [90, 200, 90]);
            } else {
                f.e_colour("Bar", "colour", e, [90, 200, 90]);
                f.e_colour("Bar when low", "low_colour", e, [220, 60, 50]);
                f.e_colour("Behind it", "fill", e, [30, 36, 44]);
                f.e_colour("Border", "border", e, [150, 200, 240]);
            }
        }
        if terminal && matches!(kind, "text" | "button" | "list") {
            f.e_colour("Brightness", "colour", e, [235, 240, 245]);
            if kind != "list" {
                f.e_combo(
                    "Align",
                    "align",
                    &ALIGNS,
                    &or(e, "align", if kind == "text" { "left" } else { "center" }),
                );
            }
            if kind != "button" {
                f.e_check("Line box round it", "frame", on(e, "frame", false));
            }
            if kind == "text" {
                f.e_check(
                    "Inverse video (a lit bar)",
                    "inverse",
                    on(e, "inverse", false),
                );
                f.e_check("Double size", "large", on(e, "large", false));
            }
        }
        if kind == "button" {
            let names = [&[""], &fio_sim::character::CHARACTERS.map(|c| c.0)[..]].concat();
            let choices: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            if let Some(t) = f.open_combo("Shows character", &choices, &text_of(e, gui::CHARACTER)) {
                f.out.push(Set::Element(gui::CHARACTER, s(t.trim())));
            }
            if gui::character_of(e).is_some() {
                f.e_check("Chosen at the start", gui::CHOSEN, on(e, gui::CHOSEN, false));
                f.note("A picture to choose by; the chosen one walks. Pressing one takes it from the others on this page. More can follow a comma: Marine, No helmet, #c62828.");
            }
            let r = f.row("One of a group", 24.0);
            let (resp, typed) = f.text(r, gui::GROUP, &text_of(e, gui::GROUP), "", false);
            resp.on_hover_text(GROUP_TIP);
            if let Some(t) = typed {
                f.out.push(Set::Element(gui::GROUP, s(t.trim())));
            }
            if !text_of(e, gui::GROUP).trim().is_empty() {
                f.e_check("Chosen at the start", gui::CHOSEN, on(e, gui::CHOSEN, false));
                if !terminal {
                    f.e_colour("Fill when chosen", "chosen_fill", e, [70, 130, 190]);
                    f.e_colour("Text when chosen", "chosen_colour", e, [255; 3]);
                }
            }
            // A keypad key: types its value, clears, or enters the code
            // (the screen's parameter `code`).
            let plain = "(output only)";
            let action = text_of(e, "action").to_lowercase();
            let names: Vec<&str> = std::iter::once(plain)
                .chain(gui_edit::BUTTON_ACTIONS)
                .collect();
            if let Some(v) = f.combo("Action", &names, &action) {
                f.out
                    .push(Set::Element("action", s(if v == plain { "" } else { &v })));
            }
            f.e_text("Player's option", gui::OPTION, e, "", false);
            f.note("A setting the player's own press changes: renderer, resolution, fullscreen, shadows, sound or music, then less or more; or networking, host local, host internet or join; or pause, for Fio's pause menu. Example: music more. A text shows it: {options.music}.");
            if action == "type" {
                f.e_text("Value", "value", e, "", false);
            }
            if !pages.is_empty() {
                let none = "(stay)";
                let names: Vec<&str> = std::iter::once(none)
                    .chain(pages.iter().map(String::as_str))
                    .collect();
                if let Some(v) = f.combo("Go to page", &names, &text_of(e, "goto")) {
                    f.out
                        .push(Set::Element("goto", s(if v == none { "" } else { &v })));
                }
            }
        }
        if kind == "list" {
            f.note("A row \"text => Page\" opens that page when chosen.");
        }
        if terminal && kind != "image" {
            return;
        }
        if matches!(kind, "text" | "button" | "list") {
            f.e_combo("Font", "font", fonts, &or(e, "font", "Fio UI"));
            f.e_int("Size", "size", num(e, "size", 24.0), (4.0, 512.0));
            f.e_colour("Colour", "colour", e, [235, 240, 245]);
        }
        if kind == "text" {
            f.e_combo("Align", "align", &ALIGNS, &or(e, "align", "center"));
            // A strip behind the text (a banner): its colour, or none.
            let strip = e
                .get("fill")
                .and_then(Value::as_array)
                .is_some_and(|v| v.len() >= 3);
            if f.check("Strip behind it", strip).clicked() {
                f.out.push(Set::Element(
                    "fill",
                    if strip {
                        Value::Null
                    } else {
                        gui_edit::rgb([0; 3])
                    },
                ));
            }
            if strip {
                f.e_colour("Strip", "fill", e, [0; 3]);
            }
        }
        if kind == "button" {
            f.e_combo(
                "Cut corner",
                "cut_corner",
                &gui::CUT_CORNERS,
                &or(e, "cut_corner", "none"),
            );
        }
        if matches!(kind, "button" | "list") {
            f.e_colour("Fill", "fill", e, [52, 86, 120]);
            f.e_colour("Border", "border", e, [150, 200, 240]);
        }
        if kind == "list" {
            f.e_colour("Selected fill", "highlight", e, [70, 130, 190]);
        }
        if kind == "image" {
            let mut choices: Vec<String> =
                gui_edit::SYMBOLS.iter().map(|s| s.to_string()).collect();
            choices.extend(textures[1..].iter().cloned());
            if let Some(t) = f.open_combo("Image", &choices, &text_of(e, "image")) {
                f.out.push(Set::Element("image", s(t.trim())));
            }
            if gui::is_dice(e) {
                f.e_text("Whose rolls", "of", e, "(the last of all)", true);
                f.e_check("Words", "words", on(e, "words", true));
                f.note("The name of a LogicDice: its dice fall here as it rolls. Empty: whoever rolled last.");
            } else {
                f.e_colour("Colour", "tint", e, [255; 3]);
                f.e_int(
                    "Repeat (symbols)",
                    "count",
                    num(e, "count", 1.0),
                    (1.0, 32.0),
                );
            }
        }
    });
}

const DRAG_TIP: &str = "On: the player sets this bar, by pressing on it or dragging along it, such as a volume or a number of \
    enemies. Off: it only shows a value, such as health.";
const GROUP_TIP: &str = "Buttons with the same word here are a choice: the one pressed last stays lit and the others go out. \
    Example: Easy, Normal and Hard, all with the group difficulty. Empty: a plain button.";

/// `element.get(key, default)`, the default for an empty text too.
fn or(e: &Map, key: &str, default: &str) -> String {
    Some(text_of(e, key))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| default.into())
}

/// `_element_rules`: When, and Animation.
fn rules(ui: &mut egui::Ui, id: Id, e: &Map, out: &mut Vec<Set>) {
    let used = matches!(gui::kind_of(e), "button" | "list");
    group(ui, id, "When", out, |f| {
        f.e_check("Visible", "visible", on(e, "visible", true));
        f.e_text(
            "Visible if",
            "visible_if",
            e,
            "e.g. lift.busy == true",
            true,
        );
        if used {
            f.e_check("Enabled", "enabled", on(e, "enabled", true));
            f.e_text(
                "Enabled if",
                "enabled_if",
                e,
                "e.g. lift.busy == false",
                true,
            );
        }
        f.note(
            "Conditions read LogicState: store.key, !store.key, or store.key == value (also != > < >= <=). \
             {store.key} and {param.name} in text show values.",
        );
    });
    group(ui, id, "Animation", out, |f| {
        f.e_combo(
            "Animation",
            "animation",
            &gui_edit::ANIMATIONS,
            gui_edit::animation_of(e),
        );
        f.e_float(
            "Speed",
            "anim_speed",
            num(e, "anim_speed", 60.0),
            (0.0, 5000.0),
            1.0,
        );
        f.note("Scroll: GUI pixels a second. Blink: times a second.");
    });
}

/// `_actions_box`: the output the element fires, and what it is wired to.
fn actions(ui: &mut egui::Ui, w: &mut Win, world: &World, e: &Map, acts: &mut Vec<Act>) {
    let output = gui::element_output(e);
    let thing = if w.is_model() { "Prop" } else { "brush" };
    let rows = gui::row_outputs(e);
    let list = gui::kind_of(e) == "list";
    group_in(ui, "Actions", ORANGE, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let said = match (rows.is_empty(), list) {
            (false, _) => format!(
                "Fires {output} on the {thing} for any row (value: the row's text), and each row's own output as well:"
            ),
            (_, true) => format!("Fires {output} on the {thing} (value: the row's text)"),
            _ => format!("Fires {output} on the {thing}"),
        };
        ui.add(egui::Label::new(said).wrap());
        // With an output per row, choose which output's connections to show.
        let choices: Vec<&str> = std::iter::once(output.as_str())
            .chain(rows.iter().map(|r| r.1.as_str()))
            .collect();
        let mut at = choices.iter().position(|c| *c == w.output).unwrap_or(0);
        if !rows.is_empty() {
            let labels: Vec<String> = std::iter::once(format!("{output}  (any row)"))
                .chain(
                    rows.iter()
                        .map(|(_, name, text)| format!("{name}  (row \"{text}\")")),
                )
                .collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            qt::combo(
                ui,
                r,
                ui.make_persistent_id("gui_actions_output"),
                &mut at,
                &labels,
            );
        }
        if w.output != choices[at] {
            w.output = choices[at].to_string();
            w.connection = None;
        }
        // `get_connections(brush)` of that output, with where each is.
        let all = crate::io_ui::connections(world, w.object);
        let shown: Vec<(usize, OutputConnection)> = all
            .iter()
            .enumerate()
            .filter_map(|(i, v)| Some((i, OutputConnection::from_value(v).ok()?)))
            .filter(|(_, c)| c.output_name.to_lowercase() == w.output.to_lowercase())
            .collect();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 90.0), Sense::hover());
        ui.painter().rect_filled(r, 0.0, qt::p().field);
        let mut inner = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("gui_actions")
                .max_rect(r.shrink(2.0)),
        );
        egui::ScrollArea::vertical()
            .id_salt("gui_actions")
            .auto_shrink([false, false])
            .show(&mut inner, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (n, (_, c)) in shown.iter().enumerate() {
                    if row(ui, &connection_text(c), w.connection == Some(n)).clicked() {
                        w.connection = Some(n);
                    }
                }
            });
        ui.horizontal(|ui| {
            let button = |ui: &mut egui::Ui, text: &str| {
                let (r, _) = ui.allocate_exact_size(vec2(84.0, ROW), Sense::hover());
                qt::button(
                    ui,
                    r,
                    ui.make_persistent_id(("gui_actions", text)),
                    text,
                    false,
                )
                .clicked()
            };
            if button(ui, "Add...") {
                acts.push(Act::AddConnection(w.output.clone()));
            }
            if button(ui, "Remove") {
                if let Some((i, _)) = w.connection.take().and_then(|n| shown.get(n)) {
                    let mut left = all.clone();
                    left.remove(*i);
                    acts.push(Act::Run(Command::EditConnections {
                        object: w.object,
                        label: "Remove Output".into(),
                        connections: left,
                        name_target: None,
                    }));
                }
            }
        });
        if !w.is_model() {
            if let ObjectRef::Brush(h) = w.object {
                if world
                    .brushes
                    .record(h)
                    .is_some_and(|r| !painted(r, &w.face))
                {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("Paint this face with tools/gui to show the GUI and use its outputs.")
                                .color(qt::p().accent),
                        )
                        .wrap(),
                    );
                }
            }
        } else if w.frame.is_none() {
            let text = "The model has no tools/gui screen called this any more.";
            ui.add(egui::Label::new(egui::RichText::new(text).color(qt::p().accent)).wrap());
        }
    });
}

/// A connection's row in Actions.
fn connection_text(c: &OutputConnection) -> String {
    let mut t = format!("{}.{}", c.target_name, c.input_name);
    if !c.parameter.is_empty() {
        t += &format!(" ({})", c.parameter);
    }
    if c.delay != 0.0 {
        t += &format!("  after {}s", fio_sim::sky_cycle::py_g(c.delay));
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_reads_as_target_input_parameter_and_delay() {
        let mut c = OutputConnection::new("OnGo", "door1", "Open");
        assert_eq!(connection_text(&c), "door1.Open");
        c.parameter = "3".into();
        c.delay = 1.5;
        assert_eq!(connection_text(&c), "door1.Open (3)  after 1.5s");
    }
}

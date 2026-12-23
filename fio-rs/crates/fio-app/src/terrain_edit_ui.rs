//! The Terrain Editor (`editor/terrain_editor.py`), as a window like
//! Visgroups & Cordon: the terrain it edits, a menu of what is used rarely,
//! and four tabs (Shape, Look, Grass, Place) where Python has seven (owner).
//! Their sections fold, and a setting shows only while it does something.
//! Sculpting and stamping are the 3D view's
//! (`terrain_brush.rs`), started here or from the terrain's row in the
//! Scene Hierarchy.
//!
//! The window shows the map's own record and holds nothing of it: a control
//! writes the record (`fio_sim::terrain::edit`) as an undo step, and the
//! view draws the World's terrain. A slider's drag, or a run of steps of
//! one box, is one step.

use std::hash::{DefaultHasher, Hash, Hasher};

use crate::qt::{self, ShowDialog};
use crate::App;
use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Stroke, StrokeKind, Ui};
use fio_app::console::ToastLevel;
use fio_editor::Command;
use fio_format::UuidSource;
use fio_json::{Map, Value};
use fio_sim::terrain::edit::{self, GrassEdit};
use fio_sim::terrain::encode_heightmap as encode;
use fio_sim::terrain::records;

const TABS: [&str; 4] = ["Shape", "Look", "Grass", "Place"];
const W: f32 = 545.0;
const TAB_H: f32 = 520.0;
const ROW_H: f32 = 28.0;
const LABEL_W: f32 = 122.0;
/// How far a section's rows stand in.
const INDENT: f32 = 14.0;
const SECTION: Color32 = Color32::from_rgb(0x2A, 0x31, 0x3E);
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);
pub(crate) const LOCKED: &str = "The terrain is locked. Unlock it to edit it.";

/// The terrain shown, read from its record once per change of it. The
/// strokes' data (megabytes) stays in the record.
pub(crate) struct Shown {
    /// The World's `terrain_stamp` and the terrain it is of.
    of: (u64, usize),
    rec: Map,
    look: Map,
    biome: Map,
    biome_key: Option<&'static str>,
    layers: [f64; 3],
    /// Every terrain's name, id and lock.
    pub(crate) names: Vec<(String, String, bool)>,
    heightmap: Option<[usize; 2]>,
}

/// A file dialog of the Terrain Editor's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ask {
    Heightmap,
    ExportHeightmap,
    ImportStamps,
    ExportStamps,
    Rename,
}

#[derive(Default)]
pub(crate) struct TerrainUi {
    pub open: bool,
    tab: usize,
    on_top: bool,
    /// The terrain edited (`state.active_terrain_index`).
    pub active: usize,
    /// It is the selection (`terrain_selected`).
    pub selected: bool,
    pub(crate) shown: Option<Shown>,
    /// Counts presses of the pointer: edits of one control within one are
    /// one gesture.
    presses: u64,
    /// The name of the image last loaded, and the blob it became.
    heightmap: Option<(u64, String)>,
    ask: Option<(Ask, String)>,
    pub brush: crate::terrain_brush::Brush,
    /// Vertex, Edge and Face modes on it.
    pub parts: crate::terrain_parts::Parts,
}

type Edits = Vec<(&'static str, u64, Box<dyn FnOnce(&mut Map)>)>;

fn sid(salt: impl Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(egui::IdSalt::new(("terrain-editor", salt)))
}

fn number(m: &Map, key: &str) -> f64 {
    m.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// A terrain's or a stamp's: in the form every UUID has (Python writes these
/// without dashes).
pub(crate) fn new_id() -> String {
    fio_format::OsUuids.uuid4()
}

fn flag(m: &Map, key: &str) -> bool {
    m.get(key).is_some_and(Value::truthy)
}

fn rgb(v: Option<&Value>) -> [f64; 3] {
    let a = v.and_then(Value::as_array);
    std::array::from_fn(|i| a.and_then(|a| a.get(i)?.as_f64()).unwrap_or(0.0))
}

fn color32(c: [f64; 3]) -> Color32 {
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

fn floats(c: [f64; 3]) -> Value {
    Value::Array(c.map(Value::Float).to_vec())
}

/// `v` with at most `decimals`, no more digits than it needs past one.
fn shown_number(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.parse::<f64>() == Ok(0.0) {
        return s.replace('-', "");
    }
    s
}

/// The rows of a tab. What a control does is put in `edits`.
struct Form<'a> {
    ui: &'a mut Ui,
    edits: &'a mut Edits,
    presses: u64,
    indent: f32,
}

impl Form<'_> {
    fn run(&self, id: &str) -> u64 {
        let mut h = DefaultHasher::new();
        (self.presses, id).hash(&mut h);
        h.finish() | 1
    }

    fn put(&mut self, label: &'static str, id: &str, f: impl FnOnce(&mut Map) + 'static) {
        let run = self.run(id);
        self.edits.push((label, run, Box::new(f)));
    }

    /// An appearance option.
    fn look(&mut self, key: &'static str, v: Value) {
        self.put("Terrain Appearance", key, move |r| {
            edit::set_appearance(r, vec![(key, v)])
        });
    }

    fn biome(&mut self, key: &'static str, v: Value) {
        self.put("Terrain Generation", key, move |r| {
            edit::set_biome_value(r, key, v)
        });
    }

    fn grass(&mut self, id: &str, e: GrassEdit) {
        self.put("Terrain Grass", id, move |r| edit::set_grass(r, e));
    }

    fn line(&mut self, h: f32) -> Rect {
        let w = self.ui.available_width();
        let mut r = self.ui.allocate_exact_size(vec2(w, h), Sense::hover()).0;
        r.min.x += self.indent;
        r
    }

    /// A section's bar. It folds; folded, it says what it holds. With a
    /// switch (`on`) it opens only while that is on. Whether its rows show,
    /// and the switch as just put.
    fn section(&mut self, title: &str, open: bool, says: &str, on: Option<bool>) -> (bool, Option<bool>) {
        self.indent = 0.0;
        self.ui.add_space(3.0);
        let r = self.line(28.0);
        let id = sid(("section", title));
        let mut open = self.ui.data(|d| d.get_temp(id)).unwrap_or(open);
        let was = open;
        let resp = self.ui.interact(r, id.with("bar"), Sense::click());
        if resp.clicked() && on != Some(false) {
            open = !open;
        }
        self.ui.painter().rect_filled(r, 0.0, if resp.hovered() { qt::p().field_hover } else { SECTION });
        let mut to = None;
        let mut right = r.max.x - 10.0;
        if let Some(was) = on {
            right -= 34.0;
            let mut now = was;
            switch(self.ui, pos2(right, r.center().y), id.with("switch"), &mut now);
            if now != was {
                open = now;
                to = Some(now);
            }
            right -= 10.0;
        }
        if open != was {
            self.ui.data_mut(|d| d.insert_temp(id, open));
        }
        let shown = open && on != Some(false);
        let p = self.ui.painter();
        let c = pos2(r.min.x + 13.0, r.center().y);
        let tri = if shown {
            [vec2(-5.0, -3.0), vec2(5.0, -3.0), vec2(0.0, 4.0)]
        } else {
            [vec2(-3.0, -5.0), vec2(4.0, 0.0), vec2(-3.0, 5.0)]
        };
        p.add(egui::Shape::convex_polygon(tri.map(|v| c + v).to_vec(), qt::p().dim, Stroke::NONE));
        p.text(pos2(r.min.x + 26.0, c.y), Align2::LEFT_CENTER, title, qt::bold(self.ui), Color32::WHITE);
        if !shown {
            p.text(pos2(right, c.y), Align2::RIGHT_CENTER, says, qt::font(self.ui), qt::p().dim);
        }
        self.ui.add_space(3.0);
        self.indent = if shown { INDENT } else { 0.0 };
        (shown, to)
    }

    /// The section's rows are done.
    fn end(&mut self) {
        self.indent = 0.0;
    }

    fn note(&mut self, text: &str) {
        let words = egui::Label::new(egui::RichText::new(text).italics().color(qt::p().dim)).wrap();
        let left = self.indent as i8 + 4;
        egui::Frame::NONE.inner_margin(egui::Margin { left, ..Default::default() }).show(self.ui, |ui| ui.add(words));
        self.ui.add_space(2.0);
    }

    /// A labelled row; where its control goes.
    fn row(&mut self, label: &str, tip: &str) -> Rect {
        let r = self.line(ROW_H);
        let l = Rect::from_min_size(r.min + vec2(4.0, 0.0), vec2(LABEL_W - self.indent - 6.0, ROW_H));
        qt::label(self.ui, l, label, qt::p().text);
        if !tip.is_empty() {
            self.ui
                .interact(l, sid(("tip", label, r.min.y as i64)), Sense::hover())
                .on_hover_text(tip);
        }
        Rect::from_min_max(
            pos2(r.min.x - self.indent + LABEL_W, r.min.y + 1.0),
            r.max - vec2(2.0, 1.0),
        )
    }

    /// A slider over `lo..=hi`, its value beside it as `text`.
    fn slide(
        &mut self,
        label: &str,
        id: &str,
        v: f64,
        [lo, hi, step]: [f64; 3],
        text: impl Fn(f64) -> String,
        tip: &str,
    ) -> Option<f64> {
        let r = self.row(label, tip);
        let s = Rect::from_min_max(r.min, pos2(r.max.x - 56.0, r.max.y));
        let out = slide(self.ui, s, sid(id), v, [lo, hi, step]);
        let l = Rect::from_min_max(pos2(s.max.x + 8.0, r.min.y), r.max);
        qt::label(self.ui, l, &text(out.unwrap_or(v)), qt::p().text);
        out
    }

    /// A slider with its number in a box beside it, to be typed too.
    fn both(&mut self, label: &str, id: &str, v: f64, range: [f64; 3], decimals: usize, tip: &str) -> Option<f64> {
        let r = self.row(label, tip);
        let s = Rect::from_min_max(r.min, pos2(r.max.x - 100.0, r.max.y));
        let slid = slide(self.ui, s, sid((id, "slider")), v, range);
        let b = Rect::from_min_max(pos2(r.max.x - 90.0, r.min.y), r.max);
        spin(self.ui, b, sid(id), slid.unwrap_or(v), range, decimals, "").or(slid)
    }

    /// Named numbers sharing a row; which one was changed, and to what.
    fn numbers(&mut self, label: &str, all: &[(&str, &str, f64, [f64; 3])], decimals: usize) -> Option<(usize, f64)> {
        let mut r = self.row(label, "");
        let mut hit = None;
        for (i, (name, id, v, range)) in all.iter().enumerate() {
            if !name.is_empty() {
                let w = qt::text_width(self.ui, name, &qt::font(self.ui)) + 8.0;
                let at = Rect::from_min_size(r.min, vec2(w, r.height()));
                qt::label(self.ui, at, name, qt::p().dim);
                r.min.x += w;
            }
            let b = Rect::from_min_size(r.min, vec2(92.0, r.height()));
            if let Some(v) = spin(self.ui, b, sid(id), *v, *range, decimals, "") {
                hit = Some((i, v));
            }
            r.min.x = b.max.x + 10.0;
        }
        hit
    }

    /// One of a few, side by side.
    fn choose(&mut self, label: &str, id: &str, chosen: Option<usize>, all: &[&str], tip: &str) -> Option<usize> {
        let r = self.row(label, tip);
        choose(self.ui, r, id, chosen, all, true)
    }

    /// A switch, with a word on what it does.
    fn toggle(&mut self, label: &str, id: &str, was: bool, says: &str, tip: &str) -> Option<bool> {
        let r = self.row(label, tip);
        let mut on = was;
        switch(self.ui, r.left_center(), sid(id), &mut on);
        let at = Rect::from_min_max(r.min + vec2(44.0, 0.0), r.max);
        qt::label(self.ui, at, says, qt::p().dim);
        (on != was).then_some(on)
    }

    /// A detail of the ground's look: its colour, and how much of it.
    fn amount(&mut self, look: &Map, label: &str, key: &'static str, colour: Option<&'static str>, tip: &str) {
        let r = self.row(label, tip);
        if let Some(k) = colour {
            if let Some(c) = swatch(self.ui, r, k, rgb(look.get(k)), 36.0) {
                self.look(k, floats(c));
            }
        }
        let s = Rect::from_min_max(pos2(r.min.x + 46.0, r.min.y), pos2(r.max.x - 48.0, r.max.y));
        let v = number(look, key);
        let to = slide(self.ui, s, sid(key), v, [0.0, 1.0, 0.01]);
        let now = to.unwrap_or(v);
        let text = if now > 0.0 { format!("{:.0}%", now * 100.0) } else { "off".into() };
        let at = Rect::from_min_max(pos2(s.max.x + 8.0, r.min.y), r.max);
        qt::label(self.ui, at, &text, if now > 0.0 { qt::p().text } else { qt::p().dim });
        if let Some(v) = to {
            self.look(key, Value::Float(v));
        }
    }

    fn percent(&mut self, label: &str, id: &str, v: f64, tip: &str) -> Option<f64> {
        let text = |v: f64| format!("{:.0}%", v * 100.0);
        self.slide(label, id, v, [0.0, 1.0, 0.01], text, tip)
    }

    fn look_percent(&mut self, look: &Map, label: &str, key: &'static str, tip: &str) {
        if let Some(v) = self.percent(label, key, number(look, key), tip) {
            self.look(key, Value::Float(v));
        }
    }

    fn look_spin(
        &mut self,
        look: &Map,
        label: &str,
        key: &'static str,
        range: [f64; 3],
        decimals: usize,
        tip: &str,
    ) {
        let v = number(look, key);
        if let Some(v) = self.both(label, key, v, range, decimals, tip) {
            let v = if decimals == 0 && matches!(key, "light_steps" | "dither_levels") {
                Value::Int(v as i64)
            } else {
                Value::Float(v)
            };
            self.look(key, v);
        }
    }

    fn combo(&mut self, label: &str, id: &str, was: usize, labels: &[&str]) -> Option<usize> {
        let r = self.row(label, "");
        let mut now = was;
        qt::combo(self.ui, r, sid(id), &mut now, labels);
        (now != was).then_some(now)
    }
}

/// A switch at the left of `at`: a pill, its knob at the right when on.
fn switch(ui: &mut Ui, at: egui::Pos2, id: Id, on: &mut bool) -> egui::Response {
    let q = qt::p();
    let r = Rect::from_center_size(at + vec2(17.0, 0.0), vec2(34.0, 18.0));
    let resp = ui.interact(r.expand(4.0), id, Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let fill = match (*on, resp.hovered()) {
        (true, false) => q.accent,
        (true, true) => q.accent_hover,
        (false, false) => q.off,
        (false, true) => q.off_hover,
    };
    let p = ui.painter();
    p.rect_filled(r, 9.0, fill);
    if !*on {
        p.rect_stroke(r, 9.0, Stroke::new(1.0, q.off_border), StrokeKind::Inside);
    }
    let x = if *on { r.max.x - 9.0 } else { r.min.x + 9.0 };
    p.circle_filled(pos2(x, r.center().y), 6.5, Color32::WHITE);
    resp
}

/// Buttons side by side, one of them the chosen; the one pressed.
fn choose(ui: &mut Ui, r: Rect, id: &str, chosen: Option<usize>, all: &[&str], on: bool) -> Option<usize> {
    let n = all.len() as f32;
    let w = (r.width() - 3.0 * (n - 1.0)) / n;
    let mut hit = None;
    for (i, text) in all.iter().enumerate() {
        let b = Rect::from_min_size(r.min + vec2(i as f32 * (w + 3.0), 0.0), vec2(w, r.height()));
        let sense = if on { Sense::click() } else { Sense::hover() };
        let resp = ui.interact(b, sid((id, i)), sense);
        let is = chosen == Some(i);
        let fill = match (is, on && resp.hovered()) {
            (true, _) => qt::SIDE_TAB_CHOSEN,
            (_, true) => qt::p().field_hover,
            _ => qt::p().field,
        };
        let font = if is { qt::bold(ui) } else { qt::font(ui) };
        let colour = if is { Color32::WHITE } else { qt::p().text };
        ui.painter().rect_filled(b, 0.0, fill);
        ui.painter().text(b.center(), Align2::CENTER_CENTER, *text, font, if on { colour } else { Color32::from_gray(0x77) });
        if resp.clicked() && !is {
            hit = Some(i);
        }
    }
    hit
}

/// Handles along `r`, each a share of its width, in order: the one dragged,
/// and where to. It stops at its neighbours. Of several in one place the
/// drag's own direction says which.
fn handles(ui: &mut Ui, r: Rect, id: Id, at: &[f64]) -> Option<(usize, f64)> {
    let resp = ui.interact(r.expand2(vec2(6.0, 4.0)), id, Sense::click_and_drag());
    let held = id.with("held");
    let (Some(p), Some(from)) = (resp.interact_pointer_pos(), ui.input(|i| i.pointer.press_origin())) else {
        ui.data_mut(|d| d.remove::<usize>(held));
        return None;
    };
    let which = ui.data(|d| d.get_temp::<usize>(held)).or_else(|| nearest(r, at, from.x, p.x))?;
    ui.data_mut(|d| d.insert_temp(held, which));
    let lo = if which == 0 { 0.0 } else { at[which - 1] };
    let hi = at.get(which + 1).copied().unwrap_or(1.0);
    let to = (f64::from((p.x - r.min.x) / r.width()) * 100.0).round() / 100.0;
    let to = to.clamp(lo, hi);
    ((to - at[which]).abs() > 0.005).then_some((which, to))
}

/// The handle a press at `from` takes, the pointer now at `now`; none while
/// that is still to be seen.
fn nearest(r: Rect, at: &[f64], from: f32, now: f32) -> Option<usize> {
    let away = |v: f64| (r.min.x + r.width() * v as f32 - from).abs();
    let least = at.iter().map(|v| away(*v)).fold(f32::INFINITY, f32::min);
    let first = at.iter().position(|v| away(*v) <= least + 0.5)?;
    let last = at.iter().rposition(|v| away(*v) <= least + 0.5)?;
    match now - from {
        _ if first == last => Some(first),
        d if d >= 2.0 => Some(last),
        d if d <= -2.0 => Some(first),
        _ => None,
    }
}

fn handle(ui: &Ui, x: f32, r: Rect) {
    let h = Rect::from_center_size(pos2(x, r.center().y), vec2(7.0, r.height() + 8.0));
    ui.painter().rect_filled(h, 0.0, Color32::WHITE);
    ui.painter().rect_stroke(h, 0.0, Stroke::new(1.0, Color32::from_gray(0x22)), StrokeKind::Outside);
}

/// Sand, grass, rock and snow, low to high, as one bar.
fn layer_bar(ui: &mut Ui, r: Rect, layers: [f64; 3]) -> Option<[f64; 3]> {
    let bar = Rect::from_min_max(r.min + vec2(4.0, 5.0), pos2(r.max.x - 6.0, r.min.y + 29.0));
    let to = handles(ui, bar, sid("layers"), &layers).map(|(k, v)| {
        let mut l = layers;
        l[k] = v;
        l
    });
    let l = to.unwrap_or(layers);
    let x = |v: f64| bar.min.x + bar.width() * v as f32;
    let kinds = [
        ("Sand", Color32::from_rgb(0xD9, 0xC5, 0x8C)),
        ("Grass", Color32::from_rgb(0x6F, 0x9A, 0x4A)),
        ("Rock", Color32::from_rgb(0x8B, 0x8D, 0x92)),
        ("Snow", Color32::from_rgb(0xEE, 0xF2, 0xF6)),
    ];
    let font = qt::font(ui);
    for (i, (name, colour)) in kinds.into_iter().enumerate() {
        let from = if i == 0 { 0.0 } else { l[i - 1] };
        let part = Rect::from_min_max(pos2(x(from), bar.min.y), pos2(x(l.get(i).copied().unwrap_or(1.0)), bar.max.y));
        ui.painter().rect_filled(part, 0.0, colour);
        if part.width() > qt::text_width(ui, name, &font) + 12.0 {
            ui.painter().text(part.center(), Align2::CENTER_CENTER, name, font.clone(), Color32::from_gray(0x16));
        }
    }
    // Their numbers under them, side by side where they would meet.
    let wide = 38.0;
    let mut at = l.map(x);
    at[1] = at[1].max(at[0] + wide);
    at[2] = at[2].max(at[1] + wide).min(bar.max.x - 12.0);
    at[1] = at[1].min(at[2] - wide);
    at[0] = at[0].min(at[1] - wide).max(bar.min.x + 8.0);
    for (v, at) in l.iter().zip(at) {
        handle(ui, x(*v), bar);
        let text = format!("{:.0}%", v * 100.0);
        ui.painter().text(pos2(at, bar.max.y + 13.0), Align2::CENTER_CENTER, text, font.clone(), qt::p().dim);
    }
    to
}

/// From here to there, on one groove.
fn between(ui: &mut Ui, r: Rect, id: Id, [lo, hi]: [f64; 2]) -> Option<[f64; 2]> {
    let groove = Rect::from_center_size(r.center(), vec2(r.width() - 12.0, 4.0));
    let to = handles(ui, Rect::from_center_size(r.center(), vec2(r.width() - 12.0, 14.0)), id, &[lo, hi])
        .map(|(k, v)| if k == 0 { [v, hi] } else { [lo, v] });
    let x = to.unwrap_or([lo, hi]).map(|v| groove.min.x + groove.width() * v as f32);
    ui.painter().rect_filled(groove, 0.0, qt::p().field);
    ui.painter().rect_filled(Rect::from_min_max(pos2(x[0], groove.min.y), pos2(x[1], groove.max.y)), 0.0, qt::p().accent);
    for x in x {
        ui.painter().rect_filled(Rect::from_center_size(pos2(x, r.center().y), vec2(12.0, 14.0)), 0.0, Color32::WHITE);
    }
    to
}

fn buttons(ui: &mut Ui, r: Rect, all: &[(&str, &str)], on: bool) -> Option<usize> {
    let n = all.len() as f32;
    let w = (r.width() - 6.0 * (n - 1.0)) / n;
    let mut hit = None;
    for (i, (text, tip)) in all.iter().enumerate() {
        let b = Rect::from_min_size(r.min + vec2(i as f32 * (w + 6.0), 0.0), vec2(w, r.height()));
        let id = sid(("button", *text));
        let resp = if on {
            qt::button(ui, b, id, text, false)
        } else {
            ui.painter().rect_filled(b, 0.0, qt::p().field);
            let gray = Color32::from_gray(0x77);
            ui.painter()
                .text(b.center(), Align2::CENTER_CENTER, *text, qt::font(ui), gray);
            ui.interact(b, id, Sense::hover())
        };
        let clicked = on && resp.clicked();
        if !tip.is_empty() {
            resp.on_hover_text(*tip);
        }
        if clicked {
            hit = Some(i);
        }
    }
    hit
}

/// A colour's button at the left of `r`, `w` wide: its picker.
fn swatch(ui: &mut Ui, r: Rect, id: &str, was: [f64; 3], w: f32) -> Option<[f64; 3]> {
    let c = color32(was);
    let mut now = [c.r(), c.g(), c.b()];
    let r = Rect::from_min_size(r.min, vec2(w, r.height()));
    // In a page of its own: the row it is on has its room already.
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(sid(("swatch", id))));
    ui.spacing_mut().interact_size = r.size();
    ui.put(r, |ui: &mut Ui| egui::color_picker::color_edit_button_srgb(ui, &mut now));
    (now != [c.r(), c.g(), c.b()]).then(|| now.map(|v| f64::from(v) / 255.0))
}

/// A `QDoubleSpinBox`.
fn spin(
    ui: &mut Ui,
    r: Rect,
    id: Id,
    v: f64,
    [lo, hi, step]: [f64; 3],
    decimals: usize,
    suffix: &str,
) -> Option<f64> {
    let q = qt::p();
    let hover = ui.rect_contains_pointer(r);
    let edit = id.with("edit");
    let focused = ui.memory(|m| m.has_focus(edit));
    ui.painter()
        .rect_filled(r, 0.0, if hover { q.field_hover } else { q.field });
    if focused {
        let line = Stroke::new(1.0, q.accent);
        ui.painter().rect_stroke(r, 0.0, line, StrokeKind::Inside);
    }
    let arrows = Rect::from_min_max(pos2(r.max.x - 19.0, r.min.y + 2.0), r.max - vec2(3.0, 2.0));
    let text_r = Rect::from_min_max(
        r.min + vec2(10.0, 2.0),
        pos2(arrows.min.x - 2.0, r.max.y - 2.0),
    );
    let buf = id.with("buf");
    let plain = format!("{}{suffix}", shown_number(v, decimals));
    let mut text = ui
        .data(|d| d.get_temp::<String>(buf))
        .unwrap_or_else(|| plain.clone());
    let te = egui::TextEdit::singleline(&mut text)
        .id(edit)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .text_color(q.text)
        .align(Align2::LEFT_CENTER)
        .desired_width(text_r.width());
    let resp = ui.put(text_r, te);
    let mut out = v;
    if resp.has_focus() {
        if resp.changed() {
            let typed = text.trim_end_matches(suffix.trim()).trim();
            if let Ok(n) = typed.parse::<f64>() {
                if (lo..=hi).contains(&n) {
                    out = n;
                }
            }
        }
        ui.data_mut(|d| d.insert_temp(buf, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(buf));
    }
    let round = |v: f64| {
        let k = 10f64.powi(decimals as i32);
        ((v * k).round() / k).clamp(lo, hi)
    };
    let mid = arrows.center().y;
    for (b, up) in [
        (
            Rect::from_min_max(arrows.min, pos2(arrows.max.x, mid)),
            true,
        ),
        (
            Rect::from_min_max(pos2(arrows.min.x, mid), arrows.max),
            false,
        ),
    ] {
        let br = ui.interact(b, id.with(up), Sense::click());
        let fill = if br.hovered() {
            q.sub_button_hover
        } else {
            q.sub_button
        };
        ui.painter().rect_filled(b, 0.0, fill);
        qt::chevron(ui, b.center(), 9.0, up, q.dim);
        if br.clicked() {
            out = round(v + if up { step } else { -step });
            ui.data_mut(|d| d.remove::<String>(buf));
        }
    }
    (out != v).then_some(out)
}

/// A `QSlider` over `lo..=hi` in steps.
pub(crate) fn slide(ui: &mut Ui, r: Rect, id: Id, v: f64, [lo, hi, step]: [f64; 3]) -> Option<f64> {
    let q = qt::p();
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let (x0, x1) = (r.min.x + 6.0, r.max.x - 6.0);
    let mut out = None;
    if let Some(p) = resp.interact_pointer_pos() {
        if resp.dragged() || resp.clicked() {
            let t = f64::from(((p.x - x0) / (x1 - x0)).clamp(0.0, 1.0));
            let n = ((lo + (hi - lo) * t) / step).round();
            // `0.07`, not `0.07000000000000001`.
            let to = (n * step * 1e9).round() / 1e9;
            // The handle that stands between two steps stays until moved.
            if (to - v).abs() > step * 0.5 {
                out = Some(to.clamp(lo, hi));
            }
        }
    }
    let t = ((out.unwrap_or(v) - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
    let (hx, cy) = (x0 + (x1 - x0) * t, r.center().y);
    let groove = Rect::from_min_max(pos2(r.min.x, cy - 2.0), pos2(r.max.x, cy + 2.0));
    let p = ui.painter();
    p.rect_filled(groove, 0.0, q.field);
    let done = Rect::from_min_max(groove.min, pos2(hx, groove.max.y));
    p.rect_filled(done, 0.0, q.accent);
    let w = if resp.hovered() || resp.dragged() {
        14.0
    } else {
        12.0
    };
    let handle = Rect::from_center_size(pos2(hx, cy), vec2(w, 14.0));
    p.rect_filled(handle, 0.0, Color32::WHITE);
    out
}

/// What an image is as a heightmap: Pillow's `convert('L')`, 0..1.
fn heights_of(image: image::DynamicImage) -> (usize, usize, Vec<f32>) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let gray = |l: u32| l as f32 / 255.0;
    let heights = if matches!(image.color(), image::ColorType::L16 | image::ColorType::La16) {
        // Every shade it has (Python keeps 256 of them).
        image.into_luma16().pixels().map(|p| p.0[0] as f32 / 65535.0).collect()
    } else if image.color().has_color() {
        let rgb = image.into_rgb8();
        let luma = |p: &image::Rgb<u8>| {
            let [r, g, b] = p.0.map(u32::from);
            gray((r * 19595 + g * 38470 + b * 7471 + 0x8000) >> 16)
        };
        rgb.pixels().map(luma).collect()
    } else {
        let gray8 = image.into_luma8();
        gray8.pixels().map(|p| gray(u32::from(p.0[0]))).collect()
    };
    (w, h, heights)
}

impl App {
    pub(crate) fn toggle_terrain_editor(&mut self) {
        if self.ui.terrain.open {
            self.ui.terrain.open = false;
        } else {
            self.open_terrain_editor();
        }
    }

    /// The Properties of the selected terrain (`populate_for_terrain`):
    /// its name, its lock and the way into its editor. Whether one is.
    pub(crate) fn terrain_page(&mut self, ui: &mut Ui) -> bool {
        if !self.ui.terrain.selected || self.playing() || !self.refresh_terrain_shown() {
            return false;
        }
        let Some(i) = self.active_terrain() else { return false };
        let Some((name, _, locked)) = self.ui.terrain.shown.as_ref().and_then(|s| s.names.get(i)).cloned() else {
            return false;
        };
        ui.label(egui::RichText::new(format!("Terrain: {name}")).strong().color(Color32::from_rgb(0x8F, 0xBC, 0x8F)));
        ui.add_space(8.0);
        let mut lock = locked;
        let tip = "Locked, the terrain is not picked by Shift+click in the 3D view and\n\
                   its editor does not open -- the same lock a brush has.\n\
                   Select it from the Scene Hierarchy to unlock it.";
        ui.checkbox(&mut lock, "Prevent selection/editing").on_hover_text(tip);
        if lock != locked {
            self.edit_terrain(i, if lock { "Lock Terrain" } else { "Unlock Terrain" }, 0, |r| {
                if lock {
                    r.insert("lock", Value::Bool(true));
                } else {
                    r.remove("lock");
                }
            });
            // An editor open on a terrain that may not be edited.
            self.ui.terrain.open &= !lock;
        }
        ui.add_space(8.0);
        let edit = ui.add_enabled_ui(!lock, |ui| crate::windows_ui::button(ui, "EDIT", true)).inner;
        if edit.on_hover_text("Open the Terrain Editor").clicked() && !lock {
            self.open_terrain_editor();
        }
        true
    }

    /// `open_terrain_editor`: a map without a terrain gets one.
    pub(crate) fn open_terrain_editor(&mut self) {
        if self.playing() {
            return;
        }
        self.sim_home();
        if records(&self.ed.world).is_empty() {
            let rec = edit::new_terrain(&new_id());
            self.add_terrain_record("Add Terrain", rec);
        }
        if self.terrain_locked() {
            return self.terrain_toast(ToastLevel::Error, LOCKED);
        }
        let text = self.ui.settings.read_text();
        let on_top = fio_app::settings::get_ini(&text, "TerrainEditor", "always_on_top");
        let on_top = on_top.and_then(|v| fio_app::settings::parse_bool(&v));
        let w = &mut self.ui.terrain;
        w.on_top = on_top.unwrap_or(false);
        w.open = true;
    }

    pub(crate) fn terrain_toast(&mut self, level: ToastLevel, text: &str) {
        self.ui.status = text.to_string();
        self.ui.console.toast(level, text, None);
    }

    /// The edited terrain's place in the map's list, if there is one.
    pub(crate) fn active_terrain(&self) -> Option<usize> {
        let n = records(&self.ed.world).len();
        (n > 0).then(|| self.ui.terrain.active.min(n - 1))
    }

    pub(crate) fn terrain_locked(&self) -> bool {
        let Some(i) = self.active_terrain() else {
            return false;
        };
        edit::is_locked(records(&self.ed.world)[i])
    }

    /// Make terrain `i` the one edited (`select_terrain`), and the
    /// selection: brushes and entities are let go.
    pub(crate) fn select_terrain(&mut self, i: usize) {
        if self.ui.terrain.active != i {
            self.leave_stroke();
            self.drop_parts();
            self.ui.terrain.brush.stamps.clear();
        }
        self.ui.terrain.active = i;
        self.ui.terrain.selected = true;
        self.edit(Command::Select(Vec::new()));
    }

    /// Change terrain `i`'s record as an undo step (`run`: a gesture's
    /// edits are one).
    pub(crate) fn edit_terrain(
        &mut self,
        i: usize,
        label: &str,
        run: u64,
        f: impl FnOnce(&mut Map),
    ) {
        self.sim_home();
        let Some(mut rec) = records(&self.ed.world).get(i).map(|r| (*r).clone()) else {
            return;
        };
        f(&mut rec);
        let values = edit::replaced(&self.ed.world, i, rec);
        self.edit_now(Command::SetLevel {
            label: label.into(),
            values,
            run,
        });
    }

    /// Add a terrain as one undo step, and edit it. Whether it was.
    pub(crate) fn add_terrain_record(&mut self, label: &str, rec: Map) -> bool {
        self.sim_home();
        match edit::added(&self.ed.world, rec) {
            Ok(list) => {
                let n = list.len();
                self.edit_now(Command::SetLevel {
                    label: label.into(),
                    values: edit::level_values(list),
                    run: 0,
                });
                self.select_terrain(n - 1);
                true
            }
            Err(e) => {
                self.terrain_toast(ToastLevel::Error, &e);
                false
            }
        }
    }

    /// `add_neighbour_terrain(side)`.
    pub(crate) fn add_terrain_beside(&mut self, i: usize, side: usize) {
        self.sim_home();
        let id = new_id();
        let rec = records(&self.ed.world)
            .get(i)
            .and_then(|r| edit::beside(r, side, &id));
        if let Some(rec) = rec {
            self.add_terrain_record("Add Terrain Beside", rec);
        }
    }

    /// One on top of it (`edit::on_top`).
    pub(crate) fn add_terrain_on_top(&mut self, i: usize) {
        self.sim_home();
        let id = new_id();
        let rec = records(&self.ed.world).get(i).and_then(|r| edit::on_top(r, &id));
        if let Some(rec) = rec {
            self.add_terrain_record("Add Terrain on Top", rec);
        }
    }

    /// `remove_terrain`: the others stay.
    pub(crate) fn remove_terrain(&mut self, i: usize) {
        self.sim_home();
        self.leave_stroke();
        let mut list: Vec<Map> = records(&self.ed.world).into_iter().cloned().collect();
        if i >= list.len() {
            return;
        }
        list.remove(i);
        let w = &mut self.ui.terrain;
        w.active = w.active.min(list.len().saturating_sub(1));
        if list.is_empty() {
            (w.open, w.selected) = (false, false);
            w.brush.on = false;
        }
        self.edit_now(Command::SetLevel {
            label: "Delete Terrain".into(),
            values: edit::level_values(list),
            run: 0,
        });
    }

    /// `convert_brush_to_terrain`: Convert To > Terrain, one undo step.
    pub(crate) fn convert_brush_to_terrain(&mut self, brush: fio_world::Handle) {
        self.sim_home();
        let w = &self.ed.world;
        let Some(row) = w.brushes.row(brush) else {
            return;
        };
        if flag(&w.brushes.records[row], "lock") {
            return self.terrain_toast(ToastLevel::Error, "Cannot convert a locked brush");
        }
        let (lo, hi) = fio_editor::pick::brush_bounds(&w.brushes.records[row]);
        let mut rec = edit::new_terrain(&new_id());
        let made = edit::fit_to_box(&mut rec, lo, hi).and_then(|size| {
            let t = fio_sim::terrain::Terrain::from_dict(&rec)?;
            let others = fio_sim::terrain::TerrainSet::shared(w);
            let others = others.map_or(Vec::new(), |s| s.terrains.clone());
            let [dx, dz] = edit::snap_offset(&t, &others);
            edit::set_value(&mut rec, "offset_x", Some(Value::Float(t.offset_x + dx)));
            edit::set_value(&mut rec, "offset_z", Some(Value::Float(t.offset_z + dz)));
            Some((size, t.chunk_size))
        });
        let Some((size, chunk)) = made else {
            return self.terrain_toast(ToastLevel::Error, "Could not make a terrain");
        };
        // Drawn over a terrain, it lies on top of it.
        let list = match edit::added(w, rec.clone()).or_else(|_| {
            edit::set_stacked(&mut rec, true);
            edit::added(w, rec)
        }) {
            Ok(list) => list,
            Err(e) => {
                self.terrain_toast(ToastLevel::Error, &e);
                return self.terrain_toast(ToastLevel::Error, "Could not make a terrain");
            }
        };
        let n = list.len();
        let label = "Convert to Terrain".to_string();
        self.edit_now(Command::Together {
            label: label.clone(),
            commands: vec![
                Command::RemoveObjects {
                    label: label.clone(),
                    objects: vec![fio_world::ObjectRef::Brush(brush)],
                },
                Command::SetLevel {
                    label,
                    values: edit::level_values(list),
                    run: 0,
                },
            ],
        });
        self.ui.terrain.active = n - 1;
        let text = format!(
            "Terrain {} x {} made from the brush (whole chunks of {chunk})",
            size[0], size[1]
        );
        self.terrain_toast(ToastLevel::Info, &text);
    }

    /// Read what the window shows, when the map's terrains have changed.
    pub(crate) fn refresh_terrain_shown(&mut self) -> bool {
        let Some(i) = self.active_terrain() else {
            self.ui.terrain.shown = None;
            return false;
        };
        let of = (self.ed.world.terrain_stamp(), i);
        if self.ui.terrain.shown.as_ref().is_some_and(|s| s.of == of) {
            return true;
        }
        let list = records(&self.ed.world);
        let rec = list[i];
        let heavy = [
            "sculpt_tiles",
            "sculpt_offsets",
            "texture_paint",
            "texture_paint_base",
            "paint_stamps",
            "heightmap_blob",
        ];
        let slim: Map = rec
            .iter()
            .filter(|(k, _)| !heavy.contains(&k.as_str()))
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let set = fio_sim::terrain::TerrainSet::shared(&self.ed.world);
        let id = rec.get("id").and_then(Value::as_str);
        let t = set.as_ref().and_then(|s| {
            s.terrains
                .iter()
                .find(|t| Some(t.id.as_str()) == id)
                .or(s.terrains.get(i))
        });
        let look = fio_sim::terrain::look::Look::from_dict(rec);
        let shown = Shown {
            of,
            look: edit::appearance(rec),
            biome: edit::biome(rec),
            biome_key: edit::biome_key(rec),
            layers: look.layers,
            names: list
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    (
                        edit::display_name(r, i),
                        edit::short_id(r),
                        edit::is_locked(r),
                    )
                })
                .collect(),
            heightmap: t.and_then(|t| t.heightmap_size()),
            rec: slim,
        };
        self.ui.terrain.shown = Some(shown);
        true
    }

    /// The Terrain Editor, while open.
    pub(crate) fn terrain_window(&mut self, ctx: &egui::Context) {
        self.terrain_dialog(ctx);
        if !self.ui.terrain.open || self.playing() {
            return;
        }
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.ui.terrain.presses += 1;
        }
        if !self.refresh_terrain_shown() || self.terrain_locked() {
            // Undone to a map without one, or locked.
            self.ui.terrain.open = false;
            return;
        }
        let Some(shown) = self.ui.terrain.shown.take() else {
            return;
        };
        let order = if self.ui.terrain.on_top {
            egui::Order::Foreground
        } else {
            egui::Order::Middle
        };
        let mut open = true;
        let mut edits: Edits = Vec::new();
        let at = self.beside_3d(ctx, vec2(W, 640.0));
        egui::Window::new("Terrain Editor")
            .open(&mut open)
            .order(order)
            .default_pos(at)
            .default_width(W)
            .min_width(W)
            .resizable(true)
            .show_dialog(ctx, |ui| self.terrain_panel(ui, &shown, &mut edits));
        let i = shown.of.1;
        self.ui.terrain.shown = Some(shown);
        self.ui.terrain.open &= open;
        for (label, run, f) in edits {
            self.edit_terrain(i, label, run, f);
        }
    }

    fn terrain_panel(&mut self, ui: &mut Ui, s: &Shown, edits: &mut Edits) {
        // Which of the map's terrains, the brush, and the menu.
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        let more = Rect::from_min_max(pos2(r.max.x - 38.0, r.min.y), r.max);
        let brush = Rect::from_min_max(pos2(more.min.x - 136.0, r.min.y), pos2(more.min.x - 6.0, r.max.y));
        let which = Rect::from_min_max(r.min, pos2(brush.min.x - 6.0, r.max.y));
        let labels: Vec<&str> = s.names.iter().map(|n| n.0.as_str()).collect();
        let mut chosen = s.of.1;
        qt::combo(ui, which, sid("terrains"), &mut chosen, &labels);
        if chosen != s.of.1 {
            if s.names[chosen].2 {
                self.terrain_toast(ToastLevel::Error, LOCKED);
            } else {
                self.select_terrain(chosen);
            }
        }
        let sculpting = self.ui.terrain.brush.on;
        let text = if sculpting { "Stop Sculpting" } else { "Sculpt/Stamp" };
        let tip = "Sculpt the terrain or stamp textures on it in the 3D view";
        if qt::button(ui, brush, sid("sculpt"), text, true).on_hover_text(tip).clicked() {
            self.set_sculpting(!sculpting);
        }
        let more = qt::button(ui, more, sid("more"), "", false).on_hover_text("More");
        // (The font has no midline ellipsis.)
        for dx in [-6.0, 0.0, 6.0] {
            ui.painter().circle_filled(more.rect.center() + vec2(dx, 0.0), 1.8, Color32::WHITE);
        }
        egui::Popup::menu(&more).show(|ui| self.terrain_more(ui, s, edits));
        ui.add_space(8.0);

        let presses = self.ui.terrain.presses;
        let at = ui.cursor().min;
        let mut tab = self.ui.terrain.tab;
        // Down the left edge, as the Properties and Console tabs.
        let w = qt::vertical_tab_bar_in(ui, at, sid("tabs"), &TABS, &mut tab, TAB_H) + 6.0;
        self.ui.terrain.tab = tab;
        let size = vec2(ui.available_width(), TAB_H);
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        let page = Rect::from_min_max(pos2(all.min.x + w, all.min.y), all.max);
        let mut page = ui.new_child(egui::UiBuilder::new().max_rect(page));
        egui::ScrollArea::vertical()
            .id_salt(("terrain-tab", tab))
            .max_height(TAB_H)
            .min_scrolled_height(TAB_H)
            .auto_shrink([false, false])
            .show(&mut page, |ui| {
                // Clear of the scroll bar.
                ui.set_max_width(ui.available_width() - 14.0);
                let mut f = Form { ui, edits, presses, indent: 0.0 };
                match tab {
                    0 => self.shape_tab(&mut f, s),
                    1 => look_tab(&mut f, s),
                    2 => grass_tab(&mut f, s),
                    _ => place_tab(&mut f, s, self.fill_owns_size(s)),
                }
            });
        ui.add_space(4.0);
        let (seen, culled, triangles) = self.terrain_stats(&self.cam, s.of.1);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
        let text = format!("Visible: {seen} chunks  |  Culled: {culled}  |  Triangles: {}", thousands(triangles));
        qt::label(ui, r, &text, qt::p().dim);
        let font = qt::font(ui);
        ui.painter().text(r.right_center() - vec2(14.0, 0.0), Align2::RIGHT_CENTER, &s.names[s.of.1].1, font, qt::p().dim);
    }

    /// The menu: what is wanted now and then.
    fn terrain_more(&mut self, ui: &mut Ui, s: &Shown, edits: &mut Edits) {
        qt::menu(ui);
        let id = s.rec.get("id").and_then(Value::as_str).unwrap_or("");
        let mut lines = self.scene.terrain.lines.contains(id);
        if ui.checkbox(&mut lines, "Wireframe").on_hover_text("Draw the terrain as lines. The view's alone: not saved in the map").changed() {
            let t = &mut self.scene.terrain;
            if lines {
                t.lines.insert(id.to_string());
            } else {
                t.lines.remove(id);
            }
            t.lines_version += 1;
        }
        let mut flat = flag(&s.rec, "flat_mode");
        if ui.checkbox(&mut flat, "Plain grey").on_hover_text("Draw the ground in one grey, without its colours and textures. Saved in the map").changed() {
            edits.push(("Terrain Options", 0, Box::new(move |r| edit::set_value(r, "flat_mode", Some(Value::Bool(flat))))));
        }
        let mut top = self.ui.terrain.on_top;
        if ui.checkbox(&mut top, "Keep this window on top").changed() {
            self.ui.terrain.on_top = top;
            let text = if top { "True" } else { "False" };
            let _ = (self.ui.settings).save_key("TerrainEditor", "always_on_top", text);
        }
        ui.separator();
        if ui.button("Rename...").clicked() {
            self.ask_terrain(Ask::Rename);
            ui.close();
        }
        if ui.button("Redraw").on_hover_text("Build the ground shown again").clicked() {
            self.scene.terrain.regenerate();
            self.terrain_toast(ToastLevel::Info, "Terrain redrawn");
            ui.close();
        }
        if ui.button("Reset to Defaults").on_hover_text("The first biome, textures and grass on, 5 by 5 chunks at 1x").clicked() {
            edits.push(("Reset Terrain", 0, Box::new(reset)));
            ui.close();
        }
        qt::menu_strip(ui, qt::MENU_STRIP);
    }

    /// Big World's fill owns the size.
    fn fill_owns_size(&self, s: &Shown) -> bool {
        fio_sim::streaming::Config::of(&self.ed.world).is_some_and(|c| c.enabled && c.terrain_fill && s.of.1 == 0)
    }

    /// `visible_chunks`, `culled_chunks`, `total_triangles` of a terrain
    /// from the editor's camera.
    pub(crate) fn terrain_stats(&self, cam: &crate::gfx::Camera, i: usize) -> (usize, usize, usize) {
        let ground = &self.scene.terrain.ground;
        let of = ground.source().and_then(|s| s.set.terrains.get(i));
        let (Some(t), Some(table)) = (of, ground.tables.get(i)) else {
            return (0, 0, 0);
        };
        let aspect = self.ui.view3d.map_or(1.0, |r| r.width() / r.height());
        let planes = view_planes(cam, aspect);
        let (mut seen, mut culled, mut triangles) = (0, 0, 0);
        for (&coord, c) in table.chunks.iter().filter(|(_, c)| c.is_built()) {
            let origin = t.chunk_origin(coord);
            let y = Some([c.low, c.high]);
            if fio_sim::terrain::table::visible(origin, t.chunk_size, y, &planes) {
                seen += 1;
                triangles += c.blocks.as_ref().map_or(0, |b| b.data.len() / 3);
                if c.grid.is_some() {
                    triangles += 2 * (c.res * c.res) as usize;
                }
            } else {
                culled += 1;
            }
        }
        (seen, culled, triangles)
    }

    /// The biome, its heights, and what makes its ground.
    fn shape_tab(&mut self, f: &mut Form, s: &Shown) {
        let table = &edit::presets().biomes;
        let name = |m: &Map| {
            m.get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let mut names: Vec<String> = table.iter().map(|b| name(&b.record)).collect();
        let at = table
            .iter()
            .position(|b| Some(b.key.as_str()) == s.biome_key);
        // A biome of the map's own is shown by its name.
        if at.is_none() {
            names.push(name(&s.biome));
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let now = f.combo("Biome", "biome", at.unwrap_or(table.len()), &names);
        if let Some(b) = now.and_then(|k| table.get(k)) {
            f.put("Terrain Biome", "biome", move |r| {
                edit::set_biome(r, &b.key)
            });
        }
        // Its colours, low to high.
        let r = f.row("", "").shrink2(vec2(0.0, 6.0));
        let stops: Vec<(f32, Color32)> = s
            .biome
            .get("color_gradient")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|g| {
                let g = g.as_array()?;
                Some((g.first()?.as_f64()? as f32, color32(rgb(g.get(1)))))
            })
            .collect();
        let mut mesh = egui::Mesh::default();
        let mut ends = stops.clone();
        if let (Some(a), Some(b)) = (stops.first(), stops.last()) {
            ends.insert(0, (0.0, a.1));
            ends.push((1.0, b.1));
        }
        for (t, c) in &ends {
            let x = r.min.x + r.width() * t.clamp(0.0, 1.0);
            let n = mesh.vertices.len() as u32;
            mesh.colored_vertex(pos2(x, r.min.y), *c);
            mesh.colored_vertex(pos2(x, r.max.y), *c);
            if n > 0 {
                mesh.add_triangle(n - 2, n - 1, n);
                mesh.add_triangle(n - 1, n, n + 1);
            }
        }
        f.ui.painter().add(mesh);

        let r = f.row("Seed", "");
        let b = Rect::from_min_size(r.min, vec2(92.0, r.height()));
        let range = [0.0, 999_999.0, 1.0];
        let mut seed = spin(f.ui, b, sid("seed"), number(&s.rec, "seed"), range, 0, "");
        let b = Rect::from_min_size(pos2(b.max.x + 6.0, r.min.y), vec2(100.0, r.height()));
        if qt::button(f.ui, b, sid("randomise"), "Randomise", false).clicked() {
            let id = new_id();
            let n = u64::from_str_radix(&id[..12], 16).unwrap_or(0);
            seed = Some((n % 1_000_000) as f64);
        }
        if let Some(v) = seed {
            f.put("Terrain Seed", "seed", move |r| {
                edit::set_value(r, "seed", Some(Value::Int(v as i64)))
            });
        }
        for (label, key, range, tip) in [
            ("Lowest ground", "base_height", [-500.0, 500.0, 5.0], "The height of the lowest ground"),
            ("Height range", "height_scale", [10.0, 500.0, 10.0], "How far the highest ground can be above it"),
        ] {
            if let Some(v) = f.both(label, key, number(&s.biome, key), range, 2, tip) {
                f.biome(key, Value::Float(v));
            }
        }
        f.ui.add_space(3.0);

        let b = &s.biome;
        let scale = [0.001, 0.05, 0.001];
        let wide = [0.001, 0.02, 0.0005];
        type Row = (&'static str, &'static str, [f64; 3]);
        // The name, its switch, whether it starts open, its numbers.
        let all: [(&str, &'static str, bool, &[Row]); 4] = [
            ("Hills", "", true, &[("Scale", "hills_scale", scale), ("Strength", "hills_intensity", [0.0, 1.5, 0.1])]),
            (
                "Mountains",
                "mountains_enabled",
                true,
                &[
                    ("Scale", "mountains_scale", scale),
                    ("Strength", "mountains_intensity", [0.0, 2.0, 0.1]),
                    ("Sharpness", "mountains_sharpness", [0.0, 1.0, 0.1]),
                ],
            ),
            ("Valleys", "valleys_enabled", false, &[("Scale", "valleys_scale", wide), ("Depth", "valleys_depth", [0.0, 1.0, 0.05])]),
            (
                "Plateaus",
                "plateaus_enabled",
                false,
                &[
                    ("Scale", "plateaus_scale", wide),
                    ("Strength", "plateaus_intensity", [0.0, 1.5, 0.1]),
                    ("Flatness", "plateaus_flatness", [0.0, 1.0, 0.1]),
                ],
            ),
        ];
        for (title, key, open, rows) in all {
            let on = (!key.is_empty()).then(|| flag(b, key));
            let says: Vec<String> = rows
                .iter()
                .map(|r| format!("{} {}", r.0.to_lowercase(), number(b, r.1)))
                .collect();
            let says = if on == Some(false) { String::new() } else { says.join(", ") };
            let (shown, to) = f.section(title, open, &says, on);
            if let Some(on) = to {
                f.biome(key, Value::Bool(on));
            }
            if shown {
                let (_, key, range) = rows[0];
                let tip = "How close together they are: a lower number makes them larger";
                if let Some(v) = f.both("Scale", key, number(b, key), range, 4, tip) {
                    f.biome(key, Value::Float(v));
                }
                for &(label, key, range) in &rows[1..] {
                    if let Some(v) = f.both(label, key, number(b, key), range, 2, "") {
                        f.biome(key, Value::Float(v));
                    }
                }
            }
            f.end();
        }
        self.heightmap_rows(f, s);
    }

    /// An image's part in the heights.
    fn heightmap_rows(&mut self, f: &mut Form, s: &Shown) {
        let status = match (s.heightmap, &self.ui.terrain.heightmap) {
            (None, _) => "none".to_string(),
            (Some([w, h]), Some((of, name))) if *of == s.of.1 as u64 => format!("{name}, {w}×{h} px"),
            (Some([w, h]), _) => format!("{w}×{h} px"),
        };
        let (shown, _) = f.section("Heightmap", false, &status, None);
        if shown {
            let has = s.heightmap.is_some();
            f.note("A greyscale image that raises the ground: white is high, black is low.");
            let r = f.line(28.0);
            let all = [
                ("Load Image…", ""),
                ("Export…", "Save the ground as it is now as a greyscale image: black where it is lowest, white where it is highest"),
                ("Clear", "Take the loaded image off"),
            ];
            let all = if has { &all[..] } else { &all[..2] };
            match buttons(f.ui, Rect::from_min_size(r.min, vec2(126.0 * all.len() as f32, r.height())), all, true) {
                Some(0) => self.ui.terrain.ask = Some((Ask::Heightmap, String::new())),
                Some(1) => self.ui.terrain.ask = Some((Ask::ExportHeightmap, String::new())),
                Some(_) => {
                    self.ui.terrain.heightmap = None;
                    f.put("Clear Heightmap", "clear", |r| {
                        edit::set_value(r, "heightmap_blob", None);
                        edit::set_value(r, "heightmap_strength", None);
                        edit::set_value(r, "heightmap_blend", None);
                    });
                }
                None => {}
            }
            if has {
                let r = f.row("Loaded", "");
                qt::label(f.ui, r, &status, ORANGE);
                let v = s.rec.get("heightmap_strength").and_then(Value::as_f64).unwrap_or(100.0);
                if let Some(v) = f.both("Strength", "hm-strength", v, [1.0, 2000.0, 10.0], 2, "") {
                    f.put("Heightmap Strength", "hm-strength", move |r| {
                        edit::set_value(r, "heightmap_strength", Some(Value::Float(v)))
                    });
                }
                let replace = s.rec.get("heightmap_blend").and_then(Value::as_str) == Some("replace");
                let tip = "Added to the biome's heights, or in place of them";
                if let Some(k) = f.choose("Blend", "hm-blend", Some(usize::from(replace)), &["Add", "Replace"], tip) {
                    f.put("Heightmap Blend", "hm-blend", move |r| {
                        let v = ["additive", "replace"][k];
                        edit::set_value(r, "heightmap_blend", Some(v.into()))
                    });
                }
            }
        }
        f.end();
    }

    /// The edited terrain's ground, as an image to load again or to take to
    /// another program.
    pub(crate) fn export_heightmap(&mut self, path: &str) {
        self.sim_home();
        self.scene.terrain.settle(&self.ed.world);
        let mut full = self.root.join(path);
        if full.extension().is_none() {
            full.set_extension("png");
        }
        let Some((_, t)) = self.ground_shown() else {
            return self.terrain_toast(ToastLevel::Error, "The terrain is switched off: there is no ground to export");
        };
        let made = fio_sim::terrain::export::height_image(t);
        match made.and_then(|m| std::fs::write(&full, &m.png).map(|()| m).map_err(|e| e.to_string())) {
            Ok(m) => {
                let ([w, h], [low, high]) = (m.size, m.range);
                let name = full.file_name().unwrap_or_default().to_string_lossy();
                let text = format!("{name}: {w}×{h} px, black at {low:.0}, white at {high:.0}. Loaded again, its Strength is {:.0}", high - low);
                self.terrain_toast(ToastLevel::Success, &text);
            }
            Err(e) => self.terrain_toast(ToastLevel::Error, &format!("Could not export the heightmap: {e}")),
        }
    }

    /// `load_heightmap_image`.
    pub(crate) fn load_heightmap(&mut self, path: &str) {
        let full = self.root.join(path);
        let read = std::fs::read(&full).map_err(|e| e.to_string());
        let image = read.and_then(|b| fio_sim::pictures::load(&b).map_err(|e| e.to_string()));
        let image = match image {
            Ok(i) => i,
            Err(e) => {
                let text = format!("Heightmap Error: {e}");
                return self.terrain_toast(ToastLevel::Error, &text);
            }
        };
        let (w, h, heights) = heights_of(image);
        let Some(i) = self.active_terrain() else {
            return;
        };
        let name = full.file_name().map(|n| n.to_string_lossy().into_owned());
        self.ui.terrain.heightmap = Some((i as u64, name.unwrap_or_default()));
        self.edit_terrain(i, "Load Heightmap", 0, move |r| {
            edit::set_value(r, "heightmap_blob", Some(encode(w, h, &heights)));
            if !r.contains_key("heightmap_strength") {
                edit::set_value(r, "heightmap_strength", Some(Value::Float(100.0)));
                edit::set_value(r, "heightmap_blend", Some("additive".into()));
            }
        });
    }

    pub(crate) fn ask_terrain(&mut self, what: Ask) {
        let text = match what {
            Ask::Heightmap | Ask::ExportHeightmap => String::new(),
            Ask::Rename => self.active_terrain().map_or(String::new(), |i| {
                let list = records(&self.ed.world);
                list[i]
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            }),
            Ask::ImportStamps | Ask::ExportStamps => {
                // `<map>.paint`, beside the map.
                let path = self.ed.path.clone();
                let path = path.unwrap_or_else(|| self.root.join("maps/untitled.json"));
                let path = path.with_extension(
                    fio_format::terrain_stamp::STAMP_EXTENSION.trim_start_matches('.'),
                );
                path.to_string_lossy().into_owned()
            }
        };
        self.ui.terrain.ask = Some((what, text));
    }

    /// The path (or the name) asked for.
    fn terrain_dialog(&mut self, ctx: &egui::Context) {
        let Some((what, mut text)) = self.ui.terrain.ask.take() else {
            return;
        };
        let name = || std::path::Path::new(&text).file_name().unwrap_or_default().to_string_lossy().into_owned();
        match what {
            Ask::Heightmap => return self.ask_heightmap(),
            Ask::ExportHeightmap => return self.ask_heightmap_export(),
            Ask::ImportStamps => return self.ask_stamps(None),
            Ask::ExportStamps => return self.ask_stamps(Some(&name())),
            Ask::Rename => {}
        }
        let (title, label, ok) = ("Rename Terrain", "Name:", "Rename");
        let mut open = true;
        let mut done = None;
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .default_pos(ctx.content_rect().center() - vec2(220.0, 60.0))
            .show_child_dialog(ctx, |ui| {
                ui.label(label);
                let id = sid("ask");
                let te = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .id(id)
                        .desired_width(420.0),
                );
                if ui.memory(|m| m.focused().is_none()) {
                    te.request_focus();
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button(ok).clicked() || enter {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        done = Some(false);
                    }
                });
            });
        if done == Some(true) {
            if let Some(i) = self.active_terrain() {
                self.edit_terrain(i, "Rename Terrain", 0, |r| edit::rename(r, &text));
            }
        } else if open && done.is_none() {
            self.ui.terrain.ask = Some((what, text));
        }
    }

    /// A terrain row's menu in the Scene Hierarchy (`_terrain_menu`).
    pub(crate) fn terrain_menu(&mut self, ui: &mut Ui, i: usize, locked: bool) {
        qt::menu(ui);
        let item = |ui: &mut Ui, on: bool, text: &str| {
            let hit = ui.add_enabled(on, egui::Button::new(text)).clicked();
            if hit {
                ui.close();
            }
            hit
        };
        let sculpting = self.ui.terrain.brush.on && self.ui.terrain.active == i;
        let sculpt = if sculpting {
            "✔ Sculpt/Stamp"
        } else {
            "Sculpt/Stamp"
        };
        if item(ui, !locked, sculpt) {
            self.ui.terrain.active = i;
            self.set_sculpting(!sculpting);
        }
        if item(ui, !locked, "Edit Terrain...") {
            self.select_terrain(i);
            self.open_terrain_editor();
        }
        ui.separator();
        if item(ui, true, if locked { "Unlock" } else { "Lock" }) {
            if !locked {
                self.set_sculpting(false);
            }
            let label = if locked {
                "Unlock Terrain"
            } else {
                "Lock Terrain"
            };
            self.edit_terrain(i, label, 0, move |r| edit::set_locked(r, !locked));
        }
        if item(ui, true, "Rename...") {
            self.ui.terrain.active = i;
            self.ask_terrain(Ask::Rename);
        }
        ui.menu_button("Add Terrain Beside", |ui| {
            crate::qt::menu(ui);
            for (k, text) in ["-X side", "+X side", "-Z side", "+Z side"]
                .iter()
                .enumerate()
            {
                if item(ui, true, text) {
                    self.add_terrain_beside(i, k);
                }
            }
            qt::menu_strip(ui, qt::SUBMENU_STRIP);
        });
        if item(ui, true, "Add Terrain on Top") {
            self.add_terrain_on_top(i);
        }
        ui.separator();
        if item(ui, !locked, "Delete Terrain") {
            self.remove_terrain(i);
        }
        qt::menu_strip(ui, qt::MENU_STRIP);
    }
}

/// `reset_to_defaults`.
fn reset(r: &mut Map) {
    edit::set_biome(r, "rocky_mountains");
    edit::set_value(r, "use_textures", Some(Value::Bool(true)));
    edit::set_grass(r, GrassEdit::Enabled(true));
    edit::set_value(r, "chunk_size", Some(Value::Float(256.0)));
    edit::set_bounds(r, [-2, 2, -2, 2]);
}

/// What the ground looks like. A row shows only while it does something.
fn look_tab(f: &mut Form, s: &Shown) {
    let look = &s.look;
    let text = |key: &str| look.get(key).and_then(Value::as_str).unwrap_or("");
    let n = |key: &str| number(look, key);
    let looks = &edit::presets().looks;
    let mut labels: Vec<&str> = looks.iter().map(|l| l.label.as_str()).collect();
    labels.push("Custom");
    let at = looks.iter().position(|l| l.key == text("preset"));
    if let Some(k) = f.combo("Style", "preset", at.unwrap_or(looks.len()), &labels) {
        match looks.get(k) {
            Some(l) => f.put("Terrain Look", "preset", |r| edit::apply_look(r, &l.key)),
            None => f.look("preset", "custom".into()),
        }
    }
    if flag(&s.rec, "flat_mode") {
        f.note("Plain grey is on, in the menu above: the ground shows no colours.");
    }
    f.ui.add_space(3.0);

    let mode = edit::COLOR_MODES.iter().position(|m| m.0 == text("color_mode")).unwrap_or(0);
    let textures = flag(&s.rec, "use_textures");
    let palettes = &edit::presets().palettes;
    let palette = palettes.iter().position(|p| p.0 == text("palette"));
    let palette_name = palette.map_or("Custom", |k| palettes[k].1.as_str());
    let grass = fio_sim::terrain::look::Look::from_dict(&s.rec).grass;
    let step = [1.0, 200.0, 1.0];
    let band = "Height of each colour band, contour interval and cliff stripe";
    let says = match (mode, textures) {
        (0, true) => "textures".to_string(),
        (0, false) => "the biome's colours".to_string(),
        (1, _) => format!("by height, {palette_name}"),
        _ => format!("bands, {palette_name}"),
    };
    let (shown, _) = f.section("Ground", true, &says, None);
    if shown {
        let tip = "The biome's own (or textures), a palette from low to high, or bands of it";
        if let Some(k) = f.choose("Colours from", "color_mode", Some(mode), &["Biome", "Palette", "Bands"], tip) {
            f.look("color_mode", edit::COLOR_MODES[k].0.into());
        }
        if mode == 0 {
            let says = "Sand, grass, rock and snow by height";
            if let Some(on) = f.toggle("Textures", "use_textures", textures, says, "") {
                f.put("Terrain Options", "use_textures", move |r| edit::set_value(r, "use_textures", Some(Value::Bool(on))));
            }
        } else {
            palette_rows(f, look, palette);
            f.look_spin(look, "Band height", "band_height", step, 1, band);
        }
        // Grass that follows them grows by the layers whatever the colours.
        let textured = mode == 0 && textures;
        if textured || (grass.enabled && grass.height_range.is_none()) {
            if !textured {
                f.note("The grass grows where the grass layer is:");
            }
            let r = f.line(50.0);
            if let Some(l) = layer_bar(f.ui, r, s.layers) {
                f.put("Terrain Texture Layers", "layers", move |r| {
                    edit::set_appearance(r, vec![("layer_heights", floats(l))])
                });
            }
            if !matches!(look.get("layer_heights"), None | Some(Value::Null)) {
                let r = f.row("", "");
                let b = Rect::from_min_size(r.min, vec2(170.0, r.height()));
                if qt::button(f.ui, b, sid("layer-defaults"), "Use the Biome's Layers", false).clicked() {
                    f.look("layer_heights", Value::Null);
                }
            }
            let tip = "How softly one layer turns into the next";
            f.look_spin(look, "Blend", "layer_blend", [0.005, 0.3, 0.005], 3, tip);
        }
        if textured {
            f.look_percent(look, "Rock on slopes", "slope_rock", "How strongly steep ground turns to rock");
        }
    }
    f.end();

    let terrace = edit::TERRACE_MODES.iter().position(|m| m.0 == text("terrace_mode")).unwrap_or(0);
    let modes = ["Off", "Smooth", "Sharp", "Blocks"];
    let (shown, _) = f.section("Steps", true, modes[terrace], None);
    if shown {
        let r = f.line(ROW_H);
        if let Some(k) = choose(f.ui, r.shrink2(vec2(0.0, 1.0)), "terrace_mode", Some(terrace), &modes, true) {
            f.look("terrace_mode", edit::TERRACE_MODES[k].0.into());
        }
        if terrace > 0 {
            f.look_spin(look, "Step height", "terrace_step", step, 1, "Height of one terrace step or block level");
        }
        if matches!(terrace, 1 | 2) {
            f.look_percent(look, "Slope share", "terrace_ramp", "How much of each step is slope rather than flat ground");
        }
        if terrace == 3 {
            f.look_spin(look, "Block size", "block_size", [2.0, 128.0, 2.0], 1, "Footprint of one column");
            // Strata are its sides while they are on.
            let sides = flag(look, "skirt");
            if !flag(look, "strata_blocks") {
                if let Some(on) = f.toggle("Solid sides", "skirt", sides, "Walls at the terrain's edge", "") {
                    f.look("skirt", Value::Bool(on));
                }
            }
        }
    }
    f.end();

    let used = ["contour_lines", "grid_lines", "cell_variation", "wall_amount", "speckle_amount", "patch_amount"];
    let used = used.iter().filter(|k| n(k) > 0.0).count();
    let says = if used == 0 { "all off".to_string() } else { format!("{used} in use") };
    let (shown, _) = f.section("Details", false, &says, None);
    if shown {
        f.amount(look, "Contour lines", "contour_lines", None, "");
        if n("contour_lines") > 0.0 {
            f.look_spin(look, "Line width", "contour_width", [0.5, 6.0, 0.5], 1, "In pixels");
        }
        f.amount(look, "Tile grid", "grid_lines", None, "Lines between square tiles");
        f.amount(look, "Tile variation", "cell_variation", None, "Some tiles lighter, some darker");
        if n("grid_lines") > 0.0 || n("cell_variation") > 0.0 {
            f.look_spin(look, "Tile size", "grid_size", [1.0, 256.0, 1.0], 1, "");
        }
        f.amount(look, "Cliffs", "wall_amount", Some("wall_color"), "Steep ground in this colour");
        if n("wall_amount") > 0.0 {
            f.amount(look, "Cliff stripes", "wall_stripes", None, "");
        }
        if mode == 0 && (n("contour_lines") > 0.0 || n("wall_amount") > 0.0) {
            f.look_spin(look, "Band height", "band_height", step, 1, band);
        }
        f.amount(look, "Shrubs", "speckle_amount", Some("speckle_color"), "Dots of this colour");
        f.amount(look, "Patches", "patch_amount", Some("patch_color"), "Broad patches of this colour");
    }
    f.end();

    let beds = n("strata_layers");
    // Blocks have a switch of their own: `strata` is on in every map of them.
    let key = if terrace == 3 { "strata_blocks" } else { "strata" };
    let on = flag(look, key);
    let says = if on { format!("{beds:.0} layers") } else { String::new() };
    let (shown, to) = f.section("Strata", false, &says, Some(on));
    if let Some(on) = to {
        f.look(key, Value::Bool(on));
    }
    if shown {
        f.note("Walls of rock layers at the terrain's edge, the edge of the world.");
        let tip = "Rock beds in the strata walls, from their foot to the top of the terrain";
        let show = |v: f64| format!("{v:.0}");
        if let Some(v) = f.slide("Layers", "strata_layers", beds, [4.0, 80.0, 1.0], show, tip) {
            f.look("strata_layers", Value::Int(v as i64));
        }
    }
    f.end();

    let smooth = flag(look, "smooth_shading");
    let own = flag(look, "fixed_lighting");
    let mut says = vec![if smooth { "smooth" } else { "faceted" }.to_string()];
    says.push(if own { "own sunlight" } else { "the map's lights" }.into());
    if n("light_steps") > 0.0 {
        says.push(format!("{:.0} bands", n("light_steps")));
    }
    if n("dither_levels") > 0.0 {
        says.push(format!("{:.0} colours", n("dither_levels")));
    }
    let (shown, _) = f.section("Shading", false, &says.join(", "), None);
    if shown {
        if let Some(on) = f.toggle("Smooth", "smooth_shading", smooth, "Rounded, not faceted", "") {
            f.look("smooth_shading", Value::Bool(on));
        }
        let tip = "On: the terrain's own sun, fill and sky light, whatever lights the map has. Off: lit as brushes are, by the map's ambient and its lights.";
        if let Some(on) = f.toggle("Own sunlight", "fixed_lighting", own, "Whatever lights the map has", tip) {
            f.look("fixed_lighting", Value::Bool(on));
        }
        f.look_spin(look, "Light bands", "light_steps", [0.0, 8.0, 1.0], 0, "0 = continuous lighting");
        let tip = "Dithered colour levels per channel, 0 = off";
        f.look_spin(look, "Colour depth", "dither_levels", [0.0, 32.0, 1.0], 0, tip);
    }
    f.end();
}

/// The palette and its colours.
fn palette_rows(f: &mut Form, look: &Map, at: Option<usize>) {
    let palettes = &edit::presets().palettes;
    let mut labels: Vec<&str> = palettes.iter().map(|p| p.1.as_str()).collect();
    labels.push("Custom");
    if let Some(k) = f.combo("Palette", "palette", at.unwrap_or(palettes.len()), &labels) {
        f.look(
            "palette",
            palettes.get(k).map_or("custom", |p| p.0.as_str()).into(),
        );
    }
    let mut at = f.row("Colours", "");
    let colours = edit::palette_colors(look);
    for (k, c) in colours.iter().enumerate() {
        let id = format!("palette-{k}");
        if let Some(c) = swatch(f.ui, at, &id, *c, 26.0) {
            f.put("Terrain Palette", &id, move |r| {
                edit::set_palette_color(r, k, c)
            });
        }
        at.min.x += 30.0;
    }
    for (sign, by, tip) in [
        ("−", -1i64, "One colour fewer"),
        ("+", 1, "One colour more"),
    ] {
        let b = Rect::from_min_size(at.min, vec2(26.0, at.height()));
        let clicked = qt::button(f.ui, b, sid(tip), sign, false)
            .on_hover_text(tip)
            .clicked();
        if clicked {
            let n = (colours.len() as i64 + by).max(0) as usize;
            f.put("Terrain Palette", tip, move |r| edit::resize_palette(r, n));
        }
        at.min.x += 30.0;
    }
}

fn grass_tab(f: &mut Form, s: &Shown) {
    let g = fio_sim::terrain::look::Look::from_dict(&s.rec).grass;
    if let Some(on) = f.toggle("Grass", "grass", g.enabled, "", "") {
        f.grass("grass", GrassEdit::Enabled(on));
    }
    if !g.enabled {
        return;
    }
    let tip = "Blade height in world units; individual blades keep their natural size variation";
    let range = [
        edit::GRASS_HEIGHT_LIMITS.0,
        edit::GRASS_HEIGHT_LIMITS.1,
        0.5,
    ];
    if let Some(v) = f.both("Height", "grass-height", g.height, range, 2, tip) {
        f.grass("grass-height", GrassEdit::Height(v));
    }
    let tip = "Grass tufts per area; 100% is the default density";
    let range = [0.0, edit::MAX_GRASS_DENSITY, 0.0001];
    let show = |v: f64| format!("{:.0}%", v / 0.02 * 100.0);
    if let Some(v) = f.slide("Density", "grass-density", g.density, range, show, tip) {
        f.grass("grass-density", GrassEdit::Density(v));
    }
    let r = f.row("Colour", "Blade colour");
    if let Some(c) = swatch(f.ui, r, "grass-colour", g.color, 60.0) {
        f.grass("grass-colour", GrassEdit::Color(Some(c)));
    }
    let b = Rect::from_min_size(r.min + vec2(68.0, 0.0), vec2(130.0, r.height()));
    if g.color_custom {
        let tip = "Give each blade the colour of the terrain it grows on";
        let resp = qt::button(f.ui, b, sid("match-ground"), "Match Ground", false);
        if resp.on_hover_text(tip).clicked() {
            f.grass("match", GrassEdit::Color(None));
        }
    } else {
        qt::label(f.ui, b, "Matches the ground", qt::p().dim);
    }
    let r = f.row("Tips", "Tip colour");
    let tip = g.tip_color.unwrap_or_else(|| tips_of(g.color));
    if let Some(c) = swatch(f.ui, r, "grass-tips", tip, 60.0) {
        f.grass("grass-tips", GrassEdit::Tip(Some(c)));
    }
    let b = Rect::from_min_size(r.min + vec2(68.0, 0.0), vec2(130.0, r.height()));
    if g.tip_color.is_some() {
        let tip = "Derive the tips from the blade colour (a sun-bleached shade)";
        let resp = qt::button(f.ui, b, sid("tips-auto"), "Auto", false);
        if resp.on_hover_text(tip).clicked() {
            f.grass("tips-auto", GrassEdit::Tip(None));
        }
    } else {
        qt::label(f.ui, b, "Automatic", qt::p().dim);
    }
    let range = g.height_range.unwrap_or([s.layers[0], s.layers[1]]);
    let tip = "Lowest and highest ground grass grows on (% of the terrain's height range)";
    let r = f.row("Grows between", tip);
    let at = Rect::from_min_max(r.min, pos2(r.max.x - 82.0, r.max.y));
    let to = between(f.ui, at, sid("grass-range"), range);
    let [lo, hi] = to.unwrap_or(range).map(|v| (v * 100.0).round());
    let at = Rect::from_min_max(pos2(at.max.x + 8.0, r.min.y), r.max);
    qt::label(f.ui, at, &format!("{lo} – {hi}%"), qt::p().text);
    if let Some(v) = to {
        f.grass("grass-range", GrassEdit::Range(Some(v)));
    }
    let r = f.row("", "");
    if g.height_range.is_some() {
        let tip = "Grow grass exactly where the grass texture layer is";
        let b = Rect::from_min_size(r.min, vec2(170.0, r.height()));
        let resp = qt::button(f.ui, b, sid("grass-follow"), "Follow Texture Layers", false);
        if resp.on_hover_text(tip).clicked() {
            f.grass("grass-follow", GrassEdit::Range(None));
        }
    } else {
        qt::label(f.ui, r, "Follows the grass texture layer", qt::p().dim);
    }
}

/// Twice as many chunks each way (one, which twice would leave, grows by one
/// a side), as far as the edges' boxes go.
fn doubled(b: [i64; 4]) -> [i64; 4] {
    let [x0, x1, z0, z1] = b;
    let axis = |a: i64, b: i64| if (a, b) == (0, 0) { [-1, 1] } else { [(a * 2).clamp(-20, 20), (b * 2).clamp(-20, 20)] };
    let ([a, b], [c, d]) = (axis(x0, x1), axis(z0, z1));
    [a, b, c, d]
}

/// Its size, scale, place, and what it is to others. `managed`: Big World's
/// fill owns the size.
fn place_tab(f: &mut Form, s: &Shown, managed: bool) {
    let keys = ["min_chunk_x", "max_chunk_x", "min_chunk_z", "max_chunk_z"];
    let was = keys.map(|k| number(&s.rec, k) as i64);
    let mut now = was;
    if managed {
        f.note("Big World's “Fill world with terrain” sets the size. Turn it off on the Big World Settings entity to set it here.");
    } else {
        let reach = [0, 1, 2, 3, 5];
        let r = f.row("Size", "In chunks");
        let b = Rect::from_min_max(pos2(r.max.x - 70.0, r.min.y), r.max);
        let r = Rect::from_min_max(r.min, pos2(b.min.x - 6.0, r.max.y));
        let at = reach.iter().position(|&n| was == [-n, n, -n, n]);
        if let Some(k) = choose(f.ui, r, "size", at, &["1×1", "3×3", "5×5", "7×7", "11×11"], true) {
            let n = reach[k];
            now = [-n, n, -n, n];
        }
        let tip = "Twice as far each way; twice again for four times, and so on";
        if qt::button(f.ui, b, sid("double"), "Double", false).on_hover_text(tip).clicked() {
            now = doubled(was);
        }
    }
    let (x, z) = (was[1] - was[0] + 1, was[3] - was[2] + 1);
    let chunk = number(&s.rec, "chunk_size");
    let r = f.row("", "");
    let text = format!("{x}×{z} = {} chunks, {:.0} × {:.0} units", x * z, chunk * x as f64, chunk * z as f64);
    qt::label(f.ui, r, &text, qt::p().dim);
    if !managed {
        let says = format!("{} to {},  {} to {}", was[0], was[1], was[2], was[3]);
        let (shown, _) = f.section("Edges", false, &says, None);
        if shown {
            let range = [-20.0, 20.0, 1.0];
            for (label, k) in [("Along X", 0), ("Along Z", 2)] {
                let all = [("from", keys[k], was[k] as f64, range), ("to", keys[k + 1], was[k + 1] as f64, range)];
                if let Some((i, v)) = f.numbers(label, &all, 0) {
                    now[k + i] = v as i64;
                }
            }
        }
        f.end();
        f.ui.add_space(4.0);
    }
    if now != was {
        f.put("Terrain Size", "bounds", move |r| edit::set_bounds(r, now));
    }

    let scale = s.rec.get("mesh_scale").and_then(Value::as_f64).unwrap_or(1.0);
    let scales = [1.0, 2.0, 4.0, 8.0, 16.0];
    let at = scales.iter().position(|v| *v == scale);
    let tip = "Everything about it larger, heights too; at 1x a chunk is 256 units";
    if let Some(k) = f.choose("Scale", "scale", at, &["1x", "2x", "4x", "8x", "16x"], tip) {
        f.put("Terrain Scale", "scale", move |r| edit::set_mesh_scale(r, scales[k]));
    }
    if at.is_none() {
        let r = f.row("", "");
        qt::label(f.ui, r, &format!("Now {scale}x"), qt::p().dim);
    }
    let far = [-10000.0, 10000.0, 50.0];
    let place = ["offset_x", "offset_y", "offset_z"];
    let all: [_; 3] = std::array::from_fn(|i| {
        let range = if i == 1 { [-2000.0, 2000.0, 5.0] } else { far };
        (["X", "Y", "Z"][i], place[i], number(&s.rec, place[i]), range)
    });
    if let Some((i, v)) = f.numbers("Position", &all, 2) {
        f.put("Terrain Position", place[i], move |r| {
            edit::set_value(r, place[i], Some(Value::Float(v)))
        });
    }
    if !edit::is_stacked(&s.rec) {
        let width = s.rec.get("blend_width").and_then(Value::as_f64);
        let width = width.unwrap_or(2.0).clamp(0.25, 8.0);
        let tip = "How wide this terrain's biome blends into a terrain it touches, in chunks: height, colours, textures and grass cross-fade over this width, along a meandering line. Where two terrains disagree, the wider is used on both sides.";
        if let Some(v) = f.both("Join width", "blend_width", width, [0.25, 8.0, 0.25], 2, tip) {
            f.put("Terrain Blend Width", "blend_width", move |r| {
                edit::set_value(r, "blend_width", (v != 2.0).then_some(Value::Float(v)))
            });
        }
    }
    let on = edit::is_stacked(&s.rec);
    let tip = "It may cover other terrains: the higher ground is the one walked on, and its sides are cliffs. It is not joined to what it touches";
    if let Some(on) = f.toggle("On top", "stacked", on, "Lies on the terrains it covers", tip) {
        f.put("Terrain on Top", "stacked", move |r| edit::set_stacked(r, on));
    }
    let solid = s.rec.get("solid").is_none_or(Value::truthy);
    if let Some(on) = f.toggle("Solid", "solid", solid, "Things stand on it, and its sides stop them", "") {
        f.put("Terrain Options", "solid", move |r| edit::set_value(r, "solid", Some(Value::Bool(on))));
    }
}

/// `set_grass`'s own tip colour: the blade's, sun-bleached.
fn tips_of(c: [f64; 3]) -> [f64; 3] {
    let pale = [0.80, 0.78, 0.55];
    std::array::from_fn(|i| (c[i] * 1.3).clamp(0.0, 1.0) * 0.7 + pale[i] * 0.3)
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The planes round what the camera sees, its far one left out.
fn view_planes(cam: &crate::gfx::Camera, aspect: f32) -> [[f64; 4]; 6] {
    let (f, s, u) = cam.basis();
    let t = (cam.fov_y.to_radians() * 0.5).tan();
    let plane = |n: [f32; 3]| {
        let d: f32 = (0..3).map(|i| n[i] * cam.pos[i]).sum();
        [n[0], n[1], n[2], -d].map(f64::from)
    };
    let side = |a: [f32; 3], k: f32| plane(std::array::from_fn(|i| f[i] * k + a[i]));
    let neg = |a: [f32; 3]| a.map(|v| -v);
    [
        plane(f),
        plane(f),
        side(s, t * aspect),
        side(neg(s), t * aspect),
        side(u, t),
        side(neg(u), t),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exported_heightmap_loads_as_the_same_ground() {
        let mut r = edit::new_terrain("a");
        for (key, v) in [("chunk_size", 256.0), ("mesh_scale", 1.0)] {
            edit::set_value(&mut r, key, Some(Value::Float(v)));
        }
        edit::set_bounds(&mut r, [-1, 0, -1, 1]);
        let t = fio_sim::terrain::Terrain::from_dict(&r).unwrap();
        let made = fio_sim::terrain::export::height_image(&t).unwrap();
        assert_eq!(made.size, [129, 193]);
        let [low, high] = made.range;
        assert!(high - low > 5.0, "{low} {high}: not flat");
        let image = fio_sim::pictures::load(&made.png).unwrap();
        assert_eq!(image.color(), image::ColorType::L16);
        let (w, h, heights) = heights_of(image);
        assert_eq!((heights.iter().copied().fold(1.0, f32::min), heights.iter().copied().fold(0.0, f32::max)), (0.0, 1.0));
        // In place of the biome's: the same hills, as high.
        let mut again = r.clone();
        for (key, v) in [("heightmap_blob", encode(w, h, &heights)), ("heightmap_strength", Value::Float(high - low)), ("heightmap_blend", "replace".into())] {
            edit::set_value(&mut again, key, Some(v));
        }
        let b = fio_sim::terrain::Terrain::from_dict(&again).unwrap();
        let off = b.height_at_safe(0.0, 0.0).unwrap() - t.height_at_safe(0.0, 0.0).unwrap();
        for (x, z) in [(-256.0, -256.0), (-100.0, 340.0), (64.0, -32.0), (200.0, 480.0), (4.0, 8.0)] {
            let gone = b.height_at_safe(x, z).unwrap() - t.height_at_safe(x, z).unwrap() - off;
            assert!(gone.abs() < 0.02, "({x}, {z}): {gone} off");
        }
    }

    #[test]
    fn a_heightmap_is_the_file_numpy_saves() {
        let v = encode(3, 2, &[0.0, 0.5, 1.0, 0.25, 0.125, 0.75]);
        let mut r = edit::new_terrain("a");
        edit::set_value(&mut r, "heightmap_blob", Some(v));
        let t = fio_sim::terrain::Terrain::from_dict(&r).unwrap();
        assert_eq!(t.heightmap_size(), Some([3, 2]));
    }

    #[test]
    fn a_size_doubles_and_one_chunk_grows() {
        assert_eq!(doubled([-2, 2, -1, 1]), [-4, 4, -2, 2]);
        assert_eq!(doubled([0, 0, 0, 0]), [-1, 1, -1, 1]);
        assert_eq!(doubled([-20, 20, -15, 15]), [-20, 20, -20, 20]);
    }

    #[test]
    fn of_handles_in_one_place_the_drag_says_which() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 20.0));
        assert_eq!(nearest(r, &[0.1, 0.6, 0.9], 58.0, 58.0), Some(1));
        let same = [0.6, 0.6, 1.0];
        assert_eq!(nearest(r, &same, 61.0, 61.0), None);
        assert_eq!(nearest(r, &same, 61.0, 64.0), Some(1));
        assert_eq!(nearest(r, &same, 61.0, 50.0), Some(0));
    }

    #[test]
    fn numbers_read_as_the_boxes_show_them() {
        assert_eq!(shown_number(-0.001, 2), "0.00");
        assert_eq!(shown_number(0.0035, 4), "0.0035");
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(thousands(12), "12");
    }

    #[test]
    fn a_reset_is_a_new_terrains_ground() {
        let mut r = edit::new_terrain("a");
        edit::set_biome(&mut r, "desert");
        edit::set_mesh_scale(&mut r, 4.0);
        edit::set_bounds(&mut r, [0, 9, 0, 9]);
        reset(&mut r);
        let fresh = edit::new_terrain("a");
        for key in [
            "chunk_size",
            "max_chunk_x",
            "grass_enabled",
            "biome",
            "custom_biome",
        ] {
            assert_eq!(r.get(key), fresh.get(key), "{key}");
        }
    }
}

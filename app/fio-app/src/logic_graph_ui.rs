//! The Logic Graph Editor (`editor/logic_graph_widget.py`'s
//! `LogicGraphWindow`), Tools > Logic Graph Editor… (Ctrl+L): the map's I/O
//! as nodes and wires. Drag an output (orange) to an input (blue) to
//! connect; Apply writes the graph's wires back to the map as one undo step.
//! The graph itself is `fio_app::logic_graph`; this draws it and turns the
//! mouse and keys into edits of it.
//!
//! The window follows the map: a change made elsewhere (undo, the I/O tab,
//! the console) is drawn at once while the graph has no edits of its own;
//! with some, they are kept until Apply or Reload. It is closed to the user
//! during Play, when the map is not here to be read.

use crate::qt::{self, ShowDialog};
use crate::App;
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Id, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind};
use fio_app::logic_graph::{self, Face, Graph, Metrics, Wire, COLUMN_GAP, LEVEL_KEY};
use fio_editor::Command;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

const GROUND: Color32 = Color32::from_rgb(28, 28, 32);
const OUT: Color32 = Color32::from_rgb(255, 155, 45);
const IN: Color32 = Color32::from_rgb(70, 175, 255);
/// `C_OUT.lighter(140)` / `C_IN.lighter(140)`: the pins' names.
const OUT_TEXT: Color32 = Color32::from_rgb(255, 200, 140);
const IN_TEXT: Color32 = Color32::from_rgb(160, 214, 255);
const WIRE_SEL: Color32 = Color32::from_rgb(255, 230, 120);
const BODY: Color32 = Color32::from_rgb(38, 38, 44);
const BODY_SEL: Color32 = Color32::from_rgb(55, 55, 64);
const BORDER: Color32 = Color32::from_rgb(80, 80, 92);
const TOOLBAR: Color32 = Color32::from_rgb(0x25, 0x25, 0x2a);
const HINT: &str = "Drag output pins (orange) \u{2192} input pins (blue) to connect.";

/// A node's header, by its type (`TYPE_HDR`).
fn header_colour(kind: &str) -> Color32 {
    let (r, g, b) = match kind {
        "monster" => (185, 55, 55),
        "light" => (205, 170, 35),
        "door" => (50, 145, 210),
        "mover" => (80, 130, 210),
        "speaker" => (145, 70, 210),
        "trigger" => (210, 120, 35),
        "logic_relay" => (50, 185, 95),
        "logic_gate" => (55, 175, 90),
        "logic_timer" => (60, 165, 80),
        "prop" => (75, 185, 75),
        "playerstart" => (50, 195, 195),
        "levelchanger" => (205, 75, 160),
        "brush" => (95, 115, 130),
        "portal" => (120, 60, 200),
        "path_node" => (60, 150, 140),
        "logic_camera" => (150, 90, 200),
        "logic_spawner" => (45, 160, 120),
        "logic_state" => (170, 140, 50),
        "logic_dice" => (190, 50, 80),
        "logic_swap" => (215, 100, 60),
        _ => (85, 85, 95),
    };
    Color32::from_rgb(r, g, b)
}

/// The top of a header's gradient (`lighter(140)`).
fn lighter(c: Color32) -> Color32 {
    let up = |v: u8| (v as f32 * 1.4).min(255.0) as u8;
    Color32::from_rgb(up(c.r()), up(c.g()), up(c.b()))
}

fn sid(salt: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(egui::IdSalt::new(("logic-graph", salt)))
}

/// What the pointer is on, topmost first.
#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Output(usize, String),
    Input(usize, String),
    Node(usize),
    Wire(usize),
}

impl Hit {
    fn node(&self) -> Option<usize> {
        match self {
            Hit::Output(n, _) | Hit::Input(n, _) | Hit::Node(n) => Some(*n),
            Hit::Wire(_) => None,
        }
    }
}

/// What the held mouse button is doing.
#[derive(Clone, Debug, Default)]
enum Drag {
    #[default]
    None,
    /// A new wire from this output.
    Connect(usize, String),
    /// The chosen nodes move; whether they have yet.
    Move(bool),
    /// A box choosing what it touches, from here (graph units), beside what
    /// was chosen already.
    Band((f64, f64), BTreeSet<usize>, BTreeSet<usize>),
}

/// A wire dropped on a node, not on a pin: its inputs are offered.
struct Quick {
    src: usize,
    output: String,
    dst: usize,
    at: Pos2,
    fresh: bool,
}

struct EditWire {
    wire: usize,
    parameter: String,
    delay: f64,
    /// The delay as the dialog first showed it (two decimals).
    shown: f64,
    once: bool,
}

/// A question or message over the window.
enum Ask {
    Reload,
    Close,
    NotShown(Vec<String>),
}

pub(crate) struct LogicGraphWin {
    pub open: bool,
    pub(crate) graph: Option<Graph>,
    /// Edits not applied yet.
    pub(crate) dirty: bool,
    /// The map as last looked at: the editor's revision, and the graph's
    /// part of it.
    seen: (u64, u64),
    fit: bool,
    zoom: f64,
    /// The graph's point at the view's corner.
    pan: (f64, f64),
    /// The view when last drawn.
    pub(crate) view: Rect,
    nodes: BTreeSet<usize>,
    wires: BTreeSet<usize>,
    drag: Drag,
    menu: Option<Hit>,
    quick: Option<Quick>,
    edit: Option<EditWire>,
    ask: Option<Ask>,
    search: String,
    focus_search: bool,
    labels: bool,
    all_pins: bool,
    pub(crate) status: String,
    /// The status line is the notice about connections not shown.
    notice: bool,
    /// Its keys go to it: the last click was in it.
    active: bool,
    widths: RefCell<HashMap<(u8, String), f64>>,
}

impl Default for LogicGraphWin {
    fn default() -> Self {
        LogicGraphWin {
            open: false,
            graph: None,
            dirty: false,
            seen: (0, 0),
            fit: true,
            zoom: 1.0,
            pan: (0.0, 0.0),
            view: Rect::NOTHING,
            nodes: BTreeSet::new(),
            wires: BTreeSet::new(),
            drag: Drag::None,
            menu: None,
            quick: None,
            edit: None,
            ask: None,
            search: String::new(),
            focus_search: false,
            labels: true,
            all_pins: false,
            status: "Ready.".into(),
            notice: false,
            active: false,
            widths: Default::default(),
        }
    }
}

/// The font a face is written in, `zoom` times its size.
fn face_font(base: f32, face: Face, zoom: f32) -> FontId {
    let point = 96.0 / 72.0;
    let (size, family) = match face {
        Face::Name => (base, FontFamily::Name("bold".into())),
        Face::Pin => (base - point, FontFamily::Proportional),
        Face::Small => (base - 2.0 * point, FontFamily::Proportional),
    };
    // Quarter pixels: the glyph atlas holds each size once.
    FontId::new((size.max(8.0) * zoom * 4.0).round() / 4.0, family)
}

fn width(ctx: &egui::Context, text: &str, font: &FontId) -> f32 {
    ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE).size().x)
}

/// `QFontMetrics.elidedText`: cut to `room`, at its end or in its middle.
fn elided(ctx: &egui::Context, text: &str, font: &FontId, room: f32, middle: bool) -> String {
    if width(ctx, text, font) <= room {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |keep: usize| -> String {
        let (a, b) = if middle { (keep - keep / 2, keep / 2) } else { (keep, 0) };
        chars[..a].iter().chain(['\u{2026}'].iter()).chain(&chars[chars.len() - b..]).collect()
    };
    let (mut lo, mut hi) = (0, chars.len().saturating_sub(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width(ctx, &cut(mid), font) <= room {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
}

/// A wire's curve: its four points in graph units.
fn curve(g: &Graph, w: &Wire) -> [(f64, f64); 4] {
    let a = g.nodes[w.src].pin(&g.metrics, true, &w.output);
    let b = g.nodes[w.dst].pin(&g.metrics, false, &w.input);
    bezier(a, b, 80.0, 0.55)
}

fn bezier(a: (f64, f64), b: (f64, f64), least: f64, part: f64) -> [(f64, f64); 4] {
    let c = ((b.0 - a.0).abs() * part).max(least);
    [a, (a.0 + c, a.1), (b.0 - c, b.1), b]
}

fn along(p: &[(f64, f64); 4], t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    let at = |f: fn(&(f64, f64)) -> f64| p.iter().zip(k).map(|(q, k)| f(q) * k).sum::<f64>();
    (at(|q| q.0), at(|q| q.1))
}

const PIECES: usize = 24;

/// The least distance from a point to a curve.
fn distance(p: &[(f64, f64); 4], x: f64, y: f64) -> f64 {
    let mut best = f64::INFINITY;
    let mut a = p[0];
    for i in 1..=PIECES {
        let b = along(p, i as f64 / PIECES as f64);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx * dx + dy * dy;
        let t = if len > 0.0 { (((x - a.0) * dx + (y - a.1) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
        best = best.min(((a.0 + t * dx - x).powi(2) + (a.1 + t * dy - y).powi(2)).sqrt());
        a = b;
    }
    best
}

/// A button of the given width; its text and tooltip.
fn tool_button(ui: &mut egui::Ui, r: Rect, text: &str, tip: &str) -> bool {
    qt::button(ui, r, sid(("tool", text)), text, false).on_hover_text(tip).clicked()
}

/// A message over a window: its title, text and buttons (the first the
/// default). Which was chosen; Esc is the last, Enter the first.
pub(crate) fn message(ctx: &egui::Context, title: &str, text: &str, buttons: &[&str]) -> Option<usize> {
    let mut hit = None;
    egui::Modal::new(sid(("message", title))).show_child_dialog(ctx, |ui| {
        ui.set_min_width(320.0);
        ui.set_max_width(560.0);
        ui.label(egui::RichText::new(title).strong());
        ui.add_space(6.0);
        ui.label(text);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            for (i, b) in buttons.iter().enumerate() {
                let w = (qt::text_width(ui, b, &qt::bold(ui)) + 28.0).max(84.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
                if qt::button(ui, r, sid(("message", title, i)), b, i == 0).clicked() {
                    hit = Some(i);
                }
            }
        });
    });
    ctx.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::Escape) {
            hit = Some(buttons.len() - 1);
        } else if i.consume_key(Modifiers::NONE, Key::Enter) {
            hit = Some(0);
        }
    });
    hit
}

impl LogicGraphWin {
    pub(crate) fn to_screen(&self, r: Rect, p: (f64, f64)) -> Pos2 {
        pos2(
            r.min.x + ((p.0 - self.pan.0) * self.zoom) as f32,
            r.min.y + ((p.1 - self.pan.1) * self.zoom) as f32,
        )
    }

    fn to_graph(&self, r: Rect, p: Pos2) -> (f64, f64) {
        (self.pan.0 + (p.x - r.min.x) as f64 / self.zoom, self.pan.1 + (p.y - r.min.y) as f64 / self.zoom)
    }

    /// Zoom by `factor`, the graph's point under `at` staying there.
    fn zoom_at(&mut self, r: Rect, at: Pos2, factor: f64) {
        let p = self.to_graph(r, at);
        self.zoom = (self.zoom * factor).clamp(0.01, 6.0);
        let q = self.to_graph(r, at);
        self.pan = (self.pan.0 + p.0 - q.0, self.pan.1 + p.1 - q.1);
    }

    /// `fitInView`: these nodes (all of them, with none), `margin` around.
    fn frame_nodes(&mut self, which: &BTreeSet<usize>, margin: f64) {
        let Some(g) = &self.graph else { return };
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for (i, n) in g.nodes.iter().enumerate() {
            if which.is_empty() || which.contains(&i) {
                b = [b[0].min(n.x), b[1].min(n.y), b[2].max(n.x + n.w), b[3].max(n.y + n.h)];
            }
        }
        if b[0] > b[2] {
            (self.zoom, self.pan) = (1.0, (0.0, 0.0));
            return;
        }
        let (w, h) = (b[2] - b[0] + 2.0 * margin, b[3] - b[1] + 2.0 * margin);
        let (vw, vh) = (self.view.width().max(1.0) as f64, self.view.height().max(1.0) as f64);
        self.zoom = (vw / w).min(vh / h).clamp(0.01, 2.0);
        self.pan = ((b[0] + b[2] - vw / self.zoom) * 0.5, (b[1] + b[3] - vh / self.zoom) * 0.5);
    }

    /// F: the chosen nodes, or everything with none (`frame_selected`).
    fn frame_selected(&mut self) {
        let which = self.nodes.clone();
        self.frame_nodes(&which, if which.is_empty() { 40.0 } else { 80.0 });
    }

    /// `_on_changed`.
    fn changed(&mut self) {
        self.dirty = true;
        self.notice = false;
        self.status = "Unsaved changes \u{2014} press Apply to save.".into();
    }

    /// `_refresh_undrawable_notice`.
    fn refresh_notice(&mut self) {
        let hidden = self.graph.as_ref().map_or(0, Graph::undrawable_count);
        self.notice = hidden > 0;
        self.status = if hidden == 0 {
            "Ready.".into()
        } else {
            format!(
                "\u{26a0} {hidden} connection{} cannot be shown (missing target, or an input name the entity type \
                 does not declare). They are preserved on Apply \u{2014} click for details.",
                if hidden == 1 { "" } else { "s" }
            )
        };
    }

    /// `_on_search`: what matches is chosen, so Enter frames it.
    fn on_search(&mut self) {
        let Some(g) = &self.graph else { return };
        let found = g.find(&self.search);
        self.nodes = found.iter().copied().collect();
        self.wires.clear();
        if self.search.trim().is_empty() {
            self.refresh_notice();
            return;
        }
        self.notice = false;
        self.status = match found.len() {
            0 => format!("No entity matches '{}'.", self.search),
            n => format!("{n} entit{} matching '{}' \u{2014} press Enter to frame.", if n == 1 { "y" } else { "ies" }, self.search),
        };
    }

    fn hit(&self, r: Rect, at: Pos2) -> Option<Hit> {
        let g = self.graph.as_ref()?;
        let (x, y) = self.to_graph(r, at);
        // A little more than the pin, which is small when zoomed out.
        let reach = g.metrics.pin_r + 3.0;
        let near = |p: (f64, f64)| (p.0 - x).hypot(p.1 - y) <= reach;
        for (i, n) in g.nodes.iter().enumerate().rev() {
            if x < n.x - reach || x > n.x + n.w + reach || y < n.y || y > n.y + n.h {
                continue;
            }
            if let Some(o) = n.rows_out.iter().find(|o| near(n.pin(&g.metrics, true, o))) {
                return Some(Hit::Output(i, o.clone()));
            }
            if let Some(o) = n.rows_in.iter().find(|o| near(n.pin(&g.metrics, false, o))) {
                return Some(Hit::Input(i, o.clone()));
            }
            if n.contains(x, y) {
                return Some(Hit::Node(i));
            }
        }
        let reach = (4.0f64).max(5.0 / self.zoom);
        g.wires.iter().enumerate().rev().find_map(|(i, w)| {
            let c = curve(g, w);
            let (lo, hi) = (c[0].1.min(c[3].1) - reach, c[0].1.max(c[3].1) + reach);
            (y >= lo && y <= hi && distance(&c, x, y) <= reach).then_some(Hit::Wire(i))
        })
    }

    fn end_connect(&mut self) {
        if let (Drag::Connect(src, _), Some(g)) = (std::mem::take(&mut self.drag), &mut self.graph) {
            g.reveal_targets(src, false);
        }
    }

    /// The graph's nodes are other nodes now: nothing is chosen or open.
    fn forget(&mut self) {
        self.nodes.clear();
        self.wires.clear();
        self.drag = Drag::None;
        self.menu = None;
        self.quick = None;
        self.edit = None;
    }

    /// The mouse on the graph.
    fn mouse(&mut self, ui: &egui::Ui, r: Rect, resp: &egui::Response) -> bool {
        let mut moved = false;
        let (pointer, delta, mods) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.delta(), i.modifiers));
        let Some(at) = pointer else { return false };
        if resp.hovered() && matches!(self.drag, Drag::None) {
            let scroll = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| if let egui::Event::MouseWheel { delta, .. } = e { Some(delta.y) } else { None })
                    .sum::<f32>()
            });
            if scroll != 0.0 {
                self.zoom_at(r, at, if scroll > 0.0 { 1.15 } else { 1.0 / 1.15 });
            }
        }
        if resp.dragged_by(PointerButton::Middle) {
            self.pan.0 -= delta.x as f64 / self.zoom;
            self.pan.1 -= delta.y as f64 / self.zoom;
        }
        if resp.contains_pointer() && ui.input(|i| i.pointer.secondary_pressed()) {
            self.menu = self.hit(r, at);
        }
        let on_view = resp.contains_pointer() || resp.is_pointer_button_down_on();
        if on_view && resp.double_clicked_by(PointerButton::Primary) {
            if let Some(Hit::Node(n) | Hit::Input(n, _)) = self.hit(r, at) {
                let g = self.graph.as_mut().expect("a graph");
                let show = !g.nodes[n].show_all;
                g.set_show_all(n, show);
            }
            self.drag = Drag::None;
            return false;
        }
        if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            let hit = self.hit(r, at);
            let add = mods.command || mods.ctrl;
            match hit {
                Some(Hit::Output(n, o)) => {
                    self.graph.as_mut().expect("a graph").reveal_targets(n, true);
                    self.drag = Drag::Connect(n, o);
                }
                Some(Hit::Node(n) | Hit::Input(n, _)) => {
                    if add {
                        if !self.nodes.remove(&n) {
                            self.nodes.insert(n);
                        }
                    } else if !self.nodes.contains(&n) {
                        self.nodes = BTreeSet::from([n]);
                        self.wires.clear();
                    }
                    self.drag = Drag::Move(false);
                }
                Some(Hit::Wire(w)) => {
                    if !add {
                        self.nodes.clear();
                        self.wires.clear();
                    }
                    if !self.wires.remove(&w) {
                        self.wires.insert(w);
                    }
                }
                None => {
                    if !add {
                        self.nodes.clear();
                        self.wires.clear();
                    }
                    self.drag = Drag::Band(self.to_graph(r, at), self.nodes.clone(), self.wires.clone());
                }
            }
        }
        let held = ui.input(|i| i.pointer.primary_down());
        match &mut self.drag {
            Drag::None => {}
            Drag::Move(done) => {
                if delta != egui::Vec2::ZERO && held && resp.dragged_by(PointerButton::Primary) {
                    *done = true;
                    let g = self.graph.as_mut().expect("a graph");
                    for &n in &self.nodes {
                        g.nodes[n].x += delta.x as f64 / self.zoom;
                        g.nodes[n].y += delta.y as f64 / self.zoom;
                    }
                }
                if !held {
                    moved = *done;
                    self.drag = Drag::None;
                    if moved {
                        let g = self.graph.as_mut().expect("a graph");
                        for &n in &self.nodes {
                            g.place(n);
                        }
                    }
                }
            }
            Drag::Band(from, nodes, wires) => {
                let (from, had_nodes, had_wires) = (*from, nodes.clone(), wires.clone());
                let to = self.to_graph(r, at);
                let (lo, hi) = ((from.0.min(to.0), from.1.min(to.1)), (from.0.max(to.0), from.1.max(to.1)));
                let g = self.graph.as_ref().expect("a graph");
                if hi.0 - lo.0 > 2.0 / self.zoom || hi.1 - lo.1 > 2.0 / self.zoom {
                    self.nodes = had_nodes;
                    self.nodes.extend((0..g.nodes.len()).filter(|&i| {
                        let n = &g.nodes[i];
                        n.x <= hi.0 && n.x + n.w >= lo.0 && n.y <= hi.1 && n.y + n.h >= lo.1
                    }));
                    self.wires = had_wires;
                    self.wires.extend((0..g.wires.len()).filter(|&i| {
                        let c = curve(g, &g.wires[i]);
                        (0..=PIECES).any(|k| {
                            let p = along(&c, k as f64 / PIECES as f64);
                            p.0 >= lo.0 && p.0 <= hi.0 && p.1 >= lo.1 && p.1 <= hi.1
                        })
                    }));
                }
                if !held {
                    self.drag = Drag::None;
                }
            }
            Drag::Connect(src, output) => {
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.end_connect();
                } else if !held {
                    let (src, output) = (*src, output.clone());
                    // Where it was let go, on the pins as shown for the drop.
                    let hit = self.hit(r, at);
                    self.end_connect();
                    match hit {
                        Some(Hit::Input(dst, input)) if dst != src => {
                            if self.graph.as_mut().expect("a graph").connect(src, &output, dst, &input, "", 0.0, false) {
                                self.changed();
                            }
                        }
                        Some(h) => {
                            let dst = h.node().filter(|&d| d != src);
                            if let Some(dst) = dst.filter(|&d| !self.graph.as_ref().expect("a graph").nodes[d].inputs.is_empty()) {
                                self.quick = Some(Quick { src, output, dst, at, fresh: true });
                            }
                        }
                        None => {}
                    }
                }
            }
        }
        moved
    }

    fn draw(&self, ui: &egui::Ui, r: Rect, hover: Option<&Hit>) {
        let Some(g) = &self.graph else { return };
        let ctx = ui.ctx();
        let p = ui.painter().with_clip_rect(r);
        let z = self.zoom as f32;
        let base = qt::font(ui).size;
        let at = |q: (f64, f64)| self.to_screen(r, q);
        let small = face_font(base, Face::Small, z);
        // Too small to read: the shapes alone.
        let words = small.size >= 5.0;
        for (i, w) in g.wires.iter().enumerate() {
            let c = curve(g, w).map(at);
            let bounds = Rect::from_points(&c).expand(150.0 * z);
            if !bounds.intersects(r) {
                continue;
            }
            let (colour, wide) = if hover == Some(&Hit::Wire(i)) {
                (WIRE_SEL, 3.0)
            } else if self.wires.contains(&i) {
                (WIRE_SEL, 2.2)
            } else {
                (Color32::from_rgba_unmultiplied(255, 175, 55, 210), 2.2)
            };
            let stroke = Stroke::new((wide * z).max(1.0), colour);
            let line = egui::epaint::CubicBezierShape::from_points_stroke(c, false, Color32::TRANSPARENT, stroke);
            if w.by_name() {
                p.extend(egui::Shape::dashed_line(&line.flatten(Some(0.5)), stroke, 9.0 * z.max(0.3), 6.0 * z.max(0.3)));
            } else {
                p.add(line);
            }
        }
        if self.labels && words {
            for w in &g.wires {
                let label = w.label();
                if label.is_empty() {
                    continue;
                }
                let mid = at(along(&curve(g, w), 0.5));
                if !r.expand(200.0).contains(mid) {
                    continue;
                }
                let label = elided(ctx, &label, &small, small.size * 0.55 * 42.0, false);
                let galley = p.layout_no_wrap(label, small.clone(), Color32::from_rgb(255, 210, 140));
                let b = Rect::from_center_size(mid, galley.size() + vec2(10.0, 4.0) * z);
                p.rect_filled(b, 0.0, Color32::from_rgba_unmultiplied(20, 20, 24, 215));
                p.galley(b.center() - galley.size() * 0.5, galley, Color32::WHITE);
            }
        }
        for (i, n) in g.nodes.iter().enumerate() {
            let b = Rect::from_min_max(at((n.x, n.y)), at((n.x + n.w, n.y + n.h)));
            if b.expand(10.0).intersects(r) {
                self.draw_node(ui, &p, g, i, b, hover, words);
            }
        }
        match &self.drag {
            Drag::Connect(src, o) => {
                if let Some(to) = ui.input(|i| i.pointer.interact_pos()) {
                    let a = g.nodes[*src].pin(&g.metrics, true, o);
                    let c = bezier(a, self.to_graph(r, to), 60.0, 0.5).map(at);
                    let stroke = Stroke::new(2.0, Color32::from_rgba_unmultiplied(160, 215, 255, 200));
                    let line = egui::epaint::CubicBezierShape::from_points_stroke(c, false, Color32::TRANSPARENT, stroke);
                    p.extend(egui::Shape::dashed_line(&line.flatten(Some(0.5)), stroke, 8.0, 5.0));
                }
            }
            Drag::Band(from, ..) => {
                if let Some(to) = ui.input(|i| i.pointer.interact_pos()) {
                    let b = Rect::from_two_pos(at(*from), to);
                    p.rect_filled(b, 0.0, OUT.gamma_multiply(0.12));
                    p.rect_stroke(b, 0.0, Stroke::new(1.0, OUT), StrokeKind::Inside);
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_node(&self, ui: &egui::Ui, p: &egui::Painter, g: &Graph, i: usize, b: Rect, hover: Option<&Hit>, words: bool) {
        let n = &g.nodes[i];
        let m = &g.metrics;
        let ctx = ui.ctx();
        let z = self.zoom as f32;
        let base = qt::font(ui).size;
        let chosen = self.nodes.contains(&i);
        p.rect_filled(b.translate(vec2(4.0, 4.0) * z), 0.0, Color32::from_black_alpha(50));
        p.rect_filled(b, 0.0, if chosen { BODY_SEL } else { BODY });
        let head = Rect::from_min_size(b.min, vec2(b.width(), m.nh_hdr as f32 * z));
        let (top, low) = (lighter(header_colour(&n.kind)), header_colour(&n.kind));
        let mut mesh = egui::Mesh::default();
        for (q, c) in [(head.left_top(), top), (head.right_top(), top), (head.right_bottom(), low), (head.left_bottom(), low)] {
            mesh.colored_vertex(q, c);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(mesh);
        p.rect_stroke(b, 0.0, Stroke::new((1.5 * z).max(1.0), if chosen { OUT } else { BORDER }), StrokeKind::Middle);
        if words {
            // The name first: the type takes what it leaves.
            let bold = face_font(base, Face::Name, z);
            let small = face_font(base, Face::Small, z);
            let pin = face_font(base, Face::Pin, z);
            let name = elided(ctx, &n.name, &bold, b.width() - 24.0 * z, true);
            let name_w = width(ctx, &name, &bold);
            let c = head.center().y;
            p.text(pos2(b.min.x + 10.0 * z, c), Align2::LEFT_CENTER, name, bold, Color32::WHITE);
            let room = b.width() - name_w - 26.0 * z;
            if room > 12.0 * z {
                let kind = elided(ctx, &n.kind, &small, room, false);
                p.text(pos2(b.max.x - 8.0 * z, c), Align2::RIGHT_CENTER, kind, small.clone(), Color32::from_white_alpha(130));
            }
            // Inputs left, outputs right, each kept to its own column.
            let margin = (m.pin_r as f32 * 2.0 + 6.0) * z;
            let inner = b.width() - 2.0 * margin;
            let widest = |names: &[String]| names.iter().map(|t| width(ctx, t, &pin)).fold(0.0, f32::max);
            let (win, wout) = (widest(&n.rows_in), widest(&n.rows_out));
            let gap = COLUMN_GAP as f32 * z;
            let (in_w, out_w) = if n.rows_in.is_empty() || n.rows_out.is_empty() {
                (inner, inner)
            } else {
                let i = (win + 2.0).min(inner - gap - (wout + 2.0).min(inner * 0.5));
                (i, inner - i - gap)
            };
            let row = m.nh_pin as f32 * z;
            let y = |k: usize| head.max.y + (k as f32 + 0.5) * row;
            for (k, t) in n.rows_out.iter().enumerate() {
                let t = elided(ctx, t, &pin, out_w + 1.0, true);
                p.text(pos2(b.max.x - margin, y(k)), Align2::RIGHT_CENTER, t, pin.clone(), OUT_TEXT);
            }
            for (k, t) in n.rows_in.iter().enumerate() {
                let t = elided(ctx, t, &pin, in_w + 1.0, true);
                p.text(pos2(b.min.x + margin, y(k)), Align2::LEFT_CENTER, t, pin.clone(), IN_TEXT);
            }
            // How much it is not showing.
            let y = y(n.rows_out.len().max(n.rows_in.len()));
            let dim = Color32::from_rgba_unmultiplied(200, 200, 210, 150);
            if n.hidden_in() > 0 {
                p.text(pos2(b.min.x + margin, y), Align2::LEFT_CENTER, format!("+{} in", n.hidden_in()), small.clone(), dim);
            }
            if n.hidden_out() > 0 {
                p.text(pos2(b.max.x - margin, y), Align2::RIGHT_CENTER, format!("{} out+", n.hidden_out()), small, dim);
            }
        }
        let radius = m.pin_r as f32 * z;
        if radius < 1.0 {
            return;
        }
        for (output, rows, colour) in [(true, &n.rows_out, OUT), (false, &n.rows_in, IN)] {
            for t in rows {
                let c = self.to_screen(Rect::from_min_size(b.min, b.size()), {
                    let q = n.pin(m, output, t);
                    (q.0 - n.x + self.pan.0, q.1 - n.y + self.pan.1)
                });
                let on = match hover {
                    Some(Hit::Output(k, o)) => output && *k == i && o == t,
                    Some(Hit::Input(k, o)) => !output && *k == i && o == t,
                    _ => false,
                };
                p.circle_filled(c, radius, if on { Color32::WHITE } else { colour });
                if on {
                    p.circle_stroke(c, radius, Stroke::new(1.5, colour));
                }
            }
        }
    }
}

impl App {
    /// Tools > Logic Graph Editor…: open it, or bring it to the front.
    pub(crate) fn open_logic_graph(&mut self) {
        let w = &mut self.ui.logic_graph;
        if !w.open {
            w.open = true;
            w.graph = None;
            w.fit = true;
        }
        w.active = true;
        self.egui_ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, sid("window")));
    }

    /// Another map is here: its graph, and no edits of the last one's.
    pub(crate) fn logic_graph_map_changed(&mut self) {
        let w = &mut self.ui.logic_graph;
        w.graph = None;
        w.dirty = false;
        w.fit = true;
        w.ask = None;
        w.forget();
    }

    /// The nodes' places go to the map: with its next save, and not an edit.
    fn store_graph_places(&mut self) {
        self.sim_home();
        if let Some(v) = self.ui.logic_graph.graph.as_ref().and_then(Graph::level_value) {
            self.ed.world.set_level_value(LEVEL_KEY, Some(v));
        }
    }

    /// `f` with the texts' widths, each measured once.
    pub(crate) fn with_graph_font<R>(&mut self, ctx: &egui::Context, f: impl FnOnce(&mut App, Metrics, &logic_graph::Measure) -> R) -> R {
        let base = ctx.global_style().text_styles[&egui::TextStyle::Body].size;
        let widths = std::mem::take(&mut self.ui.logic_graph.widths);
        let measure = |face: Face, t: &str| {
            *widths
                .borrow_mut()
                .entry((face as u8, t.to_string()))
                .or_insert_with(|| width(ctx, t, &face_font(base, face, 1.0)) as f64)
        };
        let plain = FontId::proportional(base);
        let height = ctx.fonts_mut(|f| f.row_height(&plain)) as f64;
        let average = (width(ctx, "abcdefghijklmnopqrstuvwxyz", &plain) / 26.0) as f64;
        let r = f(self, Metrics::of_font(height.round(), average), &measure);
        self.ui.logic_graph.widths = widths;
        r
    }

    /// The graph made again from the map. With `keep`, the nodes stay where
    /// they are and new ones go below.
    fn build_logic_graph(&mut self, ctx: &egui::Context, keep: bool) {
        let old = keep.then(|| self.ui.logic_graph.graph.take()).flatten();
        if let Some(mut old) = old {
            old.place_all();
            self.ui.logic_graph.graph = Some(old);
            self.store_graph_places();
        }
        let old = self.ui.logic_graph.graph.take();
        self.with_graph_font(ctx, |app, metrics, measure| {
            let mut g = Graph::build(&app.ed.world, metrics, measure);
            if app.ui.logic_graph.all_pins {
                g.set_all_expanded(true);
            }
            if let (true, Some(old)) = (keep, old) {
                g.keep_layout(&old);
            }
            app.ui.logic_graph.graph = Some(g);
        });
        let seen = (self.ed.revision, logic_graph::signature(&self.ed.world));
        let w = &mut self.ui.logic_graph;
        w.seen = seen;
        w.dirty = false;
        w.forget();
        w.refresh_notice();
    }

    /// The map as it is now, in the graph: made again when what it shows
    /// changed, unless it has edits to keep (`resync_after_history`).
    fn sync_logic_graph(&mut self, ctx: &egui::Context) {
        if self.ui.logic_graph.graph.is_none() {
            return self.build_logic_graph(ctx, false);
        }
        let revision = self.ed.revision;
        let w = &self.ui.logic_graph;
        if w.seen.0 == revision || !matches!(w.drag, Drag::None) {
            return;
        }
        let signature = logic_graph::signature(&self.ed.world);
        let changed = signature != w.seen.1;
        self.ui.logic_graph.seen = (revision, signature);
        if !changed {
            // Handles may be new all the same (undo of a delete).
            if let Some(g) = &mut self.ui.logic_graph.graph {
                g.rebind(&self.ed.world);
            }
        } else if self.ui.logic_graph.dirty {
            let w = &mut self.ui.logic_graph;
            let gone = w.graph.as_mut().map_or(0, |g| g.rebind(&self.ed.world));
            w.notice = false;
            w.status = "The map changed; unsaved graph edits kept \u{2014} press Apply to save.".into();
            if gone > 0 {
                w.status += &format!(
                    " {gone} entit{} no longer in the map and will be skipped.",
                    if gone == 1 { "y is" } else { "ies are" }
                );
            }
        } else {
            self.build_logic_graph(ctx, true);
        }
    }

    /// Apply (Ctrl+S): the graph's connections written to the map, one undo
    /// step (`_apply`).
    pub(crate) fn apply_logic_graph(&mut self) {
        self.sim_home();
        let Some(mut g) = self.ui.logic_graph.graph.take() else { return };
        let done = g.apply(&self.ed.world);
        self.ui.logic_graph.graph = Some(g);
        if done.gone {
            let w = &mut self.ui.logic_graph;
            w.notice = false;
            w.status = "Nothing applied \u{2014} none of these entities are in the map any more. Press Reload.".into();
            return;
        }
        self.store_graph_places();
        let label = "Apply Logic Graph".to_string();
        if !done.writes.is_empty() {
            let commands = done
                .writes
                .into_iter()
                .map(|(object, io)| Command::SetConnections { object, label: label.clone(), io })
                .collect();
            self.edit_now(Command::Together { label, commands });
        }
        let seen = (self.ed.revision, logic_graph::signature(&self.ed.world));
        let w = &mut self.ui.logic_graph;
        w.seen = seen;
        w.dirty = false;
        w.notice = false;
        w.status = format!("Applied \u{2014} {} connection(s) written to entities.", done.count);
        if done.skipped > 0 {
            w.status += &format!(" {} entit{} no longer in the map skipped.", done.skipped, if done.skipped == 1 { "y" } else { "ies" });
        }
    }

    /// The Logic Wizard's connections, with the graph open: nodes for the
    /// objects it added and a wire each, to be applied from here. How many
    /// there are now.
    pub(crate) fn wizard_wires_to_graph(
        &mut self,
        added: &[fio_world::ObjectRef],
        wires: &[(fio_world::ObjectRef, fio_world::ObjectRef, &str, &str)],
        delay: f64,
        once: bool,
    ) -> usize {
        let ctx = self.egui_ctx.clone();
        self.with_graph_font(&ctx, |app, _, measure| {
            if let Some(g) = &mut app.ui.logic_graph.graph {
                g.add_nodes(&app.ed.world, added, measure);
            }
        });
        if !added.is_empty() {
            self.store_graph_places();
        }
        let seen = (self.ed.revision, logic_graph::signature(&self.ed.world));
        let w = &mut self.ui.logic_graph;
        w.seen = seen;
        w.fit = true;
        let Some(g) = &mut w.graph else { return 0 };
        let (mut count, mut made) = (0, false);
        for &(src, dst, output, input) in wires {
            let node = |o| g.nodes.iter().position(|n| n.object == o);
            let (Some(a), Some(b)) = (node(src), node(dst)) else { continue };
            made |= g.connect(a, output, b, input, "", delay, once);
            count += g.wires.iter().any(|w| w.src == a && w.dst == b && w.output == output && w.input == input) as usize;
        }
        if made {
            w.changed();
        }
        count
    }

    /// The window's keys, before the editor's own: Ctrl+S applies, Ctrl+F
    /// finds, F and Home frame, Delete removes the chosen wires.
    pub(crate) fn logic_graph_keys(&mut self, ctx: &egui::Context) {
        let playing = self.playing();
        let w = &mut self.ui.logic_graph;
        if !w.open || !w.active || playing || w.ask.is_some() || w.edit.is_some() || w.quick.is_some() {
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        let key = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::COMMAND, Key::F) {
            w.focus_search = true;
        }
        if !typing {
            if key(Modifiers::NONE, Key::F) {
                w.frame_selected();
            }
            if key(Modifiers::NONE, Key::Home) {
                w.frame_nodes(&BTreeSet::new(), 40.0);
            }
            if key(Modifiers::NONE, Key::Delete) {
                let which: Vec<usize> = std::mem::take(&mut w.wires).into_iter().collect();
                if let (Some(g), false) = (&mut w.graph, which.is_empty()) {
                    g.remove_wires(which);
                    w.changed();
                }
            }
        }
        if key(Modifiers::COMMAND, Key::S) {
            self.apply_logic_graph();
        }
    }

    /// The window, while open and not playing.
    pub(crate) fn logic_graph_window(&mut self, ctx: &egui::Context) {
        if !self.ui.logic_graph.open || self.playing() {
            return;
        }
        self.sync_logic_graph(ctx);
        let screen = ctx.content_rect();
        let size = vec2(1200.0, 750.0).min(screen.size() - vec2(60.0, 90.0));
        let mut open = true;
        let at = self.beside_3d(ctx, size);
        let shown = egui::Window::new("Logic Graph Editor")
            .id(sid("window"))
            .open(&mut open)
            .collapsible(false)
            .default_pos(at)
            .default_size(size)
            .min_size(vec2(800.0, 500.0).min(size))
            .constrain(true)
            .frame(egui::Frame::window(&ctx.global_style()).inner_margin(0.0).fill(GROUND))
            .show_dialog(ctx, |ui| {
                let r = ui.available_rect_before_wrap();
                ui.allocate_rect(r, Sense::hover());
                let bar_h = qt::font(ui).size + 26.0;
                let status_h = qt::font(ui).size + 14.0;
                let bar = Rect::from_min_size(r.min, vec2(r.width(), bar_h));
                let foot = Rect::from_min_max(pos2(r.min.x, r.max.y - status_h), r.max);
                self.graph_toolbar(ui, bar);
                self.graph_view(ui, Rect::from_min_max(pos2(r.min.x, bar.max.y), pos2(r.max.x, foot.min.y)));
                self.graph_status(ui, foot);
            });
        if let Some(s) = shown {
            // The last click says whose keys they are.
            if let Some(at) = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()) {
                self.ui.logic_graph.active = ctx.layer_id_at(at).is_some_and(|l| l == s.response.layer_id);
            }
        }
        self.graph_quick_connect(ctx);
        self.graph_edit_dialog(ctx);
        self.graph_ask(ctx);
        if !open && self.ui.logic_graph.ask.is_none() {
            if self.ui.logic_graph.dirty {
                self.ui.logic_graph.ask = Some(Ask::Close);
            } else {
                self.close_logic_graph();
            }
        }
    }

    /// Closed: where the nodes are is kept either way.
    fn close_logic_graph(&mut self) {
        if let Some(g) = &mut self.ui.logic_graph.graph {
            g.place_all();
        }
        self.store_graph_places();
        let w = &mut self.ui.logic_graph;
        w.open = false;
        w.active = false;
        w.dirty = false;
        w.graph = None;
        w.search.clear();
        w.forget();
    }

    fn graph_toolbar(&mut self, ui: &mut egui::Ui, bar: Rect) {
        ui.painter().rect_filled(bar, 0.0, TOOLBAR);
        ui.painter().hline(bar.x_range(), bar.max.y, Stroke::new(1.0, Color32::from_rgb(0x3a, 0x3a, 0x44)));
        let f = qt::font(ui);
        let mut right = bar.max.x - 10.0;
        let mut slot = |w: f32| {
            let r = Rect::from_min_max(pos2(right - w, bar.min.y + 5.0), pos2(right, bar.max.y - 5.0));
            right = r.min.x - 8.0;
            r
        };
        let wide = |ui: &egui::Ui, t: &str| qt::text_width(ui, t, &f) + 28.0;
        // Apply: green, yellow while there is something to write.
        let r = slot(wide(ui, "Apply") + 20.0);
        let resp = ui
            .interact(r, sid("apply"), Sense::click())
            .on_hover_text("Write graph connections back to entities (Ctrl+S)");
        let (fill, edge, ink) = if self.ui.logic_graph.dirty {
            ((0x3a, 0x33, 0x12), (0xa0, 0x80, 0x20), (0xff, 0xe0, 0x80))
        } else if resp.hovered() {
            ((0x2c, 0x6e, 0x2c), (0x3a, 0x8a, 0x3a), (0xae, 0xff, 0xae))
        } else {
            ((0x23, 0x55, 0x23), (0x3a, 0x8a, 0x3a), (0xae, 0xff, 0xae))
        };
        let rgb = |c: (u8, u8, u8)| Color32::from_rgb(c.0, c.1, c.2);
        ui.painter().rect_filled(r, 0.0, rgb(fill));
        ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, rgb(edge)), StrokeKind::Inside);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, "Apply", f.clone(), rgb(ink));
        if resp.clicked() {
            self.apply_logic_graph();
        }
        let r = slot(wide(ui, "Wizard\u{2026}"));
        if tool_button(ui, r, "Wizard\u{2026}", "Open the Logic Wizard for guided setup") {
            self.open_logic_wizard();
        }
        let r = slot(wide(ui, "Reload"));
        if tool_button(ui, r, "Reload", "Reload nodes from scene") {
            if self.ui.logic_graph.dirty {
                self.ui.logic_graph.ask = Some(Ask::Reload);
            } else {
                self.build_logic_graph(ui.ctx(), false);
            }
        }
        let r = slot(wide(ui, "Arrange"));
        if tool_button(ui, r, "Arrange", "Lay the graph out left-to-right by signal flow") {
            if let Some(g) = &mut self.ui.logic_graph.graph {
                g.arrange();
            }
            self.store_graph_places();
            self.ui.logic_graph.frame_nodes(&BTreeSet::new(), 40.0);
            self.ui.logic_graph.changed();
        }
        let check = |t: &str| qt::text_width(ui, t, &f) + 34.0;
        let (pins_w, info_w) = (check("All pins"), check("Wire info"));
        let find_w = (qt::text_width(ui, "Find entity\u{2026}  (Ctrl+F)", &f) + 40.0).min(320.0);
        let w = &mut self.ui.logic_graph;
        if qt::check(ui, slot(pins_w), sid("all-pins"), &mut w.all_pins, "All pins")
            .on_hover_text(
                "Show every declared input and output, not only the connected ones\n\
                 (double-click a node to expand just that one)",
            )
            .clicked()
        {
            let show = w.all_pins;
            if let Some(g) = &mut w.graph {
                g.set_all_expanded(show);
            }
        }
        qt::check(ui, slot(info_w), sid("wire-info"), &mut w.labels, "Wire info")
            .on_hover_text("Show each connection's parameter, delay and fire-once flag on the wire");
        let r = slot(find_w);
        let te = ui.put(
            r,
            egui::TextEdit::singleline(&mut w.search)
                .id(sid("find"))
                .hint_text("Find entity\u{2026}  (Ctrl+F)")
                .align(Align2::LEFT_CENTER)
                .margin(vec2(8.0, 4.0))
                .min_size(r.size()),
        );
        if w.focus_search {
            w.focus_search = false;
            te.request_focus();
            let mut state = egui::TextEdit::load_state(ui.ctx(), te.id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(w.search.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), te.id);
        }
        if te.changed() {
            w.on_search();
        }
        if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            w.frame_selected();
        }
        // The hint gives way when the window is narrow; the buttons do not.
        let left = Rect::from_min_max(pos2(bar.min.x + 10.0, bar.min.y), pos2(right, bar.max.y));
        if left.width() > 60.0 {
            let t = elided(ui.ctx(), HINT, &f, left.width(), false);
            ui.painter().text(left.left_center(), Align2::LEFT_CENTER, t, f, Color32::from_gray(0xaa));
            ui.interact(left, sid("hint"), Sense::hover()).on_hover_text(HINT);
        }
    }

    fn graph_view(&mut self, ui: &mut egui::Ui, r: Rect) {
        ui.painter().rect_filled(r, 0.0, GROUND);
        let resp = ui.interact(r, sid("view"), Sense::click_and_drag());
        self.ui.logic_graph.view = r;
        if std::mem::take(&mut self.ui.logic_graph.fit) {
            self.ui.logic_graph.frame_nodes(&BTreeSet::new(), 40.0);
        }
        // The zoom buttons, over the view's corner.
        let step = 36.0;
        for (i, (t, tip, factor)) in
            [("+", "Zoom in (mouse wheel)", 1.15), ("-", "Zoom out (mouse wheel)", 1.0 / 1.15)].into_iter().enumerate()
        {
            let b = Rect::from_min_size(pos2(r.max.x - 92.0 + i as f32 * step, r.min.y + 20.0), vec2(32.0, 32.0));
            if ui.interact(b, sid(("zoom", i)), Sense::click()).on_hover_text(tip).clicked() {
                self.ui.logic_graph.zoom_at(r, r.center(), factor);
            }
            let _ = t;
        }
        if self.ui.logic_graph.mouse(ui, r, &resp) {
            self.store_graph_places();
        }
        let w = &self.ui.logic_graph;
        let hover = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|_| resp.contains_pointer() && !matches!(w.drag, Drag::Move(_) | Drag::Band(..)))
            .and_then(|at| w.hit(r, at));
        match &hover {
            Some(Hit::Output(..) | Hit::Input(..)) => ui.set_cursor_icon(egui::CursorIcon::Crosshair),
            _ if resp.dragged_by(PointerButton::Middle) => ui.set_cursor_icon(egui::CursorIcon::Grabbing),
            _ => {}
        }
        w.draw(ui, r, hover.as_ref());
        for (i, t) in ["+", "-"].into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(r.max.x - 92.0 + i as f32 * step, r.min.y + 20.0), vec2(32.0, 32.0));
            let over = ui.rect_contains_pointer(b);
            ui.painter().rect_filled(b, 0.0, if over { Color32::from_rgb(0x44, 0x44, 0x4a) } else { Color32::from_rgb(0x33, 0x33, 0x38) });
            ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, Color32::from_gray(0x55)), StrokeKind::Inside);
            ui.painter().text(b.center(), Align2::CENTER_CENTER, t, FontId::new(18.0, FontFamily::Name("bold".into())), Color32::WHITE);
        }
        if let (Some(Hit::Wire(i)), Some(g), Drag::None) = (&hover, &w.graph, &w.drag) {
            let tip = g.describe(*i);
            resp.clone().on_hover_text_at_pointer(tip);
        }
        self.graph_menu(&resp);
    }

    /// The right-click menus of a node and a wire.
    fn graph_menu(&mut self, resp: &egui::Response) {
        #[derive(Clone, Copy)]
        enum Do {
            Delete(usize),
            Edit(usize),
            Pins(usize, bool),
            Clear(usize),
            Select(usize),
        }
        let mut what = None;
        let w = &self.ui.logic_graph;
        if let (Some(hit), Some(g)) = (&w.menu, &w.graph) {
            resp.context_menu(|ui| {
                crate::qt::menu(ui);
                qt::menu_strip(ui, qt::MENU_STRIP);
                let mut item = |ui: &mut egui::Ui, text: String, d: Do| {
                    if ui.button(text).clicked() {
                        what = Some(d);
                        ui.close();
                    }
                };
                match hit {
                    Hit::Wire(i) => {
                        item(ui, "Delete connection".into(), Do::Delete(*i));
                        item(ui, "Edit delay / parameter\u{2026}".into(), Do::Edit(*i));
                    }
                    h => {
                        let Some(i) = h.node() else { return };
                        let n = &g.nodes[i];
                        ui.add_enabled(false, egui::Button::new(format!("{}  [{}]", n.name, n.kind)));
                        ui.separator();
                        if n.show_all {
                            item(ui, "Show only connected pins".into(), Do::Pins(i, false));
                        } else {
                            item(ui, format!("Show all {} pins", n.inputs.len() + n.outputs.len()), Do::Pins(i, true));
                            let hidden = n.hidden_in() + n.hidden_out();
                            if hidden > 0 {
                                let s = if hidden == 1 { "" } else { "s" };
                                ui.add_enabled(
                                    false,
                                    egui::Button::new(format!("({hidden} pin{s} hidden \u{2014} double-click the node to expand)")),
                                );
                            }
                        }
                        ui.separator();
                        item(ui, "Clear all connections from this node".into(), Do::Clear(i));
                        item(ui, "Select in editor".into(), Do::Select(i));
                    }
                }
            });
        }
        let w = &mut self.ui.logic_graph;
        let Some(g) = &mut w.graph else { return };
        match what {
            Some(Do::Delete(i)) => {
                g.remove_wires(vec![i]);
                w.wires.clear();
                w.changed();
            }
            Some(Do::Edit(i)) => {
                let c = g.wires[i].connection();
                let shown = (c.delay.clamp(0.0, 999.0) * 100.0).round() / 100.0;
                w.edit = Some(EditWire { wire: i, parameter: c.parameter, delay: shown, shown, once: c.fire_once });
            }
            Some(Do::Pins(i, show)) => g.set_show_all(i, show),
            Some(Do::Clear(i)) => {
                let which = g.wires_of(i);
                if !which.is_empty() {
                    g.remove_wires(which);
                    w.wires.clear();
                    w.changed();
                }
            }
            Some(Do::Select(i)) => {
                let o = g.nodes[i].object;
                self.edit(Command::Select(vec![o]));
            }
            None => {}
        }
        if what.is_some() {
            self.ui.logic_graph.menu = None;
        }
    }

    /// The inputs of the node a wire was dropped on (`_quick_connect`).
    fn graph_quick_connect(&mut self, ctx: &egui::Context) {
        let w = &mut self.ui.logic_graph;
        let (Some(q), Some(g)) = (&mut w.quick, &mut w.graph) else { return };
        let n = &g.nodes[q.dst];
        let used: Vec<bool> =
            n.inputs.iter().map(|t| g.wires.iter().any(|x| x.dst == q.dst && x.input == *t)).collect();
        let defs = logic_graph::registry().get_inputs(&n.kind);
        let mut chosen = None;
        let area = egui::Area::new(sid("quick")).order(egui::Order::Foreground).fixed_pos(q.at).constrain(true).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(180.0);
                ui.add_enabled(false, egui::Button::new(format!("{}  \u{2192}  {}", q.output, n.name)));
                ui.separator();
                egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    for (t, used) in n.inputs.iter().zip(used) {
                        let b = ui.add(egui::Button::selectable(false, if used { format!("\u{25cf} {t}") } else { format!("    {t}") }));
                        let about = defs.iter().find(|d| d.name == *t).map(|d| d.description.as_str());
                        let own = || fio_sim::gui::GUI_INPUTS.iter().find(|i| i.0 == t).map(|i| i.1);
                        let about = about.or_else(own).unwrap_or("");
                        let b = if about.is_empty() { b } else { b.on_hover_text(about) };
                        if b.clicked() {
                            chosen = Some(t.clone());
                        }
                    }
                });
            });
        });
        let away = ctx.input(|i| i.pointer.any_pressed()) && !area.response.contains_pointer() && !q.fresh;
        q.fresh = false;
        let shut = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) || away;
        if let Some(input) = chosen {
            let (src, output, dst) = (q.src, q.output.clone(), q.dst);
            w.quick = None;
            if g.connect(src, &output, dst, &input, "", 0.0, false) {
                w.changed();
            }
        } else if shut {
            w.quick = None;
        }
    }

    /// `_ConnectionEditDialog`.
    fn graph_edit_dialog(&mut self, ctx: &egui::Context) {
        let w = &mut self.ui.logic_graph;
        let Some(d) = &mut w.edit else { return };
        let mut result = None;
        egui::Modal::new(sid("edit-wire")).show_child_dialog(ctx, |ui| {
            ui.set_min_width(340.0);
            ui.label(egui::RichText::new("Edit Connection").strong());
            ui.add_space(8.0);
            egui::Grid::new(sid("edit-form")).num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| {
                ui.label("Parameter:");
                ui.add(
                    egui::TextEdit::singleline(&mut d.parameter)
                        .hint_text("Optional value passed to input")
                        .margin(vec2(8.0, 5.0))
                        .desired_width(240.0),
                );
                ui.end_row();
                ui.label("Delay:");
                ui.add(egui::DragValue::new(&mut d.delay).range(0.0..=999.0).speed(0.1).fixed_decimals(2).suffix(" sec"));
                ui.end_row();
                ui.label("");
                let (r, _) = ui.allocate_exact_size(vec2(260.0, 26.0), Sense::hover());
                qt::check(ui, r, sid("edit-once"), &mut d.once, "Fire once per play session");
                ui.end_row();
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (t, ok) in [("OK", true), ("Cancel", false)] {
                    let (r, _) = ui.allocate_exact_size(vec2(84.0, 28.0), Sense::hover());
                    if qt::button(ui, r, sid(("edit", t)), t, ok).clicked() {
                        result = Some(ok);
                    }
                }
            });
        });
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                result = Some(false);
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                result = Some(true);
            }
        });
        let Some(ok) = result else { return };
        ctx.memory_mut(|m| m.stop_text_input());
        let d = w.edit.take().expect("the dialog");
        let Some(g) = w.graph.as_mut().filter(|_| ok) else { return };
        // A finer delay than the dialog shows is kept unless it is changed.
        let typed = (d.delay * 100.0).round() / 100.0;
        let delay = if typed == d.shown { g.wires[d.wire].connection().delay } else { typed };
        if g.edit_wire(d.wire, d.parameter.trim(), delay, d.once) {
            w.changed();
        }
    }

    fn graph_status(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter();
        p.rect_filled(r, 0.0, Color32::from_rgb(0x1a, 0x1a, 0x1e));
        p.hline(r.x_range(), r.min.y, Stroke::new(1.0, Color32::from_rgb(0x2a, 0x2a, 0x34)));
        let f = qt::font(ui);
        let room = Rect::from_min_max(r.min + vec2(10.0, 0.0), r.max - vec2(20.0, 0.0));
        let w = &mut self.ui.logic_graph;
        let t = elided(ui.ctx(), &w.status, &f, room.width(), false);
        let resp = ui.interact(room, sid("status"), if w.notice { Sense::click() } else { Sense::hover() });
        let ink = Color32::from_gray(if w.notice && resp.hovered() { 0xdd } else { 0x99 });
        ui.painter().text(room.left_center(), Align2::LEFT_CENTER, &t, f, ink);
        let resp = if w.notice { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        let resp = if t == w.status { resp } else { resp.on_hover_text(&w.status) };
        if resp.clicked() && w.notice {
            let lines = w.graph.as_ref().map(|g| g.undrawable_report(&self.ed.world)).unwrap_or_default();
            w.ask = Some(Ask::NotShown(lines));
        }
    }

    fn graph_ask(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.ui.logic_graph.ask.take() else { return };
        match ask {
            Ask::Reload => match message(
                ctx,
                "Reload Graph?",
                "You have unsaved changes. Reloading will discard them. Continue?",
                &["Yes", "No"],
            ) {
                Some(0) => self.build_logic_graph(ctx, false),
                Some(_) => {}
                None => self.ui.logic_graph.ask = Some(ask),
            },
            Ask::Close => match message(
                ctx,
                "Unsaved Changes",
                "You have unsaved changes in the logic graph. Apply them before closing?",
                &["Apply", "Discard", "Cancel"],
            ) {
                Some(0) => {
                    self.apply_logic_graph();
                    self.close_logic_graph();
                }
                Some(1) => self.close_logic_graph(),
                Some(_) => {}
                None => self.ui.logic_graph.ask = Some(ask),
            },
            Ask::NotShown(lines) => {
                let mut text = "These connections are in the map but cannot be drawn.\n\
                                They are left untouched when you press Apply.\n\n"
                    .to_string();
                text += &lines[..lines.len().min(40)].join("\n");
                if lines.len() > 40 {
                    text += &format!("\n\u{2026} and {} more", lines.len() - 40);
                }
                if message(ctx, "Connections not shown", &text, &["OK"]).is_none() {
                    self.ui.logic_graph.ask = Some(Ask::NotShown(lines));
                }
            }
        }
    }
}

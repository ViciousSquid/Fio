//! The tool strip down the right of the window, as the Python editor's
//! (`editor/ui.py` `create_tool_toolbar`): the base tools (Select, Brush)
//! and the component modes, the editing actions, the procedural and view
//! tools. Each button is the icon over a 3 px strip, sized from
//! `[Display] big_toolbar_buttons` (`TOOLBAR_ICON_SIZES`). Play is not on it,
//! but in the bottom bar ([`App::play_button`]). In the editor's one look, a toggled tool's strip
//! is the accent and every other strip is neutral, rather than Python's
//! three group colours. Buttons whose tool the native editor does not have
//! yet are drawn dimmed and say so.
//!
//! Icons come from `assets/*.png` (loose or in `editor.fiopak`) and are
//! decoded once, on first draw.

use super::*;
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke};
use std::collections::HashMap;
use fio_app::docks::ToolbarPlace;
use fio_editor::component::ComponentMode as CM;

/// `TOOLBAR_ICON_SIZES`, by big buttons.
pub(super) fn icon_size(big: bool) -> f32 {
    if big { 40.0 } else { 26.0 }
}

/// The Play button's width, and the least it shrinks to in a narrow window.
const PLAY_WIDTH: f32 = 310.0;
const PLAY_LEAST: f32 = 110.0;

/// The least room on either side of it.
const PLAY_GAP: f32 = 12.0;

/// The bar's length that has the fields and Play whole, one clear of the other.
pub(super) fn least_bar(fields: f32) -> f32 {
    fields + 2.0 * PLAY_GAP + PLAY_LEAST
}

/// Where Play is in the bottom bar: in the middle of the room right of its
/// fields, which end at `fields`; whole, at the bar's end, where there is none.
pub(super) fn play_rect(bar: Rect, fields: f32) -> Rect {
    let room = bar.right() - fields;
    let width = PLAY_WIDTH.min(room - 2.0 * PLAY_GAP).max(PLAY_LEAST);
    let left = (bar.right() - (room + width) / 2.0).round().min(bar.right() - width);
    Rect::from_min_max(pos2(left, bar.top()), pos2(left + width, bar.bottom()))
}

/// Qt toolbar spacing between items, and a separator's extent.
const GAP: f32 = 4.0;
const SEPARATOR: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum T {
    Select,
    Brush,
    Vertex,
    Edge,
    Face,
    Room,
    Hollow,
    Clone,
    Subtract,
    Scissor,
    Cutscenes,
    Procedural,
    Curves,
    Visgroups,
    Grid3D,
    Surface,
}

enum Slot {
    /// icon, tooltip, what, toggles (a strip that lights when on)
    Button(&'static str, &'static str, T, bool),
    Sep,
}

const SLOTS: &[Slot] = &[
    Slot::Button(
        "assets/select.png",
        "Select tool (1 or Shift+A)\nDrag a box to marquee-select; click empty space to deselect",
        T::Select,
        true,
    ),
    Slot::Button(
        "assets/box.png",
        "Brush tool (2 or Shift+B)\nDrag in a 2D view to create geometry\n(Shift+click selects a brush)",
        T::Brush,
        true,
    ),
    Slot::Button("assets/comp_vertex.png", "Vertex mode (3 or Shift+V)\nDrag a corner of the selected brush", T::Vertex, true),
    Slot::Button("assets/comp_edge.png", "Edge mode (4 or Shift+E)\nDrag an edge of the selected brush", T::Edge, true),
    Slot::Button(
        "assets/comp_face.png",
        "Face mode (5 or Shift+F)\nDrag a face to move its plane; Ctrl-drag shears it",
        T::Face,
        true,
    ),
    Slot::Sep,
    Slot::Button("assets/room.png", "Room (Hollow + Lights)", T::Room, false),
    Slot::Button("assets/hollow.png", "Hollow", T::Hollow, false),
    Slot::Button("assets/clone.png", "Clone", T::Clone, false),
    Slot::Button("assets/subtract.png", "Subtract", T::Subtract, false),
    Slot::Button(
        "assets/scissor.png",
        "Scissor / Clip (X)\nClick two points, Enter cuts and keeps one side\nShift+Enter splits the brush in two, keeping both",
        T::Scissor,
        true,
    ),
    Slot::Sep,
    Slot::Button("assets/sprites/logic_camera.png", "Cutscenes", T::Cutscenes, true),
    Slot::Button("assets/terrain.png", "Procedural Tools", T::Procedural, true),
    Slot::Button("assets/curves.png", "Curves\nMake and edit curved surfaces (patches)", T::Curves, false),
    Slot::Button("assets/eye.png", "Visgroups & Cordon", T::Visgroups, true),
    Slot::Button("assets/b_grid.png", "Toggle 3D Grid (G)", T::Grid3D, true),
    Slot::Sep,
    // (Its icon is drawn, as the Asset Browser's are.)
    Slot::Button("", "Surface Inspector (T)\nPlace, scale and turn the textures of a face or a brush", T::Surface, true),
];

const PLAY_ICON: &str = "assets/b_test.png";
/// The Play button: green to start, red while a Play runs; dark until the
/// pointer is on it, then Python's bright one.
const PLAY_GREEN: [Color32; 2] = [Color32::from_rgb(0x12, 0x5c, 0x29), Color32::from_rgb(0x22, 0xb1, 0x4c)];
const STOP_RED: [Color32; 2] = [Color32::from_rgb(0x72, 0x18, 0x18), Color32::from_rgb(0xD3, 0x2F, 0x2F)];
/// Seconds to go from one to the other, and for the light to cross it.
const PLAY_FADE: f32 = 0.3;
const PLAY_SHIMMER: f64 = 0.65;

/// A band of light leaning across `r`, `t` (0 to 1) of its way over.
fn shimmer(painter: &egui::Painter, r: Rect, t: f32) {
    const HALF: f32 = 24.0;
    const LEAN: f32 = 9.0;
    let reach = HALF + LEAN;
    let x = egui::lerp(r.left() - reach..=r.right() + reach, t);
    let mut mesh = egui::Mesh::default();
    for (dx, a) in [(-HALF, 0), (0.0, 110), (HALF, 0)] {
        mesh.colored_vertex(pos2(x + dx + LEAN, r.top()), Color32::from_white_alpha(a));
        mesh.colored_vertex(pos2(x + dx - LEAN, r.bottom()), Color32::from_white_alpha(a));
    }
    for k in [0, 2] {
        mesh.add_triangle(k, k + 1, k + 2);
        mesh.add_triangle(k + 1, k + 2, k + 3);
    }
    painter.with_clip_rect(r).add(egui::Shape::mesh(mesh));
}

/// Decoded toolbar icons, by asset path (None: missing or unreadable).
#[derive(Default)]
pub(crate) struct Icons {
    tex: HashMap<&'static str, Option<egui::TextureHandle>>,
    assets: Option<fio_sim::assets::Assets>,
}

impl Icons {
    pub(crate) fn get(&mut self, ctx: &egui::Context, root: &std::path::Path, path: &'static str) -> Option<egui::TextureHandle> {
        if let Some(t) = self.tex.get(path) {
            return t.clone();
        }
        let assets = self.assets.get_or_insert_with(|| fio_sim::assets::Assets::new(root));
        let t = assets
            .bytes(path)
            .and_then(|b| crate::settings_ui::png_rgba(&b))
            .map(|img| ctx.load_texture(path, img, egui::TextureOptions::LINEAR));
        self.tex.insert(path, t.clone());
        t
    }
}

/// A drag of the strip by its grip: where on the grip it was taken.
#[derive(Clone, Copy)]
pub(crate) struct GripDrag {
    grab: egui::Vec2,
}

/// The grip's depth along the strip (Qt's toolbar handle).
const GRIP: f32 = 10.0;

/// The strip as drawn: where, and its buttons' size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Strip {
    pub place: ToolbarPlace,
    icon: f32,
}

/// A strip's length along its run.
fn run_length(icon: f32, vertical: bool) -> f32 {
    let mut n = GAP / 2.0 + GRIP;
    for slot in SLOTS {
        n += match slot {
            Slot::Sep => SEPARATOR,
            // A button is icon + 8 tall and icon + 4 wide.
            Slot::Button(..) => icon + if vertical { 8.0 } else { 4.0 } + GAP,
        };
    }
    n
}

/// The least room, along its run, a strip needs with default-size buttons.
pub(crate) fn least_run(vertical: bool) -> f32 {
    run_length(icon_size(false), vertical)
}

impl Strip {
    /// The strip asked for, made to fit `room` with every button in it:
    /// large buttons shrink, never below the default size; a strip whose
    /// default buttons do not fit runs the other way (a docked one along
    /// the top).
    pub(super) fn fitted(asked: ToolbarPlace, big: bool, room: egui::Vec2) -> Strip {
        let along = |vertical: bool| if vertical { room.y } else { room.x };
        let fits = |vertical: bool| least_run(vertical) <= along(vertical);
        let v = asked.vertical();
        let place = if fits(v) || (!v && !fits(true)) {
            asked
        } else {
            match asked {
                ToolbarPlace::Right => ToolbarPlace::Top,
                ToolbarPlace::Top | ToolbarPlace::Bottom => ToolbarPlace::Right,
                ToolbarPlace::Floating { x, y, vertical } => ToolbarPlace::Floating { x, y, vertical: !vertical },
            }
        };
        let v = place.vertical();
        let (small, large) = (icon_size(false), icon_size(big));
        let (lo, hi) = (least_run(v), run_length(large, v));
        let t = if hi > lo { ((along(v) - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
        let icon = (small + (large - small) * t).floor();
        Strip { place, icon }
    }

    /// Its thickness across its run.
    fn width(&self) -> f32 {
        self.icon + 16.0 + 2.0
    }

    /// Its size as a window of its own.
    fn size(&self) -> egui::Vec2 {
        let v = self.place.vertical();
        let l = run_length(self.icon, v);
        if v { vec2(self.width(), l) } else { vec2(l, self.width()) }
    }
}

impl App {
    /// The strip as it is drawn in `area` (between the menu and status bars;
    /// a floating one has the whole window).
    pub(super) fn strip(&self, asked: ToolbarPlace, area: Rect, ctx: &egui::Context) -> Strip {
        let room = if matches!(asked, ToolbarPlace::Floating { .. }) { ctx.content_rect() } else { area };
        Strip::fitted(asked, self.ui.settings.big_toolbar_buttons, room.size())
    }

    fn tool_on(&self, t: T) -> bool {
        match t {
            // Of the first five one is lit: a component mode takes the light
            // off the base tool.
            T::Select => self.ed.manip.mode == CM::Object && self.ui.tool == Tool::Select,
            T::Brush => self.ed.manip.mode == CM::Object && self.ui.tool == Tool::Brush,
            T::Vertex => self.ed.manip.mode == CM::Vertex,
            T::Edge => self.ed.manip.mode == CM::Edge,
            T::Face => self.ed.manip.mode == CM::Face,
            T::Scissor => self.ed.manip.clip.is_some(),
            T::Visgroups => self.ui.visgroups.open,
            T::Procedural => self.ui.terrain.open || self.ui.procedural.open,
            T::Grid3D => self.ui.ground_grid,
            T::Cutscenes => self.ui.cutscene.open,
            T::Curves => self.ui.curves.open,
            T::Surface => self.ui.surface.open,
            _ => false,
        }
    }

    /// Whether the native editor has this tool yet.
    fn tool_works(t: T) -> bool {
        matches!(t, T::Select | T::Brush | T::Vertex | T::Edge | T::Face | T::Scissor | T::Room | T::Hollow | T::Grid3D | T::Subtract | T::Clone | T::Cutscenes | T::Visgroups | T::Procedural | T::Curves | T::Surface)
    }

    fn tool_click(&mut self, t: T) {
        match t {
            T::Select => self.set_tool(Tool::Select),
            T::Brush => self.set_tool(Tool::Brush),
            T::Vertex => self.set_component_mode(CM::Vertex),
            T::Edge => self.set_component_mode(CM::Edge),
            T::Face => self.set_component_mode(CM::Face),
            T::Scissor => self.toggle_clip(),
            T::Clone => self.clone_sel(),
            T::Grid3D => self.ui.ground_grid = !self.ui.ground_grid,
            T::Room => self.ask_walls(true),
            T::Hollow => self.ask_walls(false),
            T::Subtract => self.subtract_brush(),
            T::Visgroups => self.toggle_visgroups(),
            T::Cutscenes => self.open_cutscene_wizard(),
            T::Curves => self.set_curves_panel(true),
            T::Surface => self.toggle_surface_inspector(),
            _ => {}
        }
    }

    /// The strip where `docks.toolbar` puts it: a panel along the right,
    /// top or bottom (called in Qt's panel order), or a floating window.
    pub(super) fn tool_strip_panel(&mut self, ui: &mut egui::Ui, edge: ToolbarPlace, strip: Strip) {
        if strip.place != edge {
            return;
        }
        let w = strip.width();
        let panel = match edge {
            ToolbarPlace::Right => egui::Panel::right("tools"),
            ToolbarPlace::Top => egui::Panel::top("tools"),
            ToolbarPlace::Bottom => egui::Panel::bottom("tools"),
            ToolbarPlace::Floating { .. } => return,
        };
        panel
            .frame(egui::Frame::NONE.fill(crate::qt::p().backdrop))
            .exact_size(w)
            .resizable(false)
            .show_separator_line(false)
            .show(ui, |ui| {
                let r = ui.available_rect_before_wrap();
                self.tool_strip(ui, r, strip);
            });
    }

    /// A floating strip: its own small window, moved by its grip.
    pub(super) fn tool_strip_floating(&mut self, ctx: &egui::Context, strip: Strip) {
        let ToolbarPlace::Floating { x, y, .. } = strip.place else {
            return;
        };
        let size = strip.size();
        let screen = ctx.content_rect();
        // Kept on screen.
        let min = pos2(x.clamp(screen.left(), (screen.right() - size.x).max(screen.left())), y.clamp(screen.top(), (screen.bottom() - size.y).max(screen.top())));
        egui::Area::new(egui::Id::NULL.with(egui::IdSalt::new("tools-floating")))
            .order(egui::Order::Foreground)
            .fixed_pos(min)
            .show(ctx, |ui| {
                let r = Rect::from_min_size(min, size);
                ui.painter().rect_filled(r, 0.0, crate::qt::p().backdrop);
                ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, crate::qt::p().popup_border), egui::StrokeKind::Inside);
                ui.allocate_rect(r, Sense::hover());
                self.tool_strip(ui, r, strip);
            });
    }

    /// The strip's buttons along `full` (top to bottom, or left to right).
    fn tool_strip(&mut self, ui: &mut egui::Ui, full: Rect, strip: Strip) {
        let q = crate::qt::p();
        let Strip { place, icon } = strip;
        let vertical = place.vertical();
        let (bw, bh) = (icon + 4.0, icon + 8.0);
        // Along the run (a) and across it (c).
        let c_mid = if vertical { full.center().x } else { full.center().y };
        let mut a = if vertical { full.top() } else { full.left() } + GAP / 2.0;
        let at = |a: f32, c: f32, len: f32, thick: f32| -> Rect {
            if vertical {
                Rect::from_min_size(pos2(c - thick / 2.0, a), vec2(thick, len))
            } else {
                Rect::from_min_size(pos2(a, c - thick / 2.0), vec2(len, thick))
            }
        };
        let playing = self.playing();
        let ctx = ui.ctx().clone();

        // The grip: dotted, as Qt's toolbar handle; drag it to move the strip.
        let grip = at(a, c_mid, GRIP, bw);
        a += GRIP;
        let gid = egui::Id::NULL.with(egui::IdSalt::new("tools-grip"));
        let gresp = ui.interact(grip, gid, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Grab);
        // Right-click: move the strip to an edge at once (the 2D views'
        // menu look, its orange strip along the top).
        gresp.context_menu(|ui| {
            crate::qt::menu(ui);
            for (label, place) in [("Top", ToolbarPlace::Top), ("Right", ToolbarPlace::Right)] {
                let here = self.ui.docks.toolbar == place;
                if ui.add(egui::Button::new(label).selected(here)).clicked() {
                    self.ui.docks.toolbar = place;
                    self.ui.tool_drag = None;
                    ui.close();
                }
            }
            crate::qt::menu_strip(ui, crate::qt::MENU_STRIP);
        });
        for k in 0..4 {
            let t = (k as f32 + 0.5) / 4.0;
            let (p1, p2) = if vertical {
                (pos2(grip.left() + bw * t, grip.center().y - 2.0), pos2(grip.left() + bw * t, grip.center().y + 2.0))
            } else {
                (pos2(grip.center().x - 2.0, grip.top() + bw * t), pos2(grip.center().x + 2.0, grip.top() + bw * t))
            };
            ui.painter().circle_filled(p1, 1.0, q.note);
            ui.painter().circle_filled(p2, 1.0, q.note);
        }
        if gresp.drag_started() {
            if let Some(p) = gresp.interact_pointer_pos() {
                self.ui.tool_drag = Some(GripDrag { grab: p - full.min });
            }
        }

        for (i, slot) in SLOTS.iter().enumerate() {
            match *slot {
                Slot::Sep => {
                    let m = a + SEPARATOR / 2.0 - GAP / 2.0;
                    let st = Stroke::new(1.0, q.popup_border);
                    if vertical {
                        ui.painter().hline(c_mid - bw / 2.0..=c_mid + bw / 2.0, m, st);
                    } else {
                        ui.painter().vline(m, c_mid - bh / 2.0..=c_mid + bh / 2.0, st);
                    }
                    a += SEPARATOR;
                }
                Slot::Button(path, tip, t, toggles) => {
                    let r = if vertical { at(a, c_mid, bh, bw) } else { at(a, c_mid, bw, bh) };
                    a += if vertical { bh } else { bw } + GAP;
                    let works = Self::tool_works(t) && !playing;
                    let id = egui::Id::NULL.with(egui::IdSalt::new(("tool", i)));
                    let resp = ui.interact(r, id, if works { Sense::click() } else { Sense::hover() });
                    let on = self.tool_on(t);
                    let fill = if works && resp.hovered() {
                        q.field_hover
                    } else if on {
                        q.field_down
                    } else {
                        q.field
                    };
                    let p = ui.painter();
                    p.rect_filled(r, 0.0, fill);
                    let strip = if toggles && on { q.accent } else { q.off_border };
                    p.rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - 3.0), r.max), 0.0, strip);
                    if t == T::Surface {
                        let c = pos2(r.center().x, r.top() + 1.0 + icon / 2.0);
                        let mut p = ui.painter().with_clip_rect(r);
                        p.multiply_opacity(if works { 1.0 } else { 0.35 });
                        crate::ui::asset_browser_ui::magnifier(&p, c, icon * 0.32);
                    } else if let Some(tex) = self.ui.icons.get(&ctx, &self.root, path) {
                        let ir = Rect::from_min_size(pos2(r.center().x - icon / 2.0, r.top() + 1.0), vec2(icon, icon));
                        let tint = if works { Color32::WHITE } else { Color32::from_white_alpha(90) };
                        ui.painter().image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
                    }
                    let tip = if works { tip.to_string() } else { format!("{tip}\n\n{NOT_YET_TOOL}") };
                    let resp = resp.on_hover_text(tip);
                    if t == T::Procedural {
                        // Two tools behind one button, as Python's.
                        egui::Popup::menu(&resp).show(|ui| {
                            crate::qt::menu(ui);
                            if ui.button("Terrain Editor").clicked() {
                                self.toggle_terrain_editor();
                            }
                            if ui.button("Procedural Map Generator").clicked() {
                                self.toggle_procedural();
                            }
                            crate::qt::menu_strip(ui, crate::qt::MENU_STRIP);
                        });
                    } else if resp.clicked() {
                        self.tool_click(t);
                    }
                }
            }
        }
    }

    /// Play (Stop, while it runs), filling `r` of the bottom bar.
    pub(super) fn play_button(&mut self, ui: &mut egui::Ui, r: Rect) {
        const ICON: f32 = 20.0;
        const GAP: f32 = 6.0;
        let playing = self.playing();
        let id = egui::Id::NULL.with(egui::IdSalt::new("tool-play"));
        let resp = ui.interact(r, id, Sense::click());
        let ctx = ui.ctx().clone();
        let [dark, bright] = if playing { STOP_RED } else { PLAY_GREEN };
        let lit = ctx.animate_bool_with_time(id, resp.hovered(), PLAY_FADE);
        let ease = lit * lit * (3.0 - 2.0 * lit);
        ui.painter().rect_filled(r, 0.0, dark.lerp_to_gamma(bright, ease));
        // The light crosses once each time the pointer comes onto it.
        let now = ctx.input(|i| i.time);
        let since = ctx.data_mut(|d| {
            let (over, began) = d.get_temp::<(bool, f64)>(id).unwrap_or((false, f64::NEG_INFINITY));
            let began = if resp.hovered() && !over { now } else { began };
            d.insert_temp(id, (resp.hovered(), began));
            now - began
        });
        if since < PLAY_SHIMMER {
            shimmer(ui.painter(), r, (since / PLAY_SHIMMER) as f32);
            ctx.request_repaint();
        }
        let font = egui::FontId::new(16.0, egui::FontFamily::Name("bold".into()));
        let font = if ctx.fonts(|f| f.families().contains(&font.family)) { font } else { egui::FontId::proportional(16.0) };
        let galley = ui.painter().layout_no_wrap(if playing { "Stop" } else { "Play" }.into(), font, Color32::WHITE);
        let left = r.center().x - (ICON + GAP + galley.size().x) / 2.0;
        if let Some(tex) = self.ui.icons.get(&ctx, &self.root, PLAY_ICON) {
            let ir = Rect::from_center_size(pos2(left + ICON / 2.0, r.center().y), vec2(ICON, ICON));
            ui.painter().image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        let ty = r.center().y - galley.size().y / 2.0;
        ui.painter().galley(pos2(left + ICON + GAP, ty), galley, Color32::WHITE);
        let tip = if playing { "Stop and go back to editing (F5)" } else { "Drop in and play (F5)" };
        if resp.on_hover_text(tip).clicked() {
            self.toggle_play();
        }
    }

    /// A grip drag in progress: an outline where the strip would go; on
    /// release, docked at an edge near the pointer or floating there.
    pub(super) fn tool_strip_drag(&mut self, ctx: &egui::Context, area: Rect) {
        let Some(drag) = self.ui.tool_drag else { return };
        let Some(p) = ctx.pointer_latest_pos() else { return };
        let was = self.ui.docks.toolbar;
        let target = ToolbarPlace::drop_at(p, area, was);
        let strip = self.strip(target, area, ctx);
        let w = strip.width();
        let ghost = match strip.place {
            ToolbarPlace::Right => Rect::from_min_max(pos2(area.right() - w, area.top()), area.max),
            ToolbarPlace::Top => Rect::from_min_max(area.min, pos2(area.right(), area.top() + w)),
            ToolbarPlace::Bottom => Rect::from_min_max(pos2(area.left(), area.bottom() - w), area.max),
            ToolbarPlace::Floating { .. } => Rect::from_min_size(p - drag.grab, strip.size()),
        };
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::NULL.with(egui::IdSalt::new("tools-ghost"))));
        painter.rect_stroke(ghost, 0.0, Stroke::new(2.0, crate::qt::p().accent), egui::StrokeKind::Inside);
        if ctx.input(|i| i.pointer.any_released()) {
            self.ui.docks.toolbar = match target {
                ToolbarPlace::Floating { vertical, .. } => {
                    let m = p - drag.grab;
                    ToolbarPlace::Floating { x: m.x, y: m.y, vertical }
                }
                t => t,
            };
            self.ui.tool_drag = None;
        }
    }
}

const NOT_YET_TOOL: &str = "Not in the native editor yet";

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT: ToolbarPlace = ToolbarPlace::Right;

    /// Every button inside the room, none smaller than the default.
    #[track_caller]
    fn all_in(s: Strip, room: egui::Vec2) {
        let size = s.size();
        assert!(size.x <= room.x && size.y <= room.y, "{s:?} is {size:?} in {room:?}");
        assert!(s.icon >= icon_size(false), "{s:?}");
    }

    #[test]
    fn a_strip_always_fits_its_room() {
        for big in [false, true] {
            for place in [RIGHT, ToolbarPlace::Top, ToolbarPlace::Bottom, ToolbarPlace::Floating { x: 0.0, y: 0.0, vertical: true }] {
                for w in (600..2600).step_by(37) {
                    for h in (300..1600).step_by(31) {
                        let room = vec2(w as f32, h as f32);
                        all_in(Strip::fitted(place, big, room), room);
                    }
                }
            }
        }
    }

    #[test]
    fn play_is_centred_in_its_room_and_never_off_the_bar() {
        let bar = |w: f32| Rect::from_min_size(pos2(10.0, 0.0), vec2(w, 30.0));
        let r = play_rect(bar(1260.0), 676.0);
        assert_eq!((r.width(), r.center().x), (310.0, (676.0 + 1270.0) / 2.0));
        for w in 300..2000 {
            let (b, r) = (bar(w as f32), play_rect(bar(w as f32), 676.0));
            assert!(r.width() >= PLAY_LEAST && b.contains_rect(r), "{w}: {r:?}");
            // Never over the fields, in a window as wide as it has to be.
            assert!(b.right() < least_bar(676.0) || r.left() >= 676.0 + PLAY_GAP - 1.0, "{w}: {r:?}");
        }
    }

    #[test]
    fn large_buttons_shrink_then_the_strip_lies_down() {
        let at = |big, h: f32| Strip::fitted(RIGHT, big, vec2(1280.0, h));
        assert_eq!(at(true, 1200.0).icon, icon_size(true));
        let mid = at(true, 700.0);
        assert!(mid.place == RIGHT && mid.icon > 26.0 && mid.icon < 40.0, "{mid:?}");
        let least = least_run(true);
        // Fio's own window as it opens, 800 high, between its two bars.
        assert!(least <= 716.0, "{least}");
        assert_eq!(at(true, least), at(false, least));
        assert_eq!(at(false, least).place, RIGHT);
        assert_eq!(at(false, least - 1.0).place, ToolbarPlace::Top);
    }
}

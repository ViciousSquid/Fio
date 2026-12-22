//! The tool strip down the right of the window, as the Python editor's
//! (`editor/ui.py` `create_tool_toolbar`): the base tools (Select, Brush)
//! and the component modes, the editing actions, the procedural and view
//! tools, then Play. Each button is the icon over a 3 px strip, sized from
//! `[Display] big_toolbar_buttons` (`TOOLBAR_ICON_SIZES`,
//! `PLAY_BUTTON_LENGTHS`). In the editor's one look, a toggled tool's strip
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

/// `TOOLBAR_ICON_SIZES` and `PLAY_BUTTON_LENGTHS`, by big buttons.
pub(super) fn metrics(big: bool) -> (f32, f32) {
    if big {
        (40.0, 250.0)
    } else {
        (26.0, 110.0)
    }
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
];

const PLAY_ICON: &str = "assets/b_test.png";
/// Python's Play button: green to start, red while a Play runs.
const PLAY_GREEN: Color32 = Color32::from_rgb(0x22, 0xb1, 0x4c);
const PLAY_GREEN_HOVER: Color32 = Color32::from_rgb(0x28, 0xd1, 0x57);
const STOP_RED: Color32 = Color32::from_rgb(0xC6, 0x28, 0x28);
const STOP_RED_HOVER: Color32 = Color32::from_rgb(0xD3, 0x2F, 0x2F);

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

/// The strip as drawn: where, and its buttons' and Play's size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Strip {
    pub place: ToolbarPlace,
    icon: f32,
    play_len: f32,
}

/// A strip's length along its run.
fn run_length(icon: f32, play_len: f32, vertical: bool) -> f32 {
    let mut n = GAP / 2.0 + GRIP;
    for slot in SLOTS {
        n += match slot {
            Slot::Sep => SEPARATOR,
            // A button is icon + 8 tall and icon + 4 wide.
            Slot::Button(..) => icon + if vertical { 8.0 } else { 4.0 } + GAP,
        };
    }
    n + play_len
}

/// The least room, along its run, a strip needs with default-size buttons.
pub(crate) fn least_run(vertical: bool) -> f32 {
    let (icon, play) = metrics(false);
    run_length(icon, play, vertical)
}

impl Strip {
    /// The strip asked for, made to fit `room` with every button in it:
    /// large buttons shrink, never below the default size; a strip whose
    /// default buttons do not fit runs the other way (a docked one along
    /// the top). Where neither fits it lies down, and Play gives up its label's room.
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
        let (small, large) = (metrics(false), metrics(big));
        let (lo, hi) = (least_run(v), run_length(large.0, large.1, v));
        let t = if hi > lo { ((along(v) - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
        let icon = (small.0 + (large.0 - small.0) * t).floor();
        let play = small.1 + (large.1 - small.1) * t;
        let play_len = play.min(along(v) - run_length(icon, 0.0, v)).max(icon + 8.0).floor();
        Strip { place, icon, play_len }
    }

    /// Its thickness across its run.
    fn width(&self) -> f32 {
        self.icon + 16.0 + 2.0
    }

    /// Its size as a window of its own.
    fn size(&self) -> egui::Vec2 {
        let v = self.place.vertical();
        let l = run_length(self.icon, self.play_len, v);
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
            _ => false,
        }
    }

    /// Whether the native editor has this tool yet.
    fn tool_works(t: T) -> bool {
        matches!(t, T::Select | T::Brush | T::Vertex | T::Edge | T::Face | T::Scissor | T::Room | T::Hollow | T::Grid3D | T::Subtract | T::Clone | T::Cutscenes | T::Visgroups | T::Procedural | T::Curves)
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
        let Strip { place, icon, play_len } = strip;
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
                    if let Some(tex) = self.ui.icons.get(&ctx, &self.root, path) {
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

        // Play: along the run, its icon and label turned a quarter clockwise
        // when the strip is vertical (`RotatablePlayButton`).
        let r = at(a, c_mid, play_len, icon + 16.0);
        let resp = ui.interact(r, egui::Id::NULL.with(egui::IdSalt::new("tool-play")), Sense::click());
        let (base, hover) = if playing { (STOP_RED, STOP_RED_HOVER) } else { (PLAY_GREEN, PLAY_GREEN_HOVER) };
        ui.painter().rect_filled(r, 0.0, if resp.hovered() { hover } else { base });
        let label = match playing {
            _ if play_len < metrics(false).1 * 0.8 => "",
            true => "Stop",
            false => "Play",
        };
        let font = egui::FontId::new(icon * 0.6, egui::FontFamily::Name("bold".into()));
        let font = if ctx.fonts(|f| f.families().contains(&font.family)) { font } else { egui::FontId::proportional(icon * 0.6) };
        let galley = ui.painter().layout_no_wrap(label.into(), font, Color32::WHITE);
        let icon_len = icon * 0.8;
        let gap = if label.is_empty() { 0.0 } else { 6.0 };
        let total = icon_len + gap + galley.size().x;
        let tex = self.ui.icons.get(&ctx, &self.root, PLAY_ICON);
        if vertical {
            let top = r.center().y - total / 2.0;
            if let Some(tex) = tex {
                let ir = Rect::from_center_size(pos2(r.center().x, top + icon_len / 2.0), vec2(icon_len, icon_len));
                // The icon turned a quarter clockwise, by its corners' uvs.
                let mut mesh = egui::Mesh::with_texture(tex.id());
                let uv = [pos2(0.0, 1.0), pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0)];
                let corners = [ir.left_top(), ir.right_top(), ir.right_bottom(), ir.left_bottom()];
                for (c, u) in corners.into_iter().zip(uv) {
                    mesh.vertices.push(egui::epaint::Vertex { pos: c, uv: u, color: Color32::WHITE });
                }
                mesh.indices.extend([0, 1, 2, 0, 2, 3]);
                ui.painter().add(egui::Shape::mesh(mesh));
            }
            // Turned a quarter clockwise, text reads top to bottom.
            crate::qt::turned_text(ui.painter(), r.center().x, top + icon_len + gap, galley, Color32::WHITE);
        } else {
            let left = r.center().x - total / 2.0;
            if let Some(tex) = tex {
                let ir = Rect::from_center_size(pos2(left + icon_len / 2.0, r.center().y), vec2(icon_len, icon_len));
                ui.painter().image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            let ty = r.center().y - galley.size().y / 2.0;
            ui.painter().galley(pos2(left + icon_len + gap, ty), galley, Color32::WHITE);
        }
        let resp = resp.on_hover_text("Drop in and play (F5)");
        if resp.clicked() {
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
        assert!(s.icon >= metrics(false).0, "{s:?}");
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
    fn large_buttons_shrink_then_the_strip_lies_down() {
        let at = |big, h: f32| Strip::fitted(RIGHT, big, vec2(1280.0, h));
        assert_eq!((at(true, 1200.0).icon, at(true, 1200.0).play_len), metrics(true));
        let mid = at(true, 900.0);
        assert!(mid.place == RIGHT && mid.icon > 26.0 && mid.icon < 40.0, "{mid:?}");
        let least = least_run(true);
        // Fio's own window as it opens, 800 high, between its two bars.
        assert!(least <= 716.0, "{least}");
        assert_eq!(at(true, least), at(false, least));
        assert_eq!(at(false, least).place, RIGHT);
        assert_eq!(at(false, least - 1.0).place, ToolbarPlace::Top);
    }
}

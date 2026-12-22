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

impl App {
    /// The strip's thickness across its run for the current button size.
    pub(super) fn tool_strip_width(&self) -> f32 {
        let (icon, _) = metrics(self.ui.settings.big_toolbar_buttons);
        icon + 16.0 + 2.0
    }

    /// The strip's length along its run (for a floating strip's window).
    fn tool_strip_length(&self, vertical: bool) -> f32 {
        let (icon, play_len) = metrics(self.ui.settings.big_toolbar_buttons);
        let mut n = GAP + GRIP;
        for slot in SLOTS {
            n += match slot {
                Slot::Sep => SEPARATOR,
                // A button is icon + 8 tall and icon + 4 wide.
                Slot::Button(..) => icon + if vertical { 8.0 } else { 4.0 } + GAP,
            };
        }
        n + play_len + GAP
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
    pub(super) fn tool_strip_panel(&mut self, ui: &mut egui::Ui, edge: ToolbarPlace) {
        if self.ui.docks.toolbar != edge {
            return;
        }
        let w = self.tool_strip_width();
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
                self.tool_strip(ui, r, edge.vertical());
            });
    }

    /// A floating strip: its own small window, moved by its grip.
    pub(super) fn tool_strip_floating(&mut self, ctx: &egui::Context) {
        let ToolbarPlace::Floating { x, y, vertical } = self.ui.docks.toolbar else {
            return;
        };
        let (w, l) = (self.tool_strip_width(), self.tool_strip_length(vertical));
        let size = if vertical { vec2(w, l) } else { vec2(l, w) };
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
                self.tool_strip(ui, r, vertical);
            });
    }

    /// The strip's buttons along `full` (top to bottom, or left to right).
    fn tool_strip(&mut self, ui: &mut egui::Ui, full: Rect, vertical: bool) {
        let q = crate::qt::p();
        let (icon, play_len) = metrics(self.ui.settings.big_toolbar_buttons);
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
        let label = if playing { "Stop" } else { "Play" };
        let font = egui::FontId::new(icon * 0.6, egui::FontFamily::Name("bold".into()));
        let font = if ctx.fonts(|f| f.families().contains(&font.family)) { font } else { egui::FontId::proportional(icon * 0.6) };
        let galley = ui.painter().layout_no_wrap(label.into(), font, Color32::WHITE);
        let icon_len = icon * 0.8;
        let gap = 6.0;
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
        let w = self.tool_strip_width();
        let ghost = match target {
            ToolbarPlace::Right => Rect::from_min_max(pos2(area.right() - w, area.top()), area.max),
            ToolbarPlace::Top => Rect::from_min_max(area.min, pos2(area.right(), area.top() + w)),
            ToolbarPlace::Bottom => Rect::from_min_max(pos2(area.left(), area.bottom() - w), area.max),
            ToolbarPlace::Floating { vertical, .. } => {
                let l = self.tool_strip_length(vertical);
                Rect::from_min_size(p - drag.grab, if vertical { vec2(w, l) } else { vec2(l, w) })
            }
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

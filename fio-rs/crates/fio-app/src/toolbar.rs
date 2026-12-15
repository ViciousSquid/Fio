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
    Slot::Button("assets/terrain.png", "Procedural Tools", T::Procedural, false),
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
    fn get(&mut self, ctx: &egui::Context, root: &std::path::Path, path: &'static str) -> Option<egui::TextureHandle> {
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

impl App {
    /// The strip's width for the current button size.
    pub(super) fn tool_strip_width(&self) -> f32 {
        let (icon, _) = metrics(self.ui.settings.big_toolbar_buttons);
        icon + 16.0 + 2.0
    }

    fn tool_on(&self, t: T) -> bool {
        match t {
            T::Select => self.ui.tool == Tool::Select,
            T::Brush => self.ui.tool == Tool::Brush,
            _ => false,
        }
    }

    /// Whether the native editor has this tool yet.
    fn tool_works(t: T) -> bool {
        matches!(t, T::Select | T::Brush | T::Clone)
    }

    fn tool_click(&mut self, t: T) {
        match t {
            T::Select => self.ui.tool = Tool::Select,
            T::Brush => self.ui.tool = Tool::Brush,
            T::Clone => self.clone_sel(),
            _ => {}
        }
    }

    pub(super) fn tool_strip(&mut self, ui: &mut egui::Ui) {
        let q = crate::qt::p();
        let (icon, play_len) = metrics(self.ui.settings.big_toolbar_buttons);
        let (bw, bh) = (icon + 4.0, icon + 8.0);
        let full = ui.available_rect_before_wrap();
        let cx = full.center().x;
        let mut y = full.top() + GAP;
        let playing = self.playing();
        let ctx = ui.ctx().clone();
        for (i, slot) in SLOTS.iter().enumerate() {
            match *slot {
                Slot::Sep => {
                    let ly = y + SEPARATOR / 2.0 - GAP / 2.0;
                    ui.painter().hline(cx - bw / 2.0..=cx + bw / 2.0, ly, Stroke::new(1.0, q.popup_border));
                    y += SEPARATOR;
                }
                Slot::Button(path, tip, t, toggles) => {
                    let r = Rect::from_min_size(pos2(cx - bw / 2.0, y), vec2(bw, bh));
                    y += bh + GAP;
                    let works = Self::tool_works(t) && !playing;
                    let resp = ui.interact(r, egui::Id::NULL.with(egui::IdSalt::new(("tool", i))), if works { Sense::click() } else { Sense::hover() });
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
                    if resp.clicked() {
                        self.tool_click(t);
                    }
                }
            }
        }
        // Play: vertical, its icon and label turned a quarter clockwise.
        let r = Rect::from_min_size(pos2(cx - (icon + 16.0) / 2.0, y), vec2(icon + 16.0, play_len));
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
        let top = r.center().y - total / 2.0;
        if let Some(tex) = self.ui.icons.get(&ctx, &self.root, PLAY_ICON) {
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
        // Text turned a quarter clockwise reads top to bottom; its anchor is
        // its (rotated) top-left, so it starts at the right edge of its line.
        let tx = r.center().x + galley.size().y / 2.0;
        let ty = top + icon_len + gap;
        ui.painter().add(egui::epaint::TextShape::new(pos2(tx, ty), galley, Color32::WHITE).with_angle(std::f32::consts::FRAC_PI_2));
        let resp = resp.on_hover_text("Drop in and play (F5)");
        if resp.clicked() {
            self.toggle_play();
        }
    }
}

const NOT_YET_TOOL: &str = "Not in the native editor yet";

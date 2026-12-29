//! The tool strip down the right of the window, as the Python editor's
//! (`editor/ui.py` `create_tool_toolbar`), in the owner's six groups, each
//! with a colour that the strip over the 3D view (`view_strip`) has too:
//! what is always of use is here, what needs a selection there. Each button
//! is the icon over a 3 px strip, sized from
//! `[Display] big_toolbar_buttons` (`TOOLBAR_ICON_SIZES`). Play is not on it,
//! but in the bottom bar ([`App::play_button`]). In the editor's one look, a toggled tool's strip
//! is the accent and every other strip is neutral.
//!
//! Icons are drawn (`tool_icons`) or come from `assets/*.png` (loose or in `editor.fiopak`) and are
//! decoded once, on first draw.

use super::*;
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke};
use std::collections::HashMap;
use crate::tool_icons::{self, Pen};
use fio_app::docks::ToolbarPlace;
use fio_editor::component::ComponentMode as CM;

/// `TOOLBAR_ICON_SIZES`, by big buttons.
pub(super) fn icon_size(big: bool) -> f32 {
    if big { 40.0 } else { 26.0 }
}

/// The least width the Play button shrinks to in a narrow window.
const PLAY_LEAST: f32 = 110.0;

/// The least room between it and the fields.
const PLAY_GAP: f32 = 12.0;

/// The bar's length that has the fields and Play whole, one clear of the other.
pub(super) fn least_bar(fields: f32) -> f32 {
    fields + PLAY_GAP + PLAY_LEAST
}

/// Where Play is in the bottom bar: all of it right of the fields, which end
/// at `fields`.
pub(super) fn play_rect(bar: Rect, fields: f32) -> Rect {
    let width = (bar.right() - fields - PLAY_GAP).max(PLAY_LEAST);
    Rect::from_min_max(pos2((bar.right() - width).round(), bar.top()), bar.max)
}

/// Between buttons; between groups, with a line down the middle of it.
const GAP: f32 = 4.0;
const SEPARATOR: f32 = 8.0;
pub(crate) const SEPARATOR_LINE: Color32 = Color32::from_rgb(0x56, 0x60, 0x78);

/// The groups' colours, which the 3D view's strip has too.
pub(crate) const TOOLS: Color32 = Color32::from_rgb(0x5b, 0x9b, 0xff);
pub(crate) const ARRANGE: Color32 = Color32::from_rgb(0x2f, 0xc4, 0xb2);
pub(crate) const SHAPE: Color32 = Color32::from_rgb(0xb0, 0x7c, 0xff);
const CREATE: Color32 = Color32::from_rgb(0xe6, 0xc8, 0x4a);
const EDITORS: Color32 = Color32::from_rgb(0xff, 0x7f, 0xb0);
pub(crate) const VIEW: Color32 = Color32::from_rgb(0x9f, 0xb0, 0xc8);

#[derive(Clone, Copy, PartialEq, Eq)]
enum T {
    Select,
    Brush,
    Clone,
    Quarter,
    Drop,
    Merge,
    Subtract,
    Scissor,
    Curves,
    Terrain,
    Generator,
    Surface,
    Cutscenes,
    Snap,
    Grid3D,
    Visgroups,
    Isolate,
}

enum Icon {
    /// A picture in `assets/`.
    File(&'static str),
    Drawn(fn(&Pen)),
    Paintbrush,
}

impl T {
    /// Its name in settings.ini, which the user's choice is kept by.
    fn key(self) -> &'static str {
        match self {
            T::Select => "select",
            T::Brush => "brush",
            T::Clone => "clone",
            T::Quarter => "rotate90",
            T::Drop => "drop",
            T::Merge => "merge",
            T::Subtract => "subtract",
            T::Scissor => "clip",
            T::Curves => "curves",
            T::Terrain => "terrain",
            T::Generator => "generator",
            T::Surface => "surface",
            T::Cutscenes => "cutscenes",
            T::Snap => "snap",
            T::Grid3D => "grid3d",
            T::Visgroups => "visgroups",
            T::Isolate => "isolate",
        }
    }
}

/// The buttons taken off the strip (its right-click menu): a bit each, by
/// place in [`GROUPS`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hidden(u32);

impl Hidden {
    /// `[Display] toolbar_hidden`: their names. One not known is left out.
    pub(crate) fn load(ini: &str) -> Hidden {
        let text = fio_app::settings::get_ini(ini, "Display", "toolbar_hidden").unwrap_or_default();
        let named = |t: T| text.split(',').any(|n| n.trim().eq_ignore_ascii_case(t.key()));
        Hidden(tiles().enumerate().filter(|(_, x)| named(x.t)).map(|(i, _)| 1 << i).sum())
    }

    fn names(self) -> String {
        tiles().filter(|x| self.has(x.t)).map(|x| x.t.key()).collect::<Vec<_>>().join(", ")
    }

    fn has(self, t: T) -> bool {
        tiles().position(|x| x.t == t).is_some_and(|i| self.0 & (1 << i) != 0)
    }

    fn turn(&mut self, t: T) {
        if let Some(i) = tiles().position(|x| x.t == t) {
            self.0 ^= 1 << i;
        }
    }

    /// Every button's [`Come`] with none of them moving.
    fn settled(self) -> Come {
        std::array::from_fn(|i| if self.0 & (1 << i) != 0 { 0.0 } else { 1.0 })
    }
}

/// How many buttons there are.
const COUNT: usize = {
    let (mut n, mut g) = (0, 0);
    while g < GROUPS.len() {
        n += GROUPS[g].2.len();
        g += 1;
    }
    n
};

/// How far in each button is, 0 (off the strip) to 1.
type Come = [f32; COUNT];

/// How long a button takes to come or go, in seconds.
const COME: f32 = 0.26;

/// 0 to 1, slow at both ends.
fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * x * (x * (6.0 * x - 15.0) + 10.0)
}

/// The room a button takes, of all of it: the gap opens first on its way in,
/// and shuts last on its way out.
fn room_of(come: f32) -> f32 {
    ease(come / 0.72)
}

/// How much of the button itself is there: last in, first out.
fn seen(come: f32) -> f32 {
    ease((come - 0.34) / (1.0 - 0.34))
}

/// A group on the strip.
struct Part {
    name: &'static str,
    colour: Color32,
    tiles: &'static [Tile],
    /// Its first button's place among them all.
    first: usize,
    /// How much of the group is there, and of the line before it.
    there: f32,
    line: f32,
}

/// The groups with a button left, or still on its way.
fn parts(come: &Come) -> impl Iterator<Item = Part> + '_ {
    let (mut next, mut before) = (0, 0.0f32);
    GROUPS.iter().filter_map(move |&(name, colour, tiles)| {
        let first = next;
        next += tiles.len();
        let there = come[first..next].iter().fold(0.0, |m: f32, c| m.max(room_of(*c)));
        let line = there * before;
        before = before.max(there);
        (there > 0.0).then_some(Part { name, colour, tiles, first, there, line })
    })
}

fn tiles() -> impl Iterator<Item = &'static Tile> {
    GROUPS.iter().flat_map(|g| g.2)
}

struct Tile {
    icon: Icon,
    tip: &'static str,
    t: T,
    /// A strip that lights when it is on.
    toggles: bool,
}

impl Tile {
    /// Its name: its tip's first line, without the keys.
    fn name(&self) -> &'static str {
        let line = self.tip.lines().next().unwrap_or_default();
        line.split(" (").next().unwrap_or(line)
    }
}

const fn tile(icon: Icon, tip: &'static str, t: T, toggles: bool) -> Tile {
    Tile { icon, tip, t, toggles }
}

static GROUPS: [(&str, Color32, &[Tile]); 6] = [
    (
        "Tools",
        TOOLS,
        &[
            tile(Icon::File("assets/select.png"), "Select tool (1 or Shift+A)\nDrag a box to marquee-select; click empty space to deselect", T::Select, true),
            tile(Icon::File("assets/box.png"), "Brush tool (2 or Shift+B)\nDrag in a 2D view to create geometry\n(Shift+click selects a brush)", T::Brush, true),
        ],
    ),
    (
        "Arrange",
        ARRANGE,
        &[
            tile(Icon::File("assets/clone.png"), "Clone (Shift+Space)\nThe copy follows the pointer until you click", T::Clone, false),
            tile(Icon::Drawn(tool_icons::quarter), "Rotate 90°\nA quarter turn clockwise, as the 2D view last used shows it\nShift+click turns the other way", T::Quarter, false),
            tile(Icon::Drawn(tool_icons::drop), "Drop to floor\nLowers what is selected until it rests on what is below it", T::Drop, false),
        ],
    ),
    (
        "Shape",
        SHAPE,
        &[
            tile(Icon::Drawn(tool_icons::merge), "Merge brushes\nJoins the selected brushes into one, where together they make one solid with no dents", T::Merge, false),
            tile(Icon::File("assets/subtract.png"), "Subtract\nCuts the selected brush out of the brushes it meets", T::Subtract, false),
            tile(Icon::File("assets/scissor.png"), "Clip (X)\nClick two points in a 2D view, then choose what to keep above the 3D view", T::Scissor, true),
        ],
    ),
    (
        "Create",
        CREATE,
        &[
            tile(Icon::File("assets/curves.png"), "Curves\nMake and edit curved surfaces (patches)", T::Curves, true),
            tile(Icon::File("assets/terrain.png"), "Terrain\nMake a terrain, or sculpt and paint the one there is", T::Terrain, true),
            tile(Icon::Drawn(tool_icons::die), "World generator\nMakes a whole world by chance, from the settings you give", T::Generator, true),
        ],
    ),
    (
        "Editors",
        EDITORS,
        &[
            tile(Icon::Paintbrush, "Surface Inspector (T)\nPlace, scale and turn the textures of a face or a brush", T::Surface, true),
            tile(Icon::File("assets/sprites/logic_camera.png"), "Cutscenes", T::Cutscenes, true),
        ],
    ),
    (
        "View",
        VIEW,
        &[
            tile(Icon::Drawn(tool_icons::snap), "Snap to grid\nWith something selected: moves it onto the grid (Ctrl+G). Otherwise turns snapping on or off.\nOff, what you drag goes anywhere (Ctrl turns it round while you drag in the 3D view)", T::Snap, true),
            tile(Icon::File("assets/b_grid.png"), "3D grid (G)", T::Grid3D, true),
            tile(Icon::File("assets/eye.png"), "Visibility", T::Visgroups, true),
            tile(Icon::Drawn(tool_icons::isolate), "Isolate\nHides everything but what is selected, while you edit; click again to show it\nNothing in the map is changed", T::Isolate, true),
        ],
    ),
];

const PLAY_ICON: &str = "assets/b_test.png";
/// The Play button: green to start, red while a Play runs; dark until the
/// pointer is on it, then Python's bright one.
const PLAY_GREEN: [Color32; 2] = [Color32::from_rgb(0x12, 0x5c, 0x29), Color32::from_rgb(0x22, 0xb1, 0x4c)];
pub(crate) const STOP_RED: [Color32; 2] = [Color32::from_rgb(0x72, 0x18, 0x18), Color32::from_rgb(0xD3, 0x2F, 0x2F)];
/// Seconds to go from one to the other, and for the light to cross it.
const PLAY_FADE: f32 = 0.3;
const PLAY_SHIMMER: f64 = 0.65;

/// The back of the Play button, and of others like it: `dark`, and `bright`
/// under the pointer (or as bright as `at_least`), with a light that crosses
/// once each time the pointer comes onto it.
pub(crate) fn lit_back(ui: &egui::Ui, r: Rect, id: egui::Id, resp: &egui::Response, [dark, bright]: [Color32; 2], at_least: f32) {
    let ctx = ui.ctx();
    let lit = ctx.animate_bool_with_time(id, resp.hovered(), PLAY_FADE).max(at_least);
    let ease = lit * lit * (3.0 - 2.0 * lit);
    ui.painter().rect_filled(r, 0.0, dark.lerp_to_gamma(bright, ease));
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
}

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
    come: Come,
}

/// A strip's length along its run.
fn run_length(icon: f32, vertical: bool, come: &Come) -> f32 {
    // A button is icon + 8 tall and icon + 4 wide.
    let button = icon + if vertical { 8.0 } else { 4.0 } + GAP;
    let buttons: f32 = come.iter().map(|c| room_of(*c)).sum();
    let lines: f32 = parts(come).map(|g| g.line).sum();
    GAP / 2.0 + GRIP + buttons * button + lines * SEPARATOR
}

/// The least room, along its run, a strip needs with default-size buttons.
pub(crate) fn least_run(vertical: bool, hidden: Hidden) -> f32 {
    run_length(icon_size(false), vertical, &hidden.settled())
}

impl Strip {
    /// The strip asked for, made to fit `room` with every button in it:
    /// large buttons shrink, never below the default size; a strip whose
    /// default buttons do not fit runs the other way (a docked one along
    /// the top). Which way it runs is by the buttons it is to have; their size
    /// by those there are, so that it changes smoothly as they come and go.
    fn fitted(asked: ToolbarPlace, big: bool, room: egui::Vec2, hidden: Hidden, come: Come) -> Strip {
        let along = |vertical: bool| if vertical { room.y } else { room.x };
        let fits = |vertical: bool| least_run(vertical, hidden) <= along(vertical);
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
        let (lo, hi) = (run_length(small, v, &come), run_length(large, v, &come));
        let t = if hi > lo { ((along(v) - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
        let icon = small + (large - small) * t;
        let icon = if come == hidden.settled() { icon.floor() } else { icon };
        Strip { place, icon, come }
    }

    /// Its thickness across its run.
    fn width(&self) -> f32 {
        self.icon + 16.0 + 2.0
    }

    /// Its size as a window of its own.
    fn size(&self) -> egui::Vec2 {
        let v = self.place.vertical();
        let l = run_length(self.icon, v, &self.come);
        if v { vec2(self.width(), l) } else { vec2(l, self.width()) }
    }
}

impl App {
    /// The strip as it is drawn in `area` (between the menu and status bars;
    /// a floating one has the whole window).
    pub(super) fn strip(&self, asked: ToolbarPlace, area: Rect, ctx: &egui::Context) -> Strip {
        let room = if matches!(asked, ToolbarPlace::Floating { .. }) { ctx.content_rect() } else { area };
        // A button clicked again on its way turns round from where it is.
        let hidden = self.ui.hidden_buttons;
        let mut come = hidden.settled();
        for (tile, c) in tiles().zip(&mut come) {
            let id = egui::Id::NULL.with(egui::IdSalt::new(("tool-come", tile.t.key())));
            *c = ctx.animate_bool_with_time(id, *c > 0.0, COME);
        }
        Strip::fitted(asked, self.ui.settings.big_toolbar_buttons, room.size(), hidden, come)
    }

    fn tool_on(&self, t: T) -> bool {
        match t {
            // A brush's corners, edges and faces are worked on with Select.
            T::Select => self.ed.manip.clip.is_none() && (self.ed.manip.mode != CM::Object || self.ui.tool == Tool::Select),
            T::Brush => self.ed.manip.clip.is_none() && self.ed.manip.mode == CM::Object && self.ui.tool == Tool::Brush,
            T::Scissor => self.ed.manip.clip.is_some(),
            T::Curves => self.ui.curves.open,
            T::Terrain => self.ui.terrain.open,
            T::Generator => self.ui.procedural.open,
            T::Surface => self.ui.surface.open,
            T::Cutscenes => self.ui.cutscene.open,
            T::Snap => self.ed.grid.snap,
            T::Grid3D => self.ui.ground_grid,
            T::Visgroups => self.ui.visgroups.open,
            T::Isolate => self.ui.view_filters.isolating(),
            T::Clone | T::Quarter | T::Drop | T::Merge | T::Subtract => false,
        }
    }

    fn tool_click(&mut self, t: T, shift: bool) {
        match t {
            T::Select => self.set_tool(Tool::Select),
            T::Brush => self.set_tool(Tool::Brush),
            T::Clone => self.clone_sel(),
            T::Quarter => self.quarter_turn(shift),
            T::Drop => self.drop_to_floor(),
            T::Merge => self.merge_brushes(),
            T::Subtract => self.subtract_brush(),
            T::Scissor => self.toggle_clip(),
            T::Curves => self.set_curves_panel(!self.curves_seen()),
            T::Terrain => self.toggle_terrain_editor(),
            T::Generator => self.toggle_procedural(),
            T::Surface => self.toggle_surface_inspector(),
            T::Cutscenes => self.open_cutscene_wizard(),
            T::Snap => self.magnet(),
            T::Grid3D => self.ui.ground_grid = !self.ui.ground_grid,
            T::Visgroups => self.toggle_visgroups(),
            T::Isolate => self.toggle_isolate(),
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
        let Strip { place, icon, come } = strip;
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

        // Its menu is at the grip, at any button and between them; it is the
        // strip's own, so that a button it takes away does not shut it.
        let mut whole = ui.interact(full, egui::Id::NULL.with(egui::IdSalt::new("tools-back")), Sense::click());

        // The grip: dotted, as Qt's toolbar handle; drag it to move the strip.
        let grip = at(a, c_mid, GRIP, bw);
        a += GRIP;
        let gid = egui::Id::NULL.with(egui::IdSalt::new("tools-grip"));
        let gresp = ui.interact(grip, gid, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Grab);
        whole |= gresp.clone();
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

        let step = if vertical { bh } else { bw } + GAP;
        for Part { name: group, colour, tiles, first, there, line } in parts(&come) {
            if line > 0.0 {
                let m = a + line * SEPARATOR / 2.0 - GAP / 2.0;
                let st = Stroke::new(1.0, SEPARATOR_LINE.gamma_multiply(line));
                if vertical {
                    ui.painter().hline(c_mid - bw / 2.0 - 3.0..=c_mid + bw / 2.0 + 3.0, m, st);
                } else {
                    ui.painter().vline(m, c_mid - bh / 2.0 - 3.0..=c_mid + bh / 2.0 + 3.0, st);
                }
                a += line * SEPARATOR;
            }
            let come = &come[first..first + tiles.len()];
            // The group's ground, and its colour down one side of it.
            let thick = if vertical { bw } else { bh } + 8.0;
            let long = come.iter().map(|c| room_of(*c)).sum::<f32>() * step;
            let back = at(a - 2.0, c_mid, long, thick);
            let ground = (there * 1.6).min(1.0);
            ui.painter().rect_filled(back, 3.0, colour.gamma_multiply(0.18 * ground));
            let edge = if vertical { vec2(3.0, back.height()) } else { vec2(back.width(), 3.0) };
            ui.painter().rect_filled(Rect::from_min_size(back.min, edge), 0.0, colour.gamma_multiply(ground));
            for (tile, &come) in tiles.iter().zip(come) {
                let (room, seen) = (room_of(come), seen(come));
                let slot = at(a - GAP / 2.0, c_mid, room * step, thick);
                a += room * step;
                if seen <= 0.0 {
                    continue;
                }
                // On its way it is smaller, in the middle of its room.
                let scale = 0.72 + 0.28 * seen;
                let r = Rect::from_center_size(slot.center(), vec2(bw, bh) * scale);
                let icon = icon * scale;
                let works = !playing && come == 1.0;
                let id = egui::Id::NULL.with(egui::IdSalt::new(("tool", tile.t.key())));
                let resp = ui.interact(r, id, if works { Sense::click() } else { Sense::hover() });
                let on = self.tool_on(tile.t);
                let fill = if works && resp.hovered() {
                    q.field_hover
                } else if on {
                    q.field_down
                } else {
                    q.field
                };
                let mut p = ui.painter().with_clip_rect(r.intersect(slot));
                p.multiply_opacity(seen);
                p.rect_filled(r, 0.0, fill);
                let lit = if tile.toggles && on { q.accent } else { q.off_border };
                p.rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - 3.0 * scale), r.max), 0.0, lit);
                let c = pos2(r.center().x, r.top() + scale + icon / 2.0);
                p.multiply_opacity(if playing { 0.35 } else { 1.0 });
                match tile.icon {
                    Icon::Paintbrush => crate::ui::asset_browser_ui::paintbrush(&p, c, icon * 0.42),
                    Icon::Drawn(draw) => draw(&Pen::new(&p, c, icon)),
                    Icon::File(path) => {
                        if let Some(tex) = self.ui.icons.get(&ctx, &self.root, path) {
                            let ir = Rect::from_center_size(c, vec2(icon, icon));
                            p.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                    }
                }
                whole |= resp.clone();
                if resp.on_hover_text(format!("{group}: {}", tile.tip)).clicked() {
                    self.tool_click(tile.t, ctx.input(|i| i.modifiers.shift));
                }
            }
        }
        self.strip_menu_at(&whole);
    }

    fn strip_menu_at(&mut self, at: &egui::Response) {
        egui::Popup::context_menu(at).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.strip_menu(ui));
    }

    /// The strip's right-click menu: where it is, then every button with a
    /// tick, which stays open while they are turned on and off.
    fn strip_menu(&mut self, ui: &mut egui::Ui) {
        crate::qt::menu(ui);
        ui.menu_button("Position", |ui| {
            crate::qt::menu(ui);
            for (label, place) in [("Top", ToolbarPlace::Top), ("Right", ToolbarPlace::Right)] {
                let here = self.ui.docks.toolbar == place;
                if ui.add(egui::Button::new(label).selected(here)).clicked() {
                    self.ui.docks.toolbar = place;
                    self.ui.tool_drag = None;
                    ui.close();
                }
            }
            crate::qt::menu_strip(ui, crate::qt::SUBMENU_STRIP);
        });
        ui.separator();
        let was = self.ui.hidden_buttons;
        for tile in tiles() {
            let mut on = !was.has(tile.t);
            if crate::ui::menu_check(ui, &mut on, tile.name(), "").clicked() {
                self.ui.hidden_buttons.turn(tile.t);
            }
        }
        // Always there: the menu would grow, and its rows move from under
        // the pointer, as the first button is taken away.
        ui.separator();
        if ui.add_enabled(was != Hidden::default(), egui::Button::new("Show All")).clicked() {
            self.ui.hidden_buttons = Hidden::default();
        }
        crate::qt::menu_strip(ui, crate::qt::MENU_STRIP);
        if self.ui.hidden_buttons != was {
            let names = self.ui.hidden_buttons.names();
            if let Err(e) = self.ui.settings.save_key("Display", "toolbar_hidden", &names) {
                self.ui.status = format!("The toolbar's buttons are not saved: {e}");
            }
        }
    }

    /// `PLAY without Multiplayer`, for the Debug menu: none, where Play does
    /// just that.
    pub(super) fn alone_label(&self) -> Option<String> {
        let m = self.own_match.shown.as_ref().filter(|_| !self.playing())?;
        Some(format!("PLAY without {}", m.offer.title()))
    }

    /// Beside Play, on a map that is played in a package's game: the map by
    /// itself. What is left of `r` for Play.
    fn alone_button(&mut self, ui: &mut egui::Ui, r: Rect) -> Rect {
        let Some(m) = self.own_match.shown.as_ref().filter(|_| !self.playing()) else { return r };
        let name = m.offer.title();
        let font = egui::FontId::proportional(14.0);
        let fits = |text: &str| {
            let text = ui.painter().layout_no_wrap(text.into(), font.clone(), Color32::WHITE);
            (text.size().x + 24.0 + GAP + PLAY_LEAST <= r.width()).then_some(text)
        };
        // (In a narrow window the Debug menu has it.)
        let Some(text) = fits(&format!("Play without {name}")).or_else(|| fits("Just the map")) else { return r };
        let mine = Rect::from_min_max(pos2((r.right() - text.size().x - 24.0).round(), r.top()), r.max);
        let resp = ui.interact(mine, egui::Id::NULL.with(egui::IdSalt::new("tool-play-alone")), Sense::click());
        let q = crate::qt::p();
        ui.painter().rect_filled(mine, 0.0, if resp.hovered() { q.field_hover } else { q.field });
        ui.painter().galley(mine.center() - text.size() / 2.0, text, Color32::WHITE);
        if resp.on_hover_text(format!("Play this map by itself, without {name} and its bots (Shift+F5)")).clicked() {
            self.play_alone();
        }
        Rect::from_min_max(r.min, pos2(mine.left() - GAP, r.bottom()))
    }

    /// Play (Stop, while it runs), filling `r` of the bottom bar.
    pub(super) fn play_button(&mut self, ui: &mut egui::Ui, r: Rect) {
        let r = self.alone_button(ui, r);
        const ICON: f32 = 20.0;
        const GAP: f32 = 6.0;
        let playing = self.playing();
        let id = egui::Id::NULL.with(egui::IdSalt::new("tool-play"));
        let resp = ui.interact(r, id, Sense::click());
        let ctx = ui.ctx().clone();
        self.ui.play_at = r;
        // Bright too while all else is grey (`fio_app::grey_start`).
        lit_back(ui, r, id, &resp, if playing { STOP_RED } else { PLAY_GREEN }, self.ui.grey);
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
        let tip = if self.nothing_open() { "Open a map to play (F5)" } else { tip };
        let game = self.own_match.shown.as_ref().filter(|_| !playing).map(|m| format!("Begin a match on this map: {} (F5)", m.said()));
        let tip = game.as_deref().unwrap_or(tip);
        if resp.on_hover_text(tip).clicked() {
            self.play_or_open();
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

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT: ToolbarPlace = ToolbarPlace::Right;
    const ALL: Hidden = Hidden(0);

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
                // (The window is never narrower: `App::keep_strip_room`.)
                for w in (least_run(false, ALL).ceil() as u32..2600).step_by(37) {
                    for h in (300..1600).step_by(31) {
                        let room = vec2(w as f32, h as f32);
                        all_in(Strip::fitted(place, big, room, ALL, ALL.settled()), room);
                    }
                }
            }
        }
    }

    #[test]
    fn play_fills_the_bar_beside_the_fields() {
        let bar = |w: f32| Rect::from_min_size(pos2(10.0, 0.0), vec2(w, 30.0));
        let r = play_rect(bar(1260.0), 676.0);
        assert_eq!((r.left(), r.right()), (688.0, 1270.0));
        for w in 300..2000 {
            let (b, r) = (bar(w as f32), play_rect(bar(w as f32), 676.0));
            assert!(r.width() >= PLAY_LEAST && b.contains_rect(r), "{w}: {r:?}");
            // Never over the fields, in a window as wide as it has to be.
            assert!(b.right() < least_bar(676.0) || r.left() >= 676.0 + PLAY_GAP - 1.0, "{w}: {r:?}");
        }
    }

    #[test]
    fn large_buttons_shrink_then_the_strip_lies_down() {
        let at = |big, h: f32| Strip::fitted(RIGHT, big, vec2(1280.0, h), ALL, ALL.settled());
        assert_eq!(at(true, 1200.0).icon, icon_size(true));
        let mid = at(true, 760.0);
        assert!(mid.place == RIGHT && mid.icon > 26.0 && mid.icon < 40.0, "{mid:?}");
        let least = least_run(true, ALL);
        // Fio's own window as it opens, 800 high, between its two bars.
        assert!(least <= 716.0, "{least}");
        assert_eq!(at(true, least), at(false, least));
        assert_eq!(at(false, least).place, RIGHT);
        assert_eq!(at(false, least - 1.0).place, ToolbarPlace::Top);
    }

    #[test]
    fn buttons_taken_off_are_remembered_and_leave_no_gap() {
        assert_eq!(Hidden::load(""), ALL);
        let mut h = ALL;
        for t in [T::Curves, T::Terrain, T::Generator, T::Drop] {
            h.turn(t);
        }
        // Create is empty: it goes, and its line with it.
        assert_eq!(parts(&h.settled()).map(|g| g.name).collect::<Vec<_>>(), ["Tools", "Arrange", "Shape", "Editors", "View"]);
        assert_eq!(least_run(true, ALL) - least_run(true, h), 4.0 * (icon_size(false) + 8.0 + GAP) + SEPARATOR);
        let ini = fio_app::settings::set_ini("", "Display", "toolbar_hidden", &h.names());
        assert_eq!(Hidden::load(&ini), h);
        assert_eq!(Hidden::load("[Display]\ntoolbar_hidden = merge, nonsense\n").names(), "merge");
        let mut none = ALL;
        tiles().for_each(|x| none.turn(x.t));
        assert_eq!((parts(&none.settled()).count(), least_run(true, none)), (0, GAP / 2.0 + GRIP));
        // Every name and every key is its own.
        for f in [|x: &Tile| x.name(), |x: &Tile| x.t.key()] {
            assert_eq!(tiles().map(f).collect::<std::collections::HashSet<_>>().len(), tiles().count());
        }
    }

    #[test]
    fn a_button_comes_and_goes_smoothly() {
        // Its room and its picture run from nothing to all, never back.
        for f in [room_of, seen] {
            assert_eq!((f(0.0), f(1.0)), (0.0, 1.0));
            assert!((0..100).all(|i| f(i as f32 / 100.0) <= f((i + 1) as f32 / 100.0)));
        }
        // The picture is never there before there is room for it.
        assert!((0..=100).all(|i| seen(i as f32 / 100.0) <= room_of(i as f32 / 100.0)));
        // A whole group going: the strip's length and its buttons' size have
        // no jump in them, and all of it is always in the window.
        let mut h = ALL;
        [T::Curves, T::Terrain, T::Generator].into_iter().for_each(|t| h.turn(t));
        let room = vec2(1280.0, 760.0);
        let at = |i: usize| {
            let mut come = ALL.settled();
            for (c, x) in come.iter_mut().zip(tiles()) {
                if h.has(x.t) {
                    *c = 1.0 - i as f32 / 200.0;
                }
            }
            Strip::fitted(RIGHT, true, room, if i == 0 { ALL } else { h }, come)
        };
        for i in 0..200 {
            let (a, b) = (at(i), at(i + 1));
            all_in(b, room + vec2(0.0, 0.01));
            assert!((a.size().y - b.size().y).abs() < 20.0 && (a.icon - b.icon).abs() < 1.0, "{i}: {} {}", a.icon, b.icon);
        }
        assert_eq!(at(200), Strip::fitted(RIGHT, true, room, h, h.settled()));
    }
}

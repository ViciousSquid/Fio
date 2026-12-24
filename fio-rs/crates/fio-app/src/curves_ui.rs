//! The curve tools in the app: the Curves panel (`editor/curves_panel.py`),
//! the dialogs of Cap, Thicken and Simple Patch Mesh, a curve's right-click
//! actions (`CurveCommands.add_curve_menu_actions`), a brush's Cylinder /
//! Bevel / Mesh row (`add_brush_to_curve_actions`), and what the views draw
//! and take of a selected curve: its control cage and points, and Bend
//! mode's circle (`View2D.draw_bend_gizmo`, `_bend_press`), keys and tip.
//!
//! What is done is `fio_editor::curves` and `curve_bend`.

use crate::props_ui::{check, group};
use crate::qt::{self, ShowDialog};
use crate::App;
use egui::{
    pos2, vec2, Align2, Color32, FontId, Key, Modifiers, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind,
};
use fio_app::console::ToastLevel;
use fio_editor::component::ComponentMode;
use fio_editor::curves::PointRef;
use fio_editor::{
    BendCommand, BendPart, BendSettings, Command, CurveCommand, PointCommand, ViewKind,
};
use fio_geometry::patch;
use fio_geometry::patch_mesh::cage_lines;
use fio_geometry::patch_tools::{needs_cap_kind, Along, CapKind};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::{Handle, ObjectRef};

const W: f32 = 380.0;
/// `component_edit`'s colours: a handle, and a chosen one.
const COLD: Color32 = Color32::from_rgb(120, 200, 255);
const HOT: Color32 = Color32::from_rgb(255, 170, 40);
const BLUE: Color32 = Color32::from_rgb(124, 196, 255);
const GREEN: Color32 = Color32::from_rgb(79, 209, 58);
/// `COMPONENT_GRAB_PIXELS`.
const GRAB_PX: f64 = 9.0;
/// `BEND_HANDLE_GAP`, `_SIZE`, `_PICK`.
const HANDLE_GAP: f64 = 48.0;
const HANDLE_SIZE: f32 = 9.0;
const HANDLE_PICK: f32 = 12.0;
/// `Editor::burst` runs of the panel's fields: one drag of one is one step.
const RUN: u64 = 0x4355_5256_0000_0000;

/// `SHAPE_ORDER`, `SHAPE_LABELS`, and what a brush's menu says of each.
const SHAPES: [(&str, &str, &str); 3] = [
    ("cylinder", "Cylinder", "Make this brush a cylinder that fills it"),
    ("bevel", "Bevel", "Make this brush a quarter-turn curve across it, as Radiant does (invert it to face the other way)"),
    ("mesh", "Mesh", "Make this brush a flat grid of control points on its top"),
];
const SHAPE_TIP: &str = "With a brush selected, the shape fills it and replaces it (Radiant's Curve menu); otherwise it goes \
     ahead of the camera.\nThe Curve menu has the other shapes: cones, bevels, end caps...";
const COLLISION_NOTE: &str = "Collision uses a rough triangle mesh of the surface (4 subdivisions a section): an arch's opening \
     stays open. See it with the showcollision console command.";
const BEND_NOTE: &str = "Right-click a curve and choose Bend (or press B). Drag the green handle in a 2D view to wrap the curve \
     round the circle; drag the circle to move it. Enter keeps the bend; Esc puts the curve back.";
const BEND_TIP: &str =
    "Wrap the selected curve round a circle, as a pipe is bent: drag the green handle in a 2D view";
const BEND_HINT: &str = "Drag the green handle in a 2D view   Drag the circle to slide it, scroll or ↑ ↓ to resize (or change \
     the grid size)   Tab: other side   Enter: keep   Esc: cancel";
const REDISPERSE: [(&str, Along, bool); 4] = [
    ("Rows", Along::Rows, false),
    ("Columns", Along::Columns, false),
    ("Rows (Intermediate)", Along::Rows, true),
    ("Columns (Intermediate)", Along::Columns, true),
];

/// What the left button holds in a view.
#[derive(Clone, Copy, Debug)]
enum Held {
    /// Bend's circle or its handle, in this 2D view.
    Bend(usize),
    /// Control points, pressed at `start` in this 2D view.
    Points(usize, [f64; 2]),
    /// A drag box for control points.
    Box(usize, [f64; 2]),
    /// Control points in the 3D view: the press, and the world axes (units
    /// a pixel) a drag right and up moves them along.
    Points3d(Pos2, DVec3, DVec3),
    /// The view's tip was closed, or a press Bend had no use for.
    Nothing,
}

/// A question a curve command asks first.
enum Ask {
    Cap(usize),
    Thicken {
        amount: f64,
        seams: bool,
        group: bool,
    },
    /// The columns and rows, as indices of 3, 5, ... 31.
    Mesh(usize, usize),
}

#[derive(Default)]
pub(crate) struct CurvesWin {
    pub open: bool,
    /// The chosen control point's row and column.
    point: [usize; 2],
    redisperse: usize,
    ask: Option<Ask>,
    held: Option<Held>,
    /// Bend's tip was closed (until the next bend).
    tip_closed: bool,
    /// The panel's tab in the Properties dock is the one shown.
    pub(crate) tab: bool,
    /// The panel is in a window of its own (`set_curves_panel_floating`).
    float: bool,
    /// The curve, or the brush, the 3D view's right-click menu is for.
    menu3d: Option<Handle>,
    /// The press a panel field's drag began with (`Editor::burst`).
    run: u64,
    /// `[Editor] curve_convert_menu`, read when a brush's menu opens.
    convert_style: Option<String>,
}

fn dist(a: Pos2, b: Pos2) -> f32 {
    (a - b).length()
}

/// `curves_panel.shape_icon(kind)`: a white line drawing.
fn shape_icon(p: &egui::Painter, r: Rect, kind: &str) {
    let s = r.width();
    let at = |x: f32, y: f32| r.min + vec2(x * s, y * s);
    let pen = Stroke::new(s / 22.0, Color32::WHITE);
    let thin = Stroke::new(s / 40.0, Color32::WHITE);
    let oval = |cx: f32, cy: f32, rx: f32, ry: f32, from: f32, to: f32| -> Vec<Pos2> {
        (0..=24)
            .map(|i| {
                let t = (from + (to - from) * i as f32 / 24.0).to_radians();
                at(cx + rx * t.cos(), cy + ry * t.sin())
            })
            .collect()
    };
    match kind {
        "cylinder" => {
            p.add(Shape::line(oval(0.5, 0.23, 0.28, 0.09, 0.0, 360.0), pen));
            for x in [0.22, 0.78] {
                p.line_segment([at(x, 0.23), at(x, 0.79)], pen);
            }
            p.add(Shape::line(oval(0.5, 0.79, 0.28, 0.09, 0.0, 180.0), pen));
            p.extend(Shape::dotted_line(
                &oval(0.5, 0.79, 0.28, 0.09, 180.0, 360.0),
                Color32::WHITE,
                s / 14.0,
                s / 40.0,
            ));
        }
        "mesh" => {
            let on = |u: f32, v: f32| {
                let (top, bottom) = (0.30 + 0.60 * u, 0.10 + 0.60 * u);
                at(top + (bottom - top) * v, 0.20 + 0.60 * v)
            };
            for t in [0.0, 0.5, 1.0] {
                p.line_segment([on(t, 0.0), on(t, 1.0)], thin);
                p.line_segment([on(0.0, t), on(1.0, t)], thin);
                for u in [0.0, 0.5, 1.0] {
                    p.circle_filled(on(u, t), s / 18.0, Color32::WHITE);
                }
            }
        }
        _ => {
            // Radiant's Bevel from above: the corner its middle point is in.
            let (a, c, b) = ((0.14, 0.20), (0.80, 0.20), (0.80, 0.86));
            let dots = [at(a.0, a.1), at(c.0, c.1), at(b.0, b.1)];
            p.extend(Shape::dotted_line(
                &dots,
                Color32::WHITE,
                s / 14.0,
                s / 50.0,
            ));
            let arc = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0;
                    let q = |a: f32, c: f32, b: f32| {
                        (1.0 - t) * (1.0 - t) * a + 2.0 * t * (1.0 - t) * c + t * t * b
                    };
                    at(q(a.0, c.0, b.0), q(a.1, c.1, b.1))
                })
                .collect();
            p.add(Shape::line(arc, pen));
            for d in dots {
                p.circle_filled(d, s / 18.0, Color32::WHITE);
            }
        }
    }
}

/// A pipe bent round a former.
fn bend_icon(p: &egui::Painter, r: Rect) {
    let s = r.width();
    let c = r.min + vec2(0.30 * s, 0.70 * s);
    let arc = |radius: f32| {
        (0..=12)
            .map(|i| {
                c + radius
                    * s
                    * egui::Vec2::angled(-(i as f32) / 12.0 * std::f32::consts::FRAC_PI_2)
            })
            .collect::<Vec<_>>()
    };
    for radius in [0.36, 0.62] {
        p.add(Shape::line(arc(radius), Stroke::new(1.5, Color32::WHITE)));
    }
    for (a, b) in [((0.36, 0.0), (0.62, 0.0)), ((0.0, -0.36), (0.0, -0.62))] {
        p.line_segment(
            [c + vec2(a.0 * s, a.1 * s), c + vec2(b.0 * s, b.1 * s)],
            Stroke::new(1.5, Color32::WHITE),
        );
    }
    p.circle_filled(c, 0.12 * s, Color32::from_rgb(79, 209, 58));
}

/// A button with a shape's icon, `size` across.
fn shape_button(ui: &mut egui::Ui, kind: &str, size: egui::Vec2, icon: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let q = qt::p();
    let fill = match (resp.is_pointer_button_down_on(), resp.hovered()) {
        (true, _) => q.field_down,
        (_, true) => q.accent,
        _ => q.field,
    };
    ui.painter().rect_filled(r, 0.0, fill);
    ui.painter().rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, Color32::from_gray(0x55)),
        StrokeKind::Inside,
    );
    shape_icon(
        ui.painter(),
        Rect::from_center_size(r.center(), vec2(icon, icon)),
        kind,
    );
    resp
}

/// `add_curve_menu_actions(menu, curve)`: what was chosen for `rec`.
pub(crate) fn curve_menu(ui: &mut egui::Ui, rec: &Map) -> Option<CurveAct> {
    let mut chosen = None;
    for (label, act, enabled, tip) in curve_actions(rec) {
        if ui
            .add_enabled(enabled, egui::Button::new(label))
            .on_hover_text(tip)
            .clicked()
        {
            chosen = Some(act);
            ui.close();
        }
    }
    chosen
}

pub(crate) use fio_app::hierarchy_menu::{curve_actions, CurveAct};

/// `View2D.draw_component_overlay` for the points `at`, `hot` lit.
fn draw_cage(
    p: &egui::Painter,
    size: (usize, usize),
    at: &[Option<Pos2>],
    hot: impl Fn(usize) -> bool,
) {
    let line = Stroke::new(1.0, COLD);
    for (a, b) in cage_lines(size.0, size.1) {
        if let (Some(a), Some(b)) = (at[a], at[b]) {
            p.line_segment([a, b], line);
        }
    }
    let mut lit = Vec::new();
    for (i, q) in at.iter().enumerate() {
        let Some(q) = *q else { continue };
        if hot(i) {
            lit.push(q);
        } else {
            let r = Rect::from_center_size(q, vec2(6.0, 6.0));
            p.rect(
                r,
                0.0,
                Color32::from_rgba_unmultiplied(120, 200, 255, 110),
                line,
                StrokeKind::Middle,
            );
        }
    }
    for q in lit {
        let r = Rect::from_center_size(q, vec2(8.0, 8.0));
        let fill = Color32::from_rgba_unmultiplied(255, 170, 40, 190);
        p.rect(r, 0.0, fill, Stroke::new(2.0, HOT), StrokeKind::Middle);
    }
}

fn button(ui: &mut egui::Ui, r: Rect, text: &str, tip: &str) -> bool {
    qt::button(ui, r, ui.scope_id().with(("curves", text)), text, false)
        .on_hover_text(tip)
        .clicked()
}

fn row(ui: &mut egui::Ui, n: usize) -> Vec<Rect> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    qt::columns(r, &vec![None; n], 6.0)
}

fn label(ui: &egui::Ui, r: Rect, text: &str) {
    qt::label(ui, r, text, qt::p().text);
}

fn num(
    ui: &mut egui::Ui,
    r: Rect,
    v: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    decimals: usize,
    suffix: &str,
) -> egui::Response {
    let d = egui::DragValue::new(v)
        .range(range)
        .speed(step * 0.25)
        .fixed_decimals(decimals)
        .suffix(suffix.to_string())
        .update_while_editing(false);
    ui.put(r, d)
}

impl App {
    fn curve(&mut self, c: CurveCommand) {
        self.edit(Command::Curve(c));
    }

    fn bend(&mut self, b: BendCommand) {
        self.curve(CurveCommand::Bend(b));
    }

    fn curve_toast(&mut self, level: ToastLevel, text: &str) {
        self.ui.status = text.to_string();
        self.ui.console.toast(level, text, None);
    }

    /// The curve the panel edits: the primary selection, if a curve.
    fn panel_curve(&self) -> Option<(Handle, &Map)> {
        let ObjectRef::Brush(h) = *self.ed.selection.first()? else {
            return None;
        };
        self.ed
            .world
            .brushes
            .record(h)
            .filter(|r| patch::is_curve(r))
            .map(|r| (h, r))
    }

    /// `toggle` of the tool strip's Curves button: `open_curves_panel`,
    /// closed again by a second press.
    pub(crate) fn set_curves_panel(&mut self, open: bool) {
        if !open && self.ui.curves.open {
            // Closing the panel keeps a bend in progress.
            self.bend(BendCommand::End { keep: true });
        }
        self.ui.curves.open = open;
        self.ui.curves.tab = false;
        if open && !self.ui.curves.float {
            use fio_app::docks::DockId;
            self.nav_put_by(true);
            self.ui.curves.tab = true;
            self.ui.docks.set_visible(DockId::Properties, true);
            self.ui.docks.select(DockId::Properties);
        }
    }

    /// The panel has a tab in the Properties dock.
    pub(crate) fn curves_docked(&self) -> bool {
        self.ui.curves.open && !self.ui.curves.float
    }

    /// The panel can be seen: its window, or its tab in front.
    pub(crate) fn curves_seen(&self) -> bool {
        self.ui.curves.open && (self.ui.curves.float || self.ui.curves.tab)
    }

    /// The panel as the Properties dock's page.
    pub(crate) fn curves_page(&mut self, ui: &mut egui::Ui, r: Rect) {
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(r.shrink2(vec2(4.0, 0.0))),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("curves")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width() - 8.0);
                        self.curves_panel(ui);
                    });
            },
        );
    }

    /// Carry out a curve's right-click action on `curve`, selecting it first.
    pub(crate) fn run_curve_act(&mut self, curve: Handle, act: CurveAct) {
        let only = vec![ObjectRef::Brush(curve)];
        if self.ed.selection != only {
            self.edit_now(Command::Select(only));
        }
        self.run_curve_command(match act {
            CurveAct::AddColumn => CurveCommand::Resize {
                rows: 0,
                cols: 1,
                at: None,
            },
            CurveAct::AddRow => CurveCommand::Resize {
                rows: 1,
                cols: 0,
                at: None,
            },
            CurveAct::Space(a) => CurveCommand::Space(a),
            CurveAct::Bend => return self.start_bend(),
            CurveAct::Invert => CurveCommand::Invert,
            CurveAct::Cap => return self.cap_curve(),
        });
    }

    pub(crate) fn run_curve_command(&mut self, c: CurveCommand) {
        self.sim_home();
        self.curve(c);
    }

    /// `create_curve(kind)`.
    pub(crate) fn create_curve(&mut self, kind: &str, grid: (usize, usize)) {
        self.sim_home();
        let g = if self.ed.grid.snap {
            self.ed.grid.size as f64
        } else {
            0.0
        };
        let at = fio_editor::placement::placement_ahead(
            self.cam.pos.map(f64::from),
            f64::from(self.cam.yaw).to_degrees(),
            &self.ed.world.brushes.records,
            g,
        );
        self.curve(CurveCommand::Create {
            kind: kind.into(),
            grid,
            at,
        });
    }

    /// `cap_selected_curve()`: an open bevel or end cap asks which cap.
    pub(crate) fn cap_curve(&mut self) {
        self.sim_home();
        let asks = self
            .ed
            .single_curve("Cap")
            .is_ok_and(|h| self.ed.world.brushes.record(h).is_some_and(needs_cap_kind));
        if asks {
            self.ui.curves.ask = Some(Ask::Cap(0));
        } else {
            self.curve(CurveCommand::Cap(None));
        }
    }

    /// `thicken_selected_curve()`.
    pub(crate) fn thicken_curve(&mut self) {
        self.sim_home();
        match self.ed.single_curve("Thicken") {
            Ok(_) => {
                self.ui.curves.ask = Some(Ask::Thicken {
                    amount: 8.0,
                    seams: true,
                    group: true,
                })
            }
            Err(e) => self.curve_toast(ToastLevel::Error, &e),
        }
    }

    pub(crate) fn ask_patch_mesh(&mut self) {
        self.ui.curves.ask = Some(Ask::Mesh(0, 0));
    }

    /// `begin_bend()`: B keeps a bend in progress; else bend the selected
    /// curve, the panel showing the bend's fields.
    pub(crate) fn start_bend(&mut self) {
        let view = self.active_2d_view();
        self.edit_now(Command::Curve(CurveCommand::Bend(BendCommand::Begin {
            view,
        })));
        if self.ed.bending().is_some() {
            self.set_curves_panel(true);
            self.ui.curves.tip_closed = false;
            self.show_bend_view(view);
        }
    }

    /// A curve seen end-on (an upright cylinder from the Top) has no circle
    /// to drag in `view`: the 2D views' tab goes to one that shows it.
    fn show_bend_view(&mut self, view: ViewKind) {
        let Some(b) = self.ed.bending() else { return };
        if self.ui.settings.layout != fio_app::settings::ViewLayout::Radiant
            || b.gizmo(view).is_some()
        {
            return;
        }
        let shows = |active: bool| {
            (0..3).find(|&t| {
                b.gizmo(ViewKind::ALL[crate::ui::TAB_VIEWS[t]])
                    .is_some_and(|g| g.active || !active)
            })
        };
        if let Some(t) = shows(true).or_else(|| shows(false)) {
            self.ui.tab = t;
        }
    }

    /// `match_selected_curves_to_corner()` (Shift+6).
    pub(crate) fn match_corner(&mut self) {
        self.sim_home();
        let curves = self.ed.selected_curves();
        if curves.is_empty() {
            return self.curve_toast(ToastLevel::Error, "Select a bevel in a corner to match");
        }
        let textures = std::cell::RefCell::new(self.scene.textures.as_mut());
        let all = &self.ed.world.brushes.records;
        let commands: Vec<Command> = curves
            .iter()
            .filter_map(|&h| {
                let mut record = self.ed.world.brushes.record(h)?.clone();
                let size = |t: &str| {
                    crate::ui::texture_size(textures.borrow_mut().as_deref_mut(), Some(t))
                };
                fio_geometry::patch_corner::match_corner(&mut record, all.iter(), &size).then(
                    || Command::SetBrushRecord {
                        brush: h,
                        label: "Match Corner".into(),
                        record,
                    },
                )
            })
            .collect();
        if commands.is_empty() {
            return self.curve_toast(
                ToastLevel::Error,
                "No corner of one texture to match: the bevel's two ends must rest on walls showing the same texture",
            );
        }
        self.edit(Command::Together {
            label: "Match Corner Texture".into(),
            commands,
        });
        self.ui.status = if curves.len() == 1 {
            "Matched the corner"
        } else {
            "Matched the corners"
        }
        .into();
    }

    // -- keys --------------------------------------------------------------

    /// Bend mode's keys (`bend_key_event`), from anywhere in the editor: a
    /// field being typed in keeps its own, but for Esc.
    pub(crate) fn bend_keys(&mut self, ui: &egui::Ui) {
        if self.ed.bending().is_none() || self.playing() || self.ui.curves.ask.is_some() {
            return;
        }
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        if k(Modifiers::NONE, Key::Escape) {
            return self.bend(BendCommand::End { keep: false });
        }
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        if k(Modifiers::NONE, Key::Enter) {
            return self.bend(BendCommand::End { keep: true });
        }
        if k(Modifiers::NONE, Key::Tab) || k(Modifiers::SHIFT, Key::Tab) {
            // The focus stays where it was.
            ui.ctx()
                .memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            self.bend(BendCommand::OtherSide);
        }
        for (key, way) in [(Key::ArrowRight, 1.0), (Key::ArrowLeft, -1.0)] {
            if k(Modifiers::SHIFT, key) {
                self.bend(BendCommand::Turn(way));
            }
            if k(Modifiers::NONE, key) {
                self.bend(BendCommand::Turn(way * fio_editor::curve_bend::ANGLE_STEP));
            }
        }
        for (key, way) in [(Key::ArrowUp, 1), (Key::ArrowDown, -1)] {
            if k(Modifiers::NONE, key) || k(Modifiers::SHIFT, key) {
                self.bend(BendCommand::Resize(way));
            }
        }
    }

    /// The Curve menu's keys no menu shortcut names: Shift+6 (`^` on most
    /// layouts) with a curve selected, and Ctrl and the keypad's + and -.
    /// Esc lets go of points held, then of the points.
    pub(crate) fn curve_keys(&mut self, ui: &egui::Ui) {
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        if !self.ed.selected_curves().is_empty() && k(Modifiers::SHIFT, Key::Num6) {
            self.match_corner();
        }
        for (key, by, at) in [(Key::Plus, 1, Some(0)), (Key::Minus, -1, None)] {
            if k(Modifiers::COMMAND | Modifiers::SHIFT, key) {
                self.run_curve_command(CurveCommand::Resize {
                    rows: 0,
                    cols: by,
                    at,
                });
            }
            if k(Modifiers::COMMAND, key) {
                self.run_curve_command(CurveCommand::Resize {
                    rows: by,
                    cols: 0,
                    at,
                });
            }
        }
        // Esc with no point in hand leaves Vertex Mode (`tool_keys`).
        if self.ed.points.dragging() && k(Modifiers::NONE, Key::Escape) {
            self.curve(CurveCommand::Points(PointCommand::Cancel));
        }
    }

    // -- the 2D views --------------------------------------------------------

    /// The bend's circle in 2D view `kind`: `(centre, radius, handle)` on
    /// screen (`_bend_screen`).
    fn bend_screen(
        &self,
        kind: ViewKind,
        zoom: f64,
        to_s: &dyn Fn([f64; 2]) -> Pos2,
    ) -> Option<(fio_editor::curve_bend::BendGizmo, Pos2, f32, Pos2)> {
        let g = self.ed.bending()?.gizmo(kind)?;
        let (u, v) = kind.axes();
        let flat = |p: DVec3| to_s([p[u], p[v]]);
        let out = g.reach + HANDLE_GAP / zoom.max(1e-6);
        Some((
            g,
            flat(g.centre),
            (g.radius * zoom) as f32,
            flat(g.centre + g.handle * out),
        ))
    }

    /// What curves draw in 2D view `idx` and take of its left button and
    /// wheel: whether the button, and the wheel, are theirs this frame.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn view2d_curves(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        idx: usize,
        over: bool,
        to_s: &dyn Fn([f64; 2]) -> Pos2,
        to_w: &dyn Fn(Pos2) -> [f64; 2],
    ) -> (bool, bool) {
        let bending = self.ed.bending().is_some();
        if !bending && !self.ed.points.on && self.ui.curves.held.is_none() {
            return (false, false);
        }
        let kind = ViewKind::ALL[idx];
        let zoom = self.ui.views[idx].zoom;
        let (u, v) = kind.axes();
        let (ptr, pressed, down, shift, notch) = ui.input(|i| {
            let notch = i.events.iter().find_map(|e| match e {
                egui::Event::MouseWheel { delta, .. } if delta.y != 0.0 => Some(delta.y),
                _ => None,
            });
            (
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.modifiers.shift,
                notch,
            )
        });
        let circle = self.bend_screen(kind, zoom, to_s);
        if let Some(c) = &circle {
            draw_bend(painter, c);
        }
        let hit = |p: Pos2| {
            let (_, centre, radius, handle) = circle.as_ref()?;
            if dist(p, *handle) <= HANDLE_PICK {
                Some(BendPart::Handle)
            } else {
                (dist(p, *centre) <= radius.max(8.0)).then_some(BendPart::Circle)
            }
        };
        let on = self.ed.point_curves();
        let hover = ptr
            .filter(|_| over && !down)
            .and_then(|p| self.ed.point_at_2d(kind, to_w(p), GRAB_PX / zoom.max(1e-6)));
        let chosen = self.ed.chosen_points();
        for h in on {
            let Some(g) = self.ed.world.brushes.record(h).and_then(patch::world_grid) else {
                continue;
            };
            let at: Vec<_> = g.points.iter().map(|p| Some(to_s([p[u], p[v]]))).collect();
            draw_cage(painter, (g.width, g.height), &at, |i| {
                chosen.contains(&(h, i)) || hover == Some((h, i))
            });
        }
        // The wheel over the circle makes it a step bigger or smaller.
        let wheel =
            over && circle.as_ref().is_some_and(|c| c.0.active) && ptr.and_then(hit).is_some();
        if let Some(n) = notch.filter(|_| wheel) {
            self.bend(BendCommand::Resize(if n > 0.0 { 1 } else { -1 }));
        }
        if let Some(held) = self.ui.curves.held {
            match held {
                Held::Bend(i) if i == idx => match ptr.filter(|_| down) {
                    Some(p) => self.bend(BendCommand::Drag {
                        at: to_w(p),
                        free: shift,
                    }),
                    None => self.bend(BendCommand::Release),
                },
                Held::Points(i, from) if i == idx => match ptr.filter(|_| down) {
                    Some(p) => {
                        let at = to_w(p);
                        let mut by = [0.0; 3];
                        (by[u], by[v]) = (at[0] - from[0], at[1] - from[1]);
                        // A press alone moves nothing, not even to the grid.
                        if dist(p, to_s(from)) >= 1.0 {
                            self.curve(CurveCommand::Points(PointCommand::Drag(by)));
                        }
                    }
                    None => self.curve(CurveCommand::Points(PointCommand::Release)),
                },
                Held::Box(i, from) if i == idx => {
                    let Some(p) = ptr else { return (true, wheel) };
                    let r = Rect::from_two_pos(to_s(from), p);
                    if down {
                        painter.rect_filled(
                            r,
                            0.0,
                            Color32::from_rgba_unmultiplied(0, 180, 255, 30),
                        );
                        let edge = [
                            r.left_top(),
                            r.right_top(),
                            r.right_bottom(),
                            r.left_bottom(),
                            r.left_top(),
                        ];
                        painter.extend(Shape::dashed_line(
                            &edge,
                            Stroke::new(1.0, Color32::from_rgb(0, 200, 255)),
                            4.0,
                            3.0,
                        ));
                    } else {
                        let area = (r.width() >= 3.0 || r.height() >= 3.0).then(|| (from, to_w(p)));
                        // A click on another brush selects it, as ever.
                        if area.is_none() && !shift {
                            let other = self.ed.object_at_2d(kind, from, zoom);
                            let on = self.ed.point_curves();
                            if let Some(o) =
                                other.filter(|&o| !on.iter().any(|&h| ObjectRef::Brush(h) == o))
                            {
                                self.edit(Command::Select(vec![o]));
                            }
                        }
                        self.curve(CurveCommand::Points(PointCommand::Box {
                            view: kind,
                            area,
                            add: shift,
                        }));
                    }
                }
                _ => return (true, wheel),
            }
            if !down {
                self.ui.curves.held = None;
            }
            return (true, wheel);
        }
        if !(pressed && over) {
            return (bending, wheel);
        }
        let Some(p) = ui.input(|i| i.pointer.press_origin()).or(ptr) else {
            return (bending, wheel);
        };
        let at = to_w(p);
        self.ui.curves.held = if bending {
            match hit(p) {
                Some(part) => {
                    self.bend(BendCommand::Press {
                        view: kind,
                        part,
                        at,
                    });
                    Some(Held::Bend(idx))
                }
                None => Some(Held::Nothing),
            }
        } else if let Some(point) = self.ed.point_at_2d(kind, at, GRAB_PX / zoom.max(1e-6)) {
            let axes = vec![u, v];
            self.curve(CurveCommand::Points(PointCommand::Press {
                point,
                add: shift,
                axes,
            }));
            Some(Held::Points(idx, at))
        } else {
            // Beside the points: a drag box, unless on a Thing. Over another
            // brush too: in a room a wall is under everything.
            let any = !self.ed.point_curves().is_empty();
            let thing = any
                && matches!(
                    self.ed.object_at_2d(kind, at, zoom),
                    Some(ObjectRef::Thing(_))
                );
            // A corner of a brush selected with them is the brush's.
            let corner = self.ed.manip.hover.is_some();
            (any && !thing && !corner).then_some(Held::Box(idx, at))
        };
        (self.ui.curves.held.is_some(), wheel)
    }

    // -- the 3D view ---------------------------------------------------------

    /// The selected curves' cages and Bend's tip over the 3D view, the
    /// points taken there, and a curve's right-click menu. Whether the left
    /// button is theirs.
    pub(crate) fn view3d_curves(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        resp: &egui::Response,
    ) -> bool {
        let painter = ui.painter_at(rect);
        let (ptr, pressed, down, shift) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.modifiers.shift,
            )
        });
        let cam = self.cam;
        let ray = |p: Pos2| {
            let ndc = [
                (p.x - rect.min.x) / rect.width() * 2.0 - 1.0,
                1.0 - (p.y - rect.min.y) / rect.height() * 2.0,
            ];
            let d = cam.ray(ndc, rect.width() / rect.height());
            (
                DVec3::from_array(cam.pos.map(f64::from)),
                DVec3::from_array(d.map(f64::from)),
            )
        };
        // World units a pixel covers, a unit away.
        let unit = 2.0 * f64::from(self.cam.fov_y.to_radians() * 0.5).tan()
            / f64::from(rect.height().max(1.0));
        let points_on = !self.ed.point_curves().is_empty();
        let mut over: Option<PointRef> = None;
        if points_on && !self.looking() {
            if let Some(p) = ptr.filter(|_| resp.contains_pointer()) {
                let (o, d) = ray(p);
                over = self.ed.point_at_3d(o, d, unit * GRAB_PX);
            }
        }
        let curves = self.ed.selected_curves();
        if !curves.is_empty() {
            let chosen = self.ed.chosen_points();
            let panel = self
                .panel_point()
                .filter(|_| self.ui.curves.open && self.ed.bending().is_none());
            for h in curves {
                let Some(rec) = self.ed.world.brushes.record(h) else {
                    continue;
                };
                if self.ed.world.is_hidden(fio_world::ObjectRef::Brush(h)) {
                    continue;
                }
                let Some(g) = patch::world_grid(rec) else {
                    continue;
                };
                let at: Vec<_> = g.points.iter().map(|p| self.project(rect, *p)).collect();
                let hot = |i: usize| {
                    chosen.contains(&(h, i))
                        || over == Some((h, i))
                        || (!points_on && panel == Some((h, i)))
                };
                draw_cage(&painter, (g.width, g.height), &at, hot);
            }
        }
        let mut taken = self.bend_tip(&painter, rect, ptr, pressed);
        if resp.secondary_clicked() {
            self.ui.curves.menu3d = ptr.and_then(|p| {
                let (o, d) = ray(p);
                let (h, _) = fio_editor::pick::pick_face(&self.ed.world, o, d, |o| {
                    self.ed.view_hidden.contains(&o)
                })?;
                let rec = self.ed.world.brushes.record(h)?;
                // A brush as in the 2D views: a selected one, not locked.
                let brush = self.ed.selection.contains(&ObjectRef::Brush(h))
                    && !rec.get("lock").is_some_and(Value::truthy);
                (patch::is_curve(rec) || brush).then_some(h)
            });
            self.read_convert_style();
        }
        if let Some(h) = self.ui.curves.menu3d {
            let (mut act, mut to_curve) = (None, None);
            resp.context_menu(|ui| {
                qt::menu(ui);
                match self.ed.world.brushes.record(h) {
                    Some(rec) if patch::is_curve(rec) => act = curve_menu(ui, rec),
                    Some(_) => to_curve = self.brush_to_curve_menu(ui),
                    None => {}
                }
                qt::menu_strip(ui, qt::MENU_STRIP);
            });
            if let Some(a) = act {
                self.run_curve_act(h, a);
            }
            if let Some(kind) = to_curve {
                self.edit_now(Command::Select(vec![ObjectRef::Brush(h)]));
                self.create_curve(kind, (3, 3));
                self.ui.curves.menu3d = None;
            }
        }
        match self.ui.curves.held {
            Some(Held::Points3d(from, right, up)) => {
                match ptr.filter(|_| down) {
                    Some(p) if dist(p, from) >= 1.0 => {
                        let by = right * f64::from(p.x - from.x) - up * f64::from(p.y - from.y);
                        self.curve(CurveCommand::Points(PointCommand::Drag(by.to_array())));
                    }
                    Some(_) => {}
                    None => {
                        self.curve(CurveCommand::Points(PointCommand::Release));
                        self.ui.curves.held = None;
                    }
                }
                taken = true;
            }
            None if pressed && !taken && resp.contains_pointer() => {
                if let (Some(point), Some(p)) = (over, ptr) {
                    let at = self.ed.point_position(point).unwrap_or_default();
                    let away = (at - DVec3::from_array(self.cam.pos.map(f64::from)))
                        .length()
                        .max(1.0);
                    let (_, side, up) = self.cam.basis();
                    // `_axialize`: along the world axis each points most to.
                    let axial = |v: [f32; 3]| {
                        let k = (0..3).fold(0, |b, k| if v[k].abs() > v[b].abs() { k } else { b });
                        let mut a = [0.0; 3];
                        a[k] = f64::from(v[k].signum()) * unit * away;
                        DVec3::from_array(a)
                    };
                    self.curve(CurveCommand::Points(PointCommand::Press {
                        point,
                        add: shift,
                        axes: vec![0, 1, 2],
                    }));
                    self.ui.curves.held = Some(Held::Points3d(p, axial(side), axial(up)));
                    taken = true;
                }
            }
            _ => {}
        }
        taken
    }

    /// Bend's tip in the 3D view (`bend_tip`, `view_tool_tips.paint_tip`)
    /// and its close button.
    fn bend_tip(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        ptr: Option<Pos2>,
        pressed: bool,
    ) -> bool {
        let Some(text) = self
            .ed
            .bending()
            .filter(|_| !self.ui.curves.tip_closed)
            .map(|b| b.tip())
        else {
            return false;
        };
        let top = self
            .strip_rect(rect)
            .map_or(28.0, |s| (s.max.y - rect.min.y + 6.0).max(28.0));
        let tip = crate::view_tip::Tip {
            title: "BEND",
            text: &text,
            hint: BEND_HINT,
            top,
            centred: false,
        };
        let hot = crate::view_tip::paint(painter, rect, ptr, &tip);
        if hot && pressed {
            self.ui.curves.tip_closed = true;
        }
        hot && pressed
    }

    // -- the panel -----------------------------------------------------------

    /// The panel's chosen point (`hot_points`): the one chosen in the views,
    /// else its Row and Column.
    fn panel_point(&self) -> Option<PointRef> {
        let (h, rec) = self.panel_curve()?;
        if let Some(p) = self.ed.chosen_points().into_iter().find(|p| p.0 == h) {
            return Some(p);
        }
        let g = patch::world_grid(rec)?;
        let [r, c] = self.ui.curves.point;
        Some((h, r.min(g.height - 1) * g.width + c.min(g.width - 1)))
    }

    /// A curve's change from a panel field: one step for one drag of it.
    fn panel_edit(&mut self, resp: &egui::Response, field: u64, c: CurveCommand) {
        if resp.drag_started() || !resp.dragged() {
            self.ui.curves.run += 1;
        }
        let run = RUN + (self.ui.curves.run << 4) + field;
        self.edit(Command::Burst {
            run,
            label: "Edit Curve".into(),
            commands: vec![Command::Curve(c)],
        });
    }

    pub(crate) fn curves_window(&mut self, ctx: &egui::Context) {
        self.curve_dialog(ctx);
        if !self.ui.curves.open || !self.ui.curves.float {
            return;
        }
        let mut open = true;
        let tall = 720.0f32.min(ctx.content_rect().height() - 90.0);
        // Over the 3D view: the 2D views are where a curve is worked on.
        let at = self
            .ui
            .view3d
            .filter(|_| !self.ui.docks.is_outside(fio_app::docks::DockId::View3D))
            .map_or(pos2(60.0, 60.0), |v| v.min + vec2(12.0, 12.0));
        egui::Window::new("Curves")
            .open(&mut open)
            .default_pos(at)
            .default_size(vec2(W, tall))
            .min_width(W)
            .resizable(true)
            .vscroll(true)
            .show_dialog(ctx, |ui| self.curves_panel(ui));
        if !open {
            self.set_curves_panel(false);
        }
    }

    fn curves_panel(&mut self, ui: &mut egui::Ui) {
        let dim = Color32::from_gray(0xaa);
        let shown = self.panel_curve().map(|(h, r)| (h, r.clone()));
        let hint = match &shown {
            None => "Select a curve to edit it, or create one below. Select a brush first to make the shape fill it.".into(),
            Some((_, r)) => {
                let p = r.get(patch::KEY).and_then(Value::as_object);
                let text = |v: Option<&Value>| v.and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
                let name = text(r.get("name")).or_else(|| text(p?.get("preset"))).unwrap_or_else(|| "curve".into());
                format!("Editing {name}.")
            }
        };
        let r = row(ui, 1)[0];
        let c = qt::columns(r, &[None, Some(64.0), Some(64.0)], 6.0);
        ui.put(
            c[0],
            egui::Label::new(egui::RichText::new(hint).color(dim))
                .truncate()
                .halign(egui::Align::Min),
        );
        let (word, tip) = match self.ui.curves.float {
            true => ("Dock", "Put the Curves panel back in the Properties pane"),
            false => ("Float", "Open the Curves panel in a window of its own"),
        };
        if button(ui, c[1], word, tip) {
            self.ui.curves.float = !self.ui.curves.float;
            self.set_curves_panel(true);
        }
        if button(ui, c[2], "Close", "Close the Curves panel") {
            self.set_curves_panel(false);
        }
        // While bending, its fields first: nothing to scroll for.
        self.bend_fields(ui);
        group(ui, "Type", |ui| {
            let w = (ui.available_width() - 12.0) / 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (kind, name, _) in SHAPES {
                    let tip = if kind == "mesh" {
                        "Mesh\nA flat grid of control points (3 x 3; right-click it to add rows and columns)".into()
                    } else {
                        format!("{name}\n{SHAPE_TIP}")
                    };
                    if shape_button(ui, kind, vec2(w, 56.0), 44.0).on_hover_text(tip).clicked() {
                        self.create_curve(kind, (3, 3));
                    }
                }
            });
        });
        ui.add_enabled_ui(shown.is_some(), |ui| {
            group(ui, "Operations", |ui| {
                let r = row(ui, 2);
                if button(
                    ui,
                    r[0],
                    "Thicken... (Ctrl+T)",
                    "Give the curve a thickness: a copy behind it and seams along its open edges",
                ) {
                    self.thicken_curve();
                }
                if button(ui, r[1], "Transpose (Ctrl+Shift+M)", "Rows become columns") {
                    self.curve(CurveCommand::Transpose);
                }
                let r = row(ui, 2);
                if button(
                    ui,
                    r[0],
                    "Redisperse",
                    "Space the control points evenly (Rows: Ctrl+E)",
                ) {
                    let (_, along, between) = REDISPERSE[self.ui.curves.redisperse];
                    self.curve(CurveCommand::Redisperse { along, between });
                }
                let id = ui.scope_id().with("redisperse");
                qt::combo(
                    ui,
                    r[1],
                    id,
                    &mut self.ui.curves.redisperse,
                    &REDISPERSE.map(|r| r.0),
                );
                if self.ed.bending().is_none() {
                    let r = row(ui, 1)[0];
                    if button(ui, r, "Pipe Bender (B)", BEND_TIP) {
                        self.start_bend();
                    }
                    bend_icon(
                        ui.painter(),
                        Rect::from_center_size(
                            pos2(r.min.x + 20.0, r.center().y),
                            vec2(20.0, 20.0),
                        ),
                    );
                }
            });
        });
        ui.add_enabled_ui(shown.is_some(), |ui| {
            group(ui, "Control Points", |ui| {
                self.point_fields(ui, shown.as_ref())
            });
            group(ui, "Patch Settings", |ui| {
                self.patch_fields(ui, shown.as_ref())
            });
        });
    }

    fn point_fields(&mut self, ui: &mut egui::Ui, shown: Option<&(Handle, Map)>) {
        let g = shown.and_then(|(_, r)| patch::world_grid(r));
        let size = g.as_ref().map_or("-".to_string(), |g| {
            format!(
                "{} columns × {} rows  ({} × {} sections)",
                g.width,
                g.height,
                (g.width - 1) / 2,
                (g.height - 1) / 2
            )
        });
        ui.label(format!("Grid Size: {size}"));
        let (Some((h, _)), Some(g), Some((_, index))) = (shown, g, self.panel_point()) else {
            return;
        };
        let mut at = [index / g.width, index % g.width];
        let r = row(ui, 4);
        let mut chosen = false;
        for (k, (name, n)) in [("Row:", g.height), ("Column:", g.width)]
            .into_iter()
            .enumerate()
        {
            label(ui, r[2 * k], name);
            let labels: Vec<String> = (0..n).map(|i| i.to_string()).collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            chosen |= qt::combo(
                ui,
                r[2 * k + 1],
                ui.scope_id().with(name),
                &mut at[k],
                &labels,
            );
        }
        if chosen {
            self.ui.curves.point = at;
            // In the views too, so a drag there moves it.
            if self.ed.points.on {
                self.curve(CurveCommand::Points(PointCommand::Choose(vec![(
                    *h,
                    at[0] * g.width + at[1],
                )])));
            }
        }
        let point = g.at(at[0], at[1]);
        let r = row(ui, 3);
        for (k, axis) in ["X:", "Y:", "Z:"].into_iter().enumerate() {
            let c = qt::columns(r[k], &[Some(16.0), None], 4.0);
            label(ui, c[0], axis);
            let mut v = point[k];
            let max = fio_geometry::MAX_BRUSH_EXTENT;
            let resp = num(ui, c[1], &mut v, -max..=max, 8.0, 1, "");
            if resp.changed() && !chosen && (v - point[k]).abs() > 1e-9 {
                let mut to = point.to_array();
                to[k] = v;
                self.panel_edit(
                    &resp,
                    k as u64,
                    CurveCommand::SetPoint {
                        curve: *h,
                        index,
                        at: to,
                    },
                );
            }
        }
        let r = row(ui, 1);
        let on = self.ed.points.on;
        let text = if on {
            "Leave the Points (Esc)"
        } else {
            "Edit Points in Views (Vertex mode)"
        };
        if button(ui, r[0], text, "Drag the control points in the 2D and 3D views; drag a box round several to move them together") {
            self.set_component_mode(if on { ComponentMode::Object } else { ComponentMode::Vertex });
            if !on {
                self.curve(CurveCommand::Points(PointCommand::Choose(vec![(*h, index)])));
            }
        }
    }

    fn patch_fields(&mut self, ui: &mut egui::Ui, shown: Option<&(Handle, Map)>) {
        if let Some((h, rec)) = shown {
            let p = rec
                .get(patch::KEY)
                .and_then(Value::as_object)
                .expect("a curve");
            let (across, down) = patch::subdivisions(p);
            let mut sub = [across as i64, down as i64];
            for k in 0..2 {
                let r = row(ui, 2);
                label(ui, r[0], ["Horizontal:", "Vertical:"][k]);
                let range = patch::MIN_SUBDIVISIONS as f64..=patch::MAX_SUBDIVISIONS as f64;
                let mut v = sub[k] as f64;
                let resp = num(ui, r[1], &mut v, range, 1.0, 0, "")
                    .on_hover_text("Subdivisions of each section, fixed (no LOD)");
                if v as i64 != sub[k] {
                    sub[k] = v as i64;
                    self.panel_edit(
                        &resp,
                        4 + k as u64,
                        CurveCommand::Subdivisions { curve: *h, sub },
                    );
                }
            }
            ui.horizontal(|ui| {
                let on = patch::collides(rec);
                if check(ui, "Collision", on, true)
                    .on_hover_text(COLLISION_NOTE)
                    .clicked()
                {
                    self.curve(CurveCommand::Collision {
                        curves: vec![*h],
                        on: !on,
                    });
                }
                ui.add_space(20.0);
                let flat = p.get("cap_texture").is_some_and(Value::truthy);
                let tip = "Lay the texture flat across the surface, as on a cap (Ctrl+Shift+N)";
                if check(ui, "Cap Texture (flat)", flat, true)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.curve(CurveCommand::SetCapTexture {
                        curve: *h,
                        on: !flat,
                    });
                }
            });
        }
        ui.label(egui::RichText::new(COLLISION_NOTE).color(Color32::from_gray(0xaa)));
    }

    /// The bend's fields, only while bending.
    fn bend_fields(&mut self, ui: &mut egui::Ui) {
        let Some(b) = self.ed.bending() else { return };
        let (angle, radius, pos, side, length) =
            (b.angle, b.radius, b.pos, b.side, b.frame().length);
        let mut set = BendSettings::default();
        let mut keep = None;
        // Enter in a number field keeps the bend once the number is read.
        let entered = ui.input(|i| i.key_pressed(Key::Enter));
        group(ui, "Bend", |ui| {
            ui.label(egui::RichText::new(BEND_NOTE).color(Color32::from_gray(0xaa)));
            let mut field = |ui: &mut egui::Ui,
                             r: Rect,
                             v: f64,
                             range,
                             step,
                             decimals,
                             suffix: &str,
                             tip: &str| {
                let mut new = v;
                let resp = num(ui, r, &mut new, range, step, decimals, suffix).on_hover_text(tip);
                if resp.lost_focus() && entered {
                    keep = Some(true);
                }
                (resp.changed() && (new - v).abs() > 1e-9).then_some(new)
            };
            let r = row(ui, 1);
            let c = qt::columns(r[0], &[Some(50.0), None, Some(80.0)], 6.0);
            label(ui, c[0], "Angle:");
            // The slider is 0 to 100: half a turn each way.
            let mut at = ((angle.clamp(-180.0, 180.0) + 180.0) / 3.6).round() as i64;
            let was = at;
            qt::slider(ui, c[1], ui.scope_id().with("bend_slider"), &mut at).on_hover_text(
                "How far round the circle the curve wraps (negative: the other end)",
            );
            if at != was {
                set.angle = Some(at as f64 * 3.6 - 180.0);
            }
            let tip = "Left / Right: 5 degrees (Shift: 1)";
            set.angle = field(ui, c[2], angle, -360.0..=360.0, 5.0, 1, "°", tip).or(set.angle);
            let r = row(ui, 2);
            label(ui, r[0], "Circle radius:");
            let tip = "The circle the curve wraps round: a number of grid steps, so a smaller grid makes it smaller (Up / Down, \
                       or scroll over it in a 2D view)";
            set.radius = field(ui, r[1], radius, 0.25..=8192.0, 8.0, 2, "", tip);
            let r = row(ui, 2);
            label(ui, r[0], "Position along:");
            let tip = "Where along the curve the circle touches it, from its start (drag the circle in a 2D view)";
            set.pos = field(ui, r[1], pos, 0.0..=length.max(0.0), 8.0, 1, "", tip);
            let r = row(ui, 2);
            label(ui, r[0], "Side:");
            let mut other = usize::from(side < 0.0);
            if qt::combo(
                ui,
                r[1],
                ui.scope_id().with("bend_side"),
                &mut other,
                &["This side", "Other side"],
            ) {
                set.other_side = Some(other == 1);
            }
            let r = row(ui, 2);
            if button(ui, r[0], "Apply (Enter)", "Keep the bend") {
                keep = Some(true);
            }
            if button(ui, r[1], "Cancel (Esc)", "Put the curve back") {
                keep = Some(false);
            }
        });
        if set != BendSettings::default() {
            self.bend(BendCommand::Set(set));
        }
        if let Some(keep) = keep {
            self.bend(BendCommand::End { keep });
        }
    }

    /// Cap's, Thicken's and Simple Patch Mesh's question.
    fn curve_dialog(&mut self, ctx: &egui::Context) {
        let Some(ask) = &mut self.ui.curves.ask else {
            return;
        };
        let sizes: Vec<String> = (patch::MIN_POINTS..=patch::MAX_POINTS)
            .step_by(2)
            .map(|n| n.to_string())
            .collect();
        let sizes: Vec<&str> = sizes.iter().map(String::as_str).collect();
        let title = match ask {
            Ask::Cap(_) => "Cap",
            Ask::Thicken { .. } => "Thicken Curve",
            Ask::Mesh(..) => "Simple Patch Mesh",
        };
        let mut answer = None;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .default_width(280.0)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show_dialog(ctx, |ui| {
                ui.set_width(280.0);
                let line = |ui: &mut egui::Ui, name: &str, options: &[&str], at: &mut usize| {
                    let r = row(ui, 2);
                    label(ui, r[0], name);
                    qt::combo(ui, r[1], ui.scope_id().with(name), at, options);
                };
                match ask {
                    Ask::Cap(k) => line(ui, "Cap type:", &CapKind::ALL.map(|c| c.1), k),
                    Ask::Mesh(w, h) => {
                        line(ui, "Width (columns):", &sizes, w);
                        line(ui, "Height (rows):", &sizes, h);
                    }
                    Ask::Thicken {
                        amount,
                        seams,
                        group,
                    } => {
                        let r = row(ui, 2);
                        label(ui, r[0], "Amount:");
                        num(ui, r[1], amount, -1024.0..=1024.0, 1.0, 1, "");
                        let tip = "Close the open edges between the curve and its copy";
                        if check(ui, "Seams", *seams, true)
                            .on_hover_text(tip)
                            .clicked()
                        {
                            *seams = !*seams;
                        }
                        if check(ui, "Group the result", *group, true).clicked() {
                            *group = !*group;
                        }
                    }
                }
                ui.add_space(6.0);
                let r = row(ui, 2);
                if qt::button(ui, r[0], ui.scope_id().with("ok"), "OK", true).clicked()
                    || ui.input(|i| i.key_pressed(Key::Enter))
                {
                    answer = Some(true);
                }
                if button(ui, r[1], "Cancel", "") || ui.input(|i| i.key_pressed(Key::Escape)) {
                    answer = Some(false);
                }
            });
        let Some(ok) = answer else { return };
        let Some(ask) = self.ui.curves.ask.take().filter(|_| ok) else {
            return;
        };
        match ask {
            Ask::Cap(k) => self.curve(CurveCommand::Cap(Some(CapKind::ALL[k].0))),
            Ask::Thicken {
                amount,
                seams,
                group,
            } => self.curve(CurveCommand::Thicken {
                amount,
                seams,
                group,
            }),
            Ask::Mesh(w, h) => self.create_curve("mesh", (2 * w + 3, 2 * h + 3)),
        }
    }

    // -- a brush's right-click -------------------------------------------------

    /// `curve_convert_style()`, read as the menu opens.
    pub(crate) fn read_convert_style(&mut self) {
        let text = self.ui.settings.read_text();
        self.ui.curves.convert_style =
            fio_app::settings::get_ini(&text, "Editor", "curve_convert_menu");
    }

    /// `add_brush_to_curve_actions(menu, brush)`: the shape chosen.
    pub(crate) fn brush_to_curve_menu(&self, ui: &mut egui::Ui) -> Option<&'static str> {
        let mut chosen = None;
        let style = self.ui.curves.convert_style.as_deref().unwrap_or("buttons");
        if matches!(style, "items" | "icon_items") {
            for (kind, name, tip) in SHAPES {
                let icon = style == "icon_items";
                let text = format!("{}Make {name}", if icon { "      " } else { "" });
                let resp = ui.button(text).on_hover_text(tip);
                if icon {
                    let c = pos2(resp.rect.min.x + 14.0, resp.rect.center().y);
                    shape_icon(
                        ui.painter(),
                        Rect::from_center_size(c, vec2(16.0, 16.0)),
                        kind,
                    );
                }
                if resp.clicked() {
                    chosen = Some(kind);
                    ui.close();
                }
            }
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for (kind, name, tip) in SHAPES {
                    let tip = format!("{name}: {}", tip.to_lowercase());
                    if shape_button(ui, kind, vec2(35.0, 35.0), 24.0)
                        .on_hover_text(tip)
                        .clicked()
                    {
                        chosen = Some(kind);
                        ui.close();
                    }
                }
            });
        }
        ui.separator();
        chosen
    }
}

/// `View2D.draw_bend_gizmo`.
fn draw_bend(
    p: &egui::Painter,
    (g, centre, radius, handle): &(fio_editor::curve_bend::BendGizmo, Pos2, f32, Pos2),
) {
    let (centre, radius, handle) = (*centre, *radius, *handle);
    if !g.active {
        // Another view's: a press on it bends in that view.
        let faint = Color32::from_rgba_unmultiplied(124, 196, 255, 110);
        let ring: Vec<Pos2> = (0..=72)
            .map(|i| centre + radius * egui::Vec2::angled(i as f32 / 72.0 * std::f32::consts::TAU))
            .collect();
        p.extend(Shape::dashed_line(&ring, Stroke::new(1.2, faint), 5.0, 4.0));
        p.extend(Shape::dashed_line(
            &[centre, handle],
            Stroke::new(1.2, faint),
            5.0,
            4.0,
        ));
        p.circle(
            handle,
            HANDLE_SIZE - 2.0,
            Color32::from_rgba_unmultiplied(79, 209, 58, 70),
            Stroke::new(1.2, faint),
        );
        p.text(
            centre + vec2(0.0, radius + 4.0),
            Align2::CENTER_TOP,
            "click to bend in this view",
            FontId::proportional(11.0),
            faint,
        );
        return;
    }
    p.circle(
        centre,
        radius,
        Color32::from_rgba_unmultiplied(124, 196, 255, 28),
        Stroke::new(1.5, BLUE),
    );
    for d in [vec2(5.0, 0.0), vec2(0.0, 5.0)] {
        p.line_segment([centre - d, centre + d], Stroke::new(1.2, BLUE));
    }
    p.extend(Shape::dashed_line(
        &[centre, handle],
        Stroke::new(1.2, BLUE),
        6.0,
        5.0,
    ));
    p.circle(
        handle,
        HANDLE_SIZE,
        GREEN,
        Stroke::new(1.5, Color32::from_rgb(18, 40, 14)),
    );
    // The angle beyond the handle, along the line.
    let text = format!("{}°", (g.angle * 1e3).round() / 1e3);
    let t = p.layout_no_wrap(text, FontId::proportional(14.0), Color32::WHITE);
    let way = (handle - centre).normalized();
    let half = t.size() * 0.5;
    let at =
        handle + way * (HANDLE_SIZE + 6.0 + way.x.abs() * half.x + way.y.abs() * half.y) - half;
    p.galley_with_override_text_color(
        at + vec2(1.0, 1.0),
        t.clone(),
        Color32::from_black_alpha(160),
    );
    p.galley(at, t, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The panel is a tab of Properties, off the 2D views; a bend begun
    /// where the curve is seen end-on turns to a view that shows its circle.
    #[test]
    fn the_panel_is_a_tab_and_a_bend_can_be_seen() {
        let mut a = crate::console_tests::app("curves-tab");
        a.ui.settings.layout = fio_app::settings::ViewLayout::Radiant;
        a.create_curve("cylinder", (3, 3));
        a.ui.tab = 0;
        a.start_bend();
        assert!(a
            .ed
            .bending()
            .is_some_and(|b| b.gizmo(ViewKind::Top).is_none()));
        assert!(a.ui.tab != 0 && a.ed.bending().unwrap().gizmo(a.active_2d_view()).is_some());
        assert!(a.curves_docked() && a.curves_seen());
        a.open_navigation(true);
        assert!(
            !a.curves_seen() && a.ui.curves.open,
            "behind Navigation, still there"
        );
        a.set_curves_panel(true);
        assert!(a.curves_seen() && !a.ui.nav.tab);
        a.set_curves_panel(false);
        a.sim_home();
        assert!(!a.curves_docked() && a.ed.bending().is_none());
    }
}

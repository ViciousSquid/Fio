//! The Surface Inspector (`editor/surface_inspector.py`): the panel a face's
//! texture mapping is edited from, and what the main window does to the face
//! it is on: Fit (Shift+5), the quarter turns (Page Up / Page Down,
//! Shift+arrows), the nudge (arrows).
//!
//! The panel holds no copy of the mapping: every frame it shows the face's
//! record in the World, and an edit is a `Command` at once
//! (`App::edit_faces`), so the views and the panel cannot disagree. A run of
//! edits less than 0.6 s apart is one undo step (`Command::Burst`).
//!
//! Rust only: Copy and Paste, a face's texture and mapping put on others.

use super::*;
use crate::qt::{self, Rows};
use egui::{Id, Response, Ui};
use fio_editor::face_texture::{self as ft, Set, Steps};
use fio_geometry::faces;
use fio_json::Map;
use fio_world::Handle;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const W: f32 = 404.0;
const ROW: f32 = 28.0;
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);

/// Edits that follow each other closely enough to be one undo step.
#[derive(Default)]
pub(super) struct Run {
    id: u64,
    until: Option<Instant>,
}

impl Run {
    /// The run an edit made now belongs to (`Command::Burst`'s): the last
    /// one when that was less than `idle` ago.
    pub fn now(&mut self, idle: Duration) -> u64 {
        let now = Instant::now();
        if self.until.is_none_or(|t| now >= t) {
            self.id = Run::fresh();
        }
        self.until = Some(now + idle);
        self.id
    }

    pub fn close(&mut self) {
        self.until = None;
    }

    /// A run of its own.
    pub fn fresh() -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }
}

fn sid(part: &str) -> egui::Id {
    egui::Id::unique(("surface-inspector", part))
}

/// A face: its brush (and the brush's id, by which it is found again when an
/// undo made the brush anew) and its key.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Target {
    pub brush: Handle,
    pub id: String,
    pub face: String,
}

/// The panel's own state.
pub(super) struct SurfaceWin {
    pub open: bool,
    /// `target`: the face being edited.
    pub target: Option<Target>,
    /// `face_texture_target`: the face textured or picked last.
    pub last: Option<Target>,
    /// "Whole brush", not "This face".
    pub whole: bool,
    pub steps: Steps,
    /// Fit's W and H.
    pub fit: (f64, f64),
    run: Run,
    copied: Option<ft::Transform>,
    /// Raise the window (it was asked for).
    raise: bool,
}

impl Default for SurfaceWin {
    fn default() -> Self {
        SurfaceWin {
            open: false,
            target: None,
            last: None,
            whole: false,
            steps: Steps {
                shift: (0.125, 0.125),
                scale: (0.5, 0.5),
                angle: 45.0,
            },
            fit: (1.0, 1.0),
            run: Run::default(),
            copied: None,
            raise: false,
        }
    }
}

/// How a [`spin`] behaves: a `QDoubleSpinBox`'s settings.
#[derive(Clone, Copy)]
pub(crate) struct Spin {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub decimals: usize,
    pub suffix: &'static str,
    pub wrap: bool,
}

impl Spin {
    pub const fn new(min: f64, max: f64, step: f64, decimals: usize) -> Spin {
        Spin {
            min,
            max,
            step,
            decimals,
            suffix: "",
            wrap: false,
        }
    }

    fn stepped(&self, v: f64, up: bool) -> f64 {
        let v = self.round(v + if up { self.step } else { -self.step });
        match self.wrap {
            true if v > self.max => self.min,
            true if v < self.min => self.max,
            _ => v.clamp(self.min, self.max),
        }
    }

    /// As the field shows it (Qt's `round`: half away from zero).
    pub fn round(&self, v: f64) -> f64 {
        let k = 10f64.powi(self.decimals as i32);
        (v * k).round() / k
    }

    fn text(&self, v: f64) -> String {
        format!("{:.*}{}", self.decimals, self.round(v) + 0.0, self.suffix)
    }

    fn parse(&self, text: &str) -> Option<f64> {
        let t = text.trim().trim_end_matches(self.suffix.trim()).trim();
        let v: f64 = t.replace(',', ".").parse().ok()?;
        let v = self.round(v);
        (v.is_finite() && v >= self.min && v <= self.max).then_some(v)
    }
}

/// A `QDoubleSpinBox`: typing changes the value as it is typed, the arrows
/// (held: again and again) and, while the field has the keyboard, the Up and
/// Down keys and the wheel step it. Over a field that was not clicked into
/// the wheel does nothing (`_guard_controls`). Whether the value changed.
pub(crate) fn spin(ui: &mut Ui, r: Rect, id: Id, v: &mut f64, s: &Spin, tip: &str) -> bool {
    let q = qt::p();
    let buttons = Rect::from_min_max(
        pos2(r.max.x - 21.0, r.min.y + 1.0),
        pos2(r.max.x - 5.0, r.max.y - 1.0),
    );
    let text_r = Rect::from_min_max(
        pos2(r.min.x + 10.0, r.min.y + 2.0),
        pos2(buttons.min.x - 2.0, r.max.y - 2.0),
    );
    let (edit, buf) = (id.with("edit"), id.with("buf"));
    let focused = ui.memory(|m| m.has_focus(edit));
    let hovered = ui.is_enabled() && ui.rect_contains_pointer(r);
    let painter = ui.painter().clone();
    painter.rect_filled(r, 0.0, if hovered { q.field_hover } else { q.field });
    if focused {
        painter.rect_stroke(r, 0.0, Stroke::new(1.0, q.accent), StrokeKind::Inside);
    }
    let mut step: Option<bool> = None;
    if focused {
        let (up, down, wheel) = ui.input_mut(|i| {
            let up = i.consume_key(Modifiers::NONE, Key::ArrowUp);
            let down = i.consume_key(Modifiers::NONE, Key::ArrowDown);
            let wheel = i.events.iter().find_map(|e| match e {
                egui::Event::MouseWheel { delta, .. } if delta.y != 0.0 => Some(delta.y > 0.0),
                _ => None,
            });
            (up, down, wheel)
        });
        step = match (up, down) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => wheel.filter(|_| hovered),
        };
    }
    let mut text: String = ui
        .data(|d| d.get_temp::<String>(buf))
        .unwrap_or_else(|| s.text(*v));
    let te = egui::TextEdit::singleline(&mut text)
        .id(edit)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .text_color(q.text)
        .desired_width(text_r.width());
    let resp = ui.put(text_r, te);
    if !tip.is_empty() {
        resp.clone().on_hover_text(tip);
    }
    let old = *v;
    if resp.has_focus() {
        if resp.changed() {
            if let Some(n) = s.parse(&text) {
                *v = n;
            }
        }
        ui.data_mut(|d| d.insert_temp(buf, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(buf));
    }
    for (up, r) in [
        (
            true,
            Rect::from_min_max(buttons.min, pos2(buttons.max.x, buttons.center().y)),
        ),
        (
            false,
            Rect::from_min_max(pos2(buttons.min.x, buttons.center().y), buttons.max),
        ),
    ] {
        let b = ui.interact(r, id.with(up), Sense::click_and_drag());
        painter.rect_filled(
            r,
            0.0,
            if b.hovered() {
                q.sub_button_hover
            } else {
                q.sub_button
            },
        );
        qt::chevron(ui, r.center(), 10.0, up, q.dim);
        // At once, then held: after 0.3 s, every 0.1 s (Qt's auto repeat).
        let next = id.with(("next", up));
        if b.is_pointer_button_down_on() {
            let now = ui.input(|i| i.time);
            let due: Option<f64> = ui.data(|d| d.get_temp(next));
            if due.is_none_or(|t| now >= t) {
                step = Some(up);
                ui.data_mut(|d| d.insert_temp(next, now + if due.is_none() { 0.3 } else { 0.1 }));
            }
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        } else {
            // Pressed and let go within one frame: it was never seen held.
            let held = ui.data_mut(|d| d.remove_temp::<f64>(next)).is_some();
            if b.clicked() && !held {
                step = Some(up);
            }
        }
    }
    if let Some(up) = step {
        *v = s.stepped(*v, up);
        ui.data_mut(|d| d.remove::<String>(buf));
    }
    *v != old
}

/// A push button with its own fill (`setStyleSheet`), or the panel's; `on`:
/// a checked one, in the accent.
fn push(ui: &mut Ui, r: Rect, id: Id, text: &str, fill: Option<Color32>, on: bool) -> Response {
    let resp = if on {
        qt::button(ui, r, id, text, true)
    } else if let Some(fill) = fill {
        let resp = ui.interact(r, id, Sense::click());
        let c = if resp.hovered() {
            fill.gamma_multiply(1.15)
        } else {
            fill
        };
        ui.painter()
            .rect_filled(r, 0.0, if ui.is_enabled() { c } else { qt::p().field });
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            text,
            qt::bold(ui),
            Color32::WHITE,
        );
        resp
    } else {
        qt::button(ui, r, id, text, false)
    };
    resp
}

/// A `QRadioButton`.
fn radio(ui: &mut Ui, r: Rect, id: Id, on: bool, text: &str) -> bool {
    let q = qt::p();
    let resp = ui.interact(r, id, Sense::click());
    let c = pos2(r.min.x + 9.0, r.center().y);
    let painter = ui.painter();
    painter.circle_filled(c, 8.0, if resp.hovered() { q.off_hover } else { q.off });
    painter.circle_stroke(
        c,
        8.0,
        Stroke::new(1.0, if on { q.accent } else { q.off_border }),
    );
    if on {
        painter.circle_filled(c, 4.5, q.accent);
    }
    painter.text(
        pos2(c.x + 14.0, c.y),
        egui::Align2::LEFT_CENTER,
        text,
        qt::font(ui),
        q.text,
    );
    resp.clicked()
}

/// Draw `f` in a child that takes no input and is dimmed unless `on`.
pub(super) fn enabled<R>(ui: &mut Ui, on: bool, f: impl FnOnce(&mut Ui) -> R) -> R {
    let r = ui.max_rect();
    ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
        if !on {
            ui.disable();
        }
        f(ui)
    })
    .inner
}

/// What a control of the panel asked for.
pub(super) enum Do {
    Set(Set, &'static str),
    Natural(bool),
    Axial,
    Flip(bool, bool),
    Match,
    Fit,
    Apply,
    Pick(bool),
    /// The GUI Editor on the face shown.
    Gui,
    Face(String),
    Copy,
    Paste,
}

/// The Shift+arrow turns, and which way a plain arrow nudges.
const ARROWS: [(Key, f64, bool); 4] = [
    (Key::ArrowRight, 1.0, true),
    (Key::ArrowUp, 1.0, false),
    (Key::ArrowLeft, -1.0, true),
    (Key::ArrowDown, -1.0, false),
];

const PICK_TIP: &str = "Toggle Face Selection Mode (as the Asset Browser's FACE)\n\
Click a face in the 3D view to texture it\n\
Shift+arrows (or Page Up / Page Down) rotate the selected face's texture;\n\
arrows nudge it; Shift+5 fits it";
const GUI_TIP: &str = "Open the GUI Editor for this face: the interactive screen on a\n\
tools/gui face -- text, buttons, images and lists, wired to I/O\n\
and LogicState";
const FACE_TIP: &str = "The face these controls edit.\nEach face keeps its own projection, so one side can be Natural \
while another is Fit.";
const NATURAL_TIP: &str = "One texel per world unit — the texture at its own size, neither\n\
stretched nor squashed, whatever the face's dimensions.\n\
Stays on: resizing the brush reveals more texture instead of\n\
stretching it.  Setting a scale by hand switches it off.";
const AXIAL_TIP: &str = "Back to a plain world-axis projection at natural size, dropping\n\
any texture rotation the face picked up from turning its brush";
const FIT_BTN_TIP: &str = "Fit the texture to the face: W times across it and H times up\n\
it (the Fit values above). The same as FIT in the Asset Browser.";
const ROTATE_TIP: &str = "Rotation of the texture on the target, in degrees.\n\
Applies to this face or every face of the brush, as the Apply to setting says.";

/// `_texture_size`: a texture's pixels.
pub(crate) fn texture_size(textures: Option<&mut fio_app::textures::Textures>, name: Option<&str>) -> (f64, f64) {
    if let (Some(n), Some(t)) = (name.filter(|n| !n.is_empty()), textures) {
        let (id, (w, h)) = t.resolve(n);
        if id != fio_app::textures::MISSING {
            return (w as f64, h as f64);
        }
    }
    ft::DEFAULT_TEXTURE_SIZE
}

impl App {
    fn brush_target(&self, brush: Handle, face: &str) -> Option<Target> {
        let r = self.ed.world.brushes.row(brush)?;
        Some(Target {
            brush,
            id: self.ed.world.brushes.ids[r].to_string(),
            face: face.to_string(),
        })
    }

    /// The target with its brush found again: by its id after an undo that
    /// made it anew. None when the brush is gone.
    fn alive(&self, t: &Target) -> Option<Target> {
        if self.ed.world.brushes.row(t.brush).is_some() {
            return Some(t.clone());
        }
        match self.ed.world.lookup_id(&t.id) {
            Some(ObjectRef::Brush(h)) if !t.id.is_empty() => Some(Target {
                brush: h,
                ..t.clone()
            }),
            _ => None,
        }
    }

    /// The brush record of a target.
    pub(super) fn face_record_of(&self, t: &Target) -> Option<&Map> {
        let w = &self.ed.world.brushes;
        w.row(t.brush).map(|r| &w.records[r])
    }

    fn selected_brushes(&self) -> Vec<Handle> {
        let sel = self.ed.selection.iter();
        sel.filter_map(|o| match o {
            ObjectRef::Brush(h) => Some(*h),
            _ => None,
        })
        .collect()
    }

    /// `selected_face_target`: the face the open panel is on.
    pub(super) fn selected_face(&self) -> Option<Target> {
        let w = &self.ui.surface;
        w.target
            .as_ref()
            .filter(|_| w.open && !self.playing())
            .cloned()
    }

    /// `toggle_surface_inspector` (T, Shift+S, the Inspector button).
    pub(super) fn toggle_surface_inspector(&mut self) {
        if self.playing() {
            return;
        }
        if self.ui.surface.open {
            self.close_surface_inspector();
            return;
        }
        let hovered = self
            .ui
            .assets
            .hover_face
            .clone()
            .filter(|_| self.ui.assets.face_mode);
        let hovered = hovered.and_then(|(h, f)| self.brush_target(h, &f));
        let last = self.ui.surface.last.clone().and_then(|t| self.alive(&t));
        let target = hovered.or(last);
        self.ui.surface.open = true;
        self.ui.surface.raise = true;
        self.ui.surface.target = target;
        self.sync_surface_inspector();
    }

    /// `show_surface_inspector(brush, face)`.
    pub(super) fn show_surface_inspector(&mut self, brush: Handle, face: &str) {
        self.ui.surface.target = self.brush_target(brush, face);
        self.ui.surface.raise |= !self.ui.surface.open;
        self.ui.surface.open = true;
    }

    /// `hideEvent`: closing the panel leaves Face Mode, whose clicks would
    /// go on texturing faces with nothing showing why, and lets go of the
    /// face.
    fn close_surface_inspector(&mut self) {
        let w = &mut self.ui.surface;
        w.open = false;
        w.target = None;
        w.run.close();
        if self.ui.assets.face_mode {
            self.toggle_face_mode(false);
        }
    }

    /// `sync_surface_inspector`: the face is found again after an undo; a
    /// panel on nothing takes the first face of the first selected brush.
    fn sync_surface_inspector(&mut self) {
        let mut target = self.ui.surface.target.take().and_then(|t| self.alive(&t));
        if target.is_none() {
            target = self.selected_brushes().first().and_then(|&h| {
                let r = self.ed.world.brushes.row(h)?;
                let keys = faces::face_keys(&self.ed.world.brushes.records[r]);
                self.brush_target(h, keys.first()?)
            });
        }
        self.ui.surface.target = target;
    }

    /// `_remember_target`, `face_texture_target`.
    pub(super) fn remember_face(&mut self, brush: Handle, face: &str) {
        self.ui.surface.last = self.brush_target(brush, face);
    }

    /// `target_faces`: this face, or every face of every selected brush (of
    /// the face's own brush when that is not selected).
    fn target_faces(&self) -> Vec<(Handle, Vec<String>)> {
        let Some(t) = self.ui.surface.target.as_ref() else {
            return Vec::new();
        };
        if !self.ui.surface.whole {
            return vec![(t.brush, vec![t.face.clone()])];
        }
        let mut brushes = self.selected_brushes();
        if !brushes.contains(&t.brush) {
            brushes = vec![t.brush];
        }
        self.every_face(&brushes)
    }

    fn every_face(&self, brushes: &[Handle]) -> Vec<(Handle, Vec<String>)> {
        let w = &self.ed.world.brushes;
        let rows = brushes.iter().filter_map(|&h| w.row(h).map(|r| (h, r)));
        rows.map(|(h, r)| (h, faces::face_keys(&w.records[r])))
            .collect()
    }

    /// `_texture_size`: a texture's pixels.
    fn face_texture_size(&mut self, name: Option<&str>) -> (f64, f64) {
        texture_size(self.scene.textures.as_mut(), name)
    }

    /// Change faces, as part of undo step `run`: `f` is handed the record,
    /// the face and its texture's size. The changed brushes' notes
    /// (`settle_clip`) are shown.
    fn edit_faces(
        &mut self,
        targets: &[(Handle, Vec<String>)],
        run: u64,
        label: &str,
        f: impl Fn(&mut Map, &str, (f64, f64)),
    ) {
        let mut commands = Vec::new();
        let mut said = None;
        for (h, keys) in targets {
            let Some(r) = self.ed.world.brushes.row(*h) else {
                continue;
            };
            let mut rec = self.ed.world.brushes.records[r].clone();
            for key in keys {
                let texture = faces::face_record(&rec, key).texture;
                let size = self.face_texture_size(texture.as_deref());
                f(&mut rec, key, size);
            }
            said = ft::settle_clip(&mut rec).or(said);
            if rec != self.ed.world.brushes.records[r] {
                commands.push(Command::SetBrushRecord {
                    brush: *h,
                    label: label.into(),
                    record: rec,
                });
            }
        }
        if !commands.is_empty() {
            // Now, not after the frame: a second change this frame (a key
            // held, a wheel) starts from this one.
            self.edit_now(Command::Burst {
                run,
                label: label.into(),
                commands,
            });
        }
        if let Some(said) = said {
            self.ui.status = said;
        }
    }

    /// FIT and Shift+5 (`fit_textures`): the panel's face or faces, else
    /// every face of every selected brush, one undo step.
    pub(super) fn fit_textures(&mut self) {
        if self.playing() {
            return;
        }
        let repeat = self.ui.surface.fit;
        let on_face = self.selected_face().is_some();
        let (faces, brushes) = if on_face {
            (self.target_faces(), 0)
        } else {
            let brushes = self.selected_brushes();
            (self.every_face(&brushes), brushes.len())
        };
        if !on_face && brushes == 0 {
            self.ui.status = "Fit: select a brush or pick a face first".into();
            return;
        }
        let run = if on_face {
            self.surface_run()
        } else {
            Run::fresh()
        };
        self.edit_faces(&faces, run, "Fit", |rec, key, _| {
            ft::apply_fit(rec, key, repeat)
        });
        let n: usize = faces.iter().map(|(_, k)| k.len()).sum();
        self.ui.status = match (on_face, n, brushes) {
            (true, 1, _) => format!("Fit: {}", faces[0].1[0]),
            (true, ..) => format!("Fit: {n} faces"),
            (false, _, 1) => "Fit: all faces".into(),
            _ => format!("Fit: all faces of {brushes} brushes"),
        };
    }

    fn surface_run(&mut self) -> u64 {
        // UNDO_IDLE_MS.
        self.ui.surface.run.now(Duration::from_millis(600))
    }

    /// `rotate_textures`: a quarter turn of the panel's face or faces; in
    /// Face Mode of the face under the cursor (or textured last); else of
    /// every face of the primary brush. Each its own undo step.
    pub(super) fn rotate_textures(&mut self, sign: f64) {
        if self.playing() {
            return;
        }
        let delta = 90.0 * sign;
        let faces = if let Some(t) = self.selected_face() {
            self.ui.surface.last = Some(t);
            self.target_faces()
        } else if self.ui.assets.face_mode {
            let hovered = self.ui.assets.hover_face.clone();
            let last = self.ui.surface.last.clone().and_then(|t| self.alive(&t));
            let Some((h, face)) = hovered.or(last.map(|t| (t.brush, t.face))) else {
                self.ui.status = "Hover a face to rotate its texture".into();
                return;
            };
            self.remember_face(h, &face);
            vec![(h, vec![face])]
        } else {
            match self.ed.selection.last() {
                Some(ObjectRef::Brush(h)) => self.every_face(&[*h]),
                _ => return,
            }
        };
        self.edit_faces(&faces, Run::fresh(), "Rotate texture", |rec, key, _| {
            ft::turn(rec, key, delta);
        });
        let one = match faces.as_slice() {
            [(h, keys)] if keys.len() == 1 => self.brush_target(*h, &keys[0]),
            _ => None,
        };
        self.ui.status = match one
            .as_ref()
            .and_then(|t| self.face_record_of(t).map(|r| (r, t)))
        {
            Some((rec, t)) => {
                let angle = ft::get_transform(rec, &t.face, None).angle;
                format!("{}: texture {}°", t.face, angle as i64)
            }
            None => format!("Brush textures rotated {delta:+.0}°"),
        };
    }

    /// The keys that work on the panel's face, before the 2D views take the
    /// arrows; and Shift+S, Shift+5, Page Up and Page Down.
    pub(super) fn surface_keys(&mut self, ui: &mut Ui) {
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        if k(Modifiers::SHIFT, Key::S) {
            self.toggle_surface_inspector();
        }
        if k(Modifiers::SHIFT, Key::Num5) {
            self.fit_textures();
        }
        for (key, sign) in [(Key::PageUp, 1.0), (Key::PageDown, -1.0)] {
            if k(Modifiers::NONE, key) {
                self.rotate_textures(sign);
            }
        }
        if self.selected_face().is_none() {
            return;
        }
        for (key, sign, across) in ARROWS {
            if k(Modifiers::SHIFT, key) {
                self.rotate_textures(sign);
            }
            if k(Modifiers::NONE, key) {
                let Some(t) = self.selected_face() else {
                    return;
                };
                let Some(rec) = self.face_record_of(&t) else {
                    return;
                };
                let mut shift = ft::get_transform(rec, &t.face, None).shift;
                let step = self.ui.surface.steps.shift;
                if across {
                    shift.0 += sign * step.0;
                } else {
                    shift.1 += sign * step.1;
                }
                let s = Set {
                    shift: Some((SHIFT.round(shift.0), SHIFT.round(shift.1))),
                    ..Default::default()
                };
                self.surface_do(Do::Set(s, "Texture shift"));
            }
        }
    }

    pub(super) fn surface_do(&mut self, what: Do) {
        let faces = self.target_faces();
        match what {
            Do::Pick(on) => return self.toggle_face_mode(on),
            Do::Fit => return self.fit_textures(),
            Do::Gui => {
                if let Some(t) = self.selected_face() {
                    self.open_gui_editor(ObjectRef::Brush(t.brush), &t.face);
                }
                return;
            }
            Do::Face(key) => {
                if let Some(t) = self.ui.surface.target.as_mut() {
                    t.face = key;
                }
                self.ui.surface.last = self.ui.surface.target.clone();
                return;
            }
            Do::Copy => {
                if let Some(t) = self.selected_face() {
                    let got = self
                        .face_record_of(&t)
                        .map(|r| ft::get_transform(r, &t.face, None));
                    self.ui.surface.copied = got;
                    self.ui.status = format!("Copied the texture and mapping of {}", t.face);
                }
                return;
            }
            _ => {}
        }
        let run = self.surface_run();
        match what {
            Do::Set(s, label) => self.edit_faces(&faces, run, label, |rec, key, _| {
                ft::set_transform(rec, key, &s);
            }),
            // Off keeps the scale it has now: the texture stays put.
            Do::Natural(on) => self.edit_faces(&faces, run, "Natural", |rec, key, size| {
                if on {
                    ft::apply_natural(rec, key, size);
                } else {
                    let scale = Some(ft::natural_scale(rec, key, size));
                    ft::set_transform(
                        rec,
                        key,
                        &Set {
                            scale,
                            ..Default::default()
                        },
                    );
                }
            }),
            Do::Axial => self.edit_faces(&faces, run, "Axial", ft::apply_axial),
            Do::Flip(h, v) => self.edit_faces(&faces, run, "Flip texture", |rec, key, _| {
                ft::flip(rec, key, h, v)
            }),
            Do::Match => {
                let steps = self.ui.surface.steps;
                self.edit_faces(&faces, run, "Match Grid", |rec, key, _| {
                    ft::match_grid(rec, key, &steps)
                });
            }
            Do::Apply => {
                let Some(path) = self.ui.assets.selected_texture() else {
                    self.ui.status = "Select a texture first".into();
                    return;
                };
                let s = Set {
                    texture: Some(fio_app::asset_browser::texture_name(&path)),
                    ..Default::default()
                };
                self.edit_faces(&faces, run, "Apply texture", |rec, key, _| {
                    ft::set_transform(rec, key, &s);
                });
            }
            Do::Paste => {
                let Some(c) = self.ui.surface.copied.clone() else {
                    return;
                };
                let s = Set {
                    shift: Some(c.shift),
                    scale: Some(c.scale),
                    angle: Some(c.angle),
                    texture: c.texture,
                    natural: Some(c.natural),
                };
                self.edit_faces(&faces, run, "Paste texture", |rec, key, _| {
                    ft::set_transform(rec, key, &s);
                });
            }
            Do::Pick(_) | Do::Gui | Do::Fit | Do::Face(_) | Do::Copy => {}
        }
    }

    /// The panel.
    pub(super) fn surface_inspector_window(&mut self, ctx: &egui::Context) {
        if !self.ui.surface.open {
            return;
        }
        if self.playing() {
            return;
        }
        self.sync_surface_inspector();
        let target = self.selected_face();
        let raw = target.as_ref().and_then(|t| {
            self.face_record_of(t)
                .map(|r| faces::face_record(r, &t.face))
        });
        let size = self.face_texture_size(raw.as_ref().and_then(|r| r.texture.as_deref()));
        let shown = target.as_ref().and_then(|t| {
            let rec = self.face_record_of(t)?;
            Some((
                ft::get_transform(rec, &t.face, Some(size)),
                faces::face_keys(rec),
            ))
        });
        let gui = target.as_ref().is_some_and(|t| self.face_record_of(t).is_some_and(|r| crate::gui_editor_ui::painted(r, &t.face)));
        let face_mode = self.ui.assets.face_mode;
        let mut asked: Option<Do> = None;
        let mut open = true;
        let mut window = egui::Window::new("Surface Inspector")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .id(sid("window"))
            .default_pos(self.beside_3d(ctx, vec2(W, PANEL_H)));
        if std::mem::take(&mut self.ui.surface.raise) {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, sid("window")));
            window = window.current_pos(self.beside_3d(ctx, vec2(W, PANEL_H)));
        }
        let win = &mut self.ui.surface;
        window.show_dialog(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(W, PANEL_H), Sense::hover());
            asked = panel(ui, r, win, target.as_ref(), shown.as_ref(), face_mode, gui);
        });
        if !open {
            self.close_surface_inspector();
        } else if let Some(what) = asked {
            self.surface_do(what);
        }
    }

    /// The orange faces of the 3D view: the panel's, and in Face Mode the
    /// one under the cursor (`hovered`), faint and white while another is
    /// selected.
    pub(super) fn draw_face_highlights(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        hovered: Option<&(Handle, String)>,
    ) {
        let selected = self.selected_face();
        let draw = |h: Handle, key: &str, strong: bool| {
            let Some(r) = self.ed.world.brushes.row(h) else {
                return;
            };
            let ring = fio_editor::pick::face_outline(&self.ed.world.brushes.records[r], key);
            let pts = self.project_ring(rect, &ring);
            if pts.len() >= 3 {
                // `draw_face_highlight`; `draw_face_hover`: white, faint.
                let (colour, fill, line) = if strong {
                    (ORANGE, 0.25, 1.0)
                } else {
                    (Color32::WHITE, 0.15, 0.6)
                };
                painter.add(egui::Shape::convex_polygon(
                    pts.clone(),
                    colour.gamma_multiply(fill),
                    Stroke::NONE,
                ));
                let edge = Stroke::new(2.0, colour.gamma_multiply(line));
                painter.add(egui::Shape::closed_line(pts, edge));
            }
        };
        if let Some(t) = &selected {
            draw(t.brush, &t.face, true);
        }
        if let Some((h, key)) = hovered {
            if !selected
                .as_ref()
                .is_some_and(|t| t.brush == *h && t.face == *key)
            {
                draw(*h, key, selected.is_none());
            }
        }
    }

    /// A flat ring of world points as it shows in the 3D view at `rect`, cut
    /// at the near plane.
    pub(super) fn project_ring(&self, rect: Rect, ring: &[fio_math::DVec3]) -> Vec<egui::Pos2> {
        let (f, s, u) = self.cam.basis();
        let near = self.cam.near.max(0.5);
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let eye = self.cam.pos;
        // Right, up and forward of the camera.
        let view: Vec<[f32; 3]> = ring
            .iter()
            .map(|v| {
                let rel = [
                    v.x as f32 - eye[0],
                    v.y as f32 - eye[1],
                    v.z as f32 - eye[2],
                ];
                [dot(rel, s), dot(rel, u), dot(rel, f)]
            })
            .collect();
        let t = (self.cam.fov_y.to_radians() / 2.0).tan();
        let aspect = rect.width() / rect.height();
        let at = |p: [f32; 3]| {
            let (x, y) = (p[0] / (p[2] * t * aspect), p[1] / (p[2] * t));
            pos2(
                rect.min.x + (x + 1.0) * 0.5 * rect.width(),
                rect.min.y + (1.0 - y) * 0.5 * rect.height(),
            )
        };
        let mut out = Vec::new();
        for (i, &a) in view.iter().enumerate() {
            let b = view[(i + 1) % view.len()];
            if a[2] >= near {
                out.push(at(a));
            }
            if (a[2] >= near) != (b[2] >= near) {
                let k = (near - a[2]) / (b[2] - a[2]);
                out.push(at([
                    a[0] + (b[0] - a[0]) * k,
                    a[1] + (b[1] - a[1]) * k,
                    near,
                ]));
            }
        }
        out
    }
}

const SHIFT: Spin = Spin::new(-8192.0, 8192.0, 0.125, 3);
const SCALE: Spin = Spin::new(-64.0, 64.0, 0.5, 3);
const STEP: Spin = Spin::new(0.001, 1000.0, 0.125, 3);
const FIT: Spin = Spin::new(0.01, 256.0, 1.0, 2);
const PANEL_H: f32 = 3.0 * 34.0 + 10.0 + 20.0 + 5.0 * 34.0 + 10.0 + 4.0 * 34.0;

/// `face_display_name`.
fn face_name(key: &str) -> String {
    match key.strip_prefix('#') {
        Some(n) => format!("cut face {n}"),
        None => key.to_string(),
    }
}

/// The panel's controls in `r`: what one of them asked for.
fn panel(
    ui: &mut Ui,
    r: Rect,
    win: &mut SurfaceWin,
    target: Option<&Target>,
    shown: Option<&(ft::Transform, Vec<String>)>,
    face_mode: bool,
    gui: bool,
) -> Option<Do> {
    let q = qt::p();
    let id = ui.scope_id().with("surface");
    let live = target.is_some();
    let mut asked = None;
    let blank = (
        ft::Transform {
            texture: None,
            shift: (0.0, 0.0),
            scale: (1.0, 1.0),
            angle: 0.0,
            natural: false,
        },
        Vec::new(),
    );
    let (t, keys) = shown.unwrap_or(&blank);
    let mut rows = Rows::new(r, 6.0);
    let head = 62.0;
    let line = |ui: &Ui, rows: &mut Rows| {
        let r = rows.row(4.0);
        ui.painter()
            .hline(r.x_range(), r.center().y, Stroke::new(1.0, q.off_border));
    };

    // Texture, Face [Pick] [GUI], Apply to [Apply].
    let c = qt::columns(rows.row(ROW), &[Some(head), None], 6.0);
    qt::label(ui, c[0], "Texture", q.text);
    let name = t
        .texture
        .as_deref()
        .filter(|n| !n.is_empty())
        .unwrap_or("(none)");
    ui.painter().with_clip_rect(c[1]).text(
        pos2(c[1].min.x, c[1].center().y),
        egui::Align2::LEFT_CENTER,
        name,
        qt::bold(ui),
        q.text,
    );
    ui.interact(c[1], id.with("name"), Sense::hover())
        .on_hover_text(name);
    let c = qt::columns(
        rows.row(ROW),
        &[Some(head), None, Some(56.0), Some(56.0)],
        6.0,
    );
    qt::label(ui, c[0], "Face", q.text);
    enabled(ui, live, |ui| {
        let mut names: Vec<String> = keys.iter().map(|k| face_name(k)).collect();
        let mut keys = keys.clone();
        let current = target.map_or("", |t| t.face.as_str());
        if live && !keys.iter().any(|k| k == current) {
            // A face the brush no longer has.
            keys.push(current.into());
            names.push(face_name(current));
        }
        let mut i = keys.iter().position(|k| k == current).unwrap_or(0);
        let labels: Vec<&str> = names.iter().map(String::as_str).collect();
        if qt::combo(ui, c[1], id.with("face"), &mut i, &labels) {
            asked = keys.get(i).cloned().map(Do::Face);
        }
        ui.interact(c[1], id.with("face tip"), Sense::hover())
            .on_hover_text(FACE_TIP);
    });
    let pick = push(ui, c[2], id.with("pick"), "Pick", None, face_mode);
    if pick.clone().on_hover_text(PICK_TIP).clicked() {
        asked = Some(Do::Pick(!face_mode));
    }
    // In the tools/gui texture's blue while the face is painted with it.
    let blue = gui.then_some(Color32::from_rgb(0x8C, 0xC8, 0xF0));
    enabled(ui, gui, |ui| {
        let b = push(ui, c[3], id.with("gui"), "GUI", blue, false).on_disabled_hover_text(GUI_TIP);
        if b.on_hover_text(GUI_TIP).clicked() {
            asked = Some(Do::Gui);
        }
    });
    let c = qt::columns(
        rows.row(ROW),
        &[Some(head), Some(88.0), None, Some(118.0)],
        6.0,
    );
    qt::label(ui, c[0], "Apply to", q.text);
    enabled(ui, live, |ui| {
        if radio(ui, c[1], id.with("this"), !win.whole, "This face") {
            win.whole = false;
        }
        if radio(ui, c[2], id.with("whole"), win.whole, "Whole brush") {
            win.whole = true;
        }
        let green = Color32::from_rgb(0x2E, 0x7D, 0x32);
        let b = push(ui, c[3], id.with("apply"), "Apply", Some(green), false);
        if b.on_hover_text("Put the texture selected in the Asset Browser on the target")
            .clicked()
        {
            asked = Some(Do::Apply);
        }
    });
    line(ui, &mut rows);

    enabled(ui, live, |ui| {
        // Value and Step.
        let widths = [Some(120.0), None, Some(92.0)];
        let c = qt::columns(rows.row(14.0), &widths, 6.0);
        qt::label(ui, c[1], "Value", q.note);
        qt::label(ui, c[2], "Step", q.note);
        let mut value = |ui: &mut Ui, name: &str, v: &mut f64, step: &mut f64, s: Spin| {
            let c = qt::columns(rows.row(ROW), &widths, 6.0);
            qt::label(ui, c[0], name, q.text);
            let s = Spin { step: *step, ..s };
            let changed = spin(ui, c[1], id.with(name), v, &s, "");
            let sp = Spin {
                step: s.step.min(0.125).max(0.001),
                ..STEP
            };
            spin(ui, c[2], id.with((name, "step")), step, &sp, "");
            changed
        };
        let st = &mut win.steps;
        let mut shift = (SHIFT.round(t.shift.0), SHIFT.round(t.shift.1));
        if value(ui, "Horizontal shift", &mut shift.0, &mut st.shift.0, SHIFT)
            | value(ui, "Vertical shift", &mut shift.1, &mut st.shift.1, SHIFT)
        {
            let s = Set {
                shift: Some(shift),
                ..Default::default()
            };
            asked = Some(Do::Set(s, "Texture shift"));
        }
        let mut scale = (SCALE.round(t.scale.0), SCALE.round(t.scale.1));
        if value(ui, "Horizontal scale", &mut scale.0, &mut st.scale.0, SCALE)
            | value(ui, "Vertical scale", &mut scale.1, &mut st.scale.1, SCALE)
        {
            let s = Set {
                scale: Some(scale),
                ..Default::default()
            };
            asked = Some(Do::Set(s, "Texture scale"));
        }
        let c = qt::columns(rows.row(ROW), &[Some(120.0), None], 6.0);
        qt::label(ui, c[0], "Rotate", q.text);
        let turn = Spin {
            suffix: "°",
            wrap: true,
            ..Spin::new(-360.0, 360.0, st.angle, 2)
        };
        let mut angle = turn.round(t.angle);
        if spin(ui, c[1], id.with("rotate"), &mut angle, &turn, ROTATE_TIP) {
            let s = Set {
                angle: Some(angle),
                ..Default::default()
            };
            asked = Some(Do::Set(s, "Rotate texture"));
        }
        line(ui, &mut rows);

        // Fit.
        let c = qt::columns(
            rows.row(ROW),
            &[Some(40.0), Some(18.0), Some(92.0), Some(18.0), Some(92.0)],
            6.0,
        );
        qt::label(ui, c[0], "Fit", q.text);
        ui.interact(c[0], id.with("fit tip"), Sense::hover()).on_hover_text(
            "Times the texture repeats when the Asset Browser's FIT button (or Shift+5) fits it to the face",
        );
        qt::label(ui, c[1], "W", q.text);
        spin(
            ui,
            c[2],
            id.with("fit w"),
            &mut win.fit.0,
            &FIT,
            "Times the texture repeats across the face",
        );
        qt::label(ui, c[3], "H", q.text);
        spin(
            ui,
            c[4],
            id.with("fit h"),
            &mut win.fit.1,
            &FIT,
            "Times the texture repeats up the face",
        );

        // Natural / Axial / Match Grid over Flip H / Flip V / FIT, and
        // Copy / Paste.
        let three = [None, None, None];
        let mut button = |ui: &mut Ui, r: Rect, text: &str, on: bool, tip: &str, what: Do| {
            if push(ui, r, id.with(text), text, None, on)
                .on_hover_text(tip)
                .clicked()
            {
                asked = Some(what);
            }
        };
        let c = qt::columns(rows.row(ROW), &three, 6.0);
        button(
            ui,
            c[0],
            "Natural",
            t.natural,
            NATURAL_TIP,
            Do::Natural(!t.natural),
        );
        button(ui, c[1], "Axial", false, AXIAL_TIP, Do::Axial);
        button(
            ui,
            c[2],
            "Match Grid",
            false,
            "Snap every value to its Step increment",
            Do::Match,
        );
        let c = qt::columns(rows.row(ROW), &three, 6.0);
        button(
            ui,
            c[0],
            "Flip H",
            false,
            "Mirror the texture horizontally",
            Do::Flip(true, false),
        );
        button(
            ui,
            c[1],
            "Flip V",
            false,
            "Mirror the texture vertically",
            Do::Flip(false, true),
        );
        button(ui, c[2], "FIT", false, FIT_BTN_TIP, Do::Fit);
        let c = qt::columns(rows.row(ROW), &three, 6.0);
        button(
            ui,
            c[0],
            "Copy",
            false,
            "Copy this face's texture and mapping",
            Do::Copy,
        );
        let full = win.copied.is_some();
        enabled(ui, full, |ui| {
            let tip = "Put the copied texture and mapping on the target";
            let b = push(ui, c[1], id.with("Paste"), "Paste", None, false);
            if b.on_hover_text(tip)
                .on_disabled_hover_text("Copy a face's texture first")
                .clicked()
            {
                asked = Some(Do::Paste);
            }
        });
    });
    asked
}

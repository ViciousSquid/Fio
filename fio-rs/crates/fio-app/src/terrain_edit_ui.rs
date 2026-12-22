//! The Terrain Editor (`editor/terrain_editor.py`), as a window like
//! Visgroups & Cordon: its action row, the terrain it edits, the display
//! options, and seven tabs (Biome, Appearance, Features, Size, Scale,
//! Position, Heightmap). Sculpting and stamping are the 3D view's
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

const TABS: [&str; 7] = [
    "Biome",
    "Appearance",
    "Features",
    "Size",
    "Scale",
    "Position",
    "Heightmap",
];
const W: f32 = 545.0;
const TAB_H: f32 = 470.0;
const ROW_H: f32 = 28.0;
const LABEL_W: f32 = 140.0;
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);
pub(crate) const LOCKED: &str = "The terrain is locked. Unlock it to edit it.";

/// The terrain shown, read from its record once per change of it. The
/// strokes' data (megabytes) stays in the record.
struct Shown {
    /// The World's `terrain_stamp` and the terrain it is of.
    of: (u64, usize),
    rec: Map,
    look: Map,
    biome: Map,
    biome_key: Option<&'static str>,
    layers: [f64; 3],
    /// Every terrain's name, id and lock.
    names: Vec<(String, String, bool)>,
    heightmap: Option<[usize; 2]>,
}

/// A file dialog of the Terrain Editor's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ask {
    Heightmap,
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
    shown: Option<Shown>,
    /// Counts presses of the pointer: edits of one control within one are
    /// one gesture.
    presses: u64,
    /// The name of the image last loaded, and the blob it became.
    heightmap: Option<(u64, String)>,
    ask: Option<(Ask, String)>,
    pub brush: crate::terrain_brush::Brush,
}

type Edits = Vec<(&'static str, u64, Box<dyn FnOnce(&mut Map)>)>;

fn sid(salt: impl Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(egui::IdSalt::new(("terrain-editor", salt)))
}

fn number(m: &Map, key: &str) -> f64 {
    m.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// `uuid.uuid4().hex`.
pub(crate) fn new_id() -> String {
    fio_format::OsUuids.uuid4().replace('-', "")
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
        self.ui.allocate_exact_size(vec2(w, h), Sense::hover()).0
    }

    fn group(&mut self, title: &str) {
        self.ui.add_space(6.0);
        let r = self.line(24.0);
        let p = self.ui.painter();
        p.rect_filled(r, 0.0, Color32::from_rgb(0x33, 0x33, 0x33));
        p.text(
            r.left_center() + vec2(8.0, 0.0),
            Align2::LEFT_CENTER,
            title,
            qt::bold(self.ui),
            Color32::WHITE,
        );
        self.ui.add_space(4.0);
    }

    fn note(&mut self, text: &str) {
        self.ui
            .add(egui::Label::new(egui::RichText::new(text).italics().color(qt::p().dim)).wrap());
        self.ui.add_space(2.0);
    }

    /// A labelled row; where its control goes.
    fn row(&mut self, label: &str, tip: &str) -> Rect {
        let r = self.line(ROW_H);
        let l = Rect::from_min_size(r.min + vec2(4.0, 0.0), vec2(LABEL_W - 4.0, ROW_H));
        qt::label(self.ui, l, label, qt::p().text);
        if !tip.is_empty() {
            self.ui
                .interact(l, sid(("tip", label, r.min.y as i64)), Sense::hover())
                .on_hover_text(tip);
        }
        Rect::from_min_max(
            pos2(r.min.x + LABEL_W, r.min.y + 1.0),
            r.max - vec2(2.0, 1.0),
        )
    }

    /// `[lo, hi, step]`.
    #[allow(clippy::too_many_arguments)]
    fn spin(
        &mut self,
        label: &str,
        id: &str,
        v: f64,
        [lo, hi, step]: [f64; 3],
        decimals: usize,
        suffix: &str,
        tip: &str,
    ) -> Option<f64> {
        let r = self.row(label, tip);
        let r = Rect::from_min_size(r.min, vec2(r.width().min(190.0), r.height()));
        spin(self.ui, r, sid(id), v, [lo, hi, step], decimals, suffix)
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
        if let Some(v) = self.spin(label, key, v, range, decimals, "", tip) {
            let v = if decimals == 0 && matches!(key, "light_steps" | "dither_levels") {
                Value::Int(v as i64)
            } else {
                Value::Float(v)
            };
            self.look(key, v);
        }
    }

    fn look_check(&mut self, look: &Map, text: &str, key: &'static str, tip: &str) {
        if let Some(on) = self.check(text, key, flag(look, key), tip) {
            self.look(key, Value::Bool(on));
        }
    }

    fn look_color(&mut self, look: &Map, label: &str, key: &'static str) {
        let r = self.row(label, "");
        if let Some(c) = swatch(self.ui, r, key, rgb(look.get(key)), 60.0) {
            self.look(key, floats(c));
        }
    }

    fn check(&mut self, text: &str, id: &str, was: bool, tip: &str) -> Option<bool> {
        let r = self.line(ROW_H);
        let r = Rect::from_min_max(r.min + vec2(4.0, 3.0), r.max - vec2(0.0, 3.0));
        let mut on = was;
        let resp = qt::check(self.ui, r, sid(id), &mut on, text);
        if !tip.is_empty() {
            resp.on_hover_text(tip);
        }
        (on != was).then_some(on)
    }

    fn combo(&mut self, label: &str, id: &str, was: usize, labels: &[&str]) -> Option<usize> {
        let r = self.row(label, "");
        let mut now = was;
        qt::combo(self.ui, r, sid(id), &mut now, labels);
        (now != was).then_some(now)
    }

    /// Buttons sharing a row: `(text, tip)`; the one pressed.
    fn buttons(&mut self, all: &[(&str, &str)], on: bool) -> Option<usize> {
        let r = self.line(30.0);
        self.ui.add_space(2.0);
        buttons(self.ui, r, all, on)
    }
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
    ui.push_id(sid(("swatch", id)), |ui| {
        ui.spacing_mut().interact_size = r.size();
        ui.put(r, |ui: &mut Ui| {
            egui::color_picker::color_edit_button_srgb(ui, &mut now)
        });
    });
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
    let heights = if image.color().has_color() {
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
        let list = match edit::added(w, rec) {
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
    fn refresh_terrain_shown(&mut self) -> bool {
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
        // The action row, the padlock at its right.
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        let lock = Rect::from_min_size(pos2(r.max.x - 30.0, r.min.y), vec2(30.0, 30.0));
        let row = Rect::from_min_max(r.min, pos2(lock.min.x - 6.0, r.max.y));
        let half = row.width() * 0.5;
        let first = Rect::from_min_max(row.min, pos2(row.min.x + half * 0.5 - 6.0, row.max.y));
        if qt::strong_button(ui, first, sid("regenerate"), "Regenerate").clicked() {
            self.scene.terrain.regenerate();
            self.terrain_toast(ToastLevel::Info, "Terrain regenerated!");
        }
        let rest = Rect::from_min_max(pos2(first.max.x + 6.0, row.min.y), row.max);
        let sculpting = self.ui.terrain.brush.on;
        let sculpt = if sculpting {
            "Stop Sculpting"
        } else {
            "Sculpt/Stamp"
        };
        match buttons(
            ui,
            rest,
            &[
                ("Reset Defaults", ""),
                (
                    sculpt,
                    "Sculpt the terrain or stamp textures on it in the 3D view",
                ),
                ("Close", ""),
            ],
            true,
        ) {
            Some(0) => edits.push(("Reset Terrain", 0, Box::new(reset))),
            Some(1) => self.set_sculpting(!sculpting),
            Some(_) => self.ui.terrain.open = false,
            None => {}
        }
        if crate::visgroups_ui::padlock(ui, lock, sid("padlock"), self.ui.terrain.on_top) {
            let on = !self.ui.terrain.on_top;
            self.ui.terrain.on_top = on;
            let text = if on { "True" } else { "False" };
            let _ = (self.ui.settings).save_key("TerrainEditor", "always_on_top", text);
        }
        ui.add_space(4.0);

        let presses = self.ui.terrain.presses;
        let mut f = Form { ui, edits, presses };
        // Which of the map's terrains.
        let r = f.row(
            "Terrain Object:",
            "The terrain this panel edits: one of the map's terrains",
        );
        let c = Rect::from_min_max(r.min, pos2(r.max.x - 60.0, r.max.y));
        let labels: Vec<&str> = s.names.iter().map(|n| n.0.as_str()).collect();
        let mut chosen = s.of.1;
        qt::combo(f.ui, c, sid("terrains"), &mut chosen, &labels);
        let id = Rect::from_min_max(pos2(c.max.x + 8.0, r.min.y), r.max);
        qt::label(f.ui, id, &s.names[s.of.1].1, qt::p().dim);
        if chosen != s.of.1 {
            if s.names[chosen].2 {
                self.terrain_toast(ToastLevel::Error, LOCKED);
            } else {
                self.select_terrain(chosen);
            }
        }

        // The display options.
        let r = f.line(ROW_H);
        let checks = [
            ("Tex", "use_textures", "Textured: draw the terrain with its textures"),
            (
                "W/F",
                "",
                "Wireframe: draw the terrain as lines\n\nNot in the native editor yet: its renderers have no pipeline that draws lines of the ground",
            ),
            ("Flat", "flat_mode", "Disable height and colors (Greyscale Flat)"),
            ("Solid", "solid", "Enable collision - player can walk on terrain"),
            (
                "Sky",
                "fixed_lighting",
                "Sky lighting. On: the terrain's own sun, fill and sky light, whatever lights the map has (its look before). Off: lit as brushes are, by the map's ambient and its lights.",
            ),
        ];
        let w = r.width() / checks.len() as f32;
        for (k, (text, key, tip)) in checks.into_iter().enumerate() {
            let at = Rect::from_min_size(
                r.min + vec2(4.0 + w * k as f32, 4.0),
                vec2(w - 6.0, ROW_H - 8.0),
            );
            if key.is_empty() {
                f.ui.scope(|ui| {
                    ui.set_opacity(0.4);
                    let mut off = false;
                    qt::check(ui, at, sid(text), &mut off, text).on_hover_text(tip);
                });
                continue;
            }
            let was = match key {
                "fixed_lighting" => flag(&s.look, key),
                "solid" => s.rec.get(key).is_none_or(Value::truthy),
                _ => flag(&s.rec, key),
            };
            let mut on = was;
            qt::check(f.ui, at, sid(text), &mut on, text).on_hover_text(tip);
            if on == was {
                continue;
            }
            if key == "fixed_lighting" {
                f.look(key, Value::Bool(on));
            } else {
                f.put("Terrain Options", key, move |r| {
                    edit::set_value(r, key, Some(Value::Bool(on)))
                });
            }
        }
        f.ui.add_space(4.0);

        let at = f.ui.cursor().min;
        let mut tab = self.ui.terrain.tab;
        // Down the left edge, as the Properties and Console tabs.
        let w = qt::vertical_tab_bar_in(f.ui, at, sid("tabs"), &TABS, &mut tab, TAB_H) + 6.0;
        self.ui.terrain.tab = tab;
        let size = vec2(f.ui.available_width(), TAB_H);
        let (all, _) = f.ui.allocate_exact_size(size, Sense::hover());
        let page = Rect::from_min_max(pos2(all.min.x + w, all.min.y), all.max);
        let mut page = f.ui.new_child(egui::UiBuilder::new().max_rect(page));
        egui::ScrollArea::vertical()
            .id_salt(("terrain-tab", tab))
            .max_height(TAB_H)
            .min_scrolled_height(TAB_H)
            .auto_shrink([false, false])
            .show(&mut page, |ui| {
                let edits = &mut *f.edits;
                // Clear of the scroll bar.
                ui.set_max_width(ui.available_width() - 14.0);
                let mut f = Form { ui, edits, presses };
                match tab {
                    0 => self.biome_tab(&mut f, s),
                    1 => appearance_tab(&mut f, s),
                    2 => features_tab(&mut f, s),
                    3 => self.size_tab(&mut f, s),
                    4 => scale_tab(&mut f, s),
                    5 => position_tab(&mut f, s),
                    _ => self.heightmap_tab(&mut f, s),
                }
            });
        ui.add_space(4.0);
        let (seen, culled, triangles) = self.terrain_stats(s.of.1);
        ui.label(
            egui::RichText::new(format!(
                "Visible: {seen} chunks  |  Culled: {culled}  |  Triangles: {}",
                thousands(triangles)
            ))
            .color(qt::p().dim),
        );
    }

    /// `visible_chunks`, `culled_chunks`, `total_triangles` of a terrain
    /// from the editor's camera.
    fn terrain_stats(&self, i: usize) -> (usize, usize, usize) {
        let ground = &self.scene.terrain.ground;
        let of = ground.source().and_then(|s| s.set.terrains.get(i));
        let (Some(t), Some(table)) = (of, ground.tables.get(i)) else {
            return (0, 0, 0);
        };
        let aspect = self.ui.view3d.map_or(1.0, |r| r.width() / r.height());
        let planes = view_planes(&self.cam, aspect);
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

    fn biome_tab(&mut self, f: &mut Form, s: &Shown) {
        f.group("Biome Preset");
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
        let now = f.combo("Biome:", "biome", at.unwrap_or(table.len()), &names);
        if let Some(b) = now.and_then(|k| table.get(k)) {
            f.put("Terrain Biome", "biome", move |r| {
                edit::set_biome(r, &b.key)
            });
        }
        // Its colours, low to high.
        let r = f.row("", "");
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

        f.group("Height Settings");
        for (label, key, range) in [
            ("Base Height:", "base_height", [-500.0, 500.0, 5.0]),
            ("Height Scale:", "height_scale", [10.0, 500.0, 10.0]),
        ] {
            if let Some(v) = f.spin(label, key, number(&s.biome, key), range, 2, "", "") {
                f.biome(key, Value::Float(v));
            }
        }
        f.group("Weld / Border");
        let width = s.rec.get("blend_width").and_then(Value::as_f64);
        let width = width.unwrap_or(2.0).clamp(0.25, 8.0);
        let tip = "How wide this terrain's biome blends into a terrain it touches: height, colours, textures and grass cross-fade over this width, along a meandering line. Where two terrains disagree, the wider is used on both sides.";
        let range = [0.25, 8.0, 0.25];
        if let Some(v) = f.spin(
            "Blend Width:",
            "blend_width",
            width,
            range,
            2,
            " chunks",
            tip,
        ) {
            f.put("Terrain Blend Width", "blend_width", move |r| {
                edit::set_value(r, "blend_width", (v != 2.0).then_some(Value::Float(v)))
            });
        }
        f.group("Random Seed");
        let range = [0.0, 999_999.0, 1.0];
        let mut seed = f.spin("Seed:", "seed", number(&s.rec, "seed"), range, 0, "", "");
        if f.buttons(&[("Randomize", "")], true).is_some() {
            let id = new_id();
            let n = u64::from_str_radix(&id[..12], 16).unwrap_or(0);
            seed = Some((n % 1_000_000) as f64);
        }
        if let Some(v) = seed {
            f.put("Terrain Seed", "seed", move |r| {
                edit::set_value(r, "seed", Some(Value::Int(v as i64)))
            });
        }
    }

    fn size_tab(&mut self, f: &mut Form, s: &Shown) {
        f.group("Triangle Size");
        f.note("Lower values = bigger triangles = chunkier low-poly look");
        let was = number(&s.rec, "base_resolution");
        let tip = "Saved with the map. As in the Python editor, the ground is drawn at a detail chosen by distance, whatever this says.";
        let range = [4.0, 64.0, 4.0];
        let mut res = f.spin("Vertices per Chunk:", "res", was, range, 0, "", tip);
        let presets = [
            ("Very Chunky", 8),
            ("Chunky", 12),
            ("Medium", 20),
            ("Smooth", 32),
        ];
        if let Some(i) = f.buttons(&presets.map(|p| (p.0, "")), true) {
            res = Some(f64::from(presets[i].1));
        }
        if let Some(v) = res {
            f.put("Terrain Resolution", "res", move |r| {
                edit::set_value(r, "base_resolution", Some(Value::Int(v as i64)))
            });
        }
        // Big World's fill owns the size.
        let managed = fio_sim::streaming::Config::of(&self.ed.world)
            .is_some_and(|c| c.enabled && c.terrain_fill && s.of.1 == 0);
        let keys = ["min_chunk_x", "max_chunk_x", "min_chunk_z", "max_chunk_z"];
        let was = keys.map(|k| number(&s.rec, k) as i64);
        let mut now = was;
        f.group("World Size (Chunks)");
        f.ui.add_enabled_ui(!managed, |ui| {
            let presses = f.presses;
            let edits = &mut *f.edits;
            let mut f = Form { ui, edits, presses };
            for (k, label) in ["Min X:", "Max X:", "Min Z:", "Max Z:"].iter().enumerate() {
                let range = [-20.0, 20.0, 1.0];
                if let Some(v) = f.spin(label, keys[k], was[k] as f64, range, 0, "", "") {
                    now[k] = v as i64;
                }
            }
        });
        f.group("Size Presets");
        let sizes = [
            ("Tiny (1×1)", 0, 0),
            ("Small (3×3)", -1, 1),
            ("Medium (5×5)", -2, 2),
            ("Large (7×7)", -3, 3),
            ("Huge (11×11)", -5, 5),
        ];
        if let Some(i) = f.buttons(&sizes.map(|p| (p.0, "")), !managed) {
            let (_, a, b) = sizes[i];
            now = [a, b, a, b];
        }
        if now != was && !managed {
            f.put("Terrain Size", "bounds", move |r| edit::set_bounds(r, now));
        }
        if managed {
            f.note("Size is managed by Big World “Fill world with terrain”.\nTurn that option off on the Big World Settings entity to set bounds manually. Biome, sculpting, seed and height stay fully editable.");
        }
        f.ui.add_space(6.0);
        let (x, z) = (was[1] - was[0] + 1, was[3] - was[2] + 1);
        let size = number(&s.rec, "chunk_size") * x.max(z) as f64;
        f.ui.label(format!("Total: {x}×{z} = {} chunks", x * z));
        f.ui.label(format!("World Size: ~{size:.0}×{size:.0} units"));
    }

    fn heightmap_tab(&mut self, f: &mut Form, s: &Shown) {
        f.group("Heightmap Image");
        f.note("Load a greyscale image to drive terrain height.\nWhite = high, Black = low.");
        match f.buttons(&[("Load Image…", ""), ("Clear", "")], true) {
            Some(0) => self.ui.terrain.ask = Some((Ask::Heightmap, String::new())),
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
        let status = match (s.heightmap, &self.ui.terrain.heightmap) {
            (None, _) => "No heightmap loaded".to_string(),
            (Some([w, h]), Some((of, name))) if *of == s.of.1 as u64 => {
                format!("Loaded: {w}×{h} px  —  {name}")
            }
            (Some([w, h]), _) => format!("Loaded: {w}×{h} px"),
        };
        f.ui.colored_label(ORANGE, status);
        f.group("Heightmap Settings");
        let has = s.heightmap.is_some();
        if !has {
            f.note("Load an image first: its strength and blend are saved with it.");
        }
        let strength = s.rec.get("heightmap_strength").and_then(Value::as_f64);
        let replace = s.rec.get("heightmap_blend").and_then(Value::as_str) == Some("replace");
        f.ui.add_enabled_ui(has, |ui| {
            let presses = f.presses;
            let edits = &mut *f.edits;
            let mut f = Form { ui, edits, presses };
            let v = strength.unwrap_or(100.0);
            let range = [1.0, 2000.0, 10.0];
            if let Some(v) = f.spin("Strength:", "hm-strength", v, range, 2, "", "") {
                f.put("Heightmap Strength", "hm-strength", move |r| {
                    edit::set_value(r, "heightmap_strength", Some(Value::Float(v)))
                });
            }
            let now = f.combo(
                "Blend Mode:",
                "hm-blend",
                usize::from(replace),
                &["Additive", "Replace"],
            );
            if let Some(k) = now {
                f.put("Heightmap Blend", "hm-blend", move |r| {
                    let v = ["additive", "replace"][k];
                    edit::set_value(r, "heightmap_blend", Some(v.into()))
                });
            }
        });
    }

    /// `load_heightmap_image`.
    fn load_heightmap(&mut self, path: &str) {
        let full = self.root.join(path);
        let read = std::fs::read(&full).map_err(|e| e.to_string());
        let image = read.and_then(|b| image::load_from_memory(&b).map_err(|e| e.to_string()));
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
            Ask::Heightmap => String::new(),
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
        let (title, label, ok) = match what {
            Ask::Heightmap => (
                "Load Heightmap Image",
                "Image (png, jpg, bmp, tga, webp, gif):",
                "Load",
            ),
            Ask::ImportStamps => (
                "Import Stamp",
                "Stamp file (.paint, .terrainstamps, .stamp):",
                "Import",
            ),
            Ask::ExportStamps => ("Export Stamp", "Save the stamps as:", "Export"),
            Ask::Rename => ("Rename Terrain", "Name:", "Rename"),
        };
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
                    let named = what == Ask::Rename || !text.trim().is_empty();
                    if ui.add_enabled(named, egui::Button::new(ok)).clicked() || (enter && named) {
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
            let path = text.trim().to_string();
            match (what, self.active_terrain()) {
                (Ask::Heightmap, _) => self.load_heightmap(&path),
                (Ask::ImportStamps, _) => self.import_stamps(&path),
                (Ask::ExportStamps, _) => self.export_stamps(&path),
                (Ask::Rename, Some(i)) => {
                    self.edit_terrain(i, "Rename Terrain", 0, |r| edit::rename(r, &text))
                }
                _ => {}
            }
        } else if open && done.is_none() {
            self.ui.terrain.ask = Some((what, text));
        }
    }

    /// The Scene Hierarchy's terrain rows, above its objects, and their
    /// menu (`_terrain_menu`).
    pub(crate) fn terrain_rows(&mut self, ui: &mut Ui) {
        if self.playing() || self.active_terrain().is_none() {
            return;
        }
        if !self.refresh_terrain_shown() {
            return;
        }
        let names: Vec<(String, bool)> = (self.ui.terrain.shown.iter())
            .flat_map(|s| &s.names)
            .map(|n| (n.0.clone(), n.2))
            .collect();
        // Something else selected lets the terrain go.
        if !self.ed.selection.is_empty() {
            self.ui.terrain.selected = false;
        }
        let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        for (i, (name, locked)) in names.into_iter().enumerate() {
            let sel = self.ui.terrain.selected && self.ui.terrain.active == i;
            let (icon, icon_resp) = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let icon = ui.allocate_exact_size(vec2(44.0, h), Sense::click());
                    let w = ui.available_width();
                    let b = egui::Button::selectable(sel, name.as_str()).truncate();
                    let text = ui.add_sized(vec2(w, h), b);
                    (icon.0, icon.1.union(text))
                })
                .inner;
            if sel {
                ui.painter().rect_filled(icon, 0.0, qt::p().select);
            }
            // Hills; or the padlock.
            let c = icon.center();
            if locked {
                super::ui::paint_outline_status(ui.painter(), icon, false, true, None);
            } else {
                let line = vec![
                    c + vec2(-9.0, 5.0),
                    c + vec2(-3.0, -4.0),
                    c + vec2(1.0, 1.0),
                    c + vec2(4.0, -2.0),
                    c + vec2(9.0, 5.0),
                    c + vec2(-9.0, 5.0),
                ];
                let green = Color32::from_rgb(110, 190, 110);
                ui.painter()
                    .add(egui::Shape::line(line, Stroke::new(1.6, green)));
            }
            if icon_resp.clicked() || icon_resp.secondary_clicked() {
                self.select_terrain(i);
            }
            if icon_resp.double_clicked() {
                self.open_terrain_editor();
            }
            icon_resp.context_menu(|ui| self.terrain_menu(ui, i, locked));
        }
        ui.separator();
    }

    fn terrain_menu(&mut self, ui: &mut Ui, i: usize, locked: bool) {
        qt::menu_strip(ui, qt::MENU_STRIP);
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
            for (k, text) in ["-X side", "+X side", "-Z side", "+Z side"]
                .iter()
                .enumerate()
            {
                if item(ui, true, text) {
                    self.add_terrain_beside(i, k);
                }
            }
        });
        ui.separator();
        if item(ui, !locked, "Delete Terrain") {
            self.remove_terrain(i);
        }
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

fn appearance_tab(f: &mut Form, s: &Shown) {
    let look = &s.look;
    let text = |key: &str| look.get(key).and_then(Value::as_str).unwrap_or("");
    f.group("Look Preset");
    let looks = &edit::presets().looks;
    let mut labels: Vec<&str> = looks.iter().map(|l| l.label.as_str()).collect();
    labels.push("Custom");
    let at = looks.iter().position(|l| l.key == text("preset"));
    if let Some(k) = f.combo("Preset:", "preset", at.unwrap_or(looks.len()), &labels) {
        match looks.get(k) {
            Some(l) => f.put("Terrain Look", "preset", |r| edit::apply_look(r, &l.key)),
            None => f.look("preset", "custom".into()),
        }
    }
    f.note("A preset sets every option below; each can then be changed on its own.");

    f.group("Shape");
    let choice = |f: &mut Form, label: &str, key: &'static str, all: &[(&'static str, &str)]| {
        let labels: Vec<&str> = all.iter().map(|m| m.1).collect();
        let at = all.iter().position(|m| m.0 == text(key)).unwrap_or(0);
        if let Some(k) = f.combo(label, key, at, &labels) {
            f.look(key, all[k].0.into());
        }
    };
    choice(f, "Terracing:", "terrace_mode", &edit::TERRACE_MODES);
    let step = [1.0, 200.0, 1.0];
    let tip = "Height of one terrace step or block level";
    f.look_spin(look, "Step Height:", "terrace_step", step, 1, tip);
    let tip = "How much of each step is slope rather than flat ground";
    f.look_percent(look, "Riser Share:", "terrace_ramp", tip);
    let tip = "Footprint of one column in Blocks mode";
    f.look_spin(look, "Block Size:", "block_size", [2.0, 128.0, 2.0], 1, tip);
    f.look_check(
        look,
        "Solid sides at the terrain edge (Blocks)",
        "skirt",
        "",
    );

    f.group("Strata");
    let tip = "Show cliff walls of rock strata at the terrain's edge (the edge of the world)";
    f.look_check(look, "Strata", "strata", tip);
    let tip = "Rock beds in the strata walls, from their foot to the top of the terrain";
    let beds = number(look, "strata_layers");
    let range = [4.0, 80.0, 1.0];
    let show = |v: f64| format!("{v:.0}");
    if let Some(v) = f.slide("Strata Layers:", "strata_layers", beds, range, show, tip) {
        f.look("strata_layers", Value::Int(v as i64));
    }

    f.group("Colour");
    choice(f, "Colour Source:", "color_mode", &edit::COLOR_MODES);
    let palettes = &edit::presets().palettes;
    let mut labels: Vec<&str> = palettes.iter().map(|p| p.1.as_str()).collect();
    labels.push("Custom");
    let at = palettes.iter().position(|p| p.0 == text("palette"));
    if let Some(k) = f.combo("Palette:", "palette", at.unwrap_or(palettes.len()), &labels) {
        f.look(
            "palette",
            palettes.get(k).map_or("custom", |p| p.0.as_str()).into(),
        );
    }
    let r = f.row("Colours:", "");
    let colours = edit::palette_colors(look);
    let mut at = r;
    for (k, c) in colours.iter().enumerate() {
        let id = format!("palette-{k}");
        if let Some(c) = swatch(f.ui, at, &id, *c, 26.0) {
            f.put("Terrain Palette", &id, move |r| {
                edit::set_palette_color(r, k, c)
            });
        }
        f.ui.interact(
            Rect::from_min_size(at.min, vec2(26.0, at.height())),
            sid(("palette-tip", k)),
            Sense::hover(),
        )
        .on_hover_text(format!("Colour {}: click to change", k + 1));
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
    let tip = "Height of each colour band and contour interval";
    f.look_spin(look, "Band Height:", "band_height", step, 1, tip);

    f.group("Texture Height Layers");
    f.note("With Use Textures on, sand, grass, rock and snow are blended by height. Grass blades also grow only in the grass layer.");
    for (k, label) in ["Sand → Grass:", "Grass → Rock:", "Rock → Snow:"]
        .iter()
        .enumerate()
    {
        let id = format!("layer-{k}");
        if let Some(v) = f.percent(label, &id, s.layers[k], "") {
            let mut l = s.layers;
            l[k] = v;
            f.put("Terrain Texture Layers", &id, move |r| {
                edit::set_appearance(r, vec![("layer_heights", floats(l))])
            });
        }
    }
    f.look_spin(
        look,
        "Blend Width:",
        "layer_blend",
        [0.005, 0.3, 0.005],
        3,
        "",
    );
    f.look_percent(look, "Rock on Slopes:", "slope_rock", "");
    if f.buttons(&[("Biome Defaults", "")], true).is_some() {
        f.look("layer_heights", Value::Null);
    }

    f.group("Surface Detail");
    f.look_percent(look, "Contour Lines:", "contour_lines", "");
    f.look_spin(
        look,
        "Line Width (px):",
        "contour_width",
        [0.5, 6.0, 0.5],
        1,
        "",
    );
    f.look_percent(look, "Tile Grid:", "grid_lines", "");
    f.look_spin(look, "Tile Size:", "grid_size", [1.0, 256.0, 1.0], 1, "");
    f.look_percent(look, "Tile Variation:", "cell_variation", "");
    f.look_color(look, "Cliff Colour:", "wall_color");
    f.look_percent(look, "Cliff Tint:", "wall_amount", "");
    f.look_percent(look, "Cliff Stripes:", "wall_stripes", "");
    f.look_color(look, "Shrub Colour:", "speckle_color");
    f.look_percent(look, "Shrub Dots:", "speckle_amount", "");
    f.look_color(look, "Patch Colour:", "patch_color");
    f.look_percent(look, "Ground Patches:", "patch_amount", "");

    f.group("Shading");
    f.look_check(look, "Smooth shading", "smooth_shading", "");
    let tip = "0 = continuous lighting";
    f.look_spin(look, "Light Bands:", "light_steps", [0.0, 8.0, 1.0], 0, tip);
    let tip = "Dithered colour levels per channel, 0 = off";
    f.look_spin(
        look,
        "Colour Depth:",
        "dither_levels",
        [0.0, 32.0, 1.0],
        0,
        tip,
    );
}

fn features_tab(f: &mut Form, s: &Shown) {
    let g = fio_sim::terrain::look::Look::from_dict(&s.rec).grass;
    f.group("Grass");
    if let Some(on) = f.check("Enable Grass", "grass", g.enabled, "") {
        f.grass("grass", GrassEdit::Enabled(on));
    }
    let tip = "Blade height in world units; individual blades keep their natural size variation";
    let range = [
        edit::GRASS_HEIGHT_LIMITS.0,
        edit::GRASS_HEIGHT_LIMITS.1,
        0.5,
    ];
    if let Some(v) = f.spin("Height:", "grass-height", g.height, range, 2, " units", tip) {
        f.grass("grass-height", GrassEdit::Height(v));
    }
    let tip = "Grass tufts per area; 100% is the default density";
    let range = [0.0, edit::MAX_GRASS_DENSITY, 0.0001];
    let show = |v: f64| format!("{:.0}%", v / 0.02 * 100.0);
    if let Some(v) = f.slide("Density:", "grass-density", g.density, range, show, tip) {
        f.grass("grass-density", GrassEdit::Density(v));
    }
    let r = f.row("Colour:", "Blade Colour");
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
    let r = f.row("Tips:", "Tip Colour");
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
    let [low, high] = g.height_range.unwrap_or([s.layers[0], s.layers[1]]);
    let tip = "Lowest height grass grows at (% of the terrain's height range)";
    if let Some(v) = f.percent("Lowest:", "grass-low", low, tip) {
        f.grass("grass-low", GrassEdit::Range(Some([v, high])));
    }
    let tip = "Highest height grass grows at (% of the terrain's height range)";
    if let Some(v) = f.percent("Highest:", "grass-high", high, tip) {
        f.grass("grass-high", GrassEdit::Range(Some([low, v])));
    }
    let tip = "Grow grass exactly where the grass texture layer is";
    let own = g.height_range.is_some();
    if f.buttons(&[("Follow Texture Layers", tip)], own).is_some() {
        f.grass("grass-follow", GrassEdit::Range(None));
    }

    let scale = [0.001, 0.05, 0.001];
    let wide = [0.001, 0.02, 0.0005];
    type Row = (&'static str, &'static str, [f64; 3], usize);
    let groups: [(&str, &str, &'static str, &[Row]); 4] = [
        (
            "Rolling Hills (Base Layer)",
            "",
            "",
            &[
                ("Scale:", "hills_scale", scale, 4),
                ("Intensity:", "hills_intensity", [0.0, 1.5, 0.1], 2),
            ],
        ),
        (
            "Mountains",
            "Enable Mountains",
            "mountains_enabled",
            &[
                ("Scale:", "mountains_scale", scale, 4),
                ("Intensity:", "mountains_intensity", [0.0, 2.0, 0.1], 2),
                ("Sharpness:", "mountains_sharpness", [0.0, 1.0, 0.1], 2),
            ],
        ),
        (
            "Valleys",
            "Enable Valleys",
            "valleys_enabled",
            &[
                ("Scale:", "valleys_scale", wide, 4),
                ("Depth:", "valleys_depth", [0.0, 1.0, 0.05], 2),
            ],
        ),
        (
            "Plateaus / Mesas",
            "Enable Plateaus",
            "plateaus_enabled",
            &[
                ("Scale:", "plateaus_scale", wide, 4),
                ("Intensity:", "plateaus_intensity", [0.0, 1.5, 0.1], 2),
                ("Flatness:", "plateaus_flatness", [0.0, 1.0, 0.1], 2),
            ],
        ),
    ];
    for (title, enable, key, rows) in groups {
        f.group(title);
        if key.is_empty() {
            f.note("Smooth, gentle undulations - the foundation of the terrain");
        } else if let Some(on) = f.check(enable, key, flag(&s.biome, key), "") {
            f.biome(key, Value::Bool(on));
        }
        for &(label, key, range, decimals) in rows {
            let v = number(&s.biome, key);
            if let Some(v) = f.spin(label, key, v, range, decimals, "", "") {
                f.biome(key, Value::Float(v));
            }
        }
    }
}

/// `set_grass`'s own tip colour: the blade's, sun-bleached.
fn tips_of(c: [f64; 3]) -> [f64; 3] {
    let pale = [0.80, 0.78, 0.55];
    std::array::from_fn(|i| (c[i] * 1.3).clamp(0.0, 1.0) * 0.7 + pale[i] * 0.3)
}

fn scale_tab(f: &mut Form, s: &Shown) {
    f.group("Physical Mesh Scale (Chunk Size)");
    f.note("Uniformly scales the physical terrain. X, Y and Z stay proportional; 1x = 256 units.");
    let now = s
        .rec
        .get("mesh_scale")
        .and_then(Value::as_f64)
        .unwrap_or(1.0);
    f.ui.label(format!("Now {}x", now));
    let scales = [
        ("1x", 1.0),
        ("2x", 2.0),
        ("4x", 4.0),
        ("8x", 8.0),
        ("16x", 16.0),
    ];
    if let Some(i) = f.buttons(&scales.map(|p| (p.0, "")), true) {
        let k = scales[i].1;
        f.put("Terrain Scale", "scale", move |r| {
            edit::set_mesh_scale(r, k)
        });
    }
    f.group("Tiling Scale (World Extent)");
    f.note("Multiplies the number of chunks to cover a larger area.");
    let tiles = [
        ("2x Grid", 2),
        ("4x Grid", 4),
        ("8x Grid", 8),
        ("Reset Grid", 0),
    ];
    if let Some(i) = f.buttons(&tiles.map(|p| (p.0, "")), true) {
        let k = tiles[i].1;
        let keys = ["min_chunk_x", "max_chunk_x", "min_chunk_z", "max_chunk_z"];
        // The boxes the factor goes through end at 20.
        let b = keys.map(|key| (number(&s.rec, key) as i64 * k).clamp(-20, 20));
        let b = if k == 0 { [-2, 2, -2, 2] } else { b };
        f.put("Terrain Tiling", tiles[i].0, move |r| {
            edit::set_bounds(r, b)
        });
    }
}

fn position_tab(f: &mut Form, s: &Shown) {
    f.group("World Offset");
    for (label, key, range) in [
        ("X Offset:", "offset_x", [-10000.0, 10000.0, 50.0]),
        ("Z Offset:", "offset_z", [-10000.0, 10000.0, 50.0]),
        ("Y Offset:", "offset_y", [-500.0, 500.0, 5.0]),
    ] {
        if let Some(v) = f.spin(label, key, number(&s.rec, key), range, 2, "", "") {
            f.put("Terrain Position", key, move |r| {
                edit::set_value(r, key, Some(Value::Float(v)))
            });
        }
    }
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
    fn a_heightmap_is_the_file_numpy_saves() {
        let v = encode(3, 2, &[0.0, 0.5, 1.0, 0.25, 0.125, 0.75]);
        let mut r = edit::new_terrain("a");
        edit::set_value(&mut r, "heightmap_blob", Some(v));
        let t = fio_sim::terrain::Terrain::from_dict(&r).unwrap();
        assert_eq!(t.heightmap_size(), Some([3, 2]));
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

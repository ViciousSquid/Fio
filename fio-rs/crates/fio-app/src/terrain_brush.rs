//! Sculpting and stamping a terrain in the 3D view
//! (`editor/terrain_brush_bar.py`, `terrain_brush_actions.py`,
//! `terrain_selection.py`, and `View3D`'s sculpt strokes): the brush bar at
//! the view's top, the brush's ring on the ground, the strokes, the stamps
//! chosen, moved and nudged.
//!
//! A stroke is drawn while it is made without the map holding it: its cells
//! (or painted tiles) go to the view, which builds the chunks under the
//! brush again (`TerrainView::touch`). Let go, it is written into the
//! terrain's record as one undo step, only the tiles it touched packed
//! again.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::qt;
use crate::terrain_edit_ui::{new_id, slide, Ask, LOCKED};
use crate::App;
use egui::{pos2, vec2, Align2, Color32, Id, Key, Modifiers, Rect, Sense, Stroke as Line, Ui};
use fio_app::console::ToastLevel;
use fio_format::terrain_stamp;
use fio_json::Value;
use fio_sim::terrain::sculpt::{self, Cells, Stroke, Tool};
use fio_sim::terrain::stamps::{Image, Images, PaintEdit, Stamp};
use fio_sim::terrain::{edit, records, Terrain};

/// `SIZE_RANGE`, `STRENGTH_RANGE`.
const SIZE: [f64; 3] = [8.0, 512.0, 1.0];
const STRENGTH: [f64; 3] = [1.0, 200.0, 1.0];
const TOOLS: [(Tool, &str); 4] = [
    (Tool::Raise, "Raise"),
    (Tool::Lower, "Lower"),
    (Tool::Flatten, "Flatten"),
    (Tool::Smooth, "Smooth"),
];
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);
/// Arrow presses within this of each other are one move.
const NUDGE_RUN: Duration = Duration::from_millis(350);
/// `TerrainSelection`'s shortest drag that moves a stamp, in units.
const MOVES_FROM: f64 = 0.5;

/// What the held button is doing.
enum Hold {
    Sculpt {
        cells: Arc<Cells>,
        stroke: Stroke,
    },
    /// Laying stamps; where the last one is.
    Stamp {
        paint: Box<PaintEdit>,
        last: [f64; 2],
    },
    /// Moving the chosen stamps.
    Move {
        paint: Box<PaintEdit>,
        from: [f64; 2],
        at: Vec<(String, [f64; 2])>,
        moved: bool,
    },
}

pub(crate) struct Brush {
    /// The brush is out (`sculpt_mode`).
    pub on: bool,
    stamping: bool,
    tool: Tool,
    /// The ring's diameter.
    size: f64,
    strength: f64,
    opacity: f64,
    feather: f64,
    /// The stamps chosen, by id.
    pub stamps: Vec<String>,
    /// The terrain (by its place in the map) and what is being done to it.
    hold: Option<(usize, Hold)>,
    /// The textures stamps are made of.
    images: Images,
    /// Room for them.
    held: Vec<fio_sim::pictures::Held>,
    thumb: Option<(String, Option<egui::TextureHandle>)>,
    /// The last arrow press, and the run of undo it is in.
    nudged: Option<(Instant, u64)>,
    /// The editor's tool when the brush was taken out: another puts it away.
    with: Option<fio_editor::Tool>,
    /// The stamps under the view, read when the terrains change.
    placed: Option<((u64, usize), Vec<Stamp>)>,
}

impl Default for Brush {
    fn default() -> Self {
        Brush {
            on: false,
            stamping: false,
            tool: Tool::Raise,
            size: 64.0,
            strength: 20.0,
            opacity: 1.0,
            feather: 0.25,
            stamps: Vec::new(),
            hold: None,
            images: Images::default(),
            held: Vec::new(),
            thumb: None,
            nudged: None,
            with: None,
            placed: None,
        }
    }
}

impl Brush {
    /// `nudge_size`: a quarter more or less.
    fn nudge_size(&mut self, up: bool) {
        let to = if up {
            self.size * 1.25
        } else {
            self.size / 1.25
        };
        self.size = to.round_ties_even().clamp(SIZE[0], SIZE[1]);
    }

    /// `nudge_intensity`.
    fn nudge_intensity(&mut self, up: bool) {
        if self.stamping {
            let to = self.opacity + if up { 0.1 } else { -0.1 };
            self.opacity = ((to * 100.0).round() / 100.0).clamp(0.0, 1.0);
            return;
        }
        let by = |k: f64| (self.strength * k).round_ties_even().max(1.0);
        let to = self.strength + if up { by(0.25) } else { -by(0.2) };
        self.strength = to.clamp(STRENGTH[0], STRENGTH[1]);
    }
}

fn sid(salt: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(egui::IdSalt::new(("terrain-brush", salt)))
}

/// `raycast_terrain`: where a ray meets the ground, or `None`.
pub(crate) fn raycast(t: &Terrain, o: [f64; 3], d: [f64; 3]) -> Option<[f64; 3]> {
    let at = |s: f64| [o[0] + d[0] * s, o[1] + d[1] * s, o[2] + d[2] * s];
    // How far over the ground; none off the terrain.
    let over = |s: f64| {
        let [x, y, z] = at(s);
        t.height_at_safe(x, z).map(|h| y - h)
    };
    let mut from: Option<f64> = None;
    let mut s = 0.0;
    while s < 5000.0 {
        match over(s) {
            Some(v) if v <= 0.0 => {
                let Some(mut a) = from else {
                    // Started under the ground: until it is over it.
                    s += 4.0;
                    continue;
                };
                let mut b = s;
                for _ in 0..12 {
                    let m = (a + b) * 0.5;
                    if over(m).is_some_and(|v| v > 0.0) {
                        a = m;
                    } else {
                        b = m;
                    }
                }
                let [x, _, z] = at((a + b) * 0.5);
                return Some([x, t.height_at_safe(x, z)?, z]);
            }
            Some(_) => from = Some(s),
            None => from = None,
        }
        s += if s > 500.0 {
            16.0
        } else if s > 200.0 {
            8.0
        } else {
            4.0
        };
    }
    None
}

impl App {
    /// The edited terrain as the view has it, a stroke with it, and its
    /// place among those drawn.
    pub(crate) fn ground_shown(&self) -> Option<(usize, &Terrain)> {
        let i = self.active_terrain()?;
        let id = records(&self.ed.world)[i].get("id").and_then(Value::as_str);
        let set = &self.scene.terrain.ground.source()?.set;
        let at = match id {
            Some(id) => set.terrains.iter().position(|t| t.id == id)?,
            None => i,
        };
        Some((at, set.terrains.get(at)?))
    }

    /// The unlocked terrain a ray meets first, and how far along it (world
    /// units): what a click in the 3D view picks (`terrain_pick_distance`).
    pub(crate) fn terrain_under(&self, o: [f64; 3], d: [f64; 3]) -> Option<(usize, f64)> {
        if self.scene.terrain.hidden {
            return None;
        }
        self.active_terrain()?;
        let set = &self.scene.terrain.ground.source()?.set;
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let unit = d.map(|v| v / length.max(1e-9));
        let mut best: Option<(usize, f64)> = None;
        for (i, rec) in records(&self.ed.world).iter().enumerate() {
            if fio_sim::terrain::edit::is_locked(rec) {
                continue;
            }
            let id = rec.get("id").and_then(Value::as_str);
            let at = id.map_or(Some(i), |id| set.terrains.iter().position(|t| t.id == id));
            let Some(t) = at.and_then(|k| set.terrains.get(k)).filter(|t| t.enabled) else {
                continue;
            };
            let Some(p) = raycast(t, o, unit) else {
                continue;
            };
            let s = (0..3).map(|k| (p[k] - o[k]) * unit[k]).sum::<f64>();
            if best.is_none_or(|(_, b)| s < b) {
                best = Some((i, s));
            }
        }
        best
    }

    /// Take the brush out, or put it away (`set_sculpt_active`).
    pub(crate) fn set_sculpting(&mut self, on: bool) {
        if on == self.ui.terrain.brush.on {
            return;
        }
        if on {
            self.sim_home();
            if self.active_terrain().is_none() {
                return;
            }
            if self.terrain_locked() {
                return self.terrain_toast(ToastLevel::Error, LOCKED);
            }
            if self.ui.assets.face_mode {
                self.toggle_face_mode(false);
            }
            if let Some(i) = self.active_terrain() {
                self.select_terrain(i);
            }
            self.ui.terrain.brush.with = Some(self.ui.tool);
        } else {
            self.leave_stroke();
            self.ui.terrain.brush.stamps.clear();
        }
        self.ui.terrain.brush.on = on;
    }

    /// Drop the stroke being made: the ground is as it was.
    pub(crate) fn leave_stroke(&mut self) {
        if self.ui.terrain.brush.hold.take().is_some() {
            self.scene.terrain.untouch();
        }
    }

    /// The brush's keys, while it is out. Before the editor's own: `[` and
    /// `]` are the grid's otherwise.
    pub(crate) fn brush_keys(&mut self, ui: &mut Ui) {
        if !self.ui.terrain.brush.on {
            return;
        }
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        let b = &mut self.ui.terrain.brush;
        // Shift turns the brackets into braces on some layouts.
        for (keys, up) in [
            ([Key::OpenBracket, Key::OpenCurlyBracket], false),
            ([Key::CloseBracket, Key::CloseCurlyBracket], true),
        ] {
            for key in keys {
                if k(Modifiers::SHIFT, key) {
                    b.nudge_intensity(up);
                }
            }
            if k(Modifiers::NONE, keys[0]) {
                b.nudge_size(up);
            }
        }
        let escape = k(Modifiers::NONE, Key::Escape);
        if !b.stamps.is_empty() && b.stamping {
            let grid = &self.ed.grid;
            let step = if grid.visible { grid.size as f64 } else { 16.0 };
            for (key, dx, dz) in [
                (Key::ArrowLeft, -1.0, 0.0),
                (Key::ArrowRight, 1.0, 0.0),
                (Key::ArrowUp, 0.0, -1.0),
                (Key::ArrowDown, 0.0, 1.0),
            ] {
                for (m, by) in [(Modifiers::NONE, step), (Modifiers::SHIFT, step * 5.0)] {
                    if k(m, key) {
                        self.nudge_stamps([dx * by, dz * by], step);
                    }
                }
            }
        }
        if escape {
            if self.ui.terrain.brush.hold.is_some() {
                self.leave_stroke();
            } else if self.ui.terrain.brush.stamps.is_empty() {
                self.set_sculpting(false);
            } else {
                self.ui.terrain.brush.stamps.clear();
            }
        }
    }

    /// The brush in the 3D view, after the view's own looking about.
    /// Whether the view's clicks are the brush's.
    pub(crate) fn view3d_terrain(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        resp: &egui::Response,
    ) -> bool {
        let b = &self.ui.terrain.brush;
        if !b.on {
            return false;
        }
        // Something else chosen, another tool, no terrain, or a locked one:
        // the brush goes.
        let gone = !self.ed.selection.is_empty()
            || b.with != Some(self.ui.tool)
            || self.ui.assets.face_mode
            || self.active_terrain().is_none()
            || self.terrain_locked();
        if gone {
            self.set_sculpting(false);
            return false;
        }
        self.read_stamps();
        self.stamp_rings(ui, rect);
        let over_bar = self.brush_bar(ui, rect);
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let down = ui.input(|i| i.pointer.primary_down());
        let pressed = ui.input(|i| i.pointer.primary_pressed());
        let shift = ui.input(|i| i.modifiers.shift);
        let held = self.ui.terrain.brush.hold.is_some();
        let hit = pointer
            .filter(|_| held || (resp.contains_pointer() && !over_bar && !self.looking()))
            .and_then(|p| {
                let (o, d) = self.ray_3d(rect, p);
                let (_, t) = self.ground_shown()?;
                raycast(t, [o.x, o.y, o.z], [d.x, d.y, d.z])
            });
        if let Some(at) = hit {
            self.brush_ring(ui, rect, at);
            let at = [at[0], at[2]];
            // (A click quicker than a frame is up again by now.)
            let mine = resp.is_pointer_button_down_on() || resp.clicked();
            if pressed && !held && mine {
                self.brush_press(at, shift);
            } else if held {
                self.brush_drag(at);
            }
        }
        if self.ui.terrain.brush.hold.is_some() {
            if down {
                ui.ctx().request_repaint();
            } else {
                self.brush_release();
            }
        }
        true
    }

    /// A ring on the ground `radius` round `(x, z)`.
    fn ring(&self, rect: Rect, t: &Terrain, [x, z]: [f64; 2], radius: f64) -> Vec<Vec<egui::Pos2>> {
        const N: usize = 72;
        let mut runs: Vec<Vec<egui::Pos2>> = vec![Vec::new()];
        for i in 0..=N {
            let a = i as f64 / N as f64 * std::f64::consts::TAU;
            let (px, pz) = (x + a.cos() * radius, z + a.sin() * radius);
            let on = t.height_at_safe(px, pz);
            let p = on.and_then(|y| self.project(rect, fio_math::DVec3::new(px, y + 0.5, pz)));
            match p {
                Some(p) => runs.last_mut().expect("a run").push(p),
                None => runs.push(Vec::new()),
            }
        }
        runs.retain(|r| r.len() > 1);
        runs
    }

    fn brush_ring(&self, ui: &Ui, rect: Rect, at: [f64; 3]) {
        let Some((_, t)) = self.ground_shown() else {
            return;
        };
        let radius = self.ui.terrain.brush.size * 0.5;
        let painter = ui.painter_at(rect);
        for run in self.ring(rect, t, [at[0], at[2]], radius) {
            let orange = Color32::from_rgba_unmultiplied(240, 128, 0, 235);
            painter.add(egui::Shape::line(
                run.clone(),
                Line::new(4.0, Color32::BLACK),
            ));
            painter.add(egui::Shape::line(run, Line::new(2.0, orange)));
        }
    }

    /// The chosen stamps, ringed on the ground.
    fn stamp_rings(&self, ui: &Ui, rect: Rect) {
        let b = &self.ui.terrain.brush;
        let (Some((_, t)), Some((_, placed))) = (self.ground_shown(), &b.placed) else {
            return;
        };
        let painter = ui.painter_at(rect);
        for s in placed.iter().filter(|s| b.stamps.contains(&s.id)) {
            let mut at = [s.x, s.z];
            if let Some((_, Hold::Move { paint, .. })) = &b.hold {
                if let Some(m) = paint.stamps.iter().find(|m| m.id == s.id) {
                    at = [m.x, m.z];
                }
            }
            for run in self.ring(rect, t, at, s.radius) {
                painter.add(egui::Shape::line(
                    run.clone(),
                    Line::new(5.0, Color32::BLACK),
                ));
                painter.add(egui::Shape::line(run, Line::new(3.0, ORANGE)));
            }
        }
    }

    /// Read the placed stamps again, when the map's terrains changed.
    fn read_stamps(&mut self) {
        let Some(i) = self.active_terrain() else {
            return;
        };
        let of = (self.ed.world.terrain_stamp(), i);
        let b = &mut self.ui.terrain.brush;
        if b.placed.as_ref().is_some_and(|p| p.0 == of) {
            return;
        }
        let list = records(&self.ed.world)[i].get("paint_stamps");
        let stamps: Vec<Stamp> = list
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| Stamp::from_value(v, String::new))
            .collect();
        // Undone: the chosen that are gone are let go.
        b.stamps.retain(|id| stamps.iter().any(|s| s.id == *id));
        b.placed = Some((of, stamps));
    }

    /// The edited terrain's paint, opened for a change of it: its stamps'
    /// textures read. `more`: a texture about to be used.
    fn open_paint(&mut self, more: &[String]) -> Option<Box<PaintEdit>> {
        if !self.scene.terrain.settle(&self.ed.world) {
            return None;
        }
        let (at, t) = self.ground_shown()?;
        let rec = records(&self.ed.world)[self.active_terrain()?];
        let held = self.scene.terrain.painted().get(at);
        let mut paint = Box::new(PaintEdit::open(rec, t, held, &mut new_id));
        let mut names = paint.textures();
        names.extend(more.iter().cloned());
        let b = &mut self.ui.terrain.brush;
        for name in names {
            if b.images.contains_key(&name) {
                continue;
            }
            // A share or a device is never read (`_texture_allowed`): the
            // names come with maps and .paint files.
            let refused = name.starts_with("//") || name.contains("://") || name.contains('\0');
            let bytes = (!refused)
                .then(|| match &mut self.scene.textures {
                    Some(t) => t.asset_bytes(&name),
                    None => std::fs::read(fio_format::user_files::find(&self.root, &name)).ok(),
                })
                .flatten();
            let image = bytes
                .and_then(|b| fio_sim::pictures::load(&b).ok())
                .map(|i| i.into_rgba8());
            let image = image.and_then(|i| {
                b.held.push(fio_sim::pictures::hold(i.len())?);
                let (w, h) = (i.width() as usize, i.height() as usize);
                let rgba = i.into_raw();
                Some(Arc::new(Image { w, h, rgba }))
            });
            b.images.insert(name, image);
        }
        paint.convert(rec, &b.images);
        Some(paint)
    }

    /// The button went down at `(x, z)`.
    fn brush_press(&mut self, at: [f64; 2], shift: bool) {
        self.sim_home();
        let Some(i) = self.active_terrain() else {
            return;
        };
        if !self.ui.terrain.brush.stamping {
            if !self.scene.terrain.settle(&self.ed.world) {
                return;
            }
            let Some((_, t)) = self.ground_shown() else {
                return;
            };
            let (cells, res) = (t.sculpt_cells().clone(), t.sculpt_grid_resolution);
            let b = &mut self.ui.terrain.brush;
            let strength = match b.tool {
                Tool::Raise | Tool::Lower => b.strength,
                Tool::Flatten | Tool::Smooth => (b.strength / 20.0).min(1.0),
            };
            let stroke = Stroke::new(b.tool, res, b.size * 0.5, strength);
            b.hold = Some((i, Hold::Sculpt { cells, stroke }));
            return self.brush_drag(at);
        }
        let b = &mut self.ui.terrain.brush;
        let under = b.placed.as_ref().and_then(|(_, list)| {
            let mut top = list.iter().rev();
            top.find(|s| fio_math::det::hypot(at[0] - s.x, at[1] - s.z) <= s.radius)
                .map(|s| s.id.clone())
        });
        if shift {
            // Choose the stamp under the brush, or let it go.
            if let Some(id) = under {
                match b.stamps.iter().position(|s| *s == id) {
                    Some(k) => {
                        b.stamps.remove(k);
                    }
                    None => b.stamps.push(id),
                }
            }
            return;
        }
        if under.is_some_and(|id| b.stamps.contains(&id)) {
            let chosen = b.stamps.clone();
            let Some(paint) = self.open_paint(&[]) else {
                return;
            };
            let from: Vec<(String, [f64; 2])> = paint
                .stamps
                .iter()
                .filter(|s| chosen.contains(&s.id))
                .map(|s| (s.id.clone(), [s.x, s.z]))
                .collect();
            self.ui.terrain.brush.hold = Some((
                i,
                Hold::Move {
                    paint,
                    from: at,
                    at: from,
                    moved: false,
                },
            ));
            return;
        }
        b.stamps.clear();
        let Some(texture) = self.ui.assets.selected_texture() else {
            let text = "Select a texture in the Asset Browser first";
            return self.terrain_toast(ToastLevel::Error, text);
        };
        let Some(paint) = self.open_paint(std::slice::from_ref(&texture)) else {
            return;
        };
        self.ui.terrain.brush.hold = Some((
            i,
            Hold::Stamp {
                paint,
                last: [f64::NAN; 2],
            },
        ));
        self.lay_stamp(&texture, at);
    }

    /// One stamp at `(x, z)`, in the stroke.
    fn lay_stamp(&mut self, texture: &str, [x, z]: [f64; 2]) {
        let shown = self.ground_shown().map(|g| g.0);
        let Some((i, mut hold)) = self.ui.terrain.brush.hold.take() else {
            return;
        };
        let b = &self.ui.terrain.brush;
        if let (Hold::Stamp { paint, last }, Some(at)) = (&mut hold, shown) {
            let radius = b.size * 0.5;
            let stamp = Stamp::new(new_id(), texture, [x, z], radius, b.feather, b.opacity);
            // (Its terrain is gone: so is the stroke.)
            let Some(&rec) = records(&self.ed.world).get(i) else {
                return self.scene.terrain.untouch();
            };
            let laid = stamp.is_some_and(|s| paint.add(rec, s, &b.images));
            if laid {
                *last = [x, z];
                let paint = paint.paint.clone();
                self.show_paint(at, paint);
            }
        }
        self.ui.terrain.brush.hold = Some((i, hold));
    }

    fn show_paint(&mut self, at: usize, paint: fio_sim::terrain::paint::Paint) {
        let view = &mut self.scene.terrain;
        let Some(src) = view.ground.source() else {
            return;
        };
        let set = src.set.clone();
        let mut all = view.painted().to_vec();
        if let Some(slot) = all.get_mut(at) {
            *slot = paint;
            view.touch(set, Some(all), &[]);
        }
    }

    /// The brush is held at `(x, z)`.
    fn brush_drag(&mut self, to: [f64; 2]) {
        let Some(shown) = self.ground_shown().map(|g| g.0) else {
            return;
        };
        let Some((i, mut hold)) = self.ui.terrain.brush.hold.take() else {
            return;
        };
        match &mut hold {
            Hold::Sculpt { cells, stroke } => {
                fio_prof::scope!("sculpt");
                let rects = stroke.to(Arc::make_mut(cells), to);
                let view = &mut self.scene.terrain;
                if let Some(src) = view.ground.source().filter(|_| !rects.is_empty()) {
                    let set = src.set.sculpted(shown, cells.clone());
                    view.touch(Arc::new(set), None, &rects);
                }
            }
            Hold::Stamp { last, .. } => {
                // The next where the last one's rim is, however far the hand
                // went in a frame.
                let [x, z] = *last;
                let far = fio_math::det::hypot(to[0] - x, to[1] - z);
                let step = self.ui.terrain.brush.size * 0.5;
                let texture = self.ui.assets.selected_texture();
                self.ui.terrain.brush.hold = Some((i, hold));
                if let Some(t) = texture {
                    for n in 1..=(far / step) as u32 {
                        let k = n as f64 * step / far;
                        self.lay_stamp(&t, [x + (to[0] - x) * k, z + (to[1] - z) * k]);
                    }
                }
                return;
            }
            Hold::Move {
                paint,
                from,
                at,
                moved,
            } => {
                let by = [to[0] - from[0], to[1] - from[1]];
                *moved |= fio_math::det::hypot(by[0], by[1]) >= MOVES_FROM;
                if *moved {
                    let to: Vec<(String, [f64; 2])> = at
                        .iter()
                        .map(|(id, p)| (id.clone(), [p[0] + by[0], p[1] + by[1]]))
                        .collect();
                    let Some(&rec) = records(&self.ed.world).get(i) else {
                        return self.scene.terrain.untouch();
                    };
                    if paint.place(rec, &to, &self.ui.terrain.brush.images) {
                        let now = paint.paint.clone();
                        self.show_paint(shown, now);
                    }
                }
            }
        }
        self.ui.terrain.brush.hold = Some((i, hold));
    }

    /// The button came up: the stroke becomes the map's, as one undo step.
    fn brush_release(&mut self) {
        let Some((i, hold)) = self.ui.terrain.brush.hold.take() else {
            return;
        };
        match hold {
            Hold::Sculpt { cells, stroke } => {
                let list = records(&self.ed.world);
                let res = list.get(i).and_then(|r| {
                    let res = r.get("sculpt_grid_resolution").and_then(Value::as_f64);
                    Some(res.unwrap_or(self.ground_shown()?.1.sculpt_grid_resolution))
                });
                let Some(res) = res else { return };
                self.edit_terrain(i, "Sculpt Terrain", 0, |r| {
                    sculpt::write(r, &cells, res, &stroke.touched)
                });
            }
            Hold::Stamp { mut paint, .. } => {
                if !paint.is_changed() {
                    self.scene.terrain.untouch();
                    let text = "Terrain texture paint was not applied";
                    return self.terrain_toast(ToastLevel::Error, text);
                }
                let texture = paint.stamps.last().map(|s| s.texture.clone());
                self.edit_terrain(i, "Stamp Terrain", 0, |r| paint.write(r));
                let texture = texture.unwrap_or_default();
                let name = texture.rsplit('/').next().unwrap_or("");
                self.terrain_toast(ToastLevel::Success, &format!("Painted {name}"));
            }
            Hold::Move {
                mut paint, moved, ..
            } => {
                if moved && paint.is_changed() {
                    self.edit_terrain(i, "Move Terrain Stamps", 0, |r| paint.write(r));
                }
            }
        }
    }

    /// The chosen stamps by `(dx, dz)`, the first put on the grid; presses
    /// that follow each other closely are one step.
    fn nudge_stamps(&mut self, [dx, dz]: [f64; 2], step: f64) {
        self.sim_home();
        let chosen = self.ui.terrain.brush.stamps.clone();
        let (Some(i), Some(mut paint)) = (self.active_terrain(), self.open_paint(&[])) else {
            return;
        };
        let snap = |v: f64| (v / step).round_ties_even() * step;
        let Some(first) = paint.stamps.iter().find(|s| s.id == chosen[0]) else {
            return;
        };
        let by = if self.ed.grid.visible {
            [snap(first.x + dx) - first.x, snap(first.z + dz) - first.z]
        } else {
            [dx, dz]
        };
        let to: Vec<(String, [f64; 2])> = paint
            .stamps
            .iter()
            .filter(|s| chosen.contains(&s.id))
            .map(|s| (s.id.clone(), [s.x + by[0], s.z + by[1]]))
            .collect();
        let rec = records(&self.ed.world)[i];
        paint.place(rec, &to, &self.ui.terrain.brush.images);
        let now = Instant::now();
        let run = match self.ui.terrain.brush.nudged {
            Some((at, run)) if now.duration_since(at) < NUDGE_RUN => run,
            Some((_, run)) => run + 2,
            // Apart from the window's runs, which are hashes.
            None => 1,
        };
        self.ui.terrain.brush.nudged = Some((now, run));
        self.edit_terrain(i, "Move Terrain Stamps", run, |r| paint.write(r));
    }

    // -- The brush bar --------------------------------------------------------

    /// The bar over the view's top; whether the pointer is on it.
    fn brush_bar(&mut self, ui: &mut Ui, view: Rect) -> bool {
        const H: f32 = 34.0;
        let stamping = self.ui.terrain.brush.stamping;
        let slider = 84.0;
        // Mode, tool or picture, the sliders with their names and values,
        // the menu.
        let one = |label: f32, value: f32| label + slider + value + 12.0;
        let sliders = if stamping {
            one(32.0, 32.0) + one(58.0, 40.0) + one(54.0, 40.0)
        } else {
            one(32.0, 32.0) + one(58.0, 32.0)
        };
        let w = 78.0 + 16.0 + if stamping { 34.0 } else { 92.0 } + 8.0 + sliders + 34.0;
        // Clear of the view's label at the left, or under it.
        let free = view.width() - 2.0 * 112.0;
        let top = if w <= free { 6.0 } else { 30.0 };
        let r = Rect::from_min_size(
            pos2(
                (view.center().x - w * 0.5).max(view.min.x),
                view.min.y + top,
            ),
            vec2(w.min(view.width()), H),
        );
        // Its own ground: a press on it is not the view's.
        ui.interact(r, sid("bar"), Sense::click_and_drag());
        let p = ui.painter();
        p.rect_filled(r, 3.0, Color32::from_rgba_unmultiplied(18, 20, 26, 205));
        let mut x = r.min.x + 5.0;
        let mut take = |w: f32| {
            let at = Rect::from_min_size(pos2(x, r.min.y + 4.0), vec2(w, H - 8.0));
            x += w + 6.0;
            at
        };
        let (mode, tip) = if stamping {
            ("Stamp", "Switch to Sculpt")
        } else {
            ("Sculpt", "Switch to Stamp")
        };
        let resp = qt::strong_button(ui, take(68.0), sid("mode"), mode).on_hover_text(tip);
        if resp.clicked() {
            self.leave_stroke();
            let b = &mut self.ui.terrain.brush;
            b.stamping = !stamping;
            // Leaving Stamp lets its stamps go.
            b.stamps.clear();
        }
        let dot = take(8.0);
        ui.painter().text(
            dot.center(),
            Align2::CENTER_CENTER,
            "·",
            qt::bold(ui),
            Color32::WHITE,
        );
        if stamping {
            self.stamp_picture(ui, take(26.0));
        } else {
            let at = take(86.0);
            let b = &mut self.ui.terrain.brush;
            let mut k = TOOLS.iter().position(|t| t.0 == b.tool).unwrap_or(0);
            qt::combo(ui, at, sid("tool"), &mut k, &TOOLS.map(|t| t.1));
            let tip = "Sculpt tool: Raise, Lower, Flatten or Smooth";
            let hover = ui.interact(at, sid("tool-tip"), Sense::hover());
            if hover.hovered() {
                let notch = |e: &egui::Event| match e {
                    egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                    _ => None,
                };
                let wheel = ui.input(|i| i.events.iter().find_map(notch).unwrap_or(0.0));
                if wheel != 0.0 {
                    k = (k + if wheel > 0.0 { 3 } else { 1 }) % 4;
                }
            }
            hover.on_hover_text(tip);
            b.tool = TOOLS[k].0;
        }
        let b = &mut self.ui.terrain.brush;
        let mut bar = |ui: &mut Ui,
                       id: &str,
                       name_w: f32,
                       v: &mut f64,
                       range: [f64; 3],
                       text: &str,
                       tip: &str| {
            let name = take(name_w - 6.0);
            qt::label(ui, name, id, Color32::WHITE);
            ui.interact(name, sid((id, "tip")), Sense::hover())
                .on_hover_text(tip);
            let at = take(slider);
            if let Some(to) = slide(ui, at, sid(id), *v, range) {
                *v = to;
            }
            qt::label(
                ui,
                take(if text.ends_with('%') { 34.0 } else { 26.0 }),
                text,
                Color32::WHITE,
            );
        };
        let text = format!("{:.0}", b.size);
        let tip = "Brush diameter in world units  ( [ / ] )";
        bar(ui, "Size", 32.0, &mut b.size, SIZE, &text, tip);
        let share = [0.0, 1.0, 0.01];
        if stamping {
            let text = format!("{:.0}%", b.opacity * 100.0);
            let tip = "Stamp opacity  ( Shift+[ / Shift+] )";
            bar(ui, "Intensity", 58.0, &mut b.opacity, share, &text, tip);
            let text = format!("{:.0}%", b.feather * 100.0);
            let tip = "Softness of the stamp edge";
            bar(ui, "Feather", 54.0, &mut b.feather, share, &text, tip);
        } else {
            let text = format!("{:.0}", b.strength);
            let tip = "Sculpt strength  ( Shift+[ / Shift+] )";
            bar(ui, "Intensity", 58.0, &mut b.strength, STRENGTH, &text, tip);
        }
        let at = take(28.0);
        let more =
            qt::button(ui, at, sid("more"), "", false).on_hover_text("More terrain brush actions");
        // (The font has no midline ellipsis.)
        for dx in [-6.0, 0.0, 6.0] {
            let dot = at.center() + vec2(dx, 0.0);
            ui.painter().circle_filled(dot, 1.8, Color32::WHITE);
        }
        egui::Popup::menu(&more).show(|ui| self.brush_menu(ui));
        ui.rect_contains_pointer(r) || egui::Popup::is_any_open(ui.ctx())
    }

    /// The texture stamps are made of: the Asset Browser's.
    fn stamp_picture(&mut self, ui: &mut Ui, r: Rect) {
        let texture = self.ui.assets.selected_texture();
        let known = self.ui.terrain.brush.thumb.as_ref().map(|t| &t.0);
        if let Some(name) = texture.as_ref().filter(|t| Some(*t) != known) {
            let bytes = self
                .scene
                .textures
                .as_mut()
                .and_then(|t| t.asset_bytes(name));
            let image = bytes.and_then(|b| fio_sim::pictures::load(&b).ok());
            let handle = image.map(|i| {
                let i = i.thumbnail(44, 44).into_rgba8();
                let size = [i.width() as usize, i.height() as usize];
                let i = egui::ColorImage::from_rgba_unmultiplied(size, i.as_raw());
                ui.ctx()
                    .load_texture("terrain-stamp", i, Default::default())
            });
            self.ui.terrain.brush.thumb = Some((name.clone(), handle));
        }
        let resp = ui.interact(r, sid("picture"), Sense::click());
        ui.painter().rect_filled(r, 0.0, qt::p().field);
        let shown = texture
            .as_ref()
            .and(self.ui.terrain.brush.thumb.as_ref())
            .and_then(|t| t.1.as_ref());
        match shown {
            Some(h) => {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter()
                    .image(h.id(), r.shrink(2.0), uv, Color32::WHITE);
            }
            None => {
                ui.painter().text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    "?",
                    qt::bold(ui),
                    Color32::WHITE,
                );
            }
        }
        let tip = match &texture {
            Some(t) => format!("Stamp texture: {t}"),
            None => "No stamp texture: click, then pick a texture in the Asset Browser".to_string(),
        };
        if resp.on_hover_text(tip).clicked() {
            self.ui
                .docks
                .set_visible(fio_app::docks::DockId::Assets, true);
            self.ui.assets.show_textures();
            let text = "Pick a texture in the Asset Browser to stamp it";
            self.terrain_toast(ToastLevel::Info, text);
        }
    }

    fn brush_menu(&mut self, ui: &mut Ui) {
        qt::menu(ui);
        qt::menu_strip(ui, qt::MENU_STRIP);
        let points = self
            .ground_shown()
            .map_or(0, |(_, t)| t.sculpt_cells().len());
        let text = if points > 0 {
            format!("Clear Sculpt ({points} points)")
        } else {
            "Clear Sculpt (no sculpt deformations)".to_string()
        };
        let Some(i) = self.active_terrain() else {
            return;
        };
        if ui
            .add_enabled(points > 0, egui::Button::new(text))
            .clicked()
        {
            self.edit_terrain(i, "Clear Sculpt", 0, edit::clear_sculpt);
            self.terrain_toast(ToastLevel::Info, "Sculpt data cleared");
            ui.close();
        }
        if ui.button("Clear Texture Paint").clicked() {
            self.edit_terrain(i, "Clear Texture Paint", 0, edit::clear_paint);
            self.terrain_toast(ToastLevel::Info, "Terrain texture paint cleared");
            ui.close();
        }
        ui.separator();
        if ui.button("Import Stamp…").clicked() {
            self.ask_terrain(Ask::ImportStamps);
            ui.close();
        }
        if ui.button("Export Stamp…").clicked() {
            let rec = records(&self.ed.world)[i];
            if rec.get("paint_stamps").is_some_and(Value::truthy) {
                self.ask_terrain(Ask::ExportStamps);
            } else {
                let text = "This terrain has no placed stamps to export.";
                self.terrain_toast(ToastLevel::Info, text);
            }
            ui.close();
        }
    }

    /// `import_stamp`: a .paint file's stamps merged, one undo step.
    pub(crate) fn import_stamps(&mut self, path: &str) {
        self.sim_home();
        let full = self.root.join(path);
        let data = std::fs::read(&full)
            .map_err(|e| format!("Could not read stamp file: {e}"))
            .and_then(|b| terrain_stamp::load_stamp_bytes(&b).map_err(|e| e.to_string()));
        let data = match data {
            Ok(d) => d,
            Err(e) => return self.terrain_toast(ToastLevel::Error, &e),
        };
        let list: Vec<Stamp> = data
            .get("stamps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| Stamp::from_value(v, new_id))
            .collect();
        let names: Vec<String> = list.iter().map(|s| s.texture.clone()).collect();
        let (Some(i), Some(mut paint)) = (self.active_terrain(), self.open_paint(&names)) else {
            return;
        };
        let rec = records(&self.ed.world)[i];
        let n = paint.merge(rec, list, &self.ui.terrain.brush.images);
        if n == 0 {
            let text = "Stamp already applied — nothing changed";
            return self.terrain_toast(ToastLevel::Info, text);
        }
        self.edit_terrain(i, "Import Stamp", 0, |r| paint.write(r));
        let name = full.file_name().unwrap_or_default().to_string_lossy();
        let text = format!("{name}: {n} stamp(s) placed");
        self.terrain_toast(ToastLevel::Success, &text);
    }

    /// `export_stamp`.
    pub(crate) fn export_stamps(&mut self, path: &str) {
        let mut full = self.root.join(path);
        if full.extension().is_none() {
            full.set_extension(terrain_stamp::STAMP_EXTENSION.trim_start_matches('.'));
        }
        let Some(i) = self.active_terrain() else {
            return;
        };
        let made = terrain_stamp::paint_file(records(&self.ed.world)[i])
            .map_err(|e| e.to_string())
            .and_then(|f| {
                std::fs::write(&full, terrain_stamp::stamp_file_text(&f)).map_err(|e| e.to_string())
            });
        match made {
            Ok(()) => {
                let name = full.file_name().unwrap_or_default().to_string_lossy();
                let text = format!("Stamp exported to {name}");
                self.terrain_toast(ToastLevel::Success, &text);
            }
            Err(e) => self.terrain_toast(ToastLevel::Error, &format!("Could not save stamp: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_step_as_pythons() {
        let mut b = Brush::default();
        b.nudge_size(true);
        assert_eq!(b.size, 80.0);
        b.nudge_size(false);
        assert_eq!(b.size, 64.0);
        for _ in 0..40 {
            b.nudge_size(false);
        }
        assert_eq!(b.size, 8.0);
        b.nudge_intensity(true);
        assert_eq!(b.strength, 25.0);
        b.nudge_intensity(false);
        assert_eq!(b.strength, 20.0);
        b.stamping = true;
        b.nudge_intensity(false);
        assert_eq!(b.opacity, 0.9);
    }

    #[test]
    fn a_ray_meets_the_ground() {
        let mut rec = edit::new_terrain("a");
        edit::set_value(&mut rec, "flat_mode", Some(Value::Bool(false)));
        let t = Terrain::from_dict(&rec).unwrap();
        let s = 0.5f64.sqrt();
        let [x, y, z] = raycast(&t, [0.0, 600.0, 0.0], [s, -s, 0.0]).unwrap();
        let on = t.height_at_safe(x, z).unwrap();
        assert!(
            (on - y).abs() < 1e-9 && (600.0 - x - y).abs() < 0.1,
            "{x} {y} {on}"
        );
        // Off the map, and up into the sky.
        assert_eq!(raycast(&t, [0.0, 600.0, 0.0], [0.0, 1.0, 0.0]), None);
        assert_eq!(raycast(&t, [5000.0, 600.0, 0.0], [0.0, -1.0, 0.0]), None);
    }
    /// Review, REVIEW.md: Ctrl+Z while the brush is held can take away the
    /// very terrain it is held on (the one just added on top). The stroke is
    /// let go of; the next stamp must not look for a terrain that is gone.
    #[test]
    fn undo_while_the_brush_is_held_lets_go_of_the_stroke() {
        let mut app = crate::console_tests::app("terrain-undo-held");
        let mut rec = edit::new_terrain("a");
        edit::set_biome_value(&mut rec, "height_scale", Value::Float(0.0));
        assert!(app.add_terrain_record("Add Terrain", rec));
        let sync = |app: &mut App| {
            app.sim_home();
            let eye = fio_app::terrain::Eye {
                pos: [0.0; 3],
                forward: [1.0, 0.0, 0.0],
            };
            app.scene
                .terrain
                .sync(&app.ed.world, None, &eye, 0, ([0.0; 3], [0.0; 3]), None);
            assert!(app.scene.terrain.settle(&app.ed.world));
        };
        sync(&mut app);
        app.add_terrain_on_top(0);
        sync(&mut app);
        assert_eq!(
            (records(&app.ed.world).len(), app.active_terrain()),
            (2, Some(1))
        );
        // The button is down on the upper terrain, a first stamp laid.
        let paint = app.open_paint(&[]).expect("its paint");
        app.ui.terrain.brush.hold = Some((
            1,
            Hold::Stamp {
                paint,
                last: [0.0, 0.0],
            },
        ));
        // Ctrl+Z, as the shortcut does it, and the frame's commands applied.
        app.edit_now(fio_editor::Command::Undo);
        assert_eq!(
            records(&app.ed.world).len(),
            1,
            "the terrain on top is undone"
        );
        sync(&mut app);
        // The pointer moves on with the button still down.
        app.lay_stamp("textures/none.png", [32.0, 0.0]);
        assert!(
            app.ui.terrain.brush.hold.is_none(),
            "the stroke was let go of"
        );
    }
}

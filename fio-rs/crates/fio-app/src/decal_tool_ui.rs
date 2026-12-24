//! The Decal tool (`editor/decal_tool.py`) and a decal's handles in the 2D
//! views (`editor/decal_handles.py`, `View2D`): placing the image selected
//! in the Asset Browser on the surface clicked in the 3D view, selecting,
//! dragging and nudging decals, and the panel of their settings.
//!
//! The tool's selection is the editor's own (Python keeps two): a decal
//! picked with it is the selection everywhere, so the Properties, the 2D
//! handles and Delete work on it as on any entity. Every change is a
//! `Command`; a drag, a run of key repeats, a run of the panel's steps is
//! one undo step (`Command::Burst`).

use super::surface_inspector_ui::{enabled, spin, Run, Spin};
use super::*;
use crate::qt::{self, Rows};
use fio_app::placed_decals::FOLDER;
use fio_editor::decal_edit::{self as de, Frame, HandleId};
use fio_json::Map;
use fio_math::DVec3;
use fio_world::journal::{Cursor, Drained, STATE};
use fio_world::Handle;
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

/// The entities drawn as a model, by slot, each with the radius of a ball
/// about its place that holds it: read again when the journal names it.
#[derive(Default)]
struct ModelBalls {
    cursor: Option<Cursor>,
    radius: BTreeMap<u32, f64>,
}

/// A press on a selected decal in the 3D view, dragging the selection.
struct Drag {
    last: DVec3,
    moved: bool,
    /// Shift-clicked while selected: out of the selection if not dragged.
    toggle_off: bool,
    primary: Handle,
    run: u64,
}

/// An edge being dragged in a 2D view.
struct Resize {
    view: usize,
    decal: Handle,
    edge: HandleId,
    run: u64,
}

pub(crate) struct DecalTool {
    pub active: bool,
    /// What new decals get: width, height, depth, roll, opacity.
    settings: [f64; 5],
    keep_aspect: bool,
    drag: Option<Drag>,
    resize: Option<Resize>,
    nudge: Run,
    panel: Run,
    /// The image selected last, whose size the settings took.
    image: Option<String>,
    raise: bool,
    /// What the surface under the cursor asks of the models on show.
    models: ModelBalls,
    /// Model meshes' bounds, by path, for the surface under the cursor.
    bounds: HashMap<String, Option<([f64; 3], [f64; 3])>>,
}

impl Default for DecalTool {
    fn default() -> Self {
        DecalTool {
            active: false,
            settings: [128.0, 128.0, 32.0, 0.0, 1.0],
            keep_aspect: true,
            drag: None,
            resize: None,
            nudge: Run::default(),
            panel: Run::default(),
            image: None,
            raise: false,
            models: ModelBalls::default(),
            bounds: HashMap::new(),
        }
    }
}

const KEYS: [&str; 5] = ["width", "height", "depth", "roll", "opacity"];

const HINT: &str =
    "Left-click a surface to place the image selected in the Asset Browser (textures/decals). \
Shift-click a decal to select it, then drag it or nudge it with the arrow keys. Delete removes it. \
Images with \"wet\" or \"puddle\" in the name make the surface wet.";
const ASPECT_TIP: &str =
    "Width and height change together, keeping the decal's shape -- here and with the \
handles in the 2D views";

fn vec3(v: DVec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

impl App {
    fn decal_props(&self, h: Handle) -> Option<(DVec3, &Map)> {
        let t = &self.ed.world.things;
        t.row(h).map(|r| (t.pos[r], &t.props[r]))
    }

    /// The selected decals, in the order they were selected.
    fn selected_decals(&self) -> Vec<Handle> {
        let t = &self.ed.world.things;
        let sel = self.ed.selection.iter();
        sel.filter_map(|o| match o {
            ObjectRef::Thing(h) if t.row(*h).is_some_and(|r| &*t.kind[r] == de::KIND) => Some(*h),
            _ => None,
        })
        .collect()
    }

    fn select_decals(&mut self, decals: Vec<Handle>) {
        self.edit_now(Command::Select(
            decals.into_iter().map(ObjectRef::Thing).collect(),
        ));
    }

    /// `clear_selection`: whether any decal was selected.
    fn clear_decals(&mut self) -> bool {
        let had = !self.selected_decals().is_empty();
        if had {
            self.select_decals(Vec::new());
        }
        had
    }

    /// `toggle_decal_tool`, `set_active`: Tools > Decal Tool, the Asset
    /// Browser's DECAL button.
    pub(super) fn set_decal_tool(&mut self, on: bool) {
        if self.playing() && on {
            self.ui.status = "Leave Play to edit decals".into();
            return;
        }
        if on == self.ui.decal.active {
            return;
        }
        self.show_decal_folder(on);
        let t = &mut self.ui.decal;
        t.active = on;
        t.drag = None;
        t.image = None;
        t.raise = on;
        if !on {
            self.clear_decals();
        }
    }

    // -- where the cursor is --------------------------------------------------

    /// `surface_at`: the point of the brush, terrain or model a world ray
    /// meets first, and the way it faces. (Python reads its depth buffer.)
    pub(crate) fn surface_at(&mut self, o: DVec3, d: DVec3) -> Option<(DVec3, DVec3)> {
        self.ed.refresh_bounds();
        let scene = &self.scene;
        let ed = &mut self.ed;
        let mut best = de::brush_surface_indexed(&ed.world, &mut ed.bounds, o, d, |r| {
            scene.filtered.contains(&r)
        });
        let mut take = |hit: Option<(f64, DVec3)>| {
            if let Some((t, n)) = hit {
                if best.is_none_or(|(b, _)| t < b) {
                    best = Some((t, n));
                }
            }
        };
        if !scene.terrain.hidden {
            take(self.terrain_surface(o, d));
        }
        let within = best.map_or(f64::INFINITY, |b| b.0);
        best = self
            .model_surface(o, d, within)
            .filter(|(t, _)| *t < within)
            .or(best);
        let (t, n) = best?;
        // The side that is seen.
        Some((o + d * t, if n.dot(d) > 0.0 { -n } else { n }))
    }

    /// The terrain a ray comes down on.
    fn terrain_surface(&self, o: DVec3, d: DVec3) -> Option<(f64, DVec3)> {
        const REACH: f64 = 16384.0;
        const STEP: f64 = 12.0;
        let set = &self.scene.terrain.ground.source()?.set;
        let len = d.length();
        // How far above the ground, a distance along the ray.
        let above = |s: f64| {
            let p = o + d * (s / len);
            set.height_at_safe(p.x, p.z).map(|h| p.y - h)
        };
        let (mut s, mut before) = (0.0, above(0.0));
        while s < REACH {
            let next = s + STEP;
            let now = above(next);
            if let (Some(a), Some(b)) = (before, now) {
                if a >= 0.0 && b < 0.0 {
                    let (mut lo, mut hi) = (s, next);
                    for _ in 0..24 {
                        let mid = (lo + hi) / 2.0;
                        match above(mid) {
                            Some(v) if v < 0.0 => hi = mid,
                            _ => lo = mid,
                        }
                    }
                    let p = o + d * (hi / len);
                    let h = |x: f64, z: f64| set.height_at_safe(x, z).unwrap_or(p.y);
                    let e = 2.0;
                    let n = DVec3::new(
                        h(p.x - e, p.z) - h(p.x + e, p.z),
                        2.0 * e,
                        h(p.x, p.z - e) - h(p.x, p.z + e),
                    );
                    return Some((hi / len, n / n.length()));
                }
            }
            (s, before) = (next, now);
        }
        None
    }

    /// The model triangle a ray meets first; one behind `within` need not be
    /// looked for.
    fn model_surface(&mut self, o: DVec3, d: DVec3, within: f64) -> Option<(f64, DVec3)> {
        use fio_app::collision::Record;
        // (Of two as near, the earlier entity's.)
        let mut best: Option<(f64, usize, DVec3)> = None;
        self.follow_models();
        let balls = std::mem::take(&mut self.ui.decal.models);
        for (&slot, &radius) in &balls.radius {
            let t = &self.ed.world.things;
            let Some(r) = t.slot_row(slot) else { continue };
            let at = t.pos[r];
            if (at - o).length() > radius {
                // Beside the ray, or behind what it has met.
                let near = fio_editor::pick::ray_sphere(o, d, at, radius);
                let met = best.map_or(within, |b| within.min(b.0));
                if near.is_none_or(|t| met < t) {
                    continue;
                }
            }
            let gone = self.scene.filtered.contains(&ObjectRef::Thing(t.handle(r)));
            if t.hidden(r) || gone {
                continue;
            }
            let p = &t.props[r];
            let (kind, pos) = (t.kind[r].to_string(), vec3(at));
            // As it is drawn: its own triangles, whatever it collides as.
            let mut p = p.clone();
            p.insert("collision_shape", Value::Str("mesh".into()));
            p.insert("no_collision", Value::Bool(false));
            p.remove("collision_size");
            for rec in self.models().records(&kind, pos, &p, &Default::default()) {
                let Record::Mesh { corners, .. } = rec else {
                    continue;
                };
                for c in corners {
                    let [a, b, c] = c.map(|v| DVec3::new(v[0] as f64, v[1] as f64, v[2] as f64));
                    if let Some(t) = fio_geometry::convex::ray_triangle(o, d, a, b, c, 1e-9) {
                        let n = (b - a).cross(c - a);
                        if t > 0.0
                            && n.length() > 1e-12
                            && best.is_none_or(|(b, row, _)| t < b || (t == b && r < row))
                        {
                            best = Some((t, r, n / n.length()));
                        }
                    }
                }
            }
        }
        self.ui.decal.models = balls;
        best.map(|(t, _, n)| (t, n))
    }

    /// Bring [`ModelBalls`] up to date with the World.
    fn follow_models(&mut self) {
        let w = &mut self.ed.world;
        let known = self.ui.decal.models.cursor;
        let known = known.filter(|&c| w.owns_thing_cursor(c));
        let cursor = known.unwrap_or_else(|| w.subscribe_things(STATE));
        let slots: Vec<u32> = match w.drain_things(cursor) {
            Drained::Rows(rows) if known.is_some() => rows.into_iter().map(|r| r.0).collect(),
            _ => {
                self.ui.decal.models.radius.clear();
                let t = &w.things;
                (0..t.len()).map(|r| t.handle(r).slot).collect()
            }
        };
        // (With records on the disk it is not all here: read whole each time.)
        let whole = known.is_some() || w.away() == 0;
        if !whole {
            w.unsubscribe_things(cursor);
        }
        self.ui.decal.models.cursor = whole.then_some(cursor);
        for slot in slots {
            let row = self.ed.world.things.slot_row(slot);
            match row.and_then(|r| self.model_radius(r)) {
                Some(radius) => self.ui.decal.models.radius.insert(slot, radius),
                None => self.ui.decal.models.radius.remove(&slot),
            };
        }
    }

    /// The radius of a ball that holds the turned, scaled model of the
    /// entity in row `r`, if it is drawn as one.
    fn model_radius(&mut self, r: usize) -> Option<f64> {
        let t = &self.ed.world.things;
        if !matches!(&*t.kind[r], "prop" | "propphysics") {
            return None;
        }
        let p = &t.props[r];
        let text = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("");
        let path = text("model_path").to_string();
        if path.is_empty() || text("render_mode") == "billboard" {
            return None;
        }
        let scale = match p.get("scale") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(Value::as_f64)
                .fold(0.0, |m: f64, v| m.max(v.abs())),
            Some(v) => v.as_f64().unwrap_or(1.0).abs(),
            None => 1.0,
        };
        if !self.ui.decal.bounds.contains_key(&path) {
            let b = self.models().model_mesh(&path).map(|mesh| {
                let mut b = ([f64::MAX; 3], [f64::MIN; 3]);
                for v in &mesh.vertices {
                    for k in 0..3 {
                        b.0[k] = b.0[k].min(v[k]);
                        b.1[k] = b.1[k].max(v[k]);
                    }
                }
                b
            });
            self.ui.decal.bounds.insert(path.clone(), b);
        }
        let (lo, hi) = self.ui.decal.bounds[&path]?;
        let far: f64 = (0..3).map(|k| lo[k].abs().max(hi[k].abs()).powi(2)).sum();
        Some(far.sqrt() * scale + 1.0)
    }

    // -- placing --------------------------------------------------------------

    /// `chosen_image`: the decal image selected in the Asset Browser.
    fn chosen_decal(&self) -> Option<String> {
        let path = self.ui.assets.selected_texture()?.replace('\\', "/");
        let name = path.strip_prefix(FOLDER)?.strip_prefix('/')?;
        (!name.is_empty() && !name.contains('/')).then(|| name.to_string())
    }

    /// `image_chosen`: new decals take the image's size, one unit a pixel.
    fn take_image_size(&mut self) {
        let chosen = self.chosen_decal();
        if chosen == self.ui.decal.image {
            return;
        }
        self.ui.decal.image = chosen.clone();
        let Some(name) = chosen else { return };
        let bytes = match self.scene.textures.as_mut() {
            Some(t) => t.asset_bytes(&format!("{FOLDER}/{name}")),
            None => None,
        };
        let size = bytes.and_then(|b| {
            let r = image::ImageReader::new(std::io::Cursor::new(b))
                .with_guessed_format()
                .ok()?;
            r.into_dimensions().ok()
        });
        if let Some((w, h)) = size {
            self.ui.decal.settings[0] = w as f64;
            self.ui.decal.settings[1] = h as f64;
        }
    }

    /// `place_at`: a new decal on the surface, selected; one undo step.
    pub(crate) fn place_decal(&mut self, at: DVec3, normal: DVec3, image: &str) {
        let (yaw, pitch) = de::orientation_from_normal(normal);
        let [width, height, depth, roll, opacity] = self.ui.decal.settings;
        let mut props = Map::new();
        props.insert("texture", Value::Str(image.into()));
        for (k, v) in [
            ("width", width),
            ("height", height),
            ("depth", depth),
            ("yaw", yaw),
            ("pitch", pitch),
            ("roll", roll),
            ("opacity", opacity),
        ] {
            props.insert(k, Value::Float(v));
        }
        self.edit_now(Command::AddEntities {
            label: "Place decal".into(),
            entities: vec![fio_editor::NewEntity {
                class: "Decal".into(),
                pos: Value::vec3(vec3(at)),
                ctor: None,
                props,
            }],
            select: true,
        });
        self.ui.status = format!("Placed {image}");
    }

    // -- the 3D view ----------------------------------------------------------

    /// The tool's mouse in the 3D view: true when it takes the left button.
    pub(super) fn view3d_decals(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        resp: &egui::Response,
    ) -> bool {
        if !self.ui.decal.active {
            return false;
        }
        if resp.contains_pointer() && !self.looking() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        let (p, pressed, down, shift) = ui.input(|i| {
            let b = &i.pointer;
            (
                b.interact_pos(),
                b.primary_pressed(),
                b.primary_down(),
                i.modifiers.shift,
            )
        });
        let Some(p) = p else { return true };
        if pressed && resp.contains_pointer() {
            let (o, d) = self.ray_3d(rect, p);
            self.press_decal(o, d, shift);
        } else if self.ui.decal.drag.is_some() {
            if down {
                let (o, d) = self.ray_3d(rect, p);
                self.drag_decals(o, d);
            } else {
                self.release_decals();
            }
        }
        true
    }

    /// `press`.
    pub(crate) fn press_decal(&mut self, o: DVec3, d: DVec3, shift: bool) {
        let Some((at, normal)) = self.surface_at(o, d) else {
            if shift {
                self.clear_decals();
            }
            return;
        };
        let scene = &self.scene;
        let hit = de::decal_at(&self.ed.world, at, |r| scene.filtered.contains(&r));
        let mut selected = self.selected_decals();
        let was = hit.is_some_and(|h| selected.contains(&h));
        match hit {
            Some(h) if shift || was => {
                if !was {
                    selected.push(h);
                    self.select_decals(selected);
                }
                self.ui.decal.drag = Some(Drag {
                    last: at,
                    moved: false,
                    toggle_off: shift && was,
                    primary: h,
                    run: Run::fresh(),
                });
            }
            _ if shift => {
                self.clear_decals();
            }
            _ => match self.chosen_decal() {
                Some(image) => self.place_decal(at, normal, &image),
                None => {
                    self.ui.status =
                        "Select an image from textures/decals in the Asset Browser first".into()
                }
            },
        }
    }

    /// `drag`: the pressed decal goes to the surface under the cursor and
    /// faces it; the others move as far as it did.
    pub(crate) fn drag_decals(&mut self, o: DVec3, d: DVec3) {
        let Some(mut drag) = self.ui.decal.drag.take() else {
            return;
        };
        if let Some((at, normal)) = self.surface_at(o, d) {
            let by = at - drag.last;
            if by.length() >= if drag.moved { 1e-9 } else { 0.5 } {
                drag.moved = true;
                let (yaw, pitch) = de::orientation_from_normal(normal);
                let mut commands = Vec::new();
                for h in self.selected_decals() {
                    let Some((pos, props)) = self.decal_props(h) else {
                        continue;
                    };
                    if h == drag.primary {
                        let mut props = props.clone();
                        props.insert("yaw", Value::Float(yaw));
                        props.insert("pitch", Value::Float(pitch));
                        commands.push(turned(h, props, "Move decals"));
                        commands.push(Command::SetThingPos {
                            thing: h,
                            pos: vec3(at),
                        });
                    } else {
                        commands.push(Command::SetThingPos {
                            thing: h,
                            pos: vec3(pos + by),
                        });
                    }
                }
                self.edit_now(Command::Burst {
                    run: drag.run,
                    label: "Move decals".into(),
                    commands,
                });
                drag.last = at;
            }
        }
        self.ui.decal.drag = Some(drag);
    }

    /// `release`.
    pub(crate) fn release_decals(&mut self) {
        if let Some(drag) = self.ui.decal.drag.take() {
            if !drag.moved && drag.toggle_off {
                let mut selected = self.selected_decals();
                selected.retain(|h| *h != drag.primary);
                self.select_decals(selected);
            }
        }
    }

    // -- keys -----------------------------------------------------------------

    /// The tool's keys: the arrows nudge the selected decals, Delete and
    /// Backspace remove them, Esc clears the selection, then leaves.
    pub(super) fn decal_keys(&mut self, ui: &mut egui::Ui) {
        if !self.ui.decal.active {
            return;
        }
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        if k(Modifiers::NONE, Key::Escape) && !self.clear_decals() {
            self.set_decal_tool(false);
            return;
        }
        let decals = self.selected_decals();
        if decals.is_empty() {
            return;
        }
        for (key, arrow) in [
            (Key::ArrowUp, Arrow::Up),
            (Key::ArrowDown, Arrow::Down),
            (Key::ArrowLeft, Arrow::Left),
            (Key::ArrowRight, Arrow::Right),
        ] {
            for (m, times) in [(Modifiers::SHIFT, 5.0), (Modifiers::NONE, 1.0)] {
                if k(m, key) {
                    self.nudge_decals(arrow, times);
                }
            }
        }
        if k(Modifiers::NONE, Key::Delete) || k(Modifiers::NONE, Key::Backspace) {
            self.edit_now(Command::Delete);
            let n = decals.len();
            self.ui.status = format!("Deleted {n} decal{}", if n > 1 { "s" } else { "" });
        }
    }

    /// `nudge`: one grid step (`times` as many).
    fn nudge_decals(&mut self, arrow: Arrow, times: f64) {
        let decals = self.selected_decals();
        let Some((pos, props)) = decals.first().and_then(|&h| self.decal_props(h)) else {
            return;
        };
        let grid = Some(self.ed.grid.size as f64).filter(|_| self.ed.grid.visible);
        let by = de::nudge(pos, props, arrow, grid.unwrap_or(16.0) * times, grid);
        let moved = |h: Handle| {
            let (pos, _) = self.decal_props(h)?;
            Some(Command::SetThingPos {
                thing: h,
                pos: vec3(pos + by),
            })
        };
        let commands = decals.iter().filter_map(|&h| moved(h)).collect();
        // NUDGE_IDLE_MS.
        let run = self.ui.decal.nudge.now(Duration::from_millis(350));
        self.edit_now(Command::Burst {
            run,
            label: "Nudge decals".into(),
            commands,
        });
    }

    // -- the panel ------------------------------------------------------------

    /// `apply_setting`: what new decals get, and the selected ones too.
    pub(crate) fn set_decal(&mut self, k: usize, value: f64) {
        let t = &mut self.ui.decal;
        if t.keep_aspect && k < 2 {
            let mut now = Map::new();
            now.insert("width", Value::Float(t.settings[0]));
            now.insert("height", Value::Float(t.settings[1]));
            (t.settings[0], t.settings[1]) = de::keep_aspect(&now, k == 1, value);
        }
        t.settings[k] = value;
        let aspect = t.keep_aspect && k < 2;
        let mut commands = Vec::new();
        for h in self.selected_decals() {
            let Some((_, props)) = self.decal_props(h) else {
                continue;
            };
            let mut props = props.clone();
            if aspect {
                let (w, h) = de::keep_aspect(&props, k == 1, value);
                props.insert("width", Value::Float(w));
                props.insert("height", Value::Float(h));
            }
            props.insert(KEYS[k], Value::Float(value));
            commands.push(turned(h, props, "Decal settings"));
        }
        if !commands.is_empty() {
            let run = self.ui.decal.panel.now(Duration::from_millis(600));
            self.edit_now(Command::Burst {
                run,
                label: "Decal settings".into(),
                commands,
            });
        }
    }

    /// The panel, while the tool is on.
    pub(super) fn decal_window(&mut self, ctx: &egui::Context) {
        if !self.ui.decal.active || self.playing() {
            return;
        }
        self.take_image_size();
        // One selected decal's own values; what a new one gets otherwise.
        let mut shown = self.ui.decal.settings;
        if let [one] = self.selected_decals()[..] {
            if let Some((_, props)) = self.decal_props(one) {
                for (k, key) in KEYS.iter().enumerate() {
                    shown[k] = de::number(props, key, shown[k]);
                }
            }
        }
        const W: f32 = 280.0;
        let mut open = true;
        let mut changed = None;
        let mut aspect = self.ui.decal.keep_aspect;
        let mut window = egui::Window::new("Decal")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground);
        if std::mem::take(&mut self.ui.decal.raise) {
            window = window.current_pos(self.beside_3d(ctx, vec2(W, 300.0)));
        }
        window.show_dialog(ctx, |ui| {
            let q = qt::p();
            let grey = Color32::from_gray(0xaa);
            let g = ui.fonts_mut(|f| {
                let mut job = egui::text::LayoutJob::simple(HINT.into(), qt::font(ui), grey, W);
                job.sections[0].format.italics = true;
                f.layout_job(job)
            });
            let (r, _) =
                ui.allocate_exact_size(vec2(W, g.size().y + 10.0 + 6.0 * 34.0), Sense::hover());
            let top = g.size().y + 10.0;
            ui.painter().galley(r.min, g, grey);
            let mut rows = Rows::new(Rect::from_min_max(r.min + vec2(0.0, top), r.max), 6.0);
            let id = ui.scope_id().with("decal");
            let u = |min: f64, max: f64, step: f64| Spin {
                suffix: " u",
                ..Spin::new(min, max, step, 0)
            };
            let fields = [
                ("Width:", u(8.0, 16384.0, 16.0)),
                ("Height:", u(8.0, 16384.0, 16.0)),
                ("Depth:", u(4.0, 1024.0, 8.0)),
                (
                    "Rotation:",
                    Spin {
                        suffix: "°",
                        ..Spin::new(-360.0, 360.0, 15.0, 0)
                    },
                ),
                ("Opacity / wetness:", Spin::new(0.0, 1.0, 0.1, 2)),
            ];
            enabled(ui, true, |ui| {
                for (k, (label, s)) in fields.iter().enumerate() {
                    if k == 2 {
                        let c = qt::columns(rows.row(28.0), &[Some(132.0), None], 6.0);
                        qt::check(
                            ui,
                            c[1],
                            id.with("aspect"),
                            &mut aspect,
                            "Keep aspect ratio",
                        )
                        .on_hover_text(ASPECT_TIP);
                    }
                    let c = qt::columns(rows.row(28.0), &[Some(132.0), None], 6.0);
                    qt::label(ui, c[0], label, q.text);
                    let mut v = shown[k];
                    if spin(ui, c[1], id.with(k), &mut v, s, "") {
                        changed = Some((k, v));
                    }
                }
            });
        });
        self.ui.decal.keep_aspect = aspect;
        if let Some((k, v)) = changed {
            self.set_decal(k, v);
        }
        if !open {
            self.set_decal_tool(false);
        }
    }

    // -- the 2D views' handles ------------------------------------------------

    /// `_handle_decal`: the primary selection, when it is a decal that is
    /// not locked.
    fn handle_decal(&self) -> Option<(Handle, Frame)> {
        let Some(ObjectRef::Thing(h)) = self.ed.selection.last() else {
            return None;
        };
        let r = self.ed.world.things.row(*h)?;
        let (pos, props) = self.decal_props(*h)?;
        if &*self.ed.world.things.kind[r] != de::KIND
            || props.get("lock").is_some_and(Value::truthy)
        {
            return None;
        }
        Some((*h, Frame::of(pos, props)?))
    }

    /// `draw_decal_handles`: the face outlined, a handle on each edge this
    /// view can drag.
    pub(super) fn draw_decal_handles(
        &self,
        painter: &egui::Painter,
        view: ViewKind,
        to_s: impl Fn([f64; 2]) -> egui::Pos2,
    ) {
        let Some((_, f)) = self.handle_decal() else {
            return;
        };
        let ring = de::outline(&f, view).map(&to_s).to_vec();
        painter.add(egui::Shape::closed_line(
            ring,
            Stroke::new(1.5, Color32::from_rgb(0xF0, 0x80, 0x00)),
        ));
        for (_, at) in de::handles(&f, view) {
            painter.rect_filled(
                Rect::from_center_size(to_s(at), vec2(8.0, 8.0)),
                0.0,
                Color32::WHITE,
            );
        }
    }

    /// `_begin_decal_resize`: whether a press at `at` takes a handle.
    pub(crate) fn begin_decal_resize(&mut self, idx: usize, at: [f64; 2], zoom: f64) -> bool {
        let Some((decal, f)) = self.handle_decal() else {
            return false;
        };
        let Some(edge) = de::handle_at(&f, ViewKind::ALL[idx], at, 10.0 / zoom.max(1e-9)) else {
            return false;
        };
        self.ui.decal.resize = Some(Resize {
            view: idx,
            decal,
            edge,
            run: Run::fresh(),
        });
        true
    }

    /// `_update_decal_resize`, and its end once the button is up: whether
    /// view `idx` has an edge in hand.
    pub(crate) fn decal_resize(&mut self, idx: usize, at: Option<[f64; 2]>, down: bool) -> bool {
        let Some((decal, edge, run)) = self
            .ui
            .decal
            .resize
            .as_ref()
            .filter(|r| r.view == idx)
            .map(|r| (r.decal, r.edge, r.run))
        else {
            return false;
        };
        if !down {
            self.ui.decal.resize = None;
            return true;
        }
        let Some(at) = at else { return true };
        let grid = Some(self.ed.grid.size as f64).filter(|_| self.ed.grid.snap);
        let aspect = self.ui.decal.keep_aspect;
        let Some((pos, props)) = self.decal_props(decal) else {
            return true;
        };
        let got = Frame::of(pos, props)
            .and_then(|f| de::resize(&f, edge, at, ViewKind::ALL[idx], grid, aspect));
        let Some((to, w, h)) = got else { return true };
        let same = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let (old_w, old_h) = (
            de::number(props, "width", 0.0),
            de::number(props, "height", 0.0),
        );
        if (to - pos).length() < 1e-6 && same(w, old_w) && same(h, old_h) {
            return true;
        }
        let mut props = props.clone();
        props.insert("width", Value::Float(w));
        props.insert("height", Value::Float(h));
        self.edit_now(Command::Burst {
            run,
            label: "Resize decal".into(),
            commands: vec![
                turned(decal, props, "Resize decal"),
                Command::SetThingPos {
                    thing: decal,
                    pos: vec3(to),
                },
            ],
        });
        true
    }
}

fn turned(thing: Handle, props: Map, label: &str) -> Command {
    Command::SetThingProps {
        thing,
        label: label.into(),
        props,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model behind what the ray has met is not looked at, and that never
    /// changes the surface found.
    #[test]
    fn the_surface_is_the_nearest_of_every_brush_and_model() {
        let root = fio_sim::assets::default_project_root();
        let ed = fio_editor::Editor::open(
            &root.join("maps/Office_1970s.json"),
            fio_editor::default_registry(Some(&root)),
            fio_entities::EntityContext::deterministic(),
        )
        .unwrap();
        let dir = std::env::temp_dir().join(format!("fio-surface-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = crate::headless_app(ed, dir.clone());
        a.root = root;
        // From beside the props, at them and past them.
        let t = &a.ed.world.things;
        let props: Vec<DVec3> = (0..t.len())
            .filter(|&r| &*t.kind[r] == "prop")
            .map(|r| t.pos[r])
            .collect();
        let (mut models, mut brushes) = (0, 0);
        for i in 0..60 {
            let at = props[i * 97 % props.len()];
            let k = i as f64;
            let o = at + DVec3::new(40.0 + k * 3.0, 30.0, k * 5.0 - 150.0);
            let d = (at + DVec3::new(0.0, 4.0, 0.0) - o) * [0.01, 1.0][i % 2];
            let brush = de::brush_surface(&a.ed.world, o, d, |_| false);
            let model = a.model_surface(o, d, f64::INFINITY);
            let want = match (brush, model) {
                (Some(b), Some(m)) if m.0 < b.0 => Some(m),
                (b, m) => b.or(m),
            };
            models += usize::from(want.is_some() && want == model);
            brushes += usize::from(want.is_some() && want == brush);
            let want = want.map(|(t, n)| (o + d * t, if n.dot(d) > 0.0 { -n } else { n }));
            assert_eq!(a.surface_at(o, d), want, "{i}");
        }
        assert!(models > 5 && brushes > 5, "{models} {brushes}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

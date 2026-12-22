//! What the 2D views show of the brushes and terrains over their image:
//! the outlines of the ground, the brushes' descriptions, the ways a
//! gravity volume pulls and a dolly walk runs, a trigger's runtime box.
//! (The entities, the portals and the lines are the GPU's: `view_marks`.)
//!
//! All of it is laid out once and kept until the scene or the view changes:
//! an idle frame, or the mouse moving, only adds the kept shapes again.
//! What is off the view is left out.

use std::hash::{Hash, Hasher};

use egui::{vec2, Color32, Rect, Shape, Stroke};
use fio_app::type_labels::DirMark;
use fio_editor::{pick, ViewKind};
use fio_json::{Map, Value};
use fio_world::ObjectRef;

use crate::sheet2d::{rgb, Pen, Sheet};
use crate::App;

/// A 2D view's kept shapes.
#[derive(Default)]
struct Layer {
    key: Option<(u64, u64)>,
    made: Option<std::time::Instant>,
    shapes: Vec<Shape>,
}

#[derive(Default)]
pub(crate) struct ThingViews {
    layers: [Layer; 3],
    /// The models and icons `Editor::shapes` was told of.
    shapes_seen: Option<(u64, usize)>,
    /// What the 3D view's lines were made from.
    pub links3d: Option<(u64, bool)>,
}

/// A light's `colour`, 0-255 or (all at most 1) 0-1.
pub(crate) fn colour(p: &Map, d: [u8; 3]) -> [u8; 3] {
    match p.get("colour").and_then(Value::as_array) {
        Some(a) if a.len() >= 3 => {
            let c = [0, 1, 2].map(|i| a[i].as_f64().unwrap_or(255.0));
            let k = if c.iter().any(|v| *v > 1.0) { 1.0 } else { 255.0 };
            c.map(|v| (v * k).clamp(0.0, 255.0) as u8)
        }
        _ => d,
    }
}

impl App {
    /// The editor's hit tests know the models and icons decoded.
    pub(crate) fn sync_shapes(&mut self) {
        let Some(cache) = self.scene.models.as_ref().map(|m| &m.cache) else { return };
        let icons = &self.scene.marks.icons;
        let seen = Some((cache.version, icons.len()));
        // Another editor (a map opened) starts without any.
        let told = &self.ed.shapes;
        let fresh = told.icons.is_empty() && !icons.is_empty() || told.models.is_empty() && cache.wires.iter().any(Option::is_some);
        if self.ui.things2d.shapes_seen != seen || fresh {
            self.ui.things2d.shapes_seen = seen;
            self.ed.shapes.icons.clone_from(icons);
            self.ed.shapes.models = cache.paths().filter_map(|(p, w)| Some((p.into(), Some(w?.shape.clone())))).collect();
        }
    }

    /// The kept shapes of 2D view `idx`, laid out again if anything they go
    /// by changed.
    pub(crate) fn things_2d(&mut self, ui: &egui::Ui, painter: &egui::Painter, idx: usize, rect: Rect, family: egui::FontFamily) {
        let ctx = ui.ctx();
        let v = self.ui.views[idx];
        let hash = |parts: &dyn Fn(&mut std::collections::hash_map::DefaultHasher)| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            parts(&mut h);
            h.finish()
        };
        let scene = &self.scene;
        let seen = (
            hash(&|h| {
                let bits = [v.center[0], v.center[1], v.zoom].map(f64::to_bits);
                (bits, [rect.min.x, rect.min.y, rect.max.x, rect.max.y].map(f32::to_bits), ctx.pixels_per_point().to_bits()).hash(h)
            }),
            hash(&|h| {
                let ground = scene.terrain.ground.source().map(|g| std::sync::Arc::as_ptr(&g.set) as usize);
                (scene.generation, scene.filtered_version, ground, scene.terrain.builds, scene.terrain.hidden).hash(h);
                (self.ui.terrain.selected, self.ui.terrain.active).hash(h)
            }),
        );
        let layer = &self.ui.things2d.layers[idx];
        let mut stale = layer.key != Some(seen);
        if stale && self.owner.away() {
            // Play's ticks have the World: ten times a second is often
            // enough to wait for it, unless the view itself moved.
            let moved = layer.key.is_none_or(|k| k.0 != seen.0);
            if moved || layer.made.is_none_or(|t| t.elapsed().as_secs_f64() >= 0.1) {
                self.sim_home();
            } else {
                stale = false;
            }
        }
        if stale {
            fio_prof::scope!("2d things");
            let mut s = Sheet { ctx, v, rect, out: Vec::new() };
            self.terrains_2d(&mut s);
            crate::ui::type_labels_2d(&mut s, self.scene.labels_2d().0, idx, family);
            self.brush_marks(&mut s, idx);
            self.ui.things2d.layers[idx] = Layer { key: Some(seen), made: Some(std::time::Instant::now()), shapes: s.out };
        }
        painter.extend(self.ui.things2d.layers[idx].shapes.iter().cloned());
    }

    /// The brushes' direction arrows and runtime boxes.
    fn brush_marks(&mut self, s: &mut Sheet<'_>, idx: usize) {
        let (a1, a2) = ViewKind::ALL[idx].axes();
        let selected_aabb: Vec<Rect> = self
            .ed
            .selection
            .iter()
            .filter_map(|o| match o {
                ObjectRef::Brush(h) => self.ed.world.brushes.record(*h),
                ObjectRef::Thing(_) => None,
            })
            .filter(|r| r.get("is_trigger").is_some_and(Value::truthy) && r.get("show_aabb_bounds").is_some_and(Value::truthy))
            .map(|r| {
                let (lo, hi) = pick::brush_bounds(r);
                s.box_at([lo[a1], lo[a2]], [hi[a1], hi[a2]])
            })
            .collect();
        for l in self.scene.labels_2d().0 {
            if l.marks.is_empty() {
                continue;
            }
            let r = s.box_at([l.lo[a1], l.lo[a2]].map(f64::from), [l.hi[a1], l.hi[a2]].map(f64::from));
            if !r.intersects(s.rect) {
                continue;
            }
            for m in &l.marks {
                let [cr, cg, cb, ca] = m.colour;
                direction_mark(s, r, m.views[idx], Color32::from_rgba_unmultiplied(cr, cg, cb, ca));
            }
        }
        for r in selected_aabb {
            s.frame(r, Pen::Dash(1.0), rgb([255, 140, 0]));
        }
    }
}

/// Where an object is.
pub(crate) fn place(w: &fio_world::World, o: ObjectRef) -> Option<[f64; 3]> {
    match o {
        ObjectRef::Brush(h) => w.brushes.row(h).map(|r| w.brushes.pos[r].into()),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.pos[r].into()),
    }
}

/// `draw_resize_handles`: a box's eight.
pub(crate) fn resize_handles(s: &mut Sheet<'_>, lo: [f64; 2], hi: [f64; 2], size: f32, fill: Color32, pen: Color32, round: bool) {
    for i in 0..8 {
        let at = s.at(fio_editor::handles::handle_point(fio_editor::handles::handle_sides(i, s.v.kind.y_up()), lo, hi));
        if round {
            s.disc(at, size / 2.0, fill, Stroke::new(1.0, pen));
        } else {
            s.square(at, size, fill, Stroke::new(1.0, pen));
        }
    }
}

/// `_draw_direction_marks`: two arrows across a brush, or crosses or dots
/// for a way through the view.
fn direction_mark(s: &mut Sheet<'_>, r: Rect, mark: DirMark, c: Color32) {
    let (w, h) = (r.width(), r.height());
    let least = w.min(h);
    if least < 12.0 {
        return;
    }
    let o = r.center();
    match mark {
        DirMark::Arrow([dx, dy]) => {
            let d = vec2(dx, dy);
            let across = vec2(-dy, dx);
            let len = (least * 0.35).clamp(8.0, 48.0);
            let spread = across.x.abs() * w * 0.25 + across.y.abs() * h * 0.25;
            for side in [-1.0, 1.0] {
                let m = o + across * spread * side;
                let tip = m + d * len / 2.0;
                s.line(m - d * len / 2.0, tip, Pen::Solid(2.0), c);
                let n = (len * 0.4).min(10.0);
                s.out.push(Shape::convex_polygon(vec![tip, tip - d * n + across * n * 0.5, tip - d * n - across * n * 0.5], c, Stroke::new(1.0, c)));
            }
        }
        _ => {
            let radius = (least * 0.12).clamp(4.0, 12.0);
            for side in [-1.0, 1.0] {
                let m = o + if w >= h { vec2(w * 0.25 * side, 0.0) } else { vec2(0.0, h * 0.25 * side) };
                s.disc(m, radius, Color32::TRANSPARENT, Stroke::new(2.0, c));
                if mark == DirMark::Dot {
                    s.disc(m, radius * 0.3, c, Stroke::NONE);
                } else {
                    let q = radius * 0.7;
                    s.line(m - vec2(q, q), m + vec2(q, q), Pen::Solid(2.0), c);
                    s.line(m - vec2(q, -q), m + vec2(q, -q), Pen::Solid(2.0), c);
                }
            }
        }
    }
}

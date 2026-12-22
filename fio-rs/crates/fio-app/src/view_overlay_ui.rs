//! What the 2D views draw over their pictures for the user rather than of
//! the map (`View2D.paintEvent`): the 3D view's camera, which way gravity
//! volumes pull and dolly zooms run, the links' words, the cordon, and what
//! the marquee will catch.

use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, StrokeKind};
use fio_app::type_labels::{DirectionMark, SeenAs};
use fio_app::view2d::View2D;
use fio_app::view_marks::{word, ViewMarks};
use fio_editor::pick::brush_bounds;
use fio_world::{ObjectRef, World};

use crate::gfx::Camera;

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// A 2D view being painted.
pub(crate) struct Over<'a> {
    pub painter: &'a egui::Painter,
    pub view: &'a View2D,
    pub centre: [f64; 2],
    pub rect: Rect,
    pub family: &'a egui::FontFamily,
}

impl Over<'_> {
    fn at(&self, w: [f64; 2]) -> Pos2 {
        let s = self.view.to_screen(self.centre, w);
        pos2(s[0] as f32, s[1] as f32)
    }

    fn on_axes(&self, p: [f64; 3]) -> [f64; 2] {
        let (a1, a2) = self.view.kind.axes();
        [p[a1], p[a2]]
    }

    fn font(&self, points: f32) -> FontId {
        FontId::new(points * 4.0 / 3.0, self.family.clone())
    }

    /// Text by its baseline, as Qt places it.
    fn text(&self, at: Pos2, points: f32, colour: Color32, text: &str) {
        self.painter.text(at + vec2(0.0, points / 3.0), Align2::LEFT_BOTTOM, text, self.font(points), colour);
    }

    fn dashed_rect(&self, r: Rect, stroke: Stroke) {
        let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        for side in corners.windows(2) {
            // Only what is in view: a box far bigger than it has no end of
            // dashes.
            if let Some([a, b]) = clipped([side[0], side[1]], self.rect.expand(8.0)) {
                self.painter.extend(Shape::dashed_line(&[a, b], stroke, 4.0 * stroke.width, 2.0 * stroke.width));
            }
        }
    }

    /// The terrains' names (`_draw_terrain`), each at the corner of what
    /// shows of it.
    pub fn terrain_names(&self, labels: &[([[f64; 2]; 2], &'static str)]) {
        for ([near, far], text) in labels {
            let r = Rect::from_two_pos(self.at(*near), self.at(*far)).intersect(self.rect);
            if r.is_positive() {
                let in_ = (10.0 * self.view.zoom) as f32;
                // Clear of the view's own name in that corner.
                let below = (self.rect.min.y + 40.0 - r.min.y - in_).max(0.0);
                self.text(r.min + vec2(in_, in_ + below), 9.0, rgba(139, 90, 43, 180), text);
            }
        }
    }

    /// `draw_camera`: where the 3D view's camera is, and the wedge it sees.
    /// The wedge lies the way the camera looks in this view (Python's front
    /// and side views turned it by the yaw and pitch alone).
    pub fn camera(&self, cam: &Camera) {
        let p = self.on_axes(cam.pos.map(f64::from));
        let s = self.at(p);
        if !self.rect.expand(100.0).contains(s) {
            return;
        }
        let d = self.on_axes(cam.forward().map(f64::from));
        if d[0].hypot(d[1]) > 0.05 {
            let angle = d[1].atan2(d[0]);
            let half = (cam.fov_y as f64).to_radians() / 2.0;
            let ends = [angle - half, angle + half].map(|a| self.at([p[0] + 200.0 * a.cos(), p[1] + 200.0 * a.sin()]));
            self.painter.add(Shape::convex_polygon(vec![s, ends[0], ends[1]], rgba(255, 255, 255, 25), Stroke::NONE));
        }
        self.painter.circle(s, 8.0, rgba(0, 0, 0, 150), Stroke::new(2.0, Color32::WHITE));
    }

    /// `_draw_direction_marks`: two arrows across a brush's box on screen,
    /// or two dots (towards the viewer) or crosses (away).
    pub fn directions(&self, labels: &[fio_app::scene::Label2D]) {
        let idx = self.view.kind as usize;
        for l in labels.iter().filter(|l| !l.directions.is_empty()) {
            let mut r = Rect::NOTHING;
            for p in &l.hulls[idx] {
                r.extend_with(self.at([p[0] as f64, p[1] as f64]));
            }
            if r.is_positive() && r.intersects(self.rect) {
                for d in &l.directions {
                    self.direction(d, d.seen[idx], r);
                }
            }
        }
    }

    fn direction(&self, d: &DirectionMark, seen: SeenAs, r: Rect) {
        let (w, h) = (r.width(), r.height());
        if w.min(h) < 12.0 {
            return;
        }
        let c = rgba(d.colour[0], d.colour[1], d.colour[2], d.colour[3]);
        let pen = Stroke::new(2.0, c);
        let mid = r.center();
        if let SeenAs::Arrow(dx, dy) = seen {
            let along = vec2(dx as f32, dy as f32);
            let across = vec2(-along.y, along.x);
            let length = (w.min(h) * 0.35).clamp(8.0, 48.0);
            let spread = across.x.abs() * w * 0.25 + across.y.abs() * h * 0.25;
            for side in [-1.0, 1.0] {
                let o = mid + across * spread * side;
                let tip = o + along * length / 2.0;
                self.painter.line_segment([o - along * length / 2.0, tip], pen);
                let head = (length * 0.4).min(10.0);
                let back = tip - along * head;
                self.painter.add(Shape::convex_polygon(vec![tip, back + across * head * 0.5, back - across * head * 0.5], c, Stroke::NONE));
            }
            return;
        }
        let radius = (w.min(h) * 0.12).clamp(4.0, 12.0);
        for side in [-0.25, 0.25] {
            let o = mid + if w >= h { vec2(w * side, 0.0) } else { vec2(0.0, h * side) };
            self.painter.circle_stroke(o, radius, pen);
            if seen == SeenAs::Dot {
                self.painter.circle_filled(o, radius * 0.3, c);
            } else {
                let k = radius * 0.7;
                self.painter.line_segment([o - vec2(k, k), o + vec2(k, k)], pen);
                self.painter.line_segment([o - vec2(k, -k), o + vec2(k, -k)], pen);
            }
        }
    }

    /// The links' words at their middles ("next", "nav", "teleport").
    pub fn link_words(&self, marks: &ViewMarks) {
        let near = Rect::from_min_max(self.rect.min - vec2(80.0, 16.0), self.rect.max + vec2(0.0, 16.0));
        for (a, b, kind) in &marks.drawn {
            let Some((text, c)) = word(*kind) else { continue };
            let mid = self.at(self.on_axes(std::array::from_fn(|i| ((a[i] + b[i]) / 2.0) as f64)));
            if near.contains(mid) {
                self.text(mid + vec2(4.0, -4.0), 7.0, rgba(c[0], c[1], c[2], c[3]), text);
            }
        }
    }

    /// `_draw_cordon`: the cordon's box while it is on.
    pub fn cordon(&self, (lo, hi): ([f64; 3], [f64; 3])) {
        let r = Rect::from_two_pos(self.at(self.on_axes(lo)), self.at(self.on_axes(hi)));
        let c = rgba(240, 128, 0, 255);
        self.dashed_rect(r, Stroke::new(2.0, c));
        self.text(r.min + vec2(4.0, 14.0), 9.0, c, "Cordon");
    }

    /// `draw_aabb_bounds`: a selected trigger's collision box, asked for by
    /// its Show AABB bounds.
    pub fn trigger_boxes(&self, world: &World, selection: &[ObjectRef]) {
        for o in selection {
            let ObjectRef::Brush(h) = o else { continue };
            let Some(rec) = world.brushes.record(*h) else { continue };
            if ["is_trigger", "show_aabb_bounds"].iter().all(|k| rec.get(k).is_some_and(fio_json::Value::truthy)) {
                let (lo, hi) = brush_bounds(rec);
                let r = Rect::from_two_pos(self.at(self.on_axes(lo)), self.at(self.on_axes(hi)));
                self.dashed_rect(r, Stroke::new(1.0, rgba(255, 140, 0, 255)));
            }
        }
    }

    /// Brushes just pasted or cloned, in hot pink over any other look
    /// (`View2D.draw_brushes`, 'flash'); entities do not flash.
    pub fn flash(&self, world: &World, copies: &[ObjectRef], selection: &[ObjectRef]) {
        let (a1, a2) = self.view.kind.axes();
        let chosen: std::collections::HashSet<&ObjectRef> = selection.iter().collect();
        for o in copies {
            let ObjectRef::Brush(h) = o else { continue };
            let Some(rec) = world.brushes.record(*h).filter(|r| !r.get("hidden").is_some_and(fio_json::Value::truthy)) else { continue };
            let (lo, hi) = brush_bounds(rec);
            let r = Rect::from_two_pos(self.at(self.on_axes(lo)), self.at(self.on_axes(hi)));
            if !r.intersects(self.rect) {
                continue;
            }
            let pen = Stroke::new(if chosen.contains(o) { 2.0 } else { 1.0 }, rgba(255, 105, 180, 255));
            if fio_geometry::brush::is_curve(rec) {
                if let Some(w) = fio_geometry::patch_mesh::wire_grid(rec) {
                    fio_app::curve_mesh::wire(&w, a1, a2, |a, b| {
                        let at = |p: [f32; 2]| self.at([p[0] as f64, p[1] as f64]);
                        self.painter.line_segment([at(a), at(b)], pen);
                    });
                }
                continue;
            }
            let shape = fio_geometry::brush::brush_has_geometry(rec)
                .then(|| fio_geometry::brush::get_shape(rec, &fio_geometry::brush::Solve))
                .flatten()
                .filter(|s| s.is_valid());
            let hull = match &shape {
                Some(s) => s.silhouette(a1, a2).into_iter().map(|(x, y)| self.at([x, y])).collect(),
                None => vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()],
            };
            self.painter.add(Shape::convex_polygon(hull, rgba(255, 105, 180, 60), pen));
        }
    }

    /// `draw_marquee`: the box being drawn, over the objects it will catch.
    pub fn marquee(&self, world: &World, hits: &[ObjectRef], from: [f64; 2], to: [f64; 2]) {
        for o in hits {
            let (lo, hi) = match o {
                ObjectRef::Brush(h) => {
                    let Some(rec) = world.brushes.record(*h) else { continue };
                    let (lo, hi) = brush_bounds(rec);
                    (self.on_axes(lo), self.on_axes(hi))
                }
                ObjectRef::Thing(_) => {
                    let Some(p) = fio_app::view_links::position(world, *o) else { continue };
                    (self.on_axes(p), self.on_axes(p))
                }
            };
            let mut r = Rect::from_two_pos(self.at(lo), self.at(hi));
            if r.width() < 6.0 && r.height() < 6.0 {
                r = r.expand(7.0);
            }
            if r.intersects(self.rect) {
                self.painter.rect_stroke(r, 0.0, Stroke::new(2.0, rgba(0, 220, 255, 255)), StrokeKind::Middle);
            }
        }
        let r = Rect::from_two_pos(self.at(from), self.at(to));
        self.painter.rect_filled(r, 0.0, rgba(0, 180, 255, 30));
        self.dashed_rect(r, Stroke::new(1.0, rgba(0, 200, 255, 255)));
    }
}

/// The part of an upright or level line inside `r`.
fn clipped([a, b]: [Pos2; 2], r: Rect) -> Option<[Pos2; 2]> {
    if a.x == b.x {
        r.x_range().contains(a.x).then(|| [pos2(a.x, a.y.clamp(r.min.y, r.max.y)), pos2(b.x, b.y.clamp(r.min.y, r.max.y))])
    } else {
        r.y_range().contains(a.y).then(|| [pos2(a.x.clamp(r.min.x, r.max.x), a.y), pos2(b.x.clamp(r.min.x, r.max.x), b.y)])
    }
}

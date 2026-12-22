//! Shapes over a 2D view, in its world coordinates, as Qt's pens draw them
//! in `view_2d.py`. Lines are cut to the view first: a dashed line a
//! million units long is a screenful of dashes, not all of them.

use egui::{pos2, vec2, Color32, FontFamily, FontId, Pos2, Rect, Shape, Stroke, StrokeKind};
use fio_app::view2d::View2D;

/// How a pen draws a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pen {
    Solid(f32),
    Dash(f32),
    Dot(f32),
}

pub(crate) struct Sheet<'a> {
    pub ctx: &'a egui::Context,
    pub v: View2D,
    pub rect: Rect,
    pub out: Vec<Shape>,
}

pub(crate) fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub(crate) fn rgba(c: [u8; 3], a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], a)
}

/// `QColor.lighter(150)`.
pub(crate) fn lighter(c: [u8; 3]) -> [u8; 3] {
    c.map(|v| (v as f32 * 1.5).min(255.0) as u8)
}

/// The part of `a`-`b` within `r` (Liang and Barsky), if any.
pub(crate) fn cut(a: Pos2, b: Pos2, r: Rect) -> Option<[Pos2; 2]> {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (p, q) in [(-d.x, a.x - r.min.x), (d.x, r.max.x - a.x), (-d.y, a.y - r.min.y), (d.y, r.max.y - a.y)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    (t0 <= t1).then(|| [a + d * t0, a + d * t1])
}

/// `a`-`b` cut to `r`, with `pen`.
pub(crate) fn line(out: &mut Vec<Shape>, r: Rect, a: Pos2, b: Pos2, pen: Pen, c: Color32) {
    let Some([a, b]) = cut(a, b, r.expand(8.0)) else { return };
    match pen {
        Pen::Solid(w) => out.push(Shape::line_segment([a, b], Stroke::new(w, c))),
        Pen::Dash(w) => out.extend(Shape::dashed_line(&[a, b], Stroke::new(w, c), 4.0 * w, 2.0 * w)),
        Pen::Dot(w) => out.extend(Shape::dashed_line(&[a, b], Stroke::new(w, c), w, 2.0 * w)),
    }
}

/// The filled head of an arrow at `tip`, along `d`; its sides `half` to
/// either side of the shaft (radians).
pub(crate) fn head(out: &mut Vec<Shape>, tip: Pos2, d: egui::Vec2, size: f32, c: Color32) {
    if d.length_sq() < 1e-6 {
        return;
    }
    let a = d.angle();
    let side = |s: f32| tip - egui::Vec2::angled(a + s * std::f32::consts::FRAC_PI_6) * size;
    out.push(Shape::convex_polygon(vec![tip, side(-1.0), side(1.0)], c, Stroke::NONE));
}

/// Text with its baseline's left end at `at` (`QPainter.drawText`), in Qt
/// points.
pub(crate) fn text(ctx: &egui::Context, out: &mut Vec<Shape>, at: Pos2, s: &str, points: f32, bold: bool, c: Color32) -> Rect {
    let family = if bold { FontFamily::Name("bold".into()) } else { FontFamily::Proportional };
    let g = ctx.fonts_mut(|f| f.layout_no_wrap(s.to_string(), FontId::new(points * 4.0 / 3.0, family), c));
    let r = Rect::from_min_size(at - vec2(0.0, g.size().y * 0.8), g.size());
    out.push(Shape::galley(r.min, g, c));
    r
}

impl Sheet<'_> {
    pub fn at(&self, w: [f64; 2]) -> Pos2 {
        let c = self.rect.center();
        let s = self.v.to_screen([c.x as f64, c.y as f64], w);
        // Far off, still a number a mesh can hold.
        pos2(s[0].clamp(-1e7, 1e7) as f32, s[1].clamp(-1e7, 1e7) as f32)
    }

    pub fn box_at(&self, lo: [f64; 2], hi: [f64; 2]) -> Rect {
        Rect::from_two_pos(self.at(lo), self.at(hi))
    }

    pub fn line(&mut self, a: Pos2, b: Pos2, pen: Pen, c: Color32) {
        line(&mut self.out, self.rect, a, b, pen, c);
    }

    pub fn frame(&mut self, r: Rect, pen: Pen, c: Color32) {
        if !r.intersects(self.rect.expand(8.0)) {
            return;
        }
        let q = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
        for i in 0..4 {
            self.line(q[i], q[(i + 1) % 4], pen, c);
        }
    }

    pub fn fill(&mut self, r: Rect, c: Color32) {
        let r = r.intersect(self.rect.expand(8.0));
        if r.is_positive() {
            self.out.push(Shape::rect_filled(r, 0.0, c));
        }
    }

    /// A handle: a square of side `size`.
    pub fn square(&mut self, at: Pos2, size: f32, fill: Color32, pen: Stroke) {
        if self.rect.expand(size).contains(at) {
            let r = Rect::from_center_size(at, vec2(size, size));
            self.out.push(Shape::rect_filled(r, 0.0, fill));
            if pen.width > 0.0 {
                self.out.push(Shape::rect_stroke(r, 0.0, pen, StrokeKind::Middle));
            }
        }
    }

    pub fn disc(&mut self, at: Pos2, r: f32, fill: Color32, pen: Stroke) {
        if self.rect.expand(r).contains(at) {
            self.out.push(Shape::Circle(egui::epaint::CircleShape { center: at, radius: r, fill, stroke: pen }));
        }
    }

    /// A world radius: its fill and a pen, perhaps dashed.
    pub fn ring(&mut self, at: Pos2, r: f32, fill: Color32, pen: Pen, c: Color32) {
        if !r.is_finite() || r <= 0.0 || !Rect::from_center_size(at, vec2(2.0, 2.0) * r).intersects(self.rect) {
            return;
        }
        if r < 4096.0 {
            self.out.push(Shape::circle_filled(at, r, fill));
        }
        let n = (r * 0.5).clamp(24.0, 256.0) as usize;
        let p = |i: usize| at + egui::Vec2::angled(i as f32 / n as f32 * std::f32::consts::TAU) * r;
        match pen {
            Pen::Solid(w) if r < 4096.0 => self.out.push(Shape::circle_stroke(at, r, Stroke::new(w, c))),
            // One run of dashes round the circle, where it is on screen.
            Pen::Dash(w) if r < 4096.0 => {
                let pts: Vec<Pos2> = (0..=n).map(p).collect();
                self.out.extend(Shape::dashed_line(&pts, Stroke::new(w, c), 4.0, 3.0));
            }
            _ => (0..n).for_each(|i| self.line(p(i), p(i + 1), pen, c)),
        }
    }

    pub fn arrow(&mut self, a: Pos2, b: Pos2, pen: Pen, c: Color32, size: f32) {
        self.line(a, b, pen, c);
        if self.rect.expand(size).contains(b) {
            head(&mut self.out, b, b - a, size, c);
        }
    }

    pub fn text(&mut self, at: Pos2, s: &str, points: f32, bold: bool, c: Color32) {
        if !s.is_empty() && self.rect.expand2(vec2(600.0, 40.0)).contains(at) {
            text(self.ctx, &mut self.out, at, s, points, bold, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_cut_to_the_view() {
        let r = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 50.0));
        assert_eq!(cut(pos2(-1e6, 25.0), pos2(1e6, 25.0), r), Some([pos2(0.0, 25.0), pos2(100.0, 25.0)]));
        assert_eq!(cut(pos2(10.0, -10.0), pos2(20.0, -1.0), r), None);
        assert_eq!(cut(pos2(10.0, 10.0), pos2(20.0, 20.0), r), Some([pos2(10.0, 10.0), pos2(20.0, 20.0)]));
        let mut out = Vec::new();
        line(&mut out, r, pos2(-1e7, 25.0), pos2(1e7, 25.0), Pen::Dash(1.0), Color32::WHITE);
        assert!(out.len() < 40, "{} dashes", out.len());
    }
}

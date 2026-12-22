//! The toolbar icons drawn rather than decoded, on the 28-unit square of
//! the pictures beside them: white and Fio orange on black.

use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke};

const WHITE: Color32 = Color32::WHITE;
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);
const GREY: Color32 = Color32::from_rgb(0x9A, 0xA2, 0xB0);

/// A picture `size` wide about `centre`.
pub(crate) struct Pen<'a> {
    p: &'a Painter,
    min: Pos2,
    k: f32,
}

impl<'a> Pen<'a> {
    pub(crate) fn new(p: &'a Painter, centre: Pos2, size: f32) -> Pen<'a> {
        let min = centre - vec2(size, size) * 0.5;
        p.rect_filled(Rect::from_min_size(min, vec2(size, size)), 0.0, Color32::BLACK);
        Pen { p, min, k: size / 28.0 }
    }

    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.min + vec2(x, y) * self.k
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32, c: Color32) {
        self.p.rect_filled(Rect::from_min_max(self.at(x, y), self.at(x + w, y + h)), 0.0, c);
    }

    fn line(&self, points: &[(f32, f32)], w: f32, c: Color32) {
        let points = points.iter().map(|p| self.at(p.0, p.1)).collect();
        self.p.add(Shape::line(points, Stroke::new(w * self.k, c)));
    }

    fn fill(&self, points: &[(f32, f32)], c: Color32) {
        let points = points.iter().map(|p| self.at(p.0, p.1)).collect();
        self.p.add(Shape::convex_polygon(points, c, Stroke::NONE));
    }

    fn arc(&self, centre: (f32, f32), r: f32, from: f32, to: f32, w: f32) {
        let points: Vec<_> = (0..=24)
            .map(|i| {
                let a = egui::lerp(from..=to, i as f32 / 24.0).to_radians();
                (centre.0 + r * a.cos(), centre.1 + r * a.sin())
            })
            .collect();
        self.line(&points, w, WHITE);
    }
}

/// A magnet over the grid's points.
pub(crate) fn snap(g: &Pen) {
    for x in [4.0, 11.0, 18.0, 25.0] {
        for y in [4.0, 25.0] {
            g.rect(x - 1.2, y - 1.2, 2.4, 2.4, GREY);
        }
    }
    g.arc((14.0, 14.0), 6.0, 180.0, 0.0, 4.4);
    for x in [8.0, 20.0] {
        g.rect(x - 2.2, 9.0, 4.4, 5.2, WHITE);
        g.rect(x - 2.2, 6.6, 4.4, 3.6, ORANGE);
    }
}

/// "90" in an arrow going round.
pub(crate) fn quarter(g: &Pen) {
    g.arc((14.0, 14.4), 9.6, 20.0, 322.0, 2.4);
    g.fill(&[(25.6, 5.0), (25.6, 13.0), (17.8, 12.0)], WHITE);
    g.p.text(g.at(13.6, 14.6), Align2::CENTER_CENTER, "90", FontId::proportional(10.0 * g.k), WHITE);
}

/// An arrow down onto the floor.
pub(crate) fn drop(g: &Pen) {
    g.rect(11.5, 2.5, 5.0, 10.0, WHITE);
    g.fill(&[(6.0, 11.5), (22.0, 11.5), (14.0, 20.5)], WHITE);
    g.rect(3.0, 23.0, 22.0, 3.0, ORANGE);
}

/// One thing in a frame.
pub(crate) fn isolate(g: &Pen) {
    for (x, y, dx, dy) in [(3.0, 3.0, 1.0, 1.0), (25.0, 3.0, -1.0, 1.0), (25.0, 25.0, -1.0, -1.0), (3.0, 25.0, 1.0, -1.0)] {
        g.line(&[(x, y + 6.0 * dy), (x, y), (x + 6.0 * dx, y)], 2.4, WHITE);
    }
    g.rect(8.5, 8.5, 11.0, 11.0, ORANGE);
}

/// A plus, to Subtract's minus.
pub(crate) fn merge(g: &Pen) {
    g.p.circle_filled(g.at(14.0, 14.0), 11.4 * g.k, WHITE);
    g.rect(7.0, 12.3, 14.0, 3.4, Color32::BLACK);
    g.rect(12.3, 7.0, 3.4, 14.0, Color32::BLACK);
}

/// A white die, its corners rounded: five above, four and one at its sides
/// (the owner's picture, here a tenth of its size).
pub(crate) fn die(g: &Pen) {
    const OUTLINE: [(f32, f32); 6] = [(14.6, 0.7), (25.6, 8.0), (25.4, 20.2), (12.4, 27.6), (2.4, 18.0), (2.4, 7.6)];
    const ROUND: f32 = 0.2;
    let mix = |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    let n = OUTLINE.len();
    let mut ring = Vec::new();
    for i in 0..n {
        let c = OUTLINE[i];
        let (from, to) = (mix(c, OUTLINE[(i + n - 1) % n], ROUND), mix(c, OUTLINE[(i + 1) % n], ROUND));
        ring.extend((0..=5).map(|k| {
            let t = k as f32 / 5.0;
            mix(mix(from, c, t), mix(c, to, t), t)
        }));
    }
    g.fill(&ring, WHITE);
    for end in [(3.6, 8.6), (24.2, 10.4), (12.2, 26.8)] {
        g.line(&[(12.4, 16.2), end], 1.3, Color32::BLACK);
    }
    // A pip `rx` by `ry`, leaning by `tilt` degrees.
    let pip = |x: f32, y: f32, rx: f32, ry: f32, tilt: f32| {
        let (s, c) = tilt.to_radians().sin_cos();
        let ring: Vec<_> = (0..16)
            .map(|i| {
                let (v, u) = (i as f32 / 16.0 * std::f32::consts::TAU).sin_cos();
                (x + u * rx * c - v * ry * s, y + u * rx * s + v * ry * c)
            })
            .collect();
        g.fill(&ring, Color32::BLACK);
    };
    for (x, y) in [(14.8, 3.6), (7.9, 7.2), (14.1, 8.3), (20.6, 8.8), (13.3, 12.8)] {
        pip(x, y, 1.8, 1.25, 0.0);
    }
    for (x, y) in [(4.6, 12.2), (4.7, 18.0), (9.7, 17.2), (9.8, 23.2)] {
        pip(x, y, 1.05, 1.7, -28.0);
    }
    pip(19.4, 18.8, 1.4, 1.9, 28.0);
}

/// A cross, to leave a tool.
pub(crate) fn cross(p: &Painter, r: Rect, c: Color32) {
    let (m, h) = (r.center(), 4.0);
    for s in [-1.0, 1.0] {
        p.line_segment([pos2(m.x - h, m.y - h * s), pos2(m.x + h, m.y + h * s)], Stroke::new(1.6, c));
    }
}

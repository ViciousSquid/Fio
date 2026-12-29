//! What glows and writhes round the edges of somebody's screen (Rust only;
//! owner, 2026-12-29: whoever has Rage in Multiplayer): the console's
//! `overlay <who> [red green blue]`. It is painted over the finished view,
//! as the water one is under is, and is no part of the renderer: a net of
//! squares with threads and embers on it, each corner of which is pulled
//! about. It has no picture to play over and over, so no two moments are
//! alike.

use egui::{pos2, Color32, Mesh, Painter, Pos2, Rect, Shape, TextureHandle};
use fio_world::Handle;

/// Red, green and blue of it: two sheets of threads and one of embers.
pub(crate) const PICTURE: &str = "assets/textures/effects/overlay_threads.png";
/// It is all there, and gone, after so many seconds.
const COMES: f32 = 1.0;
const GOES: f32 = 2.0;
/// The net's squares, across and down.
const NET: [usize; 2] = [64, 36];
/// How strong it is, and how far in it begins (0 in the middle, 1 at the
/// edges).
const MUCH: f32 = 2.0;
const INNER: f32 = 0.69;

/// One screen's.
#[derive(Default)]
pub(crate) struct Overlay {
    /// How much of it there is, 0 to 1.
    shown: f32,
    colour: [f32; 3],
    seconds: f32,
    /// Whose it is, if not the player's own.
    whose: Option<Handle>,
}

fn smooth(v: f32, from: f32, to: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// -1 to 1, restless in place and time; `k` makes another of it.
fn restless(x: f32, y: f32, t: f32, k: f32) -> f32 {
    let a = (2.3 * x + 1.7 * t + k + 1.6 * (1.9 * y - 1.1 * t + 2.0 * k).sin()).sin();
    let b = (3.1 * y - 2.3 * t + 1.3 * k + 1.4 * (2.7 * x + 1.6 * t + k).sin()).sin();
    let c = (4.7 * (x + y) + 3.4 * t + 3.0 * k + 1.2 * (3.9 * (x - y) - 2.6 * t).sin()).sin();
    0.42 * a + 0.36 * b + 0.22 * c
}

impl Overlay {
    /// `dt` seconds on, for whoever is looked through: `lit` while they have
    /// it, in that colour. (From one who is watched to the next at once.)
    pub(crate) fn frame(&mut self, dt: f64, lit: Option<[f32; 3]>, whose: Option<Handle>) {
        let dt = dt as f32;
        let before = std::mem::replace(&mut self.whose, whose);
        if before.is_some() && whose.is_some() && before != whose {
            self.shown = if lit.is_some() { 1.0 } else { 0.0 };
        }
        self.colour = lit.unwrap_or(self.colour);
        self.shown = match lit {
            Some(_) => (self.shown + dt / COMES).min(1.0),
            None => (self.shown - dt / GOES).max(0.0),
        };
        self.seconds = if self.shown > 0.0 { self.seconds + dt } else { 0.0 };
    }

    /// Nothing at all, now.
    pub(crate) fn clear(&mut self) {
        *self = Overlay::default();
    }

    pub(crate) fn draw(&self, painter: &Painter, rect: Rect, sheets: &[TextureHandle; 3]) {
        if self.shown <= 0.0 {
            return;
        }
        for (sheet, mut mesh) in self.meshes(rect) {
            if let Some(n) = sheet {
                mesh.texture_id = sheets[n].id();
            }
            painter.add(Shape::mesh(mesh));
        }
    }

    /// What is painted, one over the other: on which of [`PICTURE`]'s sheets.
    pub(crate) fn meshes(&self, rect: Rect) -> Vec<(Option<usize>, Mesh)> {
        let t = self.seconds;
        let shown = smooth(self.shown, 0.0, 1.0);
        // It heaves, never evenly.
        let heaves = 0.86 + 0.14 * restless(0.0, 0.0, 1.9 * t, 5.0);
        let [w, h] = [rect.width().max(1.0), rect.height().max(1.0)];
        let long = w / h;
        let mut nets = [(); 6].map(|()| Vec::with_capacity((NET[0] + 1) * (NET[1] + 1)));
        for j in 0..=NET[1] {
            for i in 0..=NET[0] {
                let (u, v) = (i as f32 / NET[0] as f32, j as f32 / NET[1] as f32);
                let at = pos2(rect.left() + u * w, rect.top() + v * h);
                let (x, y) = (u * long, v);
                // 0 in the middle, 1 along the edges, the corners beyond.
                let [a, b] = [u, v].map(|n| (2.0 * n - 1.0).abs());
                let out = (a.powi(3) + b.powi(3)).cbrt();
                // Its inner edge reaches in and draws back.
                let out = out + 0.10 * restless(1.6 * x, 1.6 * y, 1.3 * t, 1.0);
                let near = smooth(out, INNER + 0.08, 1.22) * heaves * shown;
                let wide = smooth(out, INNER, 1.16) * heaves * shown;
                // Now this sheet is seen here and now that one.
                let turn = 0.5 + 0.5 * restless(1.3 * x, 1.3 * y, 0.9 * t, 2.0);
                let flare = 0.72 + 0.5 * restless(2.1 * x, 2.1 * y, 2.6 * t, 3.0);
                let pull = |k: f32, much: f32| {
                    let p = |k| restless(1.9 * x, 1.9 * y, 1.15 * t, k);
                    [much * p(k), much * p(k + 1.7)]
                };
                let lies = |scale: f32, drift: [f32; 2], [px, py]: [f32; 2]| {
                    pos2(scale * x + drift[0] * t + px, scale * y + drift[1] * t + py)
                };
                let (one, two) = (pull(0.4, 0.13), pull(2.6, 0.15));
                let ember = [1.0, 0.62, 0.42];
                let hot = 0.30 * near;
                let add = |of: [f32; 3], much: f32, hot: f32| {
                    let part = |k: usize| {
                        let c = self.colour[k] * of[k];
                        let c = c + (PALE[k].max(c) - c) * hot;
                        (c * much * 255.0).round().clamp(0.0, 255.0) as u8
                    };
                    // (Without opacity: light, put on top of what is there.)
                    Color32::from_rgba_premultiplied(part(0), part(1), part(2), 0)
                };
                let dark = Color32::from_black_alpha((170.0 * near) as u8);
                let rows = [
                    (egui::epaint::WHITE_UV, dark),
                    (lies(0.85, [0.05, -0.09], pull(4.4, 0.10)), add(ember, 0.8 * MUCH * near * flare * (1.2 - turn), 0.0)),
                    (lies(1.25, [-0.08, 0.04], pull(6.1, 0.12)), add(ember, 0.8 * MUCH * near * flare * turn, 0.0)),
                    (lies(1.1, [0.07, 0.05], one), add([1.0; 3], MUCH * wide * (1.3 * turn - 0.1), hot)),
                    (lies(1.4, [-0.06, -0.10], two), add([1.0; 3], MUCH * wide * (1.2 - 1.3 * turn), hot)),
                    (lies(2.0, [0.12, -0.05], two), add([1.0; 3], 0.35 * MUCH * near * flare, 0.0)),
                ];
                for (net, (uv, colour)) in nets.iter_mut().zip(rows) {
                    net.push((at, uv, colour));
                }
            }
        }
        let sheets = [None, Some(2), Some(2), Some(0), Some(1), Some(0)];
        sheets.into_iter().zip(nets.iter().map(|n| woven(n))).collect()
    }
}

/// What its hottest threads shine in.
const PALE: [f32; 3] = [1.0, 0.78, 0.55];

/// The net's squares of which something is seen.
fn woven(net: &[(Pos2, Pos2, Color32)]) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.vertices.extend(net.iter().map(|&(pos, uv, color)| egui::epaint::Vertex { pos, uv, color }));
    let row = NET[0] + 1;
    for j in 0..NET[1] {
        for i in 0..NET[0] {
            let at = j * row + i;
            let all = [at, at + 1, at + row, at + row + 1];
            if all.iter().any(|&n| net[n].2 != Color32::TRANSPARENT) {
                let [a, b, c, d] = all.map(|n| n as u32);
                mesh.add_triangle(a, b, c);
                mesh.add_triangle(b, d, c);
            }
        }
    }
    mesh
}

/// [`PICTURE`]'s sheets, each to be put on as light.
pub(crate) fn sheets(ctx: &egui::Context, picture: &image::RgbImage) -> [TextureHandle; 3] {
    let size = [picture.width() as usize, picture.height() as usize];
    [0, 1, 2].map(|k| {
        let light = |p: &image::Rgb<u8>| Color32::from_rgba_premultiplied(p.0[k], p.0[k], p.0[k], 0);
        let image = egui::ColorImage::new(size, picture.pixels().map(light).collect());
        let how = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::LINEAR };
        ctx.load_texture(format!("overlay:{k}"), image, how)
    })
}

impl crate::App {
    /// Over the view (or each half of it), under the HUD.
    pub(crate) fn draw_overlays(&mut self, painter: &Painter, one: Rect, two: Option<Rect>) {
        let second = two.filter(|_| self.split.overlay.shown > 0.0);
        if self.overlay.shown <= 0.0 && second.is_none() {
            return;
        }
        if self.overlay_sheets.is_none() {
            let bytes = fio_sim::assets::Assets::new(&self.root).bytes(PICTURE);
            let Some(picture) = bytes.and_then(|b| image::load_from_memory(&b).ok()) else {
                return;
            };
            self.overlay_sheets = Some(sheets(painter.ctx(), &picture.into_rgb8()));
        }
        if let Some(sheets) = &self.overlay_sheets {
            self.overlay.draw(painter, one, sheets);
            if let Some(half) = second {
                self.split.overlay.draw(painter, half, sheets);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Option<[f32; 3]> = Some([1.0, 0.27, 0.08]);

    #[test]
    fn it_comes_in_a_second_and_goes_in_two() {
        let mut o = Overlay::default();
        let run = |o: &mut Overlay, n: usize, lit| (0..n).for_each(|_| o.frame(0.05, lit, None));
        run(&mut o, 10, RED);
        assert!((o.shown - 0.5).abs() < 1e-3);
        run(&mut o, 200, RED);
        assert_eq!(o.shown, 1.0);
        run(&mut o, 20, None);
        assert!((o.shown - 0.5).abs() < 1e-3);
        // It goes in the colour it had, and stands still while the game does.
        assert_eq!(Some(o.colour), RED);
        let was = o.seconds;
        o.frame(0.0, None, None);
        assert_eq!(o.seconds, was);
        run(&mut o, 21, None);
        assert_eq!((o.shown, o.seconds), (0.0, 0.0));
    }

    #[test]
    fn from_one_who_is_watched_to_the_next_it_does_not_linger() {
        let doc = r#"{"version":5,"brushes":[],"things":[{"type":"light","pos":[0,0,0],"properties":{}},{"type":"light","pos":[9,0,0],"properties":{}}]}"#;
        let w = fio_world::World::from_level(&fio_json::parse(doc).unwrap()).unwrap();
        let [a, b] = [0, 1].map(|n| Some(w.things.handle(n)));
        let mut o = Overlay::default();
        o.frame(5.0, RED, a);
        assert_eq!(o.shown, 1.0);
        o.frame(0.01, None, b);
        assert_eq!(o.shown, 0.0);
        o.frame(0.01, RED, a);
        assert_eq!(o.shown, 1.0);
    }

    #[test]
    fn the_middle_of_the_screen_stays_clear_and_its_edges_do_not() {
        let mut o = Overlay::default();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1600.0, 900.0));
        o.frame(1.0, RED, None);
        for _ in 0..60 {
            o.frame(0.21, RED, None);
            let nets = o.meshes(rect);
            for (_, m) in &nets {
                for v in &m.vertices {
                    let middle = (v.pos.x - 800.0).abs() < 380.0 && (v.pos.y - 450.0).abs() < 210.0;
                    assert!(!middle || v.color == Color32::TRANSPARENT, "{:?}", v.pos);
                }
            }
            let corner: u32 = nets[1..].iter().map(|n| u32::from(n.1.vertices[0].color.r())).sum();
            assert!(corner > 150, "{corner}");
        }
    }
}

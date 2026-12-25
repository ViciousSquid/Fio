//! The GUIs on the players' screens (`fio_sim::gui_on_screen`), drawn over
//! the 3D view and the HUD, under the pause menu and the console.
//!
//! The pictures are those of a screen in the world: baked by [`Baker`], at
//! the size they have on the view so their text is sharp; what is lit, the
//! terminal's lines, the elements that move, GIFs and split-flap boards look
//! as the GUI pass's shader (`gui_gfx::GUI_WGSL`) draws them. A picture is
//! baked again only when its GUI, a value it shows or its size changed.
//!
//! Two steps, since Play's session is away while the frame is drawn:
//! [`GuiOver::read`] takes what each player's screen shows, and
//! [`GuiOver::draw`] draws it.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{pos2, vec2, Color32, Rect, Shape, TextureHandle, TextureOptions, TextureWrapMode};
use fio_json::Map;
use fio_sim::gui;
use fio_sim::gui_edit;
use fio_sim::gui_on_screen::{self as flat, ScreenGui};
use fio_sim::PlaySession;
use fio_world::World;

use crate::dice_draw::{self, Pen, Throw};
use crate::gui_bake::{self, Baker, Picture};
use crate::gui_film::{Films, Shown as Pictures};
use crate::gui_flap;
use crate::gui_screens::{self, PictureKey, ScreenUniform};

/// The longest a GUI's picture is baked, in pixels (a texture's least limit
/// on the graphics cards Fio runs on is twice this).
const LONGEST: f32 = 4096.0;
/// The pointer's size, in view heights.
const POINTER: f32 = 0.008;

/// `whole` but for `h`, in up to four parts.
fn around(whole: Rect, h: Rect) -> Vec<Rect> {
    let (min, max) = (whole.min, whole.max);
    let parts = [
        Rect::from_min_max(min, pos2(max.x, h.min.y)),
        Rect::from_min_max(pos2(min.x, h.min.y), pos2(h.min.x, h.max.y)),
        Rect::from_min_max(pos2(h.max.x, h.min.y), pos2(max.x, h.max.y)),
        Rect::from_min_max(pos2(min.x, h.max.y), max),
    ];
    parts.into_iter().filter(Rect::is_positive).collect()
}

/// The GUIs of all players' screens.
#[derive(Default)]
pub struct GuiOver {
    tools: Option<Tools>,
    held: HashMap<PictureKey, Held>,
    /// By player: what is shown, and where the pointer is.
    shown: Vec<(Vec<ScreenGui>, Option<(f64, f64)>)>,
    /// The clock GIFs and animations play by.
    now: f64,
    /// Pictures baked so far (tests).
    pub bakes: u64,
}

/// Made when the first GUI comes up.
struct Tools {
    baker: Baker,
    films: Films,
    /// Split-flap characters, by colours: `None` while they are drawn.
    atlases: HashMap<PictureKey, Option<TextureHandle>>,
    pen: Pen,
}

/// One GUI's pictures.
struct Held {
    /// What they were baked from, and at how many pixels.
    source: Arc<Map>,
    views: Arc<Vec<gui::ElementView>>,
    size: [u32; 2],
    /// What is shown: the GUI, or the image that fills it.
    layout: Arc<Map>,
    drawn: Arc<Pictures>,
    screen: TextureHandle,
    elements: Vec<(u32, TextureHandle)>,
    /// What is lit under the pointer: its uniform's part, its place, picture.
    lit: Option<([[f32; 4]; 2], Rect, TextureHandle)>,
    /// The showing of a full image, and when it began.
    began: (Option<i64>, f64),
    /// Its dice, by element.
    throws: HashMap<usize, Throw>,
}

fn texture(ctx: &egui::Context, name: &str, p: &Picture, wrap: bool) -> TextureHandle {
    let image = egui::ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.px);
    let wrap_mode = if wrap { TextureWrapMode::Repeat } else { TextureWrapMode::ClampToEdge };
    ctx.load_texture(name, image, TextureOptions { wrap_mode, ..TextureOptions::LINEAR })
}

/// Pixels of `p`, whose corners lie at `area` of the GUI (u, v, w, h), as
/// the GUI pass's `gui_colour` shades them.
fn shaded(p: &Picture, u: &ScreenUniform, area: [f32; 4]) -> Picture {
    let mut out = p.clone();
    let terminal = u.term[3] > 0.5;
    for (i, px) in out.px.chunks_exact_mut(4).enumerate() {
        let at = [(i as u32 % p.w) as f32, (i as u32 / p.w) as f32];
        let f = [
            area[0] + (at[0] + 0.5) / p.w as f32 * area[2],
            area[1] + (at[1] + 0.5) / p.h as f32 * area[3],
        ];
        let within = |r: &[f32; 4]| f[0] >= r[0] && f[0] <= r[2] && f[1] >= r[1] && f[1] <= r[3];
        let mut c = [0, 1, 2].map(|k| px[k] as f32 / 255.0);
        if u.hover[0] >= 0.0 && within(&u.hover) && !cut_away(u, f) {
            let pressed = u.cut[2] > 0.5;
            c = match (terminal, pressed) {
                (true, _) => [0, 1, 2].map(|k| (u.term[k] - c[k]).abs() * if pressed { 0.6 } else { 1.0 }),
                (_, true) => c.map(|v| v * 0.72),
                _ => c.map(|v| v + (1.0 - v) * 0.18),
            };
        }
        if terminal && within(&u.glass) {
            let line = 0.84 + 0.16 * (f[1] * u.canvas[2] * std::f32::consts::TAU).cos();
            c = c.map(|v| v * line);
        }
        for k in 0..3 {
            px[k] = (c[k] * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Whether `f` is in the corner cut off the lit button.
fn cut_away(u: &ScreenUniform, f: [f32; 2]) -> bool {
    let corner = (u.cut[0] + 0.5) as i32;
    if corner < 1 {
        return false;
    }
    let (w, h) = (u.canvas[0], u.canvas[1]);
    let (x, y) = (f[0] * w, f[1] * h);
    let across = if corner == 1 || corner == 3 { x - u.hover[0] * w } else { u.hover[2] * w - x };
    let down = if corner == 1 || corner == 2 { y - u.hover[1] * h } else { u.hover[3] * h - y };
    across + down < u.cut[1]
}

/// The part of `p` under the lit rectangle, shaded, and where it is (0..1).
fn lit_part(p: &Picture, u: &ScreenUniform) -> Option<(Picture, Rect)> {
    let (w, h) = (p.w as f32, p.h as f32);
    let x0 = (u.hover[0] * w).floor().clamp(0.0, w) as u32;
    let y0 = (u.hover[1] * h).floor().clamp(0.0, h) as u32;
    let x1 = (u.hover[2] * w).ceil().clamp(0.0, w) as u32;
    let y1 = (u.hover[3] * h).ceil().clamp(0.0, h) as u32;
    if u.hover[0] < 0.0 || x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut part = Picture::new(x1 - x0, y1 - y0, [0; 4]);
    for y in y0..y1 {
        let from = ((y * p.w + x0) * 4) as usize;
        let to = ((y - y0) * part.w * 4) as usize;
        let n = part.w as usize * 4;
        part.px[to..to + n].copy_from_slice(&p.px[from..from + n]);
    }
    let area = [x0 as f32 / w, y0 as f32 / h, part.w as f32 / w, part.h as f32 / h];
    let at = Rect::from_min_size(pos2(area[0], area[1]), vec2(area[2], area[3]));
    Some((shaded(&part, u, area), at))
}

/// `part` (0..1) of `of`.
fn part_of(of: Rect, part: Rect) -> Rect {
    Rect::from_min_max(of.lerp_inside(part.min.to_vec2()), of.lerp_inside(part.max.to_vec2()))
}

const WHOLE: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

impl GuiOver {
    /// Take what the players' screens show now; `session` is `None` out of
    /// Play. With no GUI on a screen it costs a look at an empty list.
    pub fn read(&mut self, session: Option<&mut PlaySession>, world: &World) {
        let players = session.as_ref().map_or(0, |s| s.players.len());
        self.shown.truncate(players);
        if let Some(s) = session {
            self.now = s.render_clock();
            for place in 0..players {
                let guis = s.screen_guis(world, place).to_vec();
                let pointer = s.players[place].gui.pointer.filter(|_| !guis.is_empty());
                match self.shown.get_mut(place) {
                    Some(held) => *held = (guis, pointer),
                    None => self.shown.push((guis, pointer)),
                }
            }
        }
        if self.held.is_empty() {
            return;
        }
        // Pictures nobody sees any more are let go.
        let keys: Vec<PictureKey> = (0..self.shown.len())
            .flat_map(|p| self.shown[p].0.iter().map(move |g| key(p, g)))
            .collect();
        let gone: Vec<PictureKey> = self.held.keys().filter(|k| !keys.contains(k)).cloned().collect();
        for k in gone {
            self.held.remove(&k);
            if let Some(t) = &mut self.tools {
                t.films.forget(&k);
            }
        }
    }

    /// Draw the screen of the player at `place` over their view `rect`.
    pub fn draw(&mut self, painter: &egui::Painter, place: usize, rect: Rect, root: &std::path::Path) {
        let now = self.now;
        let Some((guis, pointer)) = self.shown.get(place) else { return };
        if guis.is_empty() || rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        let tools = self.tools.get_or_insert_with(|| {
            let baker = Baker::new(root);
            Tools { films: Films::new(baker.sharing()), baker, atlases: HashMap::new(), pen: Pen::default() }
        });
        let ctx = painter.ctx();
        for (k, p) in tools.films.collect() {
            tools.atlases.insert(k, Some(texture(ctx, "gui_flaps", &p, false)));
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let ppp = ctx.pixels_per_point();
        let high = rect.height();
        for g in guis {
            let [x, y, w, h] = flat::place(&g.layout, f64::from(rect.width() / high)).map(|v| v as f32 * high * ppp);
            // On whole pixels, so its picture is drawn one to one.
            let min = (rect.min.to_vec2() * ppp + vec2(x, y)).round();
            let size = vec2(w, h).round().max(vec2(1.0, 1.0));
            let at = Rect::from_min_size((min / ppp).to_pos2(), size / ppp);
            let k = key(place, g);
            let baked = bring(self.held.remove(&k), g, &k, size, tools, ctx, now);
            self.bakes += u64::from(baked.1);
            let mut held = baked.0;
            draw_one(&painter, rect, at, g, &mut held, tools, root, now);
            self.held.insert(k, held);
        }
        if let Some((x, y)) = *pointer {
            let c = pos2(rect.center().x + x as f32 * high, rect.min.y + y as f32 * high);
            let r = POINTER * high;
            painter.circle_filled(c, r * 1.6, Color32::from_black_alpha(204));
            painter.circle_filled(c, r, Color32::WHITE);
        }
    }
}

/// A GUI's pictures' name: each player sees their own values.
fn key(place: usize, g: &ScreenGui) -> PictureKey {
    PictureKey::Face(g.carrier, format!("{place}:{}", g.face))
}

/// `g`'s pictures at `size` pixels, baked if they are not as it is now, and
/// whether they were.
fn bring(held: Option<Held>, g: &ScreenGui, key: &PictureKey, size: egui::Vec2, tools: &mut Tools, ctx: &egui::Context, now: f64) -> (Held, bool) {
    let pixels = [size.x as u32, size.y as u32];
    let image = gui::full_image(&g.layout);
    let serial = image.and_then(|_| g.layout.get(gui::FULL_IMAGE_SERIAL)?.as_i64());
    let mut began = held.as_ref().map_or((serial, now), |h| h.began);
    if began.0 != serial || (serial.is_some() && tools.films.decoding(key)) {
        began = (serial, now);
    }
    // (A full image's GIF plays from when it was shown.)
    let film_now = if serial.is_some() { now - began.1 } else { now };
    let same = |h: &Held| Arc::ptr_eq(&h.source, &g.layout) && Arc::ptr_eq(&h.views, &g.views) && h.size == pixels;
    let mut throws = HashMap::new();
    if let Some(mut h) = held {
        if same(&h) {
            h.began = began;
            if let Some(p) = tools.films.turn(key, film_now) {
                h.show(ctx, p);
            }
            return (h, false);
        }
        throws = h.throws;
    }
    let layout = match image {
        Some(i) => Arc::new(gui::full_image_screen(&g.layout, i)),
        None => g.layout.clone(),
    };
    let views = if image.is_some() { Arc::default() } else { g.views.clone() };
    let (cw, ch) = gui::canvas_size(&layout);
    tools.baker.scale = Some((size.y / ch as f32).min(LONGEST / cw.max(ch) as f32));
    tools.baker.now = film_now;
    let drawn = Arc::new(tools.baker.pictures(&layout, &views, false));
    let films = tools.baker.films(&layout, &views);
    tools.films.baked(key, (layout.clone(), views), films, film_now);
    let blank = texture(ctx, "gui_over", &Picture::new(1, 1, [0; 4]), false);
    let mut h = Held {
        source: g.layout.clone(),
        views: g.views.clone(),
        size: pixels,
        layout,
        drawn: drawn.clone(),
        screen: blank,
        elements: Vec::new(),
        lit: None,
        began,
        throws,
    };
    h.show(ctx, drawn);
    (h, true)
}

impl Held {
    fn show(&mut self, ctx: &egui::Context, p: Arc<Pictures>) {
        let u = gui_screens::screen_uniform(&self.layout, &[], None);
        let lined = u.term[3] > 0.5;
        let finished = |p: &Picture, area| if lined { shaded(p, &u, area) } else { p.clone() };
        self.screen = texture(ctx, "gui_over", &finished(&p.screen, [0.0, 0.0, 1.0, 1.0]), false);
        let made = p.elements.iter().filter_map(|(i, e)| {
            let r = element_rect(&self.layout, *i)?;
            let area = [r.min.x, r.min.y, r.width(), r.height()];
            Some((*i, texture(ctx, "gui_over_element", &finished(e, area), true)))
        });
        // (A film draws again only the elements that are GIFs.)
        let made: Vec<_> = made.collect();
        self.elements.retain(|(i, _)| !made.iter().any(|(m, _)| m == i));
        self.elements.extend(made);
        self.lit = None;
        self.drawn = p;
    }
}

fn element(layout: &Map, i: u32) -> Option<&Map> {
    gui::elements(layout).get(i as usize)?.as_object()
}

/// Where on its GUI element `i` is (0..1).
fn element_rect(layout: &Map, i: u32) -> Option<Rect> {
    let (x, y, w, h) = gui::element_rect(element(layout, i)?);
    let (cw, ch) = gui::canvas_size(layout);
    let (cw, ch) = (cw as f32, ch as f32);
    Some(Rect::from_min_size(pos2(x as f32 / cw, y as f32 / ch), vec2(w as f32 / cw, h as f32 / ch)))
}

fn draw_one(painter: &egui::Painter, view: Rect, at: Rect, g: &ScreenGui, held: &mut Held, tools: &mut Tools, root: &std::path::Path, now: f64) {
    if flat::anchor_of(&g.layout) == flat::FILL {
        // The rest of the view, in its background's colour.
        let [r, gr, b, a] = gui_bake::backdrop(&held.layout);
        let c = Color32::from_rgba_unmultiplied(r, gr, b, a);
        for r in around(view, at) {
            painter.rect_filled(r, 0.0, c);
        }
    }
    // What the pointer is on, lit.
    let u = gui_screens::screen_uniform(&held.layout, &g.views, g.focus.as_ref());
    let look = [u.hover, u.cut];
    if held.lit.as_ref().is_none_or(|l| l.0 != look) {
        held.lit = lit_part(&held.drawn.screen, &u)
            .map(|(p, part)| (look, part, texture(painter.ctx(), "gui_over_lit", &p, false)));
    }
    // (In place of the screen's part, not over it: that may be see-through.)
    let lit = held.lit.as_ref();
    for part in lit.map_or(vec![WHOLE], |l| around(WHOLE, l.1)) {
        painter.image(held.screen.id(), part_of(at, part), part, Color32::WHITE);
    }
    if let Some((_, part, lit)) = lit {
        painter.image(lit.id(), part_of(at, *part), WHOLE, Color32::WHITE);
    }
    for (i, picture) in &held.elements {
        let (Some(e), Some(part)) = (element(&held.layout, *i), element_rect(&held.layout, *i)) else { continue };
        let (du, dv, alpha) = gui_edit::animation_offset(e, now);
        if alpha > 0.0 {
            let fade = Color32::WHITE.gamma_multiply(alpha as f32);
            // On whole pixels: its picture's far edge would show through.
            let ppp = painter.ctx().pixels_per_point();
            let min = (part_of(at, part).min.to_vec2() * ppp).round() / ppp;
            let on = Rect::from_min_size(min.to_pos2(), picture.resolution_vec2() / ppp);
            painter.image(picture.id(), on, WHOLE.translate(vec2(du as f32, dv as f32)), fade);
        }
    }
    if gui::full_image(&g.layout).is_none() {
        draw_boards(painter, at, g, tools, now);
        draw_dice(painter, at, g, held, tools, root, now);
    }
}

/// The dice of its elements, as they are now.
fn draw_dice(painter: &egui::Painter, at: Rect, g: &ScreenGui, held: &mut Held, tools: &mut Tools, root: &std::path::Path, now: f64) {
    for (i, v) in g.views.iter().enumerate().filter(|(_, v)| v.shown) {
        let Some(gui::Shown::Roll(roll)) = &v.dice else { continue };
        let (Some(e), Some(part)) = (element(&g.layout, i as u32), element_rect(&g.layout, i as u32)) else { continue };
        if !held.throws.get(&i).is_some_and(|t| Arc::ptr_eq(&t.rolled, roll)) {
            held.throws.insert(i, Throw::new(roll.clone(), now));
        }
        let (t, room) = (&held.throws[&i], part_of(at, part));
        let l = dice_draw::Layout::within(t, room.size(), dice_draw::has_words(e));
        tools.pen.draw(&painter.with_clip_rect(at.intersect(painter.clip_rect())), root, t, room, &l, now);
    }
}

/// The split-flap boards' flaps, over the text at rest in the picture.
fn draw_boards(painter: &egui::Painter, at: Rect, g: &ScreenGui, tools: &mut Tools, now: f64) {
    for (i, motion) in &g.boards {
        let shown = g.views.get(*i as usize).is_some_and(|v| v.shown);
        let (Some(e), true) = (element(&g.layout, *i), shown) else { continue };
        let (flap, ink) = gui_bake::flap_colours(e);
        let atlas = tools.atlases.entry(PictureKey::Flaps(flap, ink)).or_insert_with(|| {
            tools.films.ask_atlas(flap, ink);
            None
        });
        let Some(atlas) = atlas else { continue };
        // The view as a plane: x to the right, y down, the eye before it.
        let [x, y, w, h] = [at.min.x, at.min.y, at.width(), at.height()].map(f64::from);
        let frame = gui::frame_from_parts(
            Vec::new(),
            Vec::new(),
            [x, y, 0.0],
            [w, 0.0, 0.0],
            [0.0, h, 0.0],
            [0.0, 0.0, -1.0],
        );
        let mut quads = Vec::new();
        gui_flap::board_quads(&mut quads, &frame, &g.layout, e, motion, now, [x + w * 0.5, y + h * 0.5, -h]);
        let mut mesh = egui::Mesh::with_texture(atlas.id());
        for v in &quads {
            mesh.indices.push(mesh.vertices.len() as u32);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(v.pos[0], v.pos[1]),
                uv: pos2(v.uv[0], v.uv[1]),
                color: Color32::from_gray((v.shade[0].clamp(0.0, 1.0) * 255.0) as u8),
            });
        }
        painter.add(Shape::mesh(mesh));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = r#"{"version": 5, "brushes": [
        {"id": "floor", "pos": [0, -8, 0], "size": [512, 16, 512]},
        {"id": "menu", "name": "Menu", "hidden": true, "pos": [0, 100, 0], "size": [16, 16, 16],
         "textures": {"north": "tools/gui.png"},
         "gui_faces": {"north": {"size": [200, 100], "on_screen": true, "takes_pointer": true, "screen_size": 1.0,
            "background_colour": [40, 80, 120], "background_opacity": 0.5,
            "elements": [{"type": "button", "name": "Go", "rect": [50, 25, 100, 50], "text": "", "fill": [100, 100, 100],
                          "border_width": 0, "radius": 0}]}}}],
        "things": [{"type": "playerstart", "pos": [0, 48, 0], "properties": {"type": "playerstart", "primary": true}}]}"#;

    /// Draw `over` once into a view of `size` points.
    fn frame(ctx: &egui::Context, over: &mut GuiOver, size: egui::Vec2) -> usize {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let view = Rect::from_min_size(pos2(0.0, 0.0), size);
            let painter = ui.ctx().layer_painter(egui::LayerId::background()).with_clip_rect(view);
            over.draw(&painter, 0, view, &fio_sim::assets::default_project_root());
        });
        out.textures_delta.clear();
        out.shapes.len()
    }

    /// A picture is baked at the size it is shown, once, and again only when
    /// something in it changed; nothing is held for a GUI that is hidden.
    #[test]
    fn a_gui_is_baked_only_when_it_changes() {
        let mut w = World::from_level(&fio_json::parse(MAP).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        s.set_gui_view(0, fio_sim::gui_runtime::ViewShape { aspect: 2.0, ..Default::default() });
        let (ctx, mut over) = (egui::Context::default(), GuiOver::default());
        for _ in 0..3 {
            s.step(&mut w, &Default::default());
            over.read(Some(&mut s), &w);
            assert!(frame(&ctx, &mut over, vec2(400.0, 200.0)) > 0);
        }
        assert_eq!(over.bakes, 1);
        let held = over.held.values().next().unwrap();
        assert_eq!((held.drawn.screen.w, held.drawn.screen.h), (400, 200));
        assert_eq!(held.drawn.screen.px[..4], [40, 80, 120, 128]);
        // The pointer is in the middle, on the button: it is lit.
        assert_eq!(held.lit.as_ref().unwrap().1, Rect::from_min_max(pos2(0.25, 0.25), pos2(0.75, 0.75)));
        frame(&ctx, &mut over, vec2(800.0, 400.0));
        assert_eq!(over.bakes, 2);
        s.close_screen_gui(0);
        s.step(&mut w, &Default::default());
        over.read(Some(&mut s), &w);
        assert!(over.held.is_empty() && over.shown[0].0.is_empty());
        over.read(None, &w);
        assert!(over.shown.is_empty());
    }

    #[test]
    fn the_lit_button_is_shaded_as_the_shader_does() {
        let p = Picture::new(4, 4, [100, 100, 100, 200]);
        let mut u = gui_screens::screen_uniform(&Map::new(), &[], None);
        assert!(lit_part(&p, &u).is_none());
        // What is lit takes the screen's place, and the rest is drawn once.
        let hole = Rect::from_min_max(pos2(0.25, 0.0), pos2(0.5, 0.5));
        let area: f32 = around(WHOLE, hole).iter().chain([&hole]).map(|r| r.area()).sum();
        assert_eq!((area, around(WHOLE, hole).len()), (1.0, 3));
        u.hover = [0.5, 0.0, 1.0, 1.0];
        let (lit, at) = lit_part(&p, &u).unwrap();
        assert_eq!((lit.w, lit.h, at.min), (2, 4, pos2(0.5, 0.0)));
        assert_eq!(lit.px[..4], [128, 128, 128, 200]);
        u.cut[2] = 1.0;
        assert_eq!(lit_part(&p, &u).unwrap().0.px[0], 72);
    }
}

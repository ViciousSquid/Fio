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
use crate::look_tile::{self, Portraits, Slides};
use crate::menu_tabs;
use crate::monster_looks::Look;
use crate::sysmon;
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
    /// The players as they are in Settings.
    pub yours: [Look; 2],
    /// The game's name, for the tabs on its own menu.
    pub game: String,
    /// The system's own pointer is on the first player's GUI: none is drawn.
    pub own_pointer: bool,
    /// Where the first player's view was drawn last, in points.
    pub view: Option<Rect>,
    /// Where the first player's `Fio` tab was drawn last, and in which view.
    fio_tab: Option<(Rect, Rect)>,
    tools: Option<Tools>,
    held: HashMap<PictureKey, Held>,
    /// By player: what is shown, and where the pointer is.
    shown: Vec<(Vec<ScreenGui>, Option<(f64, f64)>)>,
    /// The clock GIFs and animations play by.
    now: f64,
    /// The times of the last frames in ms, the oldest first ([`gui::GRAPH`]).
    pub times: Vec<f64>,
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
    portraits: Portraits,
    slides: Slides,
    /// The names of characters, by their font and height.
    names: HashMap<(String, String, u32), TextureHandle>,
    /// The players as they are in Settings.
    yours: [Look; 2],
}

impl Tools {
    fn new(root: &std::path::Path, yours: [Look; 2]) -> Tools {
        let mut baker = Baker::new(root);
        baker.alive = true;
        Tools { films: Films::new(baker.sharing()), baker, atlases: HashMap::new(), pen: Pen::default(), portraits: Default::default(), slides: Default::default(), names: HashMap::new(), yours }
    }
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
    /// Its elements in another colour for a while, by element.
    marked: HashMap<usize, Marked>,
}

struct Marked {
    serial: i64,
    since: f64,
    /// What it was baked of, and for how large a screen.
    text: String,
    size: [u32; 2],
    /// `None`: it has its own colour again.
    picture: Option<TextureHandle>,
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
        // (Of a match on several machines, one's own.)
        let (first, players) = session.as_ref().map_or((0, 0), |s| match s.together {
            Some(_) => (s.seat(), 1),
            None => (0, s.players.len()),
        });
        self.shown.truncate(players);
        if let Some(s) = session {
            self.now = s.render_clock();
            for place in 0..players {
                let guis = s.screen_guis(world, first + place).to_vec();
                let pointer = s.players[first + place].gui.pointer.filter(|_| !guis.is_empty());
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
        let gone = |k: &&PictureKey| !keys.contains(k) && !alone(k);
        let gone: Vec<PictureKey> = self.held.keys().filter(gone).cloned().collect();
        for k in gone {
            self.let_go(&k);
        }
    }

    fn let_go(&mut self, k: &PictureKey) {
        self.held.remove(k);
        if let Some(t) = &mut self.tools {
            t.films.forget(k);
        }
    }

    /// Whether the first player's pointer is on the `Fio` tab of the game's
    /// own menu.
    pub fn on_fio_tab(&self) -> bool {
        let pointer = self.shown.first().and_then(|s| s.1);
        let (Some((tab, view)), Some(p)) = (self.fio_tab, pointer) else { return false };
        tab.contains(on_view(view, p))
    }

    /// The player at `place` sees a GUI that shows the frames' times.
    pub fn wants_times(&self, place: usize) -> bool {
        let graph = |g: &ScreenGui| gui::elements(&g.layout).iter().any(|e| e.as_object().is_some_and(gui::is_graph));
        self.shown.get(place).is_some_and(|s| s.0.iter().any(graph))
    }

    /// Draw one of the engine's own GUIs ([`ScreenGui::alone`]) at `at`, in
    /// points.
    pub fn draw_alone(&mut self, painter: &egui::Painter, at: Rect, g: &ScreenGui, root: &std::path::Path) {
        let ctx = painter.ctx().clone();
        let mut tools = self.tools.take().unwrap_or_else(|| Tools::new(root, self.yours));
        let ppp = ctx.pixels_per_point();
        let size = (at.size() * ppp).round().max(vec2(1.0, 1.0));
        let at = Rect::from_min_size(((at.min.to_vec2() * ppp).round() / ppp).to_pos2(), size / ppp);
        let k = alone_key(&g.face);
        let (mut held, baked) = bring(self.held.remove(&k), g, &k, size, &mut tools, &ctx, self.now);
        self.bakes += u64::from(baked);
        draw_one(painter, 0, at, at, g, &mut held, &mut tools, root, self.now);
        draw_graphs(painter, at, g, &self.times);
        self.held.insert(k, held);
        self.tools = Some(tools);
    }

    /// One of those is not shown any more.
    pub fn forget_alone(&mut self, face: &str) {
        self.let_go(&alone_key(face));
    }

    /// Draw the screen of the player at `place` over their view `rect`.
    pub fn draw(&mut self, painter: &egui::Painter, place: usize, rect: Rect, root: &std::path::Path) {
        let now = self.now;
        if place == 0 {
            self.fio_tab = None;
            self.view = Some(rect);
        }
        let Some((guis, pointer)) = self.shown.get(place) else { return };
        if guis.is_empty() || rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        let tools = self.tools.get_or_insert_with(|| Tools::new(root, self.yours));
        tools.yours = self.yours;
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
            draw_one(&painter, place, rect, at, g, &mut held, tools, root, now);
            draw_graphs(&painter, at, g, &self.times);
            self.held.insert(k, held);
            // (The second player has no mouse to take Fio's menu with.)
            if place == 0 && flat::escape_opens(&g.layout) {
                let over = pointer.map(|p| on_view(rect, p));
                let tab = menu_tabs::draw(&painter, rect, at, &self.game, menu_tabs::Up::Game, over);
                self.fio_tab = Some((tab, rect));
            }
        }
        tools.slides.end(place, ctx.input(|i| i.time));
        if let Some(p) = pointer.filter(|_| place > 0 || !self.own_pointer) {
            let c = on_view(rect, p);
            let r = POINTER * high;
            painter.circle_filled(c, r * 1.6, Color32::from_black_alpha(204));
            painter.circle_filled(c, r, Color32::WHITE);
        }
    }
}

/// Where a pointer is in `view`: it is held in the view's heights, across from
/// its middle.
fn on_view(view: Rect, (x, y): (f64, f64)) -> egui::Pos2 {
    pos2(view.center().x + x as f32 * view.height(), view.min.y + y as f32 * view.height())
}

/// A GUI's pictures' name: each player sees their own values.
fn key(place: usize, g: &ScreenGui) -> PictureKey {
    PictureKey::Face(g.carrier, format!("{place}:{}", g.face))
}

/// The same for one of the engine's own.
fn alone_key(face: &str) -> PictureKey {
    let g = ScreenGui::alone(face, Arc::default(), Arc::default(), None);
    PictureKey::Face(g.carrier, g.face)
}

fn alone(k: &PictureKey) -> bool {
    matches!((k, alone_key("")), (PictureKey::Face(a, _), PictureKey::Face(b, _)) if *a == b)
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
    let (mut throws, mut marked) = (HashMap::new(), HashMap::new());
    if let Some(mut h) = held {
        if same(&h) {
            h.began = began;
            if let Some(p) = tools.films.turn(key, film_now) {
                h.show(ctx, p);
            }
            return (h, false);
        }
        (throws, marked) = (h.throws, h.marked);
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
        marked,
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

fn draw_one(painter: &egui::Painter, place: usize, view: Rect, at: Rect, g: &ScreenGui, held: &mut Held, tools: &mut Tools, root: &std::path::Path, now: f64) {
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
        draw_highlights(painter, at, g, held, tools);
        draw_characters(painter, (at, place), g, tools, root);
        draw_boards(painter, at, g, tools, now);
        draw_dice(painter, at, g, held, tools, root, now);
    }
}

/// The characters to choose by, as Settings > Appearance has them; on a
/// terminal with its letters and its colour round them. One that has gone to
/// another tile slides there.
fn draw_characters(painter: &egui::Painter, (at, place): (Rect, usize), g: &ScreenGui, tools: &mut Tools, root: &std::path::Path) {
    let ctx = painter.ctx().clone();
    let scale = at.height() / gui::canvas_size(&g.layout).1 as f32;
    let time = ctx.input(|i| i.time);
    let mut tiles = Vec::new();
    for (i, v) in g.views.iter().enumerate().filter(|(_, v)| v.shown) {
        let (Some(e), Some(part)) = (element(&g.layout, i as u32), element_rect(&g.layout, i as u32)) else { continue };
        if let Some(who) = gui::character_of(e) {
            tiles.push((i, e, who, v, part_of(at, part)));
        }
    }
    // The larger in front.
    tiles.sort_by(|a, b| a.4.area().total_cmp(&b.4.area()));
    let terminal = gui::is_terminal(&g.layout);
    for (i, e, who, v, to) in tiles {
        let yours = fio_sim::character::in_settings(who).and_then(|p| tools.yours.get(p));
        let look = yours.copied().unwrap_or_else(|| Look::named(who));
        let chosen = gui::flag(e, gui::CHOSEN, false);
        let (step, wait) = look_tile::step_of(&look, time);
        let (pose, lift) = look_tile::pose(&look, chosen.then_some(step));
        if chosen {
            ctx.request_repaint_after(wait);
        }
        let (r, strength, moves) = tools.slides.place(place, &format!("{}\n{who}", v.text), to, time);
        if moves {
            ctx.request_repaint();
        }
        let hovered = g.focus.as_ref().is_some_and(|f| f.hit.is_some_and(|h| h.0 == i));
        let family = if chosen { egui::FontFamily::Name("bold".into()) } else { egui::FontFamily::Proportional };
        let size = e.get("size").and_then(gui::float_of).unwrap_or(24.0) as f32 * scale;
        let ink = gui_bake::ink_of(&g.layout);
        let style = look_tile::Style {
            mark: look.mark().unwrap_or_else(|| if terminal { ink } else { gui_bake::border_of(e) }),
            hover: if terminal { ink } else { Color32::from_rgb(0x35, 0x3e, 0x4f) },
            border: if terminal { ink.gamma_multiply(0.4) } else { Color32::TRANSPARENT },
            font: egui::FontId::new(size, family),
            scale,
            under: if terminal { look_tile::ROOM[0] } else { look_tile::room_for(size / scale) },
            strength,
        };
        let picture = tools.portraits.get(&ctx, root, &look, &pose);
        let font = e.get("font").and_then(|f| f.as_str()).unwrap_or_default();
        if !terminal && matches!(font, "" | "Fio UI" | "Fio UI Bold") {
            look_tile::paint(painter, r, picture.as_ref(), lift, &v.text, [chosen, hovered], &style);
            continue;
        }
        // Its name in a font the interface has not: under it on a terminal,
        // else where Settings have it.
        let (high, tile) = match terminal {
            true => (gui_bake::TILE_LINE * scale, Rect::from_min_max(r.min, r.max - vec2(0.0, gui_bake::TILE_LINE * scale))),
            false => (size, r),
        };
        look_tile::paint(painter, tile, picture.as_ref(), lift, "", [chosen, hovered], &style);
        let ppp = ctx.pixels_per_point();
        let key = (v.text.clone(), font.to_string(), (high * ppp).round() as u32);
        if !tools.names.contains_key(&key) {
            let p = tools.baker.tile_name(&g.layout, e, &v.text, key.2);
            tools.names.insert(key.clone(), texture(&ctx, "gui_name", &p, false));
        }
        let t = &tools.names[&key];
        let line = if terminal { high * 0.5 } else { ((look_tile::room_for(size / scale) * 0.5 + 1.0) * scale).max(high * 0.5 + 6.0 * scale) };
        let on = Rect::from_center_size(pos2(r.center().x, r.max.y - line), t.resolution_vec2() / ppp);
        let level = strength * if chosen || hovered { 1.0 } else { look_tile::FAINT[0] };
        painter.with_clip_rect(r.intersect(painter.clip_rect())).image(t.id(), on, WHOLE, Color32::WHITE.gamma_multiply(level));
    }
}

/// How long an element stays in the colour of `HighlightElement`, and how
/// long it takes back to its own, in seconds.
const LIT_FOR: f64 = 2.0;
const LIT_BACK: f64 = 0.5;

/// The elements in the colour `HighlightElement` gave them, over themselves.
fn draw_highlights(painter: &egui::Painter, at: Rect, g: &ScreenGui, held: &mut Held, tools: &mut Tools) {
    let ctx = painter.ctx().clone();
    let time = ctx.input(|i| i.time);
    for (i, v) in g.views.iter().enumerate().filter(|(_, v)| v.shown) {
        let (Some(e), Some(part)) = (element(&g.layout, i as u32), element_rect(&g.layout, i as u32)) else { continue };
        let Some((colour, serial)) = gui::highlight_of(e) else { continue };
        let old = held.marked.get(&i).filter(|m| m.serial == serial);
        let since = old.map_or(time, |m| m.since);
        let left = (LIT_FOR + LIT_BACK - (time - since)) / LIT_BACK;
        if left <= 0.0 {
            // (Known, so that it does not begin again.)
            held.marked.entry(i).and_modify(|m| m.picture = None);
            continue;
        }
        let wide = held.size;
        let fits = old.is_some_and(|m| m.text == v.text && m.size == wide && m.picture.is_some());
        if !fits {
            let mut lit = e.clone();
            lit.insert("colour", fio_sim::gui_edit::rgb(colour));
            let mut layout = (*g.layout).clone();
            if let Some(all) = gui::elements_mut(&mut layout) {
                all[i] = fio_json::Value::Object(lit);
            }
            let p = tools.baker.bake_element(&layout, i, v);
            let picture = p.map(|p| texture(&ctx, "gui_highlight", &p, false));
            held.marked.insert(i, Marked { serial, since, text: v.text.clone(), size: wide, picture });
        }
        if let Some(t) = &held.marked[&i].picture {
            let fade = Color32::WHITE.gamma_multiply(left.min(1.0) as f32);
            let ppp = ctx.pixels_per_point();
            let min = (part_of(at, part).min.to_vec2() * ppp).round() / ppp;
            painter.image(t.id(), Rect::from_min_size(min.to_pos2(), t.resolution_vec2() / ppp), WHOLE, fade);
        }
        let wait = if left > 1.0 { (left - 1.0) * LIT_BACK } else { 0.0 };
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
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

/// The times of the last frames, over their boxes, in their `tint`.
fn draw_graphs(painter: &egui::Painter, at: Rect, g: &ScreenGui, times: &[f64]) {
    for (i, _) in g.views.iter().enumerate().filter(|(_, v)| v.shown) {
        let Some(e) = element(&g.layout, i as u32).filter(|e| gui::is_graph(e)) else { continue };
        let Some(part) = element_rect(&g.layout, i as u32) else { continue };
        let room = part_of(at, part);
        let last = times.len().saturating_sub(sysmon::POINTS);
        let line: Vec<_> = sysmon::graph(times[last..].iter().copied(), room.size().into()).iter().map(|v| room.min + vec2(v[0], v[1])).collect();
        let [r, gr, b] = gui::colour(e.get("tint"), [100, 255, 100]);
        let fill = Color32::from_rgba_unmultiplied(r, gr, b, 40);
        for w in line.windows(2) {
            let foot = |q: egui::Pos2| pos2(q.x, room.max.y);
            painter.add(Shape::convex_polygon(vec![w[0], w[1], foot(w[1]), foot(w[0])], fill, egui::Stroke::NONE));
        }
        painter.add(Shape::line(line, egui::Stroke::new(1.0, Color32::from_rgb(r, gr, b))));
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

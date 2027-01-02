//! A GUI layout drawn into an RGBA picture (the texture its screen shows).
//!
//! Python reference: `engine/gui_surface.py::bake` and what it calls
//! (`_draw_element`, `_draw_text`, `_symbol`, `cut_corner_outline`,
//! `_fit_image`, `bake_scale`; the terminal style: `_bake_terminal`,
//! `_terminal_glass`, `_draw_terminal_element`, `_term_text`, `_wrap`,
//! `_ink`, `_with_glow`, `_draw_bezel`; `_draw_flapboard`). Python draws
//! with Pillow; this draws the same shapes with a small coverage
//! rasteriser and the project's fonts (`fio_sim::decal_text`, read through
//! `fio_sim::assets`) with `ab_glyph`, so the pictures match in layout and
//! colour, not to the pixel (Pillow's hinting and its blur are its own).
//!
//! What a screen shows that changes without its layout changing (hover,
//! the cursor, a press) is not in the picture: the GUI pass draws it from
//! uniforms (`gui_surface_gl`'s `_FRAG`). [`Baker::bake`] draws the animated
//! elements as a still; [`Baker::pictures`] gives each its own picture. A
//! split-flap board is its text at rest (its flaps: `gui_flap`).

use crate::look_tile;
use crate::gui_film::{Entry, Images, Playing, Shown};
use std::collections::HashMap;
use std::sync::Arc;

use ab_glyph::{Font, FontArc, Glyph, PxScale, ScaleFont};
use fio_json::{Map, Value};
use fio_sim::assets::Assets;
use fio_sim::gui::{self, ElementView};
use fio_sim::gui_edit;

const DEFAULT_FONT: &str = "Fio UI";
const TERMINAL_FONT: &str = "VT323";

const DEFAULT_BACKGROUND: [u8; 3] = [22, 26, 32];
const DEFAULT_TEXT_COLOUR: [u8; 3] = [235, 240, 245];
const DEFAULT_BUTTON_FILL: [u8; 3] = [52, 86, 120];
const DEFAULT_BUTTON_BORDER: [u8; 3] = [150, 200, 240];
const DEFAULT_LIST_FILL: [u8; 3] = [30, 36, 44];
const DEFAULT_HIGHLIGHT: [u8; 3] = [70, 130, 190];
const DISABLED_GREY: [u8; 3] = [34, 36, 40];
const DISABLED_MIX: f32 = 0.85;
const DISABLED_TEXT: [u8; 3] = [74, 76, 80];
const DEFAULT_BEZEL_COLOUR: [u8; 3] = [40, 38, 35];
const BEZEL_FRACTION: f32 = 0.045;
/// `PHOSPHORS`: (ink, glass).
const GREEN: ([u8; 3], [u8; 3]) = ([90, 255, 140], [8, 26, 14]);
const AMBER: ([u8; 3], [u8; 3]) = ([255, 168, 48], [34, 20, 7]);
/// `splitflap`'s defaults and `CELL_GAP`.
const FLAP: [u8; 3] = [26, 26, 28];
const FLAP_INK: [u8; 3] = [238, 238, 232];
/// The picture of a dark screen, under `assets/textures`.
pub const DARK_SCREEN: &str = "gui_dark.png";
const HOUSING: [u8; 3] = [10, 10, 11];
const CELL_GAP: (f32, f32) = (0.07, 0.06);
const DRUM: &str = fio_sim::splitflap::DRUM;

/// A straight-alpha RGBA picture, rows top first.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

pub type Rgba = [u8; 4];

fn rgba(c: [u8; 3]) -> Rgba {
    [c[0], c[1], c[2], 255]
}

impl Picture {
    pub fn new(w: u32, h: u32, fill: Rgba) -> Picture {
        Picture { w, h, px: fill.repeat((w * h) as usize) }
    }

    /// Source-over one pixel with `colour` at coverage `cov` (0..1).
    fn blend(&mut self, x: i32, y: i32, c: Rgba, cov: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || cov <= 0.0 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        if c[3] == 255 && cov >= 1.0 {
            self.px[i..i + 4].copy_from_slice(&c);
            return;
        }
        let sa = (c[3] as f32 / 255.0) * cov.min(1.0);
        let da = self.px[i + 3] as f32 / 255.0;
        let oa = sa + da * (1.0 - sa);
        if oa <= 0.0 {
            return;
        }
        for k in 0..3 {
            let s = c[k] as f32;
            let d = self.px[i + k] as f32;
            self.px[i + k] = ((s * sa + d * da * (1.0 - sa)) / oa).round().clamp(0.0, 255.0) as u8;
        }
        self.px[i + 3] = (oa * 255.0).round() as u8;
    }

    /// Set a pixel outright.
    pub(crate) fn put(&mut self, x: i32, y: i32, c: Rgba) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        self.px[i..i + 4].copy_from_slice(&c);
    }

    /// `draw.rectangle((x0, y0, x1, y1), fill=...)`: both corners inside.
    pub fn fill_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgba) {
        let (xa, ya) = (x0.round() as i32, y0.round() as i32);
        let (xb, yb) = (x1.round() as i32, y1.round() as i32);
        let (xa, xb) = (xa.max(0), xb.min(self.w as i32 - 1));
        for y in ya.max(0)..=yb.min(self.h as i32 - 1) {
            if c[3] == 255 && xa <= xb {
                let row = y as usize * self.w as usize;
                let span = (row + xa as usize) * 4..(row + xb as usize + 1) * 4;
                self.px[span].chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&c));
                continue;
            }
            for x in xa..=xb {
                self.blend(x, y, c, 1.0);
            }
        }
    }

    /// `draw.rectangle(..., outline=..., width=w)`: drawn inward.
    pub fn stroke_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgba, width: f32) {
        let w = width.max(1.0) - 1.0;
        self.fill_rect(x0, y0, x1, y0 + w, c);
        self.fill_rect(x0, y1 - w, x1, y1, c);
        self.fill_rect(x0, y0 + w + 1.0, x0 + w, y1 - w - 1.0, c);
        self.fill_rect(x1 - w, y0 + w + 1.0, x1, y1 - w - 1.0, c);
    }

    /// A filled polygon (non-zero), its edges anti-aliased: coverage from
    /// four sub-rows a pixel.
    pub fn fill_poly(&mut self, pts: &[(f32, f32)], c: Rgba) {
        if pts.len() < 3 {
            return;
        }
        let (mut ymin, mut ymax) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut xmin, mut xmax) = (f32::INFINITY, f32::NEG_INFINITY);
        for p in pts {
            ymin = ymin.min(p.1);
            ymax = ymax.max(p.1);
            xmin = xmin.min(p.0);
            xmax = xmax.max(p.0);
        }
        let y0 = (ymin.floor() as i32).max(0);
        let y1 = (ymax.ceil() as i32).min(self.h as i32);
        let x0 = (xmin.floor() as i32).max(0);
        let x1 = (xmax.ceil() as i32 + 1).min(self.w as i32);
        if x1 <= x0 {
            return;
        }
        let mut cov = vec![0.0f32; (x1 - x0) as usize];
        const SUB: usize = 4;
        for y in y0..y1 {
            cov.iter_mut().for_each(|v| *v = 0.0);
            for s in 0..SUB {
                let sy = y as f32 + (s as f32 + 0.5) / SUB as f32;
                let mut xs: Vec<(f32, i32)> = Vec::new();
                for i in 0..pts.len() {
                    let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                    if (a.1 <= sy) != (b.1 <= sy) {
                        let t = (sy - a.1) / (b.1 - a.1);
                        xs.push((a.0 + t * (b.0 - a.0), if b.1 > a.1 { 1 } else { -1 }));
                    }
                }
                xs.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut wind = 0;
                for k in 0..xs.len() {
                    let was = wind;
                    wind += xs[k].1;
                    if was == 0 && wind != 0 {
                        // span starts at xs[k]; find where it ends.
                        let start = xs[k].0;
                        let mut w2 = wind;
                        let mut end = start;
                        for e in &xs[k + 1..] {
                            w2 += e.1;
                            if w2 == 0 {
                                end = e.0;
                                break;
                            }
                        }
                        let (a, b) = (start.max(x0 as f32), end.min(x1 as f32));
                        let mut x = a;
                        while x < b {
                            let px = x.floor();
                            let next = (px + 1.0).min(b);
                            let i = (px as i32 - x0) as usize;
                            if i < cov.len() {
                                cov[i] += (next - x) / SUB as f32;
                            }
                            x = next;
                        }
                    }
                }
            }
            for (i, v) in cov.iter().enumerate() {
                if *v > 0.0 {
                    self.blend(x0 + i as i32, y, c, *v);
                }
            }
        }
    }

    /// A closed outline `width` wide along `pts`.
    pub fn stroke_poly(&mut self, pts: &[(f32, f32)], c: Rgba, width: f32) {
        let hw = width.max(1.0) * 0.5;
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = (dx * dx + dy * dy).sqrt().max(1e-6);
            let (nx, ny) = (-dy / l * hw, dx / l * hw);
            let (ex, ey) = (dx / l * hw, dy / l * hw);
            self.fill_poly(
                &[
                    (a.0 - ex + nx + 0.5, a.1 - ey + ny + 0.5),
                    (b.0 + ex + nx + 0.5, b.1 + ey + ny + 0.5),
                    (b.0 + ex - nx + 0.5, b.1 + ey - ny + 0.5),
                    (a.0 - ex - nx + 0.5, a.1 - ey - ny + 0.5),
                ],
                c,
            );
        }
    }

    /// A rounded rectangle's outline as a polygon.
    pub(crate) fn rounded(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Vec<(f32, f32)> {
        let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let mut out = Vec::new();
        let corners = [(x1 - r, y0 + r, -90.0f32), (x1 - r, y1 - r, 0.0), (x0 + r, y1 - r, 90.0), (x0 + r, y0 + r, 180.0)];
        for (cx, cy, start) in corners {
            for k in 0..=6 {
                let a = (start + 15.0 * k as f32).to_radians();
                out.push((cx + r * a.cos(), cy + r * a.sin()));
            }
        }
        out
    }

    /// `image.alpha_composite(other, (x, y))`.
    pub fn composite(&mut self, other: &Picture, x: i32, y: i32) {
        // The part of `other` that lands on this picture.
        let (xa, xb) = ((-x).max(0), (self.w as i32 - x).min(other.w as i32));
        let (ya, yb) = ((-y).max(0), (self.h as i32 - y).min(other.h as i32));
        if xa >= xb {
            return;
        }
        for oy in ya..yb {
            let from = (oy as usize * other.w as usize + xa as usize) * 4;
            let to = ((y + oy) as usize * self.w as usize + (x + xa) as usize) * 4;
            let n = (xb - xa) as usize * 4;
            let row = &other.px[from..from + n];
            if row.chunks_exact(4).all(|c| c[3] == 255) {
                self.px[to..to + n].copy_from_slice(row);
                continue;
            }
            for (ox, c) in (xa..xb).zip(row.chunks_exact(4)) {
                if c[3] > 0 {
                    self.blend(x + ox, y + oy, [c[0], c[1], c[2], c[3]], 1.0);
                }
            }
        }
    }

    /// `_fit_image`: resized to `w` x `h` (bilinear).
    pub fn resized(&self, w: u32, h: u32) -> Picture {
        let (w, h) = (w.max(1), h.max(1));
        let img = image::RgbaImage::from_raw(self.w, self.h, self.px.clone()).expect("picture size");
        let out = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
        Picture { w, h, px: out.into_raw() }
    }

    /// A Gaussian-like blur (three box passes) of radius `r`, alpha
    /// weighted.
    pub fn blurred(&self, r: f32) -> Picture {
        let (w, h) = (self.w as usize, self.h as usize);
        // Premultiplied floats.
        let mut buf: Vec<[f32; 4]> = self
            .px
            .chunks_exact(4)
            .map(|p| {
                let a = p[3] as f32 / 255.0;
                [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, p[3] as f32]
            })
            .collect();
        let k = ((r * 0.8).round() as usize).max(1);
        let mut tmp = buf.clone();
        for _ in 0..3 {
            for (len, stride, count, outer) in [(w, 1usize, h, w), (h, w, w, 1usize)] {
                for line in 0..count {
                    let base = line * outer;
                    let mut acc = [0.0f32; 4];
                    let n = (2 * k + 1) as f32;
                    let at = |i: isize| -> usize { base + (i.clamp(0, len as isize - 1) as usize) * stride };
                    for i in -(k as isize)..=(k as isize) {
                        let p = buf[at(i)];
                        for c in 0..4 {
                            acc[c] += p[c];
                        }
                    }
                    for i in 0..len as isize {
                        let o = at(i);
                        for c in 0..4 {
                            tmp[o][c] = acc[c] / n;
                        }
                        let (add, sub) = (buf[at(i + k as isize + 1)], buf[at(i - k as isize)]);
                        for c in 0..4 {
                            acc[c] += add[c] - sub[c];
                        }
                    }
                }
                std::mem::swap(&mut buf, &mut tmp);
            }
        }
        let px = buf
            .iter()
            .flat_map(|p| {
                let a = p[3] / 255.0;
                let un = |v: f32| if a > 0.0 { (v / a).round().clamp(0.0, 255.0) as u8 } else { 0 };
                [un(p[0]), un(p[1]), un(p[2]), p[3].round().clamp(0.0, 255.0) as u8]
            })
            .collect();
        Picture { w: self.w, h: self.h, px }
    }

    /// Every pixel's alpha times `k`.
    fn fade(&mut self, k: f32) {
        for p in self.px.chunks_exact_mut(4) {
            p[3] = (p[3] as f32 * k).min(255.0) as u8;
        }
    }
}

/// The fonts, pictures and assets the bakes read.
pub struct Baker {
    /// The last map's picture shown ([`Baker::map_picture`]): whose, how
    /// large, and it.
    map_picture: (String, [u32; 2], Option<Arc<Picture>>),
    /// The characters to choose by are left out: they are drawn over the
    /// picture, walking ([`crate::look_tile`]).
    pub alive: bool,
    assets: Assets,
    fonts: HashMap<String, Option<FontArc>>,
    /// The set of archives `fonts` is of: a package played brings its own.
    fonts_of: u64,
    /// Shared with this one's [`Baker::sharing`]s.
    images: Images,
    /// The clock GIFs are drawn at.
    pub now: f64,
    /// Pixels to a unit of the canvas, for a GUI on the player's screen;
    /// else one, or less for a canvas over [`gui::MAX_BAKE_SIDE`].
    pub scale: Option<f32>,
    /// Split-flap cells by character, colours and size (a turning board is
    /// drawn again every frame).
    flaps: HashMap<(char, [u8; 3], [u8; 3], u32, u32), Picture>,
}

/// `_colour(value, default)`.
fn colour(v: Option<&Value>, default: [u8; 3]) -> [u8; 3] {
    gui::colour(v, default)
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [0, 1, 2].map(|k| (a[k] as f32 + (b[k] as f32 - a[k] as f32) * t).round() as u8)
}

fn num(v: Option<&Value>, default: f64, low: f64, high: f64) -> f32 {
    gui::number(v, default, Some(low), Some(high)) as f32
}

fn text_of(e: &Map, key: &str) -> String {
    match e.get(key) {
        Some(Value::Str(s)) => s.to_string(),
        Some(v) if v.truthy() => fio_geometry::py::py_str(v),
        _ => String::new(),
    }
}

/// The elements of `layout` that move (`is_animated`), drawn each with its
/// own picture; none on a GUI that is off. A split-flap board does not.
pub fn moving_elements(layout: &Map) -> Vec<u32> {
    if !layout.get("enabled").is_none_or(Value::truthy) {
        return Vec::new();
    }
    let elements = gui::elements(layout).iter().enumerate();
    let moving = elements.filter(|(_, e)| {
        e.as_object()
            .is_some_and(|e| gui_edit::is_animated(e) && gui::kind_of(e) != "flapboard")
    });
    moving.map(|(i, _)| i as u32).collect()
}

/// A split-flap board's flaps' colour and its ink.
pub fn flap_colours(e: &Map) -> ([u8; 3], [u8; 3]) {
    (colour(e.get("flap_colour"), FLAP), colour(e.get("ink"), FLAP_INK))
}

/// The line under a terminal's character, for its name.
pub const TILE_LINE: f32 = 26.0;

/// A terminal's colour, as egui has colours.
pub fn ink_of(layout: &Map) -> egui::Color32 {
    let [r, g, b] = Baker::phosphor(layout).0;
    egui::Color32::from_rgb(r, g, b)
}

/// A button's border, as egui has colours.
pub fn border_of(e: &Map) -> egui::Color32 {
    let [r, g, b] = colour(e.get("border"), DEFAULT_BUTTON_BORDER);
    egui::Color32::from_rgb(r, g, b)
}

/// What the picture of a map begins with, as a GUI's background.
const MAPS: &str = "maps/";

/// The picture beside a map in `folder`, where the person keeps their own, by
/// what it would be called in Fio's: `maps/hall.png`.
fn own_picture(folder: &std::path::Path, name: &str) -> Option<Vec<u8>> {
    let file = name.strip_prefix(MAPS).filter(|f| fio_format::user_files::inside(f))?;
    let picture = fio_format::package::MAP_PICTURES.iter().any(|end| file.ends_with(end));
    picture.then(|| std::fs::read(folder.join(file)).ok()).flatten()
}

/// The middle of `p`, as large as it can be in the shape of `w` by `h`, that
/// large.
fn covering(p: &Picture, w: u32, h: u32) -> Picture {
    let (pw, ph) = (u64::from(p.w), u64::from(p.h));
    let cw = (ph * u64::from(w) / u64::from(h)).clamp(1, pw) as u32;
    let ch = (pw * u64::from(h) / u64::from(w)).clamp(1, ph) as u32;
    let (x, y) = ((p.w - cw) / 2, (p.h - ch) / 2);
    let mut part = Picture::new(cw, ch, [0; 4]);
    for row in 0..ch {
        let from = (((y + row) * p.w + x) * 4) as usize;
        let to = (row * cw * 4) as usize;
        let n = cw as usize * 4;
        part.px[to..to + n].copy_from_slice(&p.px[from..from + n]);
    }
    part.resized(w, h)
}

fn terminal_font(layout: &Map) -> String {
    match layout.get("terminal_font") {
        Some(v) if v.truthy() => fio_geometry::py::py_str(v),
        _ => TERMINAL_FONT.to_string(),
    }
}

/// The colour behind a GUI, as see-through as the layout has it.
pub fn backdrop(layout: &Map) -> Rgba {
    let c = colour(layout.get("background_colour"), DEFAULT_BACKGROUND);
    [c[0], c[1], c[2], opacity(layout)]
}

fn opacity(layout: &Map) -> u8 {
    (fio_sim::gui_on_screen::opacity_of(layout) * 255.0).round() as u8
}

/// Arrows that are drawn when the font has none (of Fio's own only the mono
/// has any), so high and wide to the em.
const ARROWS: [char; 4] = ['▲', '▼', '◀', '▶'];
const ARROW: f32 = 0.62;

/// Laid-out glyphs of one line.
struct Line {
    glyphs: Vec<Glyph>,
    width: f32,
    /// Those of [`ARROWS`] in it, and where; the em in pixels.
    arrows: Vec<(char, f32)>,
    em: f32,
}

impl Baker {
    pub fn new(root: &std::path::Path) -> Baker {
        Baker { map_picture: Default::default(), alive: false, assets: Assets::new(root), fonts: HashMap::new(), fonts_of: 0, images: Images::default(), now: 0.0, scale: None, flaps: HashMap::new() }
    }

    /// Another baker of this project, with the same images.
    pub fn sharing(&self) -> Baker {
        Baker { images: self.images.clone(), ..Baker::new(self.assets.root()) }
    }

    /// The GIFs `layout` shows.
    pub fn films(&mut self, layout: &Map, views: &[ElementView]) -> Vec<Arc<Playing>> {
        let names = crate::gui_film::names(layout, views);
        names.iter().filter_map(|n| self.entry(n)?.film).collect()
    }

    /// `_font(name, size)`'s face: its file, else Fio UI's.
    fn font(&mut self, name: &str) -> Option<FontArc> {
        let now = fio_format::asset_archive::generation();
        if self.fonts_of != now {
            self.fonts.clear();
            self.fonts_of = now;
        }
        let name = if name.trim().is_empty() { DEFAULT_FONT } else { name.trim() };
        if let Some(f) = self.fonts.get(name) {
            return f.clone();
        }
        let root = self.assets.root().to_path_buf();
        let found = fio_sim::decal_text::load_font(&root, name, |file| FontArc::try_from_vec(self.assets.bytes(file)?).ok());
        self.fonts.insert(name.to_string(), found.clone());
        found
    }

    /// `_image(name)`: a texture under `assets/textures`; a GIF's frame at
    /// `now`, once its frames are decoded.
    fn image(&mut self, name: &str) -> Option<Arc<Picture>> {
        let e = self.entry(name)?;
        let film = e.film.as_ref().and_then(|p| p.film.get()).and_then(Option::as_ref);
        Some(film.map_or(e.first, |f| f.frames[f.at(self.now)].clone()))
    }

    /// The picture beside the map `name` (`maps/fortress`, with or without an
    /// ending; Rust only), filling `w` by `h`: what is over is cut off. None:
    /// it has no picture.
    fn map_picture(&mut self, name: &str, w: u32, h: u32) -> Option<Picture> {
        let (_, _, held) = &self.map_picture;
        if held.is_none() || (&*self.map_picture.0, self.map_picture.1) != (name, [w, h]) {
            let stem = name.strip_suffix(".json").unwrap_or(name);
            let found = [""].iter().chain(&fio_format::package::MAP_PICTURES).find_map(|end| self.image(&format!("{stem}{end}")));
            self.map_picture = (name.into(), [w, h], found.map(|p| Arc::new(covering(&p, w, h))));
        }
        self.map_picture.2.as_ref().map(|p| Picture::clone(p))
    }

    /// What an image element shows, `w` by `h`: a picture, or that of a map
    /// (`maps/fortress`; Rust only), cut to fit.
    fn fitted(&mut self, name: &str, w: u32, h: u32) -> Option<Picture> {
        if name.starts_with("maps/") {
            let ends = fio_format::package::MAP_PICTURES;
            let found = ends.iter().find_map(|end| self.image(&format!("{name}{end}")));
            return found.map(|p| covering(&p, w, h));
        }
        self.image(name).map(|p| p.resized(w, h))
    }

    /// A screen that is off, or whose image is missing: [`DARK_SCREEN`]
    /// (Rust-only, the owner's picture; Python's is one dark colour).
    fn dark(&mut self, w: u32, h: u32) -> Picture {
        let mut out = Picture::new(w, h, [6, 7, 9, 255]);
        if let Some(p) = self.image(DARK_SCREEN) {
            out.composite(&p.resized(w, h), 0, 0);
        }
        out
    }

    fn entry(&mut self, name: &str) -> Option<Entry> {
        if name.is_empty() {
            return None;
        }
        if let Some(e) = self.images.lock().expect("GUI images").get(name) {
            return e.clone();
        }
        let sprite = name.starts_with("assets/sprites/").then(|| name.to_string());
        let sprite = sprite.or_else(|| name.starts_with(MAPS).then(|| name.to_string()));
        let found = sprite
            .or_else(|| crate::textures::asset_path(name))
            .and_then(|p| self.assets.bytes(&p).or_else(|| own_picture(&crate::user_paths::user_maps_dir(), &p)))
            .and_then(|b| {
                let i = fio_sim::pictures::load(&b).ok()?.into_rgba8();
                let held = Arc::new(fio_sim::pictures::hold(i.len())?);
                let first = Arc::new(Picture { w: i.width(), h: i.height(), px: i.into_raw() });
                let gif = b.starts_with(b"GIF8");
                let film = gif.then(|| Arc::new(Playing { bytes: b.to_vec(), film: Default::default() }));
                Some(Entry { first, film, held })
            });
        self.images.lock().expect("GUI images").insert(name.to_string(), found.clone());
        found
    }

    /// Pillow's `truetype(size)`: `size` pixels to the em.
    fn scale(font: &FontArc, size: f32) -> PxScale {
        let upem = font.units_per_em().unwrap_or(1000.0);
        PxScale::from(size * font.height_unscaled() / upem)
    }

    fn layout_line(font: &FontArc, scale: PxScale, text: &str) -> Line {
        let sf = font.as_scaled(scale);
        let mut x = 0.0;
        let mut glyphs = Vec::new();
        let mut prev = None;
        let mut arrows = Vec::new();
        let em = scale.y * font.units_per_em().unwrap_or(1000.0) / font.height_unscaled();
        for ch in text.chars() {
            let id = sf.glyph_id(ch);
            if id.0 == 0 && ARROWS.contains(&ch) {
                arrows.push((ch, x));
                x += em * ARROW;
                prev = None;
                continue;
            }
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            glyphs.push(id.with_scale_and_position(scale, ab_glyph::point(x, 0.0)));
            x += sf.h_advance(id);
            prev = Some(id);
        }
        Line { glyphs, width: x, arrows, em }
    }

    /// The ink box `(left, top, right, bottom)` of a line laid out at
    /// baseline 0, or `None` for no ink.
    fn ink_box(font: &FontArc, line: &Line) -> Option<(f32, f32, f32, f32)> {
        let mut b: Option<(f32, f32, f32, f32)> = None;
        for g in &line.glyphs {
            if let Some(o) = font.outline_glyph(g.clone()) {
                let r = o.px_bounds();
                b = Some(match b {
                    None => (r.min.x, r.min.y, r.max.x, r.max.y),
                    Some(p) => (p.0.min(r.min.x), p.1.min(r.min.y), p.2.max(r.max.x), p.3.max(r.max.y)),
                });
            }
        }
        for (_, x) in &line.arrows {
            let r = (*x, -line.em * ARROW, x + line.em * ARROW, 0.0);
            b = Some(b.map_or(r, |p| (p.0.min(r.0), p.1.min(r.1), p.2.max(r.2), p.3.max(r.3))));
        }
        b
    }

    fn draw_line(pic: &mut Picture, font: &FontArc, line: &Line, x: f32, baseline: f32, c: Rgba) {
        for g in &line.glyphs {
            let mut g = g.clone();
            g.position = ab_glyph::point(g.position.x + x, g.position.y + baseline);
            if let Some(o) = font.outline_glyph(g) {
                let r = o.px_bounds();
                o.draw(|gx, gy, cov| pic.blend(r.min.x as i32 + gx as i32, r.min.y as i32 + gy as i32, c, cov));
            }
        }
        for (ch, at) in &line.arrows {
            let wide = line.em * ARROW;
            let (x0, y0, x1, y1) = (x + at, baseline - wide, x + at + wide, baseline);
            let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let three = match ch {
                '▲' => [(mx, y0), (x1, y1), (x0, y1)],
                '▼' => [(x0, y0), (x1, y0), (mx, y1)],
                '◀' => [(x0, my), (x1, y0), (x1, y1)],
                _ => [(x0, y0), (x1, my), (x0, y1)],
            };
            pic.fill_poly(&three, c);
        }
    }

    /// `_draw_text`: lines centred (or left/right) in the box, the block's
    /// ink centred down it (or from its top).
    fn draw_text(&mut self, pic: &mut Picture, b: (f32, f32, f32, f32), text: &str, font: &str, size: f32, c: Rgba, align: &str, top: bool) {
        if text.is_empty() {
            return;
        }
        let Some(f) = self.font(font) else {
            return;
        };
        let size = size.round().max(4.0);
        let scale = Self::scale(&f, size);
        let sf = f.as_scaled(scale);
        let spacing = (size * 0.2).floor().max(1.0);
        let line_h = sf.ascent() - sf.descent() + spacing;
        let lines: Vec<Line> = text.split('\n').map(|t| Self::layout_line(&f, scale, t)).collect();
        // The block's ink, lines at baselines ascent + k * line_h.
        let mut ink: Option<(f32, f32, f32, f32)> = None;
        let widest = lines.iter().map(|l| l.width).fold(0.0, f32::max);
        for (k, l) in lines.iter().enumerate() {
            if let Some(i) = Self::ink_box(&f, l) {
                let off = sf.ascent() + k as f32 * line_h;
                let i = (i.0, i.1 + off, i.2, i.3 + off);
                ink = Some(match ink {
                    None => i,
                    Some(p) => (p.0.min(i.0), p.1.min(i.1), p.2.max(i.2), p.3.max(i.3)),
                });
            }
        }
        let Some(ink) = ink else {
            return;
        };
        let (tw, th) = (widest, ink.3 - ink.1);
        let y = if top { b.1 - ink.1 } else { b.1 + ((b.3 - b.1) - th) / 2.0 - ink.1 };
        for (k, l) in lines.iter().enumerate() {
            let x = match align {
                "left" => b.0,
                "right" => b.2 - tw + (tw - l.width),
                _ => b.0 + ((b.2 - b.0) - l.width) / 2.0,
            };
            Self::draw_line(pic, &f, l, x, y + sf.ascent() + k as f32 * line_h, c);
        }
    }

    /// `bake(layout, lookup, scale)` with the layout's values resolved
    /// (`views`, [`gui::resolve`]): the screen's picture.
    pub fn bake(&mut self, layout: &Map, views: &[ElementView]) -> Picture {
        self.bake_within(layout, views, gui::MAX_BAKE_SIDE as f32)
    }

    /// [`Baker::bake`], the picture at most `side` pixels across.
    pub fn bake_within(&mut self, layout: &Map, views: &[ElementView], side: f32) -> Picture {
        let (cw, ch) = gui::canvas_size(layout);
        let scale = self.scale.unwrap_or((side / cw.max(ch) as f32).min(1.0));
        let (w, h) = (((cw as f32 * scale).round() as u32).max(1), ((ch as f32 * scale).round() as u32).max(1));
        if gui::is_terminal(layout) {
            return self.bake_terminal(layout, views, scale, w, h);
        }
        let mut pic = Picture::new(w, h, backdrop(layout));
        if !layout.get("enabled").map_or(true, Value::truthy) {
            return self.dark(w, h);
        }
        let background = text_of(layout, "background");
        if let Some(p) = self.image(&background) {
            pic.composite(&p.resized(w, h), 0, 0);
        } else if background.starts_with(MAPS) {
            if let Some(p) = self.map_picture(&background, w, h) {
                pic.composite(&p, 0, 0);
            }
        } else if !background.is_empty() {
            pic = self.dark(w, h);
        }
        for (i, e) in gui::elements(layout).iter().enumerate() {
            let (Some(e), Some(v)) = (e.as_object(), views.get(i)) else {
                continue;
            };
            if !v.shown {
                continue;
            }
            let (x, y, ew, eh) = gui::element_rect(e);
            let r = (x as f32 * scale, y as f32 * scale, (x + ew) as f32 * scale, (y + eh) as f32 * scale);
            self.draw_element(&mut pic, layout, e, v, scale, r);
        }
        let bw = num(layout.get("border_width"), 0.0, 0.0, 64.0) * scale;
        if bw >= 0.5 {
            let c = rgba(colour(layout.get("border"), [90, 160, 210]));
            pic.stroke_rect(0.0, 0.0, w as f32 - 1.0, h as f32 - 1.0, c, bw.round().max(1.0));
        }
        pic
    }

    /// A screen as the 3D view draws it: its still elements, and each moving
    /// one shown. `films`: only those of the moving ones that are GIFs.
    pub fn pictures(&mut self, layout: &Map, views: &[ElementView], films: bool) -> Shown {
        let mut stills = views.to_vec();
        let mut elements = Vec::new();
        for i in moving_elements(layout) {
            let Some(v) = views.get(i as usize).filter(|v| v.shown) else {
                continue;
            };
            stills[i as usize].shown = false;
            let plays = |b: &mut Self| {
                let e = gui::elements(layout)[i as usize].as_object();
                let name = e.filter(|e| gui::kind_of(e) == "image").map(|e| text_of(e, "image"));
                name.and_then(|n| b.entry(&n)).is_some_and(|e| e.film.is_some())
            };
            if films && !plays(self) {
                continue;
            }
            if let Some(p) = self.bake_element(layout, i as usize, v) {
                elements.push((i, Arc::new(p)));
            }
        }
        Shown { screen: Arc::new(self.bake(layout, &stills)), elements }
    }

    /// `_draw_element`.
    fn draw_element(&mut self, pic: &mut Picture, layout: &Map, e: &Map, v: &ElementView, scale: f32, r: (f32, f32, f32, f32)) {
        let (x0, y0, x1, y1) = r;
        if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
            return;
        }
        let size = num(e.get("size"), 24.0, 4.0, 512.0) * scale;
        let font = text_of(e, "font");
        match gui::kind_of(e) {
            "image" => {
                if gui::is_dice(e) {
                    return self.dice_sample(pic, v, r);
                }
                if gui::is_graph(e) {
                    pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, [10, 10, 15, 200]);
                    return pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, [80, 80, 90, 255], scale.round().max(1.0));
                }
                let name = text_of(e, "image");
                let tint = colour(e.get("tint"), [255, 255, 255]);
                if name.starts_with('@') {
                    let count = num(e.get("count"), 1.0, 1.0, 32.0) as usize;
                    if name == "@block" {
                        return;
                    }
                    symbol(pic, &name, r, rgba(tint), count);
                    return;
                }
                let Some(mut fitted) = self.fitted(&name, (x1 - x0) as u32, (y1 - y0) as u32) else {
                    if !name.is_empty() {
                        let p = self.dark((x1 - x0) as u32, (y1 - y0) as u32);
                        pic.composite(&p, x0.round() as i32, y0.round() as i32);
                        return;
                    }
                    pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, [120, 120, 130, 255], 1.0);
                    return;
                };
                if tint != [255, 255, 255] {
                    for p in fitted.px.chunks_exact_mut(4) {
                        for k in 0..3 {
                            p[k] = (p[k] as u32 * tint[k] as u32 / 255) as u8;
                        }
                    }
                }
                pic.composite(&fitted, x0.round() as i32, y0.round() as i32);
            }
            "text" => {
                if let Some(Value::Array(s)) = e.get("fill") {
                    if s.len() >= 3 {
                        pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, rgba(colour(e.get("fill"), [0, 0, 0])));
                    }
                }
                let align = text_of(e, "align");
                let align = if align.is_empty() { "center".to_string() } else { align };
                self.draw_text(pic, r, &v.text, &font, size, rgba(colour(e.get("colour"), DEFAULT_TEXT_COLOUR)), &align, false);
            }
            "button" if gui::character_of(e).is_some() => self.character(pic, e, v, scale, r, true),
            "button" => {
                let mut fill = colour(e.get("fill"), DEFAULT_BUTTON_FILL);
                let mut border = colour(e.get("border"), DEFAULT_BUTTON_BORDER);
                let mut text = colour(e.get("colour"), DEFAULT_TEXT_COLOUR);
                if gui::is_chosen_of_group(e) {
                    fill = colour(e.get("chosen_fill"), DEFAULT_HIGHLIGHT);
                    border = colour(e.get("chosen_border"), fill);
                    text = colour(e.get("chosen_colour"), [255; 3]);
                }
                if !v.enabled {
                    fill = mix(fill, DISABLED_GREY, DISABLED_MIX);
                    border = mix(border, DISABLED_GREY, DISABLED_MIX);
                    text = DISABLED_TEXT;
                }
                let line = (2.0 * scale).round().max(1.0);
                match cut_corner_outline(&text_of(e, "cut_corner"), (x0, y0, x1 - 1.0, y1 - 1.0)) {
                    Some(poly) => {
                        pic.fill_poly(&poly, rgba(fill));
                        pic.stroke_poly(&poly, rgba(border), line);
                    }
                    None => {
                        pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, rgba(fill));
                        pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, rgba(border), line);
                    }
                }
                self.draw_text(pic, r, &v.text, &font, size, rgba(text), "center", false);
            }
            "list" => {
                let fill = colour(e.get("fill"), DEFAULT_LIST_FILL);
                let border = colour(e.get("border"), DEFAULT_BUTTON_BORDER);
                let mut text = colour(e.get("colour"), DEFAULT_TEXT_COLOUR);
                let highlight = colour(e.get("highlight"), DEFAULT_HIGHLIGHT);
                if !v.enabled {
                    text = DISABLED_TEXT;
                }
                let line = (2.0 * scale).round().max(1.0);
                pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, rgba(fill));
                pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, rgba(border), line);
                let row_h = gui::list_row_height(e, Some(layout)) as f32 * scale;
                let selected = e.get("selected").and_then(gui::float_of).unwrap_or(-1.0) as i64;
                for (row, item) in v.items.iter().enumerate() {
                    let top = y0 + 3.0 * scale + row as f32 * row_h;
                    if top + row_h > y1 + 0.5 {
                        break;
                    }
                    if row as i64 == selected {
                        pic.fill_rect(x0 + 2.0 * scale, top, x1 - 2.0 * scale - 1.0, top + row_h - 1.0, rgba(highlight));
                    }
                    self.draw_text(pic, (x0 + 10.0 * scale, top, x1 - 8.0 * scale, top + row_h), item, &font, size, rgba(text), "left", false);
                }
            }
            "flapboard" => self.draw_flapboard(pic, e, v, r),
            gui::BAR if gui::is_slider(e) => {
                let low = num(e.get("low"), 0.0, 0.0, 100.0) * 10.0;
                let bar = colour(e.get(if f32::from(v.level) < low { "low_colour" } else { "colour" }), [90, 200, 90]);
                let back = colour(e.get("fill"), DEFAULT_LIST_FILL);
                let border = colour(e.get("border"), DEFAULT_BUTTON_BORDER);
                draw_slider(pic, e, v.level, r, (2.0 * scale).round().max(1.0), [rgba(bar), rgba(back), rgba(border)]);
            }
            gui::BAR => {
                let low = num(e.get("low"), 0.0, 0.0, 100.0) * 10.0;
                let bar = match f32::from(v.level) <= low {
                    true => colour(e.get("low_colour"), [220, 60, 50]),
                    false => colour(e.get("colour"), [90, 200, 90]),
                };
                pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, rgba(colour(e.get("fill"), DEFAULT_LIST_FILL)));
                let line = (2.0 * scale).round().max(1.0);
                draw_bar(pic, e, v.level, (x0 + line, y0 + line, x1 - line, y1 - line), line, rgba(bar));
                pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, rgba(colour(e.get("border"), DEFAULT_BUTTON_BORDER)), line);
            }
            _ => {}
        }
    }

    /// A character's name in its button's font, white; on a terminal in the
    /// terminal's font and colour. `high` pixels high.
    pub fn tile_name(&mut self, layout: &Map, e: &Map, text: &str, high: u32) -> Picture {
        let (font, ink) = match gui::is_terminal(layout) {
            true => (terminal_font(layout), Self::phosphor(layout).0),
            false => (text_of(e, "font"), [255; 3]),
        };
        let size = high as f32 * 0.95;
        let wide = self.font(&font).map_or(0.0, |f| Self::layout_line(&f, Self::scale(&f, size.round().max(4.0)), text).width);
        let mut pic = Picture::new(wide.ceil() as u32 + 4, high.max(1), [0, 0, 0, 0]);
        let r = (0.0, 0.0, pic.w as f32, pic.h as f32);
        self.term_text(&mut pic, r, text, &font, size, rgba(ink), "center", true);
        pic
    }

    /// A character to choose by, standing still: as [`look_tile::paint`] has it.
    fn character(&mut self, pic: &mut Picture, e: &Map, v: &ElementView, scale: f32, (x0, y0, x1, y1): (f32, f32, f32, f32), named: bool) {
        if self.alive {
            return;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let [r, g, b] = look_tile::BACK;
        let mut tile = Picture::new(w as u32, h as u32, [r, g, b, 255]);
        let round = look_tile::ROOM[0] * scale;
        let letters = num(e.get("size"), 24.0, 4.0, 512.0);
        let under = if named { look_tile::room_for(letters) * scale } else { round };
        let who = crate::monster_looks::Look::named(gui::character_of(e).unwrap_or_default());
        let who = who.or_plain(|p| self.assets.exists(p));
        let (aw, ah) = (w - 2.0 * round, h - round - under);
        if let Some(img) = who.portrait(self.assets.root(), "idle", look_tile::PORTRAIT, false) {
            let src = Picture { w: img.width(), h: img.height(), px: img.into_raw() };
            let fit = (aw / src.w as f32).min(ah / src.h as f32);
            let (pw, ph) = (src.w as f32 * fit, src.h as f32 * fit);
            if pw >= 1.0 && ph >= 1.0 {
                let at = |room: f32, of: f32| (round + (room - of) * 0.5).round() as i32;
                tile.composite(&src.resized(pw as u32, ph as u32), at(aw, pw), at(ah, ph));
            }
        }
        let font = text_of(e, "font");
        let size = letters * scale;
        let text = if named { &*v.text } else { "" };
        self.draw_text(&mut tile, (0.0, h - under, w, h - 2.0 * scale), text, &font, size, [255; 4], "center", false);
        let chosen = gui::flag(e, gui::CHOSEN, false);
        let frame = if chosen { colour(e.get("border"), DEFAULT_BUTTON_BORDER) } else { [70, 80, 98] };
        let line = if chosen { 3.0 } else { 2.0 };
        tile.stroke_rect(0.0, 0.0, w - 1.0, h - 1.0, rgba(frame), (line * scale).round().max(1.0));
        if !chosen {
            tile.fade(look_tile::FAINT[0]);
        }
        pic.composite(&tile, x0.round() as i32, y0.round() as i32);
    }

    /// Where dice will fall, in the editor. In Play they are drawn over the
    /// picture ([`crate::dice_draw`]).
    fn dice_sample(&mut self, pic: &mut Picture, v: &ElementView, (x0, y0, x1, y1): (f32, f32, f32, f32)) {
        if v.dice != Some(gui::Shown::Sample) {
            return;
        }
        let Some(p) = self.image(fio_entities::dice::DICE_SPRITE) else {
            return;
        };
        let side = (x1 - x0).min(y1 - y0);
        let small = p.resized((side as u32).max(1), (side as u32).max(1));
        pic.composite(&small, ((x0 + x1 - side) / 2.0).round() as i32, ((y0 + y1 - side) / 2.0).round() as i32);
    }

    /// `_draw_flapboard` at rest: the housing and each cell's character on
    /// its flap (drawn with Fio UI Bold, not the boards' stroke font).
    fn draw_flapboard(&mut self, pic: &mut Picture, e: &Map, v: &ElementView, r: (f32, f32, f32, f32)) {
        let n = |k: &str, d: f64, lo: f64, hi: f64| num(e.get(k), d, lo, hi) as usize;
        let (rows, cols) = (n("rows", 6.0, 1.0, 32.0), n("cols", 24.0, 1.0, 96.0));
        let align = text_of(e, "align").to_lowercase();
        let (flap, ink) = flap_colours(e);
        let (x0, y0, x1, y1) = r;
        pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, rgba(colour(e.get("housing"), HOUSING)));
        let text = v.text.replace('\r', "").replace('|', "\n");
        let lines: Vec<&str> = text.split('\n').collect();
        let (cw, chh) = ((x1 - x0) / cols as f32, (y1 - y0) / rows as f32);
        let (gx, gy) = (cw * CELL_GAP.0, chh * CELL_GAP.1);
        for row in 0..rows {
            let mut line: Vec<char> = lines
                .get(row)
                .map(|l| l.chars().map(|c| c.to_ascii_uppercase()).map(|c| if DRUM.contains(c) { c } else { ' ' }).collect())
                .unwrap_or_default();
            line.truncate(cols);
            let pad = match align.as_str() {
                "center" => (cols - line.len()) / 2,
                "right" => cols - line.len(),
                _ => 0,
            };
            for col in 0..cols {
                let ch = if col >= pad { line.get(col - pad).copied().unwrap_or(' ') } else { ' ' };
                let (cx, cy) = (x0 + col as f32 * cw + gx, y0 + row as f32 * chh + gy);
                let (w, h) = (cw - 2.0 * gx, chh - 2.0 * gy);
                if w < 2.0 || h < 2.0 {
                    continue;
                }
                let (tw, th) = (w.round().max(1.0) as u32, h.round().max(1.0) as u32);
                if self.flaps.len() > 1024 {
                    self.flaps.clear();
                }
                let tile = self.flaps.entry((ch, flap, ink, tw, th)).or_insert_with(|| crate::gui_flap::glyph_tile(ch, flap, ink, tw, th));
                pic.composite(tile, cx.round() as i32, cy.round() as i32);
            }
        }
    }

    // -- the terminal style ---------------------------------------------------

    /// `phosphor(layout)`: a terminal's `(ink, glass)` colours.
    pub fn phosphor(layout: &Map) -> ([u8; 3], [u8; 3]) {
        match layout.get("phosphor").map(fio_geometry::py::py_str).map(|s| s.to_lowercase()).as_deref() {
            Some("amber") => AMBER,
            _ => GREEN,
        }
    }

    /// `_ink(layout, element, key, dim)`.
    fn ink(layout: &Map, e: &Map, key: &str, dim: f32) -> Rgba {
        let (ink, _) = Self::phosphor(layout);
        let value = colour(e.get(key), DEFAULT_TEXT_COLOUR);
        let level = *value.iter().max().unwrap() as f32 / 255.0;
        let level = level.clamp(0.33, 1.0) * dim;
        [ink[0], ink[1], ink[2]].map(|c| (c as f32 * level).round() as u8).into_rgba()
    }

    /// `_wrap(text, font, width)`.
    fn wrap(f: &FontArc, scale: PxScale, text: &str, width: f32) -> Vec<String> {
        let len = |s: &str| Self::layout_line(f, scale, s).width;
        let mut lines = Vec::new();
        for para in text.split('\n') {
            let mut line = String::new();
            for word in para.split(' ') {
                let trial = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if len(&trial) <= width || line.is_empty() {
                    line = trial;
                    while len(&line) > width && line.chars().count() > 1 {
                        let chars: Vec<char> = line.chars().collect();
                        let mut cut = chars.len();
                        while cut > 1 && len(&chars[..cut].iter().collect::<String>()) > width {
                            cut -= 1;
                        }
                        lines.push(chars[..cut].iter().collect());
                        line = chars[cut..].iter().collect();
                    }
                } else {
                    lines.push(std::mem::take(&mut line));
                    line = word.to_string();
                }
            }
            lines.push(line);
        }
        lines
    }

    /// `_term_text`.
    #[allow(clippy::too_many_arguments)]
    fn term_text(&mut self, pic: &mut Picture, b: (f32, f32, f32, f32), text: &str, font: &str, size: f32, c: Rgba, align: &str, middle: bool) {
        let (x0, y0, x1, y1) = b;
        if text.is_empty() || x1 - x0 < 2.0 {
            return;
        }
        let Some(f) = self.font(font) else {
            return;
        };
        let scale = Self::scale(&f, size.round().max(4.0));
        let sf = f.as_scaled(scale);
        let line_h = size * gui::TERMINAL_LINE as f32;
        let lines = Self::wrap(&f, scale, text, x1 - x0);
        let mut y = if middle { y0 + ((y1 - y0) - line_h * lines.len() as f32) / 2.0 } else { y0 };
        for l in lines {
            if y + line_h > y1 + line_h * 0.35 {
                break;
            }
            let laid = Self::layout_line(&f, scale, &l);
            let x = match align {
                "right" => x1 - laid.width,
                "center" => x0 + ((x1 - x0) - laid.width) / 2.0,
                _ => x0,
            };
            Self::draw_line(pic, &f, &laid, x, y - size * 0.04 + sf.ascent(), c);
            y += line_h;
        }
    }

    /// `_with_glow`'s two halos of `ink`, the wide one first.
    fn glow(ink: &Picture, layout: &Map, scale: f32) -> (Picture, Picture) {
        let radius = (gui::terminal_size(layout) as f32 * scale * 0.12).max(1.0);
        let mut wide = ink.blurred(radius * 4.0);
        wide.fade(0.45);
        let mut glow = ink.blurred(radius);
        glow.fade(0.9);
        (wide, glow)
    }

    /// `bake_element(layout, element, lookup)`: element `index` alone on
    /// transparency, the size of its rectangle (an animated element's
    /// picture: whoever shows it moves it). `None` for an empty one.
    pub fn bake_element(&mut self, layout: &Map, index: usize, view: &ElementView) -> Option<Picture> {
        let e = gui::elements(layout).get(index)?.as_object()?;
        let (cw, ch) = gui::canvas_size(layout);
        let scale = self.scale.unwrap_or((gui::MAX_BAKE_SIDE as f32 / cw.max(ch) as f32).min(1.0));
        let (_, _, ew, eh) = gui::element_rect(e);
        let side = |v: f64| (v as f32 * scale).round();
        let (w, h) = (side(ew), side(eh));
        // An element larger than the largest canvas is not drawn whole.
        if w < 1.0 || h < 1.0 || w > 4096.0 || h > 4096.0 {
            return None;
        }
        let mut pic = Picture::new(w as u32, h as u32, [0, 0, 0, 0]);
        let r = (0.0, 0.0, w, h);
        if !gui::is_terminal(layout) {
            self.draw_element(&mut pic, layout, e, view, scale, r);
            return Some(pic);
        }
        self.draw_terminal_element(&mut pic, layout, e, view, scale, r);
        let (mut out, glow) = Self::glow(&pic, layout, scale);
        out.composite(&glow, 0, 0);
        out.composite(&pic, 0, 0);
        Some(out)
    }

    fn bake_terminal(&mut self, layout: &Map, views: &[ElementView], scale: f32, w: u32, h: u32) -> Picture {
        let (ink_rgb, glass) = Self::phosphor(layout);
        let alpha = opacity(layout);
        // `_terminal_glass`: the glass's tint, darker toward its edges, a
        // fine grain (a fixed hash here, not numpy's generator).
        let mut pic = Picture::new(w, h, [0, 0, 0, 255]);
        for y in 0..h {
            for x in 0..w {
                let ys = (y as f32 + 0.5) / h as f32 * 2.0 - 1.0;
                let xs = (x as f32 + 0.5) / w as f32 * 2.0 - 1.0;
                let r2 = xs * xs * 0.55 + ys * ys * 0.75;
                let shade = (1.25 - r2).clamp(0.35, 1.25);
                let n = ((x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663)) % 1000) as f32 / 1000.0;
                let grain = (n - 0.5) * 6.0;
                let c = glass.map(|g| (g as f32 * shade + grain).clamp(0.0, 255.0) as u8);
                pic.put(x as i32, y as i32, [c[0], c[1], c[2], alpha]);
            }
        }
        if layout.get("enabled").map_or(true, Value::truthy) {
            let mut ink = Picture::new(w, h, [0, 0, 0, 0]);
            let background = text_of(layout, "background");
            let held = self.image(&background);
            if held.is_none() && !background.is_empty() {
                pic = self.dark(w, h);
            }
            if let Some(p) = held {
                let mut p = p.resized(w, h);
                for px in p.px.chunks_exact_mut(4) {
                    let grey = (px[0] as u32 * 299 + px[1] as u32 * 587 + px[2] as u32 * 114) / 1000;
                    for k in 0..3 {
                        px[k] = (grey * ink_rgb[k] as u32 / 255 * 4 / 10) as u8;
                    }
                    px[3] = 255;
                }
                ink.composite(&p, 0, 0);
            }
            for (i, e) in gui::elements(layout).iter().enumerate() {
                let (Some(e), Some(v)) = (e.as_object(), views.get(i)) else {
                    continue;
                };
                if !v.shown {
                    continue;
                }
                let (x, y, ew, eh) = gui::element_rect(e);
                let r = (x as f32 * scale, y as f32 * scale, (x + ew) as f32 * scale, (y + eh) as f32 * scale);
                self.draw_terminal_element(&mut ink, layout, e, v, scale, r);
            }
            let (wide, glow) = Self::glow(&ink, layout, scale);
            pic.composite(&wide, 0, 0);
            pic.composite(&glow, 0, 0);
            pic.composite(&ink, 0, 0);
        } else {
            pic = self.dark(w, h);
        }
        self.bezel(&mut pic, layout, scale);
        pic
    }

    fn draw_terminal_element(&mut self, pic: &mut Picture, layout: &Map, e: &Map, v: &ElementView, scale: f32, r: (f32, f32, f32, f32)) {
        let (x0, y0, x1, y1) = r;
        if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
            return;
        }
        let (_, glass) = Self::phosphor(layout);
        let line = (1.5 * scale).round().max(1.0);
        let char_w = gui::terminal_size(layout) as f32 * scale * gui::TERMINAL_ADVANCE as f32;
        let pad = char_w * 0.6;
        let font = terminal_font(layout);
        let size = gui::text_size(layout, e) as f32 * scale;
        let align = |d: &str| {
            let a = text_of(e, "align");
            if a.is_empty() {
                d.to_string()
            } else {
                a
            }
        };
        match gui::kind_of(e) {
            "image" => {
                if gui::is_dice(e) {
                    return self.dice_sample(pic, v, r);
                }
                if gui::is_graph(e) {
                    pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, [10, 10, 15, 200]);
                    return pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, [80, 80, 90, 255], scale.round().max(1.0));
                }
                let name = text_of(e, "image");
                let fill = Self::ink(layout, e, "tint", 1.0);
                if name == "@block" {
                    pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, fill);
                } else if name.starts_with('@') {
                    symbol(pic, &name, r, fill, num(e.get("count"), 1.0, 1.0, 32.0) as usize);
                } else if let Some(src) = self.image(&name) {
                    let mut p = src.resized((x1 - x0) as u32, (y1 - y0) as u32);
                    let own = e.get(gui::OWN_COLOURS).is_some_and(Value::truthy);
                    for px in p.px.chunks_exact_mut(4).filter(|_| !own) {
                        let grey = (px[0] as u32 * 299 + px[1] as u32 * 587 + px[2] as u32 * 114) / 1000;
                        for k in 0..3 {
                            px[k] = (grey * fill[k] as u32 / 255) as u8;
                        }
                    }
                    pic.composite(&p, x0.round() as i32, y0.round() as i32);
                } else if !name.is_empty() {
                    let p = self.dark((x1 - x0) as u32, (y1 - y0) as u32);
                    pic.composite(&p, x0.round() as i32, y0.round() as i32);
                } else {
                    pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, fill, line);
                }
            }
            "text" => {
                let mut fill = Self::ink(layout, e, "colour", 1.0);
                let mut b = r;
                if e.get("inverse").is_some_and(Value::truthy) {
                    pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, fill);
                    fill = rgba(glass);
                    b = (x0 + pad, y0, x1 - pad, y1);
                }
                if e.get("frame").is_some_and(Value::truthy) {
                    pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, fill, line);
                    b = (x0 + pad, y0 + pad * 0.6, x1 - pad, y1 - pad * 0.6);
                }
                let single = !v.text.contains('\n')
                    && self.font(&font).is_some_and(|f| Self::layout_line(&f, Self::scale(&f, size.round().max(4.0)), &v.text).width <= b.2 - b.0);
                self.term_text(pic, b, &v.text, &font, size, fill, &align("left"), single);
            }
            "button" if gui::character_of(e).is_some() => {
                let under = TILE_LINE * scale;
                self.character(pic, e, v, scale, (x0, y0, x1, y1 - under), false);
                if !self.alive {
                    let name = self.tile_name(layout, e, &v.text, under as u32);
                    let x = (x0 + x1 - name.w as f32) * 0.5;
                    pic.composite(&name, x.round() as i32, (y1 - under).round() as i32);
                }
            }
            "button" => {
                let fill = Self::ink(layout, e, "colour", if v.enabled { 1.0 } else { 0.38 });
                pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, fill, line);
                let tick = (char_w * 0.35).max(2.0);
                let my = (y0 + y1) / 2.0;
                pic.fill_rect(x0 - tick, my - line / 2.0, x0, my + line / 2.0 - 1.0, fill);
                pic.fill_rect(x1 - 1.0, my - line / 2.0, x1 - 1.0 + tick, my + line / 2.0 - 1.0, fill);
                let mut ink = fill;
                if gui::is_chosen_of_group(e) {
                    pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, fill);
                    ink = rgba(glass);
                }
                self.term_text(pic, (x0 + pad, y0, x1 - pad, y1), &v.text, &font, size, ink, &align("center"), true);
            }
            "list" => {
                let fill = Self::ink(layout, e, "colour", if v.enabled { 1.0 } else { 0.38 });
                let top_pad = gui::list_top(e, Some(layout)) as f32 * scale;
                let framed = e.get("frame").is_some_and(Value::truthy);
                if framed {
                    pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, fill, line);
                }
                let row_h = gui::list_row_height(e, Some(layout)) as f32 * scale;
                let selected = e.get("selected").and_then(gui::float_of).unwrap_or(-1.0) as i64;
                let inset = if framed { 2.0 * scale } else { 0.0 };
                for (row, item) in v.items.iter().enumerate() {
                    let top = y0 + top_pad + row as f32 * row_h;
                    if top + row_h > y1 + 0.5 {
                        break;
                    }
                    let mut c = fill;
                    if row as i64 == selected {
                        pic.fill_rect(x0 + inset, top, x1 - inset - 1.0, top + row_h - 1.0, fill);
                        c = rgba(glass);
                    }
                    self.term_text(pic, (x0 + pad, top, x1 - pad, top + row_h), item, &font, size, c, "left", true);
                }
            }
            "flapboard" => self.draw_flapboard(pic, e, v, r),
            gui::BAR if gui::is_slider(e) => {
                let fill = Self::ink(layout, e, "colour", 1.0);
                draw_slider(pic, e, v.level, r, line, [fill, rgba(glass), fill]);
            }
            gui::BAR => {
                let fill = Self::ink(layout, e, "colour", 1.0);
                pic.stroke_rect(x0, y0, x1 - 1.0, y1 - 1.0, fill, line);
                let gap = 2.0 * line;
                draw_bar(pic, e, v.level, (x0 + gap, y0 + gap, x1 - gap, y1 - gap), gap, fill);
            }
            _ => {}
        }
    }

    /// `_draw_bezel` (simplified: the plastic lit from above, a dark lip
    /// round the rounded glass; Pillow's blurred inner shadow is a band).
    fn bezel(&mut self, pic: &mut Picture, layout: &Map, scale: f32) {
        if !layout.get("bezel").map_or(true, Value::truthy) {
            return;
        }
        let (cw, ch) = gui::canvas_size(layout);
        let m = cw.min(ch) as f32 * BEZEL_FRACTION * scale;
        if m < 1.0 {
            return;
        }
        let (w, h) = (pic.w as f32, pic.h as f32);
        let base = colour(layout.get("bezel_colour"), DEFAULT_BEZEL_COLOUR);
        let radius = m * 1.1;
        let glass = Picture::rounded(m, m, w - 1.0 - m, h - 1.0 - m, radius);
        // Inside the glass's outline (convex): what the bezel leaves.
        let inside = |x: f32, y: f32| {
            let n = glass.len();
            (0..n).all(|i| {
                let (a, b) = (glass[i], glass[(i + 1) % n]);
                (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0) >= 0.0
            })
        };
        for y in 0..pic.h {
            let ramp = 1.35 + (0.7 - 1.35) * (y as f32 / (h - 1.0).max(1.0));
            let c = base.map(|b| (b as f32 * ramp).clamp(0.0, 255.0) as u8);
            for x in 0..pic.w {
                if !inside(x as f32 + 0.5, y as f32 + 0.5) {
                    pic.put(x as i32, y as i32, [c[0], c[1], c[2], 255]);
                }
            }
        }
        pic.stroke_poly(&glass, [0, 0, 0, 120], (m * 0.35).max(1.0));
        let lip = (m * 0.08).round().max(1.0);
        pic.stroke_poly(&glass, [8, 8, 8, 255], lip);
        let top = base.map(|b| (b as f32 * 1.8).min(255.0) as u8);
        pic.fill_rect(radius * 0.5, 1.0, w - radius * 0.5, lip, rgba(top));
        pic.stroke_rect(0.0, 0.0, w - 1.0, h - 1.0, [12, 12, 12, 255], lip);
    }
}

trait IntoRgba {
    fn into_rgba(self) -> Rgba;
}
impl IntoRgba for [u8; 3] {
    fn into_rgba(self) -> Rgba {
        rgba(self)
    }
}

/// `cut_corner_outline(corner, box)`.
/// `SCANLINE_PERIOD`: a terminal's scanlines, canvas pixels apart.
pub const SCANLINE_PERIOD: f64 = 3.0;

/// `glass_rect(layout)`: a terminal's glass inside its bezel, `(x, y, w,
/// h)` in canvas pixels (the whole canvas for a modern GUI).
pub fn glass_rect(layout: &Map) -> (f64, f64, f64, f64) {
    let (cw, ch) = gui::canvas_size(layout);
    let (cw, ch) = (cw as f64, ch as f64);
    let bezel = gui::is_terminal(layout) && layout.get("bezel").map_or(true, Value::truthy);
    let m = if bezel { cw.min(ch) * 0.045 } else { 0.0 };
    (m, m, (cw - 2.0 * m).max(1.0), (ch - 2.0 * m).max(1.0))
}

pub fn cut_corner_outline(corner: &str, b: (f32, f32, f32, f32)) -> Option<Vec<(f32, f32)>> {
    let (x0, y0, x1, y1) = b;
    let c = ((x1 - x0).min(y1 - y0) * gui::CUT_CORNER_FRACTION as f32).max(1.0);
    Some(match corner.to_lowercase().as_str() {
        "top_left" => vec![(x0 + c, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0 + c)],
        "top_right" => vec![(x0, y0), (x1 - c, y0), (x1, y0 + c), (x1, y1), (x0, y1)],
        "bottom_right" => vec![(x0, y0), (x1, y0), (x1, y1 - c), (x1 - c, y1), (x0, y1)],
        "bottom_left" => vec![(x0, y0), (x1, y0), (x1, y1), (x0 + c, y1), (x0, y1 - c)],
        _ => return None,
    })
}

/// A bar's `level` over `r`: a length of it, or the `parts` it lights, `gap`
/// apart.
fn draw_bar(pic: &mut Picture, e: &Map, level: u16, r: (f32, f32, f32, f32), gap: f32, c: Rgba) {
    let (w, h) = (r.2 - r.0, r.3 - r.1);
    if level == 0 || w < 1.0 || h < 1.0 {
        return;
    }
    let share = f32::from(level) / f32::from(gui::BAR_STEPS);
    let way = text_of(e, "way");
    // From `a` to `b` of the way it fills, in pixels.
    let long = if matches!(way.as_str(), "up" | "down") { h } else { w };
    let mut fill = |a: f32, b: f32| {
        let (x0, y0, x1, y1) = match way.as_str() {
            "left" => (r.2 - b, r.1, r.2 - a, r.3),
            "up" => (r.0, r.3 - b, r.2, r.3 - a),
            "down" => (r.0, r.1 + a, r.2, r.1 + b),
            _ => (r.0 + a, r.1, r.0 + b, r.3),
        };
        pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, c);
    };
    let parts = num(e.get("parts"), 0.0, 0.0, 100.0).floor();
    // (Parts too small to tell apart are one length.)
    let each = (long + gap) / parts.max(1.0);
    if parts < 1.0 || each - gap < 1.0 {
        return fill(0.0, (long * share).max(1.0));
    }
    for k in 0..(share * parts - 1e-3).ceil() as u32 {
        let a = k as f32 * each;
        fill(a, a + each - gap);
    }
}

/// A bar the player drags: a thin track, and a handle whose middle is at its
/// value ([`gui::HANDLE`]). `colours`: the bar, behind it, its border.
fn draw_slider(pic: &mut Picture, e: &Map, level: u16, r: (f32, f32, f32, f32), line: f32, [bar, back, border]: [Rgba; 3]) {
    let way = text_of(e, "way");
    let upright = matches!(way.as_str(), "up" | "down");
    let (long, thick) = if upright { (r.3 - r.1, r.2 - r.0) } else { (r.2 - r.0, r.3 - r.1) };
    // From `a` to `b` of the way it fills, `off` in from its sides.
    let part = |a: f32, b: f32, off: f32| match way.as_str() {
        "left" => (r.2 - b, r.1 + off, r.2 - a, r.3 - off),
        "up" => (r.0 + off, r.3 - b, r.2 - off, r.3 - a),
        "down" => (r.0 + off, r.1 + a, r.2 - off, r.1 + b),
        _ => (r.0 + a, r.1 + off, r.0 + b, r.3 - off),
    };
    let half = thick * gui::HANDLE as f32;
    // (A bar with anything in it at all is never at nought.)
    let share = if level <= 1 { 0.0 } else { f32::from(level) / f32::from(gui::BAR_STEPS) };
    let at = half + share * (long - 2.0 * half).max(0.0);
    let off = thick * 0.3;
    let mut fill = |(x0, y0, x1, y1): (f32, f32, f32, f32), c: Rgba| pic.fill_rect(x0, y0, x1 - 1.0, y1 - 1.0, c);
    fill(part(0.0, long, off), border);
    fill(part(line, long - line, off + line), back);
    fill(part(line, at, off + line), bar);
    fill(part(at - half, at + half, 0.0), [255; 4]);
    fill(part(at - half + line, at + half - line, line), bar);
}

/// `_symbol(name, size, colour, count)` drawn over `r`.
fn symbol(pic: &mut Picture, name: &str, r: (f32, f32, f32, f32), c: Rgba, count: usize) {
    let (rx, ry) = (r.0.round(), r.1.round());
    let (w, h) = ((r.2 - r.0).round().max(1.0), (r.3 - r.1).round().max(1.0));
    let count = count.clamp(1, 32);
    let vertical = matches!(name, "@arrow_up" | "@arrow_down" | "@chevron_up" | "@chevron_down" | "@dot");
    for k in 0..count {
        let (x0, y0, x1, y1) = if vertical {
            (0.0, h * k as f32 / count as f32, w, h * (k + 1) as f32 / count as f32)
        } else {
            (w * k as f32 / count as f32, 0.0, w * (k + 1) as f32 / count as f32, h)
        };
        let (cw, chh) = (x1 - x0, y1 - y0);
        let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let pad = 0.12;
        let pts: Vec<(f32, f32)> = match name {
            "@dot" => {
                let rad = cw.min(chh) * 0.3;
                (0..24)
                    .map(|i| {
                        let a = i as f32 / 24.0 * std::f32::consts::TAU;
                        (mx + rad * a.cos(), my + rad * a.sin())
                    })
                    .collect()
            }
            "@chevron_up" | "@chevron_down" => {
                let t = cw.min(chh) * 0.18;
                let sx = cw * (0.5 - pad);
                let (mut tip, mut base) = (y0 + chh * 0.25, y0 + chh * 0.75);
                if name == "@chevron_down" {
                    std::mem::swap(&mut tip, &mut base);
                }
                let sign = if base > tip { 1.0 } else { -1.0 };
                vec![(mx, tip), (mx + sx, base), (mx + sx - t * 1.4, base), (mx, tip + sign * t * 1.6), (mx - sx + t * 1.4, base), (mx - sx, base)]
            }
            "@chevron_left" | "@chevron_right" => {
                let t = cw.min(chh) * 0.18;
                let sy = chh * (0.5 - pad);
                let (mut tip, mut base) = (x0 + cw * 0.25, x0 + cw * 0.75);
                if name == "@chevron_right" {
                    std::mem::swap(&mut tip, &mut base);
                }
                let sign = if base > tip { 1.0 } else { -1.0 };
                vec![(tip, my), (base, my + sy), (base, my + sy - t * 1.4), (tip + sign * t * 1.6, my), (base, my - sy + t * 1.4), (base, my - sy)]
            }
            "@cross" => {
                let (s, t) = (cw.min(chh) * (0.5 - pad * 0.5), cw.min(chh) * 0.13);
                let quarter = [(-t, 0.0), (-s, t - s), (t - s, -s), (0.0, -t)];
                let turn = |(x, y): (f32, f32), k: usize| (0..k).fold((x, y), |(x, y), _| (-y, x));
                (0..4).flat_map(|k| quarter[..3].iter().map(move |p| turn(*p, k))).map(|(x, y)| (mx + x, my + y)).collect()
            }
            "@arrow_up" | "@arrow_down" => {
                let head = chh * 0.5;
                let (hw, sw) = (cw * (0.5 - pad), cw * 0.17);
                let (top, bottom) = (y0 + chh * pad, y1 - chh * pad);
                if name == "@arrow_up" {
                    vec![(mx, top), (mx + hw, top + head), (mx + sw, top + head), (mx + sw, bottom), (mx - sw, bottom), (mx - sw, top + head), (mx - hw, top + head)]
                } else {
                    vec![(mx, bottom), (mx + hw, bottom - head), (mx + sw, bottom - head), (mx + sw, top), (mx - sw, top), (mx - sw, bottom - head), (mx - hw, bottom - head)]
                }
            }
            "@arrow_left" | "@arrow_right" => {
                let head = cw * 0.5;
                let (hh, sh) = (chh * (0.5 - pad), chh * 0.17);
                let (left, right) = (x0 + cw * pad, x1 - cw * pad);
                if name == "@arrow_left" {
                    vec![(left, my), (left + head, my - hh), (left + head, my - sh), (right, my - sh), (right, my + sh), (left + head, my + sh), (left + head, my + hh)]
                } else {
                    vec![(right, my), (right - head, my - hh), (right - head, my - sh), (left, my - sh), (left, my + sh), (right - head, my + sh), (right - head, my + hh)]
                }
            }
            _ => return,
        };
        let pts: Vec<(f32, f32)> = pts.into_iter().map(|(x, y)| (x + rx, y + ry)).collect();
        pic.fill_poly(&pts, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(p: &Picture, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.w + x) * 4) as usize;
        [p.px[i], p.px[i + 1], p.px[i + 2], p.px[i + 3]]
    }

    fn layout(json: &str) -> Map {
        fio_json::parse(json).unwrap().as_object().unwrap().clone()
    }

    #[test]
    fn a_map_of_ones_own_has_the_picture_beside_it() {
        let dir = std::env::temp_dir().join(format!("fio-own-picture-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        for name in ["hall.png", "hall.json", "../out.png"] {
            std::fs::write(dir.join("maps").join(name), name).unwrap();
        }
        let of = |name: &str| own_picture(&dir.join("maps"), name);
        assert_eq!(of("maps/hall.png").as_deref(), Some(&b"hall.png"[..]));
        for not in ["maps/hall.json", "maps/hall.jpg", "maps/../out.png", "assets/hall.png"] {
            assert_eq!(of(not), None, "{not}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_modern_button_is_its_fill_with_a_border_and_its_text() {
        let root = fio_sim::assets::default_project_root();
        let mut b = Baker::new(&root);
        let l = layout(r#"{"size":[200,100],"elements":[{"type":"button","name":"Go","rect":[10,10,180,80],"text":"GO","size":30}]}"#);
        let views = gui::resolve(&l, &gui::NoLookup);
        let p = b.bake(&l, &views);
        assert_eq!((p.w, p.h), (200, 100));
        // The background, the border (2 px) and the fill.
        assert_eq!(at(&p, 2, 2), [22, 26, 32, 255]);
        assert_eq!(at(&p, 10, 50), [150, 200, 240, 255]);
        assert_eq!(at(&p, 14, 14), [52, 86, 120, 255]);
        // Text ink near the middle: some pixel lighter than the fill.
        let lit = (80..120).any(|x| (35..65).any(|y| at(&p, x, y)[0] > 150));
        assert!(lit, "no text drawn");
        // Off, the screen is dark.
        let mut off = l.clone();
        off.insert("enabled", Value::Bool(false));
        // Off, and with its background missing: the dark screen's picture.
        let dark = b.dark(200, 100);
        assert_ne!(at(&dark, 60, 10), at(&dark, 100, 95), "a picture");
        assert!(b.bake(&off, &views) == dark);
        // A greyed-out button: DISABLED_MIX toward DISABLED_GREY.
        let mut grey = views.clone();
        grey[0].enabled = false;
        assert_eq!(at(&b.bake(&l, &grey), 14, 14)[..3], mix([52, 86, 120], DISABLED_GREY, 0.85));
    }

    /// A font the user put in `assets/fonts` (VT323 here, by a name of its
    /// own) draws a GUI's words, in either style; an unknown one is Fio UI.
    #[test]
    fn a_font_of_the_users_own_draws_a_gui() {
        let dir = std::env::temp_dir().join(format!("fio-gui-font-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets/fonts/editor")).unwrap();
        let fonts = fio_sim::assets::default_project_root().join("assets/fonts");
        let vt = std::fs::read(fonts.join("VT323-Regular.ttf")).unwrap();
        // The same font, called "Mine9" (names are UTF-16 or Mac's bytes).
        let wide = |s: &str| s.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
        let (from, to) = (wide("VT323"), wide("Mine9"));
        let mut mine = vt.clone();
        for i in 0..mine.len() - from.len() {
            if mine[i..].starts_with(&from) {
                mine[i..i + to.len()].copy_from_slice(&to);
            }
        }
        std::fs::write(dir.join("assets/fonts/mine.ttf"), &mine).unwrap();
        let ui = Assets::new(&fio_sim::assets::default_project_root()).bytes("assets/fonts/editor/FioUI-Regular.ttf").unwrap();
        std::fs::write(dir.join("assets/fonts/editor/FioUI-Regular.ttf"), ui).unwrap();
        assert_eq!(fio_sim::decal_text::font_names_cached(&dir).last().unwrap(), "Mine9");
        let mut b = Baker::new(&dir);
        for style in ["modern", "terminal"] {
            let mut drawn = |font: &str| {
                let l = layout(&format!(
                    r#"{{"size":[200,100],"style":"{style}","terminal_font":"{font}","elements":[{{"type":"text","name":"T","rect":[0,0,200,100],"text":"Words","size":40,"font":"{font}"}}]}}"#
                ));
                b.bake(&l, &gui::resolve(&l, &gui::NoLookup))
            };
            let plain = drawn("Fio UI");
            assert!(drawn(" mine9 ") != plain, "{style}");
            assert!(drawn("Nobody's") == plain, "{style}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Each way it fills, its parts, and its colour when low; any size, and
    /// any nonsense, draws.
    /// None of Fio's fonts for GUIs has these: they are drawn all the same,
    /// each its own way round.
    #[test]
    fn arrows_are_drawn_though_no_font_has_them() {
        let mut b = Baker::new(&fio_sim::assets::default_project_root());
        for font in ["VT323", "Fio UI"] {
            let mut ink = |ch: char| {
                let l = layout(&format!(
                    r##"{{"size":[100,100],"elements":[{{"type":"button","name":"B","rect":[0,0,100,100],"text":"{ch}","size":60,"font":"{font}","colour":[255,255,255],"fill":[0,0,0],"border":[0,0,0]}}]}}"##
                ));
                let p = b.bake(&l, &gui::resolve(&l, &gui::NoLookup));
                let lit = |x0: u32, y0: u32| (0..50).flat_map(|x| (0..50).map(move |y| (x0 + x, y0 + y))).filter(|(x, y)| at(&p, *x, *y)[0] > 128).count();
                [lit(0, 0) + lit(50, 0), lit(0, 50) + lit(50, 50), lit(0, 0) + lit(0, 50), lit(50, 0) + lit(50, 50)]
            };
            let [up, down, left, right] = ['▲', '▼', '◀', '▶'].map(&mut ink);
            assert!(up[1] > 2 * up[0] && up[0] > 50, "{font}: {up:?}");
            assert!(down[0] > 2 * down[1] && down[1] > 50, "{font}: {down:?}");
            assert!(left[3] > 2 * left[2] && left[2] > 50, "{font}: {left:?}");
            assert!(right[2] > 2 * right[3] && right[3] > 50, "{font}: {right:?}");
        }
    }

    #[test]
    fn a_bar_is_as_long_as_its_value() {
        let root = fio_sim::assets::default_project_root();
        let mut b = Baker::new(&root);
        let mut lit = |more: &str, style: &str, at: &[(u32, u32)]| {
            let l = layout(&format!(
                r#"{{"size":[104,104]{style},"elements":[{{"type":"bar","name":"B","rect":[0,0,104,104],"colour":[0,250,0],"low":25,
                "low_colour":[250,0,0],"fill":[0,0,90],"border":[9,9,9]{more}}}]}}"#
            ));
            let p = b.bake(&l, &gui::resolve(&l, &gui::NoLookup));
            at.iter().map(|&(x, y)| p.px[((y * p.w + x) * 4) as usize..][..3].to_vec()).collect::<Vec<_>>()
        };
        let (on, low, off) = ([0, 250, 0], [250, 0, 0], [0, 0, 90]);
        assert_eq!(lit(r#","text":"60""#, "", &[(10, 50), (58, 50), (66, 50), (90, 50)]), [on, on, off, off]);
        assert_eq!(lit(r#","text":"60","way":"left""#, "", &[(10, 50), (90, 50)]), [off, on]);
        assert_eq!(lit(r#","text":"60","way":"up""#, "", &[(50, 10), (50, 90)]), [off, on]);
        assert_eq!(lit(r#","text":"60","way":"down""#, "", &[(50, 10), (50, 90)]), [on, off]);
        assert_eq!(lit(r#","text":"25""#, "", &[(10, 50), (50, 50)]), [low, off]);
        assert_eq!(lit(r#","text":"0""#, "", &[(3, 50)]), [off]);
        // Four parts of 24.5 with 2 between: a third one started is lit.
        assert_eq!(lit(r#","text":"51","parts":4"#, "", &[(10, 50), (27, 50), (60, 50), (90, 50)]), [on, off, on, off]);
        for more in [r#","text":"1","parts":100"#, r#","text":[1],"parts":"x","low":null,"way":7"#, r#","text":"5","rect":[0,0,3,3]"#, r#","text":"5","rect":[-900,5,1e9,1]"#] {
            lit(more, "", &[(0, 0)]);
            lit(more, r#","style":"terminal""#, &[(0, 0)]);
        }
        let glass = lit(r#","text":"60""#, r#","style":"terminal","bezel":false"#, &[(30, 50), (85, 50)]);
        assert!(glass[0].iter().max() > glass[1].iter().max(), "{glass:?}");
    }

    #[test]
    fn a_cut_corner_leaves_the_background() {
        let root = fio_sim::assets::default_project_root();
        let mut b = Baker::new(&root);
        let l = layout(r#"{"size":[100,100],"elements":[{"type":"button","name":"K","rect":[0,0,100,100],"text":"","cut_corner":"top_left"}]}"#);
        let p = b.bake(&l, &gui::resolve(&l, &gui::NoLookup));
        assert_eq!(at(&p, 3, 3), [22, 26, 32, 255]);
        assert_eq!(at(&p, 90, 90), [52, 86, 120, 255]);
    }

    #[test]
    fn a_terminal_has_its_glass_bezel_and_phosphor() {
        let root = fio_sim::assets::default_project_root();
        let mut b = Baker::new(&root);
        let l = layout(r#"{"size":[320,240],"style":"terminal","elements":[{"type":"text","name":"T","rect":[20,20,280,60],"text":"READY","inverse":true}]}"#);
        let p = b.bake(&l, &gui::resolve(&l, &gui::NoLookup));
        // The inverse strip is the green phosphor.
        let c = at(&p, 30, 45);
        assert!(c[1] > 200 && c[0] < 140, "{c:?}");
        // The bezel's corner is the plastic, not glass.
        let k = at(&p, 2, 120);
        assert!(k[1] < 80 && (k[0] as i32 - k[1] as i32).abs() < 20, "{k:?}");
    }
}

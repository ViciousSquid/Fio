//! Dice as they fall (Rust only): one drawing for every place they are shown
//! in. A [`Throw`] says where each die of a roll is at a moment; [`quads`]
//! makes that, and what is written with it, textured rectangles out of one
//! [`Sheet`]. A [`Pen`] puts those on anything egui draws (the view, a window,
//! the console, a GUI on the screen); [`on_face`] puts the same ones on a GUI
//! in the world. The motion and the pictures are Miniwind's
//! (`game/ui/dice3d.py`, `assets/dice_imgs`).

use std::collections::HashMap;
use std::sync::Arc;

use ab_glyph::{Font as _, FontArc, ScaleFont as _};
use egui::{pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, TextureHandle, Vec2};
use fio_dice::{Random, Rolled, Source, SOLIDS};
use fio_json::Map;
use fio_sim::gui::{self, FaceFrame};

use crate::gui_bake::Picture;
use crate::gui_screens::{GuiVertex, LIFT};

/// How long a die tumbles, and how much later than the first one may start.
const TUMBLE: (f64, f64) = (0.45, 0.68);
const JITTER: f64 = 0.04;
/// One roll in so many keeps rocking after it lands, but no later than this.
const RATTLES: f64 = 0.25;
pub const ROLL_MOST: f64 = 1.2;
/// How long a box stays once the dice may have landed, and how long it fades.
const HOLD: f64 = 2.75;
const FADE: f64 = 1.25;
/// A die in points: a few of them, and many.
const DIE: f32 = 44.0;
const SMALL: f32 = 26.0;
const FEW: usize = 5;
const ROW: usize = 9;
/// So many are drawn; the others are only counted.
const DRAWN: usize = 45;
/// The space over the dice, under them, and the narrowest box.
const HEAD: f32 = 28.0;
const FOOT: f32 = 38.0;
const EDGE: f32 = 8.0;
const NARROW: f32 = 170.0;

const INK: Color32 = Color32::from_rgb(226, 224, 236);
const DIM: Color32 = Color32::from_rgb(170, 166, 184);
const PASS: Color32 = Color32::from_rgb(130, 220, 130);
const FAIL: Color32 = Color32::from_rgb(235, 110, 100);
const TOTAL: Color32 = Color32::from_rgb(255, 214, 130);

/// One die's own throw: no two of a roll move in step.
#[derive(Clone, Debug)]
struct Motion {
    delay: f64,
    lasts: f64,
    turns: f64,
    from: f64,
    bounces: f64,
    hop: f64,
    rattle: f64,
}

/// Where a die is: how far off its place, in dice, and turned by how much.
struct Pose {
    off: [f64; 2],
    angle: f64,
    landed: bool,
}

impl Motion {
    fn throw(r: &mut Random, speed: f64, rattles: bool) -> Motion {
        let side = if r.chance(0.5) { 1.0 } else { -1.0 };
        let mut m = Motion {
            delay: r.between(0.0, JITTER) * speed,
            lasts: r.between(TUMBLE.0, TUMBLE.1) * speed,
            turns: side * r.between(2.0, 3.2),
            from: side * r.between(0.9, 1.5),
            bounces: r.whole(2, 3) as f64,
            hop: r.between(0.35, 0.6),
            rattle: 0.0,
        };
        if rattles {
            m.rattle = (ROLL_MOST - m.delay - m.lasts).max(0.0) * r.between(0.5, 1.0);
        }
        m
    }

    fn pose(&self, at: f64) -> Pose {
        let p = (at / self.lasts).clamp(0.0, 1.0);
        if p >= 1.0 {
            let t = at - self.lasts;
            let fade = if t < self.rattle {
                (1.0 - t / self.rattle).powf(1.5)
            } else {
                0.0
            };
            return Pose {
                off: [0.03 * fade * (t * 29.0).sin(), 0.0],
                angle: 11f64.to_radians() * fade * (t * 38.0).sin(),
                landed: true,
            };
        }
        let left = (1.0 - p).powi(3);
        Pose {
            off: [
                self.from * left,
                -self.hop * (p * std::f64::consts::PI * self.bounces).sin().abs() * left,
            ],
            angle: self.turns * std::f64::consts::TAU * left * left,
            landed: false,
        }
    }
}

/// A roll that is being shown.
pub struct Throw {
    pub rolled: Arc<Rolled>,
    motions: Vec<Motion>,
    began: f64,
}

impl Throw {
    /// Thrown at `now`, by the clock it is then drawn by.
    pub fn new(rolled: Arc<Rolled>, now: f64) -> Throw {
        let mut r = Random::stream(rolled.number, &rolled.roll.dice);
        let (speed, rattles) = (r.between(0.9, 1.1), r.chance(RATTLES));
        let count = rolled.roll.faces.len().min(DRAWN);
        let motions = (0..count)
            .map(|_| Motion::throw(&mut r, speed, rattles))
            .collect();
        Throw {
            rolled,
            motions,
            began: now,
        }
    }

    /// Seconds since it began, by its own speed.
    fn at(&self, now: f64) -> f64 {
        (now - self.began) * self.rolled.look.speed.map_or(1.0, |p| f64::from(p) / 100.0)
    }

    pub fn landed(&self, now: f64) -> bool {
        self.motions
            .iter()
            .all(|m| self.at(now) >= m.delay + m.lasts)
    }

    /// Whether nothing of it moves any more.
    pub fn rests(&self, now: f64) -> bool {
        self.at(now) >= ROLL_MOST
    }

    /// How much of its box is still to be seen, 0 to 1.
    pub fn left(&self, now: f64) -> f64 {
        let speed = self.rolled.look.speed.map_or(1.0, |p| f64::from(p) / 100.0);
        let hold = match self.rolled.look.hold {
            Some(ms) => ROLL_MOST / speed + f64::from(ms) / 1000.0,
            None => HOLD.max(ROLL_MOST / speed + HOLD - ROLL_MOST),
        };
        ((hold + FADE - (now - self.began)) / FADE).clamp(0.0, 1.0)
    }

    /// When it began: it is the same throw for as long as this is the same.
    pub fn began(&self) -> f64 {
        self.began
    }
}

/// How large a box is, and the dice in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    scale: f32,
    die: f32,
    pitch: f32,
    rows: usize,
    words: bool,
    pub size: Vec2,
}

impl Layout {
    fn natural(count: usize, words: bool) -> Layout {
        let (die, pitch) = if count <= FEW {
            (DIE, DIE + 10.0)
        } else {
            (SMALL, SMALL + 6.0)
        };
        let rows = count.div_ceil(ROW).max(1);
        let mut size =
            vec2(count.clamp(1, ROW) as f32 * pitch, rows as f32 * pitch) + Vec2::splat(EDGE);
        if words {
            size = vec2(
                (size.x + 2.0 * EDGE).max(NARROW),
                size.y - EDGE + HEAD + FOOT,
            );
        }
        Layout {
            scale: 1.0,
            die,
            pitch,
            rows,
            words,
            size,
        }
    }

    fn times(self, k: f32) -> Layout {
        Layout {
            scale: self.scale * k,
            die: self.die * k,
            pitch: self.pitch * k,
            size: self.size * k,
            ..self
        }
    }

    /// The box of a roll, as large as its look has it.
    pub fn of(t: &Throw) -> Layout {
        let (l, look) = (Layout::natural(t.motions.len(), true), t.rolled.look);
        let size = look.size.map(|(w, h)| vec2(w as f32, h as f32));
        match (look.percent, size) {
            (None, None) => l,
            (Some(p), None) => l.times(p as f32 / 100.0),
            (None, Some(size)) => Layout::within(t, size, true),
            (Some(p), Some(size)) => Layout {
                size,
                ..l.times(p as f32 / 100.0)
            },
        }
    }

    /// As large as fits in `size`.
    pub fn within(t: &Throw, size: Vec2, words: bool) -> Layout {
        let l = Layout::natural(t.motions.len(), words);
        let k = (size.x / l.size.x).min(size.y / l.size.y).max(0.01);
        Layout { size, ..l.times(k) }
    }
}

// -- the pictures -------------------------------------------------------------

/// A die's cell of the sheet and a letter's, and the sheet's width.
const CELL: (u32, u32) = (160, 180);
const LETTER: (u32, u32) = (56, 64);
const ACROSS: u32 = 1024;
const CELLS: u32 = ACROSS / CELL.0;
const LETTERS: u32 = ACROSS / LETTER.0;
/// Where the letters begin, the two weights one under the other.
const LETTERS_AT: u32 = PICTURES.len().div_ceil(CELLS as usize) as u32 * CELL.1;
const LETTER_ROWS: u32 = (CHARS as u32).div_ceil(LETTERS);
const DOWN: u32 = LETTERS_AT + 2 * LETTER_ROWS * LETTER.1;
/// The size a letter is drawn at, and its line and left end in its cell.
const EM: f32 = 42.0;
const LINE: f32 = 46.0;
const PAD: f32 = 7.0;
/// ' ' to '~', and what is cut short.
const CHARS: usize = 96;

/// A d6 has a picture for each face; the others are one with a blank face.
const PICTURES: [&str; 11] = [
    "d6_1",
    "d6_2",
    "d6_3",
    "d6_4",
    "d6_5",
    "d6_6",
    "blank_d4",
    "blank_d8",
    "blank_d10",
    "blank_d12",
    "blank_d20",
];

/// Miniwind's picture of a die; one there is no picture of looks like a d20.
fn picture_of(sides: u32, value: u32) -> usize {
    let blank = |name: &str| PICTURES.iter().position(|p| *p == name);
    match sides {
        6 => value.clamp(1, 6) as usize - 1,
        _ if SOLIDS.contains(&sides) => blank(&format!("blank_d{sides}")).unwrap_or(10),
        _ => 10,
    }
}

fn letter(c: char) -> usize {
    match c {
        ' '..='~' => c as usize - 32,
        '…' => CHARS - 1,
        _ => '?' as usize - 32,
    }
}

/// Every die and every letter in one picture.
pub struct Sheet {
    pub picture: Arc<Picture>,
    /// How far each letter of each weight goes, in ems.
    forward: [[f32; CHARS]; 2],
}

impl Sheet {
    pub fn new(root: &std::path::Path) -> Sheet {
        let mut assets = fio_sim::assets::Assets::new(root);
        let mut out = Picture::new(ACROSS, DOWN, [255, 255, 255, 0]);
        for (i, name) in PICTURES.iter().enumerate() {
            let read = assets.bytes(&format!("assets/sprites/dice/{name}.png"));
            let Some(p) = read.and_then(|b| fio_sim::pictures::load(&b).ok()) else {
                continue;
            };
            let p = p.into_rgba8();
            let (x, y) = (i as u32 % CELLS * CELL.0, i as u32 / CELLS * CELL.1);
            let (w, h) = (p.width().min(CELL.0 - 2), p.height().min(CELL.1 - 2));
            let (x, y) = (x + (CELL.0 - w) / 2, y + (CELL.1 - h) / 2);
            for (px, py, c) in p
                .enumerate_pixels()
                .filter(|(px, py, c)| *px < w && *py < h && c[3] > 0)
            {
                out.put((x + px) as i32, (y + py) as i32, c.0);
            }
        }
        bleed(&mut out, LETTERS_AT);
        let mut forward = [[0.5; CHARS]; 2];
        for (weight, file) in ["FioUI-Regular.ttf", "FioUI-Bold.ttf"].iter().enumerate() {
            let read = assets.bytes(&format!("assets/fonts/editor/{file}"));
            let Some(font) = read.and_then(|b| FontArc::try_from_vec(b).ok()) else {
                continue;
            };
            let upem = font.units_per_em().unwrap_or(1000.0);
            let scale = ab_glyph::PxScale::from(EM * font.height_unscaled() / upem);
            for i in 0..CHARS {
                let c = if i == CHARS - 1 {
                    '…'
                } else {
                    (i as u8 + 32) as char
                };
                let id = font.glyph_id(c);
                forward[weight][i] = font.as_scaled(scale).h_advance(id) / EM;
                let [x, y] = letter_at(weight, i);
                let at = ab_glyph::point(x as f32 + PAD, y as f32 + LINE);
                let Some(o) = font.outline_glyph(id.with_scale_and_position(scale, at)) else {
                    continue;
                };
                let from = o.px_bounds().min;
                o.draw(|gx, gy, cov| {
                    let alpha = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                    out.put(
                        from.x as i32 + gx as i32,
                        from.y as i32 + gy as i32,
                        [255, 255, 255, alpha],
                    );
                });
            }
        }
        Sheet {
            picture: Arc::new(out),
            forward,
        }
    }
}

fn letter_at(weight: usize, i: usize) -> [u32; 2] {
    let (row, col) = (i as u32 / LETTERS, i as u32 % LETTERS);
    [
        col * LETTER.0,
        LETTERS_AT + (weight as u32 * LETTER_ROWS + row) * LETTER.1,
    ]
}

/// The edges' colours go on under what is see-through, or a smaller copy of
/// the picture would have pale edges.
fn bleed(p: &mut Picture, down: u32) {
    let (w, h) = (p.w as i32, down as i32);
    let mut has: Vec<bool> =
        p.px.chunks_exact(4)
            .take((w * h) as usize)
            .map(|c| c[3] > 0)
            .collect();
    let mut edge: Vec<i32> = (0..w * h).filter(|i| has[*i as usize]).collect();
    for _ in 0..8 {
        let mut next = Vec::new();
        for i in edge {
            let (x, y) = (i % w, i / w);
            for (x, y) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                let to = y * w + x;
                if x < 0 || y < 0 || x >= w || y >= h || has[to as usize] {
                    continue;
                }
                has[to as usize] = true;
                let (from, to4) = (i as usize * 4, to as usize * 4);
                p.px.copy_within(from..from + 3, to4);
                next.push(to);
            }
        }
        edge = next;
    }
}

// -- the drawing --------------------------------------------------------------

/// A rectangle of the sheet: its corners (left top, right top, right bottom,
/// left bottom), its part of the sheet (0 to 1), and what it is multiplied by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub at: [Pos2; 4],
    pub uv: [f32; 4],
    pub ink: Color32,
}

fn part(x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
    let (across, down) = (ACROSS as f32, DOWN as f32);
    [x / across, y / down, (x + w) / across, (y + h) / down]
}

/// `text`, `px` high, its middle at `at`, turned about `about`.
fn write(
    out: &mut Vec<Quad>,
    sheet: &Sheet,
    text: &str,
    at: Pos2,
    px: f32,
    bold: bool,
    ink: Color32,
    turn: (f32, Pos2),
) {
    let weight = usize::from(bold);
    let wide: f32 = text
        .chars()
        .map(|c| sheet.forward[weight][letter(c)] * px)
        .sum();
    let (k, rot) = (px / EM, egui::emath::Rot2::from_angle(turn.0));
    let mut x = at.x - wide / 2.0;
    let top = at.y + 0.36 * px - LINE * k;
    for c in text.chars() {
        let i = letter(c);
        if c != ' ' {
            let r = Rect::from_min_size(
                pos2(x - PAD * k, top),
                vec2(LETTER.0 as f32, LETTER.1 as f32) * k,
            );
            let [cx, cy] = letter_at(weight, i);
            let at = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
            ];
            out.push(Quad {
                at: at.map(|p| turn.1 + rot * (p - turn.1)),
                uv: part(cx as f32, cy as f32, LETTER.0 as f32, LETTER.1 as f32),
                ink,
            });
        }
        x += sheet.forward[weight][i] * px;
    }
}

fn wide(sheet: &Sheet, text: &str, px: f32, bold: bool) -> f32 {
    text.chars()
        .map(|c| sheet.forward[usize::from(bold)][letter(c)] * px)
        .sum()
}

/// `t` as it is at `now`, in the middle of `room`: what it is for on top, the
/// dice, and what they came to under them.
pub fn quads(t: &Throw, sheet: &Sheet, room: Rect, l: &Layout, now: f64) -> Vec<Quad> {
    let mut out = Vec::new();
    let (count, k, roll) = (t.motions.len(), l.scale, &t.rolled.roll);
    let (head, foot) = if l.words {
        (HEAD * k, FOOT * k)
    } else {
        (EDGE / 2.0 * k, EDGE / 2.0 * k)
    };
    let high = head + l.rows as f32 * l.pitch + foot;
    let top = room.center().y - high / 2.0;
    let mut line = |text: &str, y: f32, px: f32, bold: bool, ink: Color32| {
        // (Smaller where the box is narrow.)
        let most = (room.width() - 2.0 * EDGE * k).max(1.0);
        let px = px * k * (most / wide(sheet, text, px * k, bold).max(1.0)).min(1.0);
        write(
            &mut out,
            sheet,
            text,
            pos2(room.center().x, y),
            px,
            bold,
            ink,
            (0.0, Pos2::ZERO),
        );
    };
    if l.words {
        line(&title_of(&t.rolled), top + 15.0 * k, 14.0, true, INK);
        let under = top + high - foot;
        if t.landed(now) {
            let ink = match roll.success() {
                Some(true) => PASS,
                Some(false) => FAIL,
                None => TOTAL,
            };
            line(&roll.to_string(), under + 9.0 * k, 17.0, true, ink);
            line(&roll.sum(), under + 26.0 * k, 12.0, false, DIM);
        } else {
            line("rolling…", under + 9.0 * k, 13.0, false, DIM);
        }
    }
    let at = t.at(now);
    for (i, m) in t.motions.iter().enumerate() {
        if at < m.delay {
            continue;
        }
        let pose = m.pose(at - m.delay);
        let (row, col) = (i / ROW, i % ROW);
        let in_row = (count - row * ROW).min(ROW);
        let place = pos2(
            room.center().x + (col as f32 - (in_row - 1) as f32 / 2.0) * l.pitch,
            top + head + (row as f32 + 0.5) * l.pitch,
        );
        let place = place + vec2(pose.off[0] as f32, pose.off[1] as f32) * l.die;
        let sides = roll.sides[i];
        // Any face while it tumbles, a few a second.
        let shown = match pose.landed {
            true => roll.faces[i],
            false => ((at * 18.0) as u32 + i as u32 * 5) * 7 % sides + 1,
        };
        draw_die(
            &mut out,
            sheet,
            place,
            l.die,
            pose.angle as f32,
            sides,
            shown,
        );
    }
    out
}

fn draw_die(
    out: &mut Vec<Quad>,
    sheet: &Sheet,
    at: Pos2,
    size: f32,
    angle: f32,
    sides: u32,
    value: u32,
) {
    let i = picture_of(sides, value) as u32;
    let half = vec2(CELL.0 as f32 / CELL.1 as f32, 1.0) * size / 2.0;
    let rot = egui::emath::Rot2::from_angle(angle);
    let corners = [
        vec2(-half.x, -half.y),
        vec2(half.x, -half.y),
        half,
        vec2(-half.x, half.y),
    ];
    out.push(Quad {
        at: corners.map(|c| at + rot * c),
        uv: part(
            (i % CELLS * CELL.0) as f32,
            (i / CELLS * CELL.1) as f32,
            CELL.0 as f32,
            CELL.1 as f32,
        ),
        ink: Color32::WHITE,
    });
    if sides == 6 {
        return;
    }
    let text = value.to_string();
    let px = size * [0.36, 0.34, 0.27, 0.21][text.len().clamp(1, 4) - 1];
    for (ink, off) in [
        (Color32::from_black_alpha(200), size / 40.0),
        (Color32::WHITE, 0.0),
    ] {
        let middle = at + vec2(off, off + 0.02 * size);
        write(
            out,
            sheet,
            &text,
            middle,
            px,
            true,
            ink,
            (angle, at + vec2(off, off)),
        );
    }
}

/// What it was for, else whose dice they were, else the dice.
pub fn title_of(r: &Rolled) -> String {
    let words = [&r.label, &r.by, &r.roll.dice];
    words
        .into_iter()
        .find(|w| !w.is_empty())
        .map_or(String::new(), |w| shortened(w, 40))
}

fn shortened(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

// -- where it goes ------------------------------------------------------------

/// Puts dice on what egui draws.
#[derive(Default)]
pub struct Pen {
    sheet: Option<Arc<Sheet>>,
    /// The sheet at a half, a quarter… of its size: egui has no smaller
    /// copies of a picture of its own.
    made: HashMap<u32, TextureHandle>,
}

impl Pen {
    pub fn draw(
        &mut self,
        painter: &Painter,
        root: &std::path::Path,
        t: &Throw,
        room: Rect,
        l: &Layout,
        now: f64,
    ) {
        let sheet = self.sheet.get_or_insert_with(|| Arc::new(Sheet::new(root)));
        let px = (l.die * painter.ctx().pixels_per_point()).max(1.0);
        let halved = (CELL.1 as f32 / px).log2().floor().clamp(0.0, 3.0) as u32;
        let texture = self.made.entry(halved).or_insert_with(|| {
            let p = sheet.picture.resized(ACROSS >> halved, DOWN >> halved);
            let image =
                egui::ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.px);
            painter.ctx().load_texture(
                format!("dice:{halved}"),
                image,
                egui::TextureOptions::LINEAR,
            )
        });
        let mut mesh = Mesh::with_texture(texture.id());
        for q in quads(t, sheet, room, l, now) {
            let first = mesh.vertices.len() as u32;
            let [u0, v0, u1, v1] = q.uv;
            for (pos, uv) in
                q.at.into_iter()
                    .zip([pos2(u0, v0), pos2(u1, v0), pos2(u1, v1), pos2(u0, v1)])
            {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos,
                    uv,
                    color: q.ink,
                });
            }
            mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// Whether a GUI's dice have their words.
pub fn has_words(e: &Map) -> bool {
    e.get("words").is_none_or(fio_json::Value::truthy)
}

/// `t` on the element `e` of a GUI in the world, as large as the element.
pub fn on_face(
    out: &mut Vec<GuiVertex>,
    frame: &FaceFrame,
    layout: &Map,
    e: &Map,
    t: &Throw,
    sheet: &Sheet,
    now: f64,
) {
    let (cw, ch) = gui::canvas_size(layout);
    let (x, y, w, h) = gui::element_rect(e);
    let room = Rect::from_min_size(pos2(x as f32, y as f32), vec2(w as f32, h as f32));
    let l = Layout::within(t, room.size(), has_words(e));
    for q in quads(t, sheet, room, &l, now) {
        let [u0, v0, u1, v1] = q.uv;
        let shade = q.ink.to_srgba_unmultiplied().map(|c| f32::from(c) / 255.0);
        let corner = |i: usize, uv: [f32; 2]| {
            let p = frame.point(
                f64::from(q.at[i].x) / cw as f64,
                f64::from(q.at[i].y) / ch as f64,
            );
            let pos = [0, 1, 2].map(|k| (p[k] + frame.normal[k] * LIFT * 3.0) as f32);
            GuiVertex { pos, uv, shade }
        };
        let c = [
            corner(0, [u0, v0]),
            corner(1, [u1, v0]),
            corner(2, [u1, v1]),
            corner(3, [u0, v1]),
        ];
        out.extend([c[0], c[1], c[2], c[0], c[2], c[3]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_dice::Order;

    fn rolled(text: &str, number: u64) -> Arc<Rolled> {
        let order: Order = text.parse().unwrap();
        let roll = order.ask.roll(&mut Random::new(number));
        Arc::new(Rolled {
            number,
            look: order.look,
            label: order.label,
            ..roll.into()
        })
    }

    /// Every die lands on its number in time, wherever it came from, and the
    /// box goes.
    #[test]
    fn the_dice_land_and_the_box_goes() {
        for n in 1..200 {
            let t = Throw::new(rolled("3d6+1d20", n), 10.0);
            let end = 10.0 + ROLL_MOST + 1e-9;
            assert!(!t.landed(10.2) && t.landed(end) && t.rests(end));
            for m in &t.motions {
                let end = m.pose(ROLL_MOST);
                assert!(end.landed && m.lasts + m.delay + m.rattle <= ROLL_MOST + 1e-9);
                assert_eq!((end.off, end.angle), ([0.0; 2], 0.0));
                // It does not jump as it lands.
                let near = m.pose(m.lasts - 1e-4);
                assert!(near.off[0].abs() < 1e-3 && near.angle.abs() < 1e-3);
            }
            assert_eq!((t.left(12.0), t.left(10.0 + HOLD + FADE)), (1.0, 0.0));
        }
        let slow = Throw::new(rolled("1d6 speed 0.5 hold 10", 1), 0.0);
        assert!(!slow.landed(0.8) && slow.landed(2.4));
        assert_eq!((slow.left(12.4), slow.left(12.5 + FADE)), (1.0, 0.0));
    }

    #[test]
    fn each_die_has_its_picture() {
        let root = fio_sim::assets::default_project_root();
        let sheet = Sheet::new(&root);
        assert_eq!((sheet.picture.w, sheet.picture.h), (ACROSS, DOWN));
        for sides in [2, 3, 4, 6, 8, 10, 12, 20, 100] {
            for value in 1..=sides {
                let i = picture_of(sides, value) as u32;
                let (x, y) = (
                    i % CELLS * CELL.0 + CELL.0 / 2,
                    i / CELLS * CELL.1 + CELL.1 / 2,
                );
                assert_eq!(
                    sheet.picture.px[((y * ACROSS + x) * 4 + 3) as usize],
                    255,
                    "d{sides} {value}"
                );
            }
        }
        // Every letter is drawn, and stays in its cell.
        for weight in 0..2 {
            for i in 1..CHARS {
                let [x, y] = letter_at(weight, i);
                let ink = |dx: u32, dy: u32| {
                    sheet.picture.px[(((y + dy) * ACROSS + x + dx) * 4 + 3) as usize] > 0
                };
                assert!(
                    (0..LETTER.1).any(|dy| (0..LETTER.0).any(|dx| ink(dx, dy))),
                    "letter {i}"
                );
                assert!(
                    (0..LETTER.1).all(|dy| !ink(0, dy) && !ink(LETTER.0 - 1, dy)),
                    "letter {i}"
                );
                assert!(
                    (0..LETTER.0).all(|dx| !ink(dx, 0) && !ink(dx, LETTER.1 - 1)),
                    "letter {i}"
                );
            }
        }
    }

    #[test]
    fn a_box_is_as_large_as_it_is_told() {
        let of = |text| Layout::of(&Throw::new(rolled(text, 1), 0.0));
        assert_eq!(
            (
                of("4d6").rows,
                of("6d6").rows,
                of("10d6").rows,
                of("1000d6").rows
            ),
            (1, 1, 2, 5)
        );
        let (one, two) = (of("2d6"), of("2d6 scale 2"));
        assert_eq!((two.size, two.die), (one.size * 2.0, one.die * 2.0));
        let fitted = of("2d6 size 340x400");
        assert_eq!(
            (fitted.size, fitted.die),
            (vec2(340.0, 400.0), one.die * 2.0)
        );
        let both = of("2d6 size 600x90 scale 0.5");
        assert_eq!((both.size, both.die), (vec2(600.0, 90.0), one.die / 2.0));
    }

    /// The same roll is the same drawing wherever it goes: a GUI in the world
    /// has every corner where egui has it.
    #[test]
    fn it_is_one_drawing_everywhere() {
        let layout = fio_json::parse(r#"{"size":[200,100],"elements":[{"type":"image","image":"@dice","rect":[20,10,160,80]}]}"#).unwrap();
        let layout = layout.as_object().unwrap();
        let e = gui::elements(layout)[0].as_object().unwrap();
        assert!(gui::is_dice(e) && has_words(e));
        let frame = gui::frame_from_parts(
            vec![],
            vec![],
            [0.0; 3],
            [200.0, 0.0, 0.0],
            [0.0, 100.0, 0.0],
            [0.0, 0.0, 1.0],
        );
        let sheet = Sheet::new(&fio_sim::assets::default_project_root());
        let t = Throw::new(rolled("1d20+2d6+3 12 for a door", 5), 0.0);
        let room = Rect::from_min_size(pos2(20.0, 10.0), vec2(160.0, 80.0));
        for now in [0.0, 0.2, 0.4, 0.6, 2.0] {
            let flat = quads(
                &t,
                &sheet,
                room,
                &Layout::within(&t, room.size(), true),
                now,
            );
            let mut out = Vec::new();
            on_face(&mut out, &frame, layout, e, &t, &sheet, now);
            assert_eq!(out.len(), flat.len() * 6);
            for (q, six) in flat.iter().zip(out.chunks_exact(6)) {
                for (i, v) in [(0, 0), (1, 1), (2, 2), (3, 5)] {
                    assert!((q.at[i] - pos2(six[v].pos[0], six[v].pos[1])).length() < 1e-3);
                }
                assert_eq!(six[0].uv, [q.uv[0], q.uv[1]]);
            }
        }
    }
}

//! A split-flap cell at rest: its two flaps, the split, the axle's ends and
//! the character in the board's own stroke font; and a board's cells as the
//! 3D view draws them, the falling flaps turning on their axles
//! ([`board_quads`], `gui_surface_gl._board_vertices`) with the characters
//! from one [`atlas`].
//!
//! Python reference: `engine/splitflap.py` (`GLYPHS`, `arc`, `bez`, `_o`,
//! `_draw_glyph`, `glyph_tile`). Python draws the tile four times over and
//! shrinks it with Lanczos (then sharpens it a little); this draws it at
//! the cell's own size with the anti-aliased rasteriser, so the edges are
//! a touch softer.

use crate::gui_bake::Picture;
use crate::gui_screens::{GuiVertex, LIFT};
use fio_json::Map;
use fio_sim::gui::{self, FaceFrame};
use fio_sim::splitflap::{self, BoardMotion, CELL_GAP, DRUM};

/// `TILE`, `ATLAS_PAD`: a character's size in the atlas, and the clear
/// pixels round it.
const TILE: (u32, u32) = (72, 112);
const ATLAS_PAD: u32 = 4;
const SLOT: (u32, u32) = (TILE.0 + 2 * ATLAS_PAD, TILE.1 + 2 * ATLAS_PAD);

/// `splitflap.atlas(flap, ink)`: every drum character, in [`DRUM`] order.
pub fn atlas(flap: [u8; 3], ink: [u8; 3]) -> Picture {
    let mut out = Picture::new(SLOT.0 * DRUM.len() as u32, SLOT.1, [0, 0, 0, 0]);
    for (i, c) in DRUM.chars().enumerate() {
        let tile = glyph_tile(c, flap, ink, TILE.0, TILE.1);
        out.composite(&tile, (i as u32 * SLOT.0 + ATLAS_PAD) as i32, ATLAS_PAD as i32);
    }
    out
}

/// `splitflap.atlas_uv(char)` of a place on the drum.
fn atlas_uv(c: u8) -> [f64; 4] {
    let (w, h) = (f64::from(SLOT.0) * DRUM.len() as f64, f64::from(SLOT.1));
    let x = f64::from(u32::from(c) * SLOT.0 + ATLAS_PAD);
    let y = f64::from(ATLAS_PAD);
    [x / w, y / h, (x + f64::from(TILE.0)) / w, (y + f64::from(TILE.1)) / h]
}

type V3 = [f64; 3];

fn sum(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn times(a: V3, k: f64) -> V3 {
    a.map(|v| v * k)
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `_quad(out, corners, uv, shade)`.
fn quad(out: &mut Vec<GuiVertex>, c: [V3; 4], [u0, v0, u1, v1]: [f64; 4], shade: f64) {
    let at = |i: usize, u: f64, v: f64| GuiVertex {
        pos: c[i].map(|v| v as f32),
        uv: [u as f32, v as f32],
        shade: [shade as f32, shade as f32, shade as f32, 1.0],
    };
    let q = [at(0, u0, v0), at(1, u1, v0), at(2, u1, v1), at(3, u0, v1)];
    out.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
}

/// `_board_vertices`: the board `e` of `layout` on `frame` at `now`. Python
/// has the flaps write depth among themselves; the view's depth is only
/// read here, so what lies flat comes first and then the falling flaps, the
/// rows furthest from `eye`'s height before the nearer, which hide them.
pub fn board_quads(out: &mut Vec<GuiVertex>, frame: &FaceFrame, layout: &Map, e: &Map, motion: &BoardMotion, now: f64, eye: V3) {
    let (rows, cols, _, _) = splitflap::board_shape(e);
    if motion.target.len() != rows * cols {
        return;
    }
    let (cw, ch) = gui::canvas_size(layout);
    let (cw, ch) = (cw as f64, ch as f64);
    let (x, y, w, h) = gui::element_rect(e);
    let (w, h) = (w / cols as f64, h / rows as f64);
    let (gx, gy) = (w * CELL_GAP.0, h * CELL_GAP.1);
    let normal = frame.normal;
    let lift = times(normal, LIFT * 3.0);
    let at = |u: f64, v: f64| sum(frame.point(u / cw, v / ch), lift);
    // Every cell's flaps are as long, and turn from the same way up.
    let half = times(frame.down, -(h - 2.0 * gy) / 2.0 / ch);
    let length = dot(half, half).sqrt();
    if length <= 1e-9 {
        return;
    }
    let up = times(half, 1.0 / length);
    let light = sum(times(normal, 0.35), times(up, 0.94));
    let light = times(light, 1.0 / dot(light, light).sqrt());
    let lit = |n: V3| 0.5 + 0.5 * dot(n, light).max(0.0);
    let rest = lit(normal);
    let mut falling = Vec::new();
    for (i, (shown, coming, phase)) in motion.cells(now).enumerate() {
        let (x0, y0) = (x + (i % cols) as f64 * w + gx, y + (i / cols) as f64 * h + gy);
        let (x1, y1) = (x0 + w - 2.0 * gx, y0 + h - 2.0 * gy);
        let ym = (y0 + y1) / 2.0;
        let top = [at(x0, y0), at(x1, y0), at(x1, ym), at(x0, ym)];
        let bottom = [top[3], top[2], at(x1, y1), at(x0, y1)];
        let upper = |[u0, v0, u1, v1]: [f64; 4]| [u0, v0, u1, (v0 + v1) / 2.0];
        let lower = |[u0, v0, u1, v1]: [f64; 4]| [u0, (v0 + v1) / 2.0, u1, v1];
        let (s, n) = (atlas_uv(shown), atlas_uv(coming));
        let Some(phase) = phase else {
            quad(out, top, upper(s), 1.0);
            quad(out, bottom, lower(s), 1.0);
            continue;
        };
        let (sin, cos) = splitflap::flap_angle(phase).to_radians().sin_cos();
        // Behind the flap the coming character's top half, in its shadow at
        // first; below it the shown one's bottom half, until it lands.
        quad(out, top, upper(n), 1.0 - 0.45 * cos.max(0.0));
        quad(out, bottom, lower(s), 1.0 - 0.4 * sin);
        let edge = times(sum(times(up, cos), times(normal, sin)), length);
        let (ml, mr) = (top[3], top[2]);
        let (fl, fr) = (sum(ml, edge), sum(mr, edge));
        let facing = sum(times(normal, cos), times(up, -sin));
        let flap = if cos >= 0.0 {
            ([fl, fr, mr, ml], upper(s), lit(facing))
        } else {
            ([ml, mr, fr, fl], lower(n), lit(times(facing, -1.0)))
        };
        let away = dot(sum(eye, times(ml, -1.0)), up).abs();
        falling.push((away, flap));
    }
    falling.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, (corners, uv, shade)) in falling {
        quad(out, corners, uv, (shade / rest).min(1.6));
    }
}

/// `splitflap.STROKE`: stroke width in glyph units (cap height 14).
const STROKE: f32 = 1.55;

/// One stroke of a glyph: a polyline, or a dot.
enum Stroke {
    Line(Vec<(f32, f32)>),
    Dot(f32, f32),
}

/// `splitflap.arc`: degrees, y down (0 is right, 90 is down).
fn arc(cx: f32, cy: f32, r: f32, a0: f32, a1: f32) -> Vec<(f32, f32)> {
    arc_n(cx, cy, r, a0, a1, ((a1 - a0).abs() / 7.5) as usize)
}

fn arc_n(cx: f32, cy: f32, r: f32, a0: f32, a1: f32, steps: usize) -> Vec<(f32, f32)> {
    let steps = steps.max(6);
    (0..=steps)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / steps as f32).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// `splitflap.bez`: a cubic, 18 steps.
fn bez(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) -> Vec<(f32, f32)> {
    (0..=18)
        .map(|i| {
            let t = i as f32 / 18.0;
            let u = 1.0 - t;
            let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
            (f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1))
        })
        .collect()
}

/// `bez(...)[1:]`.
fn bez1(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) -> Vec<(f32, f32)> {
    bez(p0, p1, p2, p3).split_off(1)
}

/// `splitflap._o`: a stadium.
fn o(cx: f32, top: f32, bottom: f32, r: f32) -> Vec<(f32, f32)> {
    let mut v = arc(cx, top + r, r, 180.0, 360.0);
    v.extend(arc(cx, bottom - r, r, 0.0, 180.0));
    v.push((cx - r, top + r));
    v
}

fn cat(parts: Vec<Vec<(f32, f32)>>) -> Vec<(f32, f32)> {
    parts.into_iter().flatten().collect()
}

fn l(pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
    pts.to_vec()
}

/// `splitflap.GLYPHS[ch]` (nothing for a blank or a character off the drum).
fn glyph(ch: char) -> Vec<Stroke> {
    use Stroke::{Dot, Line};
    match ch {
        'A' => vec![Line(l(&[(0.0, 14.0), (4.5, 0.0), (9.0, 14.0)])), Line(l(&[(1.55, 9.6), (7.45, 9.6)]))],
        'B' => vec![Line(cat(vec![
            l(&[(0.0, 6.6), (0.0, 0.0), (5.2, 0.0)]),
            arc(5.2, 3.3, 3.3, 270.0, 450.0),
            l(&[(0.0, 6.6), (5.6, 6.6)]),
            arc(5.6, 10.3, 3.7, 270.0, 450.0),
            l(&[(0.0, 14.0), (0.0, 6.6)]),
        ]))],
        'C' => vec![Line(cat(vec![arc(4.5, 4.5, 4.5, 330.0, 180.0), arc(4.5, 9.5, 4.5, 180.0, 30.0)]))],
        'D' => vec![Line(cat(vec![
            l(&[(0.0, 0.0), (4.5, 0.0)]),
            arc(4.5, 4.5, 4.5, 270.0, 360.0),
            arc(4.5, 9.5, 4.5, 0.0, 90.0),
            l(&[(0.0, 14.0), (0.0, 0.0)]),
        ]))],
        'E' => vec![Line(l(&[(8.6, 0.0), (0.0, 0.0), (0.0, 14.0), (8.6, 14.0)])), Line(l(&[(0.0, 6.8), (7.2, 6.8)]))],
        'F' => vec![Line(l(&[(8.6, 0.0), (0.0, 0.0), (0.0, 14.0)])), Line(l(&[(0.0, 6.8), (7.2, 6.8)]))],
        'G' => vec![Line(cat(vec![
            arc(4.5, 4.5, 4.5, 330.0, 180.0),
            arc(4.5, 9.5, 4.5, 180.0, 0.0),
            l(&[(9.0, 7.6), (5.2, 7.6)]),
        ]))],
        'H' => vec![
            Line(l(&[(0.0, 0.0), (0.0, 14.0)])),
            Line(l(&[(9.0, 0.0), (9.0, 14.0)])),
            Line(l(&[(0.0, 6.8), (9.0, 6.8)])),
        ],
        'I' => vec![Line(l(&[(4.5, 0.0), (4.5, 14.0)]))],
        'J' => vec![Line(cat(vec![l(&[(8.4, 0.0), (8.4, 9.9)]), arc(4.4, 9.9, 4.0, 0.0, 180.0)]))],
        'K' => vec![
            Line(l(&[(0.0, 0.0), (0.0, 14.0)])),
            Line(l(&[(8.8, 0.0), (0.0, 9.2)])),
            Line(l(&[(3.0, 6.3), (9.0, 14.0)])),
        ],
        'L' => vec![Line(l(&[(0.0, 0.0), (0.0, 14.0), (8.6, 14.0)]))],
        'M' => vec![Line(l(&[(0.0, 14.0), (0.0, 0.0), (4.5, 8.8), (9.0, 0.0), (9.0, 14.0)]))],
        'N' => vec![Line(l(&[(0.0, 14.0), (0.0, 0.0), (9.0, 14.0), (9.0, 0.0)]))],
        'O' => vec![Line(o(4.5, 0.0, 14.0, 4.5))],
        'P' => vec![Line(cat(vec![
            l(&[(0.0, 14.0), (0.0, 0.0), (5.0, 0.0)]),
            arc(5.0, 3.7, 3.7, 270.0, 450.0),
            l(&[(0.0, 7.4)]),
        ]))],
        'Q' => vec![Line(o(4.5, 0.0, 14.0, 4.5)), Line(l(&[(5.6, 10.2), (9.4, 14.4)]))],
        'R' => vec![
            Line(cat(vec![
                l(&[(0.0, 14.0), (0.0, 0.0), (5.0, 0.0)]),
                arc(5.0, 3.7, 3.7, 270.0, 450.0),
                l(&[(0.0, 7.4)]),
            ])),
            Line(l(&[(4.6, 7.4), (9.0, 14.0)])),
        ],
        'S' => vec![Line(cat(vec![
            bez((8.4, 2.4), (7.4, 0.2), (1.0, -0.6), (0.6, 3.6)),
            bez1((0.6, 3.6), (0.4, 7.0), (8.6, 6.2), (8.6, 10.2)),
            bez1((8.6, 10.2), (8.6, 14.8), (1.2, 14.6), (0.2, 11.5)),
        ]))],
        'T' => vec![Line(l(&[(0.0, 0.0), (9.0, 0.0)])), Line(l(&[(4.5, 0.0), (4.5, 14.0)]))],
        'U' => vec![Line(cat(vec![l(&[(0.0, 0.0), (0.0, 9.5)]), arc_n(4.5, 9.5, 4.5, 180.0, 0.0, 24), l(&[(9.0, 0.0)])]))],
        'V' => vec![Line(l(&[(0.0, 0.0), (4.5, 14.0), (9.0, 0.0)]))],
        'W' => vec![Line(l(&[(0.0, 0.0), (2.2, 14.0), (4.5, 3.6), (6.8, 14.0), (9.0, 0.0)]))],
        'X' => vec![Line(l(&[(0.0, 0.0), (9.0, 14.0)])), Line(l(&[(9.0, 0.0), (0.0, 14.0)]))],
        'Y' => vec![Line(l(&[(0.0, 0.0), (4.5, 7.2), (9.0, 0.0)])), Line(l(&[(4.5, 7.2), (4.5, 14.0)]))],
        'Z' => vec![Line(l(&[(0.4, 0.0), (9.0, 0.0), (0.0, 14.0), (9.0, 14.0)]))],
        '0' => vec![Line(o(4.5, 0.0, 14.0, 4.3))],
        '1' => vec![Line(l(&[(1.4, 3.0), (5.6, 0.0), (5.6, 14.0)]))],
        '2' => vec![Line(cat(vec![
            bez((0.3, 3.6), (0.8, -0.6), (8.8, -0.8), (8.6, 4.2)),
            bez1((8.6, 4.2), (8.4, 7.2), (2.0, 9.6), (0.0, 14.0)),
            l(&[(9.0, 14.0)]),
        ]))],
        '3' => vec![Line(cat(vec![
            l(&[(0.6, 0.0), (8.4, 0.0), (3.8, 5.6)]),
            bez1((3.8, 5.6), (9.6, 5.2), (9.8, 14.2), (4.5, 14.0)),
            bez1((4.5, 14.0), (2.2, 14.0), (0.8, 12.9), (0.2, 11.4)),
        ]))],
        '4' => vec![Line(l(&[(6.6, 14.0), (6.6, 0.0), (0.0, 10.0), (9.0, 10.0)]))],
        '5' => vec![Line(cat(vec![
            l(&[(8.4, 0.0), (1.0, 0.0), (0.5, 6.6)]),
            bez1((0.5, 6.6), (2.2, 5.2), (9.2, 4.6), (9.0, 9.7)),
            bez1((9.0, 9.7), (8.8, 14.6), (1.4, 14.8), (0.2, 11.6)),
        ]))],
        '6' => vec![Line(arc(4.5, 9.6, 4.4, 0.0, 360.0)), Line(bez((0.1, 9.6), (-0.2, 3.0), (3.2, -0.4), (7.8, 0.8)))],
        '7' => vec![Line(l(&[(0.0, 0.0), (9.0, 0.0), (3.0, 14.0)]))],
        '8' => vec![Line(arc(4.5, 3.55, 3.55, 0.0, 360.0)), Line(arc(4.5, 10.1, 3.9, 0.0, 360.0))],
        '9' => vec![Line(arc(4.5, 4.4, 4.4, 0.0, 360.0)), Line(bez((8.9, 4.4), (9.2, 11.0), (5.8, 14.4), (1.2, 13.2)))],
        '.' => vec![Dot(4.5, 13.0)],
        ',' => vec![Dot(4.5, 13.0), Line(l(&[(4.9, 13.2), (3.8, 16.0)]))],
        '-' => vec![Line(l(&[(1.6, 7.6), (7.4, 7.6)]))],
        ':' => vec![Dot(4.5, 4.6), Dot(4.5, 13.0)],
        '/' => vec![Line(l(&[(8.2, 0.0), (0.8, 14.0)]))],
        '\'' => vec![Line(l(&[(4.5, 0.0), (4.5, 3.6)]))],
        '!' => vec![Line(l(&[(4.5, 0.0), (4.5, 9.4)])), Dot(4.5, 13.0)],
        '?' => vec![
            Line(cat(vec![
                bez((0.4, 3.6), (0.4, -0.4), (8.6, -0.8), (8.6, 3.6)),
                bez1((8.6, 3.6), (8.6, 6.4), (4.5, 6.2), (4.5, 9.4)),
            ])),
            Dot(4.5, 13.0),
        ],
        '+' => vec![Line(l(&[(4.5, 3.6), (4.5, 11.4)])), Line(l(&[(0.6, 7.5), (8.4, 7.5)]))],
        '&' => vec![Line(cat(vec![
            bez((8.8, 14.0), (4.0, 8.6), (0.8, 6.2), (1.6, 2.6)),
            bez1((1.6, 2.6), (2.4, -0.8), (7.2, -0.6), (7.0, 2.8)),
            bez1((7.0, 2.8), (6.8, 5.6), (0.0, 7.4), (0.2, 10.6)),
            bez1((0.2, 10.6), (0.4, 15.2), (6.8, 14.8), (8.8, 9.2)),
        ]))],
        _ => Vec::new(),
    }
}

fn disc(pic: &mut Picture, cx: f32, cy: f32, r: f32, c: [u8; 4]) {
    let pts: Vec<(f32, f32)> = (0..24)
        .map(|k| {
            let a = (k as f32 * 15.0).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    pic.fill_poly(&pts, c);
}

/// `splitflap._draw_glyph`: round-jointed, round-capped strokes.
fn draw_glyph(pic: &mut Picture, ch: char, x0: f32, y0: f32, scale: f32, c: [u8; 4]) {
    let width = (STROKE * scale).max(1.0);
    let r = width / 2.0;
    // Pixel centres are at +0.5 in the rasteriser's coordinates.
    let at = |x: f32, y: f32| (x0 + x * scale + 0.5, y0 + y * scale + 0.5);
    for stroke in glyph(ch) {
        match stroke {
            Stroke::Dot(x, y) => {
                let (cx, cy) = at(x, y);
                disc(pic, cx, cy, r * 1.15, c);
            }
            Stroke::Line(pts) => {
                let pts: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| at(x, y)).collect();
                for w in pts.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let len = (dx * dx + dy * dy).sqrt();
                    if len < 1e-6 {
                        continue;
                    }
                    let (nx, ny) = (-dy / len * r, dx / len * r);
                    pic.fill_poly(&[(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)], c);
                }
                // Joints ('curve') and the round ends.
                for &(x, y) in &pts {
                    disc(pic, x, y, r, c);
                }
            }
        }
    }
}

/// `splitflap.glyph_tile(char, flap, ink, size)` at (`w`, `h`) pixels:
/// transparent round the flaps and in the split.
pub fn glyph_tile(ch: char, flap: [u8; 3], ink: [u8; 3], w: u32, h: u32) -> Picture {
    let mut tile = Picture::new(w, h, [0, 0, 0, 0]);
    let (wf, hf) = (w as f32, h as f32);
    let corner = wf * 0.07;
    let split = (hf * 0.012).max(0.5);
    let mid = hf / 2.0;
    let top = [0, 1, 2].map(|k| (flap[k] as f32 * 1.10 + 3.0).min(255.0) as u8);
    let bottom = [0, 1, 2].map(|k| (flap[k] as f32 * 0.86) as u8);
    let top_poly = Picture::rounded(0.0, 0.0, wf, mid - split, corner);
    let bottom_poly = Picture::rounded(0.0, mid + split, wf, hf, corner);
    tile.fill_poly(&top_poly, [top[0], top[1], top[2], 255]);
    tile.fill_poly(&bottom_poly, [bottom[0], bottom[1], bottom[2], 255]);
    // The shading down each flap (`ImageChops.add` of two multiplies: the
    // colour times twice the shade).
    for y in 0..h {
        let yc = y as f32 + 0.5;
        let value = if yc < mid {
            128.0 + (26.0 * (1.0 - yc / mid).powi(2)).floor()
        } else {
            128.0 - (30.0 * (1.0 - (yc - mid) / (hf - mid)).max(0.0).powi(3)).floor()
        };
        let f = value.clamp(0.0, 255.0) * 2.0 / 255.0;
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            for k in 0..3 {
                tile.px[i + k] = (tile.px[i + k] as f32 * f).min(255.0) as u8;
            }
        }
    }
    // The character: cap height about two thirds of the cell.
    let scale = hf * 0.62 / 14.0;
    let gx = (wf - 9.0 * scale) / 2.0;
    let gy = (hf - 14.0 * scale) / 2.0;
    draw_glyph(&mut tile, ch, gx, gy, scale, [ink[0], ink[1], ink[2], 255]);
    // The split over the character, and the axle's ends at the sides.
    let (s0, s1) = ((mid - split).round() as i32, (mid + split).round() as i32);
    for y in s0..s1.max(s0 + 1) {
        for x in 0..w as i32 {
            tile.put(x, y, [0, 0, 0, 0]);
        }
    }
    let axle = hf * 0.05;
    let tab = wf * 0.06;
    for x0 in [0.0, wf - tab] {
        tile.fill_rect(x0, mid - axle, x0 + tab, mid + axle, [6, 6, 7, 255]);
    }
    tile
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(p: &Picture, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.w + x) * 4) as usize;
        [p.px[i], p.px[i + 1], p.px[i + 2], p.px[i + 3]]
    }

    #[test]
    fn a_tile_has_its_flaps_its_split_and_its_character() {
        let blank = glyph_tile(' ', [26, 26, 28], [238, 238, 232], 72, 112);
        // Corners are rounded off; the split is open; the axle shows.
        assert_eq!(at(&blank, 0, 0)[3], 0);
        assert_eq!(at(&blank, 36, 56)[3], 0);
        assert_eq!(at(&blank, 1, 56), [6, 6, 7, 255]);
        // Top flap lighter than the bottom one.
        let (t, b) = (at(&blank, 36, 30), at(&blank, 36, 80));
        assert!(t[0] > b[0], "{t:?} {b:?}");
        // An I is a bar down the middle in the ink.
        let i = glyph_tile('I', [26, 26, 28], [238, 238, 232], 72, 112);
        assert!(at(&i, 36, 30)[0] > 200, "{:?}", at(&i, 36, 30));
        assert!(at(&i, 15, 30)[0] < 60);
        assert_eq!(glyph('~').len(), 0);
        for ch in " ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.,-:/'!?+&".chars().skip(1) {
            assert!(!glyph(ch).is_empty(), "{ch}");
        }
    }
}

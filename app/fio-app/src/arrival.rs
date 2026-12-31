//! Who has just come (the console's `arrive`): a circle of light and cracks
//! lie on the floor, hoops of light rise round the body, and in between are
//! fire, sparks, two strands of light that wind upwards, and stones.
//!
//! It stands in the world, piece by piece: what lies flat is flat, and each
//! flame, spark and stone has its own place, so that it is round from
//! wherever it is seen. The pieces are drawn with the fires
//! (`Effects::sync_fires`), all in one draw.
//!
//! Its pictures are white (`assets/textures/effects/arrival.png`) and get
//! their colour as they are read: the brightest stays white.

use fio_math::det;
use fio_sim::combat::Arrival;
#[cfg(test)]
use fio_sim::combat::Comer;

use crate::effects::{decode_image, Anim, FireInstance};

pub const SHEET: &str = "assets/textures/effects/arrival.png";
/// The sheet's cells, and how many in a row.
const CELL: usize = 256;
const ACROSS: usize = 8;
const CELLS: usize = 60;
// Where what is in it.
const FLAMES: [u32; 3] = [0, 12, 24];
const FLAME_LIFE: u32 = 12;
const RING: u32 = 36;
const RINGS: u32 = 5;
const CRACKS: u32 = 41;
const FLASH: u32 = 48;
const STREAK: u32 = 52;
const GLOW: u32 = 55;
const STONES: u32 = 58;

/// The circle on the floor, and how high its hoops rise.
const RADIUS: f64 = 58.0;
const HIGH: f64 = 104.0;
/// The circle's radius in its cell, whose half is 1.
const RING_AT: f64 = 0.9;
/// How far its light reaches, and how strong it is at most.
const LIGHT: (f64, f64) = (400.0, 3.2);

const FLAME_COUNT: u32 = 46;
const SPARKS: u32 = 26;
const STRAND: u32 = 22;
const STONE_COUNT: u32 = 11;
/// Beads of light on a hoop.
const BEADS: u32 = 60;

/// `tint` as light has it: as bright as light is (a dark orange is an orange
/// that is lit), and a little paler, for the glow would drown its hue.
fn lit(tint: [u8; 3]) -> [f32; 3] {
    let most = f32::from(tint.into_iter().max().unwrap_or(1).max(1));
    // (One that is dark by itself stays the darker one.)
    let bright = 0.8 + 0.2 * most / 255.0;
    tint.map(|c| (f32::from(c) / most).powf(0.74) * bright)
}

/// The sheet's pictures in the colour `tint`.
pub fn anim(sheet: &[u8], tint: [u8; 3]) -> Option<Anim> {
    let image = decode_image(sheet)?;
    let (w, h) = (image.size.0 as usize, image.size.1 as usize);
    if w != CELL * ACROSS || h < CELL * CELLS.div_ceil(ACROSS) {
        return None;
    }
    let colour = lit(tint).map(|c| c * 255.0);
    let look: Vec<[u8; 4]> = (0..=255u8)
        .map(|l| {
            let l = f32::from(l) / 255.0;
            // (Hot things go through a lighter shade of it to white.)
            let t = ((l - 0.4) / 0.6).clamp(0.0, 1.0);
            let white = 0.05 + 0.88 * t * t * t;
            let [r, g, b] = colour.map(|c| (c + (255.0 - c) * white) as u8);
            [r, g, b, ((l * 1.35).min(1.0) * 255.0) as u8]
        })
        .collect();
    let frames: Vec<Vec<u8>> = (0..CELLS)
        .map(|n| {
            let (x, y) = (n % ACROSS * CELL, n / ACROSS * CELL);
            let stone = n >= STONES as usize;
            let mut out = Vec::with_capacity(CELL * CELL * 4);
            for row in y..y + CELL {
                let from = (row * w + x) * 4;
                for p in image.rgba[from..from + CELL * 4].chunks_exact(4) {
                    out.extend(match (stone, p[0]) {
                        (true, 0) => [0; 4],
                        (true, l) => [l / 2, l / 2, l / 2, 255],
                        (false, l) => look[usize::from(l)],
                    });
                }
            }
            out
        })
        .collect();
    let held = fio_sim::pictures::hold(frames.iter().map(Vec::len).sum())?.into();
    Some(Anim {
        size: (CELL as u32, CELL as u32),
        cumulative: vec![1.0; frames.len()],
        frames,
        held,
    })
}

/// 0 before `a`, 1 after `b`, smooth in between.
fn ease(a: f64, b: f64, t: f64) -> f64 {
    let x = ((t - a) / (b - a)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Of `count` cells from `first`, each fainter than the one before, the one
/// that is as bright as `k`. None: not to be seen.
fn faded(first: u32, count: u32, k: f64) -> Option<u32> {
    let step = ((1.0 - k) * f64::from(count)) as u32;
    (k > 0.0).then(|| first + step.min(count - 1))
}

/// Its light at `now`: the light row's place, strength, colour and reach.
pub fn light(a: &Arrival, now: f64) -> Option<[f32; 16]> {
    let t = now - a.born;
    let k = ease(0.0, 0.45, t) * (1.0 - ease(1.3, Arrival::LASTS, t));
    if k <= 0.0 {
        return None;
    }
    let flash = 1.0 + 0.6 * ease(1.25, 1.36, t) * (1.0 - ease(1.36, 1.7, t));
    let [r, g, b] = lit(a.tint);
    let mut row = [0.0; 16];
    row[..8].copy_from_slice(&[
        a.at[0] as f32,
        (a.at[1] + 45.0 * a.size) as f32,
        a.at[2] as f32,
        (LIGHT.1 * k * flash) as f32,
        r,
        g,
        b,
        (LIGHT.0 * a.size) as f32,
    ]);
    Some(row)
}

/// Every piece of it at `now`, in the order in which it is drawn.
pub fn pieces(a: &Arrival, now: f64, eye: [f64; 3], out: &mut Vec<FireInstance>) {
    let t = now - a.born;
    if !(0.0..Arrival::LASTS).contains(&t) {
        return;
    }
    let turn = std::f64::consts::TAU;
    // The same number for the same piece each time, another for the next.
    let any = |k: u32, s: f64| ((f64::from(k) + 1.0 + a.seed as f64 * 0.37) * s).fract();
    let (g1, g2, g3) = (0.618_033_988_75, 0.754_877_666_25, 0.569_840_290_99);
    let piece = |x: f64, up: f64, z: f64, w: f64, h: f64, frame: u32| FireInstance {
        pos: [
            (a.at[0] + x * a.size) as f32,
            (a.at[1] + up * a.size) as f32,
            (a.at[2] + z * a.size) as f32,
        ],
        size: [(w * a.size) as f32, (h * a.size) as f32],
        frame,
    };
    let flat = |up: f64, radius: f64, frame: u32| {
        let across = 2.0 * radius / RING_AT;
        // (A height below 0: it lies down.)
        piece(0.0, up, 0.0, across, -across, frame)
    };

    // On the floor: the circle opens, the cracks run out from the middle, and
    // when the fire has burnt out it flashes, widens and is gone.
    if let Some(ring) = faded(RING, RINGS, 1.0 - ease(1.4, 1.95, t)) {
        let open = 0.12 + 0.88 * ease(0.0, 0.26, t) + 0.24 * ease(1.36, 1.9, t);
        out.push(flat(1.4, RADIUS * open, ring));
    }
    let crack = match t {
        t if t < 0.08 => None,
        t if t < 0.3 => Some(CRACKS + ((t - 0.08) / 0.22 * 3.0) as u32),
        _ => faded(CRACKS + 3, 4, 1.0 - ease(1.3, 1.65, t)),
    };
    out.extend(crack.map(|c| flat(1.1, RADIUS, c)));
    if (1.28..1.7).contains(&t) {
        let n = ((t - 1.28) / 0.42 * 4.0) as u32;
        out.push(flat(
            1.7,
            RADIUS * (0.75 + 0.5 * (t - 1.28)),
            FLASH + n.min(3),
        ));
    }

    // (Who looks out of it sees the light and the rings, not only fire.)
    let inside = (eye[0] - a.at[0]).hypot(eye[2] - a.at[2]) < RADIUS * a.size * 0.8
        && (-20.0..150.0).contains(&((eye[1] - a.at[1]) / a.size));

    // Round the body, from the far side to the near one.
    let begun = out.len();
    // A column of light, before the fire.
    if !inside && (0.28..0.85).contains(&t) {
        let k = ease(0.28, 0.4, t) * (1.0 - ease(0.5, 0.85, t));
        let wide = 30.0 + 50.0 * ease(0.3, 0.85, t);
        if let Some(c) = faded(STREAK, 3, k) {
            out.push(piece(0.0, 72.0, 0.0, wide, 190.0, c));
        }
    }
    for k in 0..FLAME_COUNT {
        let lasts = 0.62 + 0.4 * any(k, g2);
        let age = (t - 0.32 - 0.98 * f64::from(k) / f64::from(FLAME_COUNT)) / lasts;
        if inside || !(0.0..1.0).contains(&age) {
            continue;
        }
        let way = any(k, g1) * turn + age * 1.5;
        let from = 5.0 + 23.0 * any(k, g3).sqrt();
        let r = from * (1.0 + 0.75 * age);
        let up = 13.0 + any(k, 0.414_213_56) * 22.0 + (48.0 + 62.0 * any(k, g2)) * age;
        let size = 48.0 + 48.0 * age + 14.0 * any(k, g3);
        // (Every other one is its own mirror image.)
        let wide = if k % 2 == 0 { size } else { -size };
        let cell = FLAMES[k as usize % 3] + (age * f64::from(FLAME_LIFE)) as u32;
        let (x, z) = (r * det::cos(way), r * det::sin(way));
        out.push(piece(x, up, z, wide, size * 1.15, cell));
    }
    for k in 0..SPARKS {
        let age = (t - 0.35 - 1.05 * any(k, g1)) / (0.45 + 0.35 * any(k, g2));
        if !(0.0..1.0).contains(&age) {
            continue;
        }
        let (way, r) = (any(k, g3) * turn, 14.0 + 40.0 * any(k, 0.414_213_56));
        let up = 4.0 + 80.0 * age * (0.5 + any(k, g2));
        let Some(cell) = faded(STREAK, 3, 1.0 - age * age) else {
            continue;
        };
        let (x, z) = (r * det::cos(way), r * det::sin(way));
        out.push(piece(x, up, z, 12.0, 14.0 + 12.0 * any(k, g1), cell));
    }
    // Two strands wind up round the body.
    for k in 0..2 * STRAND {
        let (strand, n) = (k % 2, f64::from(k / 2) / f64::from(STRAND));
        let head = (t - 0.55) / 0.85;
        let at = head - n * 0.42;
        if !(0.0..1.0).contains(&at) {
            continue;
        }
        let way = at * turn * 1.6 + f64::from(strand) * turn / 2.0;
        let r = 45.0 - 9.0 * at;
        let bright = (1.0 - n) * (1.0 - ease(0.75, 1.0, at));
        let Some(cell) = faded(GLOW, 3, bright) else {
            continue;
        };
        let (x, z) = (r * det::cos(way), r * det::sin(way));
        let size = 24.0 * (1.0 - 0.6 * n);
        out.push(piece(x, 4.0 + 100.0 * at, z, size, size, cell));
    }
    // Stones fly up out of the floor and fall back.
    for k in 0..STONE_COUNT {
        let age = t - 0.36 - 0.35 * any(k, g1);
        let speed = 150.0 + 90.0 * any(k, g2);
        let up = 2.0 + speed * age - 190.0 * age * age;
        if age < 0.0 || up < 1.0 {
            continue;
        }
        let way = any(k, g3) * turn;
        let r = 20.0 + (24.0 + 30.0 * any(k, g2)) * age;
        let size = 5.0 + 6.0 * any(k, 0.414_213_56);
        let (x, z) = (r * det::cos(way), r * det::sin(way));
        out.push(piece(x, up, z, size, size, STONES + k % 2));
    }
    // The hoops, one after the other.
    for start in [0.3, 0.68] {
        let k = (t - start) / 0.62;
        if let (true, Some(ring)) = (k > 0.0, faded(RING, RINGS, 1.0 - ease(0.72, 1.0, k))) {
            // (Fast at first.)
            let up = 1.0 - (1.0 - k.min(1.0)) * (1.0 - k.min(1.0));
            let (high, r) = (2.0 + HIGH * up, RADIUS * (0.42 + 0.36 * up));
            out.push(flat(high, r, ring));
            // (Seen from its own height a flat ring is nothing: beads of
            // light on it are.)
            let Some(bead) = faded(GLOW, 3, 1.0 - ease(0.6, 1.0, k)) else {
                continue;
            };
            for n in 0..BEADS {
                let way = f64::from(n) / f64::from(BEADS) * turn;
                let (x, z) = (r * det::cos(way), r * det::sin(way));
                out.push(piece(x, high, z, 12.0, 12.0, bead));
            }
        }
    }
    let far = |p: &FireInstance| {
        (0..3)
            .map(|i| (f64::from(p.pos[i]) - eye[i]).powi(2))
            .sum::<f64>()
    };
    out[begun..].sort_by(|a, b| far(b).total_cmp(&far(a)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one() -> Arrival {
        Arrival {
            who: Comer::Place,
            at: [100.0, 20.0, -40.0],
            tint: [190, 72, 18],
            size: 1.0,
            seed: 3,
            born: 5.0,
        }
    }

    #[test]
    fn it_opens_on_the_floor_rises_and_is_gone() {
        let at = |t: f64| {
            let mut out = Vec::new();
            pieces(&one(), 5.0 + t, [0.0; 3], &mut out);
            out
        };
        assert!(at(-0.1).is_empty());
        // First only the circle, which lies on the floor.
        let first = at(0.02);
        assert_eq!(first.len(), 1);
        assert!(first[0].size[1] < 0.0 && first[0].pos[1] < 23.0);
        // In the middle of it there is something on every side of the body.
        let full = at(0.95);
        assert!(full.len() > 40, "{}", full.len());
        for side in [-1.0, 1.0] {
            let there = |p: &&FireInstance| (p.pos[2] + 40.0) * side > 8.0;
            assert!(full.iter().filter(there).count() > 8);
        }
        assert!(full.iter().all(|p| p.frame < CELLS as u32));
        assert!(at(Arrival::LASTS).is_empty());
        assert!(light(&one(), 5.9).is_some() && light(&one(), 9.0).is_none());
    }

    #[test]
    fn the_pictures_are_white_and_take_the_colour() {
        let sheet = std::fs::read(format!("../../{SHEET}")).unwrap();
        let a = anim(&sheet, [190, 72, 18]).unwrap();
        assert_eq!(a.frames.len(), CELLS);
        // White in the middle of a glow, orange round it.
        let glow = &a.frames[GLOW as usize];
        let texel = |x: usize| &glow[(128 * CELL + x) * 4..][..4];
        assert!(texel(128)[2] > 190, "{:?}", texel(128));
        let edge = texel(128 + 42);
        assert!(edge[0] > 230 && edge[2] < 120 && edge[3] > 20, "{edge:?}");
    }
}

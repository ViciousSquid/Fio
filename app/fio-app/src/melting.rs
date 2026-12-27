//! What dies sinks down and flows into its remains: the picture of it alive
//! falls apart into grains, feet first, and each grain runs to its own place
//! in the picture of it dead (owner: "sinks and flows"). An Angel does not:
//! it goes in on itself and leaves nothing (`sprites::Imploding`).
//!
//! The two pictures are read and matched on a thread as somebody dies, which
//! goes on looking alive for the frame or two it takes. Then it is painted
//! anew each frame onto a texture kept for that (`Textures::canvas`), as the
//! clock says, so it is as smooth as the frame rate and costs nothing while
//! nobody dies.

use image::RgbaImage;

/// How long it takes, in seconds.
pub const TAKES: f64 = 0.55;
/// Pixels a side of the picture painted: the whole of the sprite's quad.
pub const SIDE: u32 = 256;
/// How many may sink at once; whoever dies beyond them is dead at once.
pub const MOST: usize = 8;

/// The columns the grains are matched in: what is on the left stays there.
const COLUMNS: usize = 40;
/// A pixel fainter than this is not there.
const SOLID: u8 = 128;

#[derive(Clone, Copy)]
struct Grain {
    from: [f32; 2],
    to: [f32; 2],
    /// 1 at the head, 0 at the feet: how late it lets go.
    high: f32,
    alive: [u8; 3],
    dead: [u8; 3],
}

/// Somebody between alive and dead.
pub struct Body {
    grains: Vec<Grain>,
    /// What is not covered: see through, in the body's mean colour, so that
    /// nothing dark shows at the edges.
    clear: [u8; 4],
}

type Pixel = ([f32; 2], [u8; 3]);

/// The pixels there are of `img`, drawn on a square of [`SIDE`] of which it
/// takes `part` (across, up and down) about the middle.
fn pixels(img: &RgbaImage, part: [f32; 2]) -> Vec<Pixel> {
    let side = SIDE as f32;
    let (w, h) = img.dimensions();
    let mut out = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            let at = [x, y].map(|v| (v as f32 + 0.5) / side - 0.5);
            let uv = [at[0] / part[0] + 0.5, at[1] / part[1] + 0.5];
            if uv.iter().any(|v| !(0.0..1.0).contains(v)) {
                continue;
            }
            let p = img.get_pixel(
                ((uv[0] * w as f32) as u32).min(w - 1),
                ((uv[1] * h as f32) as u32).min(h - 1),
            );
            if p.0[3] >= SOLID {
                out.push(([x as f32, y as f32], [p.0[0], p.0[1], p.0[2]]));
            }
        }
    }
    out
}

/// `all` in columns of as many each, every column from the top down.
fn in_columns(mut all: Vec<Pixel>) -> Vec<Pixel> {
    all.sort_by(|a, b| {
        (a.0[0], a.0[1])
            .partial_cmp(&(b.0[0], b.0[1]))
            .expect("pixels have places")
    });
    let each = all.len().div_ceil(COLUMNS).max(1);
    for column in all.chunks_mut(each) {
        column.sort_by(|a, b| {
            (a.0[1], a.0[0])
                .partial_cmp(&(b.0[1], b.0[0]))
                .expect("pixels have places")
        });
    }
    all
}

impl Body {
    /// From `alive` to `dead`, on a quad as large as the dead one's, of which
    /// the living picture takes `part`. None: one of them is empty.
    pub fn of(alive: &RgbaImage, dead: &RgbaImage, part: [f32; 2]) -> Option<Body> {
        let a = in_columns(pixels(alive, part));
        let d = pixels(dead, [1.0; 2]);
        if a.is_empty() || d.is_empty() {
            return None;
        }
        // As many places as grains: spread evenly over the remains, so that
        // none of them stays bare when there are fewer, and no part of them
        // is favoured when there are more.
        let places: Vec<Pixel> = (0..a.len())
            .map(|i| d[(i * d.len() + d.len() / 2) / a.len()])
            .collect();
        let places = in_columns(places);
        let (top, low) = a.iter().fold((f32::MAX, f32::MIN), |(t, l), g| {
            (t.min(g.0[1]), l.max(g.0[1]))
        });
        let tall = (low - top).max(1.0);
        let mut mean = [0u64; 3];
        let mut grains: Vec<Grain> = a
            .iter()
            .zip(&places)
            .map(|(g, p)| {
                for (m, c) in mean.iter_mut().zip(g.1) {
                    *m += u64::from(c);
                }
                Grain {
                    from: g.0,
                    to: p.0,
                    high: (low - g.0[1]) / tall,
                    alive: g.1,
                    dead: p.1,
                }
            })
            .collect();
        // What was above lies over what was below it.
        grains.sort_by(|a, b| b.from[1].total_cmp(&a.from[1]));
        let [r, g, b] = mean.map(|m| (m / a.len() as u64) as u8);
        Some(Body {
            grains,
            clear: [r, g, b, 0],
        })
    }

    /// It `gone` (0 to 1) of the way: [`SIDE`] square, RGBA.
    pub fn at(&self, gone: f32) -> Vec<u8> {
        let side = SIDE as usize;
        let mut px: Vec<u8> = self.clear.repeat(side * side);
        let gone = gone.clamp(0.0, 1.0);
        let ease = |t: f32| {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let mut put = |x: usize, y: usize, c: [u8; 3]| {
            if x < side && y < side {
                let i = (y * side + x) * 4;
                px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        };
        for g in &self.grains {
            // The feet give way first and the head follows, faster and faster.
            let v = ((gone - 0.22 * g.high) / 0.78).clamp(0.0, 1.0);
            let fall = v.powf(1.45);
            let spread = ease(v);
            let x = g.from[0] + (g.to[0] - g.from[0]) * spread;
            let y = g.from[1] + (g.to[1] - g.from[1]) * fall;
            let turned = ease((v - 0.35) / 0.65);
            let mix = |k: usize| {
                let (a, d) = (f32::from(g.alive[k]), f32::from(g.dead[k]));
                (a + (d - a) * turned) as u8
            };
            let c = [mix(0), mix(1), mix(2)];
            let (x, y) = ((x + 0.5) as usize, (y + 0.5) as usize);
            put(x, y, c);
            // Two by two while it moves: no gaps between the grains.
            if v > 0.0 {
                put(x + 1, y, c);
                put(x, y + 1, c);
                put(x + 1, y + 1, c);
            }
        }
        px
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(w: u32, h: u32, there: std::ops::Range<u32>, c: [u8; 3]) -> RgbaImage {
        RgbaImage::from_fn(w, h, |_, y| {
            let a = if there.contains(&y) { 255 } else { 0 };
            image::Rgba([c[0], c[1], c[2], a])
        })
    }

    fn there(px: &[u8]) -> (usize, usize, usize) {
        let side = SIDE as usize;
        let rows: Vec<usize> = px
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, p)| p[3] > 0)
            .map(|(i, _)| i / side)
            .collect();
        (
            rows.len(),
            *rows.iter().min().unwrap(),
            *rows.iter().max().unwrap(),
        )
    }

    #[test]
    fn it_starts_as_the_living_and_ends_as_the_dead() {
        let (red, blue) = ([200, 10, 10], [10, 10, 200]);
        let alive = block(64, 128, 0..128, red);
        let dead = block(80, 40, 30..40, blue);
        let b = Body::of(&alive, &dead, [1.0; 2]).unwrap();
        let first = b.at(0.0);
        assert_eq!(there(&first), (256 * 256, 0, 255));
        assert!(first.chunks_exact(4).all(|p| p[..3] == red));
        let last = b.at(1.0);
        let (n, top, low) = there(&last);
        assert_eq!((top, low), (192, 255));
        assert_eq!(n, 256 * 64, "the remains have no holes");
        assert!((last.chunks_exact(4).filter(|p| p[3] > 0)).all(|p| p[..3] == blue));
        // Between them it only ever sinks.
        let tops: Vec<usize> = (0..=10).map(|i| there(&b.at(i as f32 / 10.0)).1).collect();
        assert!(tops.windows(2).all(|w| w[0] <= w[1]), "{tops:?}");
    }

    #[test]
    fn few_grains_cover_all_of_large_remains_evenly() {
        let alive = block(64, 64, 0..16, [9; 3]);
        let dead = block(64, 64, 32..64, [7; 3]);
        let b = Body::of(&alive, &dead, [1.0; 2]).unwrap();
        let (n, top, low) = there(&b.at(1.0));
        assert!(top <= 130 && low == 255, "{top} {low}");
        // Half as many grains as places, two by two: nearly all of it.
        assert!(n > 256 * 128 * 8 / 10, "{n}");
        // A larger living picture's middle is still the middle.
        let b = Body::of(&alive, &dead, [0.5; 2]).unwrap();
        let (_, top, low) = there(&b.at(0.0));
        assert_eq!((top, low), (64, 95));
        let none = block(8, 8, 0..0, [0; 3]);
        assert!(Body::of(&none, &dead, [1.0; 2]).is_none());
        assert!(Body::of(&alive, &none, [1.0; 2]).is_none());
    }
}

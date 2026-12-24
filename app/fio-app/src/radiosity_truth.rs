//! `radiosity` against the true answer: rays followed from surface to surface
//! until they reach the sky, under a sky as light everywhere, for two scenes
//! of boxes: a white room with a red wall, a green one and a white box, one
//! side open; and a white house on grass with a porch.

use super::*;
use crate::skylight::{self, Solid};

type V = [f64; 3];

/// A box and what it gives back of the light on it.
struct Thing {
    lo: V,
    hi: V,
    colour: [f64; 3],
}

fn thing(lo: V, hi: V, rgb: [f64; 3]) -> Thing {
    let colour =
        crate::hd::to_linear(rgb.map(|c| c / 255.0)).map(|c| c.min(f64::from(MOST_ALBEDO)));
    Thing { lo, hi, colour }
}

const WHITE: V = [235.0; 3];

/// Red on the left, green on the right, open toward +z.
fn room() -> Vec<Thing> {
    vec![
        thing([-1024.0, -16.0, -1024.0], [1024.0, 0.0, 1024.0], [150.0; 3]),
        thing([-256.0, 0.0, -256.0], [256.0, 8.0, 256.0], WHITE),
        thing([-272.0, 256.0, -272.0], [272.0, 272.0, 256.0], WHITE),
        thing([-272.0, 0.0, -272.0], [272.0, 256.0, -256.0], WHITE),
        thing(
            [-272.0, 0.0, -256.0],
            [-256.0, 256.0, 256.0],
            [220.0, 30.0, 25.0],
        ),
        thing(
            [256.0, 0.0, -256.0],
            [272.0, 256.0, 256.0],
            [30.0, 170.0, 40.0],
        ),
        thing([-60.0, 8.0, -100.0], [60.0, 110.0, 20.0], WHITE),
    ]
}

/// Blocks in the open, and the sun.
fn outdoors() -> Vec<Thing> {
    vec![
        thing(
            [-2048.0, -16.0, -2048.0],
            [2048.0, 0.0, 2048.0],
            [70.0, 140.0, 40.0],
        ),
        thing([-300.0, 0.0, -300.0], [100.0, 260.0, 0.0], WHITE),
        thing(
            [260.0, 0.0, -300.0],
            [520.0, 320.0, 0.0],
            [170.0, 60.0, 40.0],
        ),
        thing([-300.0, 140.0, 0.0], [100.0, 148.0, 140.0], WHITE),
        thing([-300.0, 0.0, 124.0], [-284.0, 140.0, 140.0], WHITE),
        thing([84.0, 0.0, 124.0], [100.0, 140.0, 140.0], WHITE),
        thing(
            [-700.0, 0.0, 200.0],
            [-692.0, 160.0, 700.0],
            [40.0, 60.0, 200.0],
        ),
        thing(
            [-20.0, 0.0, 140.0],
            [40.0, 2.0, 900.0],
            [190.0, 170.0, 130.0],
        ),
    ]
}

/// The nearest thing from `o` toward `d`: how far, its normal, which.
fn hit(things: &[Thing], o: V, d: V) -> Option<(f64, V, usize)> {
    let mut best: Option<(f64, V, usize)> = None;
    for (i, t) in things.iter().enumerate() {
        let (mut enter, mut leave, mut axis) = (1e-6, f64::INFINITY, 0);
        for a in 0..3 {
            let (p, q) = ((t.lo[a] - o[a]) / d[a], (t.hi[a] - o[a]) / d[a]);
            if p.min(q) > enter {
                (enter, axis) = (p.min(q), a);
            }
            leave = f64::min(leave, p.max(q));
        }
        if enter <= leave && enter > 1e-5 && best.is_none_or(|b| enter < b.0) {
            let mut n = [0.0; 3];
            n[axis] = -d[axis].signum();
            best = Some((enter, n, i));
        }
    }
    best
}

/// The light on a surface at `p` facing `n`, over that of an open sky on one
/// facing up, with 0, 1, .. 8 bounces, by `rays` rays.
fn truth(things: &[Thing], p: V, n: V, rays: usize) -> [V; 9] {
    let mut seed = 88172645463325252u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut out = [[0.0; 3]; 9];
    for _ in 0..rays {
        let (mut o, mut n, mut weight) = (p, n, [1.0; 3]);
        for bounce in 0..9 {
            // (More rays the more they count: by the cosine.)
            let (u, turn) = (random(), random() * std::f64::consts::TAU);
            let a = (0..3).find(|a| n[*a] != 0.0).expect("a normal");
            let mut d = [0.0; 3];
            d[a] = (1.0 - u).sqrt() * n[a];
            d[(a + 1) % 3] = u.sqrt() * turn.cos();
            d[(a + 2) % 3] = u.sqrt() * turn.sin();
            o = [0, 1, 2].map(|a| o[a] + n[a] * 0.01);
            let Some((t, m, i)) = hit(things, o, d) else {
                if d[1] > 0.0 {
                    for o in &mut out[bounce..] {
                        *o = [0, 1, 2].map(|c| o[c] + weight[c] / rays as f64);
                    }
                }
                break;
            };
            o = [0, 1, 2].map(|a| o[a] + d[a] * t);
            n = m;
            weight = [0, 1, 2].map(|c| weight[c] * things[i].colour[c]);
        }
    }
    out
}

struct Made {
    grid: Grid,
    solid: Vec<bool>,
    light: Vec<f32>,
    filled: Vec<u32>,
    colours: Vec<[Light; 6]>,
}

fn made(things: &[Thing]) -> Made {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for t in things {
        lo = [0, 1, 2].map(|a| t.lo[a].min(lo[a]));
        hi = [0, 1, 2].map(|a| t.hi[a].max(hi[a]));
    }
    let grid = skylight::grid_for(lo, hi, None);
    let solids: Vec<Solid> = things
        .iter()
        .map(|t| Solid::Box { lo: t.lo, hi: t.hi })
        .collect();
    let filled = skylight::voxelise_by((0..).zip(&solids), &grid);
    let solid: Vec<bool> = filled.iter().map(|f| *f != 0).collect();
    let light = skylight::spread(&solid, &grid, skylight::SPREAD);
    let colours = things
        .iter()
        .map(|t| {
            [[
                t.colour[0] as f32,
                t.colour[1] as f32,
                t.colour[2] as f32,
                0.0,
            ]; 6]
        })
        .collect();
    Made {
        grid,
        solid,
        light,
        filled,
        colours,
    }
}

impl Made {
    fn bounce(&self, bounces: u8) -> Bounced {
        bounce(
            &self.filled,
            &self.light,
            &self.grid,
            &self.colours,
            None,
            bounces,
        )
    }

    /// What the picture has of the sky's own light on a surface at `p`
    /// facing `side`, and what `b` adds there, as the shader reads them.
    fn read(&self, b: &Bounced, p: V, side: usize) -> (f64, V) {
        let g = &self.grid;
        let mut q = p;
        q[side / 2] += g.cell * skylight::SURFACE_OFFSET * (side as f64 % 2.0 * 2.0 - 1.0);
        let was = skylight::sample(&self.light, &self.solid, g, q) * f64::from(SKY_ON[side]);
        let size = [b.size[0], b.size[1], b.size[2] / 6];
        let at = [0, 1, 2].map(|a| {
            ((q[a] - g.origin[a]) / g.cell * 0.5 - 0.5).clamp(0.0, size[a] as f64 - 1.001)
        });
        let mut sum = [0.0; 3];
        for k in 0..8 {
            let up = [k & 1, k >> 1 & 1, k >> 2];
            let share: f64 = (0..3)
                .map(|a| {
                    if up[a] == 1 {
                        at[a].fract()
                    } else {
                        1.0 - at[a].fract()
                    }
                })
                .product();
            let [x, y, z] = [0, 1, 2].map(|a| at[a] as usize + up[a]);
            let l = unpack(b.texels[((side * size[2] + z) * size[1] + y) * size[0] + x]);
            sum = [0, 1, 2].map(|c| sum[c] + l[c] * share);
        }
        (was, sum)
    }
}

fn unpack(t: u32) -> V {
    [(t & 0x7ff, 6), (t >> 11 & 0x7ff, 6), (t >> 22, 5)].map(|(v, fraction)| {
        if v == 0 {
            return 0.0;
        }
        f64::from(f32::from_bits((v + (112 << fraction)) << (23 - fraction)))
    })
}

fn luma(c: V) -> f64 {
    crate::hd::luminance(c)
}

type Spot = (&'static str, V, usize);

const ROOM_SPOTS: [Spot; 10] = [
    ("floor by red", [-220.0, 8.0, 0.0], 3),
    ("floor middle", [0.0, 8.0, 140.0], 3),
    ("floor by green", [220.0, 8.0, 0.0], 3),
    ("box, red's side", [-60.0, 60.0, -40.0], 0),
    ("box, green's side", [60.0, 60.0, -40.0], 1),
    ("box, front", [0.0, 60.0, 20.0], 5),
    ("ceiling by red", [-200.0, 256.0, 0.0], 2),
    ("ceiling middle", [0.0, 256.0, 0.0], 2),
    ("back by red", [-220.0, 128.0, -256.0], 5),
    ("back middle", [0.0, 180.0, -256.0], 5),
];

const OUTDOOR_SPOTS: [Spot; 5] = [
    ("wall in porch, low", [-100.0, 30.0, 0.0], 5),
    ("wall in porch, high", [-100.0, 110.0, 0.0], 5),
    ("under the porch roof", [-100.0, 140.0, 70.0], 2),
    ("wall over the porch", [-100.0, 220.0, 0.0], 5),
    ("house by the brick", [100.0, 60.0, -150.0], 1),
];

/// Each spot: the true colour of all the light there and how much brighter
/// the bounces make it, against the volume's.
#[test]
fn it_comes_near_the_true_light() {
    for (name, things, spots) in [
        ("room", room(), &ROOM_SPOTS[..]),
        ("outdoors", outdoors(), &OUTDOOR_SPOTS[..]),
    ] {
        let made = made(&things);
        for bounces in [1u8, 2, 8] {
            let b = made.bounce(bounces);
            let (mut hue_off, mut more, mut true_more) = (0f64, 0.0, 0.0);
            for &(spot, p, side) in spots {
                let mut n = [0.0; 3];
                n[side / 2] = side as f64 % 2.0 * 2.0 - 1.0;
                let t = truth(&things, p, n, 4000);
                let (want, sky) = (t[bounces as usize], luma(t[0]));
                let (was, adds) = made.read(&b, p, side);
                let got = adds.map(|a| a + was);
                // Red over green, blue over green: of a white surface there.
                let hue = |c: V| [c[0] / c[1], c[2] / c[1]];
                let off = [0, 1].map(|i| (hue(got)[i] / hue(want)[i]).ln().abs());
                println!(
                    "{name} {bounces} {spot:21} true {:.2?} +{:.3}  volume {:.2?} +{:.3}",
                    hue(want),
                    luma(want) - sky,
                    hue(got),
                    luma(adds)
                );
                hue_off += (off[0] + off[1]) / 2.0 / spots.len() as f64;
                more += luma(adds);
                true_more += luma(want) - sky;
            }
            println!(
                "{name} {bounces}: hue off by {:.0} %, brighter by {more:.2} for {true_more:.2}",
                (hue_off.exp() - 1.0) * 100.0
            );
            assert!(hue_off < 0.25, "{name} {bounces}: {hue_off}");
            assert!(
                (0.6..1.6).contains(&(more / true_more)),
                "{name} {bounces}: {more} for {true_more}"
            );
        }
    }
}

/// The sides of the box: red toward the red wall, green toward the green.
#[test]
fn a_box_takes_each_walls_colour_on_its_own_side() {
    let made = made(&room());
    for bounces in [1, 2, 8] {
        let b = made.bounce(bounces);
        let of = |spot: usize| {
            let (_, p, side) = ROOM_SPOTS[spot];
            let (was, adds) = made.read(&b, p, side);
            adds.map(|a| a + was)
        };
        let (red, green, floor) = (of(3), of(4), of(0));
        assert!(red[0] > red[1] * 1.15, "{bounces}: {red:?}");
        assert!(green[1] > green[0] * 1.1, "{bounces}: {green:?}");
        assert!(floor[0] > floor[1] * 1.1, "{bounces}: {floor:?}");
    }
}

/// More bounces are more light, each less than the one before it, and none
/// is worked out once no more is to be seen.
#[test]
fn the_bounces_settle() {
    let made = made(&room());
    let total = |n: u8| {
        made.bounce(n)
            .texels
            .iter()
            .map(|t| luma(unpack(*t)))
            .sum::<f64>()
    };
    let light: Vec<f64> = (1..=8).map(total).collect();
    let steps: Vec<f64> = light.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(
        steps.iter().all(|s| *s > 0.0) && steps.windows(2).all(|s| s[1] < s[0]),
        "{light:?}"
    );
    assert!(steps[6] < light[0] * 0.1, "{light:?}");
    // Black surfaces give nothing back.
    let black = Made {
        colours: vec![[[0.0; 4]; 6]; 7],
        ..made
    };
    let b = black.bounce(8);
    assert_eq!((b.bounces, b.texels.iter().max()), (0, Some(&0)));
}

/// A wall one small cell thick across the whole grid, red ground on one
/// side of it only: past it no light at all of the ground's.
#[test]
fn a_wall_lets_no_light_through() {
    let grid = Grid {
        origin: [-256.0, 0.0, -256.0],
        cell: 16.0,
        shape: [32; 3],
        follows: false,
    };
    for (at, thick) in [(0.0, 1.0), (0.0, 16.0), (16.0, 16.0)] {
        let b = |lo, hi| Solid::Box { lo, hi };
        let solids = [
            b([-256.0, 0.0, -256.0], [at, 32.0, 256.0]),
            b([at, 0.0, -256.0], [at + thick, 512.0, 256.0]),
        ];
        let filled = skylight::voxelise_by((0..).zip(&solids), &grid);
        // (Dark past it, as a closed room is: nothing comes in over the rim.)
        let lit = |i: usize| f64::from((i % 32) as u32) * 16.0 - 256.0 < at;
        let light = filled.iter().enumerate();
        let light: Vec<f32> = light.map(|(i, f)| f32::from(*f == 0 && lit(i))).collect();
        let colours = [[[0.8, 0.0, 0.0, 0.0]; 6], [[0.0; 4]; 6]];
        let out = bounce(&filled, &light, &grid, &colours, None, 8);
        let mut most = 0f64;
        for (i, t) in out.texels.iter().enumerate() {
            let x = i % 16;
            let l = unpack(*t);
            // (Past the wall's own cells: they face both ways.)
            assert!(x < 10 || l == [0.0; 3], "{at} {thick}: {l:?} at {x}");
            most = most.max(l[0]);
        }
        assert!(most > 0.2);
    }
}

/// The sun on the grass counts for more of its green than the sky's light.
#[test]
fn the_sun_on_a_surface_gives_more_back() {
    let made = made(&outdoors());
    let sun = Sun::new([0.0, 0.7, 0.7], [3.0; 3], [1.0; 3]);
    let lit = bounce(&made.filled, &made.light, &made.grid, &made.colours, sun, 1);
    let (_, p, side) = OUTDOOR_SPOTS[3];
    let (plain, sunny) = (
        made.read(&made.bounce(1), p, side).1,
        made.read(&lit, p, side).1,
    );
    assert!(luma(sunny) > luma(plain) * 1.5, "{sunny:?} {plain:?}");
}

/// A window on a large map moves on by eight cells: where the shader shows
/// it whole (a sixth in from its rim), the light is what it was: all but one
/// place in a hundred to 0.03 of the sky's.
#[test]
fn a_window_that_follows_the_view_shows_no_jump() {
    let block = |k: i32, l: i32| {
        let (x, z) = (f64::from(k) * 512.0, f64::from(l) * 512.0);
        Solid::Box {
            lo: [x, 32.0, z],
            hi: [x + 256.0, 256.0, z + 256.0],
        }
    };
    let mut solids = vec![Solid::Box {
        lo: [-9e3, 0.0, -9e3],
        hi: [9e3, 32.0, 9e3],
    }];
    solids.extend((0..400).map(|i| block(i % 20 - 10, i / 20 - 10)));
    let colours: Vec<_> = (0..401)
        .map(|k| {
            [
                [0.5, 0.1, 0.1, 0.0],
                [0.1, 0.5, 0.1, 0.0],
                [0.6, 0.6, 0.6, 0.0],
            ][k % 3]
        })
        .map(|c| [c; 6])
        .collect();
    let made = |first: f64| {
        let grid = Grid {
            origin: [first * 32.0, 0.0, -32.0 * 80.0],
            cell: 32.0,
            shape: [160, 20, 160],
            follows: true,
        };
        let filled = skylight::voxelise_by((0..).zip(&solids), &grid);
        let solid: Vec<bool> = filled.iter().map(|f| *f != 0).collect();
        let light = skylight::spread(&solid, &grid, skylight::SPREAD);
        bounce(&filled, &light, &grid, &colours, None, 2)
    };
    // (Eight small cells are four of its own.)
    let (was, is) = (made(-80.0), made(-72.0));
    let mut off: Vec<f64> = Vec::new();
    for (i, t) in is.texels.iter().enumerate() {
        let (x, z) = (i % 80, i / 800 % 80);
        if (14..62).contains(&x) && (14..66).contains(&z) {
            let (a, b) = (unpack(*t), unpack(was.texels[i + 4]));
            off.push((0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f64::max));
        }
    }
    off.sort_by(f64::total_cmp);
    let of = |share: f64| off[((off.len() - 1) as f64 * share) as usize];
    assert!(
        of(0.99) < 0.03 && of(1.0) < 0.07,
        "{} {}",
        of(0.99),
        of(1.0)
    );
}

#[test]
fn a_skin_has_the_colour_of_each_side() {
    let face = |n: [f32; 3], size: f32, bits: f32, tex: f32| {
        let (u, v) = if n[1] != 0.0 { (0, 2) } else { (1, 2) };
        [[0.0, 0.0], [size, 0.0], [0.0, size]].map(|q| {
            let mut x: Vertex = [0.0; 16];
            (x[u], x[v]) = (q[0], q[1]);
            x[3..6].copy_from_slice(&n);
            x[6..9].copy_from_slice(&[1.0, 0.5, 0.5]);
            (x[V_BITS], x[V_LAYER]) = (bits, tex);
            x
        })
    };
    let tris: Vec<Vertex> = [
        face([0.0, 1.0, 0.0], 8.0, 0.0, 2.0),
        face([0.0, 1.0, 0.0], 16.0, 0.0, 3.0),
        face([-1.0, 0.0, 0.0], 16.0, 0.0, 4.0),
        face([1.0, 0.0, 0.0], 16.0, crate::mapview::FACE_NODRAW, 2.0),
    ]
    .concat();
    let skin = skin_of(&tris).unwrap();
    assert_eq!(skin.0.map(|f| f.0), [4, BARE, BARE, 3, BARE, BARE]);
    // Texture 4 is still loading: some grey, and named.
    let means = [None, None, None, Some([0.8, 0.8, 0.8]), None];
    let (colours, waits) = colours([Some(&skin), None].into_iter(), &means);
    assert_eq!(waits, [4]);
    let red = colours[0][3];
    assert!(
        red[0] > 0.6 && red[0] <= MOST_ALBEDO && red[1] < red[0] * 0.3,
        "{red:?}"
    );
    assert_eq!((colours[0][0][0], colours[1]), (UNKNOWN, [[0.0; 4]; 6]));
    assert_eq!(skin_of(&tris[9..]), None);
}

/// The scenes as they truly are, to look at: `FIO_TRUTH=folder`,
/// a picture for each number of bounces, as a linear light's square root.
#[test]
#[ignore]
fn draw_the_truth() {
    let folder = std::env::var("FIO_TRUTH").expect("FIO_TRUTH");
    let (w, h) = (410usize, 238usize);
    let eye = |i: &str| {
        std::env::var(i)
            .expect(i)
            .split(',')
            .map(|v| v.parse::<f64>().unwrap())
            .collect::<Vec<_>>()
    };
    for (name, things, cam) in [
        ("room", room(), eye("FIO_ROOM")),
        ("out", outdoors(), eye("FIO_OUT")),
    ] {
        let (yaw, pitch) = (cam[3].to_radians(), cam[4].to_radians());
        let f = [
            yaw.cos() * pitch.cos(),
            pitch.sin(),
            yaw.sin() * pitch.cos(),
        ];
        let right = [-yaw.sin(), 0.0, yaw.cos()];
        let up = [
            -yaw.cos() * pitch.sin(),
            pitch.cos(),
            -yaw.sin() * pitch.sin(),
        ];
        // (cam[5]: the tangent of half the view's height.)
        let mut pictures = vec![vec![0u8; w * h * 3]; 9];
        for y in 0..h {
            for x in 0..w {
                let (a, b) = (
                    (x as f64 + 0.5) / w as f64 * 2.0 - 1.0,
                    1.0 - (y as f64 + 0.5) / h as f64 * 2.0,
                );
                let (a, b) = (a * cam[5] * w as f64 / h as f64, b * cam[5]);
                let d = [0, 1, 2].map(|i| f[i] + right[i] * a + up[i] * b);
                let o = [cam[0], cam[1], cam[2]];
                let light = match hit(&things, o, d) {
                    Some((t, n, i)) => truth(&things, [0, 1, 2].map(|k| o[k] + d[k] * t), n, 900)
                        .map(|l| [0, 1, 2].map(|c| l[c] * things[i].colour[c])),
                    None => [[1.0; 3]; 9],
                };
                for (p, l) in pictures.iter_mut().zip(light) {
                    for c in 0..3 {
                        // The day's blue, and light as the picture has it.
                        let v = l[c] * [0.55, 0.72, 0.95][c] * cam[6];
                        p[(y * w + x) * 3 + c] = (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
                    }
                }
            }
        }
        for k in [0, 1, 2, 8] {
            let mut out = format!("P6 {w} {h} 255\n").into_bytes();
            out.extend(&pictures[k]);
            std::fs::write(format!("{folder}/true_{name}_{k}.ppm"), out).unwrap();
        }
    }
}

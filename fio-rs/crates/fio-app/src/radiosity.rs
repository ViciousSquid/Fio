//! The console's `radiosity X`: Advanced's sky light goes on from the
//! surfaces it falls on, in their colours, X times (0, as Fio starts: not
//! at all). Red on the floor beside a red wall, green from the grass under
//! a porch.
//!
//! All of it is worked out with the sky light volume (`skylight`), on its
//! thread, whatever the number; a frame reads one small texture.
//!
//! * The volume's cells are taken two by two by two ([`Coarse`]): a big one
//!   is solid when half of it is, so a wall one small cell thick still parts
//!   two rooms. A solid one's sides have the mean colour of the brushes'
//!   sides there ([`Skin`], [`colours`]).
//! * Light goes through the cells along the 26 directions from a cell to
//!   those about it ([`Coarse::send`]), each a single walk over them, until
//!   it meets a solid side. First the sky's, from outside: what truly
//!   reaches each side, with the sun's where that shines. Then what the
//!   sides give back, as often as asked, or until no more of it can be seen.
//! * A cell keeps what falls on a surface facing each of the six ways: a
//!   box between a red wall and a green one is red on one side and green on
//!   the other.
//! * What is kept is relative to the sky's light on a surface facing up, so
//!   a sky cycle has nothing made again.
//! * What moves, the terrain and the models are lit by it and give none.

use crate::mapview::{Vertex, V_BITS, V_LAYER};
use crate::skylight::Grid;

/// How often the sky's light goes on from the surfaces it meets, at the most:
/// a bounce too faint to be seen is the last. (The owner's number; it is only
/// the time the volume is worked out in that grows with it, not a frame's.)
pub const BOUNCES: u8 = 5;
/// The lightest a surface is taken to be (it never gives back all).
const MOST_ALBEDO: f32 = 0.9;
/// What a side is taken to give back while its texture is still loading.
const UNKNOWN: f32 = 0.3;
/// A bounce with nowhere more than this is the last: less than a step of a
/// screen's colours under any exposure a sky has.
const LEAST: f32 = 1.0 / 1024.0;
/// Cells a low sun's ray is followed through a layer of cells.
const SUN_STEPS: i64 = 8;

/// The texture id of a side nothing is drawn on.
const BARE: u32 = u32::MAX;

/// Red, green and blue (and nothing: four numbers go through a processor's
/// vector unit together, three do not).
type Light = [f32; 4];

/// The colour of each side of a brush, `-x, +x, -y, +y, -z, +z`: the
/// texture most of what faces that way has, and the brush's tint.
#[derive(Clone, Debug, PartialEq)]
pub struct Skin([(u32, [f32; 3]); 6]);

/// The [`Skin`] of a brush drawn as `tris`. `None`: nothing of it is lit.
pub fn skin_of(tris: &[Vertex]) -> Option<Skin> {
    let mut areas: Vec<(usize, u32, [f32; 3], f32)> = Vec::new();
    for t in tris.chunks_exact(3) {
        // (Mirrors, nodraw and neon faces have a bit set.)
        if t[0][V_BITS] != 0.0 {
            continue;
        }
        let edge = |i: usize| [0, 1, 2].map(|a| t[i][a] - t[0][a]);
        let (u, v) = (edge(1), edge(2));
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let area = n.iter().map(|c| c * c).sum::<f32>().sqrt();
        let facing = [t[0][3], t[0][4], t[0][5]];
        let axis = (1..3).fold(0, |a, b| {
            if facing[b].abs() > facing[a].abs() {
                b
            } else {
                a
            }
        });
        let side = axis * 2 + usize::from(facing[axis] >= 0.0);
        let (tex, tint) = (t[0][V_LAYER] as u32, [t[0][6], t[0][7], t[0][8]]);
        match areas
            .iter_mut()
            .find(|a| (a.0, a.1, a.2) == (side, tex, tint))
        {
            Some(a) => a.3 += area,
            None => areas.push((side, tex, tint, area)),
        }
    }
    let mut skin = Skin([(BARE, [0.0; 3]); 6]);
    let mut most = [0.0; 6];
    for (side, tex, tint, area) in areas {
        if area > most[side] {
            most[side] = area;
            skin.0[side] = (tex, tint);
        }
    }
    (most != [0.0; 6]).then_some(skin)
}

/// The sun as the bounce sees it: toward it, and its light on a surface
/// facing it over the sky's on one facing up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    pub dir: [f64; 3],
    pub share: f32,
}

impl Sun {
    /// `rgb`: its radiance; `sky`: the sky's light on an upward surface.
    /// The share goes in steps of half as much again, so that a sky that
    /// changes a little does not have the volume made again.
    pub fn new(dir: [f64; 3], rgb: [f64; 3], sky: [f64; 3]) -> Option<Sun> {
        let share = crate::hd::luminance(rgb) / crate::hd::luminance(sky).max(1e-6);
        (share > 1e-3 && dir[1] > 1e-3).then(|| Sun {
            dir,
            share: ((share.min(64.0).log2() * 2.0).round() * 0.5).exp2() as f32,
        })
    }
}

/// What each side of each brush gives back of the light on it (`means`: the
/// textures' mean colours by id), and the textures among them that have no
/// mean yet.
pub fn colours<'a>(
    skins: impl Iterator<Item = Option<&'a Skin>>,
    means: &[Option<[f64; 3]>],
) -> (Vec<[Light; 6]>, Vec<u32>) {
    let mut waits = Vec::new();
    let colours = skins
        .map(|skin| {
            let Some(skin) = skin else {
                return [[0.0; 4]; 6];
            };
            skin.0.map(|(tex, tint)| {
                let mean = match tex {
                    BARE => return [0.0; 4],
                    crate::textures::MISSING => [1.0; 3],
                    _ => match means.get(tex as usize).copied().flatten() {
                        Some(m) => m,
                        None => {
                            if !waits.contains(&tex) {
                                waits.push(tex);
                            }
                            return [UNKNOWN, UNKNOWN, UNKNOWN, 0.0];
                        }
                    },
                };
                let shown = [0, 1, 2].map(|a| (mean[a] * f64::from(tint[a])).clamp(0.0, 1.0));
                let c = crate::hd::to_linear(shown).map(|c| (c as f32).min(MOST_ALBEDO));
                [c[0], c[1], c[2], 0.0]
            })
        })
        .collect();
    (colours, waits)
}

/// The cells the sun shines in: open, and so is every cell on the way to it.
fn sunlit(solid: &[u32], grid: &Grid, sun: &Sun) -> Vec<bool> {
    let [nx, ny, nz] = grid.shape;
    let mut lit = vec![false; solid.len()];
    let slope = [0, 2].map(|a| sun.dir[a] / sun.dir[1]);
    // Counted from the top, so that the rounding does not add up.
    let shift = |layer: usize, a: usize| (layer as f64 * slope[a]).round() as i64;
    for y in (0..ny).rev() {
        let (dx, dz) = (
            shift(ny - y, 0) - shift(ny - 1 - y, 0),
            shift(ny - y, 1) - shift(ny - 1 - y, 1),
        );
        let steps = dx.abs().max(dz.abs()).clamp(1, SUN_STEPS);
        for z in 0..nz {
            for x in 0..nx {
                let at = |k: i64, up: usize| {
                    let (x, z) = (x as i64 + dx * k / steps, z as i64 + dz * k / steps);
                    let inside = (0..nx as i64).contains(&x) && (0..nz as i64).contains(&z);
                    inside.then(|| ((z as usize * ny) + y + up) * nx + x as usize)
                };
                let open = (0..steps).all(|k| at(k, 0).is_none_or(|i| solid[i] == 0));
                let above = y + 1 == ny || at(steps, 1).is_none_or(|i| lit[i]);
                lit[(z * ny + y) * nx + x] = open && above;
            }
        }
    }
    lit
}

/// A side of a solid cell with an open one before it.
struct Face {
    open: u32,
    solid: u32,
    side: u8,
    colour: Light,
    /// The sun's light on it.
    sun: f32,
}

/// The volume's cells two by two by two, with a rim of open ones about them.
/// A side is `axis * 2`, one more for the one facing up the axis.
struct Coarse {
    count: [usize; 3],
    step: [usize; 3],
    /// A bit for each side with a solid cell beyond it, and [`SOLID`].
    near: Vec<u8>,
    /// The sky light volume's light, the mean of the open small cells'.
    light: Vec<f32>,
    faces: Vec<Face>,
}

const SOLID: u8 = 64;

/// The ways light goes: to each cell about a cell, with the share of the
/// sphere each stands for (Lebedev's 26 points).
fn ways() -> impl Iterator<Item = ([i32; 3], f32)> {
    (0..27).filter(|k| *k != 13).map(|k| {
        let way = [k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1];
        let axes = way.iter().filter(|w| **w != 0).count();
        (way, [1.0 / 21.0, 4.0 / 105.0, 9.0 / 280.0][axes - 1])
    })
}

/// How much of light going each `way` falls on a surface facing each side
/// it can fall on: for all ways together, 1 a side.
fn falls(way: [i32; 3], share: f32) -> [(usize, f32); 3] {
    // What all 26 come to on one side.
    const ALL: f32 = 0.229_588;
    let long = (way.iter().map(|w| w * w).sum::<i32>() as f32).sqrt();
    [0, 1, 2].map(|a| {
        let side = a * 2 + usize::from(way[a] < 0);
        (side, way[a].abs() as f32 * share / long / ALL)
    })
}

impl Coarse {
    /// `solid`: 0 in an open cell of the volume, else 1 + the row of
    /// `colours`; `lit`: the cells the sun shines in.
    fn new(
        solid: &[u32],
        light: &[f32],
        grid: &Grid,
        colours: &[[Light; 6]],
        sun: Option<(Sun, Vec<bool>)>,
    ) -> Coarse {
        let small = grid.shape;
        let count = small.map(|n| n.div_ceil(2) + 2);
        let step = [1, count[0], count[0] * count[1]];
        let cells = count.iter().product();
        let mut c = Coarse {
            count,
            step,
            near: vec![0; cells],
            light: vec![0.0; cells],
            faces: Vec::new(),
        };
        // The small cells in each: how many are solid, open, lit by the sun.
        let mut full = vec![[0u8; 3]; cells];
        let mut i = 0;
        for z in 0..small[2] {
            for y in 0..small[1] {
                let row = (z / 2 + 1) * step[2] + (y / 2 + 1) * step[1] + 1;
                for x in 0..small[0] {
                    let big = row + x / 2;
                    if solid[i] != 0 {
                        full[big][0] += 1;
                    } else {
                        c.light[big] += light[i];
                        full[big][1] += 1;
                        full[big][2] += u8::from(sun.as_ref().is_some_and(|s| s.1[i]));
                    }
                    i += 1;
                }
            }
        }
        for (i, [solid, open, _]) in full.iter().enumerate() {
            if *solid > 0 && solid >= open {
                c.near[i] = SOLID;
            }
            c.light[i] /= f32::from(*open.max(&1));
        }
        // The rim is as light as the open cell it stands beside, and dark
        // where a solid one goes on past the grid.
        for z in 0..count[2] {
            for y in 0..count[1] {
                for x in 0..count[0] {
                    let q = [(x, 0), (y, 1), (z, 2)].map(|(v, a)| v.clamp(1, count[a] - 2));
                    if q != [x, y, z] {
                        let from = q[2] * step[2] + q[1] * step[1] + q[0];
                        let open = f32::from(c.near[from] & SOLID == 0);
                        c.light[z * step[2] + y * step[1] + x] = c.light[from] * open;
                    }
                }
            }
        }
        let at = |x: usize, y: usize, z: usize| (z * small[1] + y) * small[0] + x;
        for z in 1..count[2] - 1 {
            for y in 1..count[1] - 1 {
                for x in 1..count[0] - 1 {
                    let i = z * step[2] + y * step[1] + x;
                    if c.near[i] & SOLID != 0 {
                        continue;
                    }
                    for side in 0..6 {
                        // (The solid cell shows the side that faces this one.)
                        let axis = side / 2;
                        let by = if side % 2 == 1 {
                            i - step[axis]
                        } else {
                            i + step[axis]
                        };
                        if c.near[by] & SOLID == 0 {
                            continue;
                        }
                        c.near[i] |= 1 << side;
                        let mut p = [x - 1, y - 1, z - 1];
                        if side % 2 == 1 {
                            p[axis] -= 1
                        } else {
                            p[axis] += 1
                        }
                        let mut sun_on = 0.0;
                        if let Some((sun, _)) = &sun {
                            let facing = if side % 2 == 1 {
                                sun.dir[axis]
                            } else {
                                -sun.dir[axis]
                            };
                            let lit = f32::from(full[i][2]) / f32::from(full[i][1]);
                            sun_on = sun.share * facing.max(0.0) as f32 * lit;
                        }
                        c.faces.push(Face {
                            open: i as u32,
                            solid: by as u32,
                            side: side as u8,
                            colour: side_colour(
                                p,
                                side,
                                small,
                                |[x, y, z]| solid[at(x, y, z)],
                                colours,
                            ),
                            sun: sun_on,
                        });
                    }
                }
            }
        }
        c
    }

    /// What the ground gives back on the whole: the mean of what faces up,
    /// by the light there.
    fn ground(&self, given: &[[Light; 6]]) -> Light {
        let (mut sum, mut n) = ([0.0; 4], 0.0);
        for f in self.faces.iter().filter(|f| f.side == 3) {
            let light = self.light[f.open as usize];
            n += light;
            for (s, g) in sum.iter_mut().zip(given[f.solid as usize][3]) {
                *s += g * light;
            }
        }
        sum.map(|s| s / f32::max(n, 1e-6))
    }

    /// Light on its way: `given` by each side of the solid cells, and
    /// `sky` and `ground` from outside. `onto(cell, side, light)` is told
    /// what falls on a surface facing each side in every open cell, or
    /// (`faces`) only in those beside a solid one.
    fn send(
        &self,
        given: &[[Light; 6]],
        sky: f32,
        ground: Light,
        faces: bool,
        mut onto: impl FnMut(usize, usize, Light),
    ) {
        let [nx, ny, nz] = self.count;
        let mut going = vec![[0f32; 4]; self.near.len()];
        for (way, share) in ways() {
            // Over the rim, where it is light there: the sky from above, the
            // ground from below, and half of each from the horizon.
            let (above, below) = [(0.0, 1.0), (0.5, 0.5), (1.0, 0.0)][(1 - way[1]) as usize];
            let rim = ground.map(|g| g * below + sky * above);
            if rim == [0.0; 4] && given.is_empty() {
                continue;
            }
            let falls = falls(way, share);
            let falls: Vec<(usize, f32)> = falls.into_iter().filter(|f| f.1 > 0.0).collect();
            let from = (0..3)
                .map(|a| -way[a] as isize * self.step[a] as isize)
                .sum::<isize>();
            let met: u8 = falls.iter().map(|f| 1 << (f.0 ^ 1)).sum();
            for (g, l) in going.iter_mut().zip(&self.light) {
                *g = rim.map(|r| r * l);
            }
            let order =
                |n: usize, w: i32| (1..n - 1).map(move |k| if w < 0 { n - 1 - k } else { k });
            for z in order(nz, way[2]) {
                for y in order(ny, way[1]) {
                    let row = z * self.step[2] + y * self.step[1];
                    for x in order(nx, way[0]) {
                        let i = row + x;
                        let near = self.near[i];
                        if near & SOLID != 0 {
                            continue;
                        }
                        let j = (i as isize + from) as usize;
                        let on = near & met;
                        let light = if on == 0 && self.near[j] & SOLID == 0 {
                            going[j]
                        } else {
                            self.met(given, &falls, i, j, on, met, &going)
                        };
                        going[i] = light;
                        if light[0] + light[1] + light[2] > 0.0 && !(faces && near == 0) {
                            for &(side, k) in &falls {
                                onto(i, side, light.map(|l| l * k));
                            }
                        }
                    }
                }
            }
        }
    }

    /// What comes from the cell `j` before `i` where a solid one is about:
    /// the light of the sides of `i` it could come by (`on`), when they
    /// close the way or `j` is solid itself; else what goes through.
    #[allow(clippy::too_many_arguments)]
    fn met(
        &self,
        given: &[[Light; 6]],
        falls: &[(usize, f32)],
        i: usize,
        j: usize,
        on: u8,
        met: u8,
        going: &[Light],
    ) -> Light {
        let closed = self.near[j] & SOLID != 0;
        if on != met && !closed {
            return going[j];
        }
        if given.is_empty() {
            return [0.0; 4];
        }
        let (mut sum, mut n) = ([0.0; 4], 0.0);
        for &(side, _) in falls {
            // The side it falls on faces the one it comes from.
            let side = side ^ 1;
            let by = if on == 0 {
                j
            } else if on & 1 << side != 0 {
                let step = self.step[side / 2];
                if side % 2 == 1 {
                    i - step
                } else {
                    i + step
                }
            } else {
                continue;
            };
            n += 1.0;
            for (s, g) in sum.iter_mut().zip(given[by][side]) {
                *s += g;
            }
        }
        sum.map(|s| s / n)
    }
}

/// The colour of a big solid cell's `side`: the mean of its small cells'
/// there, the outer ones if any is solid.
fn side_colour(
    big: [usize; 3],
    side: usize,
    small: [usize; 3],
    solid: impl Fn([usize; 3]) -> u32,
    colours: &[[Light; 6]],
) -> Light {
    let axis = side / 2;
    for depth in 0..2 {
        let (mut sum, mut n) = ([0f32; 4], 0.0);
        for k in 0..4 {
            let mut p = big.map(|b| b * 2);
            p[axis] += if side % 2 == 1 { 1 - depth } else { depth };
            p[(axis + 1) % 3] += k & 1;
            p[(axis + 2) % 3] += k >> 1;
            if (0..3).any(|a| p[a] >= small[a]) {
                continue;
            }
            if let Some(row) = solid(p).checked_sub(1) {
                n += 1.0;
                for (s, c) in sum.iter_mut().zip(colours[row as usize][side]) {
                    *s += c;
                }
            }
        }
        if n > 0.0 {
            return sum.map(|s| s / n);
        }
    }
    [0.0; 4]
}

/// The bounced light of a volume, as its texture holds it.
pub struct Bounced {
    /// Its cells: six blocks of them one after another along z, what falls
    /// on a surface facing `-x, +x, -y, +y, -z, +z`.
    pub size: [usize; 3],
    /// `Rg11b10Ufloat`, over the sky's light on a surface facing up.
    pub texels: Vec<u32>,
    /// The bounces there were before no more could be seen.
    pub bounces: u8,
}

/// `bounces` of the light in a volume (see the module's doc). `solid`: 0 in
/// an open cell, else 1 + the row of `colours`; `light`: the sky light.
pub fn bounce(
    solid: &[u32],
    light: &[f32],
    grid: &Grid,
    colours: &[[Light; 6]],
    sun: Option<Sun>,
    bounces: u8,
) -> Bounced {
    let sun = sun.map(|s| (s, sunlit(solid, grid, &s)));
    let cells = Coarse::new(solid, light, grid, colours, sun);
    let n = cells.near.len();
    // The sky's own light on every side, as it truly gets there.
    let mut sky = vec![[0f32; 6]; n];
    cells.send(&[], 1.0, [0.0; 4], false, |i, side, l| sky[i][side] += l[0]);
    // What the sides give back of the last light on them, and of all of it.
    let mut given = vec![[[0f32; 4]; 6]; n];
    let mut all = given.clone();
    let mut on: Vec<Light> = cells
        .faces
        .iter()
        .map(|f| [sky[f.open as usize][f.side as usize] + f.sun; 4])
        .collect();
    let mut fallen = given.clone();
    let mut done = 0;
    loop {
        let mut most = 0f32;
        for (f, on) in cells.faces.iter().zip(&on) {
            let (g, a) = (
                &mut given[f.solid as usize][f.side as usize],
                &mut all[f.solid as usize][f.side as usize],
            );
            for c in 0..3 {
                g[c] = on[c] * f.colour[c];
                a[c] += g[c];
                most = most.max(g[c]);
            }
        }
        if most < LEAST {
            break;
        }
        done += 1;
        if done == bounces {
            break;
        }
        for f in &cells.faces {
            fallen[f.open as usize] = [[0.0; 4]; 6];
        }
        cells.send(&given, 0.0, cells.ground(&given), true, |i, side, l| {
            for (f, l) in fallen[i][side].iter_mut().zip(l) {
                *f += l;
            }
        });
        for (f, on) in cells.faces.iter().zip(&mut on) {
            *on = fallen[f.open as usize][f.side as usize];
        }
    }
    // (Light adds up: what all the bounces together give goes out once.)
    fallen.fill([[0.0; 4]; 6]);
    cells.send(&all, 0.0, cells.ground(&all), false, |i, side, l| {
        for (f, l) in fallen[i][side].iter_mut().zip(l) {
            *f += l;
        }
    });
    for ((f, sky), light) in fallen.iter_mut().zip(&sky).zip(&cells.light) {
        for (side, f) in f.iter_mut().enumerate() {
            *f = shown(*f, sky[side], SKY_ON[side] * light);
        }
    }
    let size = grid.shape.map(|n| n.div_ceil(2));
    Bounced {
        texels: cells.texels(size, &mut fallen),
        size: [size[0], size[1], size[2] * 6],
        bounces: done,
    }
}

/// An open sky's light on a surface facing each side, over the one up.
const SKY_ON: [f32; 6] = [0.5, 0.5, 0.0, 1.0, 0.5, 0.5];

/// The least share the sky's own light is taken to be of the sky light
/// volume's: about what it is deep in a room open on one side.
const LEAST_SKY: f32 = 0.25;

/// What to add to the picture's own sky light `was` for the `bounced` light.
/// The sky light volume lets more grey light into a room than the sky's own
/// (`sky`) gets there, which stood in for the bounces: all there is together
/// takes the colour of the true light, and is as much brighter as that.
fn shown(bounced: Light, sky: f32, was: f32) -> Light {
    const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
    let more = (0..3).map(|c| bounced[c] * LUMA[c]).sum::<f32>();
    // (A small window may lie between the ways the sky's light was sent.)
    let sky = sky.max(was * LEAST_SKY);
    if more + sky <= 0.0 {
        return [0.0; 4];
    }
    let k = (was + more) / (sky + more);
    bounced.map(|b| ((b + sky) * k - was).max(0.0))
}

impl Coarse {
    /// The cells within the rim as texels. A solid one has the light of the
    /// open cell its side faces, else of the darkest beside it: the texture is read between cells, and at a surface one is solid.
    fn texels(&self, size: [usize; 3], light: &mut [[Light; 6]]) -> Vec<u32> {
        let mut texels = Vec::with_capacity(size.iter().product::<usize>() * 6);
        let mut had = vec![false; light.len()];
        for side in 0..6 {
            had.fill(false);
            for f in self.faces.iter().filter(|f| f.side as usize == side) {
                light[f.solid as usize][side] = light[f.open as usize][side];
                had[f.solid as usize] = true;
            }
            // (The darkest, for one of them may be out of doors; and once more,
            // for a corner beside which only such a one is open: it is far
            // lighter than the solid ones it stands between.)
            let within = |i: usize| {
                let p = [0, 1, 2].map(|a| i / self.step[a] % self.count[a]);
                (0..3).all(|a| (1..=size[a]).contains(&p[a]))
            };
            let sum = |l: &Light| l[0] + l[1] + l[2];
            let faces = had.clone();
            for _ in 0..2 {
                let beside = |i: usize| {
                    (0..3)
                        .filter(|a| *a != side / 2)
                        .flat_map(|a| [i - self.step[a], i + self.step[a]])
                        .filter(|j| had[*j] || self.near[*j] & SOLID == 0)
                        .map(|j| light[j][side])
                        .min_by(|a, b| sum(a).total_cmp(&sum(b)))
                };
                let dark: Vec<(usize, Light)> = (0..faces.len())
                    .filter(|i| self.near[*i] & SOLID != 0 && !faces[*i] && within(*i))
                    .filter_map(|i| Some((i, beside(i)?)))
                    .filter(|(i, l)| !had[*i] || sum(l) * 3.0 < sum(&light[*i][side]))
                    .collect();
                for (i, l) in dark {
                    light[i][side] = l;
                    had[i] = true;
                }
            }
            for z in 1..=size[2] {
                for y in 1..=size[1] {
                    let row = z * self.step[2] + y * self.step[1] + 1;
                    texels.extend(light[row..row + size[0]].iter().map(|l| texel(l[side])));
                }
            }
        }
        texels
    }
}

/// A light as `Rg11b10Ufloat`: five bits of exponent each, six, six and five
/// of fraction.
fn texel(l: Light) -> u32 {
    let bits = |v: f32, fraction: u32| {
        // (Under the least with its full fraction: none.)
        if v < 6.2e-5 {
            return 0;
        }
        let cut = 23 - fraction;
        ((v.min(64.0).to_bits() + (1 << (cut - 1))) >> cut) - (112 << fraction)
    };
    bits(l[0], 6) | bits(l[1], 6) << 11 | bits(l[2], 5) << 22
}

#[cfg(test)]
#[path = "radiosity_truth.rs"]
mod truth;

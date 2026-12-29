//! Cables between path nodes (Rust only; the owner's: Half-Life's `env_rope`
//! without an entity of its own). A PathNode whose `link` is `cable` has one
//! hanging from it to its Next Node: how it hangs ([`line`]), what is drawn
//! of it ([`mesh`], [`shadow`]), and which cables a changed entity is an end
//! of ([`Cables`]). The scene keeps each as an item of its own, made again
//! only when one of its nodes changed.
//!
//! The path itself is what it was: whoever follows `next_node` still does.

use crate::mapview::{Vertex, FACE_CABLE, FACE_FLAGS};
pub use fio_geometry::cable::{sag, CABLE, DEFAULT_TENSION, LENGTH, LINK, LOOSEST, TENSION};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::{Kind, World};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Across, in units.
pub const THICKNESS: &str = "cable_thickness";
/// Three 0..1 floats: its colour, or what its texture is tinted with.
pub const COLOUR: &str = "cable_colour";
/// A brush texture's name; without one it is its colour alone.
pub const TEXTURE: &str = "cable_texture";

/// What it looks like: a cable (the default, the key left out),
/// [`BUNTING`] ([`banner`]), or a cable with glowing bulbs, [`FESTOON`]
/// ([`bulbs`]).
pub const LOOK: &str = "cable_look";
pub const BUNTING: &str = "bunting";
/// Which flags: [`Flags::OrangeGreen`] (the default) or [`VINTAGE`].
pub const FLAGS: &str = "cable_bunting";
pub const VINTAGE: &str = "vintage";
pub const FESTOON: &str = "festoon";
/// Which bulbs: [`Bulbs::Warm`] (the default), [`COLOURED`] or [`ONE`].
pub const BULBS: &str = "cable_festoon";
pub const COLOURED: &str = "coloured";
/// All of one colour: [`BULB_COLOUR`].
pub const ONE: &str = "one";
pub const BULB_COLOUR: &str = "cable_festoon_colour";
/// Warm white.
pub const DEFAULT_BULB: [f64; 3] = [1.0, 0.72, 0.36];
/// Whether they light what is round them ([`light`]), and how brightly.
pub const GIVES_LIGHT: &str = "cable_light";
pub const STRENGTH: &str = "cable_light_strength";
/// Their glass, a column for each of [`GLASSES`]. It glows: its material map
/// is all emission.
pub const GLASS: &str = "festoon_glass.png";
/// The glass of bulbs of [`ONE`] colour: every colour there is, at its
/// brightest: across, the hue; down, how much of it (white at the top).
pub const COLOURS: &str = "festoon_colours.png";
/// Its size, in steps from edge to edge.
const COLOURS_ACROSS: (f32, f32) = (384.0, 64.0);

pub const DEFAULT_THICKNESS: f64 = 2.0;
/// Black rubber; with a texture, white (the picture as it is).
pub const DEFAULT_COLOUR: [f64; 3] = [0.05, 0.05, 0.055];

/// How much the air moves it, 0 (the default: it hangs still) to 1.
pub const SWAY: &str = "cable_sway";

/// The most pieces a cable is made of.
const MOST: usize = 32;

/// The flags of a string of bunting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flags {
    OrangeGreen,
    /// Burnt orange, mint, cream and brown.
    Vintage,
}

impl Flags {
    /// The picture of a whole string of them: a brush texture of Fio's own.
    pub fn picture(self) -> &'static str {
        match self {
            Flags::OrangeGreen => "bunting_orange_green.png",
            Flags::Vintage => "bunting_vintage.png",
        }
    }
}

/// The bulbs of a string of festoon lights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bulbs {
    Warm,
    /// Red, amber, green and blue in turn.
    Coloured,
    /// This one, all of them; its brightest part is 1.
    One([f32; 3]),
}

impl Bulbs {
    /// The picture of their glass.
    pub fn picture(self) -> &'static str {
        match self {
            Bulbs::One(_) => COLOURS,
            _ => GLASS,
        }
    }

    /// Which of [`GLASSES`] the `i`th is.
    fn glass(self, i: usize) -> usize {
        match self {
            Bulbs::Coloured => 1 + i % 4,
            _ => 0,
        }
    }

    /// Where the `i`th is in its picture; no row: from top to bottom.
    fn place(self, i: usize) -> (f32, Option<f32>) {
        let Bulbs::One(c) = self else {
            return ((self.glass(i) as f32 + 0.5) / GLASSES.len() as f32, None);
        };
        // (The hue in sixths; its brightest part is 1.)
        let [r, g, b] = c;
        let much = 1.0 - r.min(g).min(b);
        let hue = match much {
            m if m <= 0.0 => 0.0,
            m if r >= 1.0 => ((g - b) / m).rem_euclid(6.0),
            m if g >= 1.0 => 2.0 + (b - r) / m,
            m => 4.0 + (r - g) / m,
        };
        let (wide, high) = COLOURS_ACROSS;
        let at = |v: f32, n: f32| (v * n + 0.5) / (n + 1.0);
        (at(hue / 6.0, wide), Some(at(much, high)))
    }

    fn colour(self, i: usize) -> [f32; 3] {
        match self {
            Bulbs::One(c) => c,
            _ => GLASSES[self.glass(i)],
        }
    }
}

/// Warm white, red, amber, green, blue: the columns of [`GLASS`].
const GLASSES: [[f32; 3]; 5] = [
    [1.0, 0.72, 0.36],
    [1.0, 0.16, 0.1],
    [1.0, 0.66, 0.1],
    [0.2, 0.95, 0.25],
    [0.2, 0.42, 1.0],
];

/// What a PathNode says of its cable.
#[derive(Clone, Debug, PartialEq)]
pub struct Cable {
    pub tension: f64,
    /// How long it is, if that is more than its tension makes it.
    pub length: Option<f64>,
    pub thickness: f64,
    pub colour: [f32; 3],
    /// Empty: none.
    pub texture: Box<str>,
    /// It is a string of these, and has nothing of the three above.
    pub flags: Option<Flags>,
    /// These hang from it.
    pub bulbs: Option<Bulbs>,
    /// How brightly they light what is round them; 0: they only glow.
    pub light: f64,
    pub sway: f64,
}

fn text<'a>(p: &'a Map, key: &str) -> &'a str {
    p.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

impl Cable {
    /// How far below the straight line from `a` to `b` its middle hangs.
    pub fn deep(&self, a: DVec3, b: DVec3) -> f64 {
        fio_geometry::cable::hangs(a, b, self.tension, self.length)
    }

    /// The cable of a PathNode with the properties `p`, if it has one.
    pub fn of(p: &Map) -> Option<Cable> {
        if !text(p, LINK).eq_ignore_ascii_case(CABLE) || text(p, "next_node").is_empty() {
            return None;
        }
        let number = |key: &str, default: f64| {
            let v = p.get(key).and_then(fio_logic::pystr::py_float_of);
            v.filter(|v| v.is_finite()).unwrap_or(default)
        };
        let texture = text(p, TEXTURE);
        let default = match texture {
            "" => DEFAULT_COLOUR,
            _ => [1.0; 3],
        };
        let of = |a: &[Value]| {
            let v = |i: usize| a.get(i).and_then(Value::as_f64).filter(|v| v.is_finite());
            Some([v(0)?, v(1)?, v(2)?])
        };
        let colour_of = |key: &str, default: [f64; 3]| {
            let c = p.get(key).and_then(Value::as_array);
            let c = c.and_then(|a| of(a)).unwrap_or(default);
            c.map(|c| c.clamp(0.0, 1.0) as f32)
        };
        let which = text(p, BULBS);
        let bulbs = text(p, LOOK)
            .eq_ignore_ascii_case(FESTOON)
            .then(|| match which {
                w if w.eq_ignore_ascii_case(COLOURED) => Bulbs::Coloured,
                w if w.eq_ignore_ascii_case(ONE) => {
                    // (Black has no colour to glow in: white.)
                    let c = colour_of(BULB_COLOUR, DEFAULT_BULB);
                    let top = c[0].max(c[1]).max(c[2]);
                    Bulbs::One(if top > 0.0 {
                        c.map(|v| v / top)
                    } else {
                        [1.0; 3]
                    })
                }
                _ => Bulbs::Warm,
            });
        let shines = bulbs.is_some() && p.get(GIVES_LIGHT).is_some_and(Value::truthy);
        Some(Cable {
            tension: number(TENSION, DEFAULT_TENSION).clamp(LOOSEST, 1.0),
            length: Some(number(LENGTH, 0.0)).filter(|&l| l > 0.0),
            thickness: number(THICKNESS, DEFAULT_THICKNESS).clamp(0.1, 256.0),
            colour: colour_of(COLOUR, default),
            texture: texture.into(),
            sway: number(SWAY, 0.0).clamp(0.0, 1.0),
            bulbs,
            light: match shines {
                true => number(STRENGTH, 1.0).clamp(0.0, 10.0),
                false => 0.0,
            },
            flags: text(p, LOOK).eq_ignore_ascii_case(BUNTING).then(|| {
                match text(p, FLAGS).eq_ignore_ascii_case(VINTAGE) {
                    true => Flags::Vintage,
                    false => Flags::OrangeGreen,
                }
            }),
        })
    }
}

/// How far a cable with [`SWAY`] 1 swings to either side, in radians.
const SWING: f64 = 0.3;
/// Units a second a second, as the world pulls.
const PULL: f64 = 800.0;

/// A hanging cable in moving air: a pendulum about the straight line between
/// its two ends. So it turns as a mover does and is never made again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    /// The middle between its ends, and the way from the one to the other.
    pub home: [f64; 3],
    pub axis: [f64; 3],
    far: f64,
    /// Radians a second: a loose cable's are few.
    pace: f64,
    /// Where in its swing it is at first, by its node: no two alike.
    phase: f64,
}

impl Swing {
    /// How `hung` swings; `None` for one that hangs still.
    pub fn of(hung: &Hung) -> Option<Swing> {
        let c = &hung.cable;
        let (a, b) = (hung.from, hung.to);
        let deep = c.deep(a, b);
        if c.sway <= 0.0 || deep < 0.5 || (b - a).length() < 1.0 {
            return None;
        }
        let seed = hung.ids[0].bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        let share = |by: u32| f64::from((seed >> by) as u16) / 65536.0;
        // (A parabola swings as a weight at four fifths of its depth does;
        // one a little heavier or lighter than the next.)
        let pace = (PULL / (0.8 * deep)).sqrt() * (0.92 + 0.16 * share(0));
        Some(Swing {
            home: ((a + b) * 0.5).to_array(),
            axis: (b - a).normalize_or_zero().to_array(),
            far: c.sway * SWING * (0.85 + 0.3 * share(16)),
            pace,
            phase: std::f64::consts::TAU * share(32),
        })
    }

    /// How far round it is at `clock` seconds, in radians. One slow gust
    /// passes over all of them, a little later here than there; under it
    /// each swings at its own pace.
    pub fn angle(&self, clock: f64) -> f64 {
        let gust = 0.65 + 0.35 * (clock * 0.55 + self.phase * 0.12).sin();
        let own = (clock * self.pace + self.phase).sin();
        let other = (clock * self.pace * 0.61 + self.phase * 2.3).sin();
        self.far * gust * (0.72 * own + 0.28 * other)
    }
}

/// The middle of the cable from `a` to `b` that hangs `deep`
/// ([`Cable::deep`]), from the one to the other: a parabola, in as many
/// pieces as it takes to look round.
pub fn line(a: DVec3, b: DVec3, deep: f64) -> Vec<DVec3> {
    let span = (b.x - a.x).hypot(b.z - a.z);
    let n = if deep < 1e-6 {
        1
    } else {
        // No piece turns by more than some eight degrees from the last, or
        // lies more than a third of a unit off the curve.
        let turns = 2.0 * (4.0 * deep / span.max(1e-9)).atan() / 0.14;
        turns
            .max((deep / 0.3).sqrt())
            .ceil()
            .clamp(2.0, MOST as f64) as usize
    };
    let at = |i: usize| {
        let t = i as f64 / n as f64;
        a + (b - a) * t - DVec3::new(0.0, 4.0 * deep * t * (1.0 - t), 0.0)
    };
    // (Its ends are the nodes, to the bit.)
    let mut out: Vec<DVec3> = (0..=n).map(at).collect();
    (out[0], out[n]) = (a, b);
    out
}

/// Which way is sideways, all along a cable: it hangs in an upright plane.
fn sideways(line: &[DVec3]) -> DVec3 {
    let d = line[line.len() - 1] - line[0];
    let level = d.x.hypot(d.z);
    match level > 1e-6 * d.length() {
        true => DVec3::new(d.z / level, 0.0, -d.x / level),
        false => DVec3::new(1.0, 0.0, 0.0),
    }
}

/// How many sides it has: a wire needs no more than three.
fn sides(thickness: f64) -> usize {
    match thickness {
        t if t <= 2.5 => 3,
        t if t <= 8.0 => 5,
        _ => 8,
    }
}

/// Round each point of `line`, its corners' ways out.
fn rings(line: &[DVec3], n: usize) -> Vec<Vec<DVec3>> {
    let w = sideways(line);
    let last = line.len() - 1;
    let ring = |i: usize| {
        let along = (line[(i + 1).min(last)] - line[i.max(1) - 1]).normalize_or_zero();
        let up = along.cross(w);
        // (One corner on top.)
        let out = |k: usize| {
            let (s, c) = (std::f64::consts::TAU * k as f64 / n as f64).sin_cos();
            up * c + w * s
        };
        (0..n).map(out).collect()
    };
    (0..=last).map(ring).collect()
}

/// Append the tube round `line` to `verts` and `indices`, closed at both
/// ends. `layer`: its texture's (0: none), wrapped once round it and as long
/// as it is wide.
pub fn mesh(
    line: &[DVec3],
    c: &Cable,
    layer: u32,
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
) {
    let n = sides(c.thickness);
    let r = c.thickness / 2.0;
    let rings = rings(line, n);
    let axes = crate::hd_material::pack_axes(None);
    let [red, green, blue] = c.colour;
    let mut push = |p: DVec3, out: DVec3, uv: [f64; 2]| {
        verts.push([
            p.x as f32,
            p.y as f32,
            p.z as f32,
            out.x as f32,
            out.y as f32,
            out.z as f32,
            red,
            green,
            blue,
            FACE_CABLE,
            uv[0] as f32,
            uv[1] as f32,
            layer as f32,
            axes[0],
            axes[1],
            axes[2],
        ]);
        verts.len() as u32 - 1
    };
    let round = std::f64::consts::PI * c.thickness;
    let (mut far, mut was) = (0.0, None);
    for (i, ring) in rings.iter().enumerate() {
        if i > 0 {
            far += (line[i] - line[i - 1]).length();
        }
        // (The first corner again at the end, where the texture closes.)
        let corner = |k: usize| {
            let out = ring[k % n];
            push(line[i] + out * r, out, [k as f64 / n as f64, far / round])
        };
        let now: Vec<u32> = (0..=n).map(corner).collect();
        if let Some(was) = was.replace(now.clone()) {
            let was: Vec<u32> = was;
            for k in 0..n {
                let (a, b, c, d) = (was[k], was[k + 1], now[k + 1], now[k]);
                indices.extend([a, c, b, a, d, c]);
            }
        }
    }
    // Its cut ends.
    let last = line.len() - 1;
    let ends = [
        (0, line[0] - line[1], true),
        (last, line[last] - line[last - 1], false),
    ];
    for (i, out, turned) in ends {
        let out = out.normalize_or_zero();
        let cap: Vec<u32> = (0..n)
            .map(|k| {
                let q = rings[i][k];
                push(line[i] + q * r, out, [k as f64 / n as f64, 0.0])
            })
            .collect();
        for k in 1..n - 1 {
            let (b, c) = if turned { (k, k + 1) } else { (k + 1, k) };
            indices.extend([cap[0], cap[b], cap[c]]);
        }
    }
}

/// The pictures of [`Flags`], in units: how long the string in them is, how
/// far it sags, how tall they are, and how far down them it starts.
const PICTURE: [f64; 4] = [545.0, 40.0, 86.0, 3.0];
/// From one flag to the next, there and as they hang.
const PITCH: f64 = 39.0;
/// The flags of a picture that are used: as many as the colours go round in,
/// so that the first goes on from the last. The picture has thirteen.
const ROUND: usize = 12;
/// How far the banner goes above the string and below it: a flag and its
/// point's hem.
const ABOVE: f64 = 2.0;
const BELOW: f64 = 42.5;

/// Append the bunting that hangs from `a` to `b` to `verts` and `indices`:
/// one banner with the picture `layer` of its flags on it, cut where a flag
/// ends, its upper edge along the string ([`line`]'s curve) and all of it
/// hanging straight down. The sag that the picture has is taken out again,
/// so the flags follow the string however tight it is. Seen from both sides,
/// four triangles a flag.
pub fn banner(
    (a, b): (DVec3, DVec3),
    deep: f64,
    layer: u32,
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
) {
    let long = fio_geometry::cable::length(a, b, deep);
    let flags = (long / PITCH).round().clamp(1.0, 512.0) as usize;
    // A flag bends in as many places as its string does, if that is more.
    let pieces = line(a, b, deep).len() - 1;
    let per = pieces.div_ceil(flags);
    let [wide, sagged, tall, top] = PICTURE;
    let lead = (wide - 13.0 * PITCH) / 2.0;
    let w = sideways(&[a, b]);
    let axes = crate::hd_material::pack_axes(None);
    let string = |t: f64| a + (b - a) * t - DVec3::new(0.0, 4.0 * deep * t * (1.0 - t), 0.0);
    let steps = flags * per;
    // Where along the string each step is: as far from one to the next all
    // the way, however steep it is there.
    let fine = steps * 4;
    let mut far = vec![0.0; fine + 1];
    for i in 1..=fine {
        let piece = string(i as f64 / fine as f64) - string((i - 1) as f64 / fine as f64);
        far[i] = far[i - 1] + piece.length();
    }
    let mut spots = Vec::with_capacity(steps + 1);
    let mut i = 0;
    for k in 0..=steps {
        let want = far[fine] * k as f64 / steps as f64;
        while i + 1 < fine && far[i + 1] < want {
            i += 1;
        }
        let within = (want - far[i]) / (far[i + 1] - far[i]).max(1e-12);
        spots.push(string((i as f64 + within.clamp(0.0, 1.0)) / fine as f64));
    }
    for side in [1.0, -1.0] {
        let out = w * side;
        for i in 0..steps {
            let first = verts.len() as u32;
            for end in 0..2 {
                let at = spots[i + end] + out * 0.15;
                let within = (i % per + end) as f64 / per as f64;
                let x = lead + ((i / per % ROUND) as f64 + within) * PITCH;
                let cord = top + 4.0 * sagged * (x / wide) * (1.0 - x / wide);
                for down in [-ABOVE, BELOW] {
                    verts.push([
                        at.x as f32,
                        (at.y - down) as f32,
                        at.z as f32,
                        out.x as f32,
                        out.y as f32,
                        out.z as f32,
                        1.0,
                        1.0,
                        1.0,
                        FACE_FLAGS,
                        (x / wide) as f32,
                        ((cord + down) / tall) as f32,
                        layer as f32,
                        axes[0],
                        axes[1],
                        axes[2],
                    ]);
                }
            }
            let quad = match side > 0.0 {
                true => [0, 3, 1, 0, 2, 3],
                false => [0, 1, 3, 0, 3, 2],
            };
            indices.extend(quad.map(|k| first + k));
        }
    }
}

/// From one bulb of a festoon to the next along the cable, in units.
const BULB_PITCH: f64 = 40.0;
/// A bulb from its cable down: how far below it, how wide there. The first
/// three are its socket's, which is the cable's colour.
const SOCKET: [(f64, f64); 3] = [(-1.0, 1.3), (2.6, 1.5), (3.4, 1.2)];
const BULB: [(f64, f64); 5] = [(3.0, 1.1), (4.8, 2.5), (6.9, 3.0), (9.0, 2.0), (10.2, 0.0)];
const BULB_SIDES: usize = 6;

/// Where the bulbs of a cable from `a` to `b` hang: as far from one to the
/// next all the way, half as far from its ends.
fn bulb_spots(a: DVec3, b: DVec3, deep: f64) -> Vec<DVec3> {
    let line = line(a, b, deep);
    let long: f64 = line.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    let n = (long / BULB_PITCH).round().clamp(1.0, 512.0) as usize;
    let (mut out, mut far) = (Vec::with_capacity(n), 0.0);
    for w in line.windows(2) {
        let piece = (w[1] - w[0]).length();
        while out.len() < n {
            let want = (out.len() as f64 + 0.5) / n as f64 * long;
            if want > far + piece {
                break;
            }
            out.push(w[0] + (w[1] - w[0]) * ((want - far) / piece.max(1e-9)));
        }
        far += piece;
    }
    out
}

/// Append the bulbs that hang straight down from the cable to `verts` and
/// `indices`: part of the cable's own mesh, so that a string of any length
/// is drawn with it at once. `glass`: the layer of [`Bulbs::picture`]. Some seventy
/// triangles each.
pub fn bulbs(
    (a, b): (DVec3, DVec3),
    deep: f64,
    c: &Cable,
    glass: u32,
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
) {
    let Some(kind) = c.bulbs else { return };
    let axes = crate::hd_material::pack_axes(None);
    for (i, at) in bulb_spots(a, b, deep).into_iter().enumerate() {
        let parts = [
            (&SOCKET[..], c.colour, FACE_CABLE, 0),
            // (A mesh has one colour and white: theirs is in the picture.)
            (&BULB[..], [1.0; 3], FACE_FLAGS, glass),
        ];
        let top = at.y - c.thickness / 2.0;
        let (column, row) = kind.place(i);
        for (rings, [red, green, blue], face, layer) in parts {
            let first = verts.len() as u32;
            for (k, &(down, wide)) in rings.iter().enumerate() {
                let (up, below) = (rings[k.max(1) - 1], rings[(k + 1).min(rings.len() - 1)]);
                let slope = DVec3::new(below.0 - up.0, below.1 - up.1, 0.0).normalize_or_zero();
                for side in 0..=BULB_SIDES {
                    let turn = std::f64::consts::TAU * side as f64 / BULB_SIDES as f64;
                    let (s, co) = turn.sin_cos();
                    let mut out = DVec3::new(slope.x * co, slope.y, slope.x * s);
                    if wide == 0.0 {
                        out = DVec3::new(0.0, -1.0, 0.0);
                    }
                    verts.push([
                        (at.x + wide * co) as f32,
                        (top - down) as f32,
                        (at.z + wide * s) as f32,
                        out.x as f32,
                        out.y as f32,
                        out.z as f32,
                        red,
                        green,
                        blue,
                        face,
                        column,
                        row.unwrap_or(k as f32 / (rings.len() - 1) as f32),
                        layer as f32,
                        axes[0],
                        axes[1],
                        axes[2],
                    ]);
                }
            }
            let round = BULB_SIDES as u32 + 1;
            for k in 0..rings.len() as u32 - 1 {
                for side in 0..BULB_SIDES as u32 {
                    let p = first + k * round + side;
                    let (q, r, s) = (p + 1, p + round + 1, p + round);
                    indices.extend([p, q, r]);
                    // (At the tip they close to a point.)
                    if rings[k as usize + 1].1 > 0.0 {
                        indices.extend([p, r, s]);
                    }
                }
            }
        }
    }
}

/// How far a string's light reaches to its sides and down; up, half as far.
const REACH: f64 = 260.0;
/// How much of a cable one light stands for.
const LIT_AT_ONCE: f64 = 450.0;

/// The light a string of festoon lights gives, each a row of the light table
/// and its source's size: not a lamp a bulb, but one box of light for every
/// [`LIT_AT_ONCE`] of the cable, as a wide screen's is
/// (`aux_lights::shape`). They cast no shadows.
pub fn light(hung: &Hung) -> Vec<(crate::scene::LightRow, f32)> {
    let c = &hung.cable;
    let Some(kind) = c.bulbs.filter(|_| c.light > 0.0 && !hung.parked) else {
        return Vec::new();
    };
    let spots = bulb_spots(hung.from, hung.to, c.deep(hung.from, hung.to));
    let boxes = (spots.len() as f64 * BULB_PITCH / LIT_AT_ONCE)
        .ceil()
        .clamp(1.0, 6.0) as usize;
    let mut out = Vec::with_capacity(boxes);
    for i in 0..boxes {
        let (from, to) = (i * spots.len() / boxes, (i + 1) * spots.len() / boxes);
        let mine = &spots[from..to];
        let Some(&first) = mine.first() else { continue };
        let (lo, hi) = mine
            .iter()
            .fold((first, first), |(l, h), p| (l.min(*p), h.max(*p)));
        let lo = lo - DVec3::new(REACH, REACH, REACH);
        let hi = hi + DVec3::new(REACH, REACH / 2.0, REACH);
        // Its source a little above the bulbs, so that it falls on a floor
        // from above along all of it.
        let (centre, half) = ((lo + hi) / 2.0, (hi - lo) / 2.0);
        let source = DVec3::new(centre.x, hi.y - REACH / 2.0 + 12.0, centre.z);
        let n = (to - from).max(1) as f32;
        let colour: [f32; 3] =
            std::array::from_fn(|k| (from..to).map(|b| kind.colour(b)[k]).sum::<f32>() / n);
        let top = colour.iter().copied().fold(1e-6, f32::max);
        let far = (half.x.hypot(half.z)).hypot(half.y + (source.y - centre.y).abs()) + 1.0;
        out.push((
            [
                source.x as f32,
                source.y as f32,
                source.z as f32,
                c.light as f32,
                colour[0] / top,
                colour[1] / top,
                colour[2] / top,
                far as f32,
                centre.x as f32,
                centre.y as f32,
                centre.z as f32,
                0.0,
                half.x as f32,
                half.y as f32,
                half.z as f32,
                crate::aux_lights::FALLOFF_ROUND,
            ],
            4.0,
        ));
    }
    out
}

/// What throws its shadow: its own triangles.
pub fn shadow(verts: &[Vertex], indices: &[u32]) -> crate::shadow_maps::Caster {
    let at = |&i: &u32| {
        let v = &verts[i as usize];
        [v[0], v[1], v[2]]
    };
    let tris: Vec<[f32; 3]> = indices.iter().map(at).collect();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &tris {
        for k in 0..3 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let half = |k: usize| f64::from(hi[k] - lo[k]) / 2.0;
    crate::shadow_maps::Caster {
        center: [0, 1, 2].map(|k| f64::from(lo[k]) + half(k)),
        reach: half(0).max(half(1)).max(half(2)),
        lo,
        hi,
        tris,
        picture: Vec::new(),
    }
}

/// A cable as it hangs now: what its picture is made of and nothing else.
#[derive(Clone, Debug, PartialEq)]
pub struct Hung {
    pub cable: Cable,
    pub from: DVec3,
    pub to: DVec3,
    /// The ids of its two nodes: a visgroup holds these.
    pub ids: [Box<str>; 2],
    /// Both its nodes are switched off by the streaming or by their sections.
    pub parked: bool,
}

/// The nodes a cable hangs from, by slot, and how to find those that a
/// changed entity is an end of. Nothing here is walked: each changed entity
/// is looked up.
#[derive(Default)]
pub struct Cables {
    /// The name each wants for its other end, and the slot that has it.
    from: BTreeMap<u32, (Box<str>, Option<u32>)>,
    wanted: HashMap<Box<str>, BTreeSet<u32>>,
    ends: HashMap<u32, BTreeSet<u32>>,
}

impl Cables {
    pub fn clear(&mut self) {
        *self = Cables::default();
    }

    /// The entities in `slots` changed, came or went: the nodes whose cables
    /// are to be looked at ([`Cables::hung`]), those that have none now too.
    pub fn touched(&mut self, world: &World, slots: impl Iterator<Item = u32>) -> BTreeSet<u32> {
        let mut out = BTreeSet::new();
        for slot in slots {
            if let Some(from) = self.ends.get(&slot) {
                out.extend(from);
            }
            let t = &world.things;
            let row = t.slot_row(slot).filter(|&r| t.kinds[r] == Kind::PathNode);
            if self.from.contains_key(&slot) {
                self.leave(slot);
                out.insert(slot);
            }
            let Some(row) = row else { continue };
            if let Some(from) = self.wanted.get(t.names[row].trim()) {
                out.extend(from);
            }
            if Cable::of(&t.props[row]).is_some() {
                let to: Box<str> = text(&t.props[row], "next_node").into();
                self.wanted.entry(to.clone()).or_default().insert(slot);
                self.from.insert(slot, (to, None));
                out.insert(slot);
            }
        }
        out
    }

    /// The node in `slot` has no cable any more, as far as is known.
    fn leave(&mut self, slot: u32) {
        let Some((to, end)) = self.from.remove(&slot) else {
            return;
        };
        if let Some(of) = self.wanted.get_mut(&to) {
            of.remove(&slot);
            if of.is_empty() {
                self.wanted.remove(&to);
            }
        }
        self.unend(slot, end);
    }

    fn unend(&mut self, slot: u32, end: Option<u32>) {
        let Some(end) = end else { return };
        if let Some(of) = self.ends.get_mut(&end) {
            of.remove(&slot);
            if of.is_empty() {
                self.ends.remove(&end);
            }
        }
    }

    /// The cable from the node in `slot` as it hangs now. `None`: it has
    /// none, its other end is nowhere, or either node is hidden. One parked
    /// far away (Big World) hides it no more than its other half does: it is
    /// there until both are.
    pub fn hung(&mut self, world: &World, slot: u32) -> Option<Hung> {
        let (to, was) = self.from.get(&slot).cloned()?;
        let t = &world.things;
        let a = t.slot_row(slot)?;
        // (The last of a name is the one found, as Play finds it.)
        let mut named = t.named(&to).into_iter().rev();
        let b = named.find(|&r| t.kinds[r] == Kind::PathNode && r != a);
        let end = b.map(|r| t.handle(r).slot);
        if end != was {
            self.unend(slot, was);
            if let Some(end) = end {
                self.ends.entry(end).or_default().insert(slot);
            }
            self.from.insert(slot, (to, end));
        }
        let (b, cable) = (b?, Cable::of(&t.props[a])?);
        let (from, to) = (t.pos[a], t.pos[b]);
        let there = |p: DVec3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
        let apart = there(from) && there(to) && (to - from).length() > 0.01;
        (apart && !t.hidden_itself(a) && !t.hidden_itself(b)).then(|| Hung {
            cable,
            from,
            to,
            ids: [a, b].map(|r| t.ids[r].clone()),
            parked: t.is_parked(a) && t.is_parked(b),
        })
    }

    /// How many nodes have one.
    pub fn len(&self) -> usize {
        self.from.len()
    }

    pub fn is_empty(&self) -> bool {
        self.from.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: DVec3 = DVec3::new(10.0, 300.0, -20.0);
    const B: DVec3 = DVec3::new(810.0, 240.0, 580.0);

    #[test]
    fn a_cable_meets_its_nodes_and_hangs_by_its_tension() {
        // (1,000 units of ground between them.)
        for (tension, deep) in [(1.0, 0.0), (0.8, 24.69), (0.5, 154.32), (0.1, 500.0)] {
            let l = line(A, B, sag(tension) * 1000.0);
            assert_eq!((l[0], l[l.len() - 1]), (A, B));
            let under = |p: &DVec3| {
                let t = (p.x - A.x) / (B.x - A.x);
                (A + (B - A) * t).y - p.y
            };
            let most = l.iter().map(under).fold(f64::MIN, f64::max);
            // (Of an odd number of pieces none ends in the middle.)
            assert!(
                (most - deep).abs() <= deep * 0.02 + 1e-9,
                "{tension}: {most}"
            );
            // In the upright plane between its nodes, all of it.
            let w = sideways(&l);
            assert!(l.iter().all(|p| (*p - A).dot(w).abs() < 1e-9));
        }
        assert_eq!(line(A, B, 0.0).len(), 2);
        // Looser is lower, all the way down, and no looser than the loosest.
        let all: Vec<f64> = (1..=10).map(|t| sag(f64::from(t) / 10.0)).collect();
        assert!(all.windows(2).all(|w| w[0] > w[1]), "{all:?}");
        assert_eq!((sag(0.0), sag(7.0)), (sag(LOOSEST), 0.0));
    }

    #[test]
    fn the_tube_is_closed_and_faces_out() {
        let ends = [
            B,
            A + DVec3::new(0.0, 90.0, 0.0),
            A - DVec3::new(0.0, 90.0, 0.0),
        ];
        for (b, tension, thickness) in ends
            .into_iter()
            .flat_map(|b| [(b, 1.0, 2.0), (b, 0.1, 6.0), (b, 0.7, 20.0)])
        {
            let c = Cable {
                tension,
                length: None,
                thickness,
                colour: [0.1; 3],
                texture: "".into(),
                flags: None,
                bulbs: None,
                light: 0.0,
                sway: 0.0,
            };
            let l = line(A, b, c.deep(A, b));
            let (mut v, mut i) = (Vec::new(), Vec::new());
            mesh(&l, &c, 0, &mut v, &mut i);
            // (By it the shader makes it light while editing.)
            assert!(v.iter().all(|v| v[crate::mapview::V_BITS] == FACE_CABLE));
            let p = |k: u32| {
                DVec3::new(
                    v[k as usize][0].into(),
                    v[k as usize][1].into(),
                    v[k as usize][2].into(),
                )
            };
            let n = |k: u32| {
                DVec3::new(
                    v[k as usize][3].into(),
                    v[k as usize][4].into(),
                    v[k as usize][5].into(),
                )
            };
            let mut volume = 0.0;
            for t in i.chunks(3) {
                let (a, b, c) = (p(t[0]) - A, p(t[1]) - A, p(t[2]) - A);
                let out = (b - a).cross(c - a);
                assert!(
                    out.dot(n(t[0]) + n(t[1]) + n(t[2])) > 0.0,
                    "a triangle turned in"
                );
                volume += a.dot(b.cross(c)) / 6.0;
            }
            // As much as a prism of its sides, as long as it is.
            let k = sides(thickness) as f64;
            let across = k / 2.0 * (thickness / 2.0).powi(2) * (std::f64::consts::TAU / k).sin();
            let long: f64 = l.windows(2).map(|w| (w[1] - w[0]).length()).sum();
            assert!(
                (volume / (across * long) - 1.0).abs() < 0.05,
                "{volume} of {}",
                across * long
            );
        }
    }

    #[test]
    fn a_banner_follows_its_string_and_shows_whole_flags() {
        for (tension, b) in [
            (1.0, B),
            (0.8, B),
            (0.1, B),
            (0.6, A + DVec3::new(20.0, 90.0, 0.0)),
        ] {
            let (mut v, mut i) = (Vec::new(), Vec::new());
            let level = (b.x - A.x).hypot(b.z - A.z);
            let deep = sag(tension) * level;
            banner((A, b), deep, 7, &mut v, &mut i);
            let string = fio_geometry::cable::length(A, b, deep);
            let flags = (string / PITCH).round().max(1.0);
            assert_eq!(i.len() % (12 * flags as usize), 0, "a flag cut short");
            let [long, sagged, tall, top] = PICTURE;
            for c in &v {
                let p = DVec3::new(c[0].into(), c[1].into(), c[2].into());
                let t = (p - A).dot(DVec3::new(b.x - A.x, 0.0, b.z - A.z)) / (level * level);
                let string = (A + (b - A) * t).y - 4.0 * sag(tension) * level * t * (1.0 - t);
                // As far below the string as the picture has it below its own.
                let (x, y) = (f64::from(c[10]) * long, f64::from(c[11]) * tall);
                let own = top + 4.0 * sagged * (x / long) * (1.0 - x / long);
                assert!(((string - p.y) - (y - own)).abs() < 0.3, "{tension}: {t}");
                assert!((0.0..=1.0).contains(&c[10]) && (0.0..=1.0).contains(&c[11]));
                assert_eq!(c[12], 7.0);
            }
            // Each triangle faces the way its normal says, half of them each way.
            let mut each = [0, 0];
            for t in i.chunks(3) {
                let c = |k: usize| &v[t[k] as usize];
                let p = |k: usize| DVec3::new(c(k)[0].into(), c(k)[1].into(), c(k)[2].into());
                let n = DVec3::new(c(0)[3].into(), c(0)[4].into(), c(0)[5].into());
                assert!((p(1) - p(0)).cross(p(2) - p(0)).dot(n) > 0.0);
                each[usize::from(n.dot(sideways(&[A, b])) > 0.0)] += 1;
            }
            assert_eq!(each[0], each[1]);
        }
    }

    #[test]
    fn what_a_node_says_is_kept_within_bounds() {
        let of = |t: &str| Cable::of(fio_json::parse(t).unwrap().as_object().unwrap());
        assert_eq!(of(r#"{"next_node":"b"}"#), None);
        assert_eq!(of(r#"{"next_node":"b","link":"path"}"#), None);
        assert_eq!(of(r#"{"next_node":" ","link":"cable"}"#), None);
        let plain = of(r#"{"next_node":"b","link":"cable"}"#).unwrap();
        assert_eq!(
            (plain.tension, plain.thickness),
            (DEFAULT_TENSION, DEFAULT_THICKNESS)
        );
        let look = |t: &str| {
            of(&format!(r#"{{"next_node":"b","link":"cable",{t}}}"#))
                .unwrap()
                .flags
        };
        assert_eq!(plain.flags, None);
        assert_eq!(look(r#""cable_look":"bunting""#), Some(Flags::OrangeGreen));
        assert_eq!(
            look(r#""cable_look":"Bunting","cable_bunting":"Vintage""#),
            Some(Flags::Vintage)
        );
        assert_eq!(look(r#""cable_bunting":"vintage""#), None);
        let odd = of(r#"{"next_node":"b","link":"Cable","cable_tension":-4,"cable_thickness":"x","cable_colour":[2,"a"],"cable_texture":"rope.png"}"#).unwrap();
        assert_eq!(
            (odd.tension, odd.thickness, odd.colour),
            (LOOSEST, DEFAULT_THICKNESS, [1.0; 3])
        );
    }

    /// The bulbs of a festoon hang straight down from it, evenly, each closed
    /// and turned outwards; and a long string has few lights, whose boxes
    /// hold all of them.
    #[test]
    fn a_festoons_bulbs_hang_evenly_and_share_their_light() {
        let of = |more: &str| {
            let t = format!(r#"{{"next_node":"b","link":"cable","cable_look":"festoon"{more}}}"#);
            Cable::of(fio_json::parse(&t).unwrap().as_object().unwrap()).unwrap()
        };
        let (glows, shines) = (
            of(""),
            of(r#","cable_light":true,"cable_festoon":"coloured""#),
        );
        assert_eq!((glows.bulbs, glows.light), (Some(Bulbs::Warm), 0.0));
        assert_eq!((shines.bulbs, shines.light), (Some(Bulbs::Coloured), 1.0));
        // Of one colour, whichever: its place in the picture has that colour.
        let png = "../../assets/textures/festoon_colours.png";
        let png = image::open(png).unwrap().to_rgb8();
        for c in [
            [1.0, 0.0, 0.0],
            [0.2, 0.4, 0.1],
            [0.0, 0.5, 1.0],
            [1.0, 0.4, 0.8],
            [0.7; 3],
            [0.0; 3],
        ] {
            let [r, g, b] = c;
            let one = of(&format!(
                r#","cable_light":true,"cable_festoon":"one","cable_festoon_colour":[{r},{g},{b}]"#
            ));
            let Some(Bulbs::One(full)) = one.bulbs else {
                panic!("{:?}", one.bulbs)
            };
            assert_eq!(full.into_iter().fold(0.0, f32::max), 1.0);
            let (u, v) = one.bulbs.unwrap().place(3);
            let at = |t: f32, n: u32| ((t * n as f32) as u32).min(n - 1);
            let is = png
                .get_pixel(at(u, png.width()), at(v.unwrap(), png.height()))
                .0;
            for k in 0..3 {
                assert!(
                    (f32::from(is[k]) / 255.0 - full[k]).abs() < 0.02,
                    "{c:?}: {is:?}, not {full:?}"
                );
            }
        }
        assert_eq!(
            of(r#","cable_festoon":"one""#).bulbs,
            Some(Bulbs::One(DEFAULT_BULB.map(|v| v as f32)))
        );
        for (b, deep) in [
            (DVec3::new(1000.0, 300.0, 0.0), 0.0),
            (DVec3::new(700.0, 420.0, -500.0), 130.0),
            (DVec3::new(60.0, 300.0, 0.0), 5.0),
        ] {
            let a = DVec3::new(0.0, 300.0, 0.0);
            let spots = bulb_spots(a, b, deep);
            let long = fio_geometry::cable::length(a, b, deep);
            assert_eq!(spots.len(), (long / 40.0).round() as usize);
            let gaps: Vec<f64> = spots.windows(2).map(|w| (w[1] - w[0]).length()).collect();
            assert!(
                gaps.iter()
                    .all(|g| (g - long / spots.len() as f64).abs() < 1.0),
                "{gaps:?}"
            );
            let (mut v, mut i) = (Vec::new(), Vec::new());
            bulbs((a, b), deep, &glows, 7, &mut v, &mut i);
            assert!(i.len() / 3 <= 80 * spots.len());
            crate::mesh_table::Mesh::new(&v, &i); // (One colour and white.)
            let at = |k: u32, n: usize| {
                DVec3::from_array([0, 1, 2].map(|j| f64::from(v[k as usize][n + j])))
            };
            for t in i.chunks(3) {
                let [p, q, r] = [at(t[0], 0), at(t[1], 0), at(t[2], 0)];
                let out = (q - p).cross(r - p);
                assert!(
                    out.dot(at(t[0], 3) + at(t[1], 3) + at(t[2], 3)) > 0.0,
                    "turned in"
                );
            }
            let hung = |cable: &Cable| Hung {
                cable: cable.clone(),
                from: a,
                to: b,
                ids: ["a".into(), "b".into()],
                parked: false,
            };
            assert!(light(&hung(&glows)).is_empty());
            let lights = light(&hung(&shines));
            let spots = bulb_spots(a, b, shines.deep(a, b));
            assert_eq!(
                lights.len(),
                (spots.len() as f64 * 40.0 / 450.0).ceil() as usize
            );
            for p in &spots {
                let inside = |(l, _): &(crate::scene::LightRow, f32)| {
                    let p = p.to_array();
                    (0..3).all(|k| (p[k] as f32 - l[8 + k]).abs() < l[12 + k])
                };
                assert!(lights.iter().any(inside));
            }
        }
    }

    /// A loose cable swings slower and farther than a tight one, no two in
    /// step, its ends where they are; and one without sway not at all.
    #[test]
    fn a_cable_sways_by_how_it_hangs() {
        let hung = |tension: f64, sway: f64, id: &str| Hung {
            cable: Cable {
                tension,
                length: None,
                bulbs: None,
                light: 0.0,
                thickness: 5.0,
                colour: [0.1; 3],
                texture: "".into(),
                flags: None,
                sway,
            },
            from: A,
            to: B,
            ids: [id.into(), "b".into()],
            parked: false,
        };
        assert_eq!(Swing::of(&hung(0.4, 0.0, "a")), None);
        assert_eq!(Swing::of(&hung(1.0, 0.5, "a")), None);
        let (loose, tight) = (hung(0.3, 0.5, "a"), hung(0.8, 0.5, "a"));
        let deep = |h: &Hung| h.cable.deep(A, B);
        let (l, t) = (Swing::of(&loose).unwrap(), Swing::of(&tight).unwrap());
        assert!(l.pace < 0.5 * t.pace, "{} {}", l.pace, t.pace);
        let most = |s: &Swing| {
            (0..6000)
                .map(|i| s.angle(f64::from(i) * 0.05).abs())
                .fold(0.0, f64::max)
        };
        assert!(
            most(&l) <= 0.5 * SWING * 1.15 && most(&l) > 0.05,
            "{}",
            most(&l)
        );
        assert!(most(&l) * deep(&loose) > 3.0 * most(&t) * deep(&tight));
        // The next one beside it goes its own way.
        let other = Swing::of(&hung(0.3, 0.5, "c")).unwrap();
        let apart = (0..200).map(|i| (l.angle(f64::from(i)) - other.angle(f64::from(i))).abs());
        assert!(apart.fold(0.0, f64::max) > 0.05);
        // (It turns about the line between its ends: they stay.)
        assert_eq!(l.home, ((A + B) * 0.5).to_array());
    }
}

//! Cables between path nodes (Rust only; the owner's: Half-Life's `env_rope`
//! without an entity of its own). A PathNode whose `link` is `cable` has one
//! hanging from it to its Next Node: how it hangs ([`line`]), what is drawn
//! of it ([`mesh`], [`shadow`]), and which cables a changed entity is an end
//! of ([`Cables`]). The scene keeps each as an item of its own, made again
//! only when one of its nodes changed.
//!
//! The path itself is what it was: whoever follows `next_node` still does.

use crate::mapview::Vertex;
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::{Kind, World};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How a PathNode is joined to its Next Node: [`CABLE`], or by nothing but
/// the path (the default, and the key is then left out).
pub const LINK: &str = "link";
pub const CABLE: &str = "cable";
/// From [`LOOSEST`] to 1, a straight line ([`sag`]).
pub const TENSION: &str = "cable_tension";
/// Across, in units.
pub const THICKNESS: &str = "cable_thickness";
/// Three 0..1 floats: its colour, or what its texture is tinted with.
pub const COLOUR: &str = "cable_colour";
/// A brush texture's name; without one it is its colour alone.
pub const TEXTURE: &str = "cable_texture";

pub const LOOSEST: f64 = 0.1;
pub const DEFAULT_TENSION: f64 = 0.8;
pub const DEFAULT_THICKNESS: f64 = 2.0;
/// Black rubber; with a texture, white (the picture as it is).
pub const DEFAULT_COLOUR: [f64; 3] = [0.05, 0.05, 0.055];

/// The most pieces a cable is made of.
const MOST: usize = 32;

/// What a PathNode says of its cable.
#[derive(Clone, Debug, PartialEq)]
pub struct Cable {
    pub tension: f64,
    pub thickness: f64,
    pub colour: [f32; 3],
    /// Empty: none.
    pub texture: Box<str>,
}

fn text<'a>(p: &'a Map, key: &str) -> &'a str {
    p.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

impl Cable {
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
        let colour = p.get(COLOUR).and_then(Value::as_array);
        let colour = colour.and_then(|a| of(a)).unwrap_or(default);
        Some(Cable {
            tension: number(TENSION, DEFAULT_TENSION).clamp(LOOSEST, 1.0),
            thickness: number(THICKNESS, DEFAULT_THICKNESS).clamp(0.1, 256.0),
            colour: colour.map(|c| c.clamp(0.0, 1.0) as f32),
            texture: texture.into(),
        })
    }
}

/// How far below the straight line between its ends the middle of a cable
/// hangs, over the ground between them: nothing at a tension of 1, a fortieth
/// at 0.8 (a telephone wire), a sixth at 0.5 and half at [`LOOSEST`].
pub fn sag(tension: f64) -> f64 {
    let loose = (1.0 - tension.clamp(LOOSEST, 1.0)) / (1.0 - LOOSEST);
    0.5 * loose * loose
}

/// The middle of the cable from `a` to `b`, from the one to the other: a
/// parabola, in as many pieces as it takes to look round.
pub fn line(a: DVec3, b: DVec3, tension: f64) -> Vec<DVec3> {
    let span = (b.x - a.x).hypot(b.z - a.z);
    let deep = sag(tension) * span;
    let n = if deep < 1e-6 {
        1
    } else {
        // No piece turns by more than some eight degrees from the last, or
        // lies more than a third of a unit off the curve.
        let turns = 2.0 * (4.0 * sag(tension)).atan() / 0.14;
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
            0.0,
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
            let l = line(A, B, tension);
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
        assert_eq!(line(A, B, 1.0).len(), 2);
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
                thickness,
                colour: [0.1; 3],
                texture: "".into(),
            };
            let l = line(A, b, tension);
            let (mut v, mut i) = (Vec::new(), Vec::new());
            mesh(&l, &c, 0, &mut v, &mut i);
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
        let odd = of(r#"{"next_node":"b","link":"Cable","cable_tension":-4,"cable_thickness":"x","cable_colour":[2,"a"],"cable_texture":"rope.png"}"#).unwrap();
        assert_eq!(
            (odd.tension, odd.thickness, odd.colour),
            (LOOSEST, DEFAULT_THICKNESS, [1.0; 3])
        );
    }
}

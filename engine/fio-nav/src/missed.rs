//! The floors of a map that a scout did not get to, and why not: so that
//! whoever sent it knows what is missing, and not only what is there.
//!
//! Every floor its body could stand on is looked at. Those where nothing is
//! and that have nothing over them (the tops of walls, a roof) are told of
//! apart: mostly nobody is to get there ([`Missed::matters`]). Those out in
//! the void (the outer side of a roof, a ledge behind a wall) are not told
//! of at all: Autocaulk's flood says which they are ([`fio_inside`]).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use fio_inside::Inside;
use fio_math::DVec3;
use fio_world::{Kind, World};

use crate::doc::{Mesh, Navigation};
use crate::ride::reach;
use crate::scene::{Portal, Scene, Solid};
use crate::suggest::{Fix, Kind as Told, Suggestion, Tone};
use crate::turn::Foot;
use crate::{body, distance, P3};

/// How wide a square of floor is that is looked at.
pub const SQUARE: f64 = 32.0;
/// Fewer squares than this are a corner nobody misses.
const FEWEST: usize = 6;
/// A top of so many units a side is the ground of the world, not a floor of
/// it (all but what is near something else).
const VAST: f64 = 12_000.0;
/// Two floors nearer in height than this are one storey.
const STOREY: f64 = 96.0;
/// A roof this much higher than a floor is still over it.
const COVER: f64 = 1_024.0;
/// From so many places the inside is found.
const MOST_ASKED: usize = 2_000;
/// So many are told of one by one.
const MOST_TOLD: usize = 12;

/// A floor, or a part of one, that nobody got to.
#[derive(Clone, Debug, PartialEq)]
pub struct Missed {
    /// A place on it near its middle.
    pub at: P3,
    /// Which storey it is on, from 1 for the lowest.
    pub storey: usize,
    /// The middle of each square of it ([`SQUARE`]).
    pub squares: Vec<P3>,
    /// How many things of the map (pickups, starts, monsters) are on it.
    pub things: usize,
    /// It is under a roof, or something is there.
    pub matters: bool,
    /// Why, for people: `no way up found (it is 256 higher)`.
    pub why: String,
    /// The UUID of what is in the way, or of the lift nothing calls.
    pub object: String,
    /// Where it was that is nearest.
    pub from: Option<P3>,
}

impl Missed {
    /// For people: `Floor 2: no way up found (it is 256 higher)`.
    pub fn words(&self) -> String {
        let things = match self.things {
            0 => String::new(),
            1 => ", where 1 thing is".into(),
            n => format!(", where {n} things are"),
        };
        format!("Floor {}{things}: {}", self.storey, self.why)
    }
}

type Square = (i64, i64, i64);

fn square(p: P3) -> Square {
    ((p[0] / SQUARE).round() as i64, (p[1] / 24.0).round() as i64, (p[2] / SQUARE).round() as i64)
}

/// Those round a square, itself too.
fn round(s: Square) -> impl Iterator<Item = Square> {
    (-1..=1).flat_map(move |x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| (s.0 + x, s.1 + y, s.2 + z))))
}

/// Where the map is inside, told from where somebody was (`ground`: places on
/// floors), the `things` in it and its portals. None: it has no roof or is a
/// terrain's, and all of it counts.
fn inside(scene: &Scene, ground: &[P3], things: &[P3]) -> Option<Inside> {
    if scene.terrain().is_some() {
        return None;
    }
    let walls: Vec<_> = scene.solids().iter().filter_map(Solid::wall).collect();
    let some = ground.iter().step_by((ground.len() / MOST_ASKED).max(1));
    let at: Vec<_> = some.map(|p| DVec3::new(p[0], p[1] + 24.0, p[2])).collect();
    let before = |p: &Portal| DVec3::from_array(p.pos) + DVec3::from_array(p.normal) * 16.0;
    let things = things.iter().map(|p| DVec3::from_array(*p)).chain(scene.portals.iter().map(before));
    Inside::of(&walls, &at, &things.collect::<Vec<_>>())
}

/// Every place a body of `mesh` could be at on the floors of a map, one for
/// each square: what a scout is held against.
pub fn places(scene: &Scene, mesh: &Mesh) -> Vec<P3> {
    let flies = mesh.flies();
    let (step, over) = if flies { (0.0, 1.0) } else { (mesh.step_up, 0.0) };
    let mut all: BTreeMap<Square, P3> = BTreeMap::new();
    for s in scene.solids().iter().filter(|s| !s.is_door && !s.is_mover) {
        if (s.hi[0] - s.lo[0]).max(s.hi[2] - s.lo[2]) > VAST {
            continue;
        }
        let top = s.hi[1];
        let mut x = (s.lo[0] / SQUARE).ceil() * SQUARE;
        while x <= s.hi[0] {
            let mut z = (s.lo[2] / SQUARE).ceil() * SQUARE;
            while z <= s.hi[2] {
                let at = [x, top, z];
                z += SQUARE;
                let Some(y) = scene.floor(at, 1.0).filter(|y| top - y < 2.0 || s.slopes()) else { continue };
                let at = [x, y, at[2]];
                let q = square(at);
                if all.contains_key(&q) || scene.pull_at([x, y + mesh.tall * 0.5, at[2]]) != 0 {
                    continue;
                }
                if scene.stands(Foot::from([x, y + over, at[2]]), mesh.wide, mesh.tall, step) {
                    all.insert(q, at);
                }
            }
            x += SQUARE;
        }
    }
    all.into_values().collect()
}

/// The floors that a body of `mesh` could stand on and that are none of those
/// it was at (`been`): the largest that matters first. `things`:
/// [`things_of`] the map.
pub fn missed(things: &[P3], scene: &Scene, mesh: &Mesh, been: &[Foot]) -> Vec<Missed> {
    let body = Mesh { nodes: Vec::new(), links: Vec::new(), ..mesh.clone() };
    let flies = body.flies();
    // ---- where it was ----
    let mut had: HashSet<Square> = HashSet::new();
    let mut ground: Vec<P3> = Vec::new();
    for f in been.iter().filter(|f| f.up == 0) {
        let at = match flies {
            false => Some(f.at),
            // (Over a floor it is at that floor.)
            true => scene.floor(f.at, 0.0).filter(|y| f.at[1] - y <= 256.0).map(|y| [f.at[0], y, f.at[2]]),
        };
        if let Some(at) = at {
            if had.insert(square(at)) {
                ground.push(at);
            }
        }
    }
    // (A flyer's grid is wider than a square.)
    let wide = if flies { 2 } else { 1 };
    let near = |s: Square| (-wide..=wide).any(|x| (-1..=1).any(|y| (-wide..=wide).any(|z| had.contains(&(s.0 + x, s.1 + y, s.2 + z)))));
    // ---- every floor there is ----
    let mut free: BTreeMap<Square, P3> = BTreeMap::new();
    let mut heights: BTreeMap<i64, usize> = BTreeMap::new();
    let mut all = places(scene, &body);
    if all.iter().any(|p| !near(square(*p))) {
        if let Some(map) = inside(scene, &ground, things) {
            all.retain(|p| near(square(*p)) || !map.is_out(DVec3::new(p[0], p[1] + body.tall * 0.5, p[2])));
        }
    }
    for at in all {
        *heights.entry((at[1] / 8.0).round() as i64).or_default() += 1;
        let q = square(at);
        if !near(q) {
            free.insert(q, at);
        }
    }
    let storeys = storeys(&heights);
    let storey = |y: f64| storeys.iter().rposition(|s| y >= s - STOREY * 0.5).unwrap_or(0) + 1;
    // ---- in parts ----
    let mut out = Vec::new();
    while let Some((s, at)) = free.pop_first() {
        let (mut squares, mut queue) = (vec![at], VecDeque::from([s]));
        while let Some(s) = queue.pop_front() {
            for next in round(s) {
                if let Some(at) = free.remove(&next) {
                    squares.push(at);
                    queue.push_back(next);
                }
            }
        }
        let on = |t: &&P3| squares.iter().any(|q| (q[0] - t[0]).abs() <= SQUARE && (q[2] - t[2]).abs() <= SQUARE && (-16.0..160.0).contains(&(t[1] - q[1])));
        let things = things.iter().filter(on).count();
        if squares.len() < FEWEST && things == 0 {
            continue;
        }
        let covered = |q: &&P3| {
            let (lo, hi) = body::box_of([q[0], q[1] + body.tall, q[2]], 8.0, COVER, 0.0);
            body::Walls::each(scene, lo, hi, &mut |b| b.meets(lo, hi))
        };
        let some = (squares.len() / 24).max(1);
        let under = squares.iter().step_by(some).filter(covered).count() * 2 > squares.len().div_ceil(some);
        // The square nearest to the middle of it all.
        let n = squares.len() as f64;
        let mid = squares.iter().fold([0.0; 3], |m, q| [0, 1, 2].map(|k| m[k] + q[k] / n));
        let at = *squares.iter().min_by(|a, b| distance(**a, mid).total_cmp(&distance(**b, mid))).expect("one at least");
        let (why, object, from) = why(scene, &body, &squares, &ground);
        out.push(Missed { at, storey: storey(at[1]), squares, things, matters: under || things > 0, why, object, from });
    }
    out.sort_by(|a, b| (b.matters, b.things > 0, b.squares.len()).cmp(&(a.matters, a.things > 0, a.squares.len())));
    out
}

/// What the editor says of those that matter and that `nav` has no node on
/// (since): each a suggestion that shows the place. Of the rest, one line.
pub fn told(nav: &Navigation, mesh: &str, all: &[Missed]) -> Vec<Suggestion> {
    let Some(m) = nav.mesh(mesh) else { return Vec::new() };
    let on = |q: &P3, p: P3| (p[0] - q[0]).abs() <= SQUARE && (p[2] - q[2]).abs() <= SQUARE && (-16.0..200.0).contains(&(p[1] - q[1]));
    let open: Vec<&Missed> = all.iter().filter(|f| !m.nodes.iter().any(|n| f.squares.iter().any(|q| on(q, n.pos)))).collect();
    let line = |f: &Missed, title: String, short: String, detail: String, key: String, tone| Suggestion {
        key,
        kind: Told::Missed,
        tone,
        mesh: mesh.into(),
        chain: String::new(),
        title,
        short,
        detail,
        button: "",
        at: f.at,
        object: f.object.clone(),
        gap: None,
        line: f.from.map(|a| (a, f.at)),
        nodes: Vec::new(),
        links: Vec::new(),
        fix: Fix::None,
    };
    let of = |f: &Missed| format!("missed:{mesh}:{:.0},{:.0},{:.0}", f.at[0], f.at[1], f.at[2]);
    let mut out: Vec<Suggestion> = Vec::new();
    for f in open.iter().filter(|f| f.matters).take(MOST_TOLD) {
        let size = (f.squares.len() as f64).sqrt() * SQUARE;
        let detail = format!("{}. About {size:.0} by {size:.0} units. Scout again when you have changed it.", upper(&f.why));
        out.push(line(f, format!("{}.", f.words()), format!("Floor {} was not reached", f.storey), detail, of(f), Tone::Trouble));
    }
    let rest: Vec<&&Missed> = open.iter().filter(|f| !f.matters).collect();
    if let Some(f) = rest.first() {
        let n = rest.len();
        let (roofs, are) = if n == 1 { ("1 roof or wall top".to_string(), "was") } else { (format!("{n} roofs and wall tops"), "were") };
        out.push(line(f, format!("{roofs} {are} not reached."), format!("{roofs} not reached"), "Nothing is over them or on them: mostly nobody is to get there.".into(), format!("missed:{mesh}:roofs"), Tone::Note));
    }
    out.retain(|s| !nav.ignored.contains(&s.key));
    out
}

fn upper(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// The heights of the storeys: where there is much floor, from below.
fn storeys(heights: &BTreeMap<i64, usize>) -> Vec<f64> {
    let most = heights.values().max().copied().unwrap_or(0);
    let mut all: Vec<f64> = Vec::new();
    for (&h, _) in heights.iter().filter(|(_, n)| **n * 12 >= most) {
        let y = h as f64 * 8.0;
        if all.last().is_none_or(|l| y - l >= STOREY) {
            all.push(y);
        }
    }
    all
}

/// Where the things are that somebody would want to get to.
pub fn things_of(world: &World) -> Vec<P3> {
    let t = &world.things;
    let picked = |r: usize| t.props[r].get("collect_enabled").is_some_and(fio_json::Value::truthy);
    let wanted = |r: &usize| matches!(t.kinds[*r], Kind::PlayerStart | Kind::Monster) || picked(*r);
    (0..t.len()).filter(wanted).map(|r| t.pos[r].to_array()).collect()
}

/// Why nobody got to these squares, by the nearest place somebody was at.
fn why(scene: &Scene, mesh: &Mesh, squares: &[P3], ground: &[P3]) -> (String, String, Option<P3>) {
    let none = |why: &str| (why.to_string(), String::new(), None);
    // (The nearest, not of all to all: by a coarse grid.)
    let cell = |p: &P3| ((p[0] / 256.0).floor() as i64, (p[2] / 256.0).floor() as i64);
    let mut by_cell: HashMap<(i64, i64), Vec<P3>> = HashMap::new();
    for g in ground {
        by_cell.entry(cell(g)).or_default().push(*g);
    }
    let mut pairs: Vec<(f64, P3, P3)> = Vec::new();
    for q in squares.iter().step_by((squares.len() / 256).max(1)) {
        let (x, z) = cell(q);
        let beside = (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (x + dx, z + dz)));
        // (Up counts for more than along.)
        let far = |g: &P3| fio_math::det::hypot(q[0] - g[0], q[2] - g[2]) + 2.0 * (q[1] - g[1]).abs();
        let best = beside.filter_map(|c| by_cell.get(&c)).flatten().map(|g| (far(g), *g)).min_by(|a, b| a.0.total_cmp(&b.0));
        pairs.extend(best.map(|(d, g)| (d, g, *q)));
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    // A lift that would come here.
    let lift = scene.solids().iter().filter(|s| s.is_mover).find_map(|m| {
        let stops = m.stops();
        let here = |p: &P3| squares.iter().any(|q| m.beside(*p, *q, reach(mesh.wide), mesh.step_up));
        Some((m, stops.iter().position(here).filter(|_| stops.len() > 1)?))
    });
    if let Some((m, stop)) = lift.filter(|_| !mesh.flies()) {
        let name = if m.name.is_empty() { "a lift".to_string() } else { format!("the lift {}", m.name) };
        let service = m.service.as_ref();
        let sent = service.is_some_and(|s| s.runs || (0..s.stops.len()).any(|from| from != stop && s.stops.len() > stop && s.inside(mesh, from, stop).is_some()));
        let why = match (service.is_some_and(|s| s.is_called()), sent) {
            (false, _) => format!("nothing calls {name}"),
            (_, false) => format!("nothing in {name} sends it there"),
            _ => format!("{name} goes there, but not from a floor that was reached"),
        };
        return (why, m.id.clone(), pairs.first().map(|p| p.1));
    }
    let Some(&(_, from, to)) = pairs.first() else {
        return none("it is far from every place that was reached");
    };
    // A door that is shut for good, or what else is in the way.
    for &(_, from, to) in pairs.iter().take(12).filter(|p| (p.2[1] - p.1[1]).abs() <= mesh.step_up.max(18.0)) {
        let way = scene.way(mesh, from, to);
        if let Some(door) = way.doors.iter().filter_map(|d| scene.solid(d)).find(|d| d.locked) {
            let name = if door.name.is_empty() { "a door" } else { &door.name };
            return (format!("{name} is locked"), door.id.clone(), Some(from));
        }
        let thin = Mesh { wide: 16.0, tall: 48.0, ..mesh.clone() };
        if !way.clear && scene.way(&thin, from, to).clear {
            return (format!("too tight for a body {:.0} wide and {:.0} high", mesh.wide, mesh.tall), way.stopped_by, Some(from));
        }
    }
    let up = to[1] - from[1];
    let why = if up > mesh.step_up.max(18.0) {
        format!("no way up found (it is {up:.0} higher)")
    } else if up < -body::DEEPEST_DROP {
        format!("no way down found (it is {:.0} lower)", -up)
    } else if up < -mesh.step_up {
        "no way down found".into()
    } else {
        let way = scene.way(mesh, from, to);
        let wall = scene.solid(&way.stopped_by).map(|s| s.name.clone()).filter(|n| !n.is_empty());
        match (way.clear, way.stopped_by.is_empty(), wall) {
            (false, false, Some(name)) => return (format!("{name} is in the way"), way.stopped_by, Some(from)),
            (false, false, None) => return ("a wall is in the way".into(), way.stopped_by, Some(from)),
            _ => "there is a gap in the floor".into(),
        }
    };
    (why, String::new(), Some(from))
}

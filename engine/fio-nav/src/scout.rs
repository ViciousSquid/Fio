//! A scout: a body of a mesh's size that goes over a map by itself, from
//! where people start, to wherever it can get: round walls, through doors,
//! up steps, down ledges, by portals, on lifts, and up the walls that a
//! gravity volume makes a floor of. What it found is then a mesh, for
//! somebody to edit.
//!
//! First it goes everywhere ([`Scout::step`], a spot at a time): the spots
//! are a grid as wide as half its body, on every floor. Then
//! ([`Scout::leave`]) it leaves as few nodes as will do. A node is put where
//! there is most room, for all the spots that are seen from it, then the
//! next where nothing sees; and where the spots of two nodes meet they are
//! linked, straight if that goes, else by a node at each corner. Of the
//! links only those are kept that make a way much shorter.
//!
//! One that flies goes over all the air there is, as high as the map: its
//! nodes are in the middle of that, each a bubble as large as there is open
//! air round it ([`crate::Node::air`]), linked where the body fits through.
//!
//! Nodes and links the mesh has already stay as they are and are gone by,
//! so that a scout can fill in what is missing.
//!
//! It is the same each time: nothing in it is measured in time.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet, VecDeque};

use fio_format::ids::UuidSource;
use fio_json::Value;
use fio_world::{Kind, World};

use crate::doc::{Link, LinkKind, Mesh};
use crate::ride::reach;
use crate::scene::{body_of, Quick, Scene, Solid};
use crate::turn::{self, Foot};
use crate::{distance, P3};

mod leave;

/// It has seen enough when it has been at so many spots.
pub const MOST_SPOTS: usize = 150_000;
/// A flyer goes as high as the highest there is in the map, and so far over
/// a floor at least.
const HIGH: f64 = 384.0;
/// How far a node is for: at least, and at most where there is room for it.
const NEAR: f64 = 512.0;
const FAR: f64 = 896.0;
/// The longest link it makes.
const LONGEST: f64 = 1_100.0;
/// A link is left out when there is a way that is no more than so many times
/// as long.
const ROUND: f64 = 1.3;
/// The same for one down a ledge or into other gravity, and how much longer
/// at least.
const ROUND_DOWN: f64 = 2.0;
const ROUND_LEAST: f64 = 256.0;
/// How far it goes sideways at a time along what is in its way.
const ASIDE: f64 = 8.0;
/// So many spots are looked at for the nearest where it has not been.
const LOOKED: usize = 4_096;
/// A mover with more stops than this is not tried.
const MOST_STOPS: usize = 16;

/// How one gets from a spot to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// There and back.
    Walk,
    /// Only there: down, or into other gravity.
    Down,
    /// On a mover, by its place in the scene.
    Ride(u32),
    /// Through a portal, by its place in the scene.
    Portal(u32),
}

#[derive(Clone, Debug)]
struct Spot {
    foot: Foot,
    /// To where, and how.
    ways: Vec<(u32, How)>,
    /// Who leads here one way only: to go back by when it has seen all here.
    from: Vec<u32>,
    been: bool,
}

/// Where the scout is now, for whoever watches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub foot: Foot,
    /// It did not walk there from where it was.
    pub anew: bool,
}

/// What a scout left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Left {
    pub nodes: usize,
    pub links: usize,
    /// The map went on, but it had seen as much as it can keep in mind.
    pub full: bool,
}

/// One on its way.
pub struct Scout<'a> {
    scene: &'a Scene,
    /// Its body: the mesh without its nodes.
    body: Mesh,
    grid: f64,
    /// The top of the highest thing in the map.
    top: f64,
    spots: Vec<Spot>,
    /// The spots of each square of the grid, whichever way up.
    filed: HashMap<(u8, i64, i64, i64), Vec<u32>, Quick>,
    /// Where it may still start.
    starts: VecDeque<Foot>,
    /// Those it has not been to, the last found last.
    ahead: Vec<u32>,
    at: Option<u32>,
    /// The way it goes, by its place in [`WAYS`].
    heading: usize,
    /// How many spots there were when the movers and portals were tried.
    tried: usize,
    /// Marks of the last look for the nearest, by spot.
    marks: Vec<u32>,
    mark: u32,
}

/// The ways it tries from a spot: the straight ones, those between them,
/// and (for a flyer) up and down.
const WAYS: [[f64; 3]; 10] = [
    [1.0, 0.0, 0.0],
    [1.0, 0.0, 1.0],
    [0.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [-1.0, 0.0, 0.0],
    [-1.0, 0.0, -1.0],
    [0.0, 0.0, -1.0],
    [1.0, 0.0, -1.0],
    [0.0, 1.0, 0.0],
    [0.0, -1.0, 0.0],
];

/// Where scouts of a map start: where the players do, then where monsters of
/// their kind are.
pub fn starts_of(world: &World, scene: &Scene, flies: bool) -> Vec<Foot> {
    let t = &world.things;
    let is = |r: usize, key: &str| t.props[r].get(key).is_some_and(Value::truthy);
    let mut all: Vec<(u8, usize)> = Vec::new();
    for r in 0..t.len() {
        let monster = || {
            let kind = t.props[r].get("monster_type").and_then(Value::as_str);
            (kind == Some("flying")) == flies
        };
        match t.kinds[r] {
            Kind::PlayerStart if is(r, "primary") => all.push((0, r)),
            Kind::PlayerStart => all.push((1, r)),
            Kind::Monster if monster() => all.push((2, r)),
            _ => {}
        }
    }
    all.sort_unstable();
    let feet = |&(_, r): &(u8, usize)| {
        let at = t.pos[r].to_array();
        let tall = 2.0 * body_of(&t.props[r]).1;
        let up = if flies { 0 } else { scene.pull_at(at) };
        let foot = Foot { at, up };
        // (On the floor under it; a flyer where it is.)
        let floor = scene.floor_of(foot, 1.0);
        let on = floor.filter(|f| turn::rise(up, at, f.at) <= 512.0);
        match flies {
            true => Some(Foot { at: turn::above(0, at, -tall * 0.25), up }),
            false => on,
        }
    };
    all.iter().filter_map(feet).collect()
}

impl<'a> Scout<'a> {
    /// One with the body of `mesh`, to start at each of `starts` that it does
    /// not get to by itself.
    pub fn new(scene: &'a Scene, mesh: &Mesh, starts: Vec<Foot>) -> Scout<'a> {
        let body = Mesh { nodes: Vec::new(), links: Vec::new(), ..mesh.clone() };
        let grid = if body.flies() { 64.0 } else { (body.wide * 0.5).clamp(16.0, 64.0) };
        // (Nodes somebody has put are places to start at as well.)
        let had = mesh.nodes.iter().map(|n| n.foot());
        let starts = starts.into_iter().chain(had).collect();
        Scout {
            scene,
            body,
            grid,
            top: scene.solids().iter().map(|s| s.hi[1]).fold(f64::NEG_INFINITY, f64::max),
            spots: Vec::new(),
            filed: HashMap::default(),
            starts,
            ahead: Vec::new(),
            at: None,
            heading: 0,
            tried: 0,
            marks: Vec::new(),
            mark: 0,
        }
    }

    pub fn spots(&self) -> usize {
        self.spots.len()
    }

    /// The square of the grid a foot is in.
    fn square(&self, f: Foot) -> (u8, i64, i64, i64) {
        let at = turn::local(f.up, f.at).map(|v| (v / self.grid).round() as i64);
        (f.up, at[0], if self.body.flies() { at[1] } else { 0 }, at[2])
    }

    /// The spot there, if it was found already.
    fn spot_at(&self, f: Foot) -> Option<u32> {
        let same = |&&i: &&u32| {
            let far = turn::rise(f.up, self.spots[i as usize].foot.at, f.at).abs();
            self.body.flies() || far <= self.body.step_up.max(16.0)
        };
        self.filed.get(&self.square(f))?.iter().find(same).copied()
    }

    fn stands(&self, f: Foot) -> bool {
        let m = &self.body;
        let step = if m.flies() { 0.0 } else { m.step_up };
        self.scene.stands(f, m.wide, m.tall, step)
    }

    /// The spot there, a new one if need be. (`None`: there is no room, or
    /// it cannot keep more in mind.)
    fn spot(&mut self, f: Foot) -> Option<u32> {
        if let Some(had) = self.spot_at(f) {
            return Some(had);
        }
        if self.spots.len() >= MOST_SPOTS || !self.stands(f) {
            return None;
        }
        let i = self.spots.len() as u32;
        self.spots.push(Spot { foot: f, ways: Vec::new(), from: Vec::new(), been: false });
        self.marks.push(0);
        self.filed.entry(self.square(f)).or_default().push(i);
        self.ahead.push(i);
        Some(i)
    }

    fn join(&mut self, a: u32, b: u32, how: How) {
        if a == b || self.spots[a as usize].ways.iter().any(|w| w.0 == b) {
            return;
        }
        self.spots[a as usize].ways.push((b, how));
        match how {
            How::Walk => {
                let back = &mut self.spots[b as usize].ways;
                match back.iter_mut().find(|w| w.0 == a) {
                    Some(w) => w.1 = How::Walk,
                    None => back.push((a, How::Walk)),
                }
            }
            _ => self.spots[b as usize].from.push(a),
        }
    }

    /// One spot further. `None`: it has been everywhere.
    pub fn step(&mut self) -> Option<Seen> {
        let mut anew = false;
        loop {
            let next = self.at.and_then(|at| self.beyond(at));
            let next = next.or_else(|| {
                anew = true;
                while let Some(i) = self.ahead.pop() {
                    if !self.spots[i as usize].been {
                        return Some(i);
                    }
                }
                None
            });
            if let Some(i) = next {
                self.go_from(i);
                self.at = Some(i);
                return Some(Seen { foot: self.spots[i as usize].foot, anew });
            }
            self.at = None;
            // Nowhere to walk to: by what else there is, else from elsewhere.
            if self.tried < self.spots.len() {
                self.tried = self.spots.len();
                self.by_portals();
                self.by_movers();
                self.by_turning();
                if !self.ahead.is_empty() {
                    continue;
                }
            }
            let start = self.starts.pop_front()?;
            if let Some(f) = self.settled(start) {
                self.spot(f);
            }
        }
    }

    /// Where it fits beside a start that it does not quite fit at.
    fn settled(&self, f: Foot) -> Option<Foot> {
        let g = self.grid * 0.5;
        let up = |k: u8| if self.body.flies() { f64::from(k) * 32.0 } else { 0.0 };
        let round = (0..5u8).flat_map(|k| {
            let beside = |w: [f64; 3]| turn::world(f.up, [w[0] * g, up(k), w[2] * g]);
            let by = [[0.0; 3]].into_iter().chain(WAYS.into_iter().take(8));
            by.map(move |w| beside(w)).collect::<Vec<_>>()
        });
        let there = round.map(|by| Foot { at: [0, 1, 2].map(|i| f.at[i] + by[i]), up: f.up });
        let floor = |f: Foot| if self.body.flies() { Some(f) } else { self.scene.floor_of(f, self.body.step_up) };
        there.filter_map(floor).find(|f| self.stands(*f))
    }

    /// The next spot from `at` that it has not been to: ahead of it, else
    /// the nearest over where it has been.
    fn beyond(&mut self, at: u32) -> Option<u32> {
        let here = self.spots[at as usize].foot;
        let way = turn::world(here.up, WAYS[self.heading]);
        let mut best: Option<(f64, u32)> = None;
        for &(to, _) in &self.spots[at as usize].ways {
            let s = &self.spots[to as usize];
            if s.been {
                continue;
            }
            let by = [0, 1, 2].map(|k| s.foot.at[k] - here.at[k]);
            let far = distance(s.foot.at, here.at).max(1e-6);
            // (A straight step before a slanting one, for lanes side by side.)
            let slant = if far > self.grid * 1.2 { 0.8 } else { 0.0 };
            let turned = slant - (by[0] * way[0] + by[1] * way[1] + by[2] * way[2]) / far;
            if best.is_none_or(|b| (turned, to) < b) {
                best = Some((turned, to));
            }
        }
        if let Some((_, to)) = best {
            return Some(to);
        }
        self.mark += 1;
        let mut queue = VecDeque::from([at]);
        self.marks[at as usize] = self.mark;
        let mut looked = 0;
        while let Some(i) = queue.pop_front() {
            let s = &self.spots[i as usize];
            if !s.been {
                return Some(i);
            }
            looked += 1;
            if looked > LOOKED {
                break;
            }
            for to in s.ways.iter().map(|w| w.0).chain(s.from.iter().copied()) {
                if self.marks[to as usize] != self.mark {
                    self.marks[to as usize] = self.mark;
                    queue.push_back(to);
                }
            }
        }
        None
    }

    /// It is at a spot for the first time: where can it go from there?
    fn go_from(&mut self, i: u32) {
        let here = self.spots[i as usize].foot;
        if let Some(at) = self.at.filter(|a| *a != i) {
            let was = turn::local(here.up, self.spots[at as usize].foot.at);
            let is = turn::local(here.up, here.at);
            let by = [0, 1, 2].map(|k| is[k] - was[k]);
            let along = |w: &[f64; 3]| (w[0] * by[0] + w[1] * by[1] + w[2] * by[2]) / w.iter().map(|v| v * v).sum::<f64>().sqrt();
            let ways = 0..WAYS.len();
            self.heading = ways.max_by(|a, b| along(&WAYS[*a]).total_cmp(&along(&WAYS[*b]))).unwrap_or(0);
        }
        self.spots[i as usize].been = true;
        let flies = self.body.flies();
        let inside = self.scene.volume_at(here.middle(self.body.tall));
        // (A flyer with open air all round goes any way: nothing to look at.)
        let air = if flies { self.scene.air_within(here.at, &self.body, self.grid * 1.5) } else { 0.0 };
        let (_, x, y, z) = self.square(here);
        let own = turn::local(here.up, here.at);
        let g = self.grid;
        let ways = if flies { 0..10 } else { 0..8 };
        for w in ways.filter(|w| !flies || w % 2 == 0 || *w == 9).map(|w| WAYS[w]) {
            // (Aside: across the way it goes.)
            let to = |far: f64, aside: f64| {
                let mut p = [(x as f64 + w[0] * far) * g - w[2] * aside, own[1], (z as f64 + w[2] * far) * g + w[0] * aside];
                if flies {
                    p[1] = (y as f64 + w[1]) * g;
                    if w[1] != 0.0 {
                        p[0] += aside;
                    }
                }
                turn::world(here.up, p)
            };
            let known = Foot { at: to(1.0, 0.0), up: here.up };
            if self.spot_at(known).is_some_and(|k| self.spots[k as usize].ways.iter().any(|w| *w == (i, How::Walk))) {
                continue; // it came by there
            }
            // Something is in its way: it goes sideways along it, for a gap
            // that lies between two spots.
            let sideways = (1..=(g * 0.5 / ASIDE).ceil() as u32).map(|k| f64::from(k) * ASIDE);
            let mut asides = [0.0].into_iter().chain(sideways.flat_map(|by| [by, -by]));
            let mut found = asides.find_map(|aside| self.goes(here, to(1.0, aside), None, air));
            if found.is_none() && !flies && w[0] * w[2] == 0.0 {
                // Over a ledge it has to go further to be clear of it.
                let under = self.scene.floor_of(known, 0.0);
                if under.is_none_or(|f| turn::rise(here.up, here.at, f.at) > self.body.step_up) {
                    found = [2.0, 3.0].into_iter().find_map(|far| self.goes(here, to(far, 0.0), None, air));
                }
            }
            // A volume it comes to may have been turned by then.
            let next = known.middle(self.body.tall);
            if let Some(v) = self.scene.volume_at(next).filter(|v| Some(*v) != inside) {
                let ups = self.scene.turning(next).map_or(Vec::new(), |t| t.ups.iter().skip(1).copied().collect());
                for up in ups {
                    // (Its floor may begin a little further in.)
                    let goes = [1.0, 2.0, 3.0].into_iter().find_map(|far| self.goes(here, to(far, 0.0), Some((v, up)), air));
                    if let Some((there, how)) = goes {
                        if let Some(there) = self.spot(there) {
                            self.join(i, there, how);
                        }
                    }
                }
            }
            let Some((there, how)) = found else { continue };
            if let Some(there) = self.spot(there) {
                self.join(i, there, how);
            }
        }
    }

    /// Where it is when it has gone to `to`, and whether it can come back.
    /// `air`: so far there is nothing in its way.
    fn goes(&self, here: Foot, to: P3, turned: Option<(usize, u8)>, air: f64) -> Option<(Foot, How)> {
        if self.body.flies() && distance(here.at, to) < air {
            return self.over_floor(to).then(|| (Foot::from(to), How::Walk));
        }
        let (way, there) = self.scene.go(&self.body, here, to, turned);
        let there = there.filter(|f| self.stands(*f))?;
        if self.body.flies() {
            let back = || self.scene.fits(&self.body, there, here);
            return (self.over_floor(there.at) && back()).then_some((there, How::Walk));
        }
        let same = way.drop == 0.0 && there.up == here.up;
        Some((there, if same { How::Walk } else { How::Down }))
    }

    /// Whether a flyer may be there: over a floor, and no higher than it goes.
    fn over_floor(&self, at: P3) -> bool {
        self.scene.floor(at, 0.0).is_some_and(|y| at[1] <= (y + HIGH).max(self.top - self.body.tall))
    }

    /// Whether it gets straight from one place to another, and back.
    fn both(&self, a: Foot, b: Foot) -> bool {
        let one = |a, b| self.scene.passes(&self.body, a, b) == Some(0.0);
        a.up == b.up && one(a, b) && one(b, a)
    }

    /// The nearest spot it gets to `f` from, or from `f`, straight.
    fn beside(&self, f: Foot) -> Option<u32> {
        let (up, x, y, z) = self.square(f);
        let mut all: Vec<(f64, u32)> = Vec::new();
        let levels = if self.body.flies() { -1..=1 } else { 0..=0 };
        for (dx, dz) in (-2..=2).flat_map(|x| (-2..=2).map(move |z| (x, z))) {
            for dy in levels.clone() {
                let here = self.filed.get(&(up, x + dx, y + dy, z + dz));
                all.extend(here.into_iter().flatten().map(|&i| (distance(self.spots[i as usize].foot.at, f.at), i)));
            }
        }
        all.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        all.iter().map(|a| a.1).find(|&i| self.both(self.spots[i as usize].foot, f))
    }

    /// Through every portal it stands before.
    fn by_portals(&mut self) {
        for (i, p) in self.scene.portals.iter().enumerate() {
            let Some(out) = p.to.as_deref().and_then(|to| self.scene.portal(to)) else { continue };
            let small = p.width.min(out.width) < self.body.wide || p.height.min(out.height) < self.body.tall;
            if small || !p.on || !out.on {
                continue;
            }
            let front = |p| {
                let at = self.scene.portal_front(p);
                let at = if self.body.flies() { [at[0], p.pos[1] - self.body.tall * 0.5, at[2]] } else { at };
                Foot::from(at)
            };
            let Some(before) = self.beside(front(p)) else { continue };
            let out = front(out);
            let out = self.beside(out).or_else(|| self.spot(out));
            if let Some(out) = out {
                self.join(before, out, How::Portal(i as u32));
            }
        }
    }

    /// Where everybody in a volume is once that has turned.
    fn by_turning(&mut self) {
        if self.body.flies() {
            return;
        }
        for i in 0..self.spots.len() {
            let foot = self.spots[i].foot;
            let Some(volume) = self.scene.turning(foot.middle(self.body.tall)) else { continue };
            for &up in volume.ups.iter().filter(|u| **u != foot.up) {
                if let Some(there) = self.scene.turned(&self.body, foot, up) {
                    self.spot(there);
                }
            }
        }
    }

    /// On every mover that it is beside at one of its stops.
    fn by_movers(&mut self) {
        if self.body.flies() {
            return;
        }
        for (i, m) in self.scene.solids().iter().enumerate().filter(|(_, m)| m.is_mover) {
            let stops = m.stops();
            if stops.len() < 2 || stops.len() > MOST_STOPS {
                continue;
            }
            // As gravity has them at its stops.
            let mut ups: Vec<u8> = stops.iter().flat_map(|s| self.scene.ups_at(*s)).chain([0]).collect();
            ups.sort_unstable();
            ups.dedup();
            for up in ups {
                self.by_mover(i, &stops, up);
            }
        }
    }

    fn by_mover(&mut self, i: usize, stops: &[P3], up: u8) {
        let m = &self.scene.solids()[i];
        // (By its button, where it has one.)
        let round = |s: &P3| {
            let mut all = self.round(m, *s, up);
            // Not behind the wall of its shaft, where there is a door.
            let boards = |f: &Foot| self.scene.boards(&self.body, m, *s, *f);
            if all.iter().any(boards) {
                all.retain(boards);
            }
            all.sort_by_key(|f| !self.scene.calls(&self.body, m, *s, *f));
            all
        };
        let round: Vec<Vec<Foot>> = stops.iter().map(round).collect();
        {
            for (a, from) in round.iter().enumerate() {
                let Some((start, foot)) = from.iter().find_map(|f| Some((self.beside(*f)?, *f))) else { continue };
                for (b, to) in round.iter().enumerate().filter(|(b, _)| *b != a) {
                    if stops[b] == stops[a] {
                        continue;
                    }
                    let mut to = to.iter().filter(|t| self.scene.ride(&self.body, m, foot, **t).is_some());
                    let first = to.next().copied();
                    let known = first.into_iter().chain(to.copied()).find_map(|t| self.beside(t));
                    if let Some(end) = known.or_else(|| self.spot(first?)) {
                        self.join(start, end, How::Ride(i as u32));
                    }
                }
            }
        }
    }

    /// Where one waits for a mover at a stop: on the floor round it, level
    /// with its deck, the middle of each side first. Out of its doors, where
    /// there is room for that.
    fn round(&self, m: &Solid, stop: P3, up: u8) -> Vec<Foot> {
        let stop = turn::local(up, stop);
        let half = turn::local(up, [0, 1, 2].map(|k| (m.hi[k] - m.lo[k]) * 0.5)).map(f64::abs);
        let most = reach(self.body.wide);
        let deck = stop[1] + half[1];
        let mut out = Vec::new();
        for along in 0..8 {
            for (k, sign) in [(0, 1.0), (0, -1.0), (2, 1.0), (2, -1.0)] {
                let by = (f64::from(along / 2) + f64::from(along % 2)) * self.grid * if along % 2 == 0 { 1.0 } else { -1.0 };
                if by.abs() > half[2 - k] {
                    continue;
                }
                let foot = |off: f64| {
                    let mut at = [stop[0], deck, stop[2]];
                    at[k] += sign * (half[k] + off);
                    at[2 - k] += by;
                    let floor = self.scene.floor_of(Foot { at: turn::world(up, at), up }, self.body.step_up);
                    let level = |f: &Foot| (turn::local(up, f.at)[1] - deck).abs() <= self.body.step_up;
                    floor.filter(level).filter(|f| self.stands(*f) && self.scene.serves(*f, self.body.tall))
                };
                let off = [6.0, 24.0, 40.0, 56.0].map(|o| (self.body.wide * 0.5 + o).min(most));
                let clear = |f: &Foot| up != 0 || !self.scene.in_door(f.at, self.body.wide, self.body.tall);
                out.extend(off.into_iter().filter_map(foot).find(clear).or_else(|| foot(off[0])));
            }
        }
        out
    }
}

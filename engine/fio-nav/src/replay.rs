//! What one watches of a scout. It is done long before anybody could follow
//! it, so its way is shown afterwards, as somebody would walk it: over the
//! links of the mesh it left, always on to where it has not been yet, and
//! with the lifts it rides ([`Replay::lifts`]).
//!
//! A replay is a list of places with the time of each, and what is asked of
//! it is where everything is at a moment. It reads the map and the mesh once,
//! and changes neither.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use crate::doc::{Link, LinkKind, Mesh};
use crate::scene::{Scene, Solid};
use crate::turn::{self, Foot};
use crate::{distance, mix, P3};

/// How fast it goes, in units a second; and at most, when there is far to go.
const PACE: f64 = 240.0;
const FASTEST: f64 = 1_200.0;
/// So many seconds it is to take at most (the last ride or link may go a
/// little over that).
const LONGEST: f64 = 25.0;
/// It goes back over ground it knows no further than this. Else it is there
/// anew.
const BACK: f64 = 640.0;
/// What a ride or a portal counts for beyond its length, and a link that
/// leads there only: a floor is seen before the next, and a pit last.
const RIDE: f64 = 2_000.0;
const DOWN: f64 = 4_000.0;
/// A lift goes so much faster than in Play, and no ride takes longer than
/// this, in seconds.
const QUICKER: f64 = 1.5;
const LONGEST_RIDE: f64 = 5.0;
/// How often it looks for the floor under it.
const STRIDE: f64 = 24.0;
/// How far ahead and behind it looks for the way it faces, in seconds.
const TURNING: f64 = 0.12;

/// A place on the way, and when it is there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    at: f64,
    foot: Foot,
    /// It did not come from the step before.
    anew: bool,
}

/// A lift that is ridden, and where its centre is when.
#[derive(Clone, Debug, PartialEq)]
struct Lift {
    id: String,
    home: P3,
    /// In between it goes straight.
    keys: Vec<(f64, P3)>,
}

/// Where the scout is at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    pub foot: Foot,
    /// The way it faces: one unit long, along its floor.
    pub faces: P3,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Replay {
    steps: Vec<Step>,
    lifts: Vec<Lift>,
}

/// A stretch of the way before it has its times.
enum Leg {
    /// Over the floor, by these places.
    Walk(Vec<Foot>),
    Anew(Foot),
    /// On the solid of that number, by the places its centre goes, from and
    /// to a foot beside it.
    Ride(usize, Vec<(P3, f64)>, Foot, Foot),
}

impl Replay {
    /// The way over `mesh`, begun by the node nearest to `start`.
    pub fn of(scene: &Scene, mesh: &Mesh, start: Option<Foot>) -> Replay {
        let Some((first, legs)) = plan(scene, mesh, start) else {
            return Replay::default();
        };
        let walked: f64 = legs.iter().map(Leg::long).sum();
        let rides: f64 = legs.iter().map(Leg::secs).sum();
        let pace = (walked / (LONGEST - rides).max(LONGEST * 0.25)).clamp(PACE, FASTEST);
        let mut out = Replay::default();
        out.go(0.0, first, true);
        for leg in legs {
            let last = out.steps[out.steps.len() - 1];
            match leg {
                Leg::Anew(foot) => out.go(last.at, foot, true),
                Leg::Walk(by) => by.into_iter().for_each(|f| out.walk(f, pace)),
                Leg::Ride(solid, way, from, to) => {
                    out.ride(&scene.solids()[solid], mesh, &way, [from, to], pace);
                }
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.steps.len() < 2
    }

    /// How long it takes, in seconds.
    pub fn secs(&self) -> f64 {
        self.steps.last().map_or(0.0, |s| s.at)
    }

    /// Where the scout is `t` seconds after it began. `None`: it is done.
    pub fn now(&self, t: f64) -> Option<Now> {
        if self.is_empty() || t > self.secs() {
            return None;
        }
        let t = t.max(0.0);
        let i = self.step(t);
        Some(Now {
            foot: self.place(i, t),
            faces: self.faces(i, t),
        })
    }

    /// The lifts that move at some time or other, by UUID, and how far each
    /// is from where the map has it `t` seconds after the beginning.
    pub fn lifts(&self, t: f64) -> impl Iterator<Item = (&str, P3)> {
        self.lifts.iter().map(move |l| {
            let i = l.keys.partition_point(|k| k.0 <= t);
            let at = match (i.checked_sub(1).map(|i| l.keys[i]), l.keys.get(i)) {
                (Some((_, p)), None) => p,
                (Some((a, p)), Some(&(b, q))) => mix(p, q, (t - a) / (b - a)),
                (None, _) => l.home,
            };
            (&*l.id, [0, 1, 2].map(|k| at[k] - l.home[k]))
        })
    }

    /// The last step at or before `t`.
    fn step(&self, t: f64) -> usize {
        self.steps.partition_point(|s| s.at <= t).max(1) - 1
    }

    fn place(&self, i: usize, t: f64) -> Foot {
        let a = self.steps[i];
        match self.steps.get(i + 1).filter(|b| !b.anew && b.at > a.at) {
            Some(b) => {
                let part = ((t - a.at) / (b.at - a.at)).clamp(0.0, 1.0);
                // (Where gravity changes it is turned over half way.)
                let up = if part < 0.5 { a.foot.up } else { b.foot.up };
                let at = mix(a.foot.at, b.foot.at, part);
                Foot { at, up }
            }
            None => a.foot,
        }
    }

    /// The way it goes about now; where it stands or rides, as it came.
    fn faces(&self, i: usize, t: f64) -> P3 {
        let mut first = i;
        while !self.steps[first].anew && first > 0 {
            first -= 1;
        }
        let more = self.steps[i + 1..].iter().take_while(|s| !s.anew);
        let last = i + more.count();
        let up = self.place(i, t).up;
        let way = |a: Foot, b: Foot| {
            let (a, b) = (turn::local(up, a.at), turn::local(up, b.at));
            let (x, z) = (b[0] - a[0], b[2] - a[2]);
            let far = fio_math::det::hypot(x, z);
            (far > 0.5).then(|| turn::world(up, [x / far, 0.0, z / far]))
        };
        let near = |t: f64| {
            let t = t.clamp(self.steps[first].at, self.steps[last].at);
            self.place(self.step(t).clamp(first, last), t)
        };
        let leg = |k: usize| way(self.steps[k].foot, self.steps[k + 1].foot);
        way(near(t - TURNING), near(t + TURNING))
            .or_else(|| (first..i).rev().find_map(leg))
            .or_else(|| (i..last).find_map(leg))
            .unwrap_or_else(|| turn::world(up, [1.0, 0.0, 0.0]))
    }

    fn go(&mut self, at: f64, foot: Foot, anew: bool) {
        self.steps.push(Step { at, foot, anew });
    }

    fn walk(&mut self, to: Foot, pace: f64) {
        let last = self.steps[self.steps.len() - 1];
        let far = distance(last.foot.at, to.at);
        self.go(last.at + far / pace, to, false);
    }

    /// The lift comes, if it is elsewhere, while the scout is on its way to
    /// it; it gets on, is taken along, and gets off.
    fn ride(&mut self, m: &Solid, mesh: &Mesh, way: &[(P3, f64)], [a, b]: [Foot; 2], pace: f64) {
        let last = self.steps[self.steps.len() - 1];
        let (on, off) = (way[0].0, way[way.len() - 1].0);
        let i = self.lifts.iter().position(|l| l.id == m.id);
        let i = i.unwrap_or_else(|| {
            self.lifts.push(Lift {
                id: m.id.clone(),
                home: m.centre(),
                keys: Vec::new(),
            });
            self.lifts.len() - 1
        });
        let keys = &mut self.lifts[i].keys;
        let (free, was) = keys.last().copied().unwrap_or((0.0, m.centre()));
        let mut begins = last.at;
        if distance(was, on) > 1.0 {
            let comes = m.way(was, on);
            let k = quicker(&comes);
            let secs: f64 = comes.iter().map(|w| w.1 * k).sum();
            let mut at = (last.at - secs).max(free);
            for (p, secs) in comes {
                at += secs * k;
                keys.push((at, p));
            }
            begins = begins.max(at);
        }
        if begins > last.at {
            self.go(begins, last.foot, false); // it waits
        }
        self.walk(a, pace);
        let aboard = aboard(m, on, a, mesh.wide);
        self.walk(aboard, pace);
        let mut at = self.secs();
        let k = quicker(way);
        self.lifts[i].keys.push((at, on));
        for &(p, secs) in &way[1..] {
            at += secs * k;
            self.lifts[i].keys.push((at, p));
            let by = [0, 1, 2].map(|k| aboard.at[k] + p[k] - on[k]);
            self.go(at, Foot { at: by, up: a.up }, false);
        }
        self.walk(self::aboard(m, off, b, mesh.wide), pace);
        self.walk(b, pace);
    }
}

/// What the seconds of a ride are to be taken times.
fn quicker(way: &[(P3, f64)]) -> f64 {
    let secs: f64 = way.iter().map(|w| w.1).sum();
    (LONGEST_RIDE / secs.max(1e-3)).min(1.0 / QUICKER)
}

/// Where one stands on a mover that is at `stop`: on its top, as near to
/// `foot` as leaves some room to its edge.
fn aboard(m: &Solid, stop: P3, foot: Foot, wide: f64) -> Foot {
    let own = |p: P3| turn::local(foot.up, p);
    let half = own([0, 1, 2].map(|k| (m.hi[k] - m.lo[k]) * 0.5)).map(f64::abs);
    let (stop, at) = (own(stop), own(foot.at));
    let on = |k: usize| {
        let room = (half[k] - wide).max(0.0);
        at[k].clamp(stop[k] - room, stop[k] + room)
    };
    let on = [on(0), stop[1] + half[1], on(2)];
    Foot {
        at: turn::world(foot.up, on),
        up: foot.up,
    }
}

impl Leg {
    fn long(&self) -> f64 {
        match self {
            Leg::Walk(by) => by.windows(2).map(|w| distance(w[0].at, w[1].at)).sum(),
            _ => 0.0,
        }
    }

    fn secs(&self) -> f64 {
        match self {
            Leg::Ride(_, way, ..) => way.iter().map(|w| w.1).sum::<f64>() * quicker(way),
            _ => 0.0,
        }
    }
}

/// The links as they lead from each node: to which, by which, and what that
/// counts for.
type Way<'a> = Vec<(usize, &'a Link, f64)>;
type Ways<'a> = Vec<Way<'a>>;

fn ways<'a>(scene: &Scene, mesh: &'a Mesh) -> Ways<'a> {
    let nodes = mesh.nodes.iter().enumerate();
    let row: HashMap<&str, usize> = nodes.map(|(i, n)| (&*n.id, i)).collect();
    let mut out: Ways = vec![Vec::new(); mesh.nodes.len()];
    for l in &mesh.links {
        let (Some(&a), Some(&b)) = (row.get(&*l.a), row.get(&*l.b)) else {
            continue;
        };
        let far = distance(mesh.nodes[a].pos, mesh.nodes[b].pos);
        let (cost, back) = match l.kind {
            LinkKind::Portal => (RIDE, scene.portal_link(l).is_some_and(|p| p.both_ways)),
            LinkKind::Mover => (far + RIDE, !l.one_way),
            _ if l.one_way => (far + DOWN, false),
            _ => (far, true),
        };
        out[a].push((b, l, cost));
        if back {
            out[b].push((a, l, cost));
        }
    }
    out
}

/// From node to node, each time the nearest it has not been to: where it
/// begins, and the legs. As far as there is time for.
fn plan(scene: &Scene, mesh: &Mesh, start: Option<Foot>) -> Option<(Foot, Vec<Leg>)> {
    let nodes = &mesh.nodes;
    let far = |i: &usize| start.map_or(0.0, |s| distance(nodes[*i].pos, s.at));
    let first = (0..nodes.len()).min_by(|a, b| far(a).total_cmp(&far(b)))?;
    let ways = ways(scene, mesh);
    let mut been = vec![false; nodes.len()];
    been[first] = true;
    let (mut at, mut next_unseen) = (first, 0);
    let mut legs = Vec::new();
    let mut secs = 0.0;
    let mut add = |leg: Leg| {
        secs += leg.long() / FASTEST + leg.secs();
        legs.push(leg);
        secs < LONGEST
    };
    loop {
        let here = on_to(&ways, &been, &[at]);
        let anew = here.is_none();
        let found = here.or_else(|| {
            // Nowhere from here: from wherever it has been.
            let known: Vec<usize> = (0..been.len()).filter(|i| been[*i]).collect();
            on_to(&ways, &been, &known)
        });
        let Some((from, way)) = found else {
            // And there are places nothing leads to.
            while been.get(next_unseen).is_some_and(|b| *b) {
                next_unseen += 1;
            }
            if next_unseen == been.len() || !add(Leg::Anew(nodes[next_unseen].foot())) {
                break;
            }
            been[next_unseen] = true;
            at = next_unseen;
            continue;
        };
        let known = &way[..way.len() - 1];
        let long: f64 = known.iter().map(|w| w.2).sum();
        let skip = if long > BACK { known.len() } else { 0 };
        if skip > 0 || anew {
            at = skip.checked_sub(1).map_or(from, |i| known[i].0);
            if !add(Leg::Anew(nodes[at].foot())) {
                break;
            }
        }
        let mut more = true;
        for &(to, link, _) in &way[skip..] {
            let leg = leg(scene, mesh, link, nodes[at].foot(), nodes[to].foot());
            more = add(leg);
            at = to;
            been[at] = true;
        }
        if !more {
            break;
        }
    }
    Some((nodes[first].foot(), legs))
}

/// The shortest way from one of `from` over nodes it knows to one it does
/// not: which it is from, and the way.
fn on_to<'a>(ways: &Ways<'a>, been: &[bool], from: &[usize]) -> Option<(usize, Way<'a>)> {
    let mut best: HashMap<usize, (f64, usize, &Link)> = HashMap::new();
    let mut queue = BinaryHeap::from_iter(from.iter().map(|i| (Reverse(0u64), *i)));
    let begins: HashSet<usize> = from.iter().copied().collect();
    let mut done = HashSet::new();
    while let Some((_, i)) = queue.pop() {
        if !done.insert(i) {
            continue;
        }
        if !been[i] {
            let mut way = Vec::new();
            let mut i = i;
            while let Some(&(_, from, link)) = best.get(&i) {
                let cost = ways[from].iter().find(|w| w.0 == i).map_or(0.0, |w| w.2);
                way.push((i, link, cost));
                i = from;
            }
            way.reverse();
            return Some((i, way));
        }
        let here = best.get(&i).map_or(0.0, |b| b.0);
        for &(to, link, cost) in &ways[i] {
            let cost = here + cost;
            if !begins.contains(&to)
                && !done.contains(&to)
                && best.get(&to).is_none_or(|b| cost < b.0)
            {
                best.insert(to, (cost, i, link));
                queue.push((Reverse((cost * 16.0) as u64), to));
            }
        }
    }
    None
}

/// How it gets along one link.
fn leg(scene: &Scene, mesh: &Mesh, link: &Link, a: Foot, b: Foot) -> Leg {
    match link.kind {
        LinkKind::Portal => Leg::Anew(b),
        LinkKind::Mover => {
            let solids = scene.solids();
            let found = solids
                .iter()
                .position(|s| s.is_mover && s.id == link.object);
            let trip = found.and_then(|i| Some((i, scene.ridden(mesh, &solids[i], a, b)?)));
            match trip {
                Some((i, (from, to))) => Leg::Ride(i, solids[i].way(from, to), a, b),
                None => Leg::Anew(b),
            }
        }
        _ if mesh.flies() || a.up != b.up => Leg::Walk(vec![a, b]),
        kind => Leg::Walk(over_floor(scene, mesh, kind == LinkKind::Drop, a, b)),
    }
}

/// From `a` to `b` with the feet on the floor: up stairs as they are.
fn over_floor(scene: &Scene, mesh: &Mesh, drops: bool, a: Foot, b: Foot) -> Vec<Foot> {
    let strides = (turn::flat(a.up, a.at, b.at) / STRIDE).ceil() as usize;
    let mut by = vec![a];
    for i in 1..strides {
        let t = i as f64 / strides as f64;
        let was = by[by.len() - 1].at;
        let straight = mix(a.at, b.at, t);
        let above = turn::rise(a.up, was, straight);
        let next = Foot {
            at: turn::above(a.up, straight, above),
            up: a.up,
        };
        let floor = scene.floor_of(next, mesh.step_up).filter(|f| {
            let down = turn::rise(a.up, was, f.at);
            drops || down <= 2.0 * STRIDE
        });
        by.push(floor.unwrap_or(Foot {
            at: straight,
            up: a.up,
        }));
    }
    by.push(b);
    by
}

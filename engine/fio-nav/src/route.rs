//! The way over a mesh from one place to another.
//!
//! Routes are worked out from the goal outwards, once for every node, so all
//! the monsters going to one place share the work ([`Ways`]). Ties go to the
//! node that comes first, so the answer is the same on every machine.

use crate::doc::{LinkKind, Mesh, Navigation};
use crate::scene::{portal_link_by, Portal, Scene};
use crate::turn::Foot;
use crate::{distance, P3};
use std::collections::{BTreeMap, BinaryHeap, HashMap};

/// What going through a door costs besides the distance, in units of it.
const DOOR_COST: f64 = 32.0;
/// A portal counts as almost no distance.
const PORTAL_COST: f64 = 1.0;
/// The keys someone holds, as bits over [`Graph::keys`].
pub type Keys = u64;

/// Whether the door, mover or portal a link depends on lets anybody by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gate {
    Shut,
    Open,
    /// A mover's: what its wait and travel count for from the link's `a` to
    /// its `b`, and back, in units of distance; infinite: it does not go
    /// that way.
    Ride { there: f64, back: f64 },
}

/// One direction of a link.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub from: u32,
    pub to: u32,
    /// The link's place in the mesh.
    pub link: u32,
    pub cost: f64,
    /// The bit of the key it needs, or 0.
    pub key: Keys,
}

/// What a link lets by from its `a` to its `b`, and back: at what cost, with
/// which key.
pub type Sides = [Option<(f64, Keys)>; 2];

/// A mesh made ready: what can be walked now.
#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub places: Vec<P3>,
    /// The nodes that are on.
    pub node_on: Vec<bool>,
    pub edges: Vec<Edge>,
    /// The key names links ask for.
    pub keys: Vec<String>,
    /// The edges that end at each node, as a range of `into`.
    into_at: Vec<u32>,
    into: Vec<u32>,
}

/// A key's bit; all past the 62nd share one that is never held.
fn bit(at: usize) -> Keys {
    1 << at.min(63)
}

/// A node, and what is left from it: the least cost first, then the node that
/// comes first.
#[derive(Debug, PartialEq)]
struct At(f64, u32);
impl Eq for At {}
impl PartialOrd for At {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for At {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}

/// The places of the nodes each link joins (`None`: they are not there).
pub fn joined(mesh: &Mesh) -> Vec<Option<(u32, u32)>> {
    let row: HashMap<&str, u32> = mesh.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i as u32)).collect();
    mesh.links.iter().map(|l| Some((*row.get(l.a.as_str())?, *row.get(l.b.as_str())?))).collect()
}

impl Graph {
    /// `gate(link's place)`: what its door, mover or portal says. A link or
    /// node that is off has no edge.
    pub fn new(mesh: &Mesh, portals: &[Portal], gate: &dyn Fn(usize) -> Gate) -> Graph {
        Graph::of(mesh, &joined(mesh), portals, gate, &|i| &mesh.links[i].needs, &|_| true)
    }

    /// The same with the nodes each link joins, the key it needs now, and
    /// whether gravity has anybody stand at a node now.
    pub fn of<'a>(mesh: &'a Mesh, joined: &[Option<(u32, u32)>], portals: &[Portal], gate: &dyn Fn(usize) -> Gate, needs: &dyn Fn(usize) -> &'a str, stands: &dyn Fn(usize) -> bool) -> Graph {
        let mut keys: HashMap<&str, usize> = HashMap::new();
        let by_id: HashMap<&str, &Portal> = portals.iter().rev().map(|p| (p.id.as_str(), p)).collect();
        let mut g = Graph { places: mesh.nodes.iter().map(|n| n.pos).collect(), node_on: mesh.nodes.iter().enumerate().map(|(i, n)| n.on && stands(i)).collect(), ..Default::default() };
        for (i, l) in mesh.links.iter().enumerate() {
            let Some((a, b)) = joined[i] else { continue };
            if !l.on || !g.node_on[a as usize] || !g.node_on[b as usize] {
                continue;
            }
            let ride = match gate(i) {
                Gate::Shut => continue,
                Gate::Open => (0.0, 0.0),
                Gate::Ride { there, back } => (there, back),
            };
            let far = distance(g.places[a as usize], g.places[b as usize]);
            let (cost, both) = match l.kind {
                LinkKind::Portal => match portal_link_by(|id| by_id.get(id).copied(), l) {
                    Some(p) if p.open && p.fits(mesh) => (PORTAL_COST, p.both_ways),
                    _ => continue,
                },
                LinkKind::Door => (far + DOOR_COST, !l.one_way),
                LinkKind::Walk | LinkKind::Drop | LinkKind::Mover => (far, !l.one_way),
            };
            let key = match needs(i) {
                "" => 0,
                name => bit(*keys.entry(name).or_insert_with(|| {
                    g.keys.push(name.into());
                    g.keys.len() - 1
                })),
            };
            if ride.0.is_finite() {
                g.edges.push(Edge { from: a, to: b, link: i as u32, cost: cost + ride.0, key });
            }
            if both && ride.1.is_finite() {
                g.edges.push(Edge { from: b, to: a, link: i as u32, cost: cost + ride.1, key });
            }
        }
        g.join();
        g
    }

    /// Which edges end where.
    fn join(&mut self) {
        self.into_at = vec![0; self.places.len() + 1];
        for e in &self.edges {
            self.into_at[e.to as usize + 1] += 1;
        }
        for i in 0..self.places.len() {
            self.into_at[i + 1] += self.into_at[i];
        }
        let mut at = self.into_at.clone();
        self.into = vec![0; self.edges.len()];
        for (i, e) in self.edges.iter().enumerate() {
            self.into[at[e.to as usize] as usize] = i as u32;
            at[e.to as usize] += 1;
        }
    }

    /// What each link lets by, for those that let anybody by.
    pub fn sides(&self, joined: &[Option<(u32, u32)>]) -> BTreeMap<u32, Sides> {
        let mut out: BTreeMap<u32, Sides> = BTreeMap::new();
        for e in &self.edges {
            let back = joined[e.link as usize].is_some_and(|j| j.0 != e.from);
            out.entry(e.link).or_default()[usize::from(back)] = Some((e.cost, e.key));
        }
        out
    }

    /// The same places with other edges: those of [`Self::sides`].
    pub fn with_sides(mut self, joined: &[Option<(u32, u32)>], sides: &BTreeMap<u32, Sides>) -> Graph {
        self.edges.clear();
        for (&link, sides) in sides {
            let Some((a, b)) = joined.get(link as usize).copied().flatten() else { continue };
            for (side, (from, to)) in sides.iter().zip([(a, b), (b, a)]) {
                self.edges.extend(side.map(|(cost, key)| Edge { from, to, link, cost, key }));
            }
        }
        self.join();
        self
    }

    /// The way to `goal` from every node, for someone with `keys`.
    pub fn ways(&self, goal: usize, keys: Keys) -> Ways {
        let n = self.places.len();
        let mut out = Ways { cost: vec![f64::INFINITY; n], next: vec![u32::MAX; n] };
        if goal >= n || !self.node_on[goal] {
            return out;
        }
        out.cost[goal] = 0.0;
        let mut heap = BinaryHeap::from([At(0.0, goal as u32)]);
        while let Some(At(cost, at)) = heap.pop() {
            let at = at as usize;
            if cost > out.cost[at] {
                continue;
            }
            self.outward(&mut out, &mut heap, cost, at, keys);
        }
        out
    }

    /// The edges that end at `at`, by their places.
    fn into(&self, at: usize) -> &[u32] {
        &self.into[self.into_at[at] as usize..self.into_at[at + 1] as usize]
    }

    /// Whether `link` leads to the node `to`, for someone with `keys`.
    pub fn leads(&self, link: u32, to: u32, keys: Keys) -> bool {
        self.into(to as usize).iter().map(|&i| &self.edges[i as usize]).any(|e| e.link == link && e.key & !keys == 0)
    }

    /// From `at`, which is `cost` from the goal, to its neighbours.
    fn outward(&self, out: &mut Ways, heap: &mut BinaryHeap<At>, cost: f64, at: usize, keys: Keys) {
        for &i in self.into(at) {
            let e = &self.edges[i as usize];
            let c = cost + e.cost;
            if e.key & keys == e.key && c < out.cost[e.from as usize] {
                out.cost[e.from as usize] = c;
                out.next[e.from as usize] = i;
                heap.push(At(c, e.from));
            }
        }
    }

    /// The same places with every edge the other way round.
    pub(crate) fn turned(&self) -> Graph {
        let edges = self.edges.iter().map(|e| Edge { from: e.to, to: e.from, ..*e }).collect();
        let mut g = Graph { places: self.places.clone(), node_on: self.node_on.clone(), edges, keys: self.keys.clone(), ..Default::default() };
        g.join();
        g
    }

    /// The bits of the keys `has` says are held.
    pub fn held(&self, has: impl Fn(&str) -> bool) -> Keys {
        self.keys.iter().take(63).enumerate().filter(|(_, k)| has(k)).fold(0, |bits, (i, _)| bits | bit(i))
    }
}

/// The way to one node from every other.
#[derive(Clone, Debug, PartialEq)]
pub struct Ways {
    /// What is left from each node; infinite: there is no way.
    pub cost: Vec<f64>,
    /// The edge to take from each node; `u32::MAX`: none.
    pub next: Vec<u32>,
}

impl Ways {
    /// The edges of the way from node `at` on, by their places.
    pub(crate) fn edges<'a>(&'a self, graph: &'a Graph, mut at: u32) -> impl Iterator<Item = u32> + 'a {
        std::iter::from_fn(move || {
            let i = self.next[at as usize];
            at = graph.edges.get(i as usize)?.to;
            Some(i)
        })
    }
}

/// A place on the way: the link to take, and the node it leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hop {
    pub link: u32,
    pub to: u32,
}

/// The way to some place from every node: worked out from the nodes beside it
/// outwards, only as far as somebody asked, and further when the next does.
#[derive(Debug)]
pub struct Search {
    ways: Ways,
    /// Those whose way is certain.
    done: Vec<bool>,
    heap: BinaryHeap<At>,
    ends: Vec<(f64, u32)>,
    /// How many nodes it has looked at; and how many it has yet to look at
    /// again to be as far as it was ([`Search::again`]).
    looked: u32,
    behind: u32,
}

impl Search {
    /// To the place that is got to from `ends`: how far it is from each.
    pub fn new(graph: &Graph, ends: &[(f64, u32)]) -> Search {
        let n = graph.places.len();
        let mut s = Search { ways: Ways { cost: vec![f64::INFINITY; n], next: vec![u32::MAX; n] }, done: vec![false; n], heap: BinaryHeap::new(), ends: ends.to_vec(), looked: 0, behind: 0 };
        for &(far, end) in ends {
            if far < s.ways.cost[end as usize] {
                s.ways.cost[end as usize] = far;
                s.heap.push(At(far, end));
            }
        }
        s
    }

    /// All of it: the way from every node.
    pub(crate) fn whole(graph: &Graph, keys: Keys, ends: &[(f64, u32)]) -> Ways {
        let mut s = Search::new(graph, ends);
        while !s.heap.is_empty() {
            s.next(graph, keys);
        }
        s.ways
    }

    /// One that had looked at `looked` nodes: what it does next is what that
    /// one would have done.
    pub fn again(graph: &Graph, ends: &[(f64, u32)], looked: u32) -> Search {
        Search { behind: looked, ..Search::new(graph, ends) }
    }

    /// The nodes it goes out from, and how many it has looked at.
    pub fn so_far(&self) -> (&[(f64, u32)], u32) {
        (&self.ends, self.looked + self.behind)
    }

    /// Look at the next node: which it was, if its way was not certain yet.
    fn next(&mut self, graph: &Graph, keys: Keys) -> Option<u32> {
        let At(cost, at) = self.heap.pop()?;
        self.looked += 1;
        if std::mem::replace(&mut self.done[at as usize], true) {
            return None;
        }
        graph.outward(&mut self.ways, &mut self.heap, cost, at as usize, keys);
        Some(at)
    }

    /// The first node of the shortest way for someone with `keys` who is as
    /// far from the nodes `starts` as they say: `Some(None)`, there is none.
    /// Every node looked at takes one of `work`; `None`: it was not enough,
    /// ask again (the graph and `keys` must be the same).
    pub fn first(&mut self, graph: &Graph, keys: Keys, starts: &[(f64, u32)], work: &mut u32) -> Option<Option<u32>> {
        // (That work was done and counted before.)
        for _ in 0..std::mem::take(&mut self.behind) {
            if self.heap.is_empty() {
                break;
            }
            self.next(graph, keys);
        }
        loop {
            let mut best: Option<(f64, u32)> = None;
            // The nearest whose own way is not certain yet.
            let mut open = f64::INFINITY;
            for &(far, start) in starts {
                if !self.done[start as usize] {
                    open = open.min(far);
                    continue;
                }
                let cost = far + self.ways.cost[start as usize];
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, start));
                }
            }
            // On until one of them is reached, or none of them can be better.
            loop {
                let Some(&At(cost, _)) = self.heap.peek() else { return Some(best.map(|b| b.1)) };
                if open.is_infinite() || best.is_some_and(|b| b.0 < cost + open) {
                    return Some(best.map(|b| b.1));
                }
                if *work == 0 {
                    return None;
                }
                *work -= 1;
                let at = self.next(graph, keys);
                if at.is_some_and(|at| starts.iter().any(|s| s.1 == at)) {
                    break;
                }
            }
        }
    }

    /// The way on from the node [`Search::first`] said.
    pub fn hops(&self, graph: &Graph, first: u32) -> Vec<Hop> {
        let mut at = first;
        std::iter::from_fn(|| {
            let e = graph.edges.get(self.ways.next[at as usize] as usize)?;
            at = e.to;
            Some(Hop { link: e.link, to: e.to })
        })
        .collect()
    }
}

/// A way found, for showing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Route {
    /// The places it goes by, the start and the end among them.
    pub points: Vec<P3>,
    /// The links and nodes it takes, in order, by UUID.
    pub links: Vec<String>,
    pub nodes: Vec<String>,
    pub length: f64,
    /// The keys whoever goes must hold.
    pub needs: Vec<String>,
    /// The doors on it that are locked as the map starts, by UUID: until a
    /// wire unlocks them nobody passes.
    pub locked: Vec<String>,
}

/// A mover link's [`Gate`], every mover taken to be going; any other's, open.
fn mover_gate(scene: &Scene, mesh: &Mesh, link: &crate::Link) -> Gate {
    if link.kind != LinkKind::Mover {
        return Gate::Open;
    }
    let ends = mesh.feet(link);
    let (Some(s), Some((a, b))) = (scene.solid(&link.object).filter(|s| s.is_mover), ends) else { return Gate::Shut };
    let cost = |a: Foot, b: Foot| scene.ride(mesh, s, a, b).unwrap_or(f64::INFINITY);
    Gate::Ride { there: cost(a, b), back: cost(b, a) }
}

/// Test route: the way over `mesh` from `from` to `to` as the map is now, by
/// someone with every key. Straight there when that way is clear and has no
/// door. `None`: there is none.
pub fn route(nav: &Navigation, mesh: &str, from: impl Into<Foot>, to: impl Into<Foot>, scene: &Scene) -> Option<Route> {
    let mesh = nav.mesh(mesh)?;
    let ends = (from.into(), to.into());
    let (from, to) = (ends.0.at, ends.1.at);
    let straight = scene.way(mesh, ends.0, ends.1);
    if straight.clear && straight.doors.is_empty() {
        return Some(Route { points: vec![from, to], length: distance(from, to), ..Default::default() });
    }
    let stands = |i: usize| scene.holds(mesh, &mesh.nodes[i]);
    let graph = Graph::of(mesh, &joined(mesh), &scene.portals, &|i| mover_gate(scene, mesh, &mesh.links[i]), &|i| &mesh.links[i].needs, &stands);
    let near = |foot: Foot, back: bool| {
        let at = foot.at;
        let mut nodes: Vec<(f64, usize)> = (0..graph.places.len()).filter(|&i| graph.node_on[i]).map(|i| (distance(graph.places[i], at), i)).collect();
        nodes.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        nodes.truncate(8);
        let clear = |i: usize| {
            let node = mesh.nodes[i].foot();
            if back { scene.fits(mesh, node, foot) } else { scene.fits(mesh, foot, node) }
        };
        let seen: Vec<(f64, usize)> = nodes.iter().copied().filter(|&(_, i)| clear(i)).collect();
        if seen.is_empty() {
            // None in sight: the nearest, if it is near.
            nodes.retain(|n| n.0 <= 256.0 && mesh.nodes[n.1].up == foot.up);
            nodes.truncate(1);
            return nodes;
        }
        seen
    };
    let starts = near(ends.0, false);
    let mut best: Option<(f64, usize, Ways, f64)> = None;
    for (last, goal) in near(ends.1, true) {
        let ways = graph.ways(goal, Keys::MAX);
        for &(first, start) in &starts {
            let cost = first + ways.cost[start] + last;
            if cost.is_finite() && best.as_ref().is_none_or(|b| cost < b.0) {
                best = Some((cost, start, ways.clone(), last));
            }
        }
    }
    let (_, start, ways, last) = best?;
    let mut out = Route { points: vec![from], ..Default::default() };
    let mut at = start;
    out.length = distance(from, graph.places[at]) + last;
    loop {
        out.points.push(graph.places[at]);
        out.nodes.push(mesh.nodes[at].id.clone());
        let next = ways.next[at];
        if next == u32::MAX {
            break;
        }
        let e = &graph.edges[next as usize];
        let link = &mesh.links[e.link as usize];
        if link.kind != LinkKind::Portal {
            out.length += distance(graph.places[at], graph.places[e.to as usize]);
        }
        if !link.needs.is_empty() && !out.needs.contains(&link.needs) {
            out.needs.push(link.needs.clone());
        }
        if scene.solid(&link.object).is_some_and(|d| d.locked) {
            out.locked.push(link.object.clone());
        }
        out.links.push(link.id.clone());
        at = e.to as usize;
    }
    out.points.push(to);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Link, Node};

    /// Asked bit by bit, by one after another, a search says what the whole
    /// one does.
    #[test]
    fn a_search_in_steps_finds_the_shortest_way() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut any = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for round in 0..200 {
            let n = 2 + any(60);
            let nodes = (0..n).map(|i| Node { id: format!("n{i}"), pos: [any(500) as f64, 0.0, any(500) as f64], on: any(20) > 0, name: String::new(), up: 0, volume: String::new(), air: 0.0 }).collect();
            let links = (0..any(n * 3)).map(|i| {
                let needs = if any(6) == 0 { "k".to_string() } else { String::new() };
                Link { id: format!("l{i}"), kind: LinkKind::Walk, object: String::new(), a: format!("n{}", any(n)), b: format!("n{}", any(n)), one_way: any(4) == 0, on: true, needs, heat: 0 }
            });
            let mesh = Mesh { links: links.collect(), nodes, ..Navigation::default().meshes[0].clone() };
            let graph = Graph::new(&mesh, &[], &|_| Gate::Open);
            let keys = if round % 2 == 0 { Keys::MAX } else { 0 };
            let some = |any: &mut dyn FnMut(usize) -> usize| (0..1 + any(4)).map(|_| (any(90) as f64, any(n) as u32)).filter(|s| graph.node_on[s.1 as usize]).collect::<Vec<_>>();
            let ends = some(&mut any);
            let whole: Vec<(f64, Ways)> = ends.iter().map(|e| (e.0, graph.ways(e.1 as usize, keys))).collect();
            let mut search = Search::new(&graph, &ends);
            for _ in 0..4 {
                let starts = some(&mut any);
                let left = |s: &(f64, u32)| whole.iter().map(|(last, w)| s.0 + w.cost[s.1 as usize] + last).fold(f64::INFINITY, f64::min);
                let want = starts.iter().map(left).fold(f64::INFINITY, f64::min);
                let first = loop {
                    let mut work = 1 + any(3) as u32;
                    if let Some(f) = search.first(&graph, keys, &starts, &mut work) {
                        break f;
                    }
                    assert_eq!(work, 0);
                };
                let Some(first) = first else {
                    assert!(want.is_infinite(), "round {round}");
                    continue;
                };
                let start = starts.iter().filter(|s| s.1 == first).map(|s| s.0).fold(f64::INFINITY, f64::min);
                let (mut far, mut at) = (start, first);
                for h in search.hops(&graph, first) {
                    let l = &mesh.links[h.link as usize];
                    assert!(l.needs.is_empty() || keys != 0);
                    far += distance(graph.places[at as usize], graph.places[h.to as usize]);
                    at = h.to;
                }
                far += ends.iter().filter(|e| e.1 == at).map(|e| e.0).fold(f64::INFINITY, f64::min);
                assert!((far - want).abs() < 1e-6, "round {round}: {far}, not {want}");
            }
        }
    }
}

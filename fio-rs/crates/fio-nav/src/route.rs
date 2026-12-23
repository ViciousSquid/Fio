//! The way over a mesh from one place to another.
//!
//! Routes are worked out from the goal outwards, once for every node, so all
//! the monsters going to one place share the work ([`Ways`]). Ties go to the
//! node that comes first, so the answer is the same on every machine.

use crate::doc::{LinkKind, Mesh, Navigation};
use crate::scene::{portal_link_by, Portal, Scene};
use crate::{distance, P3};
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::sync::Arc;

/// What going through a door costs besides the distance, in units of it.
const DOOR_COST: f64 = 32.0;
/// A portal counts as almost no distance.
const PORTAL_COST: f64 = 1.0;
/// How many places to go to are remembered: at least so many, and more of a
/// small mesh ([`KEPT_NODES`] over its nodes).
const KEPT: usize = 64;
const KEPT_MOST: usize = 512;
const KEPT_NODES: usize = 4_000_000;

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

impl Graph {
    /// `gate(link's place)`: what its door, mover or portal says. A link or
    /// node that is off has no edge.
    pub fn new(mesh: &Mesh, portals: &[Portal], gate: &dyn Fn(usize) -> Gate) -> Graph {
        let row: HashMap<&str, u32> = mesh.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i as u32)).collect();
        let mut keys: HashMap<&str, usize> = HashMap::new();
        let by_id: HashMap<&str, &Portal> = portals.iter().rev().map(|p| (p.id.as_str(), p)).collect();
        let mut g = Graph { places: mesh.nodes.iter().map(|n| n.pos).collect(), node_on: mesh.nodes.iter().map(|n| n.on).collect(), ..Default::default() };
        for (i, l) in mesh.links.iter().enumerate() {
            let (Some(&a), Some(&b)) = (row.get(l.a.as_str()), row.get(l.b.as_str())) else { continue };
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
            let key = match l.needs.as_str() {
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
        g.into_at = vec![0; g.places.len() + 1];
        for e in &g.edges {
            g.into_at[e.to as usize + 1] += 1;
        }
        for i in 0..g.places.len() {
            g.into_at[i + 1] += g.into_at[i];
        }
        let mut at = g.into_at.clone();
        g.into = vec![0; g.edges.len()];
        for (i, e) in g.edges.iter().enumerate() {
            g.into[at[e.to as usize] as usize] = i as u32;
            at[e.to as usize] += 1;
        }
        g
    }

    /// The way to `goal` from every node, for someone with `keys`.
    pub fn ways(&self, goal: usize, keys: Keys) -> Ways {
        /// The least cost first, then the node that comes first.
        #[derive(PartialEq)]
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
            for &i in &self.into[self.into_at[at] as usize..self.into_at[at + 1] as usize] {
                let e = &self.edges[i as usize];
                let c = cost + e.cost;
                if e.key & keys == e.key && c < out.cost[e.from as usize] {
                    out.cost[e.from as usize] = c;
                    out.next[e.from as usize] = i;
                    heap.push(At(c, e.from));
                }
            }
        }
        out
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

/// The [`Ways`] worked out of a graph, shared by everybody going there.
#[derive(Clone, Debug, Default)]
pub struct Shared {
    kept: BTreeMap<(u32, Keys), (u64, Arc<Ways>)>,
    clock: u64,
    /// How many were worked out.
    pub worked_out: u64,
}

impl Shared {
    pub fn clear(&mut self) {
        self.kept.clear();
    }

    pub fn ways(&mut self, graph: &Graph, goal: usize, keys: Keys) -> Arc<Ways> {
        self.clock += 1;
        let at = (goal as u32, keys);
        if let Some((used, ways)) = self.kept.get_mut(&at) {
            *used = self.clock;
            return ways.clone();
        }
        if self.kept.len() >= (KEPT_NODES / graph.places.len().max(1)).clamp(KEPT, KEPT_MOST) {
            let oldest = self.kept.iter().min_by_key(|(_, (used, _))| *used).map(|(k, _)| *k);
            oldest.and_then(|k| self.kept.remove(&k));
        }
        let ways = Arc::new(graph.ways(goal, keys));
        self.worked_out += 1;
        self.kept.insert(at, (self.clock, ways.clone()));
        ways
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
    let (Some(s), Some((a, b))) = (scene.solid(&link.object).filter(|s| s.is_mover), mesh.ends(link)) else { return Gate::Shut };
    let cost = |a, b| scene.ride(mesh, s, a, b).unwrap_or(f64::INFINITY);
    Gate::Ride { there: cost(a, b), back: cost(b, a) }
}

/// Test route: the way over `mesh` from `from` to `to` as the map is now, by
/// someone with every key. Straight there when that way is clear and has no
/// door. `None`: there is none.
pub fn route(nav: &Navigation, mesh: &str, from: P3, to: P3, scene: &Scene) -> Option<Route> {
    let mesh = nav.mesh(mesh)?;
    let straight = scene.way(mesh, from, to);
    if straight.clear && straight.doors.is_empty() {
        return Some(Route { points: vec![from, to], length: distance(from, to), ..Default::default() });
    }
    let graph = Graph::new(mesh, &scene.portals, &|i| mover_gate(scene, mesh, &mesh.links[i]));
    let near = |at: P3, back: bool| {
        let mut nodes: Vec<(f64, usize)> = (0..graph.places.len()).filter(|&i| graph.node_on[i]).map(|i| (distance(graph.places[i], at), i)).collect();
        nodes.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        nodes.truncate(8);
        let clear = |i: usize| if back { scene.fits(mesh, graph.places[i], at) } else { scene.fits(mesh, at, graph.places[i]) };
        let seen: Vec<(f64, usize)> = nodes.iter().copied().filter(|&(_, i)| clear(i)).collect();
        if seen.is_empty() {
            // None in sight: the nearest, if it is near.
            nodes.retain(|n| n.0 <= 256.0);
            nodes.truncate(1);
            return nodes;
        }
        seen
    };
    let starts = near(from, false);
    let mut best: Option<(f64, usize, Ways, f64)> = None;
    for (last, goal) in near(to, true) {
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

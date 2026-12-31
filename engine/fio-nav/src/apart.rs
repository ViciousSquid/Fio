//! The ways from one place to another that are really different: not the
//! shortest with a corner cut elsewhere, but ones that lead for a good part
//! of it through other ground. Whoever has far to go may draw one of them
//! (`fio-ai/src/nav/detours.rs`).
//!
//! Each is the shortest way that leads by some node, so a node is all there
//! is to say which one it is.

use crate::route::{Graph, Keys, Search};
use crate::{distance, P3};

/// Two ways this near each other go through the same ground.
const APART: f64 = 400.0;
/// and an edge is looked at this often.
const STEP: f64 = 128.0;
/// So much of a way at least leads through ground of its own,
const OWN: f64 = 0.4;
/// and what is this near to the most of it is as good: then the shortest.
const AS_GOOD: f64 = 0.8;
/// More of them nobody needs.
pub const MOST: usize = 4;

/// A way: how long it is, and the node it is the shortest way by, as far as
/// can be from those before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Apart {
    pub length: f64,
    pub by: u32,
}

/// One that is looked at: its edges by their places, its nodes, and the lines
/// to the first and from the last with what they cost.
struct Way {
    length: f64,
    edges: Vec<u32>,
    nodes: Vec<u32>,
    legs: [(P3, P3, f64); 2],
}

/// How far `p` is from the line from `a` to `b`.
fn beside(p: P3, a: P3, b: P3) -> f64 {
    let (d, q) = (
        [0, 1, 2].map(|k| b[k] - a[k]),
        [0, 1, 2].map(|k| p[k] - a[k]),
    );
    let long: f64 = d.iter().map(|v| v * v).sum();
    let along = d.iter().zip(q).map(|(d, q)| d * q).sum::<f64>();
    let t = if long > 0.0 {
        (along / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    distance(p, [0, 1, 2].map(|k| a[k] + d[k] * t))
}

/// The ways from one place to another, each given with the nodes one gets to
/// from it and how far it is to them, for someone with `keys`, up to `most`
/// times as long as the shortest, which comes first. After that one each is
/// the one that is most different from those before it. Empty: there is none.
pub fn apart(
    graph: &Graph,
    keys: Keys,
    (start, starts): (P3, &[(f64, u32)]),
    (end, ends): (P3, &[(f64, u32)]),
    most: f64,
) -> Vec<Apart> {
    let back = graph.turned();
    let (to, from) = (
        Search::whole(graph, keys, ends),
        Search::whole(&back, keys, starts),
    );
    let long = |n: usize| to.cost[n] + from.cost[n];
    let mut all: Vec<(f64, u32)> = (0..graph.places.len())
        .map(|n| (long(n), n as u32))
        .filter(|n| n.0.is_finite())
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let Some(&(least, _)) = all.first() else {
        return Vec::new();
    };
    all.retain(|n| n.0 <= least * most);
    let place = |n: u32| graph.places[n as usize];
    let mut seen = vec![u32::MAX; graph.places.len()];
    let whole = |(length, by): (f64, u32)| {
        let edges: Vec<u32> = from.edges(&back, by).chain(to.edges(graph, by)).collect();
        let before: Vec<u32> = from
            .edges(&back, by)
            .map(|i| graph.edges[i as usize].from)
            .collect();
        let after: Vec<u32> = to
            .edges(graph, by)
            .map(|i| graph.edges[i as usize].to)
            .collect();
        let [first, last] = [&before, &after].map(|n| n.last().copied().unwrap_or(by));
        // To its first node, and from its last.
        let legs = [
            (start, place(first), from.cost[first as usize]),
            (place(last), end, to.cost[last as usize]),
        ];
        let nodes = [&[by], &before[..], &after[..]].concat();
        // (One that comes by the same node twice turns back on the way.)
        let twice = nodes
            .iter()
            .filter(|n| std::mem::replace(&mut seen[**n as usize], by) == by)
            .count()
            > 0;
        (!twice).then_some(Way {
            length,
            edges,
            nodes,
            legs,
        })
    };
    let mut all: Vec<Way> = all.into_iter().filter_map(whole).collect();
    // The lines of the ways found, and per edge how much of it is beside none.
    let mut lines: Vec<(P3, P3)> = Vec::new();
    let mut found: Vec<Apart> = Vec::new();
    while !all.is_empty() {
        let own_of = |a: P3, b: P3, cost: f64| {
            let parts = (distance(a, b) / STEP).ceil().max(1.0);
            let at = |k: usize| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * (k as f64 + 0.5) / parts);
            let far = |p: P3| lines.iter().all(|l| beside(p, l.0, l.1) >= APART);
            (0..parts as usize).filter(|k| far(at(*k))).count() as f64 / parts * cost
        };
        let mut free: Vec<Option<f64>> = vec![None; graph.edges.len()];
        let own = |w: &Way| {
            let edges = w.edges.iter().map(|&i| {
                let e = &graph.edges[i as usize];
                *free[i as usize].get_or_insert_with(|| own_of(place(e.from), place(e.to), e.cost))
            });
            let edges: f64 = edges.sum();
            (edges + w.legs.iter().map(|l| own_of(l.0, l.1, l.2)).sum::<f64>()) / w.length.max(1.0)
        };
        let shares: Vec<f64> = all.iter().map(own).collect();
        let most = shares.iter().copied().fold(0.0, f64::max);
        if !found.is_empty() && most < OWN {
            break;
        }
        let next = shares
            .iter()
            .position(|s| *s >= OWN.max(most * AS_GOOD))
            .unwrap_or(0);
        let way = all.remove(if found.is_empty() { 0 } else { next });
        let far = |n: u32| {
            lines
                .iter()
                .map(|l| beside(place(n), l.0, l.1))
                .fold(f64::INFINITY, f64::min)
        };
        let same = way
            .nodes
            .iter()
            .filter(|n| (long(**n as usize) - way.length).abs() < 0.01);
        let by = same
            .map(|n| (far(*n), *n))
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        found.push(Apart {
            length: way.length,
            by: by.map_or(way.nodes[0], |n| n.1),
        });
        if found.len() == MOST {
            break;
        }
        lines.extend(way.legs.map(|l| (l.0, l.1)));
        for e in way.edges.iter().map(|i| &graph.edges[*i as usize]) {
            let (a, b) = (place(e.from), place(e.to));
            // (Through a portal nobody comes by what is between.)
            let walks = distance(a, b) <= e.cost * 1.01;
            lines.extend(if walks {
                vec![(a, b)]
            } else {
                vec![(a, a), (b, b)]
            });
        }
    }
    found.sort_by(|a, b| a.length.total_cmp(&b.length));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Gate, Link, LinkKind, Mesh, Navigation, Node};

    /// Three ways from node 0 to node 1: straight (2000), round one side
    /// (a good 2500) and far round the other (over 4000), and a cut beside
    /// the first.
    fn mesh() -> Mesh {
        let places = [
            [0.0, 0.0],
            [2000.0, 0.0],
            [1000.0, 0.0],
            [1000.0, 750.0],
            [1000.0, -1900.0],
            [1000.0, 200.0],
        ];
        let node = |(i, [x, z]): (usize, &[f64; 2])| Node {
            id: format!("n{i}"),
            name: String::new(),
            pos: [*x, 0.0, *z],
            on: true,
            up: 0,
            volume: String::new(),
            air: 0.0,
        };
        let link = |(i, [a, b]): (usize, &[u32; 2])| Link {
            id: format!("l{i}"),
            a: format!("n{a}"),
            b: format!("n{b}"),
            one_way: false,
            kind: LinkKind::Walk,
            on: true,
            needs: String::new(),
            object: String::new(),
            heat: 0,
        };
        let links = [
            [0, 2],
            [2, 1],
            [0, 3],
            [3, 1],
            [0, 4],
            [4, 1],
            [0, 5],
            [5, 1],
        ];
        Mesh {
            nodes: places.iter().enumerate().map(node).collect(),
            links: links.iter().enumerate().map(link).collect(),
            ..Navigation::default().meshes[0].clone()
        }
    }

    fn found(mesh: &Mesh, most: f64) -> Vec<(u32, i64)> {
        let graph = Graph::new(mesh, &[], &|_| Gate::Open);
        let all = apart(
            &graph,
            0,
            (mesh.nodes[0].pos, &[(0.0, 0)]),
            (mesh.nodes[1].pos, &[(0.0, 1)]),
            most,
        );
        all.iter().map(|a| (a.by, a.length as i64)).collect()
    }

    #[test]
    fn only_ways_that_are_really_different() {
        assert_eq!(found(&mesh(), 1.4), [(0, 2000), (3, 2500)]);
        assert_eq!(found(&mesh(), 1.0), [(0, 2000)]);
        assert_eq!(found(&mesh(), 3.0), [(0, 2000), (3, 2500), (4, 4294)]);
    }

    #[test]
    fn a_way_that_is_shut_or_one_way_is_none() {
        let mut m = mesh();
        m.links[3].on = false;
        assert_eq!(found(&m, 1.4), [(0, 2000)]);
        // (From 1 to 3 only.)
        let mut m = mesh();
        m.links[3] = Link {
            a: "n1".into(),
            b: "n3".into(),
            one_way: true,
            ..m.links[3].clone()
        };
        assert_eq!(found(&m, 1.4), [(0, 2000)]);
        // A dead end beside the way leads nowhere.
        let mut m = mesh();
        m.links.truncate(3);
        assert_eq!(found(&m, 1.4), [(0, 2000)]);
        m.links.truncate(1);
        assert_eq!(found(&m, 1.4), []);
    }
}

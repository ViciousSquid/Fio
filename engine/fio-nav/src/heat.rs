//! The heat map of a mesh that [`crate::Mesh::learns`]: how often its links
//! are gone along in Play, by monsters and players alike, whether they follow
//! a route or walk as they please. It says which ways are the busy ones; what
//! is made of that is a map's, or a game's (`heat` and `busiest`, LogicState's
//! live values). No route is any other for it.
//!
//! Whoever is followed has a node they were last at ([`Heat::step`]), and is
//! at the next when they are well past the middle of the link to it. So a look
//! costs the links of one node, however large the mesh.

use crate::doc::{Mesh, Navigation, Users};
use crate::{distance, P3};
use std::collections::HashMap;

/// Further than this from every node, nobody is on the mesh.
pub const REACH: f64 = 256.0;
/// They are at the next node when it is so much nearer than the last.
const NEARER: f64 = 0.5;
/// At so many the counts are halved: what was long ago counts less and less.
const MOST: u32 = 2000;
/// The busy places that are told of are so far apart at least.
const APART: f64 = 256.0;
/// So many of them at most.
const MOST_TOLD: usize = 64;
/// With fewer than so many passes at the hottest node, it is not hot yet.
const WARM: u32 = 12;

/// One mesh's.
#[derive(Clone, Debug, PartialEq)]
struct Warm {
    /// The mesh, by its place in the document.
    mesh: usize,
    users: Users,
    places: Vec<P3>,
    /// From each node: the nodes next to it, and by which link.
    next: Vec<Vec<(u32, u32)>>,
    /// The nodes each link joins.
    ends: Vec<Option<(u32, u32)>>,
    links: Vec<u32>,
    /// What the links of each node have together, and the most any has.
    nodes: Vec<u32>,
    hottest: u32,
}

impl Warm {
    fn of(at: usize, mesh: &Mesh) -> Warm {
        let ends = crate::route::joined(mesh);
        let mut next = vec![Vec::new(); mesh.nodes.len()];
        for (i, (a, b)) in ends
            .iter()
            .enumerate()
            .filter_map(|(i, e)| Some((i as u32, (*e)?)))
        {
            next[a as usize].push((b, i));
            next[b as usize].push((a, i));
        }
        let mut w = Warm {
            mesh: at,
            users: mesh.used_by,
            places: mesh.nodes.iter().map(|n| n.pos).collect(),
            next,
            ends,
            links: mesh.links.iter().map(|l| l.heat.min(MOST)).collect(),
            nodes: Vec::new(),
            hottest: 0,
        };
        w.sum();
        w
    }

    fn sum(&mut self) {
        self.nodes = vec![0; self.places.len()];
        for (heat, (a, b)) in self
            .links
            .iter()
            .zip(&self.ends)
            .filter_map(|(h, e)| Some((*h, (*e)?)))
        {
            for n in [a, b] {
                let at = &mut self.nodes[n as usize];
                *at = at.saturating_add(heat);
            }
        }
        self.hottest = self.nodes.iter().copied().max().unwrap_or(0);
    }

    fn pass(&mut self, link: u32) {
        let Some((a, b)) = self.ends[link as usize] else {
            return;
        };
        self.links[link as usize] += 1;
        for n in [a, b] {
            self.nodes[n as usize] = self.nodes[n as usize].saturating_add(1);
            self.hottest = self.hottest.max(self.nodes[n as usize]);
        }
        if self.hottest >= MOST {
            self.links.iter_mut().for_each(|h| *h /= 2);
            self.sum();
        }
    }

    /// The nearest node, if it is near.
    fn nearest(&self, at: P3) -> Option<(f64, u32)> {
        let all = self
            .places
            .iter()
            .enumerate()
            .map(|(i, p)| (distance(*p, at), i as u32));
        all.min_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|n| n.0 <= REACH)
    }

    fn share(&self, node: u32) -> f64 {
        f64::from(self.nodes[node as usize]) / f64::from(self.hottest.max(WARM))
    }
}

/// The heat maps of a navigation in Play.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heat {
    all: Vec<Warm>,
}

impl Heat {
    /// Of its meshes that learn; `None`: none does.
    pub fn of(nav: &Navigation) -> Option<Heat> {
        let learning = nav
            .meshes
            .iter()
            .enumerate()
            .filter(|(_, m)| m.learns && !m.nodes.is_empty());
        let all: Vec<Warm> = learning.map(|(i, m)| Warm::of(i, m)).collect();
        (!all.is_empty()).then_some(Heat { all })
    }

    pub fn has(&self, mesh: usize) -> bool {
        self.all.iter().any(|w| w.mesh == mesh)
    }

    /// Someone who goes by `mesh` has their feet at `at`, and was last at the
    /// node `was`: the node they are at now. The link they went along is
    /// warmer for it. `anew`: look for it among all nodes, if they have
    /// strayed.
    pub fn step(&mut self, mesh: usize, was: Option<u32>, at: P3, anew: bool) -> Option<u32> {
        let w = self.all.iter_mut().find(|w| w.mesh == mesh)?;
        let was = was.filter(|&n| (n as usize) < w.places.len());
        let far = was.map_or(f64::INFINITY, |n| distance(w.places[n as usize], at));
        if let Some(n) = was {
            let near = w.next[n as usize]
                .iter()
                .map(|&(to, link)| (distance(w.places[to as usize], at), to, link));
            let near = near
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .filter(|b| b.0 < far * NEARER);
            if let Some((_, to, link)) = near {
                w.pass(link);
                return Some(to);
            }
        }
        // (Brought somewhere else, or gone where no link goes.)
        if anew {
            let there = w.nearest(at).filter(|n| n.0 < far * NEARER);
            return there.map(|n| n.1).or(was.filter(|_| far <= REACH));
        }
        was
    }

    /// The meshes of those who fly, or walk, if there are any; else all.
    fn of_kind(&self, flying: Option<bool>) -> impl Iterator<Item = &Warm> {
        let has = move |w: &Warm| flying.is_some_and(|f| w.users.takes(f));
        let any = self.all.iter().any(has);
        self.all.iter().filter(move |w| !any || has(w))
    }

    /// How busy it is at a place, 0 to 1: beside the busiest there is. Where
    /// there are more meshes, by the one where it is most so. `flying`: who
    /// asks flies, or walks, and it is about their meshes.
    pub fn at(&self, at: P3, flying: Option<bool>) -> f64 {
        let near = self.of_kind(flying);
        near.filter_map(|w| Some(w.share(w.nearest(at)?.1)))
            .fold(0.0, f64::max)
    }

    /// The `nth` busiest place (from 1), on the floor, of the mesh that is
    /// nearest to `at`, of those that anybody has gone by. They are some way
    /// apart. `None`: there are not so many. `flying`: as for [`Heat::at`].
    pub fn busiest(&self, at: P3, nth: usize, flying: Option<bool>) -> Option<P3> {
        if !(1..=MOST_TOLD).contains(&nth) {
            return None;
        }
        let far = |w: &Warm| {
            w.places
                .iter()
                .map(|p| distance(*p, at))
                .fold(f64::INFINITY, f64::min)
        };
        let w = self.of_kind(flying).filter(|w| w.hottest > 0);
        let w = w.min_by(|a, b| far(a).total_cmp(&far(b)))?;
        let mut hot: Vec<u32> = (0..w.nodes.len() as u32)
            .filter(|&n| w.nodes[n as usize] > 0)
            .collect();
        hot.sort_by_key(|&n| (std::cmp::Reverse(w.nodes[n as usize]), n));
        let mut told: Vec<P3> = Vec::new();
        for n in hot {
            let p = w.places[n as usize];
            if told.iter().all(|t| distance(*t, p) >= APART) {
                told.push(p);
                if told.len() == nth {
                    return Some(p);
                }
            }
        }
        None
    }

    /// Each mesh that learns, and what its links have, in their order.
    pub fn links(&self) -> impl Iterator<Item = (usize, &[u32])> {
        self.all.iter().map(|w| (w.mesh, &w.links[..]))
    }

    /// Put into `nav`, the document it was made of. False: it had it.
    pub fn write(&self, nav: &mut Navigation) -> bool {
        let mut changed = false;
        for (mesh, links) in self.links() {
            let Some(m) = nav.meshes.get_mut(mesh) else {
                continue;
            };
            for (l, &heat) in m.links.iter_mut().zip(links) {
                changed |= std::mem::replace(&mut l.heat, heat) != heat;
            }
        }
        changed
    }
}

impl Navigation {
    /// Take over the heat of `from`, another state of this one: of the links
    /// that are still here. False: it had it.
    pub fn take_heat(&mut self, from: &Navigation) -> bool {
        let mut changed = false;
        for m in self.meshes.iter_mut().filter(|m| m.learns) {
            let Some(had) = from.mesh(&m.id).filter(|h| h.learns) else {
                continue;
            };
            let had: HashMap<&str, u32> =
                had.links.iter().map(|l| (l.id.as_str(), l.heat)).collect();
            for l in &mut m.links {
                if let Some(&heat) = had.get(l.id.as_str()) {
                    changed |= std::mem::replace(&mut l.heat, heat) != heat;
                }
            }
        }
        changed
    }
}

impl Mesh {
    /// Whether it has any heat.
    pub fn is_warm(&self) -> bool {
        self.links.iter().any(|l| l.heat > 0)
    }

    /// Forget its heat. False: it had none.
    pub fn forget(&mut self) -> bool {
        let had = self.is_warm();
        self.links.iter_mut().for_each(|l| l.heat = 0);
        had
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_format::ids::SeqUuids;

    /// Four nodes in a row, 200 apart, in a mesh that learns.
    fn row() -> Navigation {
        let (mut nav, mut ids) = (Navigation::default(), SeqUuids::default());
        let m = &mut nav.meshes[0];
        m.learns = true;
        let n: Vec<String> = (0..4)
            .map(|i| m.add_node([f64::from(i) * 200.0, 0.0, 0.0], &mut ids))
            .collect();
        for i in 0..3 {
            m.add_link(&n[i], &n[i + 1], &mut ids).unwrap();
        }
        nav
    }

    fn heats(h: &Heat) -> Vec<u32> {
        h.links().next().unwrap().1.to_vec()
    }

    #[test]
    fn a_walk_warms_the_links_it_goes_along() {
        let mut h = Heat::of(&row()).unwrap();
        // (Beside the line: nobody has to touch a node.)
        let walk = |h: &mut Heat, from: i32, to: i32, mut at| {
            let step = if to > from { 10 } else { -10 };
            for x in (0..=(to - from) / step).map(|i| from + i * step) {
                at = h.step(0, at, [f64::from(x), 0.0, 30.0], false);
            }
            at
        };
        let start = h.step(0, None, [0.0; 3], true);
        assert_eq!(start, Some(0));
        let there = walk(&mut h, 0, 400, start);
        assert_eq!((there, heats(&h)), (Some(2), vec![1, 1, 0]));
        // To and fro about the middle is no walk along it.
        let mut at = there;
        for _ in 0..20 {
            at = walk(&mut h, 480, 520, at);
            at = walk(&mut h, 520, 480, at);
        }
        assert_eq!(heats(&h), [1, 1, 0]);
        // Whoever is brought somewhere went along nothing.
        assert_eq!(h.step(0, Some(0), [600.0, 0.0, 0.0], true), Some(3));
        assert_eq!(h.step(0, Some(0), [5000.0, 0.0, 0.0], true), None);
        assert_eq!(heats(&h), [1, 1, 0]);
        walk(&mut h, 400, 200, Some(2));
        assert_eq!(heats(&h), [1, 2, 0]);
    }

    #[test]
    fn it_says_how_busy_a_place_is_and_which_are_the_busiest() {
        let mut nav = row();
        for (l, heat) in nav.meshes[0].links.iter_mut().zip([30, 10, 0]) {
            l.heat = heat;
        }
        let h = Heat::of(&nav).unwrap();
        assert_eq!(h.at([210.0, 0.0, 10.0], None), 1.0);
        assert_eq!(h.at([0.0; 3], None), 0.75);
        assert_eq!(h.at([590.0, 0.0, 0.0], None), 0.0);
        assert_eq!(h.at([0.0, 900.0, 0.0], None), 0.0, "far from all of it");
        assert_eq!(h.busiest([0.0; 3], 1, None), Some([200.0, 0.0, 0.0]));
        assert_eq!(
            h.busiest([0.0; 3], 2, None),
            None,
            "the others are beside it, or cold"
        );
        // One walk along does not make a place hot.
        nav.meshes[0].forget();
        nav.meshes[0].links[0].heat = 3;
        assert_eq!(Heat::of(&nav).unwrap().at([0.0; 3], None), 0.25);
        // Who walks is told of the walkers' ways, who flies of the flyers',
        // and anybody else of those that are gone by.
        let mut air = row().meshes.remove(0);
        air.used_by = Users::Flying;
        (nav.meshes[0].links[0].heat, air.links[2].heat) = (0, 30);
        nav.meshes.push(air);
        let h = Heat::of(&nav).unwrap();
        let there = |flying| (h.at([410.0, 0.0, 0.0], flying), h.busiest([0.0; 3], 1, flying));
        let busy = (1.0, Some([400.0, 0.0, 0.0]));
        assert_eq!([None, Some(true)].map(there), [busy; 2]);
        assert_eq!(there(Some(false)), (0.0, None));
    }

    #[test]
    fn it_never_grows_over_its_most_and_what_is_new_counts_more() {
        let mut nav = row();
        nav.meshes[0].links[0].heat = u32::MAX;
        let mut h = Heat::of(&nav).unwrap();
        for _ in 0..5000 {
            h.all[0].pass(2);
        }
        let now = heats(&h);
        assert!(
            now.iter().all(|n| *n < MOST) && now[2] > now[0] * 4,
            "{now:?}"
        );
    }

    #[test]
    fn it_is_written_read_taken_over_and_forgotten() {
        let cold = row();
        let mut nav = cold.clone();
        nav.meshes[0].links[1].heat = 7;
        let mut left_out = 0;
        assert_eq!(
            Navigation::from_value(&nav.to_value(), &mut left_out).unwrap(),
            nav
        );
        let mut other = cold.clone();
        other.meshes[0].links.remove(0);
        assert!(other.take_heat(&nav) && !other.take_heat(&nav));
        assert_eq!(other.meshes[0].links[0].heat, 7);
        let mut h = Heat::of(&cold).unwrap();
        h.all[0].pass(1);
        let mut written = cold.clone();
        assert!(h.write(&mut written) && !h.write(&mut written));
        assert_eq!(written.meshes[0].links[1].heat, 1);
        assert!(nav.meshes[0].forget() && !nav.meshes[0].forget());
        assert_eq!(nav, cold);
        nav.meshes[0].learns = false;
        assert!(Heat::of(&nav).is_none() && !nav.take_heat(&written));
    }
}

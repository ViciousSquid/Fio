//! Other ways than the shortest (Rust only; owner, 2026-12-30; PARITY.md,
//! "Navigation"): a monster with `detours` over 0 that sets out on a long
//! trip draws one of the ways there that are really different
//! ([`fio_nav::apart`]) and at most so much longer, in percent; the shorter
//! ones more often. It keeps to it until it is there, for as long as it goes
//! there at all: who turns aside for a moment goes on as it had set out.
//!
//! All it goes by is the mesh. What it draws comes from its UUID, the tick
//! and where it stands: the same with any number of threads.

use super::*;
use fio_dice::Random;

/// A trip: where to, the node it goes by on its way ([`NONE`]: none any more,
/// or it goes the shortest way), and the tick from which it is forgotten.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tour {
    pub to: P3,
    pub by: u32,
    pub until: u64,
    /// The way it is on now goes by there.
    pub on: bool,
}

/// So many it has in mind.
pub(super) const TOURS: usize = 6;
/// Nobody makes a detour for less than this.
const LONG: f64 = 1500.0;
/// On a mesh with more nodes than this it takes the shortest way: to look for
/// others would take too long.
const LARGEST: usize = 1000;
/// (Nor is one looked for when it is this near.)
const NEARBY: f64 = 700.0;
/// Where it goes may move so far from one look to the next.
const SAME: f64 = 512.0;
/// It has been where it was to go by, and is where it was to go.
const PAST: f64 = 64.0;
const THERE: f64 = 256.0;
/// Ticks after which a trip it is on no more is forgotten.
pub(super) const KEEPS: u64 = 2400;
/// Who did not walk for so many ticks and is somewhere else was put there.
const STOOD: u64 = 30;
/// The first part of the key of a search to a node, not to a place.
const BY: i64 = i64::MIN >> 11;

/// What a search to the node `by` is kept under.
pub(super) fn square(by: u32) -> Square {
    (BY, by.into(), 0)
}

impl Follow {
    /// The trips that are over are none any more.
    pub(super) fn tours_end(&mut self, tick: u64, last: u64, feet: P3) {
        if self.tours.is_empty() {
            return;
        }
        if last + STOOD < tick && distance(feet, self.anchor) > PUT_ELSEWHERE {
            self.tours.clear();
        }
        self.tours
            .retain(|t| t.until > tick && distance(t.to, feet) > THERE);
    }

    /// The shortest way for the rest of the trip it is on.
    pub(super) fn tours_short(&mut self) {
        if let Some(t) = self.tour() {
            t.by = NONE;
        }
    }

    /// It goes by the node `by`, or by none, from this look on.
    pub(super) fn tours_go(&mut self, by: u32) {
        self.tours.iter_mut().for_each(|t| t.on = false);
        if let Some(t) = self.tour().filter(|t| t.by == by && by != NONE) {
            t.on = true;
        }
    }

    /// Whether `node` is on its way yet to come.
    fn comes_by(&self, node: u32) -> bool {
        match &self.going {
            Going::Route { to, hops, at, .. } => {
                *to == node || hops.iter().skip(*at as usize).any(|h| h.to == node)
            }
            _ => true,
        }
    }

    /// The trip it is on.
    fn tour(&mut self) -> Option<&mut Tour> {
        let goal = self.goal;
        let far = |t: &Tour| distance(t.to, goal);
        let all = self.tours.iter_mut().filter(|t| far(t) < SAME);
        all.min_by(|a, b| far(a).total_cmp(&far(b)))
    }
}

impl MonsterAi {
    /// The node it goes by on its way, or [`NONE`].
    #[allow(clippy::too_many_arguments)]
    pub(super) fn nav_tour(
        &self,
        cx: &Cx,
        nav: &mut Nav,
        f: &mut Follow,
        who: Who<'_>,
        foot: Foot,
        end: Foot,
        detours: u8,
    ) -> u32 {
        if detours == 0 {
            f.tours_short();
            return NONE;
        }
        let (tick, goal, feet, m) = (nav.tick, f.goal, foot.at, f.mesh);
        let doc = nav.doc.clone();
        let mesh = &doc.meshes[m];
        let by = f.tour().filter(|t| t.on).map(|t| t.by);
        let gone = by.is_some_and(|by| !f.comes_by(by));
        if let Some(t) = f.tour() {
            let past = |n: &fio_nav::Node| gone || distance(n.pos, feet) < PAST;
            if mesh.nodes.get(t.by as usize).is_none_or(past) {
                t.by = NONE;
            }
            (t.to, t.until) = (goal, tick + KEEPS);
            return t.by;
        }
        if mesh.nodes.len() > LARGEST || distance(feet, goal) < NEARBY {
            return NONE;
        }
        let body = nav.bodies[m][usize::from(who.flying)].clone();
        let live = live_of(cx);
        let graph = &nav.ready(m, who.can).graph;
        let keys = graph.held(|k| who.stock.has_key(k));
        let near = |foot, back| nodes_near(&live, cx, graph, (&body, mesh), who, foot, back);
        let most = 1.0 + f64::from(detours) / 100.0;
        let ways = fio_nav::apart::apart(
            graph,
            keys,
            (feet, &near(foot, false)),
            (goal, &near(end, true)),
            most,
        );
        // (Two looks at every node.)
        nav.work = nav.work.saturating_sub(2 * mesh.nodes.len() as u32);
        let Some(first) = ways.first() else {
            return NONE;
        };
        let mut by = NONE;
        if first.length >= LONG && ways.len() > 1 {
            // (A quarter longer: half as often.)
            let often = |length: f64| {
                let short = first.length / length;
                short * short * short
            };
            let things = &cx.world.things;
            let id = things.row(who.monster).map(|r| things.ids[r].to_string());
            let [x, _, z] = feet.map(f64::to_bits);
            let id = format!("{} {x:x} {z:x}", id.unwrap_or_default());
            let all: f64 = ways.iter().map(|w| often(w.length)).sum();
            let mut left = Random::stream(tick, &id).between(0.0, all);
            let drawn = ways.iter().position(|w| {
                left -= often(w.length);
                left < 0.0
            });
            by = match drawn {
                Some(i) if i > 0 => ways[i].by,
                _ => NONE,
            };
        }
        if f.tours.len() >= TOURS {
            f.tours.sort_by_key(|t| t.until);
            f.tours.remove(0);
        }
        let until = tick + KEEPS;
        f.tours.push(Tour {
            to: goal,
            by,
            until,
            on: false,
        });
        by
    }
}

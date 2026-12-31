//! What stands in a monster's way that no mesh knows of: the crates and
//! chairs somebody has put there (Rust only; owner, 2026-12-27).
//!
//! One that `moves_props` knows only of what it has walked into itself. It
//! steps round it where there is room; else it takes it up and throws it out
//! of its way (`fio-sim`'s `monster_physics`), and what nobody could lift it
//! goes another way round, until it has forgotten it, or sees it gone.

use std::collections::HashSet;

use fio_math::Vec3;
use fio_nav::route::{Hop, Search};
use fio_nav::turn::Foot;
use fio_nav::P3;
use fio_world::{Handle, ObjectRef, World};

use super::{live_of, nodes_near, Follow, Nav, Who};
use crate::ai::{pos64, v3, Cx, MonsterAi};
use crate::constants::MONSTER_WALL_MARGIN;

/// How far its middle keeps from the side of one (as they touch).
const OFF: f64 = MONSTER_WALL_MARGIN + 2.0;
/// Ticks it remembers one, how many, and the seconds before it that make it
/// do something about it.
const REMEMBERS: u64 = 1800;
const MOST: usize = 12;
const WAITS: f64 = 0.25;
/// On a mesh with more nodes than this it does not look for a way of its own.
const LARGEST: usize = 5000;

#[derive(Debug)]
pub(crate) struct Stands {
    body: ObjectRef,
    lo: P3,
    hi: P3,
    until: u64,
    /// Seconds it has stood before it.
    held: f64,
    /// It goes another way.
    round: bool,
}

/// How far `p` is into the box (feet at `foot`, `tall`), across the floor
/// from its middle; `None`: it is not.
fn into(b: &[P3; 2], p: P3, tall: f64) -> Option<f64> {
    let over = p[1] < b[1][1] && p[1] + tall > b[0][1];
    let at = |k: usize| p[k] > b[0][k] - OFF && p[k] < b[1][k] + OFF;
    let mid = |k: usize| p[k] - (b[0][k] + b[1][k]) * 0.5;
    (over && at(0) && at(2)).then(|| fio_math::det::hypot(mid(0), mid(2)))
}

/// Whether the way from `a` to `b`, feet, goes through the box.
fn crosses(x: &[P3; 2], a: P3, b: P3) -> bool {
    let (mut from, mut to) = (0.0f64, 1.0f64);
    for k in 0..3 {
        let (lo, hi) = match k {
            1 => (x[0][1] - 90.0, x[1][1] - 1.0),
            _ => (x[0][k] - OFF * 0.5, x[1][k] + OFF * 0.5),
        };
        let d = b[k] - a[k];
        if d.abs() < 1e-6 {
            if a[k] < lo || a[k] > hi {
                return false;
            }
            continue;
        }
        let (p, q) = ((lo - a[k]) / d, (hi - a[k]) / d);
        from = from.max(p.min(q));
        to = to.min(p.max(q));
    }
    from < to
}

/// What bars a step.
pub(super) struct Bars {
    boxes: Vec<[P3; 2]>,
    from: P3,
    tall: f64,
}

impl Bars {
    pub(super) fn none(&self) -> bool {
        self.boxes.is_empty()
    }

    fn feet(&self, to: Vec3) -> P3 {
        [to.x as f64, to.y as f64 - self.tall * 0.5, to.z as f64]
    }

    /// A step to `to` goes into one (out of it is as good as free).
    pub(super) fn stop(&self, to: Vec3) -> bool {
        let to = self.feet(to);
        self.boxes.iter().any(|b| {
            into(b, to, self.tall)
                .is_some_and(|d| into(b, self.from, self.tall).is_none_or(|was| d < was - 1e-3))
        })
    }

    pub(super) fn hold(&self, at: Vec3) -> bool {
        let at = self.feet(at);
        self.boxes.iter().any(|b| into(b, at, self.tall).is_some())
    }

    /// How many steps of 8 units to the side get one past the widest.
    pub(super) fn steps(&self) -> i32 {
        let wide = |b: &[P3; 2]| (b[1][0] - b[0][0]).max(b[1][2] - b[0][2]);
        let most = self.boxes.iter().map(wide).fold(0.0, f64::max);
        ((most + OFF) / 8.0).ceil().min(48.0) as i32
    }
}

impl MonsterAi {
    /// `monster` walks into `body`, which stays where it is.
    /// True: it did not know of it.
    pub fn bumps_into(
        &mut self,
        world: &World,
        monster: Handle,
        body: ObjectRef,
        lo: P3,
        hi: P3,
    ) -> bool {
        let f = self.fact(world, monster);
        let Some(nav) = self.nav.as_ref().filter(|_| f.moves_props && !f.flying) else {
            return false;
        };
        let until = nav.tick + REMEMBERS;
        let all = self.blocks.entry(monster).or_default();
        if let Some(b) = all.iter_mut().find(|b| b.body == body) {
            (b.lo, b.hi, b.until) = (lo, hi, until);
            return false;
        }
        if all.len() >= MOST {
            all.remove(0);
        }
        all.push(Stands {
            body,
            lo,
            hi,
            until,
            held: 0.0,
            round: false,
        });
        true
    }

    /// What `monster` knows to stand about.
    pub fn known(&self, monster: Handle) -> Vec<(Handle, ObjectRef)> {
        let all = self.blocks.get(&monster).into_iter().flatten();
        all.map(|b| (monster, b.body)).collect()
    }

    /// Whether `monster` minds what stands in its way, and could lift it.
    pub fn moves_props(&self, world: &World, monster: Handle) -> (bool, bool) {
        let f = self.fact(world, monster);
        (f.moves_props && !f.flying && self.nav.is_some(), f.human)
    }

    pub fn has_blocks(&self) -> bool {
        !self.blocks.is_empty()
    }

    /// Those that stand before something and get no farther.
    pub fn stand_before(&self) -> Vec<(Handle, ObjectRef)> {
        let mut all: Vec<_> = (self.blocks.iter())
            .flat_map(|(m, b)| b.iter().map(move |b| (*m, b)))
            .filter(|(_, b)| b.held >= WAITS && !b.round)
            .map(|(m, b)| (m, b.body))
            .collect();
        all.sort_unstable();
        all
    }

    /// `monster` cannot lift `body`: another way.
    pub fn goes_round(&mut self, monster: Handle, body: ObjectRef) {
        let all = self.blocks.get_mut(&monster);
        for b in all.into_iter().flatten().filter(|b| b.body == body) {
            b.round = true;
        }
        if let Some(nav) = self.nav.as_mut() {
            let now = nav.tick;
            if let Some(f) = nav.follows.get_mut(&monster) {
                f.look = now;
            }
        }
    }

    /// Forget those that are over, and those near enough to see that `still`
    /// says are not there any more.
    pub fn forget_blocks(
        &mut self,
        world: &World,
        mut still: impl FnMut(ObjectRef, P3, P3) -> bool,
    ) {
        let now = self.nav.as_ref().map_or(u64::MAX, |n| n.tick);
        self.blocks.retain(|m, all| {
            let Some(row) = world.things.row(*m) else {
                return false;
            };
            let p = world.things.pos[row].to_array();
            all.retain(|b| {
                let near = fio_math::det::hypot(p[0] - b.lo[0], p[2] - b.lo[2]) < 500.0;
                b.until > now && (!near || still(b.body, b.lo, b.hi))
            });
            !all.is_empty()
        });
    }

    /// It is taken up, or gone.
    pub fn forget_block(&mut self, monster: Handle, body: ObjectRef) {
        if let Some(all) = self.blocks.get_mut(&monster) {
            all.retain(|b| b.body != body);
        }
    }

    pub(super) fn bars(&self, monster: Handle, here: Vec3, half: f64) -> Bars {
        let all = self.blocks.get(&monster);
        Bars {
            boxes: all.into_iter().flatten().map(|b| [b.lo, b.hi]).collect(),
            from: [here.x as f64, here.y as f64 - half, here.z as f64],
            tall: half * 2.0,
        }
    }

    /// It stands: before what a step to `to` would go into.
    pub(super) fn stands_before(&mut self, monster: Handle, bars: &Bars, to: Vec3, delta: f64) {
        let at = bars.feet(to);
        for b in self.blocks.get_mut(&monster).into_iter().flatten() {
            if into(&[b.lo, b.hi], at, bars.tall).is_some() {
                b.held += delta;
            }
        }
    }

    /// Whether what it goes round is on the straight way from `a` to `b`.
    pub(super) fn crossed(&self, monster: Handle, a: P3, b: P3) -> bool {
        let all = self.blocks.get(&monster).into_iter().flatten();
        all.filter(|x| x.round)
            .any(|x| crosses(&[x.lo, x.hi], a, b))
    }

    /// Its own way, past what it goes round; `None`: nothing to go round, or
    /// there is no other way.
    pub(super) fn own_way(
        &self,
        cx: &Cx,
        nav: &Nav,
        f: &Follow,
        who: Who<'_>,
        foot: Foot,
        end: Foot,
    ) -> Option<(u32, Vec<Hop>)> {
        let mesh = &nav.doc.meshes[f.mesh];
        if mesh.nodes.len() > LARGEST || !(self.blocks.get(&who.monster)?.iter()).any(|b| b.round) {
            return None;
        }
        let at = |i: u32| mesh.nodes[i as usize].pos;
        let shut: HashSet<u32> = (nav.joined[f.mesh].iter().enumerate())
            .filter(|(i, j)| {
                let portal = mesh.links[*i].kind == fio_nav::LinkKind::Portal;
                !portal && j.is_some_and(|(a, b)| self.crossed(who.monster, at(a), at(b)))
            })
            .map(|(i, _)| i as u32)
            .collect();
        let graph = nav.graph_but(f.mesh, who.can, shut);
        let keys = graph.held(|k| who.stock.has_key(k));
        let live = live_of(cx);
        let body = &nav.bodies[f.mesh][usize::from(who.flying)];
        let near = |foot: Foot, back| {
            let mut n = nodes_near(&live, cx, &graph, (body, mesh), who, foot, back);
            n.retain(|n| !self.crossed(who.monster, foot.at, at(n.1)));
            n
        };
        let (ends, mut starts) = (near(end, true), near(foot, false));
        f.untried(&graph, &mut starts, nav.tick, foot.at);
        let mut ways = Search::new(&graph, &ends);
        let mut work = 40_000;
        let first = ways.first(&graph, keys, &starts, &mut work)??;
        Some((first, ways.hops(&graph, first)))
    }

    /// Somebody `monster` is after and has in sight, at most `far` away.
    pub fn foe_in_sight(&self, cx: &Cx, monster: Handle, far: f64) -> Option<P3> {
        let at = self.after(cx.world, monster)?;
        let (from, to) = (pos64(cx.world, monster), pos64(cx.world, at));
        let near = (0..3)
            .map(|k| fio_math::det::powi(from[k] - to[k], 2))
            .sum::<f64>()
            < far * far;
        let sees = || {
            let p = |a: P3| v3(a[0], a[1] + 30.0, a[2]);
            cx.grid.has_line_of_sight(p(from), p(to), true)
        };
        (near && sees()).then_some(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stands_in_the_way_and_what_does_not() {
        let crate_ = [[-30.0, 0.0, 400.0], [30.0, 60.0, 460.0]];
        assert!(crosses(&crate_, [0.0; 3], [0.0, 0.0, 900.0]));
        assert!(!crosses(&crate_, [0.0; 3], [0.0, 0.0, 300.0]));
        assert!(!crosses(&crate_, [200.0, 0.0, 0.0], [200.0, 0.0, 900.0]));
        assert!(!crosses(&crate_, [0.0, 320.0, 0.0], [0.0, 320.0, 900.0]));
        let bars = Bars {
            boxes: vec![crate_],
            from: [0.0, 0.0, 300.0],
            tall: 100.0,
        };
        assert!(bars.stop(v3(0.0, 50.0, 305.0)) && !bars.stop(v3(0.0, 50.0, 295.0)));
        assert!(!bars.stop(v3(-5.0, 50.0, 300.0)));
        assert!(bars.hold(v3(-120.0, 50.0, 420.0)) && !bars.hold(v3(-140.0, 50.0, 420.0)));
    }
}

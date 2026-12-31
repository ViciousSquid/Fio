//! A monster that `moves_props` takes up what it has walked into and cannot
//! get by, and throws it: at whoever it fights, or to where there is room
//! (Rust only; owner, 2026-12-27). It lifts what a player can lift.

use fio_ai::ai::{Cx, MonsterAi};
use fio_math::Vec3;
use fio_physics::rules::HEAVY_MASS;
use fio_world::{Handle, ObjectRef};

use crate::pickups::throw_speed_of;
use crate::props::PropPhysics;

/// Seconds until it is over its head, until it throws it, and how long after
/// that it does not run into it.
const UP: f64 = 0.35;
const THROWS: f64 = 0.5;
const CLEAR: f64 = 0.7;
/// One it stands against so long, and has not moved so far, is in its way.
const LEANS: f64 = 0.4;
const YIELDS: f64 = 40.0;
/// Not touched for so long, it leans on it no more.
const FORGETS: f64 = 1.2;
/// How far about it sees what else is in its way.
const SEES: f64 = 320.0;
/// How far off an enemy is still thrown at.
const AT_MOST: f64 = 900.0;

#[derive(Debug)]
struct Lift {
    monster: Handle,
    body: ObjectRef,
    t: f64,
    /// Its middle, and where it was hung up by, as it was taken.
    was: [f64; 3],
    origin: [f64; 3],
    /// The way it was walking.
    way: [f64; 2],
}

#[derive(Debug)]
struct Lean {
    monster: Handle,
    body: ObjectRef,
    t: f64,
    was: [f64; 3],
    /// Seconds since they last touched.
    off: f64,
}

#[derive(Debug, Default)]
pub(super) struct Lifts {
    all: Vec<Lift>,
    leans: Vec<Lean>,
}

fn v(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}

impl Lifts {
    pub(super) fn busy(&self) -> bool {
        !self.all.is_empty() || !self.leans.is_empty()
    }

    pub(super) fn has(&self, monster: Handle, body: ObjectRef) -> bool {
        self.all
            .iter()
            .any(|l| (l.monster, l.body) == (monster, body))
    }

    /// `monster` walks against the body of `row`.
    pub(super) fn leans(
        &mut self,
        ai: &mut MonsterAi,
        cx: &Cx<'_>,
        physics: &mut PropPhysics,
        row: usize,
        monster: Handle,
    ) {
        if !ai.moves_props(cx.world, monster).0 || debris(cx, physics, row) {
            return;
        }
        let (body, at) = (physics.entity(row), physics.soma.row_centre(row));
        let found = self
            .leans
            .iter()
            .position(|l| (l.monster, l.body) == (monster, body));
        let i = found.unwrap_or_else(|| {
            self.leans.push(Lean {
                monster,
                body,
                t: 0.0,
                was: at,
                off: 0.0,
            });
            self.leans.len() - 1
        });
        let l = &mut self.leans[i];
        l.off = 0.0;
        if fio_math::det::hypot(at[0] - l.was[0], at[2] - l.was[2]) > YIELDS {
            (l.t, l.was) = (0.0, at);
        }
        if l.t >= LEANS || physics.soma.row_state(row).heavy {
            let (lo, hi) = physics.soma.row_box(row);
            if ai.bumps_into(cx.world, monster, body, lo, hi) {
                self.looks_about(ai, cx, physics, monster);
            }
        }
    }

    /// Before the first of them it sees what else it could not lift within
    /// reach: a row of them is not learnt one by one.
    fn looks_about(
        &mut self,
        ai: &mut MonsterAi,
        cx: &Cx<'_>,
        physics: &mut PropPhysics,
        monster: Handle,
    ) {
        let Some(at) = cx.world.things.row(monster) else {
            return;
        };
        let p = cx.world.things.pos[at].to_array();
        let mut rows = Vec::new();
        physics.soma.solid_rows(&mut rows);
        for row in rows {
            let c = physics.soma.row_centre(row);
            let near = fio_math::det::hypot(c[0] - p[0], c[2] - p[2]) < SEES
                && (c[1] - p[1]).abs() < 120.0;
            let minds = near && !light(cx, physics, row) && !debris(cx, physics, row);
            if minds && cx.grid.has_line_of_sight(v(p), v(c), true) {
                let (lo, hi) = physics.soma.row_box(row);
                ai.bumps_into(cx.world, monster, physics.entity(row), lo, hi);
            }
        }
    }

    pub(super) fn pass(
        &mut self,
        ai: &mut MonsterAi,
        cx: &mut Cx<'_>,
        physics: &mut PropPhysics,
        elapsed: f64,
    ) {
        self.leans.retain_mut(|l| {
            (l.t, l.off) = (l.t + elapsed, l.off + elapsed);
            l.off < FORGETS
        });
        if ai.has_blocks() {
            ai.forget_blocks(cx.world, |body, lo, hi| {
                let Some(row) = physics.row_of_body(body) else {
                    return false;
                };
                let (l, h) = physics.soma.row_box(row);
                (0..3).all(|k| (l[k] - lo[k]).abs() < 24.0 && (h[k] - hi[k]).abs() < 24.0)
            });
            for (monster, body) in ai.stand_before() {
                self.takes(ai, cx, physics, monster, body);
            }
        }
        let mut all = std::mem::take(&mut self.all);
        all.retain_mut(|l| {
            l.t += elapsed;
            let row = physics.row_of_body(l.body);
            let alive = cx
                .world
                .things
                .row(l.monster)
                .filter(|_| !super::dead(cx, l.monster));
            let (Some(row), Some(at)) = (row, alive) else {
                if let Some(row) = row {
                    physics.soma.let_go(row, None);
                    physics.soma.blame[row] = false;
                }
                ai.lifting.remove(&l.monster);
                return false;
            };
            if l.t < THROWS {
                let p = cx.world.things.pos[at].to_array();
                let over = [p[0], self::over(ai, cx, physics, row, l.monster, p), p[2]];
                let k = (l.t / UP).min(1.0);
                let k = k * k * (3.0 - 2.0 * k);
                let to = |a: usize| l.origin[a] + (over[a] - l.was[a]) * k;
                physics.soma.hold(row, [to(0), to(1), to(2)], 0.0);
                physics.soma.blame[row] = false;
            } else if physics.soma.is_held(row) {
                let speed = throw_speed_of(physics.soma.row_state(row).mass);
                let from = physics.soma.row_centre(row);
                let [x, z] = whither(ai, cx, l, from);
                physics
                    .soma
                    .let_go(row, Some([x * speed, 0.35 * speed, z * speed]));
                physics.soma.blame[row] = false;
                physics.thrown_by(l.body, l.monster);
                ai.lifting.remove(&l.monster);
            }
            l.t < THROWS + CLEAR
        });
        self.all = all;
    }

    fn takes(
        &mut self,
        ai: &mut MonsterAi,
        cx: &Cx<'_>,
        physics: &mut PropPhysics,
        monster: Handle,
        body: ObjectRef,
    ) {
        let Some(row) = physics.row_of_body(body) else {
            ai.forget_block(monster, body);
            return;
        };
        let light = light(cx, physics, row);
        let hands = ai.moves_props(cx.world, monster).1;
        if !light || !hands || physics.soma.is_held(row) {
            // (And the others like it.)
            for (m, b) in ai.known(monster) {
                let row = physics.row_of_body(b);
                if b == body || row.is_some_and(|r| !self::light(cx, physics, r)) {
                    ai.goes_round(m, b);
                }
            }
            return;
        }
        let (origin, _) = match body {
            ObjectRef::Thing(h) => PropPhysics::placement(cx.world, h),
            _ => (None, None),
        };
        let (Some(origin), Some(at)) = (origin, cx.world.things.row(monster)) else {
            ai.goes_round(monster, body);
            return;
        };
        if ai.lifting.contains(&monster) {
            return;
        }
        let (was, p) = (physics.soma.row_centre(row), cx.world.things.pos[at]);
        let (x, z) = (was[0] - p.x, was[2] - p.z);
        let far = fio_math::det::hypot(x, z).max(1e-6);
        ai.forget_block(monster, body);
        ai.lifting.insert(monster);
        self.all.push(Lift {
            monster,
            body,
            t: 0.0,
            was,
            origin,
            way: [x / far, z / far],
        });
    }
}

/// Whether a player could take up the body of `row`.
fn light(cx: &Cx<'_>, physics: &PropPhysics, row: usize) -> bool {
    let state = physics.soma.row_state(row);
    let thing = match physics.entity(row) {
        ObjectRef::Thing(h) => carried(cx, h),
        ObjectRef::Brush(_) => false,
    };
    thing && !state.heavy && state.mass < HEAVY_MASS && physics.soma.pushable(row)
}

fn carried(cx: &Cx<'_>, h: Handle) -> bool {
    says(cx, h, "carry_enabled")
}

fn says(cx: &Cx<'_>, h: Handle, key: &str) -> bool {
    let things = &cx.world.things;
    (things.row(h)).is_some_and(|r| things.props[r].get(key).is_some_and(|v| v.truthy()))
}

/// Rubble and what is left of somebody is walked through.
fn debris(cx: &Cx<'_>, physics: &PropPhysics, row: usize) -> bool {
    matches!(physics.entity(row), ObjectRef::Thing(h) if says(cx, h, "is_debris"))
}

/// How high its middle is held: over the head, where the ceiling lets it.
fn over(
    ai: &MonsterAi,
    cx: &Cx<'_>,
    physics: &mut PropPhysics,
    row: usize,
    monster: Handle,
    p: [f64; 3],
) -> f64 {
    let (lo, hi) = physics.soma.row_box(row);
    let tall = (hi[1] - lo[1]) * 0.5;
    let head = ai.half_tall(cx.world, monster);
    let high = p[1] + head + tall + 6.0;
    let free = |y: f64| (cx.grid).has_line_of_sight(v(p), v([p[0], y + tall, p[2]]), true);
    match free(high) {
        true => high,
        false => p[1] + 10.0,
    }
}

/// Which way it throws.
fn whither(ai: &MonsterAi, cx: &Cx<'_>, l: &Lift, from: [f64; 3]) -> [f64; 2] {
    if let Some(foe) = ai.foe_in_sight(cx, l.monster, AT_MOST) {
        let (x, z) = (foe[0] - from[0], foe[2] - from[2]);
        let far = fio_math::det::hypot(x, z);
        if far > 1.0 {
            return [x / far, z / far];
        }
    }
    // To the side, or back over its shoulder: where there is most room.
    let [x, z] = l.way;
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let ways = [
        [-z, x],
        [z, -x],
        [(-x - z) * half, (x - z) * half],
        [(z - x) * half, (-x - z) * half],
        [-x, -z],
    ];
    let room = |w: &[f64; 2]| {
        let far = [320.0, 240.0, 160.0, 80.0];
        let free = |d: &f64| {
            let to = [from[0] + w[0] * d, from[1], from[2] + w[1] * d];
            cx.grid.has_line_of_sight(v(from), v(to), true)
        };
        far.into_iter().find(free).unwrap_or(0.0)
    };
    let mut best = (0.0, ways[4]);
    for w in ways {
        let r = room(&w);
        if r > best.0 {
            best = (r, w);
        }
    }
    best.1
}

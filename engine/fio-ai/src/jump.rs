//! Jumping (Rust only; owner, 2027-01-01): a walker with `jumps` (a
//! percentage) hops as a player does with Space and W: as high, pulled down
//! as fast, and forwards all the while, as fast as it runs.
//!
//! It does so in a fight, now and then on its way somewhere, and, whatever
//! the percentage, when it gets nowhere: what stopped it may be low enough.

use fio_math::det;
use fio_physics::constants::JUMP_STRENGTH;
use fio_physics::gravity_volumes::AFFECTS_MONSTERS;
use fio_world::Handle;

use crate::ai::{pos64, set_pos, v3, Cx, MonsterAi};
use crate::constants::MONSTER_MOVE_SPEED;
use crate::facing;
use crate::mindful::luck;
use crate::state::StuckRec;
use crate::terrain;

/// Each makes up its mind once in so many steps, 0.4 s; but one that is not
/// stuck only every other time.
const THINKS: u64 = 24;
/// On its way, with nobody to fight, it jumps so much more seldom.
const ON_ITS_WAY: f64 = 0.3;
/// Of the times it is stuck and thinks of it, it jumps so often.
const STUCK: f64 = 0.7;
/// It keeps so far from the ceiling.
const OVERHEAD: f64 = 4.0;
/// A player's jump gets it so much higher than a walker steps by itself.
const HIGHER: f64 = 12.0;
/// No jump on the spot, against a wall: it gets so much of the way.
const MOST_OF_IT: f64 = 0.6;
/// Which ways one that is stuck tries, off the way it faces, in degrees.
const ASIDE: [f64; 6] = [0.0, 45.0, -45.0, 90.0, -90.0, 135.0];
/// Under so little gravity nobody knows where a jump would end.
const LEAST_GRAVITY: f64 = 300.0;
/// It comes down no deeper than this: who is down there does not come back
/// at once.
const DEEPEST: f64 = 64.0;

impl MonsterAi {
    /// It gets nowhere: on its route, or straight at whom it chases.
    fn gets_nowhere(&self, who: Handle) -> bool {
        let chase = self.chase_stuck.iter().find(|(h, _)| *h == who);
        let own = self.states.get(&who).and_then(|s| s.sidestep.as_ref());
        let held = |r: &StuckRec| r.sidestep > 0;
        self.nav_holds(who) || chase.is_some_and(|(_, r)| held(r)) || own.is_some_and(held)
    }

    /// Those in the air go on, and those that jump now leave the floor.
    pub(crate) fn jump_tick(&mut self, cx: &mut Cx, delta: f64) {
        let tick = self.alerts.tick;
        // (Each thinks in a step of its own: not all at once.)
        let due = |who: &Handle| (tick + u64::from(who.slot) * 7) % THINKS == 0;
        let hops = |who: &Handle| self.states.get(who).is_some_and(|s| s.hop.is_some());
        let all = self.roll.monsters().iter().copied();
        let some: Vec<Handle> = all.filter(|h| due(h) || hops(h)).collect();
        for who in some {
            match self.states.get(&who).map(|s| s.hop) {
                Some(Some([[0.0, _, 0.0], was])) => self.may_jump(cx, who, was, delta),
                Some(Some(hop)) => self.flies_on(cx, who, hop, delta),
                // (A step to see which way it is going.)
                Some(None) if self.wants_to_jump(cx, who, tick) => {
                    let here = pos64(cx.world, who);
                    self.states.get_mut(&who).expect("it has one").hop = Some([[0.0; 3], here]);
                }
                _ => {}
            }
        }
    }

    /// In the air it keeps the way it jumped, as fast as it runs, whatever
    /// else it would do with its feet. `way[1]` is the height its middle is
    /// taken to have before walls: not that of the moment, or it came down
    /// inside something that it cleared only at its highest.
    fn flies_on(&mut self, cx: &mut Cx, who: Handle, [way, was]: [[f64; 3]; 2], delta: f64) {
        let f = self.fact(cx.world, who);
        let [x, y, z] = pos64(cx.world, who);
        let run = MONSTER_MOVE_SPEED * f.speed * delta;
        let shoved = self.knockback.iter().any(|k| k.0 == who);
        let elsewhere = det::hypot(x - was[0], z - was[2]) > 8.0 * run.max(1.0);
        let st = self.states.get_mut(&who).expect("it has one");
        // (It has landed, or something else throws it.)
        if st.vel_y == 0.0 || f.dead || shoved || elsewhere {
            st.hop = None;
            return;
        }
        let mut at = [was[0], y, was[2]];
        let step = v3(way[0] * run, 0.0, way[2] * run);
        if let Some(to) = self.try_step(cx, who, v3(at[0], y.min(way[1]), at[2]), step) {
            at = [f64::from(to.x), y, f64::from(to.z)];
        }
        set_pos(cx.world, who, at);
        self.states.get_mut(&who).expect("it has one").hop = Some([way, at]);
    }

    fn wants_to_jump(&self, cx: &Cx, who: Handle, tick: u64) -> bool {
        let f = self.fact(cx.world, who);
        if f.jumps == 0 || f.dead || f.flying || f.speed <= 0.0 || -cx.gravity < LEAST_GRAVITY {
            return false;
        }
        let Some(st) = self.states.get(&who) else {
            return false;
        };
        let stuck = self.gets_nowhere(who);
        if !stuck && (tick / THINKS + u64::from(who.slot)) % 2 == 0 {
            return false;
        }
        let often = f64::from(f.jumps) / 100.0;
        let chance = match (stuck, st.in_sight) {
            (true, _) => STUCK,
            (false, true) => often,
            (false, false) if f.has_errand => often * ON_ITS_WAY,
            _ => 0.0,
        };
        luck(who, tick) < chance
    }

    /// It jumps the way it went since it was at `was`; one that stands, the
    /// way it faces.
    fn may_jump(&mut self, cx: &mut Cx, who: Handle, was: [f64; 3], delta: f64) {
        let f = self.fact(cx.world, who);
        let pull = -cx.gravity;
        let st = self.states.get_mut(&who).expect("it has one");
        st.hop = None;
        let falls = st.vel_y != 0.0;
        if f.dead || falls || self.leaps(who) || self.lifting.contains(&who) {
            return;
        }
        let (stuck, tick) = (self.gets_nowhere(who), self.alerts.tick);
        let here = pos64(cx.world, who);
        let [x, y, z] = here;
        let half = f.sprite_height / 2.0;
        let pulled = cx.host.gravity_volumes().is_some_and(|v| {
            let g = v.gravity_at(cx.grid, x, y, z, AFFECTS_MONSTERS);
            g.volume.is_some()
        });
        let floor = terrain::ground_under(cx.grid, x, z, y + 10.0).0;
        if pulled || !floor.is_some_and(|g| (y - half - g).abs() < 2.0) {
            return;
        }
        let rise = JUMP_STRENGTH * JUMP_STRENGTH / (2.0 * pull);
        let top = y + half + rise + OVERHEAD;
        // Room over its head.
        let over = |(a, b): (f64, f64)| {
            let (from, to) = (v3(x + a, y, z + b), v3(x + a, top, z + b));
            cx.grid.has_line_of_sight(from, to, true)
        };
        let about = [
            (0.0, 0.0),
            (16.0, 0.0),
            (-16.0, 0.0),
            (0.0, 16.0),
            (0.0, -16.0),
        ];
        if !about.into_iter().all(over) {
            return;
        }
        let far = MONSTER_MOVE_SPEED * f.speed * 2.0 * JUMP_STRENGTH / pull;
        let went = [x - was[0], z - was[2]];
        let walks = det::hypot(went[0], went[1]) > 0.3 * MONSTER_MOVE_SPEED * f.speed * delta;
        let faces = match walks && !stuck {
            true => facing::heading(went[0], went[1]).unwrap_or(f.angle),
            false => f.angle,
        };
        let way = |turn: f64| {
            let angle = (faces + turn).to_radians();
            [det::sin(angle), 0.0, det::cos(angle)]
        };
        // Straight on; and who is stuck and cannot, aside.
        let side = if luck(who, tick + 1) < 0.5 { 1.0 } else { -1.0 };
        let turns: &[f64] = if stuck { &ASIDE } else { &[0.0] };
        let goes = turns.iter().map(|t| way(t * side)).find_map(|w| {
            if stuck && self.lands(cx, who, here, half, w, far, HIGHER) {
                return Some([w[0], y + HIGHER, w[2]]);
            }
            self.lands(cx, who, here, half, w, far, 0.0)
                .then_some([w[0], y, w[2]])
        });
        if let Some(way) = goes {
            let st = self.states.get_mut(&who).expect("it has one");
            // (Off the floor at once: who stands on it is not thrown.)
            st.vel_y = JUMP_STRENGTH - pull * delta;
            st.hop = Some([way, here]);
            set_pos(cx.world, who, [x, y + JUMP_STRENGTH * delta, z]);
        }
    }

    /// Whether a jump `way`, `far`, goes most of the way and comes down on
    /// something, not too deep and not harmful; with its middle `higher`
    /// than it is now, before walls.
    #[allow(clippy::too_many_arguments)]
    fn lands(
        &self,
        cx: &Cx,
        who: Handle,
        [x, y, z]: [f64; 3],
        half: f64,
        way: [f64; 3],
        far: f64,
        higher: f64,
    ) -> bool {
        let mut at = v3(x, y + higher, z);
        let steps = 6;
        for _ in 0..steps {
            let k = far / f64::from(steps);
            // (Along a wall it slides, as it does on foot.)
            let Some(to) = self.try_step(cx, who, at, v3(way[0] * k, 0.0, way[2] * k)) else {
                return false;
            };
            at = to;
            let (x, z) = (f64::from(at.x), f64::from(at.z));
            let floor = terrain::ground_under(cx.grid, x, z, y + higher + 10.0).0;
            if !floor.is_some_and(|g| g > y - half - DEEPEST) {
                return false;
            }
        }
        let went = det::hypot(f64::from(at.x) - x, f64::from(at.z) - z);
        went >= MOST_OF_IT * far
    }
}

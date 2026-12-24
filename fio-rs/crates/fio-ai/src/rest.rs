//! Monsters with nothing to do until something happens, and what may happen.
//!
//! A monster is gone over only while it is on a list of the pace's
//! ([`crate::pace`]). Once a step has found that the next one would do nothing
//! with it, it is taken off: it *rests*. Any write to its record, any move,
//! and its being parked or brought back puts it on again
//! ([`MonsterAi::sync`]). For most that is all that can concern it: one that is
//! hidden, switched off, or waits for its trigger. Three kinds hang on others:
//!
//! * one that sleeps is woken by a player or an enemy who comes near, or by a
//!   noise: [`Sleepers`] is asked who lies near each player that moved, each
//!   monster that moved and each new noise;
//! * a bystander (awake, nobody's enemy, with nowhere to go) stands until the
//!   ground goes, somebody dies or, if it hears, there is a noise;
//! * one that lies dead and has come to rest falls again when the ground goes:
//!   it only rests where nothing that moves is over it, and all of them are
//!   looked at again when what stands still has changed.
//!
//! Whoever is found so goes through the same step as ever, which decides: a
//! list may hold too many, never too few. A debug build goes over the resting
//! ones to see that it does not ([`MonsterAi::check_rest`]).

use fio_physics::SpatialGrid;
use fio_world::Handle;

use crate::ai::{Cx, MonsterAi};
use crate::constants::{ALERTED_HEARING_MULT, MONSTER_SIGHT_RANGE, NOISE_HEARD_SECONDS};
use crate::crowd::{Crowd, Here};
use crate::props::{hostile, Whom};
use crate::roll::{side, Queue, ALLY, NO_SIDE};
use crate::state::MonsterState;

/// How far from its spot what wakes a sleeper can be, and a little.
const WAKES: f64 = MONSTER_SIGHT_RANGE + 1.0;

/// Those asleep that wake on sight.
#[derive(Debug, Default)]
pub(crate) struct Sleepers {
    beds: Crowd,
    /// Of each of the pace's lists, how many that take a side.
    sided: [u32; crate::pace::LISTS],
    /// The list each lies in.
    of: Vec<u8>,
}

impl Sleepers {
    pub fn new() -> Self {
        Sleepers {
            beds: Crowd::new(MONSTER_SIGHT_RANGE),
            ..Default::default()
        }
    }

    pub fn clear(&mut self, rows: usize) {
        self.beds.clear(rows);
        self.sided = Default::default();
        self.of.clear();
        self.of.resize(rows, 0);
    }

    fn put(&mut self, here: Here, list: usize) {
        self.take(here.row as usize);
        self.of[here.row as usize] = list as u8;
        self.sided[list] += u32::from(here.side != NO_SIDE);
        self.beds.put(here);
    }

    pub fn take(&mut self, row: usize) {
        if let Some(&here) = self.beds.get(row) {
            self.sided[usize::from(self.of[row])] -= u32::from(here.side != NO_SIDE);
            self.beds.take(row);
        }
    }

    /// Whether any that takes a side lies in one of `lists`.
    pub fn any_sided(&self, lists: &[usize]) -> bool {
        lists.iter().any(|&list| self.sided[list] != 0)
    }
}

/// What the sleepers were last asked about.
#[derive(Debug, Default)]
pub(crate) struct Stirred {
    players: Vec<fio_math::Vec3>,
    /// Steps since a player moved.
    still: u64,
    noise: u64,
}

/// Dead ones at rest, and the ground they rest on ([`SpatialGrid::ground_stamp`]).
#[derive(Debug, Default)]
pub(crate) struct Laid {
    rows: Vec<u32>,
    ground: u64,
}

impl Laid {
    pub fn clear(&mut self) {
        self.rows.clear();
    }
}

/// Rows, each once.
#[derive(Debug, Default)]
struct Rows {
    rows: Vec<u32>,
    is_in: Vec<bool>,
}

impl Rows {
    fn put(&mut self, row: usize) {
        if self.is_in.len() <= row {
            self.is_in.resize(row + 1, false);
        }
        if !std::mem::replace(&mut self.is_in[row], true) {
            self.rows.push(row as u32);
        }
    }
    fn pop(&mut self) -> Option<usize> {
        let row = self.rows.pop()? as usize;
        self.is_in[row] = false;
        Some(row)
    }
    #[cfg(debug_assertions)]
    fn holds(&self, row: usize) -> bool {
        self.is_in.get(row) == Some(&true)
    }
}

/// Bystanders at rest (some have been stirred since), and those that hear.
#[derive(Debug, Default)]
pub(crate) struct Idle {
    all: Rows,
    hearing: Rows,
}

impl MonsterAi {
    /// Put on their lists the resting ones that something has happened to
    /// since the last step. (After [`MonsterAi::sync`].)
    pub(crate) fn stir(&mut self, cx: &Cx) {
        if self.laid.ground != cx.grid.ground_stamp() {
            self.laid.ground = cx.grid.ground_stamp();
            while let Some(row) = self.laid.rows.pop() {
                self.pace.stir(row as usize);
            }
            self.stir_idle();
        }
        // (A clock of theirs runs while a body lies anywhere.)
        if !self.alerts.bodies.is_empty() {
            self.stir_idle();
        }
        if !self.idle.hearing.rows.is_empty() && cx.host.has_noise(NOISE_HEARD_SECONDS) {
            while let Some(row) = self.idle.hearing.pop() {
                self.pace.stir(row);
            }
        }
        let mut woken = std::mem::take(&mut self.woken);
        woken.clear();
        let beds = &self.sleepers.beds;
        let near = |a: [f64; 3], b: [f64; 3]| {
            let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
            d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= WAKES * WAKES
        };
        // An enemy that came near, or came to be one.
        let sided = self.sleepers.sided.iter().any(|&n| n != 0);
        while let Some(row) = self.roll.pop(Queue::Wake) {
            let Some(h) = self.roll.living.get(row).filter(|h| sided && !h.hidden) else {
                continue;
            };
            let whom = Whom::Monster {
                side: side(h.side),
                non_hostile: h.non_hostile,
            };
            beds.near(h.pos, WAKES, |s| {
                if hostile(side(s.side), whom) && near(s.pos, h.pos) {
                    woken.push(s.row);
                }
            });
        }
        // A player that came near. (Until every sleeper has had its turn since
        // the last of them moved.)
        let now = || {
            let one = [&cx.player].into_iter().filter(|_| cx.players.is_empty());
            one.chain(&cx.players).map(|p| p.pos)
        };
        let moved = !now().eq(self.stirred.players.iter().copied());
        if moved {
            self.stirred.players.clear();
            self.stirred.players.extend(now());
        }
        self.stirred.still = if moved { 0 } else { self.stirred.still + 1 };
        if !beds.is_empty() && self.stirred.still < crate::pace::SLOWEST {
            for p in now() {
                let at = [f64::from(p.x), f64::from(p.y), f64::from(p.z)];
                beds.near(at, WAKES, |s| {
                    if s.side != ALLY && near(s.pos, at) && self.pace.is_due(s.row as usize) {
                        woken.push(s.row);
                    }
                });
            }
        }
        // A noise since the last step.
        if !beds.is_empty() && cx.host.has_noise(NOISE_HEARD_SECONDS) {
            let noise = cx.host.noise_stamp(NOISE_HEARD_SECONDS);
            if noise != self.stirred.noise {
                self.stirred.noise = noise;
                for event in cx.host.noise_events(NOISE_HEARD_SECONDS) {
                    let reach = self.roll.widest_sight * ALERTED_HEARING_MULT * event.loudness;
                    beds.near(event.pos, reach, |s| {
                        if self.roll.fact(s.row as usize).can_hear {
                            woken.push(s.row);
                        }
                    });
                }
            }
        }
        for &row in &woken {
            self.sleepers.take(row as usize);
            self.pace.stir(row as usize);
        }
        self.woken = woken;
    }

    /// The step had nothing to do with the row, nor will the next: it lies
    /// asleep, and wakes on sight.
    pub(crate) fn sleeps(&mut self, row: usize) {
        if let Some(&here) = self.roll.living.get(row) {
            self.sleepers.put(here, self.pace.list_of(row));
            self.table.keeps(row);
            self.pace.rest(row);
        }
    }

    /// It lies dead where it came down, if that is to stay.
    pub(crate) fn lies(&mut self, grid: &SpatialGrid, row: usize, at: [f64; 3]) {
        if !grid.moving_over(at[0], at[2]) {
            self.laid.rows.push(row as u32);
            self.table.keeps(row);
            self.pace.rest(row);
        }
    }

    fn stir_idle(&mut self) {
        while let Some(row) = self.idle.all.pop() {
            self.pace.stir(row);
        }
    }

    /// The end of the step of one that is nobody's enemy: with nowhere to go
    /// and nothing to look into, it stands there until something happens.
    pub(crate) fn stands_idle(&mut self, cx: &Cx, monster: Handle) {
        let Some(row) = self.roll.row(monster) else {
            return;
        };
        if !self.is_idle(cx, row) {
            return;
        }
        if self.fact(cx.world, monster).can_hear {
            self.idle.hearing.put(row);
        }
        self.idle.all.put(row);
        self.table.keeps(row);
        self.pace.rest(row);
    }

    /// Whether a step of the row does nothing, and the next will not either.
    fn is_idle(&self, cx: &Cx, row: usize) -> bool {
        let monster = self.roll.monsters()[row];
        let f = self.fact(cx.world, monster);
        let at = crate::ai::pos64(cx.world, monster);
        let calm = |st: &MonsterState| {
            st.investigation.is_none() && !st.in_sight && (f.flying || st.vel_y == 0.0)
        };
        (f.awake && f.non_hostile && !f.dead)
            && !(f.has_kill || f.seeks || f.is_posted())
            && self.alerts.bodies.is_empty()
            && !(f.can_hear && cx.host.has_noise(NOISE_HEARD_SECONDS))
            && self.gravity.current.is_none()
            && self.states.get(&monster).is_some_and(calm)
            && !cx.grid.moving_over(at[0], at[2])
    }

    /// What rests, rests: of a few rows at a time, whoever wakes on sight has
    /// nobody near.
    #[cfg(debug_assertions)]
    pub(crate) fn check_rest(&self, cx: &Cx, rows: impl Iterator<Item = usize>) {
        for row in rows {
            if self.roll.parked[row] || !self.pace.is_due(row) || self.pace.is_listed(row) {
                continue;
            }
            let (f, t) = (self.roll.fact(row), &cx.world.things);
            let Some(r) = t.row(self.roll.monsters()[row]) else {
                continue;
            };
            if t.is_off(r) || f.dead {
                assert!(!(t.hidden(r) || f.dead) || !(f.has_shooting || f.icon));
                continue;
            }
            if f.awake {
                assert!(self.is_idle(cx, row), "awake, at rest");
                assert!(self.idle.all.holds(row), "awake, where nobody looks");
                continue;
            }
            assert!(
                !f.awake && (f.triggered || f.wake_on_sight),
                "awake, at rest"
            );
            if f.triggered {
                continue;
            }
            assert!(self.sleepers.beds.holds(row), "asleep, where nobody looks");
            let at = crate::ai::pos32(cx.world, self.roll.monsters()[row]);
            // (Of several players it is after one, who may be the further.)
            if cx.players.is_empty() && f.hunts_player() {
                let d = cx.player.pos - at;
                let far = f64::from(crate::ai::gdot(d, d));
                assert!(far > MONSTER_SIGHT_RANGE * MONSTER_SIGHT_RANGE);
            }
            assert_eq!(self.nearest_now(cx.world, row, MONSTER_SIGHT_RANGE), None);
        }
    }
}

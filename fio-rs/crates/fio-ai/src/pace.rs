//! How often each monster thinks, by the tier the streaming gave it, and
//! which of them do in the step at hand.
//!
//! On a streaming map every monster carries a tier (`_sim_tier`):
//!
//! | tier | its step |
//! |---|---|
//! | near | every AI step (30 a second) |
//! | active | one in [`EVERY`]`[1]` (15 a second) |
//! | distant | one in [`EVERY`]`[2]` (5 a second) |
//! | dormant | none: it is parked |
//!
//! A monster that sits a step out is owed its time and gets it all with its
//! next one, so its timers, its walk and its fall take as long as ever. It
//! stays in the table meanwhile: the others see it. Near reaches as far as a
//! monster sees (1024 units), so whatever can fight the player is near.
//!
//! Nobody is asked whether it is their turn. Those that have something to do
//! ([`crate::rest`] has the others) are on lists: one of the near, one of the
//! active for each step in two, one of the distant for each in six. A step
//! takes the three whose turn it is. What a monster is owed follows from the
//! count of steps and when its tier last changed, so sitting out costs
//! nothing either.
//!
//! A parked monster is on none. It is looked at once each time something
//! about it has changed (its shot and its icon are taken down then).
//!
//! Who steps when hangs on the count of steps and the monster's place in the
//! map's order alone. A map that does not stream has no tiers: every monster
//! is near.
//!
//! Python does this only under an overhead camera (`_offscreen_rows`, and
//! `_tick_monsters` without the dormant); here it is always so (PARITY.md).

use fio_world::spatial::{TIER_DORMANT, TIER_NEAR};
use fio_world::{Handle, World};

/// AI steps to each step of a monster: near, active, distant. (Six is
/// Python's `OFFSCREEN_INTERVAL`, a fifth of a second.)
pub const EVERY: [u64; 3] = [1, 2, 6];

/// Within so many steps everybody that is not parked has had its turn.
pub(crate) const SLOWEST: u64 = EVERY[2];

/// The lists: near, active by the step's number in two, distant in six.
pub(crate) const LISTS: usize = 1 + EVERY[1] as usize + EVERY[2] as usize;

type Seen = (u32, bool, u16, u8);

fn seen(world: &World, h: Handle) -> Option<Seen> {
    let t = &world.things;
    let r = t.row(h)?;
    Some((t.revision[r], t.is_away(r), t.flags[r], t.tier[r]))
}

#[derive(Clone, Copy, Debug)]
struct One {
    tier: u8,
    /// The tier it was given since: it goes by that from the next step on.
    to: u8,
    listed: bool,
    /// The step from which on it goes by `tier`,
    since: i64,
    /// and the last it took before that.
    last: i64,
    /// Parked: its record's revision, whether the record was away, its flags
    /// and its tier column when it was last looked at.
    seen: Option<Seen>,
    /// The last step it was gone over in, and how many steps' time that one
    /// covered, itself with them.
    stepped: i64,
    turns: u32,
}

/// The pace of each monster of the roll, by its row.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    of: Vec<One>,
    /// Rows to go over, by whose turn it is; each in order.
    lists: [Vec<u32>; LISTS],
    /// The parked ones to look at, and those of the step at hand.
    looks: Vec<u32>,
    looked: Vec<u32>,
    /// The step (as `next`) in which who is not parked was last other than
    /// before; one that was parked counts for the step that looks at it.
    pub others: i64,
    /// Those given another tier since the last step.
    turned: Vec<u32>,
    /// Everybody that is not parked steps every time
    /// (`MonsterAi::same_pace`).
    same: bool,
    /// The time of one AI step.
    step: f64,
    /// AI steps taken so far: the next one's number, and in a step its own
    /// and one.
    pub next: i64,
}

impl crate::MonsterAi {
    /// Whether the monster `h` is parked and the last step found it as it is
    /// now: what a step does to a parked one is done.
    pub fn at_rest(&self, world: &World, h: Handle) -> bool {
        let one = self.roll.row(h).map(|row| &self.pace.of[row]);
        one.is_some_and(|one| one.seen.is_some() && one.seen == seen(world, h))
    }

    /// How many AI steps' time the last step of the table's `row` covered: 1
    /// for a near monster, and for one that sat it out (what moved it then
    /// was not its own walking). What it walked, it walked in that.
    pub fn strides(&self, row: usize) -> f64 {
        match self.pace.steps_now(row) {
            true => f64::from(self.pace.of[row].turns),
            false => 1.0,
        }
    }
}

impl Pace {
    /// A step of `delta` begins; `same`: at the same pace for all.
    pub fn begin(&mut self, delta: f64, same: bool) {
        if same != self.same {
            for row in 0..self.of.len() {
                let last = self.last_turn(row, self.next);
                let one = &mut self.of[row];
                (one.since, one.last) = (self.next, last);
            }
            self.same = same;
            for row in self
                .lists
                .iter_mut()
                .flat_map(std::mem::take)
                .collect::<Vec<_>>()
            {
                self.of[row as usize].listed = false;
                self.stir(row as usize);
            }
        }
        let mut others = !self.looked.is_empty();
        while let Some(row) = self.turned.pop() {
            others |= self.of[row as usize].tier >= TIER_DORMANT;
            self.turn(row as usize);
        }
        self.step = delta;
        self.next += 1;
        if others {
            self.others = self.next;
        }
        self.looked.clear();
    }

    fn every(&self, tier: u8) -> i64 {
        match self.same || tier >= TIER_DORMANT {
            true => 1,
            false => EVERY[usize::from(tier)] as i64,
        }
    }

    /// The last step before number `before` that the row took, or would have
    /// had there been anything to do.
    fn last_turn(&self, row: usize, before: i64) -> i64 {
        let one = &self.of[row];
        let turn = before - 1 - (before - 1 + row as i64).rem_euclid(self.every(one.tier));
        if turn >= one.since {
            turn
        } else {
            one.last
        }
    }

    /// Whether the step at hand is one of the row's, if it is not parked.
    pub fn is_due(&self, row: usize) -> bool {
        (self.next - 1 + row as i64) % self.every(self.of[row].tier) == 0
    }

    /// The list a row of its tier is on.
    pub fn list_of(&self, row: usize) -> usize {
        let every = self.every(self.of[row].tier);
        let turn = (-(row as i64)).rem_euclid(every) as usize;
        match every {
            1 => 0,
            2 => 1 + turn,
            _ => 3 + turn,
        }
    }

    /// The lists whose turn the step at hand is.
    pub fn turns_now(&self) -> [usize; 3] {
        let of = |every: u64| (self.next - 1).rem_euclid(every as i64) as usize;
        [0, 1 + of(EVERY[1]), 3 + of(EVERY[2])]
    }

    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub fn is_listed(&self, row: usize) -> bool {
        self.of[row].listed
    }

    /// There may be something to do with the row again.
    pub fn stir(&mut self, row: usize) {
        if self.of[row].listed || self.of[row].tier >= TIER_DORMANT {
            return;
        }
        self.of[row].listed = true;
        let list = self.list_of(row);
        let list = &mut self.lists[list];
        let row = row as u32;
        match list.last() {
            Some(&last) if last > row => {
                let at = list.partition_point(|&r| r < row);
                list.insert(at, row);
            }
            _ => list.push(row),
        }
    }

    /// There is nothing to do with it until it is stirred.
    pub fn rest(&mut self, row: usize) {
        if std::mem::take(&mut self.of[row].listed) {
            let list = self.list_of(row);
            let list = &mut self.lists[list];
            let at = list.binary_search(&(row as u32)).expect("listed");
            list.remove(at);
        }
    }

    /// The row was written to, moved, parked or brought back; `tier` is what
    /// it goes by from the next step on. (One parked and brought back between
    /// two steps never was.)
    pub fn changed(&mut self, row: usize, tier: u8) {
        self.of[row].to = tier;
        if self.of[row].tier != tier {
            self.turned.push(row as u32);
        }
        if tier >= TIER_DORMANT {
            self.looks.push(row as u32);
        }
        self.stir(row);
    }

    /// The row goes by the tier it was given.
    fn turn(&mut self, row: usize) {
        let One { tier: was, to, .. } = self.of[row];
        if was == to {
            return;
        }
        self.rest(row);
        // (Nothing is owed for being parked.)
        let last = match was >= TIER_DORMANT {
            true => self.next - 1,
            false => self.last_turn(row, self.next),
        };
        let one = &mut self.of[row];
        (one.tier, one.since, one.last) = (to, self.next, last);
        one.seen = None;
        self.stir(row);
    }

    /// The rows of the step at hand, in order, into `out`: again, if somebody
    /// was stirred since. The parked ones to look at are with them if they are
    /// hidden: then they are tidied up.
    pub fn choose(&mut self, world: &World, monsters: &[Handle], out: &mut Vec<u32>) {
        out.clear();
        for list in self.turns_now() {
            out.extend_from_slice(&self.lists[list]);
        }
        let near_only = out.len() == self.lists[0].len();
        self.looked.append(&mut self.looks);
        self.looked.sort_unstable();
        self.looked.dedup();
        for &row in &self.looked {
            let one = &mut self.of[row as usize];
            if one.tier < TIER_DORMANT {
                continue; // (back since)
            }
            if one.since < self.next - 1 {
                self.others = self.next; // (written to where it is parked)
            }
            let h = monsters[row as usize];
            one.seen = seen(world, h);
            let r = world.things.row(h);
            if r.is_some_and(|r| world.things.hidden(r)) {
                out.push(row);
            }
        }
        if !(near_only && self.looked.is_empty()) {
            out.sort_unstable();
        }
        let now = self.next - 1;
        for &row in &*out {
            self.of[row as usize].turns = self.turns_of(row as usize);
            self.of[row as usize].stepped = now;
        }
    }

    /// How many steps' time a step now covers, itself with them.
    fn turns_of(&self, row: usize) -> u32 {
        match self.of[row].tier >= TIER_DORMANT {
            true => 1,
            false => (self.next - 1 - self.last_turn(row, self.next - 1)) as u32,
        }
    }

    /// Whether the row is one of the step at hand (between two, of the last).
    pub fn steps_now(&self, row: usize) -> bool {
        self.of[row].stepped == self.next - 1
    }

    /// The time the row's step covers.
    pub fn delta(&self, row: usize) -> f64 {
        f64::from(self.of[row].turns) * self.step
    }

    /// A game's code walked the monster of `row` this step: it is not owed
    /// this one, but still those it sat out before.
    pub fn walked(&mut self, row: usize) {
        if self.of[row].tier < TIER_DORMANT {
            let turns = i64::from(self.turns_of(row));
            let one = &mut self.of[row];
            (one.since, one.last) = (self.next, self.next - turns);
        }
    }

    /// How many AI steps' time `delta` is, for what is counted in steps.
    pub fn steps(&self, delta: f64) -> i64 {
        match delta == self.step {
            true => 1,
            false => ((delta / self.step).round() as i64).max(1),
        }
    }

    /// From the first step again, nothing owed to anybody.
    pub fn restart(&mut self) {
        self.next = 0;
        for one in &mut self.of {
            (one.since, one.last, one.stepped) = (0, -1, i64::MIN);
        }
    }

    /// Monsters came or went; `from`: the row each had. What is known of
    /// them goes with them.
    pub fn follow(&mut self, from: &[Option<usize>]) {
        let next = self.next;
        let new = One {
            tier: TIER_NEAR,
            to: TIER_NEAR,
            listed: false,
            since: next,
            last: next - 1,
            seen: None,
            stepped: i64::MIN,
            turns: 1,
        };
        let kept = |&was: &Option<usize>| {
            let was = was?;
            Some(One {
                listed: false,
                since: next,
                last: self.last_turn(was, next),
                ..self.of[was]
            })
        };
        self.of = from.iter().map(|was| kept(was).unwrap_or(new)).collect();
        self.lists.iter_mut().for_each(Vec::clear);
        self.looks.clear();
        self.looked.clear();
        self.turned.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MonsterAi;
    use fio_json::Value;
    use fio_world::spatial::NO_TIER;
    use fio_world::store::Parked;

    const STEP: f64 = 1.0 / 30.0;

    fn world(tiers: &[Option<u8>]) -> (World, Vec<Handle>) {
        let thing = |i| {
            format!(r#"{{"type": "monster", "pos": [{i}, 0, 0], "properties": {{"id": "m{i}"}}}}"#)
        };
        let things: Vec<String> = (0..tiers.len()).map(thing).collect();
        let level = format!(r#"{{"brushes": [], "things": [{}]}}"#, things.join(","));
        let mut world = World::from_level(&fio_json::parse(&level).unwrap()).unwrap();
        for (r, tier) in tiers.iter().enumerate() {
            stamp(&mut world, r, *tier);
        }
        let monsters = (0..tiers.len()).map(|r| world.things.handle(r)).collect();
        (world, monsters)
    }

    /// As the streaming does it: a dormant one is parked.
    fn stamp(world: &mut World, r: usize, tier: Option<u8>) {
        let dormant = tier == Some(TIER_DORMANT);
        world.park_things([r], if dormant { Parked::Thing } else { Parked::No });
        world.set_tier(r, tier.unwrap_or(NO_TIER));
    }

    /// The rows of the next step.
    fn next(ai: &mut MonsterAi, world: &mut World) -> Vec<usize> {
        ai.refresh(world);
        ai.pace.begin(STEP, false);
        let mut steps = Vec::new();
        ai.pace.choose(world, ai.roll.monsters(), &mut steps);
        // (Asked again in the same step it says the same.)
        let mut again = Vec::new();
        ai.pace.choose(world, ai.roll.monsters(), &mut again);
        assert_eq!(steps, again);
        steps.iter().map(|&row| row as usize).collect()
    }

    /// Steps taken and time given, by monster, over `ticks` AI steps.
    fn run(ai: &mut MonsterAi, world: &mut World, ticks: std::ops::Range<u64>) -> Vec<(u32, f64)> {
        let n = world.things.len();
        let mut had = vec![(0, 0.0); n];
        for _ in ticks {
            let steps = next(ai, world);
            for row in 0..n {
                assert_eq!(steps.contains(&row), ai.pace.steps_now(row));
            }
            for row in steps {
                had[row].0 += 1;
                had[row].1 += ai.pace.delta(row);
            }
        }
        had
    }

    #[test]
    fn each_tier_has_its_pace_and_loses_no_time() {
        let (mut world, _) = world(&[None, Some(0), Some(1), Some(1), Some(2), Some(2), Some(3)]);
        let had = run(&mut MonsterAi::new(), &mut world, 0..600);
        let steps: Vec<u32> = had.iter().map(|m| m.0).collect();
        assert_eq!(steps, [600, 600, 300, 300, 100, 100, 1]);
        for m in &had[..6] {
            assert!((m.1 - 20.0).abs() <= 6.0 * STEP, "{m:?}");
        }
    }

    #[test]
    fn with_no_tiers_nobody_sits_and_the_time_is_the_steps_own() {
        let (mut world, monsters) = world(&[None; 5]);
        let mut ai = MonsterAi::new();
        for _ in 0..20 {
            assert_eq!(next(&mut ai, &mut world), [0, 1, 2, 3, 4]);
            assert_eq!(ai.monsters(), monsters);
            assert!((0..5).all(|row| ai.pace.delta(row) == STEP));
        }
    }

    #[test]
    fn a_parked_monster_is_looked_at_again_only_when_it_is_written_to() {
        let (mut world, monsters) = world(&[Some(3), Some(0)]);
        let mut ai = MonsterAi::new();
        assert_eq!(next(&mut ai, &mut world), [0, 1], "a last look");
        assert_eq!(next(&mut ai, &mut world), [1]);
        assert!(ai.at_rest(&world, monsters[0]) && !ai.at_rest(&world, monsters[1]));
        world.set_thing_property(monsters[0], "is_shooting", Value::Bool(true));
        assert!(!ai.at_rest(&world, monsters[0]));
        assert_eq!(next(&mut ai, &mut world), [0, 1]);
        assert_eq!(next(&mut ai, &mut world), [1]);
        // Shown while it is parked: still it does nothing.
        world.set_thing_property(monsters[0], "hidden", Value::Bool(false));
        assert_eq!(next(&mut ai, &mut world), [0, 1]);
        assert_eq!(next(&mut ai, &mut world), [1]);
        // Unparked, and near: at once, with no time owed.
        stamp(&mut world, 0, Some(TIER_NEAR));
        assert_eq!(next(&mut ai, &mut world), [0, 1]);
        assert!((0..2).all(|row| ai.pace.delta(row) == STEP));
    }

    #[test]
    fn one_that_comes_near_steps_at_once_with_what_it_is_owed() {
        let (mut world, _) = world(&[Some(2)]);
        let mut ai = MonsterAi::new();
        for tick in 0..4 {
            assert_eq!(next(&mut ai, &mut world).is_empty(), tick > 0);
        }
        stamp(&mut world, 0, Some(TIER_NEAR));
        // (Another monster comes meanwhile: what this one is owed stays.)
        let other =
            fio_json::parse(r#"{"type": "monster", "pos": [9, 0, 0], "properties": {}}"#).unwrap();
        world.add_thing_record(other.as_object().unwrap());
        assert_eq!(next(&mut ai, &mut world), [0, 1]);
        assert!((ai.pace.delta(0) - 4.0 * STEP).abs() < 1e-12);
    }

    #[test]
    fn what_a_game_walked_is_not_walked_again() {
        let (mut world, _) = world(&[Some(2)]);
        let mut ai = MonsterAi::new();
        // It steps at 0 and sits 1 to 5, walked by a game at 3, 4 and 5.
        for tick in 0..7 {
            assert_eq!(next(&mut ai, &mut world).is_empty(), tick % 6 != 0);
            if (3..6).contains(&tick) {
                ai.pace.walked(0);
            }
        }
        assert_eq!(ai.pace.of[0].turns, 3, "steps 1 and 2, and this one");
        assert_eq!(ai.pace.steps(ai.pace.delta(0)), 3);
    }

    /// One at rest is not gone over, is owed no more than one that stepped
    /// each time, and is back at its turn when something happens to it.
    #[test]
    fn one_at_rest_costs_no_step_and_keeps_its_turn() {
        let (mut world, monsters) = world(&[Some(2), Some(2)]);
        let mut ai = MonsterAi::new();
        assert_eq!(next(&mut ai, &mut world), [0]);
        ai.pace.rest(0);
        for tick in 1..20 {
            let want: &[usize] = if tick % 6 == 5 { &[1] } else { &[] };
            assert_eq!(next(&mut ai, &mut world), want);
        }
        world.set_thing_property(monsters[0], "note", Value::Int(1));
        for _ in 20..24 {
            assert_eq!(next(&mut ai, &mut world).contains(&0), false);
        }
        assert_eq!(next(&mut ai, &mut world), [0]);
        assert_eq!(ai.pace.of[0].turns, 6);
    }
}

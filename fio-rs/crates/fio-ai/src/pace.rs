//! How often each monster thinks, by the tier the streaming gave it.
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
//! A parked monster is not even read: it leaves the pass once it has been
//! looked at as it now stands (its shot and its icon are taken down then),
//! and is looked at again only when its record is written to. Who is parked
//! is known from step to step: those the World's journal names are looked at
//! again ([`News`]), and no others.
//!
//! Who steps when hangs on the count of steps and the monster's place in the
//! map's order alone. A map that does not stream has no tiers: every monster
//! is near.
//!
//! Python does this only under an overhead camera (`_offscreen_rows`, and
//! `_tick_monsters` without the dormant); here it is always so (PARITY.md).

use std::collections::HashMap;

use fio_world::spatial::{NO_TIER, TIER_DORMANT, TIER_NEAR};
use fio_world::store::thing_flags;
use fio_world::{Handle, World};

/// AI steps to each step of a monster: near, active, distant. (Six is
/// Python's `OFFSCREEN_INTERVAL`, a fifth of a second.)
pub const EVERY: [u64; 3] = [1, 2, 6];

type Seen = (u32, bool, u16, u8);

/// What whoever keeps the list of monsters knows to have happened to them
/// since the last step ([`MonsterAi::news`](crate::MonsterAi)): from the
/// World's journal, so that nobody goes over them to find out.
#[derive(Clone, Debug, Default)]
pub struct News {
    /// Names the list: another number is another list.
    pub list: u64,
    /// The places in the list of those written to, parked, brought back or
    /// given another tier; one may come twice.
    pub places: Vec<u32>,
    /// More happened than was kept: look at them all.
    pub all: bool,
}

fn seen(world: &World, h: Handle) -> Option<Seen> {
    let t = &world.things;
    let r = t.row(h)?;
    let off = t.flags[r] & (thing_flags::HIDDEN | thing_flags::DISABLED);
    Some((t.revision[r], t.is_away(r), off, t.tier[r]))
}

#[derive(Clone, Copy, Debug, Default)]
struct One {
    /// Its record's revision, whether the record was away, whether it was
    /// hidden or disabled and its tier column when `tier` was read.
    seen: Option<Seen>,
    tier: u8,
    /// Steps it has sat out.
    owed: u32,
    /// It is among [`Pace::live`].
    live: bool,
}

/// The pace of each monster, and this step's rows.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    /// Every monster of the map, and what is known of it.
    monsters: Vec<Handle>,
    of: Vec<One>,
    /// The number of that list ([`News::list`]).
    list: Option<u64>,
    /// The places of those not parked, ascending.
    live: Vec<u32>,
    /// Scratch: the places to look at again, and of them the parked ones,
    /// which this step takes with it.
    look: Vec<u32>,
    once: Vec<u32>,
    /// By row of the pass: its monster's place in the map's order, which the
    /// others' being parked does not change.
    pub place: Vec<u32>,
    /// By row of the pass: how many steps' time its own covers, this one
    /// with it.
    turns: Vec<u32>,
    /// By row of the pass: that time.
    pub delta: Vec<f64>,
    /// By row of the pass: it does not step.
    pub sits: Vec<bool>,
    /// Whether any row sits.
    pub any_sits: bool,
    /// All that are not parked step every time (`MonsterAi::same_pace`).
    pub same: bool,
    /// The time of one AI step.
    step: f64,
    /// AI steps chosen for so far.
    tick: u64,
}

impl crate::MonsterAi {
    /// Those of `monsters` (every monster of the map, in its order) that the
    /// last pass was about, and its table holds: not the parked ones. All of
    /// them, if they are not the monsters it was given.
    pub fn about<'a>(&'a self, monsters: &'a [Handle]) -> &'a [Handle] {
        let same = match (&self.news, self.pace.list) {
            (Some(news), Some(list)) => news.list == list,
            _ => self.pace.monsters == monsters,
        };
        match same {
            true => &self.tick_monsters,
            false => monsters,
        }
    }

    /// Whether the monster `h`, the map's `i`th, is parked and the last step
    /// found it as it is now: what a step does to a parked one is done.
    pub fn at_rest(&self, world: &World, i: usize, h: Handle) -> bool {
        self.pace.monsters.get(i) == Some(&h)
            && self.pace.of[i].tier >= TIER_DORMANT
            && self.pace.of[i].seen == seen(world, h)
    }

    /// How many AI steps' time the last step of the table's `row` covered: 1
    /// for a near monster, and for one that sat it out (what moved it then
    /// was not its own walking). What it walked, it walked in that.
    pub fn strides(&self, row: usize) -> f64 {
        match (self.pace.turns.get(row), self.pace.sits.get(row)) {
            (Some(&turns), Some(false)) => f64::from(turns),
            _ => 1.0,
        }
    }
}

impl Pace {
    /// This step's monsters into `out`, of `monsters` (the map's order).
    /// `all`: the parked ones too, whatever is known of them. `delta`: the
    /// time of one step. `news`: which of them changed (`None`: nobody says,
    /// and all are looked at).
    pub fn choose(
        &mut self,
        world: &World,
        monsters: &[Handle],
        delta: f64,
        all: bool,
        news: Option<&News>,
        out: &mut Vec<Handle>,
    ) {
        let list = news.map(|n| n.list);
        let same = match (list, self.list) {
            (Some(now), Some(was)) => now == was,
            _ => self.monsters == monsters,
        };
        if !same {
            self.follow(monsters);
        }
        self.list = list;
        self.look.clear();
        match news {
            Some(n) if same && !all && !n.all => {
                self.look.extend_from_slice(&n.places);
                self.look.sort_unstable();
                self.look.dedup();
                #[cfg(debug_assertions)]
                fio_prof::tally::aside(|| self.check(world, monsters));
            }
            _ => self.look.extend(0..monsters.len() as u32),
        }
        self.look_again(world, all);
        out.clear();
        self.place.clear();
        self.turns.clear();
        self.delta.clear();
        self.sits.clear();
        (self.any_sits, self.step) = (false, delta);
        let tick = self.tick;
        self.tick += 1;
        fio_prof::tally::rows(self.live.len() + self.once.len());
        // Both lists are in the map's order, and no place is in both.
        let mut once = self.once.iter().copied().peekable();
        let mut live = self.live.iter().copied().peekable();
        loop {
            let parked = match (once.peek(), live.peek()) {
                (Some(o), Some(l)) => o < l,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            let place = if parked { once.next() } else { live.next() };
            let i = place.expect("peeked") as usize;
            let (one, h) = (&mut self.of[i], monsters[i]);
            let sits = if parked {
                // Its last look: hidden, it is only tidied up.
                let t = &world.things;
                !t.row(h).is_some_and(|r| t.hidden(r))
            } else {
                !self.same && (tick + i as u64) % EVERY[usize::from(one.tier)] != 0
            };
            // (Nothing is owed for being parked.)
            let turns = if parked { 1 } else { one.owed + 1 };
            one.owed = if sits && !parked { turns } else { 0 };
            out.push(h);
            self.place.push(i as u32);
            self.turns.push(turns);
            self.delta.push(f64::from(turns) * delta);
            self.sits.push(sits);
            self.any_sits |= sits;
        }
    }

    /// The monsters of `look` as they are now: which are live, and which of
    /// the parked ones this step has to take with it (`all`: every one).
    fn look_again(&mut self, world: &World, all: bool) {
        fio_prof::tally::rows(self.look.len());
        self.once.clear();
        for &i in &self.look {
            let (one, h) = (&mut self.of[i as usize], self.monsters[i as usize]);
            let now = seen(world, h);
            let known = one.seen == now && now.is_some();
            if !known {
                one.seen = now;
                one.tier = match now {
                    Some((_, true, ..)) => TIER_DORMANT,
                    Some((.., NO_TIER)) | None => TIER_NEAR,
                    Some((.., tier)) => tier,
                };
            }
            let live = one.tier < TIER_DORMANT;
            if !live && (!known || all) {
                self.once.push(i);
            }
            if live != one.live {
                one.live = live;
                match self.live.binary_search(&i) {
                    Err(at) if live => self.live.insert(at, i),
                    Ok(at) if !live => drop(self.live.remove(at)),
                    _ => unreachable!("a monster's place among the live ones"),
                }
            }
        }
    }

    /// Those the news does not name are as they were.
    #[cfg(debug_assertions)]
    fn check(&self, world: &World, monsters: &[Handle]) {
        assert!(self.monsters == monsters, "another list by the same number");
        for (i, one) in self.of.iter().enumerate() {
            let told = self.look.binary_search(&(i as u32)).is_ok();
            assert!(
                told || one.seen == seen(world, monsters[i]),
                "a monster changed and the journal did not say so"
            );
        }
    }

    /// A game's code walked the monster of `row` this step: it is not owed
    /// this one, but still those it sat out before.
    pub fn walked(&mut self, row: usize) {
        let one = &mut self.of[self.place[row] as usize];
        if one.tier < TIER_DORMANT {
            one.owed = self.turns[row] - 1;
        }
    }

    /// How many AI steps' time `delta` is, for what is counted in steps.
    pub fn steps(&self, delta: f64) -> i64 {
        match delta == self.step {
            true => 1,
            false => ((delta / self.step).round() as i64).max(1),
        }
    }

    /// Monsters came or went: what is known of the others goes with them.
    fn follow(&mut self, monsters: &[Handle]) {
        let had: HashMap<Handle, One> = self.monsters.drain(..).zip(self.of.drain(..)).collect();
        self.of.extend(
            monsters
                .iter()
                .map(|h| had.get(h).copied().unwrap_or_default()),
        );
        self.monsters.extend_from_slice(monsters);
        self.live.clear();
        let live = self.of.iter().zip(0..).filter(|(one, _)| one.live);
        self.live.extend(live.map(|(_, i)| i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::Value;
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

    /// Steps taken and time given, by monster, over `ticks` AI steps.
    fn run(
        pace: &mut Pace,
        world: &World,
        monsters: &[Handle],
        ticks: std::ops::Range<u64>,
    ) -> Vec<(u32, f64)> {
        let mut out = Vec::new();
        let mut had = vec![(0, 0.0); monsters.len()];
        for tick in ticks {
            pace.choose(world, monsters, STEP, tick == 0, None, &mut out);
            assert_eq!((out.len(), out.len()), (pace.delta.len(), pace.sits.len()));
            assert_eq!(pace.any_sits, pace.sits.contains(&true));
            for (row, h) in out.iter().enumerate().filter(|(row, _)| !pace.sits[*row]) {
                let i = monsters.iter().position(|m| m == h).unwrap();
                had[i].0 += 1;
                had[i].1 += pace.delta[row];
            }
        }
        had
    }

    #[test]
    fn each_tier_has_its_pace_and_loses_no_time() {
        let (world, monsters) =
            world(&[None, Some(0), Some(1), Some(1), Some(2), Some(2), Some(3)]);
        let had = run(&mut Pace::default(), &world, &monsters, 0..600);
        let steps: Vec<u32> = had.iter().map(|m| m.0).collect();
        assert_eq!(steps, [600, 600, 300, 300, 100, 100, 1]);
        for m in &had[..6] {
            assert!((m.1 - 20.0).abs() <= 6.0 * STEP, "{m:?}");
        }
    }

    #[test]
    fn with_no_tiers_nobody_sits_and_the_time_is_the_steps_own() {
        let (world, monsters) = world(&[None; 5]);
        let (mut pace, mut out) = (Pace::default(), Vec::new());
        for _ in 0..20 {
            pace.choose(&world, &monsters, STEP, false, None, &mut out);
            assert_eq!(out, monsters);
            assert!(!pace.any_sits && pace.delta.iter().all(|&d| d == STEP));
        }
    }

    #[test]
    fn a_parked_monster_is_looked_at_again_only_when_it_is_written_to() {
        let (mut world, monsters) = world(&[Some(3), Some(0)]);
        let (mut pace, mut out) = (Pace::default(), Vec::new());
        let mut rows = |world: &World| {
            pace.choose(world, &monsters, STEP, false, None, &mut out);
            (out.len(), pace.sits.contains(&true))
        };
        assert_eq!(rows(&world), (2, false), "a last look");
        assert_eq!(rows(&world), (1, false));
        world.set_thing_property(monsters[0], "is_shooting", Value::Bool(true));
        assert_eq!(rows(&world), (2, false));
        assert_eq!(rows(&world), (1, false));
        // Shown while it is parked: still it does nothing.
        world.set_thing_property(monsters[0], "hidden", Value::Bool(false));
        assert_eq!(rows(&world), (2, false));
        assert_eq!(rows(&world), (1, false));
        // Unparked, and near: at once, with no time owed.
        stamp(&mut world, 0, Some(TIER_NEAR));
        assert_eq!(rows(&world), (2, false));
        assert!(pace.delta.iter().all(|&d| d == STEP));
    }

    #[test]
    fn one_that_comes_near_steps_at_once_with_what_it_is_owed() {
        let (mut world, monsters) = world(&[Some(2)]);
        let (mut pace, mut out) = (Pace::default(), Vec::new());
        for tick in 0..4 {
            pace.choose(&world, &monsters, STEP, false, None, &mut out);
            assert_eq!(pace.sits[0], tick > 0);
        }
        stamp(&mut world, 0, Some(TIER_NEAR));
        // (Another monster comes meanwhile: what this one is owed stays.)
        let other =
            fio_json::parse(r#"{"type": "monster", "pos": [9, 0, 0], "properties": {}}"#).unwrap();
        let more = [
            monsters[0],
            world.add_thing_record(other.as_object().unwrap()),
        ];
        pace.choose(&world, &more, STEP, false, None, &mut out);
        assert!(!pace.sits[0] && (pace.delta[0] - 4.0 * STEP).abs() < 1e-12);
    }

    #[test]
    fn what_a_game_walked_is_not_walked_again() {
        let (world, monsters) = world(&[Some(2)]);
        let (mut pace, mut out) = (Pace::default(), Vec::new());
        // It steps at 0 and sits 1 to 5, walked by a game at 3, 4 and 5.
        for tick in 0..7 {
            pace.choose(&world, &monsters, STEP, false, None, &mut out);
            assert_eq!(pace.sits[0], tick % 6 != 0);
            if (3..6).contains(&tick) {
                pace.walked(0);
            }
        }
        assert_eq!(pace.turns, [3], "steps 1 and 2, and this one");
        assert_eq!(pace.steps(pace.delta[0]), 3);
    }
}

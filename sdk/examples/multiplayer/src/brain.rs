//! What the bots want. This runs in a helper, on another core: it knows only
//! what the job tells it, and speaks of bots and supplies by their places in
//! the lists the game keeps.
//!
//! It thinks in this order:
//!
//! 1. [`must`], a small tree of what is no question: the flag goes home, and
//!    who cannot win a fight and knows where to mend gets out of it.
//! 2. The rest is weighed ([`choose`]). Nothing there is plainly so or not
//!    so: a bot is hurt, or an enemy near, to a degree from 0 to 1. Each thing
//!    it could do gets a worth from those, and it does what is worth most.
//!
//! What its chances in a fight are ([`odds`]) is worked out, and counts in
//! both. All it goes by is what that bot knows, sees or has heard.

use crate::rules::Rules;

/// A bot that is alive, as it is now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bot {
    /// Its place in the list of fighters.
    pub who: u8,
    /// What it has besides the pistol: [`SHOTGUN`], [`ROCKETS`].
    pub arms: u8,
    pub at: P3,
    pub health: f32,
    pub ammo: f32,
    /// What the rocket launcher shoots, counted apart.
    pub rockets: f32,
    /// How far the nearest enemy it sees or hears is, or [`f32::MAX`].
    pub enemy: f32,
    /// How far the place is where it last knew an enemy to be that it now
    /// sees no more, or [`f32::MAX`].
    pub trail: f32,
    /// How much it has it in for the one of these two, 0 to 1.
    pub grudge: f32,
    /// The share of its shots that meet.
    pub aim: f32,
    /// Enemies it sees, and friends.
    pub foes: u8,
    pub mates: u8,
    /// From 0, timid, to 1.
    pub nerve: f32,
    /// It stays by its own flag rather than going for the other.
    pub guard: bool,
    /// It has its mouth where others have a pistol.
    pub flies: bool,
    /// The share of its spit that hits from where its enemy is, as it has
    /// learned; a pistol's gets there.
    pub spit: f32,
    /// It has Haste, and so has the enemy it knows of.
    pub hasty: bool,
    pub foe_hasty: bool,
    /// The same of Rage.
    pub raging: bool,
    pub foe_raging: bool,
    pub task: Task,
    /// How far away what its task is about is.
    pub task_far: f32,
    pub wants: Want,
}

pub type P3 = [f32; 3];

pub const SHOTGUN: u8 = 1;
pub const ROCKETS: u8 = 2;

/// What its team has for it to do; the game says so, as it knows the flags.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(u8)]
pub enum Task {
    #[default]
    None,
    /// It has their flag: home with it.
    Carry,
    /// Its own lies about: touch it.
    Recover,
    /// Somebody has its own flag: after them.
    Chase,
    /// To their flag.
    Take,
    /// By its own flag.
    Guard,
    /// Somebody has its own flag, and one of its side theirs: neither can
    /// win until one of the two falls, so after the thief, all of them.
    Break,
}

impl Task {
    const ALL: [Task; 7] = [
        Task::None,
        Task::Carry,
        Task::Recover,
        Task::Chase,
        Task::Take,
        Task::Guard,
        Task::Break,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Want {
    /// To fight; to look where an enemy was; or, with nothing to go by, to
    /// look round.
    #[default]
    Fight,
    /// To do its task.
    Task,
    /// To fetch the supply at this place in the list.
    Supply(u8),
    /// To the busy place at this place in the list, to meet somebody.
    Prowl(u8),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Health,
    Ammo,
    Shotgun,
    /// The launcher.
    Rockets,
    /// Twice as fast, in walking and in shooting, for a few seconds.
    Haste,
    /// More for the launcher.
    Reload,
    /// Three times the damage, for a few seconds.
    Rage,
    /// Sml health: five more, over the most there is as well.
    Small,
}

impl Kind {
    const ALL: [Kind; 8] = [
        Kind::Health,
        Kind::Ammo,
        Kind::Shotgun,
        Kind::Rockets,
        Kind::Haste,
        Kind::Reload,
        Kind::Rage,
        Kind::Small,
    ];
}

/// A supply the bot has come across and thinks is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Supply {
    pub which: u8,
    pub kind: Kind,
    pub at: P3,
    /// How busy it is there, 0 to 1.
    pub heat: f32,
}

/// A busy place, by the heat map that Fio keeps of the navigation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Busy {
    pub at: P3,
    pub heat: f32,
    /// How well it may go there for this bot, 0 to 1 ([`crate::lessons`]).
    pub chance: f32,
}

/// 0 up to `from`, 1 from `to` on, and evenly between.
fn rises(v: f32, from: f32, to: f32) -> f32 {
    ((v - from) / (to - from)).clamp(0.0, 1.0)
}

/// 1 up to `from`, 0 from `to` on.
fn falls(v: f32, from: f32, to: f32) -> f32 {
    1.0 - rises(v, from, to)
}

fn distance(a: P3, b: P3) -> f32 {
    let d: f32 = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum();
    d.sqrt()
}

/// What the rules come to together: each says a worth, and how much it holds.
fn weigh(rules: &[(f32, f32)]) -> f32 {
    let all: f32 = rules.iter().map(|r| r.0).sum();
    if all > 0.0 {
        rules.iter().map(|r| r.0 * r.1).sum::<f32>() / all
    } else {
        0.0
    }
}

fn hurt(bot: &Bot, is: &Rules) -> f32 {
    // (The timid one minds at 80, the sure one at 45.)
    falls(bot.health, 20.0, is.hurt_from - 50.0 * bot.nerve)
}

// The three weapons, 0 to 1 at a distance. Which one is in its hand the
// monster's AI sees to, for each shot; here is what it means for where to go.

/// Weak, but it reaches far and never runs out. The mouth of one that flies is
/// its pistol.
const PISTOL: f32 = 0.35;

/// Its pellets spread: terrible from near, a waste from afar.
fn shotgun(far: f32) -> f32 {
    0.2 + 0.8 * falls(far, 320.0, 1000.0)
}

/// The most of all, but slow enough to step out of the way of, and from near
/// its blast would hurt who fired it.
fn rockets(far: f32) -> f32 {
    rises(far, 200.0, 300.0) * 0.9
}

impl Bot {
    /// It has the weapon, and shots for it.
    fn can(&self, arm: u8) -> bool {
        let shots = if arm == ROCKETS {
            self.rockets
        } else {
            self.ammo
        };
        self.arms & arm != 0 && shots >= 1.0
    }
}

/// The best it can do at `far` with what it has, and shots for.
fn power(bot: &Bot, far: f32) -> f32 {
    let with = |arm, power| if bot.can(arm) { power } else { 0.0 };
    PISTOL
        .max(with(SHOTGUN, shotgun(far)))
        .max(with(ROCKETS, rockets(far)))
}

/// What a shot at `far` does with the best it has, and how often such a one
/// meets who tries to get out of its way.
fn blow(bot: &Bot, far: f32) -> (f32, f32) {
    let mut best = match bot.flies {
        true => (17.0, bot.spit),
        false => (17.0, 1.0),
    };
    let other = [
        (bot.can(SHOTGUN), 75.0 * shotgun(far), 1.0),
        // (In no hurry: seen coming, the more so from afar.)
        (bot.can(ROCKETS) && far > 200.0, 150.0, 0.5),
    ];
    for (_, damage, meets) in other.into_iter().filter(|o| o.0) {
        if damage * meets > best.0 * best.1 {
            best = (damage, meets);
        }
    }
    best
}

/// What Rage does to the damage somebody does.
pub const RAGE: f32 = 3.0;

/// The chance that it lands as many hits as it takes to win before as many
/// have landed on it: the race to so many, as the dice have it.
pub fn odds(bot: &Bot, is: &Rules) -> f32 {
    let (damage, meets) = blow(bot, bot.enemy);
    let times = |raging| if raging { RAGE } else { 1.0 };
    let needs = (100.0 / (damage * times(bot.raging))).ceil() as u32;
    let theirs = is.their_damage * times(bot.foe_raging);
    let stands = (bot.health / theirs).ceil().max(1.0) as u32;
    // (Who has Haste shoots twice while the other shoots once.)
    let twice = |is| if is { 2.0 } else { 1.0 };
    let mine = bot.aim * meets * twice(bot.hasty);
    let sides = f32::from(bot.foes.max(1)) / (1.0 + f32::from(bot.mates));
    let theirs = is.their_aim * sides * twice(bot.foe_hasty);
    let next = f64::from(mine / (mine + theirs).max(1e-3));
    fio_dice::probability::at_least(needs, needs + stands - 1, next) as f32
}

/// The odds it takes a fight at: a timid one wants better than even, a sure
/// one far less, and who has it in for somebody less still.
fn dares(bot: &Bot, is: &Rules) -> f32 {
    is.flees_at - 0.35 * bot.nerve - 0.15 * bot.grudge
}

fn fight(bot: &Bot, is: &Rules) -> f32 {
    let hurt = hurt(bot, is);
    let bad = falls(odds(bot, is), 0.1, dares(bot, is).max(0.15) + 0.1);
    // Whoever is in reach of what it has is near: with rockets that is far.
    let reach = is.fight_far + 400.0 * rises(power(bot, bot.enemy), 0.5, 0.9);
    let near = falls(bot.enemy, 350.0, reach);
    let strong = power(bot, bot.enemy);
    // Somebody was there a moment ago.
    let trail = falls(bot.trail, 300.0, is.trail_far).min(1.0 - near);
    // (Haste and Rage do not last: they are made use of.)
    let ill = 0.2 * bot.grudge
        + if bot.hasty || bot.raging {
            is.hasty
        } else {
            0.0
        };
    // Who is on the way to a flag does not run after all they once saw: far
    // apart, no flag would ever be got to.
    let after = match bot.task {
        Task::Take => is.trail * is.trail_raid,
        _ => is.trail,
    } + 2.0 * ill;
    weigh(&[
        (
            near.min(1.0 - hurt),
            is.fight + is.fight_armed * strong + ill,
        ),
        (near.min(hurt), is.fight_hurt + 0.3 * bot.nerve + ill),
        (near.min(bad), 0.3 * bot.nerve + ill),
        (trail.min(1.0 - hurt), after),
        // (Nobody in sight. Where it is busy, there is more to find.)
        (1.0 - near - trail, 0.12),
    ])
}

fn task(bot: &Bot, is: &Rules) -> f32 {
    let there = falls(bot.task_far, 150.0, 1200.0);
    let quick = if bot.hasty { is.hasty } else { 0.0 };
    quick.min(f32::from(bot.task != Task::None))
        + match bot.task {
            Task::None => 0.0,
            // (No question: [`must`].)
            Task::Carry => 2.0,
            Task::Recover => is.recover + 0.4 * there,
            Task::Chase => is.chase + if bot.guard { 0.15 } else { 0.0 } + 0.2 * there,
            // The last few steps are run, whoever is about.
            Task::Take => is.take + 0.2 * there + 0.4 * falls(bot.task_far, 100.0, 400.0),
            Task::Guard => is.guard,
            Task::Break => is.thief + 0.2 * there,
        }
}

fn supply(bot: &Bot, supply: &Supply, seen: &[P3], is: &Rules) -> f32 {
    // One for near and one for far go well together; either is a lot better
    // than the pistol.
    let wants = |this, other| match bot.arms {
        arms if arms & this != 0 => 0.0,
        arms if arms & other != 0 => is.second_weapon,
        _ => is.first_weapon,
    };
    let more = |arm| if bot.arms & arm != 0 { is.ammo } else { 0.15 };
    let far = distance(bot.at, supply.at);
    let need = match supply.kind {
        Kind::Health => (is.health * hurt(bot, is)).max(is.top_up * falls(bot.health, 50.0, 100.0)),
        // The pistol needs none: without the weapon for them they are for
        // later. (A box of rockets is three, which is a lot.)
        Kind::Ammo => more(SHOTGUN) * falls(bot.ammo, 2.0, 14.0),
        Kind::Reload => more(ROCKETS) * falls(bot.rockets, 1.0, 10.0),
        Kind::Shotgun => wants(SHOTGUN, ROCKETS),
        Kind::Rockets => wants(ROCKETS, SHOTGUN),
        // Good for anybody at any time, but for who has it.
        Kind::Haste if bot.hasty => 0.0,
        Kind::Rage if bot.raging => 0.0,
        Kind::Haste | Kind::Rage => is.haste,
        // A trifle, for who is whole too: taken in passing, never gone far for.
        Kind::Small => SMALL * falls(bot.health, 100.0, 120.0) * falls(far, 200.0, 800.0),
    };
    // Somebody it sees will be there first.
    let late = seen.iter().any(|o| distance(*o, supply.at) < far * 0.7);
    // Where many pass is no place to mend, the less so for a timid one.
    let watched = supply.heat.min(hurt(bot, is)) * (is.watched - 0.3 * bot.nerve).max(0.0);
    let near = 0.3 + 0.7 * falls(far, 200.0, is.fetch_far);
    need * near * (1.0 - watched) * if late { is.late } else { 1.0 }
}

/// Who sees nobody goes where somebody is likely to be. The bots learn that:
/// at first no place is warm, and it is worth less than anything.
fn prowl(bot: &Bot, busy: &Busy, seen: &[P3], is: &Rules) -> f32 {
    let calm = rises(bot.enemy, 350.0, 900.0).min(1.0 - hurt(bot, is));
    let far = distance(bot.at, busy.at);
    // There, it goes on to another.
    let away = rises(far, 120.0, 500.0);
    // The hottest is for the sure ones.
    let likes = busy.heat.min(0.45 + 0.55 * bot.nerve);
    // Somebody is there already, it sees: one place each.
    let taken = seen.iter().any(|o| distance(*o, busy.at) < 300.0);
    let near = 0.5 + 0.5 * falls(far, 400.0, 4000.0);
    let pays = is.prowl + is.prowl_won * busy.chance;
    calm.min(away) * likes * pays * near * if taken { 0.7 } else { 1.0 }
}

/// What Sml health is worth from near.
const SMALL: f32 = 0.35;

/// With this much health or less there is nothing it wants more than to mend.
const NEXT_TO_DEAD: f32 = 20.0;

fn nearest_health(bot: &Bot, supplies: &[Supply]) -> Option<(f32, u8)> {
    let mends = supplies.iter().filter(|s| s.kind == Kind::Health);
    let mends = mends.map(|s| (distance(bot.at, s.at), s.which));
    mends.min_by(|a, b| a.0.total_cmp(&b.0))
}

/// What there is no weighing about; `None`: nothing now.
fn must(bot: &Bot, supplies: &[Supply], busy: &[Busy], seen: &[P3], is: &Rules) -> Option<Want> {
    // It has their flag: home with it. Nobody else can.
    if bot.task == Task::Carry {
        return Some(Want::Task);
    }
    // The last few steps to a flag are run, whoever is about.
    if matches!(bot.task, Task::Take | Task::Recover) && bot.task_far < 150.0 {
        return Some(Want::Task);
    }
    // Neither side can win while both flags are away: after the thief.
    if bot.task == Task::Break && bot.enemy > 600.0 {
        return Some(Want::Task);
    }
    // Next to dead: out of it whatever its odds, to the nearest health it
    // knows of, however far; else away from whoever is about, to look for some.
    if bot.health <= NEXT_TO_DEAD {
        let near = nearest_health(bot, supplies).map(|n| Want::Supply(n.1));
        return near.or_else(|| {
            let clear = |b: &Busy| {
                let near = seen.iter().map(|o| distance(*o, b.at));
                near.fold(f32::MAX, f32::min).min(distance(bot.at, b.at))
            };
            let all = (0..).zip(busy).filter(|_| bot.enemy < 1500.0);
            all.max_by(|a, b| clear(a.1).total_cmp(&clear(b.1)))
                .map(|(i, _)| Want::Prowl(i))
        });
    }
    // It is hurt, would lose, and knows where to mend: out of it.
    if bot.enemy < 900.0 && hurt(bot, is) > is.flees_hurt && odds(bot, is) < dares(bot, is) {
        return nearest_health(bot, supplies)
            .filter(|n| n.0 < is.flees_far)
            .map(|n| Want::Supply(n.1));
    }
    None
}

/// `seen`: where those are that it sees or hears.
pub fn choose(bot: &Bot, supplies: &[Supply], busy: &[Busy], seen: &[P3], is: &Rules) -> Want {
    if let Some(want) = must(bot, supplies, busy, seen, is) {
        return want;
    }
    let own = [(fight(bot, is), Want::Fight), (task(bot, is), Want::Task)];
    let fetch = supplies
        .iter()
        .map(|s| (supply(bot, s, seen, is), Want::Supply(s.which)));
    let roam = (0..).zip(busy);
    let roam = roam.map(|(i, b)| (prowl(bot, b, seen, is), Want::Prowl(i)));
    let mut best = (0.0, Want::Fight);
    for (mut worth, want) in own.into_iter().chain(fetch).chain(roam) {
        if want == bot.wants {
            worth *= is.sticks;
        }
        if worth > best.0 {
            best = (worth, want);
        }
    }
    best.1
}

// The job and its answer, as bytes.

const NUMBERS: usize = 13;
const BOT: usize = 7 + 4 * NUMBERS;
const SUPPLY: usize = 2 + 4 * 4;
const BUSY: usize = 4 * 5;
const SEEN: usize = 4 * 3;
const FIGHT: u8 = u8::MAX;
const TASK: u8 = u8::MAX - 1;
/// So many busy places can be told of, and so many supplies.
pub const MOST_BUSY: usize = 8;
const PROWL: u8 = TASK - MOST_BUSY as u8;
pub const MOST_SUPPLIES: usize = PROWL as usize;

impl Want {
    pub fn byte(self) -> u8 {
        match self {
            Want::Fight => FIGHT,
            Want::Task => TASK,
            Want::Prowl(which) => PROWL + which,
            Want::Supply(which) => which,
        }
    }

    pub fn of(byte: u8) -> Want {
        match byte {
            FIGHT => Want::Fight,
            TASK => Want::Task,
            PROWL.. => Want::Prowl(byte - PROWL),
            which => Want::Supply(which),
        }
    }
}

fn numbers<const N: usize>(bytes: &[u8]) -> [f32; N] {
    std::array::from_fn(|i| f32::from_le_bytes(std::array::from_fn(|k| bytes[i * 4 + k])))
}

/// A bot, and what it knows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Case {
    pub bot: Bot,
    pub supplies: Vec<Supply>,
    pub busy: Vec<Busy>,
    pub seen: Vec<P3>,
}

/// The numbers two kinds of bots go by, first: every other bot has the second.
pub fn job(rules: &[Rules; 2], cases: &[Case]) -> Vec<u8> {
    let numbers = rules.iter().flat_map(Rules::numbers);
    let mut job: Vec<u8> = numbers.flat_map(f32::to_le_bytes).collect();
    for c in cases {
        let b = &c.bot;
        let sizes = [c.supplies.len(), c.busy.len(), c.seen.len()];
        job.extend(sizes.map(|n| n as u8));
        job.extend([b.who, b.arms, b.foes, b.mates]);
        let is = [
            b.guard,
            b.flies,
            b.hasty,
            b.foe_hasty,
            b.raging,
            b.foe_raging,
        ];
        let is = (0..).zip(is).map(|(n, is)| u8::from(is) << n).sum();
        job.extend([is, b.task as u8, b.wants.byte()]);
        let [x, y, z] = b.at;
        let more = [
            b.enemy, b.trail, b.grudge, b.aim, b.nerve, b.task_far, b.spit,
        ];
        for n in [x, y, z, b.health, b.ammo, b.rockets].iter().chain(&more) {
            job.extend(n.to_le_bytes());
        }
        for s in &c.supplies {
            job.extend([s.which, s.kind as u8]);
            let [x, y, z] = s.at;
            job.extend([x, y, z, s.heat].iter().flat_map(|n| n.to_le_bytes()));
        }
        for b in &c.busy {
            let [x, y, z] = b.at;
            let all = [x, y, z, b.heat, b.chance];
            job.extend(all.iter().flat_map(|n| n.to_le_bytes()));
        }
        for at in &c.seen {
            job.extend(at.iter().flat_map(|n| n.to_le_bytes()));
        }
    }
    job
}

/// The first case of a job, and the rest of it.
fn case(job: &[u8]) -> (Case, &[u8]) {
    let (sizes, rest) = job.split_at(3);
    let [supplies, busy, seen] = [0, 1, 2].map(|i| usize::from(sizes[i]));
    let (b, rest) = rest.split_at(BOT);
    let (supplies, rest) = rest.split_at(supplies * SUPPLY);
    let (busy, rest) = rest.split_at(busy * BUSY);
    let (seen, rest) = rest.split_at(seen * SEEN);
    let [x, y, z, health, ammo, rockets, enemy, trail, grudge, aim, nerve, task_far, spit] =
        numbers(&b[7..]);
    let bot = Bot {
        who: b[0],
        arms: b[1],
        foes: b[2],
        mates: b[3],
        guard: b[4] & 1 != 0,
        flies: b[4] & 2 != 0,
        hasty: b[4] & 4 != 0,
        foe_hasty: b[4] & 8 != 0,
        raging: b[4] & 16 != 0,
        foe_raging: b[4] & 32 != 0,
        task: Task::ALL[usize::from(b[5])],
        wants: Want::of(b[6]),
        at: [x, y, z],
        health,
        ammo,
        rockets,
        enemy,
        trail,
        grudge,
        aim,
        nerve,
        task_far,
        spit,
    };
    let supply = |s: &[u8]| {
        let [x, y, z, heat] = numbers(&s[2..]);
        Supply {
            which: s[0],
            kind: Kind::ALL[usize::from(s[1])],
            at: [x, y, z],
            heat,
        }
    };
    let place = |b: &[u8]| {
        let [x, y, z, heat, chance] = numbers(b);
        Busy {
            at: [x, y, z],
            heat,
            chance,
        }
    };
    let case = Case {
        bot,
        supplies: supplies.chunks_exact(SUPPLY).map(supply).collect(),
        busy: busy.chunks_exact(BUSY).map(place).collect(),
        seen: seen.chunks_exact(SEEN).map(numbers).collect(),
    };
    (case, rest)
}

/// In the helper: who wants what, two bytes for each bot.
pub fn think(job: &[u8]) -> Vec<u8> {
    let size = 4 * Rules::COUNT;
    let rules = [0, size].map(|at| Rules::of(numbers(&job[at..])));
    let mut job = &job[2 * size..];
    let mut answer = Vec::new();
    while !job.is_empty() {
        let (c, rest) = case(job);
        let want = choose(
            &c.bot,
            &c.supplies,
            &c.busy,
            &c.seen,
            &rules[usize::from(c.bot.who % 2)],
        );
        answer.extend([c.bot.who, want.byte()]);
        job = rest;
    }
    answer
}

pub fn answer(bytes: &[u8]) -> impl Iterator<Item = (usize, Want)> + '_ {
    bytes
        .chunks_exact(2)
        .map(|b| (usize::from(b[0]), Want::of(b[1])))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table these tests were written by. How far a bot goes before it
    /// gives up a fight is for the training to find, and moves with each one
    /// (`brain.txt`): what an answer near such a line should be is asked by
    /// these numbers, which stay ([`by_tried`]). All else is asked of those it
    /// is shipped with.
    const TRIED: &str = "\
        fight 0.64\nfight_armed 0.11\nfight_hurt 0.37\nfight_far 930\ntrail 0.69\n\
        trail_far 2220\ntrail_raid 0.3\nhurt_from 93\nflees_at 0.57\nflees_hurt 0.45\n\
        flees_far 900\ntheir_aim 0.68\ntheir_damage 40\nhealth 0.99\ntop_up 0.46\nammo 0.6\n\
        first_weapon 0.73\nsecond_weapon 0.38\nfetch_far 1530\nlate 0.4\nwatched 0.48\n\
        haste 1.1\nhasty 0.3\nprowl 0.17\nprowl_won 0.3\ntake 0.46\nchase 0.51\n\
        recover 0.71\nguard 0.23\nthief 0.65\nsticks 1.3\n";

    std::thread_local! {
        static BY: std::cell::Cell<Option<Rules>> = const { std::cell::Cell::new(None) };
    }

    fn rules() -> Rules {
        BY.get().unwrap_or_default()
    }

    /// What `asks` says by [`TRIED`].
    fn by_tried<T>(asks: impl FnOnce() -> T) -> T {
        let mut tried = Rules::default();
        assert!(tried.read(TRIED).is_empty());
        BY.set(Some(tried));
        let said = asks();
        BY.set(None);
        said
    }

    fn odds(bot: &Bot) -> f32 {
        super::odds(bot, &rules())
    }

    fn dares(bot: &Bot) -> f32 {
        super::dares(bot, &rules())
    }

    fn fight(bot: &Bot) -> f32 {
        super::fight(bot, &rules())
    }

    fn supply(bot: &Bot, supply: &Supply, seen: &[P3]) -> f32 {
        super::supply(bot, supply, seen, &rules())
    }

    fn must(bot: &Bot, supplies: &[Supply]) -> Option<Want> {
        super::must(bot, supplies, &[], &[], &rules())
    }

    #[test]
    fn next_to_dead_it_runs_for_health_whatever_its_odds() {
        let hurt = |health| Bot {
            health,
            enemy: 200.0,
            nerve: 1.0,
            grudge: 1.0,
            arms: SHOTGUN | ROCKETS,
            ..bot()
        };
        let far = Supply {
            at: [4000.0, 0.0, 0.0],
            ..HEALTH
        };
        assert_eq!(choose(&hurt(20.0), &[far], &[], &[]), Want::Supply(4));
        assert_eq!(choose(&hurt(90.0), &[far], &[], &[]), Want::Fight);
        // It knows of none: away from who is there, not towards them.
        let place = |x| Busy {
            at: [x, 0.0, 0.0],
            heat: 0.5,
            chance: 0.5,
        };
        let busy = [place(300.0), place(-900.0)];
        let foe = [[200.0, 0.0, 0.0]];
        assert_eq!(choose(&hurt(20.0), &[], &busy, &foe), Want::Prowl(1));
        // The flag in its hands still goes home.
        let carries = Bot {
            task: Task::Carry,
            ..hurt(10.0)
        };
        assert_eq!(choose(&carries, &[far], &[], &[]), Want::Task);
    }

    fn choose(bot: &Bot, supplies: &[Supply], busy: &[Busy], seen: &[P3]) -> Want {
        super::choose(bot, supplies, busy, seen, &rules())
    }

    fn job(cases: &[Case]) -> Vec<u8> {
        super::job(&[rules(); 2], cases)
    }

    fn bot() -> Bot {
        Bot {
            health: 100.0,
            ammo: 20.0,
            rockets: 10.0,
            enemy: f32::MAX,
            trail: f32::MAX,
            aim: 0.8,
            nerve: 0.5,
            arms: SHOTGUN,
            task_far: f32::MAX,
            ..Bot::default()
        }
    }

    const HEALTH: Supply = Supply {
        which: 4,
        kind: Kind::Health,
        at: [300.0, 0.0, 0.0],
        heat: 0.0,
    };
    const WEAPON: Supply = Supply {
        which: 9,
        kind: Kind::Shotgun,
        at: [0.0, 0.0, 400.0],
        heat: 0.0,
    };

    #[test]
    fn it_mends_when_hurt_arms_when_safe_and_fights_when_well() {
        let bots = [
            Bot {
                who: 0,
                health: 20.0,
                enemy: 300.0,
                foes: 1,
                ..bot()
            },
            Bot {
                who: 1,
                arms: 0,
                ..bot()
            },
            Bot {
                who: 2,
                enemy: 300.0,
                foes: 1,
                ..bot()
            },
        ];
        let cases = bots.map(|bot| Case {
            bot,
            supplies: vec![HEALTH, WEAPON],
            ..Case::default()
        });
        let wants: Vec<_> = answer(&think(&job(&cases))).collect();
        assert_eq!(
            wants,
            [(0, Want::Supply(4)), (1, Want::Supply(9)), (2, Want::Fight)]
        );
    }

    #[test]
    fn it_takes_sml_health_in_passing_and_med_health_when_hurt() {
        let small = |x| Supply {
            which: 7,
            kind: Kind::Small,
            at: [x, 0.0, 0.0],
            heat: 0.0,
        };
        let has = |health| Bot { health, ..bot() };
        let goes = |health, x| {
            let (small, far) = (
                small(x),
                Supply {
                    at: [-600.0, 0.0, 0.0],
                    ..HEALTH
                },
            );
            let case = Case {
                bot: has(health),
                supplies: vec![small, far],
                ..Case::default()
            };
            answer(&think(&job(&[case]))).next().unwrap().1
        };
        // Whole, near it and with nobody about; not from afar, nor with no
        // room for it.
        assert_eq!(goes(100.0, 250.0), Want::Supply(7));
        assert_eq!(goes(100.0, 900.0), Want::Fight);
        assert_eq!(goes(120.0, 250.0), Want::Fight);
        // Hurt, the other kind though it is farther.
        for health in [10.0, 30.0, 50.0] {
            assert_eq!(goes(health, 250.0), Want::Supply(4), "{health}");
        }
        // It does not leave a fight for it.
        let meets = Bot {
            enemy: 300.0,
            foes: 1,
            ..bot()
        };
        assert_eq!(choose(&meets, &[small(250.0)], &[], &[]), Want::Fight);
    }

    #[test]
    fn it_wants_haste_makes_use_of_it_and_minds_who_has_it() {
        let haste = Supply {
            which: 6,
            kind: Kind::Haste,
            at: [0.0, 0.0, -400.0],
            heat: 0.0,
        };
        let calm = Bot {
            arms: 0,
            health: 80.0,
            ..bot()
        };
        // Rather than a weapon as near, or a scratch mended; not twice.
        let near = Supply {
            at: [400.0, 0.0, 0.0],
            ..HEALTH
        };
        let goes = |hasty| choose(&Bot { hasty, ..calm }, &[haste, WEAPON, near], &[], &[]);
        let gone_for = by_tried(|| [goes(false), goes(true)]);
        assert_eq!(gone_for, [Want::Supply(6), Want::Supply(9)]);
        assert_eq!(goes(true), Want::Supply(9));
        // With an enemy before it, it fights: more so with Haste.
        let meets = Bot {
            enemy: 500.0,
            foes: 1,
            health: 60.0,
            ..bot()
        };
        let quick = Bot {
            hasty: true,
            ..meets
        };
        let slow = Bot {
            foe_hasty: true,
            ..meets
        };
        assert!(odds(&quick) > odds(&meets));
        assert!(odds(&slow) < odds(&meets));
        assert!(fight(&quick) > fight(&meets) && fight(&meets) >= fight(&slow));
        // Hurt, it gets away from one who has it sooner.
        let hurt = |foe_hasty| Bot {
            enemy: 500.0,
            foes: 1,
            health: 50.0,
            nerve: 0.2,
            foe_hasty,
            ..bot()
        };
        let gets_out = by_tried(|| must(&hurt(true), &[HEALTH]));
        assert_eq!(gets_out, Some(Want::Supply(4)));
        // And a flag is gone for with it that is let be without.
        let flag = |hasty| Bot {
            task: Task::Take,
            task_far: 900.0,
            hasty,
            ..bot()
        };
        let is = Rules::default();
        assert!(task(&flag(true), &is) > task(&flag(false), &is) + 0.2);
        assert_eq!(
            task(
                &Bot {
                    hasty: true,
                    ..bot()
                },
                &is
            ),
            0.0
        );
    }

    #[test]
    fn it_knows_its_weapons() {
        let with = |arms, ammo| Bot {
            arms,
            ammo,
            rockets: ammo,
            ..bot()
        };
        // Near: the shotgun. Far: rockets. Without shots: the pistol.
        assert!(power(&with(SHOTGUN, 9.0), 150.0) > power(&with(ROCKETS, 9.0), 150.0));
        assert!(power(&with(ROCKETS, 9.0), 900.0) > power(&with(SHOTGUN, 9.0), 900.0));
        for far in [150.0, 900.0] {
            assert_eq!(power(&with(SHOTGUN | ROCKETS, 0.0), far), PISTOL);
            assert_eq!(
                power(&with(ROCKETS, 9.0), 150.0),
                PISTOL,
                "not in its own face"
            );
        }
        // A flyer's mouth is its pistol, near and far.
        let flyer = Bot {
            flies: true,
            ..with(0, 9.0)
        };
        assert!([150.0, 900.0]
            .iter()
            .all(|far| power(&flyer, *far) == PISTOL));
        // What it makes of a fight goes by how much of its spit hits: all of
        // it, and it is as good as a pistol.
        let of = |bot: Bot, spit| {
            odds(&Bot {
                enemy: 300.0,
                foes: 1,
                spit,
                ..bot
            })
        };
        assert_eq!(of(flyer, 1.0), of(with(0, 9.0), 0.0));
        assert!(of(flyer, 1.0) > of(flyer, 0.5) && of(flyer, 0.5) > of(flyer, 0.2));
        // It takes on from afar what it can reach.
        let sees = |arms| Bot {
            enemy: 850.0,
            foes: 1,
            ..with(arms, 9.0)
        };
        assert!(by_tried(|| fight(&sees(ROCKETS)) > 1.5 * fight(&sees(0))));
        assert!(fight(&sees(ROCKETS)) > fight(&sees(0)));
        // The other weapon as well, but not one it has.
        let rockets = Supply {
            which: 7,
            kind: Kind::Rockets,
            ..WEAPON
        };
        let goes = |arms| choose(&with(arms, 20.0), &[WEAPON, rockets], &[], &[]);
        assert_eq!(goes(SHOTGUN), Want::Supply(7));
        assert_eq!(goes(ROCKETS), Want::Supply(9));
        assert_eq!(goes(SHOTGUN | ROCKETS), Want::Fight);
        // Shells are for who has a shotgun to put them in, rockets for who has
        // the launcher; each has its own.
        for (kind, arm, other) in [
            (Kind::Ammo, SHOTGUN, ROCKETS),
            (Kind::Reload, ROCKETS, SHOTGUN),
        ] {
            let more = Supply { kind, ..HEALTH };
            let goes = |arms| choose(&with(arms, 1.0), &[more], &[], &[]);
            assert_eq!(goes(arm), Want::Supply(4));
            assert_eq!(by_tried(|| [goes(other), goes(0)]), [Want::Fight; 2]);
            assert!(supply(&with(0, 1.0), &more, &[]) < 0.2);
        }
        let shells = |ammo, rockets| Bot {
            ammo,
            rockets,
            ..with(SHOTGUN | ROCKETS, 0.0)
        };
        assert_eq!(power(&shells(9.0, 0.0), 900.0), PISTOL.max(shotgun(900.0)));
        assert_eq!(power(&shells(0.0, 3.0), 150.0), PISTOL);
    }

    #[test]
    fn a_timid_one_goes_to_mend_before_a_sure_one() {
        let hurt = |nerve| Bot {
            health: 45.0,
            enemy: 400.0,
            foes: 1,
            nerve,
            ..bot()
        };
        let wants = by_tried(|| [0.0, 1.0].map(|n| choose(&hurt(n), &[HEALTH], &[], &[])));
        assert_eq!(wants, [Want::Supply(4), Want::Fight]);
    }

    #[test]
    fn the_flag_goes_home_whatever_comes_and_is_taken_when_the_way_is_clear() {
        let with = |task, task_far, enemy, foes| Bot {
            task,
            task_far,
            enemy,
            foes,
            ..bot()
        };
        let wants = |b: Bot| choose(&b, &[HEALTH, WEAPON], &[], &[]);
        assert_eq!(
            wants(Bot {
                health: 10.0,
                ..with(Task::Carry, 3000.0, 100.0, 3)
            }),
            Want::Task
        );
        assert_eq!(wants(with(Task::Take, 3000.0, f32::MAX, 0)), Want::Task);
        assert_eq!(wants(with(Task::Take, 1500.0, 300.0, 1)), Want::Fight);
        assert_eq!(wants(with(Task::Take, 120.0, 300.0, 1)), Want::Task);
        let recovers = with(Task::Recover, 200.0, 300.0, 1);
        assert_eq!(by_tried(|| wants(recovers)), Want::Task);
        assert_eq!(wants(with(Task::Guard, 100.0, 300.0, 1)), Want::Fight);
        // Both flags gone: a weapon can wait, but not a fight at hand.
        let none = |task| Bot {
            arms: 0,
            ..with(task, 2500.0, f32::MAX, 0)
        };
        assert_eq!(wants(none(Task::Chase)), Want::Supply(9));
        assert_eq!(wants(none(Task::Break)), Want::Task);
        assert_eq!(wants(with(Task::Break, 1500.0, 300.0, 1)), Want::Fight);
        assert_eq!(wants(with(Task::Guard, 100.0, f32::MAX, 0)), Want::Task);
    }

    #[test]
    fn who_sees_nobody_goes_where_it_is_busy_once_that_is_known() {
        let place = |x, heat| Busy {
            at: [x, 0.0, 0.0],
            heat,
            chance: 0.5,
        };
        let wants = |b: Bot, busy: &[Busy]| choose(&b, &[], busy, &[]);
        assert_eq!(wants(bot(), &[]), Want::Fight);
        assert_eq!(wants(bot(), &[place(1500.0, 0.1)]), Want::Fight, "cold yet");
        let known = [place(1500.0, 1.0), place(-900.0, 0.7)];
        let sure = Bot {
            nerve: 1.0,
            ..bot()
        };
        let timid = Bot {
            nerve: 0.0,
            at: [-800.0, 0.0, 900.0],
            ..bot()
        };
        assert_eq!(wants(sure, &known), Want::Prowl(0));
        assert_eq!(wants(timid, &[place(-900.0, 0.1)]), Want::Fight);
        // Of two alike it is the one where it went well.
        let paid = |chance| Busy {
            chance,
            ..place(0.0, 0.8)
        };
        let two = [paid(0.2), paid(0.9)];
        let between = Bot {
            at: [0.0, 0.0, 1500.0],
            ..sure
        };
        assert_eq!(wants(between, &two), Want::Prowl(1));
        // There, it goes on to the next.
        let there = Bot {
            at: [1450.0, 0.0, 0.0],
            wants: Want::Prowl(0),
            ..sure
        };
        assert_eq!(wants(there, &known), Want::Prowl(1));
        // Not with somebody in sight, nor hurt.
        let seen = Bot {
            enemy: 300.0,
            foes: 1,
            ..sure
        };
        assert_eq!(wants(seen, &known), Want::Fight);
        // The hurt one mends where nobody passes.
        let hurt = Bot {
            health: 30.0,
            ..bot()
        };
        let far = Supply {
            which: 5,
            at: [-330.0, 0.0, 0.0],
            ..HEALTH
        };
        let busy = Supply {
            heat: 1.0,
            ..HEALTH
        };
        assert_eq!(choose(&hurt, &[HEALTH, far], &[], &[]), Want::Supply(4));
        assert_eq!(choose(&hurt, &[busy, far], &[], &[]), Want::Supply(5));
    }

    #[test]
    fn it_reckons_its_chances() {
        let fights = |arms, health, enemy, foes, mates| {
            odds(&Bot {
                arms,
                health,
                enemy,
                foes,
                mates,
                ..bot()
            })
        };
        let even = fights(SHOTGUN, 100.0, 250.0, 1, 0);
        assert!(even > 0.6 && even < 0.95, "{even}");
        // Weaker, hurt, outnumbered or out of its weapon's reach: worse.
        for worse in [
            fights(0, 100.0, 250.0, 1, 0),
            fights(SHOTGUN, 30.0, 250.0, 1, 0),
            fights(SHOTGUN, 100.0, 250.0, 3, 0),
            fights(SHOTGUN, 100.0, 1000.0, 1, 0),
        ] {
            assert!(worse < even - 0.1, "{worse} {even}");
        }
        assert!(fights(SHOTGUN, 100.0, 250.0, 3, 2) > fights(SHOTGUN, 100.0, 250.0, 3, 0));
        // Rockets are for afar.
        assert!(fights(ROCKETS, 100.0, 800.0, 1, 0) > fights(SHOTGUN, 100.0, 800.0, 1, 0));
        assert!(fights(ROCKETS, 100.0, 150.0, 1, 0) < even);
        // A new one has worse odds than one who aims well.
        let aims = |aim| {
            odds(&Bot {
                aim,
                enemy: 250.0,
                foes: 1,
                ..bot()
            })
        };
        assert!(aims(0.9) > aims(0.5) + 0.1);
    }

    #[test]
    fn who_would_lose_and_knows_where_to_mend_gets_out() {
        let b = Bot {
            health: 30.0,
            enemy: 300.0,
            foes: 2,
            ..bot()
        };
        assert_eq!(by_tried(|| must(&b, &[HEALTH])), Some(Want::Supply(4)));
        assert_eq!(must(&b, &[]), None, "nowhere it knows of");
        assert_eq!(must(&Bot { health: 100.0, ..b }, &[HEALTH]), None);
        // For one it hates it stays where it would have gone.
        let even = Bot {
            health: 55.0,
            foes: 1,
            nerve: 0.0,
            arms: 0,
            aim: 0.95,
            ..b
        };
        assert!(
            dares(&Bot {
                grudge: 1.0,
                ..even
            }) < dares(&even)
        );
        assert!(
            fight(&Bot {
                grudge: 1.0,
                ..even
            }) > fight(&even)
        );
    }

    #[test]
    fn it_looks_where_somebody_was_and_sooner_for_one_it_hates() {
        let place = Busy {
            at: [1500.0, 0.0, 0.0],
            heat: 1.0,
            chance: 0.5,
        };
        let trail = |trail, grudge| {
            let b = Bot {
                trail,
                grudge,
                nerve: 1.0,
                ..bot()
            };
            choose(&b, &[], &[place], &[])
        };
        assert_eq!(trail(f32::MAX, 0.0), Want::Prowl(0));
        assert_eq!(trail(400.0, 0.0), Want::Fight);
        assert_eq!(trail(2000.0, 0.0), Want::Prowl(0));
        assert_eq!(trail(1200.0, 1.0), Want::Fight);
    }

    #[test]
    fn a_job_comes_out_as_it_went_in() {
        let b = Bot {
            who: 7,
            mates: 2,
            guard: true,
            flies: true,
            task: Task::Guard,
            at: [1.0, -2.0, 3.5],
            ..bot()
        };
        let busy = Busy {
            at: [900.0, 0.0, 0.0],
            heat: 0.5,
            chance: 0.25,
        };
        let c = Case {
            bot: b,
            supplies: vec![HEALTH],
            busy: vec![busy],
            seen: vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]],
        };
        let one = job(&[c.clone(), c.clone()]);
        assert_eq!(
            one.len(),
            8 * Rules::COUNT + 2 * (3 + BOT + SUPPLY + BUSY + 2 * SEEN)
        );
        assert_eq!(case(&one[8 * Rules::COUNT..]).0, c);
        let want = choose(&b, &[HEALTH], &[busy], &c.seen);
        let all: Vec<_> = answer(&think(&one)).collect();
        assert_eq!(all, [(7, want); 2]);
        for w in [
            Want::Fight,
            Want::Task,
            Want::Supply(0),
            Want::Supply(MOST_SUPPLIES as u8 - 1),
            Want::Prowl(0),
            Want::Prowl(MOST_BUSY as u8 - 1),
        ] {
            assert_eq!(Want::of(w.byte()), w);
        }
    }
}

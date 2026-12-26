//! What the bots want. This runs in a helper, on another core: it knows only
//! what the job tells it, and speaks of bots and supplies by their places in
//! the lists the game keeps.
//!
//! Nothing here is plainly so or not so: a bot is hurt, or an enemy near, to
//! a degree from 0 to 1. Each thing it could do gets a worth from those, and
//! it does what is worth most.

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
    /// How far the nearest enemy it sees is, or [`f32::MAX`].
    pub enemy: f32,
    /// Enemies it sees, and friends.
    pub foes: u8,
    pub mates: u8,
    /// From 0, timid, to 1.
    pub nerve: f32,
    /// It stays by its own flag rather than going for the other.
    pub guard: bool,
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
    /// To fight, or to go and find somebody to.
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
    Rockets,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Health, Kind::Ammo, Kind::Shotgun, Kind::Rockets];
}

/// A supply that is there to be taken.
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
    /// How well it may go there, 0 to 1 ([`crate::lessons`]).
    pub chance: f32,
}

/// How much a bot sticks to what it wanted.
const STICKS: f32 = 1.2;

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

fn hurt(bot: &Bot) -> f32 {
    // (The timid one minds at 80, the sure one at 45.)
    falls(bot.health, 20.0, 90.0 - 50.0 * bot.nerve)
}

// The three weapons, 0 to 1 at a distance. Which one is in its hand the
// monster's AI sees to, for each shot; here is what it means for where to go.

/// Weak, but it reaches far and never runs out.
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

/// The best it can do at `far` with what it has, and shots for.
fn power(bot: &Bot, far: f32) -> f32 {
    let has = |arm| bot.arms & arm != 0 && bot.ammo >= 1.0;
    let with = |arm, power| if has(arm) { power } else { 0.0 };
    PISTOL
        .max(with(SHOTGUN, shotgun(far)))
        .max(with(ROCKETS, rockets(far)))
}

fn fight(bot: &Bot) -> f32 {
    let hurt = hurt(bot);
    let odds = rises(f32::from(bot.foes) - f32::from(bot.mates), 1.0, 3.0);
    // Whoever is in reach of what it has is near: with rockets that is far.
    let reach = 900.0 + 400.0 * rises(power(bot, bot.enemy), 0.5, 0.9);
    let near = falls(bot.enemy, 350.0, reach);
    let strong = power(bot, bot.enemy);
    weigh(&[
        (near.min(1.0 - hurt), 0.6 + 0.25 * strong),
        (near.min(hurt), 0.2 + 0.3 * bot.nerve),
        (near.min(odds), 0.3 * bot.nerve),
        // (Nobody in sight. Where it is busy, there is more to find.)
        (1.0 - near, 0.12),
    ])
}

fn task(bot: &Bot) -> f32 {
    let there = falls(bot.task_far, 150.0, 1200.0);
    match bot.task {
        Task::None => 0.0,
        // Whatever comes: nobody else can.
        Task::Carry => 2.0,
        Task::Recover => 0.7 + 0.4 * there,
        Task::Chase => (if bot.guard { 0.6 } else { 0.45 }) + 0.2 * there,
        // The last few steps are run, whoever is about.
        Task::Take => 0.45 + 0.2 * there + 0.4 * falls(bot.task_far, 100.0, 400.0),
        Task::Guard => 0.35,
        Task::Break => 0.75 + 0.2 * there,
    }
}

fn supply(bot: &Bot, supply: &Supply, others: &[Bot]) -> f32 {
    // One for near and one for far go well together; either is a lot better
    // than the pistol.
    let wants = |this, other| match bot.arms {
        arms if arms & this != 0 => 0.0,
        arms if arms & other != 0 => 0.45,
        _ => 0.7,
    };
    let need = match supply.kind {
        Kind::Health => (0.95 * hurt(bot)).max(0.35 * falls(bot.health, 50.0, 100.0)),
        // The pistol needs none: with nothing else it is for later.
        Kind::Ammo if bot.arms == 0 => 0.15 * falls(bot.ammo, 2.0, 14.0),
        Kind::Ammo => 0.75 * falls(bot.ammo, 2.0, 14.0),
        Kind::Shotgun => wants(SHOTGUN, ROCKETS),
        Kind::Rockets => wants(ROCKETS, SHOTGUN),
    };
    let far = distance(bot.at, supply.at);
    // Somebody else will be there first.
    let late = others
        .iter()
        .any(|o| o.who != bot.who && distance(o.at, supply.at) < far * 0.7);
    // Where many pass is no place to mend, the less so for a timid one.
    let watched = supply.heat.min(hurt(bot)) * (0.5 - 0.3 * bot.nerve);
    let near = 0.3 + 0.7 * falls(far, 200.0, 2500.0);
    need * near * (1.0 - watched) * if late { 0.6 } else { 1.0 }
}

/// Who sees nobody goes where somebody is likely to be. The bots learn that:
/// at first no place is warm, and it is worth less than anything.
fn prowl(bot: &Bot, busy: &Busy, others: &[Bot]) -> f32 {
    let calm = rises(bot.enemy, 350.0, 900.0).min(1.0 - hurt(bot));
    let far = distance(bot.at, busy.at);
    // There, it goes on to another.
    let away = rises(far, 120.0, 500.0);
    // The hottest is for the sure ones.
    let likes = busy.heat.min(0.45 + 0.55 * bot.nerve);
    // Somebody is there already: one place each.
    let taken = others
        .iter()
        .any(|o| o.who != bot.who && distance(o.at, busy.at) < 300.0);
    let near = 0.5 + 0.5 * falls(far, 400.0, 4000.0);
    let pays = 0.35 + 0.4 * busy.chance;
    calm.min(away) * likes * pays * near * if taken { 0.7 } else { 1.0 }
}

pub fn choose(bot: &Bot, supplies: &[Supply], busy: &[Busy], others: &[Bot]) -> Want {
    let own = [(fight(bot), Want::Fight), (task(bot), Want::Task)];
    let fetch = supplies
        .iter()
        .map(|s| (supply(bot, s, others), Want::Supply(s.which)));
    let roam = (0..).zip(busy);
    let roam = roam.map(|(i, b)| (prowl(bot, b, others), Want::Prowl(i)));
    let mut best = (0.0, Want::Fight);
    for (mut worth, want) in own.into_iter().chain(fetch).chain(roam) {
        if want == bot.wants {
            worth *= STICKS;
        }
        if worth > best.0 {
            best = (worth, want);
        }
    }
    best.1
}

// The job and its answer, as bytes.

const NUMBERS: usize = 8;
const BOT: usize = 7 + 4 * NUMBERS;
const SUPPLY: usize = 2 + 4 * 4;
const BUSY: usize = 4 * 5;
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

pub fn job(bots: &[Bot], supplies: &[Supply], busy: &[Busy]) -> Vec<u8> {
    let mut job = vec![bots.len() as u8, supplies.len() as u8];
    for b in bots {
        job.extend([b.who, b.arms, b.foes, b.mates]);
        job.extend([b.guard.into(), b.task as u8, b.wants.byte()]);
        let [x, y, z] = b.at;
        for n in [x, y, z, b.health, b.ammo, b.enemy, b.nerve, b.task_far] {
            job.extend(n.to_le_bytes());
        }
    }
    for s in supplies {
        job.extend([s.which, s.kind as u8]);
        let [x, y, z] = s.at;
        job.extend([x, y, z, s.heat].iter().flat_map(|n| n.to_le_bytes()));
    }
    for b in busy {
        let [x, y, z] = b.at;
        job.extend(
            [x, y, z, b.heat, b.chance]
                .iter()
                .flat_map(|n| n.to_le_bytes()),
        );
    }
    job
}

/// In the helper: who wants what, two bytes for each bot.
pub fn think(job: &[u8]) -> Vec<u8> {
    let (bots, rest) = job[2..].split_at(usize::from(job[0]) * BOT);
    let (supplies, busy) = rest.split_at(usize::from(job[1]) * SUPPLY);
    let bots: Vec<Bot> = bots
        .chunks_exact(BOT)
        .map(|b| {
            let [x, y, z, health, ammo, enemy, nerve, task_far] = numbers(&b[7..]);
            Bot {
                who: b[0],
                arms: b[1],
                foes: b[2],
                mates: b[3],
                guard: b[4] != 0,
                task: Task::ALL[usize::from(b[5])],
                wants: Want::of(b[6]),
                at: [x, y, z],
                health,
                ammo,
                enemy,
                nerve,
                task_far,
            }
        })
        .collect();
    let supplies: Vec<Supply> = supplies
        .chunks_exact(SUPPLY)
        .map(|s| {
            let [x, y, z, heat] = numbers(&s[2..]);
            Supply {
                which: s[0],
                kind: Kind::ALL[usize::from(s[1])],
                at: [x, y, z],
                heat,
            }
        })
        .collect();
    let busy: Vec<Busy> = busy
        .chunks_exact(BUSY)
        .map(|b| {
            let [x, y, z, heat, chance] = numbers(b);
            Busy {
                at: [x, y, z],
                heat,
                chance,
            }
        })
        .collect();
    bots.iter()
        .flat_map(|b| [b.who, choose(b, &supplies, &busy, &bots).byte()])
        .collect()
}

pub fn answer(bytes: &[u8]) -> impl Iterator<Item = (usize, Want)> + '_ {
    bytes
        .chunks_exact(2)
        .map(|b| (usize::from(b[0]), Want::of(b[1])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot() -> Bot {
        Bot {
            health: 100.0,
            ammo: 20.0,
            enemy: f32::MAX,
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
        let wants: Vec<_> = answer(&think(&job(&bots, &[HEALTH, WEAPON], &[]))).collect();
        assert_eq!(
            wants,
            [(0, Want::Supply(4)), (1, Want::Supply(9)), (2, Want::Fight)]
        );
    }

    #[test]
    fn it_knows_its_weapons() {
        let with = |arms, ammo| Bot {
            arms,
            ammo,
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
        // It takes on from afar what it can reach.
        let sees = |arms| Bot {
            enemy: 850.0,
            foes: 1,
            ..with(arms, 9.0)
        };
        assert!(fight(&sees(ROCKETS)) > 1.5 * fight(&sees(0)));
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
        // Shells are for who has something to put them in.
        let ammo = Supply {
            kind: Kind::Ammo,
            ..HEALTH
        };
        let goes = |arms| choose(&with(arms, 1.0), &[ammo], &[], &[]);
        assert_eq!([goes(ROCKETS), goes(0)], [Want::Supply(4), Want::Supply(4)]);
        assert!(supply(&with(0, 1.0), &ammo, &[]) < 0.2);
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
        let wants = [0.0, 1.0].map(|n| choose(&hurt(n), &[HEALTH], &[], &[]));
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
        let wants = |b: Bot| choose(&b, &[HEALTH, WEAPON], &[], &[b]);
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
        assert_eq!(wants(with(Task::Recover, 200.0, 300.0, 1)), Want::Task);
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
        let wants = |b: Bot, busy: &[Busy]| choose(&b, &[], busy, &[b]);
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
    fn a_job_comes_out_as_it_went_in() {
        let b = Bot {
            who: 7,
            mates: 2,
            guard: true,
            task: Task::Guard,
            at: [1.0, -2.0, 3.5],
            ..bot()
        };
        let busy = Busy {
            at: [900.0, 0.0, 0.0],
            heat: 0.5,
            chance: 0.25,
        };
        let one = job(&[b], &[HEALTH], &[busy]);
        assert_eq!(one.len(), 2 + BOT + SUPPLY + BUSY);
        assert_eq!(
            answer(&think(&one)).collect::<Vec<_>>(),
            [(7, choose(&b, &[HEALTH], &[busy], &[b]))]
        );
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

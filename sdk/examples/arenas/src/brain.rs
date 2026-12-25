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
    /// It has better than the pistol.
    pub armed: bool,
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
}

impl Task {
    const ALL: [Task; 6] = [
        Task::None,
        Task::Carry,
        Task::Recover,
        Task::Chase,
        Task::Take,
        Task::Guard,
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
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Health,
    Ammo,
    Weapon,
}

/// A supply that is there to be taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Supply {
    pub which: u8,
    pub kind: Kind,
    pub at: P3,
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

fn fight(bot: &Bot) -> f32 {
    let (near, hurt) = (falls(bot.enemy, 350.0, 900.0), hurt(bot));
    let odds = rises(f32::from(bot.foes) - f32::from(bot.mates), 1.0, 3.0);
    let empty = falls(bot.ammo, 0.0, 4.0);
    weigh(&[
        (near.min(1.0 - hurt), if bot.armed { 0.85 } else { 0.7 }),
        (near.min(hurt), 0.2 + 0.3 * bot.nerve),
        (near.min(odds), 0.3 * bot.nerve),
        (near.min(empty), 0.1),
        (1.0 - near, 0.25),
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
    }
}

fn supply(bot: &Bot, supply: &Supply, others: &[Bot]) -> f32 {
    let need = match supply.kind {
        Kind::Health => (0.95 * hurt(bot)).max(0.35 * falls(bot.health, 50.0, 100.0)),
        Kind::Ammo => falls(bot.ammo, 2.0, 14.0) * 0.75,
        Kind::Weapon if bot.armed => 0.0,
        Kind::Weapon => 0.7,
    };
    let far = distance(bot.at, supply.at);
    // Somebody else will be there first.
    let late = others
        .iter()
        .any(|o| o.who != bot.who && distance(o.at, supply.at) < far * 0.7);
    need * (0.3 + 0.7 * falls(far, 200.0, 2500.0)) * if late { 0.6 } else { 1.0 }
}

pub fn choose(bot: &Bot, supplies: &[Supply], others: &[Bot]) -> Want {
    let own = [(fight(bot), Want::Fight), (task(bot), Want::Task)];
    let fetch = supplies
        .iter()
        .map(|s| (supply(bot, s, others), Want::Supply(s.which)));
    let mut best = (0.0, Want::Fight);
    for (mut worth, want) in own.into_iter().chain(fetch) {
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
const SUPPLY: usize = 2 + 4 * 3;
const FIGHT: u8 = u8::MAX;
const TASK: u8 = u8::MAX - 1;
/// So many supplies can be told of.
pub const MOST_SUPPLIES: usize = TASK as usize;

impl Want {
    pub fn byte(self) -> u8 {
        match self {
            Want::Fight => FIGHT,
            Want::Task => TASK,
            Want::Supply(which) => which,
        }
    }

    pub fn of(byte: u8) -> Want {
        match byte {
            FIGHT => Want::Fight,
            TASK => Want::Task,
            which => Want::Supply(which),
        }
    }
}

fn numbers<const N: usize>(bytes: &[u8]) -> [f32; N] {
    std::array::from_fn(|i| f32::from_le_bytes(std::array::from_fn(|k| bytes[i * 4 + k])))
}

pub fn job(bots: &[Bot], supplies: &[Supply]) -> Vec<u8> {
    let mut job = vec![bots.len() as u8];
    for b in bots {
        job.extend([b.who, b.armed.into(), b.foes, b.mates]);
        job.extend([b.guard.into(), b.task as u8, b.wants.byte()]);
        let [x, y, z] = b.at;
        for n in [x, y, z, b.health, b.ammo, b.enemy, b.nerve, b.task_far] {
            job.extend(n.to_le_bytes());
        }
    }
    for s in supplies {
        job.extend([s.which, s.kind as u8]);
        job.extend(s.at.iter().flat_map(|n| n.to_le_bytes()));
    }
    job
}

/// In the helper: who wants what, two bytes for each bot.
pub fn think(job: &[u8]) -> Vec<u8> {
    let (bots, supplies) = job[1..].split_at(usize::from(job[0]) * BOT);
    let bots: Vec<Bot> = bots
        .chunks_exact(BOT)
        .map(|b| {
            let [x, y, z, health, ammo, enemy, nerve, task_far] = numbers(&b[7..]);
            Bot {
                who: b[0],
                armed: b[1] != 0,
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
        .map(|s| Supply {
            which: s[0],
            kind: [Kind::Health, Kind::Ammo, Kind::Weapon][usize::from(s[1])],
            at: numbers(&s[2..]),
        })
        .collect();
    bots.iter()
        .flat_map(|b| [b.who, choose(b, &supplies, &bots).byte()])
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
            armed: true,
            task_far: f32::MAX,
            ..Bot::default()
        }
    }

    const HEALTH: Supply = Supply {
        which: 4,
        kind: Kind::Health,
        at: [300.0, 0.0, 0.0],
    };
    const WEAPON: Supply = Supply {
        which: 9,
        kind: Kind::Weapon,
        at: [0.0, 0.0, 400.0],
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
                armed: false,
                ..bot()
            },
            Bot {
                who: 2,
                enemy: 300.0,
                foes: 1,
                ..bot()
            },
        ];
        let wants: Vec<_> = answer(&think(&job(&bots, &[HEALTH, WEAPON]))).collect();
        assert_eq!(
            wants,
            [(0, Want::Supply(4)), (1, Want::Supply(9)), (2, Want::Fight)]
        );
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
        let wants = [0.0, 1.0].map(|n| choose(&hurt(n), &[HEALTH], &[]));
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
        let wants = |b: Bot| choose(&b, &[HEALTH, WEAPON], &[b]);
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
        assert_eq!(wants(with(Task::Guard, 100.0, f32::MAX, 0)), Want::Task);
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
        let one = job(&[b], &[HEALTH]);
        assert_eq!(one.len(), 1 + BOT + SUPPLY);
        assert_eq!(
            answer(&think(&one)).collect::<Vec<_>>(),
            [(7, choose(&b, &[HEALTH], &[b]))]
        );
        for w in [
            Want::Fight,
            Want::Task,
            Want::Supply(0),
            Want::Supply(MOST_SUPPLIES as u8 - 1),
        ] {
            assert_eq!(Want::of(w.byte()), w);
        }
    }
}

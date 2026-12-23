//! What the bots want. This runs in a helper, on another core: it knows only
//! what the job tells it, and speaks of bots and supplies by their places in
//! the lists the game keeps.

/// A bot that is alive, as it is now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bot {
    /// Its place in the list of fighters.
    pub who: u8,
    /// It has better than the pistol.
    pub armed: bool,
    pub at: [f32; 2],
    pub health: f32,
    pub ammo: f32,
    /// How far the nearest enemy it sees is, or [`f32::MAX`].
    pub enemy: f32,
    pub wants: Want,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Want {
    #[default]
    Fight,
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
    pub at: [f32; 2],
}

/// How much a bot sticks to what it wanted.
const STICKS: f32 = 1.3;

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// How much `bot` wants to fight, or to go and find somebody to.
fn fight(bot: &Bot) -> f32 {
    let strength = bot.health * 0.4 + if bot.armed { 25.0 } else { 5.0 };
    if bot.enemy < 600.0 {
        strength
    } else {
        strength * 0.5
    }
}

fn worth(bot: &Bot, supply: &Supply, others: &[Bot]) -> f32 {
    let need = match supply.kind {
        Kind::Health => 100.0 - bot.health,
        Kind::Ammo if bot.armed => (20.0 - bot.ammo).max(0.0) * 3.0,
        Kind::Ammo => 0.0,
        Kind::Weapon if bot.armed => 0.0,
        Kind::Weapon => 60.0,
    };
    let far = distance(bot.at, supply.at);
    // Somebody else will be there first.
    let late = others
        .iter()
        .any(|o| o.who != bot.who && distance(o.at, supply.at) < far * 0.7);
    need * 500.0 / (500.0 + far) * if late { 0.5 } else { 1.0 }
}

pub fn choose(bot: &Bot, supplies: &[Supply], others: &[Bot]) -> Want {
    let mut best = (0.0, Want::Fight);
    let fetch = supplies
        .iter()
        .map(|s| (worth(bot, s, others), Want::Supply(s.which)));
    for (mut worth, want) in std::iter::once((fight(bot), Want::Fight)).chain(fetch) {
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

const BOT: usize = 23;
const SUPPLY: usize = 10;
const FIGHT: u8 = u8::MAX;

impl Want {
    fn byte(self) -> u8 {
        match self {
            Want::Fight => FIGHT,
            Want::Supply(which) => which,
        }
    }

    fn of(byte: u8) -> Want {
        if byte == FIGHT {
            Want::Fight
        } else {
            Want::Supply(byte)
        }
    }
}

fn numbers<const N: usize>(bytes: &[u8]) -> [f32; N] {
    std::array::from_fn(|i| f32::from_le_bytes(std::array::from_fn(|k| bytes[i * 4 + k])))
}

pub fn job(bots: &[Bot], supplies: &[Supply]) -> Vec<u8> {
    let mut job = vec![bots.len() as u8];
    for b in bots {
        job.extend([b.who, b.armed.into(), b.wants.byte()]);
        for n in [b.at[0], b.at[1], b.health, b.ammo, b.enemy] {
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
            let [x, z, health, ammo, enemy] = numbers(&b[3..]);
            Bot {
                who: b[0],
                armed: b[1] != 0,
                wants: Want::of(b[2]),
                at: [x, z],
                health,
                ammo,
                enemy,
            }
        })
        .collect();
    let supplies: Vec<Supply> = supplies
        .chunks_exact(SUPPLY)
        .map(|s| {
            let kind = [Kind::Health, Kind::Ammo, Kind::Weapon][usize::from(s[1])];
            Supply {
                which: s[0],
                kind,
                at: numbers(&s[2..]),
            }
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

    #[test]
    fn it_mends_when_hurt_arms_when_safe_and_fights_when_well() {
        let bot = |who, health, armed, enemy| Bot {
            who,
            health,
            armed,
            enemy,
            ammo: 20.0,
            ..Bot::default()
        };
        let supplies = [
            Supply {
                which: 4,
                kind: Kind::Health,
                at: [300.0, 0.0],
            },
            Supply {
                which: 9,
                kind: Kind::Weapon,
                at: [0.0, 400.0],
            },
        ];
        let bots = [
            bot(0, 20.0, false, 300.0),
            bot(1, 100.0, false, f32::MAX),
            bot(2, 100.0, true, 300.0),
        ];
        let wants: Vec<_> = answer(&think(&job(&bots, &supplies))).collect();
        assert_eq!(
            wants,
            [(0, Want::Supply(4)), (1, Want::Supply(9)), (2, Want::Fight)]
        );
    }
}

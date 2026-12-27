//! The numbers a bot weighs with (`game/data/brain.txt`): what a fight is
//! worth to it, when it minds being hurt, how far it goes for a weapon. They
//! were found by having bots with other numbers play against each other
//! (`README.md`, "To train them"). For that there may be a second table,
//! `rival.txt`: every other bot goes by it, which with teams is one side.

pub const BRAIN: &str = "brain.txt";
pub const RIVAL: &str = "rival.txt";

/// As it is shipped: the only place the numbers are in.
const SHIPPED: &str = include_str!("../game/data/brain.txt");

macro_rules! rules {
    ($($name:ident $low:literal $high:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Rules { $(pub $name: f32),+ }

        /// Each one's name, and the least and the most it can be.
        pub const ALL: &[(&str, f32, f32)] = &[$((stringify!($name), $low, $high)),+];

        impl Rules {
            pub const COUNT: usize = ALL.len();

            pub fn numbers(&self) -> [f32; Self::COUNT] {
                [$(self.$name),+]
            }

            pub fn of([$($name),+]: [f32; Self::COUNT]) -> Rules {
                Rules { $($name),+ }
            }
        }
    };
}

rules! {
    // A fight.
    fight 0.2 1.4,
    fight_armed 0.0 0.8,
    fight_hurt 0.0 0.8,
    fight_far 500.0 1600.0,
    trail 0.1 1.2,
    trail_far 800.0 5000.0,
    trail_raid 0.0 1.0,
    // Being hurt, and getting out.
    hurt_from 60.0 115.0,
    flees_at 0.2 0.9,
    flees_hurt 0.05 0.8,
    flees_far 500.0 3500.0,
    their_aim 0.3 1.1,
    their_damage 20.0 80.0,
    // Pickups.
    health 0.4 1.8,
    top_up 0.0 0.9,
    ammo 0.1 1.4,
    first_weapon 0.2 1.6,
    second_weapon 0.0 1.2,
    fetch_far 1000.0 5000.0,
    late 0.1 1.0,
    watched 0.0 0.8,
    haste 0.2 1.6,
    hasty 0.0 0.8,
    // Looking for somebody.
    prowl 0.0 0.9,
    prowl_won 0.0 1.0,
    // The flags.
    take 0.2 1.2,
    chase 0.2 1.2,
    recover 0.3 1.4,
    guard 0.1 1.0,
    thief 0.3 1.4,
    // Not to dither.
    sticks 1.0 1.6,
}

impl Default for Rules {
    fn default() -> Self {
        let mut rules = Rules::of(
            ALL.iter()
                .map(|r| r.1)
                .collect::<Vec<_>>()
                .try_into()
                .unwrap(),
        );
        rules.read(SHIPPED);
        rules
    }
}

impl Rules {
    /// What `text` says, the rest as it was; and each line that says nothing.
    pub fn read(&mut self, text: &str) -> Vec<String> {
        let mut numbers = self.numbers();
        let lines = text
            .lines()
            .map(|l| l.split('#').next().unwrap_or("").trim());
        let mut wrong = Vec::new();
        for line in lines.filter(|l| !l.is_empty()) {
            let set = (|| {
                let (name, value) = line.split_once(char::is_whitespace)?;
                let n = ALL.iter().position(|r| r.0 == name)?;
                let value = value.trim().parse::<f32>().ok().filter(|v| v.is_finite())?;
                numbers[n] = value.clamp(ALL[n].1, ALL[n].2);
                Some(())
            })();
            if set.is_none() {
                wrong.push(line.to_string());
            }
        }
        *self = Rules::of(numbers);
        wrong
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_table_has_every_number_and_nothing_else() {
        let least = Rules::of(std::array::from_fn(|n| ALL[n].1));
        assert_eq!(least.clone().read(SHIPPED), [""; 0]);
        for (name, ..) in ALL {
            let has = |l: &str| l.split_whitespace().next() == Some(*name);
            assert_eq!(SHIPPED.lines().filter(|l| has(l)).count(), 1, "{name}");
        }
        let mut rules = Rules::default();
        let wrong = rules.read("health 1.1 # much\nluck 4\nlate soon\nsticks 900");
        assert_eq!(wrong, ["luck 4", "late soon"]);
        assert_eq!((rules.health, rules.sticks), (1.1, 1.6));
        assert_eq!(Rules::of(rules.numbers()), rules);
    }
}

//! What a match is played by: the rules in `game/data/match.txt`, the arenas
//! in `game/data/arenas.txt`, and the menu, which changes some of them.

pub const RULES: &str = "match.txt";
pub const ARENAS: &str = "arenas.txt";
/// The bots each map has: the most there can be.
pub const MOST_BOTS: usize = 8;

/// One of a few, that the menu goes through and a file has by a word.
macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($one:ident $word:literal $title:literal),+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name { #[default] $($one),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$one),+];

            pub fn word(self) -> &'static str {
                match self { $($name::$one => $word),+ }
            }

            pub fn title(self) -> &'static str {
                match self { $($name::$one => $title),+ }
            }

            pub fn of(word: &str) -> Option<$name> {
                Self::ALL.iter().copied().find(|c| c.word() == word)
            }
        }
    };
}

choice!(Mode { Free "free" "Deathmatch", Teams "teams" "Team Deathmatch", Flags "flags" "Capture the Flag" });
choice!(
    /// How good the bots are.
    Skill { Mixed "mixed" "Mixed", Easy "easy" "Easy", Normal "normal" "Normal", Hard "hard" "Hard" }
);

impl Skill {
    /// Times a monster's usual speed.
    pub fn speed(self) -> f64 {
        match self {
            Skill::Easy => 1.7,
            Skill::Hard => 2.6,
            _ => 2.2,
        }
    }

    /// Times the damage its weapon does.
    pub fn damage(self) -> f64 {
        match self {
            Skill::Easy => 0.6,
            Skill::Hard => 1.4,
            _ => 1.0,
        }
    }

    /// How sure of itself it is, from 0 to 1: a timid bot feels hurt sooner.
    pub fn nerve(self) -> f32 {
        match self {
            Skill::Easy => 0.2,
            Skill::Hard => 0.9,
            _ => 0.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Arena {
    /// `maps/<file>.json`.
    pub file: String,
    pub title: String,
    pub mode: Mode,
    pub bots: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    /// Its place in the list; past its end: the map that is open, which is
    /// in no list.
    pub arena: usize,
    pub bots: usize,
    pub skill: Skill,
    /// The score that ends a match, for each mode; 0 for none.
    pub limits: [i32; 3],
    /// Seconds, as are those below; 0 for none.
    pub time_limit: u32,
    /// The players' team, of [`crate::TEAMS`].
    pub side: usize,
    /// How many play at this computer.
    pub humans: usize,
    // Not in the menu.
    pub respawn: f64,
    /// How long nothing hurts a fighter who has just come back.
    pub protection: f64,
    pub flag_return: f64,
    pub intermission: f64,
    pub friendly_fire: bool,
    pub menu: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: Mode::Free,
            arena: 0,
            bots: 4,
            skill: Skill::Mixed,
            limits: [15, 30, 3],
            time_limit: 300,
            side: 0,
            humans: 1,
            respawn: 3.0,
            protection: 1.5,
            flag_return: 40.0,
            intermission: 12.0,
            friendly_fire: false,
            menu: true,
        }
    }
}

/// The lines of a file that say something.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// The arenas `text` lists; and a line for the console about each that is
/// written wrong.
pub fn arenas(text: &str) -> (Vec<Arena>, Vec<String>) {
    let (mut all, mut wrong) = (Vec::new(), Vec::new());
    for line in lines(text) {
        let mut words = line.split_whitespace();
        let read = (|| {
            Some(Arena {
                file: words.next()?.into(),
                mode: Mode::of(words.next()?)?,
                bots: words.next()?.parse().ok().filter(|n| *n <= MOST_BOTS)?,
                title: words.collect::<Vec<_>>().join(" "),
            })
        })();
        match read.filter(|a| !a.title.is_empty()) {
            Some(arena) => all.push(arena),
            None => wrong.push(format!("{ARENAS}: '{line}' is no arena")),
        }
    }
    (all, wrong)
}

/// The next of `all` after `now`, or the one before it, round and round. One
/// that is not there counts as the last below it.
fn step<T: Copy + PartialOrd>(all: &[T], now: T, on: bool) -> T {
    let above = all.iter().position(|v| *v > now).unwrap_or(all.len());
    let here = all.iter().position(|v| *v == now);
    let next = match (on, here) {
        (true, _) => above % all.len(),
        (false, Some(i)) => (i + all.len() - 1) % all.len(),
        (false, None) => (above + all.len() - 1) % all.len(),
    };
    all[next]
}

fn turn<T: Copy + PartialEq>(all: &[T], now: T, on: bool) -> T {
    let i = all.iter().position(|v| *v == now).unwrap_or(0);
    all[(i + if on { 1 } else { all.len() - 1 }) % all.len()]
}

impl Settings {
    /// What `text` says, the rest as usual; and a line for the console about
    /// each that means nothing.
    pub fn read(text: &str) -> (Settings, Vec<String>) {
        let (mut settings, mut wrong) = (Settings::default(), Vec::new());
        for line in lines(text) {
            let (name, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            if settings.set(name, value.trim()).is_none() {
                wrong.push(format!("{RULES}: '{line}' is no rule"));
            }
        }
        (settings, wrong)
    }

    fn set(&mut self, name: &str, value: &str) -> Option<()> {
        let number = || {
            value
                .parse::<f64>()
                .ok()
                .filter(|n| (0.0..=86_400.0).contains(n))
        };
        let yes = || match value {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        };
        match name {
            "mode" => self.mode = Mode::of(value)?,
            "arena" => self.arena = number()? as usize,
            "bots" => self.bots = value.parse().ok().filter(|n| *n <= MOST_BOTS)?,
            "skill" => self.skill = Skill::of(value)?,
            "frag_limit" => self.limits[0] = number()? as i32,
            "team_limit" => self.limits[1] = number()? as i32,
            "capture_limit" => self.limits[2] = number()? as i32,
            "time_limit" => self.time_limit = number()? as u32,
            "side" => self.side = usize::from(number()? as usize == 1),
            "humans" => self.humans = (number()? as usize).clamp(1, 2),
            "respawn" => self.respawn = number()?,
            "protection" => self.protection = number()?,
            "flag_return" => self.flag_return = number()?,
            "intermission" => self.intermission = number()?,
            "friendly_fire" => self.friendly_fire = yes()?,
            "menu" => self.menu = yes()?,
            _ => return None,
        }
        Some(())
    }

    /// What the menu can change, as [`Settings::read`] reads it.
    pub fn kept(&self) -> String {
        let [frags, team, captures] = self.limits;
        format!(
            "mode {}\narena {}\nbots {}\nskill {}\nfrag_limit {frags}\nteam_limit {team}\n\
             capture_limit {captures}\ntime_limit {}\nside {}\nhumans {}\n",
            self.mode.word(),
            self.arena,
            self.bots,
            self.skill.word(),
            self.time_limit,
            self.side,
            self.humans
        )
    }

    /// That given back.
    pub fn give_back(&mut self, line: &str) -> Option<()> {
        let (name, value) = line.split_once(' ')?;
        self.set(name, value)
    }

    pub fn teams(&self) -> bool {
        self.mode != Mode::Free
    }

    pub fn limit(&self) -> i32 {
        self.limits[self.mode as usize]
    }

    /// The menu's row `row` goes on by one, or back. False: no such row.
    pub fn change(&mut self, row: &str, on: bool, arenas: &[Arena]) -> bool {
        match row {
            "Mode" => self.mode = turn(Mode::ALL, self.mode, on),
            "Arena" if arenas.is_empty() => {}
            "Arena" => {
                let all: Vec<usize> = (0..arenas.len()).collect();
                self.arena = step(&all, self.arena, on);
                // As it is best with, until somebody says otherwise.
                (self.mode, self.bots) = (arenas[self.arena].mode, arenas[self.arena].bots);
            }
            "Bots" => {
                let all: Vec<usize> = (0..=MOST_BOTS).collect();
                self.bots = step(&all, self.bots, on);
            }
            "Skill" => self.skill = turn(Skill::ALL, self.skill, on),
            "Limit" => {
                let all: &[i32] = match self.mode {
                    Mode::Flags => &[0, 1, 3, 5, 10],
                    _ => &[0, 5, 10, 15, 30, 50],
                };
                let limit = &mut self.limits[self.mode as usize];
                *limit = step(all, *limit, on);
            }
            "Time" => {
                self.time_limit = step(&[0, 120, 300, 600, 900, 1800], self.time_limit, on);
            }
            "Side" => self.side = 1 - self.side,
            "Humans" => self.humans = 3 - self.humans,
            _ => return false,
        }
        true
    }

    /// The menu's rows, and what each shows.
    pub fn rows(&self, arenas: &[Arena]) -> [(&'static str, String); 8] {
        let limit = match (self.limit(), self.mode) {
            (0, _) => "None".into(),
            (1, Mode::Flags) => "1 capture".into(),
            (n, Mode::Flags) => format!("{n} captures"),
            (n, _) => format!("{n} frags"),
        };
        let time = match self.time_limit {
            0 => "None".into(),
            s if s % 60 == 0 => format!("{} minutes", s / 60),
            s => format!("{}:{:02}", s / 60, s % 60),
        };
        let side = match self.teams() {
            true => crate::TEAMS[self.side].0.into(),
            false => "Everyone for themselves".into(),
        };
        let arena = arenas.get(self.arena).map_or("This map", |a| &a.title);
        [
            ("Mode", self.mode.title().into()),
            ("Arena", arena.into()),
            ("Bots", self.bots.to_string()),
            ("Skill", self.skill.title().into()),
            ("Limit", limit),
            ("Time", time),
            ("Side", side),
            ("Humans", ["1", "2, split screen"][self.humans - 1].into()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> Vec<Arena> {
        let (all, wrong) = arenas(include_str!("../game/data/arenas.txt"));
        assert!(wrong.is_empty(), "{wrong:?}");
        all
    }

    #[test]
    fn a_wrong_line_is_told_and_changes_nothing() {
        let (s, wrong) =
            Settings::read("# x\n mode teams\nteam_limit 5\ntime_limit soon\nlives 3\nbots 9");
        assert_eq!(
            (s.mode, s.limit(), s.time_limit, s.bots),
            (Mode::Teams, 5, 300, 4)
        );
        assert_eq!(wrong.len(), 3, "{wrong:?}");
        let (s, wrong) = Settings::read(include_str!("../game/data/match.txt"));
        assert_eq!((s, wrong), (Settings::default(), vec![]));
        assert_eq!(arenas("a free 2 A b\nc free\nd what 1 D\n").1.len(), 2);
        assert_eq!(shipped().len(), 3);
    }

    #[test]
    fn every_row_goes_round_both_ways_and_is_kept() {
        let arenas = shipped();
        for (row, _) in Settings::default().rows(&arenas) {
            let mut s = Settings {
                time_limit: 100,
                ..Settings::default()
            };
            let mut seen = Vec::new();
            for on in [[true; 12], [false; 12]].concat() {
                assert!(s.change(row, on, &arenas));
                let mut back = Settings::default();
                s.kept().lines().for_each(|l| back.give_back(l).unwrap());
                assert_eq!(back, s);
                seen.push(s.rows(&arenas).into_iter().find(|r| r.0 == row).unwrap().1);
            }
            seen.sort();
            seen.dedup();
            assert!(seen.len() > 1 || row == "Side", "{row}: {seen:?}");
        }
        assert!(!Settings::default().change("What", true, &arenas));
        // An arena brings what it is best with.
        let mut s = Settings::default();
        s.change("Arena", true, &arenas);
        assert_eq!((s.arena, s.mode, s.bots), (1, Mode::Flags, 5));
    }
}

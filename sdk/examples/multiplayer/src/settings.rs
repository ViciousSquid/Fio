//! What a match is played by: the rules in `game/data/match.txt`, the arenas
//! in `game/data/arenas.txt`, and the menu, which changes some of them.

pub const RULES: &str = "match.txt";
pub const ARENAS: &str = "arenas.txt";
/// The bots each map has: the most there can be.
pub const MOST_BOTS: usize = 8;
/// The most players Fio has.
pub const PLAYERS: usize = 8;
/// Each cast's looks, as they are kept: where there is a choice.
const LOOKS: [&str; 3] = ["looks", "team_looks", "flying_looks"];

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

choice!(Mode {
    Free "free" "Deathmatch",
    Teams "teams" "Team Deathmatch",
    Flags "flags" "Capture the Flag",
    Flying "flying" "Flying Deathmatch",
    FlyingFlags "flying_flags" "Flying CTF"
});

impl Mode {
    /// Everybody is a flyer: with its mouth, and what it finds.
    pub fn flies(self) -> bool {
        self.on_foot() != self
    }

    /// The same on foot.
    pub fn on_foot(self) -> Mode {
        match self {
            Mode::Flying => Mode::Free,
            Mode::FlyingFlags => Mode::Flags,
            on_foot => on_foot,
        }
    }

    /// The same in the air: with teams there is only one.
    pub fn in_the_air(self) -> Mode {
        match self.on_foot() {
            Mode::Flags => Mode::FlyingFlags,
            _ => Mode::Flying,
        }
    }
}
choice!(
    /// Whom it is played with.
    With { Single "single" "Single Player", Local "local" "Local", Internet "internet" "Internet" }
);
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

    /// The share of its shots that meet once it has played for long.
    pub fn aim(self) -> f32 {
        match self {
            Skill::Easy => 0.8,
            Skill::Hard => 1.0,
            _ => 0.92,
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
    pub game: With,
    pub mode: Mode,
    /// Its place in the list; past its end: the map that is open, which is
    /// in no list.
    pub arena: usize,
    pub bots: usize,
    pub skill: Skill,
    /// The score that ends a match, for each mode on foot, and the same in
    /// the air; 0 for none.
    pub limits: [i32; 3],
    /// Seconds, as are those below; 0 for none.
    pub time_limit: u32,
    /// The players' team, of [`crate::TEAMS`].
    pub side: usize,
    /// How many play at this computer.
    pub humans: usize,
    /// Each player's character, of each cast ([`Settings::cast`]).
    pub looks: [[usize; PLAYERS]; crate::CASTS.len()],
    // Not in the menu.
    pub respawn: f64,
    /// How long nothing hurts a fighter who has just come back.
    pub protection: f64,
    pub flag_return: f64,
    pub intermission: f64,
    pub friendly_fire: bool,
    /// The bots begin with what they learned before the game was shipped.
    pub practised: bool,
    pub menu: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            game: With::Single,
            mode: Mode::Free,
            arena: 0,
            bots: 4,
            skill: Skill::Mixed,
            limits: [0, 0, 10],
            time_limit: 900,
            side: 0,
            humans: 1,
            looks: Default::default(),
            respawn: 3.0,
            protection: 1.5,
            flag_return: 40.0,
            intermission: 12.0,
            friendly_fire: false,
            practised: true,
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
            "game" => self.game = With::of(value)?,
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
            "looks" | "team_looks" | "flying_looks" => {
                let cast = LOOKS.iter().position(|l| *l == name)?;
                let all = &mut self.looks[cast];
                for (look, word) in all.iter_mut().zip(value.split(' ')) {
                    *look = word
                        .parse()
                        .ok()
                        .filter(|n| *n < crate::CASTS[cast].len())?;
                }
            }
            "respawn" => self.respawn = number()?,
            "protection" => self.protection = number()?,
            "flag_return" => self.flag_return = number()?,
            "intermission" => self.intermission = number()?,
            "friendly_fire" => self.friendly_fire = yes()?,
            "practised" => self.practised = yes()?,
            "menu" => self.menu = yes()?,
            _ => return None,
        }
        Some(())
    }

    /// What the menu can change, as [`Settings::read`] reads it.
    pub fn kept(&self) -> String {
        let [frags, team, captures] = self.limits;
        let looks = |of: [usize; PLAYERS]| of.map(|n| n.to_string()).join(" ");
        let chosen = LOOKS.iter().zip(self.looks);
        let chosen: String = chosen.map(|(n, l)| format!("{n} {}\n", looks(l))).collect();
        format!(
            "game {}\nmode {}\narena {}\nbots {}\nskill {}\nfrag_limit {frags}\nteam_limit {team}\n\
             capture_limit {captures}\ntime_limit {}\nside {}\nhumans {}\n{chosen}",
            self.game.word(),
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

    /// Two at this computer: only a local game is for them.
    pub fn two(&self) -> bool {
        self.game == With::Local && self.humans > 1
    }

    pub fn teams(&self) -> bool {
        self.mode.on_foot() != Mode::Free
    }

    /// Of whom the players choose, in [`crate::CASTS`].
    pub fn cast(&self) -> usize {
        usize::from(self.teams()) + 2 * usize::from(self.mode.flies())
    }

    /// Which of the characters the player at `place` is.
    pub fn look(&self, place: usize) -> usize {
        self.looks[self.cast()][place.min(PLAYERS - 1)]
    }

    /// They are the character `by` further on, round and round.
    pub fn turn_look(&mut self, place: usize, by: isize) {
        let cast = self.cast();
        let look = &mut self.looks[cast][place.min(PLAYERS - 1)];
        *look = (*look as isize + by).rem_euclid(crate::CASTS[cast].len() as isize) as usize;
    }

    pub fn limit(&self) -> i32 {
        self.limits[self.mode.on_foot() as usize]
    }

    /// The menu's row `row` goes on by one, or back. False: no such row.
    pub fn change(&mut self, row: &str, on: bool, arenas: &[Arena]) -> bool {
        match row {
            "Game" => self.game = turn(With::ALL, self.game, on),
            "Mode" => self.mode = turn(Mode::ALL, self.mode, on),
            "Arena" if arenas.is_empty() => {}
            "Arena" => {
                let all: Vec<usize> = (0..arenas.len()).collect();
                self.arena = step(&all, self.arena, on);
                // As it is best with, until somebody says otherwise. (Who flies
                // goes on flying.)
                let flies = self.mode.flies();
                (self.mode, self.bots) = (arenas[self.arena].mode, arenas[self.arena].bots);
                if flies {
                    self.mode = self.mode.in_the_air();
                }
            }
            "Bots" => {
                let all: Vec<usize> = (0..=MOST_BOTS).collect();
                self.bots = step(&all, self.bots, on);
            }
            "Skill" => self.skill = turn(Skill::ALL, self.skill, on),
            "Limit" => {
                let all: &[i32] = match self.mode.on_foot() {
                    Mode::Flags => &[0, 1, 3, 5, 10],
                    _ => &[0, 5, 10, 15, 30, 50],
                };
                let limit = &mut self.limits[self.mode.on_foot() as usize];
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

    /// The menu's rows that mean something as it is set: each one's name,
    /// what the menu calls it, and what it shows. A row changes only what is
    /// below it, so that none moves away from under the pointer.
    pub fn rows(&self, arenas: &[Arena]) -> Vec<(&'static str, &'static str, String)> {
        let limit = match (self.limit(), self.mode.on_foot()) {
            (0, _) => "Unlimited".into(),
            (1, Mode::Flags) => "1 capture".into(),
            (n, Mode::Flags) => format!("{n} captures"),
            (n, _) => format!("{n} frags"),
        };
        let time = match self.time_limit {
            0 => "None".into(),
            s if s % 60 == 0 => format!("{} minutes", s / 60),
            s => format!("{}:{:02}", s / 60, s % 60),
        };
        let arena = arenas.get(self.arena).map_or("This map", |a| &a.title);
        let mut rows = vec![("Game", "GAME", self.game.title().to_string())];
        if self.game == With::Local {
            let humans = ["1", "2, split screen"][self.humans - 1];
            rows.push(("Humans", "PLAYERS HERE", humans.into()));
        }
        rows.push(("Arena", "ARENA", arena.into()));
        rows.push(("Mode", "MODE", self.mode.title().into()));
        if self.teams() {
            rows.push(("Side", "YOUR TEAM", crate::TEAMS[self.side].0.into()));
        }
        rows.push(("Bots", "BOTS", self.bots.to_string()));
        if self.bots > 0 {
            rows.push(("Skill", "SKILL", self.skill.title().into()));
        }
        rows.push(("Limit", "SCORE TO WIN", limit));
        rows.push(("Time", "TIME LIMIT", time));
        rows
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
            (Mode::Teams, 5, 900, 4)
        );
        assert_eq!(wrong.len(), 3, "{wrong:?}");
        let (s, wrong) = Settings::read(include_str!("../game/data/match.txt"));
        assert_eq!((&s, wrong), (&Settings::default(), vec![]));
        let limit = |mode| Settings { mode, ..s.clone() }.limit();
        assert_eq!(
            [Mode::Free, Mode::Teams, Mode::Flags].map(limit),
            [0, 0, 10]
        );
        assert_eq!(s.time_limit, 15 * 60);
        assert_eq!(arenas("a free 2 A b\nc free\nd what 1 D\n").1.len(), 2);
        assert_eq!(shipped().len(), 3);
    }

    #[test]
    fn every_row_goes_round_both_ways_and_is_kept() {
        let arenas = shipped();
        let all = Settings {
            game: With::Local,
            mode: Mode::Teams,
            time_limit: 100,
            ..Settings::default()
        };
        assert_eq!(all.rows(&arenas).len(), crate::ROWS);
        for (row, ..) in all.rows(&arenas) {
            let mut s = all.clone();
            let mut seen = Vec::new();
            for on in [[true; 12], [false; 12]].concat() {
                assert!(s.change(row, on, &arenas));
                let mut back = Settings::default();
                s.kept().lines().for_each(|l| back.give_back(l).unwrap());
                assert_eq!(back, s);
                let shown = s.rows(&arenas).into_iter().find(|r| r.0 == row);
                seen.extend(shown.map(|r| r.2));
            }
            seen.sort();
            seen.dedup();
            assert!(seen.len() > 1, "{row}: {seen:?}");
        }
        assert!(!Settings::default().change("What", true, &arenas));
        // Only what means something: no team without teams, no skill without
        // bots, no second player but in a local game.
        let mut s = Settings {
            bots: 0,
            humans: 2,
            ..Settings::default()
        };
        let names = |s: &Settings| s.rows(&arenas).iter().map(|r| r.0).collect::<Vec<_>>();
        assert_eq!(
            names(&s),
            ["Game", "Arena", "Mode", "Bots", "Limit", "Time"]
        );
        assert!(!s.two());
        s.change("Game", true, &arenas);
        assert_eq!(names(&s)[..3], ["Game", "Humans", "Arena"]);
        assert!(s.two());
        s.change("Game", true, &arenas);
        assert!(!s.two() && !names(&s).contains(&"Humans"));
        // An arena brings what it is best with.
        let mut s = Settings::default();
        s.change("Arena", true, &arenas);
        assert_eq!((s.arena, s.mode, s.bots), (1, Mode::Flags, 5));
        // In the air it is the same game, to the same score.
        s.mode = Mode::Flying;
        assert!(!s.teams() && s.limit() == 0);
        s.change("Arena", true, &arenas);
        assert_eq!(s.mode, Mode::FlyingFlags);
        assert!(s.teams() && s.limit() == 10);
    }
}

//! What a match is played by: the rules in `game/data/match.txt`, the arenas
//! in `game/data/arenas.txt`, and the menu, which changes some of them.

pub const RULES: &str = "match.txt";
pub const ARENAS: &str = "arenas.txt";
/// Empty: Fio puts the names of the player's own maps in it, one to a line.
pub const OWN_MAPS: &str = "maps.txt";
/// What Fio's editor offers for such a map, and what is usual for it by how its
/// name begins.
pub const BY_NAME: &str = "own_maps.txt";
/// The bots each map has: the most there can be.
pub const MOST_BOTS: usize = 12;
/// The most players Fio has.
pub const PLAYERS: usize = 8;
/// Each cast's looks, as they are kept: where there is a choice.
const LOOKS: [&str; 3] = ["figures", "team_figures", "flying_looks"];
/// ... and what the first two were called when there was a marine without a
/// helmet as well, the second of each.
const OLD_LOOKS: [&str; 2] = ["fighters", "team_looks"];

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
}
choice!(
    /// Whom it is played with.
    With { Single "single" "Single Player", Local "local" "Local", Internet "internet" "Internet" }
);
choice!(
    /// How good a bot is; of a match: how good they are, where Normal is
    /// each its own, as the map has them.
    Skill { Normal "normal" "Normal", Easy "easy" "Easy", Hard "hard" "Hard" }
);

impl Skill {
    /// How often it takes a rocket up to a ledge, in percent.
    pub fn rocket_jumps(self) -> &'static str {
        match self {
            Skill::Easy => "0",
            Skill::Hard => "80",
            _ => "40",
        }
    }

    /// How often it jumps, in percent: in a fight, and a little on its way.
    /// (Stuck, they all do.)
    pub fn jumps(self) -> &'static str {
        match self {
            Skill::Easy => "15",
            Skill::Hard => "65",
            _ => "40",
        }
    }

    /// Seconds from shot to shot at the least, as fast as a person clicks (the
    /// pistol and the mouth): a weapon that takes longer is waited for.
    pub fn shoots_every(self) -> f64 {
        match self {
            Skill::Easy => 0.3,
            Skill::Hard => 0.15,
            _ => 0.2,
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
    /// A few words on it, for the menu; there may be none.
    pub about: String,
    pub mode: Mode,
    /// It is for flyers only, or for those on foot, as that mode is.
    pub only: bool,
    pub bots: usize,
    /// One of the player's own maps, which has nothing of ours: it is played
    /// with `maps/kit.json`.
    pub own: bool,
    /// Its mode and bots are what it is best with: not one of the player's
    /// own, unless its name says so ([`BY_NAME`]).
    pub known: bool,
}

impl Arena {
    /// `mode` can be played here.
    pub fn plays(&self, mode: Mode) -> bool {
        !self.only || self.mode.flies() == mode.flies()
    }

    /// The menu has those called DM_ or CTF_ and nothing else.
    pub fn listed(&self) -> bool {
        begins(&self.file, "DM_") || begins(&self.file, "CTF_")
    }

    /// The menu has it in `mode`: where there are flags, only if it is called
    /// CTF_.
    pub fn takes(&self, mode: Mode) -> bool {
        let fits = mode.on_foot() != Mode::Flags || begins(&self.file, "CTF_");
        self.listed() && fits && self.plays(mode)
    }
}

/// However it is written.
fn begins(file: &str, start: &str) -> bool {
    let had = file.get(..start.len());
    had.is_some_and(|f| f.eq_ignore_ascii_case(start))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub game: With,
    pub mode: Mode,
    /// Its place in the list; past its end: the map that is open, which is
    /// in no list.
    pub arena: usize,
    pub bots: usize,
    /// Half of the bots fly, where not everybody does.
    pub mixed: bool,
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
    /// Each player's colour for each of [`crate::KINDS`], of
    /// [`crate::COLOURS`].
    pub colours: [[usize; PLAYERS]; crate::KINDS.len()],
    // Not in the menu.
    pub respawn: f64,
    /// How long nothing hurts a fighter who has just come back.
    pub protection: f64,
    pub flag_return: f64,
    pub intermission: f64,
    /// Seconds the announcer counts before a match, for which nobody moves;
    /// 0: it begins at once.
    pub countdown: f64,
    /// (In the menu, with teams.)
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
            mixed: true,
            skill: Skill::Normal,
            limits: [0, 0, 10],
            time_limit: 900,
            side: 0,
            humans: 1,
            looks: Default::default(),
            colours: crate::KINDS.map(|k| [k.1; PLAYERS]),
            respawn: 3.0,
            protection: 1.5,
            flag_return: 40.0,
            intermission: 12.0,
            countdown: 4.0,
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
            let file = words.next()?.into();
            let mode = Mode::of(words.next()?)?;
            let mut next = words.next()?;
            let (mut only, mut own) = (false, false);
            while let "only" | "own" = next {
                (only, own) = (only || next == "only", own || next == "own");
                next = words.next()?;
            }
            let bots = next.parse().ok().filter(|n| *n <= MOST_BOTS)?;
            let title = words.collect::<Vec<_>>().join(" ");
            let (title, about) = title.split_once(':').unwrap_or((&title, ""));
            Some(Arena {
                file,
                title: title.trim().into(),
                about: about.trim().into(),
                mode,
                only,
                bots,
                own,
                known: true,
            })
        })();
        match read.filter(|a| !a.title.is_empty()) {
            Some(arena) => all.push(arena),
            None => wrong.push(format!("{ARENAS}: '{line}' is no arena")),
        }
    }
    (all, wrong)
}

/// What `text` ([`BY_NAME`]) has as usual for maps by how their names begin:
/// the beginning, the mode and the bots.
fn by_name(text: &str) -> Vec<(&str, Mode, usize)> {
    let rest = |line: &'static str| {
        let split = |l| str::split_once(l, char::is_whitespace);
        move |l| split(l).filter(|(what, _)| *what == line).map(|(_, rest)| rest.trim())
    };
    let numbers = lines(text).filter_map(rest("number"));
    let mut bots = numbers.filter(|n| n.starts_with("bots "));
    let bots = bots.next().and_then(|n| n.rsplit_once(',')?.1.trim().parse().ok());
    let bots = bots.unwrap_or(4).min(MOST_BOTS);
    let named = lines(text).filter_map(rest("named"));
    let read = |l| {
        let (start, usual) = str::split_once(l, ':')?;
        let mut all = (start.trim(), Mode::Free, bots);
        for (what, value) in usual.split(',').filter_map(|u| u.trim().split_once(' ')) {
            match what {
                "mode" => all.1 = Mode::of(value.trim())?,
                "bots" => all.2 = value.trim().parse().ok().filter(|n| *n <= MOST_BOTS)?,
                _ => {}
            }
        }
        Some(all)
    };
    named.filter_map(read).collect()
}

/// All that the menu can have: of `arenas` those that are there, and after
/// them the player's own. `own` has the names of Fio's maps and the player's.
pub fn all_maps(mut arenas: Vec<Arena>, own: &str, names: &str) -> Vec<Arena> {
    arenas.retain(|a| !a.own || own.lines().any(|l| l == a.file));
    let more = own_maps(own, names).filter(|m| !arenas.iter().any(|a| a.file == m.file));
    let more: Vec<_> = more.collect();
    arenas.extend(more);
    arenas
}

/// The player's own maps, of which `text` has the names; `names` is what
/// [`BY_NAME`] says.
pub fn own_maps<'a>(text: &'a str, names: &'a str) -> impl Iterator<Item = Arena> + 'a {
    let known = by_name(names);
    let title = |file: &str| {
        let words = file.replace(['_', '/'], " ");
        words.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let all = text.lines().filter(|l| !l.is_empty());
    all.map(move |file| {
        let fits = known.iter().filter(|(start, ..)| begins(file, start));
        let usual = fits.max_by_key(|(start, ..)| start.len());
        let (mode, bots) = usual.map_or((Mode::Free, 4), |k| (k.1, k.2));
        Arena {
            file: file.into(),
            title: title(file),
            about: "From your maps folder".into(),
            mode,
            only: false,
            bots,
            own: true,
            known: usual.is_some(),
        }
    })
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
            // (What it was called before.)
            "skill" if value == "mixed" => self.skill = Skill::Normal,
            "skill" => self.skill = Skill::of(value)?,
            "frag_limit" => self.limits[0] = number()? as i32,
            "mixed" => self.mixed = yes()?,
            "team_limit" => self.limits[1] = number()? as i32,
            "capture_limit" => self.limits[2] = number()? as i32,
            "time_limit" => self.time_limit = number()? as u32,
            "side" => self.side = usize::from(number()? as usize == 1),
            "humans" => self.humans = (number()? as usize).clamp(1, 2),
            // (`looks` is of when the first was "Yours", as in Settings.)
            "looks" | "figures" | "team_figures" | "fighters" | "team_looks" | "flying_looks" => {
                let old = OLD_LOOKS.iter().position(|l| *l == name);
                let bare = old.is_some() || name == "looks";
                let cast = LOOKS.iter().position(|l| *l == name).or(old).unwrap_or(0);
                let gone = usize::from(name == "looks");
                let all = &mut self.looks[cast];
                for (look, word) in all.iter_mut().zip(value.split(' ')) {
                    // (One of before, when there were more, is the last.)
                    let chosen: usize = word.parse().ok()?;
                    let chosen = chosen.saturating_sub(gone);
                    let chosen = chosen - usize::from(bare && chosen > 0);
                    *look = chosen.min(crate::CASTS[cast].len() - 1);
                }
            }
            "colours" => {
                let all = self.colours.iter_mut().flatten();
                for (colour, word) in all.zip(value.split(' ')) {
                    let of = word.parse().ok();
                    *colour = of.filter(|n| *n < crate::COLOURS.len())?;
                }
            }
            "respawn" => self.respawn = number()?,
            "protection" => self.protection = number()?,
            "flag_return" => self.flag_return = number()?,
            "intermission" => self.intermission = number()?,
            "countdown" => self.countdown = number()?,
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
        let colours = self.colours.map(looks).join(" ");
        format!(
            "game {}\nmode {}\narena {}\nbots {}\nmixed {}\nskill {}\nfrag_limit {frags}\nteam_limit {team}\n\
             capture_limit {captures}\ntime_limit {}\nside {}\nfriendly_fire {}\nhumans {}\n{chosen}colours {colours}\n",
            self.game.word(),
            self.mode.word(),
            self.arena,
            self.bots,
            if self.mixed { "yes" } else { "no" },
            self.skill.word(),
            self.time_limit,
            self.side,
            if self.friendly_fire { "yes" } else { "no" },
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

    /// They are the character `look` of those.
    pub fn choose_look(&mut self, place: usize, look: usize) {
        let cast = self.cast();
        self.looks[cast][place.min(PLAYERS - 1)] = look.min(crate::CASTS[cast].len() - 1);
    }

    pub fn limit(&self) -> i32 {
        self.limits[self.mode.on_foot() as usize]
    }

    /// The menu's row `row` is set to the `at`th it can be. False: no such
    /// row.
    pub fn set_row(&mut self, row: &str, at: usize, arenas: &[Arena]) -> bool {
        fn of<T: Copy>(all: &[T], at: usize) -> T {
            all[at.min(all.len() - 1)]
        }
        match row {
            "Game" => self.game = of(With::ALL, at),
            "Mode" => {
                self.mode = of(Mode::ALL, at);
                // Away from an arena that is not for it: to one made for it.
                // (One that is in no list, and is played all the same, stays.)
                let not = |a: &Arena| !a.takes(self.mode) && (a.listed() || !a.plays(self.mode));
                if arenas.get(self.arena).is_some_and(not) {
                    let best = |a: &Arena| a.mode.on_foot() == self.mode.on_foot();
                    let open = self.open(arenas);
                    let made = open.iter().find(|&&i| best(&arenas[i])).or(open.first());
                    if let Some(&to) = made {
                        self.choose(to, arenas);
                    }
                }
            }
            "Arena" => {
                if let Some(&to) = self.open(arenas).get(at) {
                    self.choose(to, arenas);
                }
            }
            "Bots" => self.bots = at.min(MOST_BOTS),
            "Kinds" => self.mixed = at > 0,
            "Skill" => self.skill = of(&SKILLS, at),
            "Limit" => {
                self.limits[self.mode.on_foot() as usize] = of(self.limits_to_choose(), at);
            }
            "Time" => self.time_limit = of(&TIMES, at),
            "Side" => self.side = at.min(1),
            "Friendly" => self.friendly_fire = at > 0,
            "Humans" => self.humans = at.min(1) + 1,
            _ => return false,
        }
        true
    }

    /// The arenas that the mode can be played in, by their places in the list.
    pub fn open(&self, arenas: &[Arena]) -> Vec<usize> {
        let all = arenas.iter().enumerate();
        all.filter(|(_, a)| a.takes(self.mode)).map(|(i, _)| i).collect()
    }

    fn choose(&mut self, arena: usize, arenas: &[Arena]) {
        let Some(to) = arenas.get(arena).filter(|_| arena != self.arena) else {
            return;
        };
        self.arena = arena;
        // As many bots as it is best with. The mode stays: every arena in the
        // list can be played in it. (Of most maps of the player's own nobody has
        // said how many are best.)
        if to.known {
            self.bots = to.bots;
        }
    }

    fn limits_to_choose(&self) -> &'static [i32; 6] {
        match self.mode.on_foot() {
            Mode::Flags => &[1, 3, 5, 10, 15, 0],
            _ => &[5, 10, 15, 30, 50, 0],
        }
    }

    /// The menu's rows that mean something as it is set. A row changes only
    /// what is below it, so that none moves away from under the pointer.
    pub fn rows(&self, arenas: &[Arena]) -> Vec<Row> {
        let pick = |name, title, options: Vec<String>, chosen| Row {
            name,
            title,
            shown: Shown::Pick { options, chosen },
        };
        let slide = |name, title, at, text| Row {
            name,
            title,
            shown: Shown::Slide { at, text },
        };
        fn place<T: PartialEq>(all: &[T], one: T) -> usize {
            all.iter().position(|v| *v == one).unwrap_or(0)
        }
        fn loud(titles: impl Iterator<Item = &'static str>) -> Vec<String> {
            titles.map(str::to_uppercase).collect()
        }
        let games = loud(With::ALL.iter().map(|g| g.title()));
        let mut rows = vec![pick("Game", "GAME", games, place(With::ALL, self.game))];
        if self.game == With::Local {
            let humans = loud(["1", "2, split screen"].into_iter());
            rows.push(pick("Humans", "PLAYERS HERE", humans, self.humans - 1));
        }
        let open = self.open(arenas);
        let mut titles: Vec<_> = open.iter().map(|&i| arenas[i].title.to_uppercase()).collect();
        let at = open.iter().position(|&i| i == self.arena);
        if at.is_none() {
            titles.push("THIS MAP".into());
        }
        let at = at.unwrap_or(open.len());
        rows.push(pick("Arena", "ARENA", titles, at));
        let modes = loud(Mode::ALL.iter().map(|m| m.title()));
        rows.push(pick("Mode", "MODE", modes, place(Mode::ALL, self.mode)));
        if self.teams() {
            let teams = loud(crate::TEAMS.iter().map(|t| t.title));
            rows.push(pick("Side", "YOUR TEAM", teams, self.side));
            let hurts = loud(["Off", "On"].into_iter());
            let at = usize::from(self.friendly_fire);
            rows.push(pick("Friendly", "FRIENDLY FIRE", hurts, at));
        }
        rows.push(slide("Bots", "BOTS", self.bots, self.bots.to_string()));
        if self.bots > 0 && !self.mode.flies() {
            let kinds = loud(["On foot", "Mixed"].into_iter());
            rows.push(pick("Kinds", "BOTS ARE", kinds, usize::from(self.mixed)));
        }
        if self.bots > 0 {
            let skills = loud(SKILLS.iter().map(|s| s.title()));
            rows.push(pick(
                "Skill",
                "BOT SKILL",
                skills,
                place(&SKILLS, self.skill),
            ));
        }
        let limit = match (self.limit(), self.mode.on_foot()) {
            (0, _) => "NO LIMIT".into(),
            (1, Mode::Flags) => "1 CAPTURE".into(),
            (n, Mode::Flags) => format!("{n} CAPTURES"),
            (n, _) => format!("{n} FRAGS"),
        };
        let at = nearest(self.limits_to_choose(), self.limit());
        rows.push(slide("Limit", "SCORE TO WIN", at, limit));
        let time = match self.time_limit {
            0 => "NO LIMIT".into(),
            s if s % 60 == 0 => format!("{} MIN", s / 60),
            s => format!("{}:{:02}", s / 60, s % 60),
        };
        let at = nearest(&TIMES, self.time_limit);
        rows.push(slide("Time", "TIME LIMIT", at, time));
        rows
    }
}

/// The bots' skill as the menu has it: from the easiest on.
const SKILLS: [Skill; 3] = [Skill::Easy, Skill::Normal, Skill::Hard];
/// The times a match may last, in seconds; the last is for ever.
const TIMES: [u32; 6] = [120, 300, 600, 900, 1800, 0];

/// Where on a slider `value` is: of `all`, whose last is no limit, the first
/// that is no less.
fn nearest<T: Copy + PartialOrd + Default>(all: &[T], value: T) -> usize {
    let most = all.len() - 1;
    if value == T::default() {
        return most;
    }
    let at = all[..most].iter().position(|v| *v >= value);
    at.unwrap_or(most - 1)
}

/// One of the menu's rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: &'static str,
    /// What the menu calls it.
    pub title: &'static str,
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    /// Buttons, of which one is chosen.
    Pick { options: Vec<String>, chosen: usize },
    /// A slider, at its `at`th step, and what is written beside it.
    Slide { at: usize, text: String },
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
            Settings::read("# x\n mode teams\nteam_limit 5\ntime_limit soon\nlives 3\nbots 13");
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
        assert_eq!(shipped().len(), 8);
        let (two, _) = arenas("a flying own only 2 A\nb free 2 B\n");
        assert_eq!([&two[0], &two[1]].map(|a| (a.own, a.only)), [(true, true), (false, false)]);
    }

    #[test]
    fn every_row_is_set_to_all_it_shows_and_is_kept() {
        let mut shipped = shipped();
        // All that ships is seen at once; with the player's own, not all.
        shipped.extend(own_maps("DM_Mine\nctf_yours", ""));
        let all = Settings {
            game: With::Local,
            mode: Mode::Teams,
            time_limit: 100,
            ..Settings::default()
        };
        let names = |s: &Settings| s.rows(&shipped).iter().map(|r| r.name).collect::<Vec<_>>();
        assert_eq!(names(&all), crate::ROWS);
        for row in all.rows(&shipped) {
            let arenas = &shipped;
            let many = match &row.shown {
                Shown::Pick { options, .. } => options.len(),
                Shown::Slide { .. } if row.name == "Bots" => MOST_BOTS + 1,
                Shown::Slide { .. } => 6,
            };
            let mut seen = Vec::new();
            for i in (0..many).chain((0..many).rev()) {
                let mut s = all.clone();
                assert!(s.set_row(row.name, i, arenas));
                let mut back = Settings::default();
                s.kept().lines().for_each(|l| back.give_back(l).unwrap());
                assert_eq!(back, s);
                let now = s.rows(arenas).into_iter().find(|r| r.name == row.name);
                let (at, text) = match now.unwrap().shown {
                    Shown::Pick { options, chosen } => (chosen, options[chosen].clone()),
                    Shown::Slide { at, text } => (at, text),
                };
                assert_eq!(at, i, "{}", row.name);
                seen.push(text);
            }
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), many, "{}: {seen:?}", row.name);
        }
        let arenas = shipped;
        assert!(!Settings::default().set_row("What", 1, &arenas));
        // Only what means something: no team without teams, no skill without
        // bots, no second player but in a local game.
        let mut s = Settings {
            bots: 0,
            humans: 2,
            ..Settings::default()
        };
        let names = |s: &Settings| s.rows(&arenas).iter().map(|r| r.name).collect::<Vec<_>>();
        assert_eq!(
            names(&s),
            ["Game", "Arena", "Mode", "Bots", "Limit", "Time"]
        );
        assert!(!s.two());
        s.set_row("Game", 1, &arenas);
        assert_eq!(names(&s)[..3], ["Game", "Humans", "Arena"]);
        assert!(s.two());
        s.set_row("Game", 2, &arenas);
        assert!(!s.two() && !names(&s).contains(&"Humans"));
        // An arena brings what it is best with; the same again does not.
        let mut s = Settings::default();
        s.set_row("Arena", 1, &arenas);
        assert_eq!((s.arena, s.mode, s.bots), (1, Mode::Free, 7));
        s.bots = 3;
        s.set_row("Arena", 1, &arenas);
        assert_eq!((s.arena, s.bots), (1, 3));
        // In the air it is the same game, to the same score.
        s.mode = Mode::Flying;
        assert!(!s.teams() && s.limit() == 0);
        // Another arena is played as the last one was.
        s.set_row("Arena", 4, &arenas);
        assert_eq!(s.mode, Mode::Flying);
        s.mode = Mode::FlyingFlags;
        assert!(s.teams() && s.limit() == 10);
    }

    /// The player's own maps come after the arenas, called as they can be read;
    /// what was chosen for one of them holds for the next.
    #[test]
    fn own_maps_go_on_where_the_arenas_end() {
        let mut arenas = shipped();
        arenas.retain(|a| !a.only && a.listed());
        let first = arenas.len();
        arenas.extend(own_maps("DM_My hall\nCTF_SHOWCASE\ndm_old/key__test\n", ""));
        let titles: Vec<_> = arenas[first..].iter().map(|a| &a.title[..]).collect();
        assert_eq!(titles, ["DM My hall", "CTF SHOWCASE", "dm old key test"]);
        assert_eq!(arenas[first + 1].file, "CTF_SHOWCASE");
        let mut s = Settings::default();
        s.set_row("Arena", 1, &arenas);
        assert_eq!((s.arena, s.mode, s.bots), (1, Mode::Free, 7));
        s.set_row("Arena", first, &arenas);
        assert_eq!((s.arena, s.mode, s.bots), (first, Mode::Free, 7));
        (s.mode, s.bots) = (Mode::Teams, 7);
        s.set_row("Arena", first + 1, &arenas);
        assert_eq!((s.arena, s.mode, s.bots), (first + 1, Mode::Teams, 7));
        s.set_row("Arena", 99, &arenas);
        assert_eq!(s.arena, first + 1);
    }

    /// The owner's: nothing but DM_ and CTF_ maps, the CTF_ ones alone where
    /// there are flags; DM Space and DM Overgrown stand with the others.
    #[test]
    fn the_menu_has_dm_and_ctf_maps_only() {
        let names = include_str!("../game/data/own_maps.txt");
        let own = "_SHOWCASE\nAtrium\nctf_mine\nDM_Mine\nDM_Overgrown\nDM_Space\nDMZ\n";
        let all = all_maps(shipped(), own, names);
        let of = |mode, all: &[Arena]| {
            let s = Settings { mode, ..Settings::default() };
            s.open(all).iter().map(|&i| all[i].file.clone()).collect::<Vec<_>>().join(" ")
        };
        let dm = "DM_Retro DM_Fan DM_Space DM_Overgrown CTF_Tunnel CTF_Hexagon";
        for mode in [Mode::Free, Mode::Teams] {
            assert_eq!(of(mode, &all), format!("{dm} ctf_mine DM_Mine"));
        }
        assert_eq!(of(Mode::Flags, &all), "CTF_Tunnel CTF_Hexagon ctf_mine");
        assert_eq!(of(Mode::Flying, &all), format!("{dm} CTF_Fortress ctf_mine DM_Mine"));
        assert_eq!(of(Mode::FlyingFlags, &all), "CTF_Tunnel CTF_Hexagon CTF_Fortress ctf_mine");
        // Those of Fio's folder are in it only when they are there.
        let without = all_maps(shipped(), "", names);
        assert_eq!(of(Mode::Free, &without), "DM_Retro DM_Fan CTF_Tunnel CTF_Hexagon");
        // With flags one goes on from a DM_ map; a map that is in no list stays.
        let at = |file: &str| all.iter().position(|a| a.file == file).unwrap();
        let mut s = Settings { arena: at("DM_Space"), ..Settings::default() };
        s.set_row("Mode", 2, &all);
        assert_eq!(all[s.arena].file, "CTF_Tunnel");
        s.set_row("Mode", 0, &all);
        assert_eq!(all[s.arena].file, "CTF_Tunnel");
        s.arena = at("crossfire");
        s.set_row("Mode", 1, &all);
        assert_eq!(all[s.arena].file, "crossfire");
    }

    /// A map whose name says what it is for brings its bots; so does the file
    /// that ships.
    #[test]
    fn a_name_says_what_an_own_map_is_best_with() {
        let names = include_str!("../game/data/own_maps.txt");
        let of = |text| own_maps(text, names).map(|a| (a.mode, a.bots, a.known)).collect::<Vec<_>>();
        let all = of("DM_Tower\nctf_x\nCTF_Fortress2\nHall\nDM");
        let known = |mode| (mode, 7, true);
        let not = (Mode::Free, 4, false);
        assert_eq!(all, [known(Mode::Free), known(Mode::Flags), known(Mode::FlyingFlags), not, not]);
        assert_eq!(by_name("number bots Bots: 0 to 8, 5\nnamed A_: mode teams, bots 2\nnamed B_\nnamed C_: mode x\nnamed D_:"),
            [("A_", Mode::Teams, 2), ("D_", Mode::Free, 5)]);
        let mut arenas = shipped();
        let first = arenas.len();
        arenas.extend(own_maps("DM_Tower\nHall", names));
        let mut s = Settings { bots: 2, ..Settings::default() };
        s.choose(first + 1, &arenas);
        assert_eq!(s.bots, 2);
        s.choose(first, &arenas);
        assert_eq!((s.bots, s.mode), (7, Mode::Free));
    }

    /// Where everybody flies nobody can be somebody on foot, whatever they
    /// were before or a file says.
    #[test]
    fn only_flyers_are_to_be_chosen_in_the_flying_modes() {
        for mode in [Mode::Flying, Mode::FlyingFlags] {
            let mut s = Settings { mode, mixed: true, ..Settings::default() };
            let all = crate::CASTS[s.cast()];
            assert_eq!(all.len(), 2, "{all:?}");
            assert!(all.iter().all(|c| c.1.starts_with("Flyer") || c.1.starts_with("Angel")));
            for place in 0..PLAYERS {
                for look in [0, 1, 5, usize::MAX] {
                    s.choose_look(place, look);
                    assert!(s.look(place) < all.len());
                }
            }
        }
    }

    /// CTF Fortress is for flyers: on foot it is not in the list, and who goes
    /// on to one of those modes goes on to another arena.
    #[test]
    fn an_arena_for_flyers_is_in_the_list_in_their_modes_only() {
        let arenas = shipped();
        let titles = |s: &Settings| match s.rows(&arenas).remove(1).shown {
            Shown::Pick { options, chosen } => (options.clone(), options[chosen].clone()),
            other => panic!("{other:?}"),
        };
        let fortress = "CTF FORTRESS".to_string();
        let mut s = Settings::default();
        for (at, mode) in Mode::ALL.iter().enumerate() {
            s.set_row("Mode", at, &arenas);
            let there = titles(&s).0.contains(&fortress);
            assert_eq!(there, mode.flies(), "{mode:?}");
        }
        let last = titles(&s).0.iter().position(|t| *t == fortress).unwrap();
        s.set_row("Arena", last, &arenas);
        assert_eq!((titles(&s).1, s.bots), (fortress, 7));
        s.set_row("Mode", 2, &arenas);
        assert_eq!((titles(&s).1, s.mode), ("CTF TUNNEL".into(), Mode::Flags));
    }

    /// The list has them all; a map that is none of them stands at the end.
    #[test]
    fn the_list_has_every_arena() {
        let text: String = (0..9).map(|i| format!("DM_a{i} free 2 A{i}: some words\n")).collect();
        let (arenas, wrong) = arenas(&text);
        assert!(wrong.is_empty() && arenas[5].about == "some words");
        let shown = |s: &Settings| match s.rows(&arenas).remove(1).shown {
            Shown::Pick { options, chosen } => (options.join(" "), chosen),
            other => panic!("{other:?}"),
        };
        let mut s = Settings::default();
        s.set_row("Arena", 8, &arenas);
        assert_eq!(shown(&s), ("A0 A1 A2 A3 A4 A5 A6 A7 A8".into(), 8));
        s.arena = 9;
        assert_eq!(shown(&s), ("A0 A1 A2 A3 A4 A5 A6 A7 A8 THIS MAP".into(), 9));
    }
}

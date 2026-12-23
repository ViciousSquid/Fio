//! A small deathmatch: whoever is in the arena, players and bots, fights
//! until somebody has the frags or the time is up; then the scores are shown,
//! and the next match begins. `README.md` says how to build and play it.
//!
//! The map has all that is not a rule: the arena and its navigation, the
//! supplies, who the bots are (every monster is one) and where fighters begin
//! (every Player Start). The GUIs are brushes named `Clock`, `Feed` and
//! `Board`, and the LogicState `Match` holds what the clock shows, so that the
//! map's own wires can use it as well.
//!
//! Fio's monsters see, shoot and find their way by themselves. What is done
//! here is what makes them bots: who wants what (`brain.rs`), and orders.

mod brain;
mod rules;

use brain::{Bot, Kind, Supply, Want};
use fio_game_sdk::{game, Fio, Game, Hit, Near, Object};
use rules::Rules;
use std::borrow::Cow;

const TICKS: f64 = 60.0;
/// The bots think again after so many ticks.
const THINK: u32 = 15;
/// How far they see.
const SIGHT: f64 = 1024.0;
/// Nobody is brought back this near to somebody, if it can be helped.
const TOO_NEAR: f64 = 700.0;
/// Kills told of at once.
const FEED: usize = 4;
/// Two sides: `player` is Fio's word for the players' own.
const TEAMS: [(&str, &str, &str); 2] = [
    ("Blue", "player", "[60, 120, 220]"),
    ("Red", "1", "[200, 60, 50]"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Fighting,
    Over,
}

#[derive(Default)]
struct Fighter {
    who: Object,
    /// Its UUID, or `!player`: what a command and a saved game need.
    id: String,
    title: String,
    bot: bool,
    team: usize,
    frags: i32,
    deaths: u32,
    /// Dead, and back in so many ticks.
    away: Option<u32>,
    /// Ticks for which nothing hurts it.
    safe: u32,
    /// It has better than the pistol.
    armed: bool,
    wants: Want,
}

#[derive(Default)]
struct Deathmatch {
    rules: Rules,
    // What a saved game keeps.
    phase: Phase,
    /// Ticks left of the match, or until the next one.
    left: u32,
    fighters: Vec<Fighter>,
    feed: Vec<String>,
    last_spot: usize,
    // What is found again after a load.
    supplies: Vec<(Object, Kind)>,
    spots: Vec<Object>,
    clock: Object,
    feed_board: Object,
    board: Object,
    // Kept from tick to tick, so that a tick makes no new lists.
    near: Vec<Near>,
}

fn ticks(seconds: f64) -> u32 {
    (seconds * TICKS) as u32
}

/// The object of a type that has this name. (Fio finds one by its UUID.)
fn named(fio: &Fio, kind: &str, name: &str) -> Object {
    let is = |who: &Object| fio.property(*who, "name").as_deref() == Some(name);
    let found = fio.find(kind).into_iter().find(is);
    if found.is_none() {
        fio.log(&format!("The map has no {kind} named {name}"));
    }
    found.unwrap_or(Object::NONE)
}

impl Deathmatch {
    /// What a new game and a loaded one both need.
    fn begin(&mut self, fio: &Fio) {
        let (rules, wrong) = Rules::read(&fio.data_text(rules::FILE).unwrap_or_default());
        self.rules = rules;
        wrong.iter().for_each(|line| fio.log(line));
        fio.helpers(1);
        for output in ["OnDeath", "OnPlayerDeath", "OnPickup"] {
            fio.listen(Object::NONE, output);
        }
        self.spots = fio.find("playerstart");
        self.clock = named(fio, "logic_state", "Match");
        self.feed_board = named(fio, "brush", "Feed");
        self.board = named(fio, "brush", "Board");
        let kind = |who: &Object| match fio.property(*who, "collect_type")?.as_str() {
            "health" => Some((*who, Kind::Health)),
            "ammo" => Some((*who, Kind::Ammo)),
            "item" => Some((*who, Kind::Weapon)),
            _ => None,
        };
        self.supplies = fio.find("prop_physics").iter().filter_map(kind).collect();
    }

    /// Everybody who is there and not yet in the match: a second player may
    /// come into it at any time.
    fn join(&mut self, fio: &Fio) {
        for (kind, bot) in [("player", false), ("monster", true)] {
            for who in fio.find(kind) {
                if self.place_of(who).is_some() {
                    continue;
                }
                let Some(id) = fio.name(who) else { continue };
                let title = match bot {
                    true => fio.property(who, "name").unwrap_or_default(),
                    false => ["You", "Player 2"][usize::from(id != "!player")].into(),
                };
                // Turn about, but for the players: they are on one side.
                let team = if bot { self.fighters.len() % 2 } else { 0 };
                if bot {
                    let (_, side, tint) = TEAMS[team];
                    if self.rules.teams {
                        fio.set_property(who, "team", side);
                        fio.set_property(who, "tint", tint);
                    } else {
                        // Each a team of its own.
                        fio.set_property(who, "team", &title);
                    }
                    fio.command(&format!("speed {id} {}", self.rules.bot_speed));
                }
                self.fighters.push(Fighter {
                    who,
                    id,
                    title,
                    bot,
                    team,
                    ..Fighter::default()
                });
            }
        }
    }

    fn place_of(&self, who: Object) -> Option<usize> {
        self.fighters.iter().position(|f| f.who == who)
    }

    /// A new match, for everybody in the world as it is.
    fn begin_match(&mut self, fio: &Fio) {
        self.join(fio);
        self.phase = Phase::Fighting;
        self.left = ticks(self.rules.time_limit);
        self.feed.clear();
        self.last_spot = (fio.random() * self.spots.len() as f64) as usize;
        for i in 0..self.fighters.len() {
            let f = &mut self.fighters[i];
            (f.frags, f.deaths) = (0, 0);
            if f.bot {
                fio.input(f.who, "Enable", "");
            }
            let spot = (self.last_spot + 1) % self.spots.len().max(1);
            self.bring_back(fio, i, spot);
        }
        for (supply, _) in &self.supplies {
            fio.input(*supply, "Respawn", "");
        }
        fio.input(self.board, "GuiOff", "");
        self.show_feed(fio);
        self.show_scores(fio);
        self.show_clock(fio);
    }

    fn end_match(&mut self, fio: &Fio) {
        self.phase = Phase::Over;
        self.left = ticks(self.rules.intermission).max(1);
        for f in &self.fighters {
            if f.bot {
                fio.input(f.who, "Disable", "");
            }
        }
        self.show_scores(fio);
        fio.log(&format!("The match is over. {}", self.leader()));
        fio.input(self.board, "GuiOn", "");
    }

    /// A place to come back at: any that nobody is near, if there is one.
    fn free_spot(&mut self, fio: &Fio) -> usize {
        let here: Vec<Object> = self
            .fighters
            .iter()
            .filter(|f| f.away.is_none())
            .map(|f| f.who)
            .collect();
        fio.near(&self.spots, &here, TOO_NEAR, 1, &mut self.near);
        let last = self.last_spot;
        let free = |i: &usize| *i != last && self.near.iter().all(|n| n.from as usize != *i);
        let mut spots: Vec<usize> = (0..self.spots.len()).filter(free).collect();
        if spots.is_empty() {
            spots.extend(0..self.spots.len());
        }
        spots
            .get((fio.random() * spots.len() as f64) as usize)
            .copied()
            .unwrap_or(0)
    }

    fn bring_back(&mut self, fio: &Fio, i: usize, spot: usize) {
        self.last_spot = spot;
        let f = &mut self.fighters[i];
        (f.away, f.safe, f.armed, f.wants) =
            (None, ticks(self.rules.protection), false, Want::Fight);
        let spot = self
            .spots
            .get(spot)
            .and_then(|s| fio.name(*s))
            .unwrap_or_default();
        fio.command(&format!("respawn {} {spot}", f.id));
    }

    /// `victim` has died, and who did it is known, or nobody did.
    fn died(&mut self, fio: &Fio, victim: usize, killer: Option<usize>) {
        if self.phase == Phase::Over || self.fighters[victim].away.is_some() {
            return;
        }
        let wait = ticks(self.rules.respawn);
        let v = &mut self.fighters[victim];
        (v.deaths, v.away) = (v.deaths + 1, Some(wait));
        let died = v.title.clone();
        let line = match killer {
            Some(k) if k != victim => {
                let friend =
                    self.rules.teams && self.fighters[k].team == self.fighters[victim].team;
                let k = &mut self.fighters[k];
                k.frags += if friend { -1 } else { 1 };
                format!("{} killed {died}", k.title)
            }
            _ => {
                self.fighters[victim].frags -= 1;
                format!("{died} died")
            }
        };
        fio.log(&line);
        self.feed.push(line);
        if self.feed.len() > FEED {
            self.feed.remove(0);
        }
        self.show_feed(fio);
        self.show_scores(fio);
        if self.rules.frag_limit > 0 && self.best().1 >= self.rules.frag_limit {
            self.end_match(fio);
        }
    }

    /// Who leads and with how many frags: a fighter, or a side.
    fn best(&self) -> (String, i32, bool) {
        let scores: Vec<(String, i32)> = if self.rules.teams {
            let of = |team| {
                self.fighters
                    .iter()
                    .filter(move |f| f.team == team)
                    .map(|f| f.frags)
                    .sum()
            };
            (0..2).map(|t| (TEAMS[t].0.into(), of(t))).collect()
        } else {
            self.fighters
                .iter()
                .map(|f| (f.title.clone(), f.frags))
                .collect()
        };
        let most = scores.iter().map(|s| s.1).max().unwrap_or(0);
        let mut first = scores.into_iter().filter(|s| s.1 == most);
        let name = first.next().map_or(String::new(), |s| s.0);
        (name, most, first.next().is_some())
    }

    fn leader(&self) -> String {
        match (self.best(), self.phase) {
            ((_, most, true), Phase::Fighting) => format!("Level at {most}"),
            ((_, most, true), Phase::Over) => format!("A draw at {most}"),
            ((name, most, _), Phase::Fighting) => match self.rules.frag_limit {
                0 => format!("{name}: {most}"),
                limit => format!("{name}: {most} of {limit}"),
            },
            ((name, most, _), Phase::Over) => format!("First: {name}, with {most}"),
        }
    }

    // What the screens show.

    fn show_clock(&self, fio: &Fio) {
        let seconds = self.left.div_ceil(TICKS as u32);
        fio.input(
            self.clock,
            "SetValue",
            &format!("clock:string={}:{:02}", seconds / 60, seconds % 60),
        );
        let foot = match self.phase {
            Phase::Fighting => "R: a new match".into(),
            Phase::Over => format!("The next match begins in {seconds}, or with R"),
        };
        fio.input(self.board, "SetGuiText", &format!("foot,{foot}"));
    }

    fn show_feed(&self, fio: &Fio) {
        fio.input(
            self.feed_board,
            "SetGuiText",
            &format!("feed,{}", self.feed.join("\\n")),
        );
    }

    fn show_scores(&self, fio: &Fio) {
        fio.input(
            self.clock,
            "SetValue",
            &format!("leader:string={}", self.leader()),
        );
        let mut rows: Vec<&Fighter> = self.fighters.iter().collect();
        rows.sort_by_key(|f| (self.rules.teams.then_some(f.team), -f.frags, f.deaths));
        let column = |of: &dyn Fn(&Fighter) -> String| {
            rows.iter().map(|f| of(f)).collect::<Vec<_>>().join("\\n")
        };
        let name = |f: &Fighter| match self.rules.teams {
            true => format!("{} ({})", f.title, TEAMS[f.team].0),
            false => f.title.clone(),
        };
        for (element, text) in [
            (
                "title",
                if self.phase == Phase::Over {
                    self.leader()
                } else {
                    "Scores".into()
                },
            ),
            ("names", column(&name)),
            ("frags", column(&|f| f.frags.to_string())),
            ("deaths", column(&|f| f.deaths.to_string())),
        ] {
            fio.input(self.board, "SetGuiText", &format!("{element},{text}"));
        }
    }

    // The bots.

    /// Tell the helper how things are; what it answers comes to `helped` in
    /// the next tick.
    fn ask(&mut self, fio: &Fio) {
        let here: Vec<usize> = (0..self.fighters.len())
            .filter(|&i| self.fighters[i].away.is_none())
            .collect();
        let bots: Vec<usize> = here
            .iter()
            .copied()
            .filter(|&i| self.fighters[i].bot)
            .collect();
        let object = |list: &[usize]| -> Vec<Object> {
            list.iter().map(|&i| self.fighters[i].who).collect()
        };
        // (All that one sees: the nearest may be a friend.)
        fio.sees(
            &object(&bots),
            &object(&here),
            SIGHT,
            here.len() as u32,
            &mut self.near,
        );
        let foe = |a: usize, b: usize| {
            !self.rules.teams || self.fighters[a].team != self.fighters[b].team
        };
        let mut now = Vec::new();
        for (n, &i) in bots.iter().enumerate() {
            let f = &self.fighters[i];
            let Some([x, _, z]) = fio.position(f.who) else {
                continue;
            };
            let seen = self
                .near
                .iter()
                .find(|s| s.from as usize == n && foe(i, here[s.to as usize]));
            now.push(Bot {
                who: i as u8,
                armed: f.armed,
                at: [x as f32, z as f32],
                health: fio.number(f.who, "health").unwrap_or(0.0) as f32,
                ammo: fio.number(f.who, "ammo").unwrap_or(0.0) as f32,
                enemy: seen.map_or(f32::MAX, |s| s.distance),
                wants: f.wants,
            });
        }
        let there = |(which, (who, kind)): (usize, &(Object, Kind))| {
            let taken = fio.property(*who, "collect_collected").as_deref() == Some("true");
            let [x, _, z] = fio.position(*who).filter(|_| !taken)?;
            Some(Supply {
                which: which as u8,
                kind: *kind,
                at: [x as f32, z as f32],
            })
        };
        let supplies: Vec<Supply> = self.supplies.iter().enumerate().filter_map(there).collect();
        fio.give(0, &brain::job(&now, &supplies));
    }

    /// Have bot `i` do as it wants. A monster goes for an enemy before it
    /// goes where it is told, so one that is to fetch something is made
    /// `non_hostile` for as long. `walk_to` is what the console's `walkto`
    /// sets: by the map's navigation, to an object, after it if it moves.
    fn order(&mut self, fio: &Fio, i: usize, wants: Want) {
        self.fighters[i].wants = wants;
        let to = match wants {
            // (To its place: it stops short of a thing.)
            Want::Supply(which) => {
                let at = self
                    .supplies
                    .get(usize::from(which))
                    .and_then(|s| fio.position(s.0));
                at.map(|[x, y, z]| format!("{x} {y} {z}"))
            }
            Want::Fight => self.quarry(i).map(|q| self.fighters[q].id.clone()),
        };
        let bot = self.fighters[i].who;
        fio.set_property(
            bot,
            "non_hostile",
            if wants == Want::Fight {
                "false"
            } else {
                "true"
            },
        );
        fio.set_property(bot, "walk_to", &to.unwrap_or_default());
    }

    /// Whom bot `i` goes looking for while it sees nobody: the best of the
    /// others.
    fn quarry(&self, i: usize) -> Option<usize> {
        let me = &self.fighters[i];
        let foe = |f: &Fighter| {
            f.who != me.who && f.away.is_none() && !(self.rules.teams && f.team == me.team)
        };
        let foes = self.fighters.iter().enumerate().filter(|(_, f)| foe(f));
        foes.max_by_key(|(place, f)| (f.frags, std::cmp::Reverse(*place)))
            .map(|(place, _)| place)
    }
}

// A saved game. The world, the GUIs and Fio's own part of the monsters are in
// it without this; here is what only the match knows, as lines of text.

impl Deathmatch {
    fn kept(&self) -> String {
        let over = u8::from(self.phase == Phase::Over);
        let mut text = format!("match\t{over}\t{}\t{}\n", self.left, self.last_spot);
        for line in &self.feed {
            text += &format!("feed\t{line}\n");
        }
        for f in &self.fighters {
            let away = f.away.map_or(-1, i64::from);
            let wants = if let Want::Supply(which) = f.wants {
                i64::from(which)
            } else {
                -1
            };
            let (bot, armed) = (u8::from(f.bot), u8::from(f.armed));
            text += &format!(
                "fighter\t{}\t{bot}\t{}\t{}\t{}\t",
                f.id, f.team, f.frags, f.deaths
            );
            text += &format!("{away}\t{}\t{armed}\t{wants}\t{}\n", f.safe, f.title);
        }
        text
    }

    fn give_back(&mut self, fio: &Fio, text: &str) -> Option<()> {
        for line in text.lines() {
            let (what, rest) = line.split_once('\t')?;
            let mut words = rest.split('\t');
            match what {
                "match" => {
                    self.phase = if words.next()? == "1" {
                        Phase::Over
                    } else {
                        Phase::Fighting
                    };
                    self.left = words.next()?.parse().ok()?;
                    self.last_spot = words.next()?.parse().ok()?;
                }
                "feed" => self.feed.push(rest.into()),
                "fighter" => {
                    let id = words.next()?;
                    let mut number = || words.next()?.parse::<i64>().ok();
                    self.fighters.push(Fighter {
                        // (Objects have other numbers now.)
                        who: fio.object(id),
                        id: id.into(),
                        bot: number()? != 0,
                        team: number()? as usize % TEAMS.len(),
                        frags: number()? as i32,
                        deaths: number()? as u32,
                        away: u32::try_from(number()?).ok(),
                        safe: number()? as u32,
                        armed: number()? != 0,
                        wants: u8::try_from(number()?).map_or(Want::Fight, Want::Supply),
                        title: words.next()?.into(),
                    });
                }
                _ => return None,
            }
        }
        (!self.fighters.is_empty()).then_some(())
    }
}

impl Game for Deathmatch {
    fn start(&mut self, fio: &Fio) {
        self.begin(fio);
        self.begin_match(fio);
    }

    fn tick(&mut self, fio: &Fio, _dt: f64) {
        self.left = self.left.saturating_sub(1);
        if self.left.is_multiple_of(TICKS as u32) {
            self.join(fio);
            self.show_clock(fio);
        }
        match self.phase {
            Phase::Over if self.left == 0 => self.begin_match(fio),
            Phase::Over => {}
            Phase::Fighting if self.left == 0 => self.end_match(fio),
            Phase::Fighting => {
                for i in 0..self.fighters.len() {
                    let f = &mut self.fighters[i];
                    f.safe = f.safe.saturating_sub(1);
                    match &mut f.away {
                        Some(0) => {
                            let spot = self.free_spot(fio);
                            self.bring_back(fio, i, spot);
                        }
                        Some(left) => *left -= 1,
                        None => {}
                    }
                }
                if self.left.is_multiple_of(THINK) {
                    self.ask(fio);
                }
            }
        }
    }

    fn help(&mut self, job: &[u8]) -> Vec<u8> {
        brain::think(job)
    }

    fn helped(&mut self, fio: &Fio, _helper: u32, answer: &[u8]) {
        for (i, wants) in brain::answer(answer) {
            if self.phase == Phase::Fighting
                && self.fighters.get(i).is_some_and(|f| f.away.is_none())
            {
                self.order(fio, i, wants);
            }
        }
    }

    fn output(&mut self, fio: &Fio, source: Object, output: &str, value: &str, activator: Object) {
        let by = |id: &str| {
            if id.is_empty() {
                None
            } else {
                self.place_of(fio.object(id))
            }
        };
        match output {
            "OnDeath" => {
                if let Some(victim) = self.place_of(source) {
                    self.died(fio, victim, by(value));
                }
            }
            // The Player Start says so; the player who died set it off.
            "OnPlayerDeath" => {
                if let Some(victim) = self.place_of(activator) {
                    self.died(fio, victim, by(value));
                }
            }
            "OnPickup" => {
                if let Some(i) = self.place_of(source) {
                    self.fighters[i].armed |= matches!(value, "gun2" | "gun3");
                }
            }
            _ => {}
        }
    }

    fn key(&mut self, fio: &Fio, _player: Object, key: &str, down: bool) {
        match key {
            "R" if down => self.begin_match(fio),
            "Tab" if self.phase == Phase::Fighting => {
                fio.input(self.board, if down { "GuiOn" } else { "GuiOff" }, "");
            }
            _ => {}
        }
    }

    /// Nothing hurts after the match, nor those who have just come back, and
    /// nobody hurts their own side.
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        let Some(victim) = self.place_of(hit.victim).map(|i| &self.fighters[i]) else {
            return hit.damage;
        };
        let attacker = self.place_of(hit.attacker).map(|i| &self.fighters[i]);
        let friend = self.rules.teams
            && attacker.is_some_and(|a| a.team == victim.team && a.who != victim.who);
        if self.phase == Phase::Over || victim.safe > 0 || friend {
            0.0
        } else {
            hit.damage
        }
    }

    fn save(&mut self) -> Cow<'_, [u8]> {
        self.kept().into_bytes().into()
    }

    fn load(&mut self, fio: &Fio, state: &[u8]) {
        self.begin(fio);
        let read = std::str::from_utf8(state)
            .ok()
            .and_then(|text| self.give_back(fio, text));
        if read.is_none() {
            fio.log("The saved match cannot be read: here is a new one");
            self.feed.clear();
            self.fighters.clear();
            self.begin_match(fio);
        }
    }
}

game!(Deathmatch, before_hit);

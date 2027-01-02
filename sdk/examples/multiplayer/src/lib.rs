//! Multiplayer: Deathmatch, Team Deathmatch and Capture the Flag, on foot or
//! with everybody flying, against bots and beside a second player, in any of the package's maps. `README.md` says how
//! to build and play it, and how to add an arena.
//!
//! A map has all that is not a rule: the walls and the navigation, the
//! supplies, twelve monsters, who are the bots, the Player Starts, where
//! fighters come back, and for Capture the Flag two Props named `Red flag`
//! and `Blue flag` (or, as the teams are called, `Orange flag` and `Avocado
//! flag`). The GUIs are brushes named `Clock`, `Status`, `Board` and `Menu`;
//! the LogicState `Match` holds what the clock shows.
//!
//! Fio's monsters see, shoot and find their way by themselves, over the map's
//! own navigation. What is done here is what makes them bots: what each of
//! them sees and hears, and no more than that (`mind.rs`), what it has
//! learned (`lessons.rs`), what it wants (`brain.rs`), and orders.
//!
//! A map of the player's own has none of that: Fio puts what is in
//! `maps/kit.json` into it (`map <name> with kit`).

mod brain;
mod flags;
mod lessons;
#[cfg(test)]
mod map_tests;
mod mind;
mod rules;
mod settings;
mod spots;
mod storms;

use brain::{Bot, Busy, Case, Kind, Supply, Task, Want};
use fio_game_sdk::{game, Fio, Game, Hit, HitKind, Near, Object};
use flags::{At, Event, Flag, Toucher};
use lessons::Book;
use mind::{Bout, Last, Mind};
use rules::Rules;
use settings::{Arena, Mode, Row, Settings, Shown, Skill, With};
use spots::Spot;
use std::borrow::Cow;

const TICKS: f64 = 60.0;
/// With fewer bots than this there is no fight to watch.
const FIGHT: usize = 2;
/// The bots think again after so many ticks.
const THINK: u32 = 15;
/// Between two looks at the heat map.
const LEARN: u32 = 300;
/// From here a bot takes note of a supply it sees.
const NOTICES: f64 = 800.0;
/// How far they see, and hear a shot: no farther than Fio's monsters, and
/// only with no wall between.
const SIGHT: f64 = 1024.0;
/// They hear somebody walk from here,
const STEPS: f32 = 250.0;
/// How near a bot hears somebody collect something, through walls too: as far
/// as Fio has players hear it.
const COLLECTS: f64 = 768.0;
/// and see what is this far to either side of where they look (its cosine).
const VIEW: f64 = 0.5;
/// They are there.
const THERE: f32 = 200.0;
/// So near to what it has come for, a bot sees whether it still lies there.
const AT_IT: f32 = 100.0;
/// What happens this near a place happens there.
const NEAR_PLACE: f32 = 600.0;
/// A thief told of or seen longer ago than this is somewhere else.
const THIEF: u32 = 600;
/// Who was so near what they were after may want revenge for it.
const ALMOST: f32 = 600.0;
/// So long they want it, in ticks; and what somebody can have coming.
const REVENGE: u32 = 1200;
const MOST_AGGRO: u32 = 20;
const MINUTE: u32 = 3600;
/// Haste: how long it lasts, in seconds; and what it does to how fast one is,
/// on foot, in the air and with a weapon.
const HASTE: u32 = 10;
const HASTENS: f64 = 2.0;
/// Times a monster's usual speed (90 units a second) a bot is as fast as a
/// player, who runs at 300: every bot, always. Nor does any do more damage,
/// or less: how good it is, is how it aims, reacts and thinks.
const RUNS: f64 = 300.0 / 90.0;
/// Its picture, which the HUD shows as it does a key, and its numbers.
const HASTE_ICON: &str = "assets/sprites/multiplayer/haste.png";
/// It sounds from whoever takes it and goes along with them: once, for its
/// loop is silence, and is taken away after so many seconds.
const HASTE_SOUND: &str = "assets/sounds/multiplayer/haste.wav";
const HASTE_SOUNDS: u32 = 3;
/// Rage: how long it lasts, in seconds, its picture, its numbers and the
/// screams whoever has it screams all the while.
const RAGE: u32 = 8;
/// Whoever a hit gives so much more damage than they had health left is
/// blown to pieces, of the 100 one begins with.
const GIBBED_BY: f64 = 40.0;
const RAGE_ICON: &str = "assets/sprites/multiplayer/rage.png";
/// The light whoever has it gives off, in the red of its picture.
const RAGE_RED: &str = "255 31 26";
/// What writhes round the edges of their screen: like embers.
const RAGE_EDGES: &str = "255 68 18";
const RAGE_NUMBERS: &str = "assets/sprites/multiplayer/rage_count";
const SCREAMS: [&str; 2] = [
    "assets/sounds/multiplayer/rage1.wav",
    "assets/sounds/multiplayer/rage2.wav",
];
/// A flyer's own.
const FLYER_SCREAMS: [&str; 2] = [
    "assets/sounds/multiplayer/rageflyer1.wav",
    "assets/sounds/multiplayer/rageflyer2.wav",
];
/// Heard everywhere when a flag is taken from its own place, and when one is
/// captured.
/// What bots cry when they are hurt and when they die: as Fio's players do.
const PAIN: [&str; 3] = ["pain01.mp3", "pain02.mp3", "pain03.mp3"];
const DEATH: &str = "death.mp3";
const FLAG_TAKEN: &str = "assets/sounds/multiplayer/flag_taken.mp3";
const CAPTURED: &str = "assets/sounds/multiplayer/captured.mp3";
/// The time is up.
const BUZZER: &str = "assets/sounds/multiplayer/buzzer.ogg";
/// A match has any one of them, its intro first and, as it is over, its
/// ending (Fio finds both beside it). They are equally loud.
const TRACKS: [&str; 9] = [
    "assets/music/Track 01.ogg",
    "assets/music/Track 02.ogg",
    "assets/music/Track 03.ogg",
    "assets/music/Track 04.ogg",
    "assets/music/Track 05.ogg",
    "assets/music/Track 06.ogg",
    "assets/music/Track 07.ogg",
    "assets/music/Track 08.ogg",
    "assets/music/Track 09.ogg",
];
/// How loud, of what each player has in Settings: the shots are to be heard.
const MUSIC: f64 = 0.5;
/// How long they are, in seconds: the announcer speaks after them.
const FLAG_TAKEN_LASTS: f64 = 2.8;
const CAPTURED_LASTS: f64 = 1.3;
const BUZZER_LASTS: f64 = 1.5;
/// What the announcer says, in the voice each player has chosen: before a
/// match, and of the flags and the teams, Orange first. Of a capture they say
/// who scores.
const COUNT: &str = "assets/sounds/multiplayer/{options.announcer}_321.mp3";
const RETURNED: [&str; 2] = [
    "assets/sounds/multiplayer/{options.announcer}_orange_returned.mp3",
    "assets/sounds/multiplayer/{options.announcer}_green_returned.mp3",
];
const SCORES: [&str; 2] = [
    "assets/sounds/multiplayer/{options.announcer}_orange_scores.mp3",
    "assets/sounds/multiplayer/{options.announcer}_green_scores.mp3",
];
const WINS: [&str; 2] = [
    "assets/sounds/multiplayer/{options.announcer}_orange_wins.mp3",
    "assets/sounds/multiplayer/{options.announcer}_green_wins.mp3",
];
/// Its `3` comes as three seconds are left, when it begins so many before.
const COUNTING: f64 = 3.25;
/// And how many seconds there still are.
const REMAINING: [(f64, &str); 3] = [
    (
        600.0,
        "assets/sounds/multiplayer/{options.announcer}_10mins_remaining.mp3",
    ),
    (
        300.0,
        "assets/sounds/multiplayer/{options.announcer}_5mins_remaining.mp3",
    ),
    (
        60.0,
        "assets/sounds/multiplayer/{options.announcer}_1min_remaining.mp3",
    ),
];
/// How long the announcer takes for one, and how many can wait: of more than
/// that nobody wants to hear any more.
const SAYING: f64 = 2.3;
const WAITING: usize = 4;
/// The teams' flags, as whoever carries one wears it.
const FLAGS: [&str; 2] = [
    "assets/sprites/multiplayer/red_flag.png",
    "assets/sprites/multiplayer/blue_flag.png",
];
const NUMBERS: &str = "assets/sprites/multiplayer/count";
/// A bot is off to where Haste comes back so many ticks before it does.
const EARLY: u32 = 240;
/// With the skill Easy the bots shoot only so many times as often as usual.
const HANDICAP: f64 = 0.7;
/// See [`Fighter::bare`].
const BARE: u32 = 8;
/// How far from its flag a guard goes about.
const WATCHED: f32 = 640.0;
/// How much longer than the shortest a way may be that a bot takes, in
/// percent.
const DETOURS: u32 = 50;
/// With less health than this and somebody after it, it does not dawdle.
const HURT: f64 = 60.0;
/// Ticks it has for the way to its next place, and for looking about there,
/// and how near is there.
const ROUND: u32 = 480;
const LOOKS: u32 = 90;
const POST: f32 = 64.0;
/// Of a team's bots each third guards the flag.
const GUARDS: usize = 3;
/// How long the way to another arena may take before it is given up.
const GOING: u32 = 600;
/// To a map of the player's own: it may be none, and is read by the next tick.
const GOING_OUT: u32 = 60;
/// A supply that is not back once it is taken (no arena of ours has one).
const NEVER: u32 = u32::MAX / 8;
/// What such a map is played with.
const KIT: &str = "kit";
/// It is to have so many places to come back at.
const PLACES: usize = 8;
const FEW: usize = 6;
/// So many of one side begin at a place of their own: half of the bots there
/// can be, and a few people.
const ENOUGH: usize = 9;
/// Those to choose from without teams. (Nobody twice: no marine in a hood, who
/// looks like the hazmat man, none without a helmet, who is the same marine,
/// and none as in Settings, who is one of these.)
const CHARACTERS: [(&str, &str); 5] = [
    ("Marine", "Marine, Helmet"),
    ("Brute", "Brute"),
    ("Hazmat", "Hazmat"),
    ("Flyer", "Flyer"),
    ("Angel", "Angel"),
];
/// With teams, each in the team's colour. (The
/// menu's choices are kept by number: what is new comes last.)
const UNIFORMS: [(&str, &str); 4] = [
    ("Marine", "Marine, Helmet"),
    ("Flyer", "Flyer"),
    ("Hazmat", "Hazmat"),
    ("Angel", "Angel"),
];
/// The colours to pick from, for whoever is in no team.
pub const COLOURS: [&str; 8] = [
    "#40444b", "#e8e8e8", "#d73c32", "#ff7514", "#ffc828", "#73c347", "#3c73e1", "#8020c0",
];
/// Who takes a colour, by what their character begins with, and which is the
/// one they come in.
pub const KINDS: [(&str, usize); 4] = [("Marine", 5), ("Hazmat", 3), ("Flyer", 0), ("Angel", 1)];
/// Where everybody flies.
const FLYERS: [(&str, &str); 2] = [("Flyer", "Flyer"), ("Angel", "Angel")];
/// Whom the players choose among ([`Settings::cast`]).
pub const CASTS: [&[(&str, &str)]; 4] = [&CHARACTERS, &UNIFORMS, &FLYERS, &FLYERS];
/// A bot on foot, one that flies and an Angel: what it is, how wide and high.
const BODIES: [[&str; 4]; 3] = [
    ["human", "<None>", "73", "110"],
    ["flying", "<None>", "160", "160"],
    ["flying", "angel", "192", "132"],
];
/// One in so many bots that fly is an Angel.
const ANGELS: f64 = 12.0;
/// The Damage of a flying bot: its weapons do as much as a player's, its
/// mouth 17.
const MOUTH: &str = "25";
/// So many ticks a flyer fights one way, before it sees how that went.
const BOUT: u32 = 360;
/// Units a second (Fio's `MONSTER_PROJECTILE_SPEED`).
const SPIT_FLIES: f32 = 512.0;
/// The rows of the settings page: Fio changes them, for the player.
const OPTIONS: [&str; 11] = [
    "Quality",
    "Resolution",
    "Fullscreen",
    "Shadows",
    "Music",
    "Sound",
    "Gore",
    "Corpses",
    "Announcer",
    "Mouse",
    "Invert",
];
/// The colour of what has just been changed in the menu.
const CHANGED: &str = "#46be64";
/// The menu's rows for a match, from the top.
pub const ROWS: [&str; 11] = [
    "Game", "Humans", "Arena", "Mode", "Side", "Friendly", "Bots", "Kinds", "Skill", "Limit",
    "Time",
];
/// The list of arenas shows as many at once; the others come as one goes along.
pub const ARENAS_SHOWN: usize = 6;
/// Whether the row `name` is a slider, else how many buttons the map has for
/// it.
fn parts(name: &str) -> (bool, usize) {
    match name {
        "Bots" | "Limit" | "Time" => (true, 0),
        // (A list that opens: [`Multiplayer::show_arenas`].)
        "Arena" => (false, 0),
        "Mode" => (false, 5),
        "Skill" => (false, 3),
        "Side" | "Friendly" | "Humans" | "Kinds" => (false, 2),
        _ => (false, 3),
    }
}
/// Where the menu's rows are on its canvas, which is [`SCREEN`] wide: from
/// the left and the top, how wide what a row is called and what it is set by
/// are, how far apart the rows are at most and how much room they have.
const SCREEN: usize = 1600;
const LEFT: usize = 100;
const TOP: usize = 176;
const LABEL: usize = 210;
const WIDE: usize = 680;
const PITCH: usize = 62;
const ROOM: usize = 560;
/// The row of the chosen arena is so much higher, for its picture; a line of
/// the open list is so high at most.
const TALLER: usize = 34;
/// The picture of the chosen arena fills what is right of the rows; what the
/// arena is called and is like stands under it, so many letters to a line.
const PREVIEW_LETTERS: usize = 33;
/// A line of the scores: from where on, how high, and across the board.
const SCORES_AT: usize = 164;
const SCORE_HIGH: usize = 36;
/// So many lines the board has room for.
const SCORE_LINES: usize = 17;
const SCORES_WIDE: usize = 900;
const ARENA: usize = 76;
/// How many of `all` buttons stand side by side.
fn a_line(all: usize) -> usize {
    match all {
        5.. => 3,
        _ => 4,
    }
}
/// `text` in lines of at most so many letters.
fn in_lines(text: &str, letters: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().unwrap();
        if line.is_empty() || line.len() + 1 + word.len() <= letters {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        } else {
            lines.push(word.into());
        }
    }
    lines
}
/// The characters' tiles: how many there may be, how wide they are, how far
/// apart where there is room, and how far down.
const TILES: usize = 8;
const TILE: usize = 216;
const TILE_GAP: usize = 40;
const TILES_AT: usize = 262;

/// One of the two sides.
pub struct Team {
    /// What maps and saved games call it: `Red flag`, `Red knows`, and a
    /// Player Start's `team`.
    pub id: &'static str,
    /// What players read. (A map may call it so as well.)
    pub title: &'static str,
    /// And what Fio's editor calls it: `Green flag`.
    pub word: &'static str,
    /// Its colour, as a character has it.
    pub colour: &'static str,
    /// Of the light and fire round who comes back.
    pub glow: &'static str,
}
/// The teams, in Fio's own colours: burnt orange and avocado. The flags, the
/// Player Starts' figures and the lights and signs of the maps are painted in
/// these two. Avocado is much the lighter one, so that who does not tell red
/// from green tells them apart too.
pub const TEAMS: [Team; 2] = [
    Team {
        id: "Red",
        title: "Orange",
        word: "Orange",
        colour: "#be4812",
        glow: "#ff7d08",
    },
    Team {
        id: "Blue",
        title: "Avocado",
        word: "Green",
        colour: "#a4ac48",
        glow: "#a4ac48",
    },
];

/// `#be4812` as a monster's `tint` has it: `[190, 72, 18]`.
fn tint(colour: &str) -> String {
    let c = u32::from_str_radix(&colour[1..], 16).unwrap_or(0);
    format!("[{}, {}, {}]", c >> 16, c >> 8 & 255, c & 255)
}
/// From how high up who flies looks round a place, or twice that.
const ALOFT: f64 = 75.0;
/// Where the map's triggers are that delete what falls in
/// (`trigger_deletes`).
fn pits(fio: &Fio) -> Vec<flags::Pit> {
    let three = |b: Object, key: &str| -> Option<[f64; 3]> {
        let text = fio.property(b, key)?;
        let mut n = text
            .trim_matches(['[', ']'])
            .split(',')
            .map(|n| n.trim().parse().ok());
        Some([n.next()??, n.next()??, n.next()??])
    };
    let is = |b: &Object| {
        let on = fio.property(*b, "trigger_deletes").unwrap_or_default();
        on.eq_ignore_ascii_case("true")
    };
    let corners = |b: Object| {
        let (at, size) = (fio.position(b)?, three(b, "size")?);
        let corner = |way: f64| std::array::from_fn(|k| at[k] + way * size[k] / 2.0);
        Some((corner(-1.0), corner(1.0)))
    };
    fio.find("brush")
        .into_iter()
        .filter(is)
        .filter_map(corners)
        .collect()
}

/// The farthest a flag falls.
const DEEP: f64 = 4096.0;
/// How high the middle of a bot that walks (as tall as a player looks), one
/// that flies, a player, a supply and a flag is over the floor it is on.
const BOT_UP: f64 = 55.0;
const FLYER_UP: f64 = 96.0;
const PLAYER_UP: f64 = 50.0;
const SUPPLY_UP: f64 = 50.0;
const FLAG_UP: f64 = 50.0;
/// A dead player who does not click is back after so many ticks.
const PLAYER_WAITS: u32 = 30 * TICKS as u32;
/// Fio's word for the players' own side; the other team is just another.
const OURS: &str = "player";
const THEIRS: &str = "1";
const SCREENS: [&str; 4] = ["Clock", "Status", "Board", "Menu"];
const CLOCK: usize = 0;
const STATUS: usize = 1;
const BOARD: usize = 2;
const MENU: usize = 3;
/// So many letters of a player's name are shown.
const NAME: usize = 14;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    /// Nothing is played yet.
    #[default]
    Waiting,
    Fighting,
    Over,
    /// The announcer counts: everybody stands where they begin.
    Counting,
}

/// Where one begins when every start is taken.
#[derive(Clone, Copy)]
struct Beside {
    /// A player's middle.
    at: [f64; 3],
    /// Whose it is; `None`: anybody's.
    team: Option<usize>,
    /// In the air: for who flies.
    aloft: bool,
}

#[derive(Default)]
struct Fighter {
    who: Object,
    /// Its UUID, or `!player`: what a command and a saved game need.
    id: String,
    title: String,
    bot: bool,
    /// A player at a machine of their own: they have a name, and a screen
    /// that says things to them alone.
    named: bool,
    /// Its colour when it has no team's.
    tint: String,
    skill: Skill,
    team: usize,
    frags: i32,
    deaths: u32,
    captures: u32,
    /// Not in the match: a bot too many, a player who watches or has left.
    out: bool,
    /// Gone only since the match was over: what they won stays theirs.
    late: bool,
    /// Dead, and back in so many ticks.
    away: Option<u32>,
    /// What it was last hurt with.
    hurt_with: &'static str,
    /// Ticks for which nothing hurts it.
    safe: u32,
    /// The weapons it has besides the pistol ([`brain::SHOTGUN`]).
    arms: u8,
    guard: bool,
    /// The place a guard is at on its round, and the tick it goes on at.
    round: (u32, u32),
    /// Ticks of Haste it has left.
    haste: u32,
    /// Ticks of Rage it has left, and which of [`SCREAMS`] it screams.
    rage: u32,
    screams: usize,
    /// The last hit took so much more than it had left that there is no body.
    overkilled: bool,
    /// A bot that was hurt cries out at the next tick.
    cries: bool,
    /// It is a bot that flies.
    flies: bool,
    wants: Want,
    /// Where it was last.
    at: [f64; 3],
    mind: Mind,
    /// It has just come back, with what the map gave it: what it knows is put
    /// in its inventory in so many ticks. (The console brings it back, some
    /// time after it is asked.)
    bare: u32,
}

/// A supply of the map.
struct Lies {
    who: Object,
    kind: Kind,
    name: String,
    at: [f64; 3],
    /// Ticks after which it is back.
    wait: u32,
    /// The tick at which it is back, of one that shows it (Haste).
    due: u32,
}

impl Fighter {
    /// What it has for a rocket launcher, which is in its inventory.
    fn rockets(&self, fio: &Fio) -> f32 {
        if self.arms & brain::ROCKETS == 0 {
            return 0.0;
        }
        let has = fio.property(self.who, "inventory").unwrap_or_default();
        let has = lessons::carried(&has);
        // (A map may give it the launcher and not say: it is loaded.)
        has.get("rockets").map_or(10.0, |n| *n as f32)
    }

    fn here(&self) -> bool {
        !self.out && self.away.is_none()
    }

    /// Which of the players it is, from 0.
    fn place(&self) -> usize {
        let n = self.id.trim_start_matches("!player").parse::<usize>();
        n.map_or(0, |n| n.saturating_sub(1))
            .min(settings::PLAYERS - 1)
    }

    /// Whether it is the first player: over a network, the host.
    fn first(&self) -> bool {
        self.id == "!player"
    }

    /// How high its middle is over the floor.
    fn up(&self) -> f64 {
        match (self.bot, self.flies) {
            (true, true) => FLYER_UP,
            (true, false) => BOT_UP,
            _ => PLAYER_UP,
        }
    }

    fn floor(&self) -> [f64; 3] {
        lower(self.at, self.up())
    }
}

#[derive(Default)]
struct Multiplayer {
    settings: Settings,
    /// As the menu has them: they count from the next match on.
    chosen: Settings,
    arenas: Vec<Arena>,
    /// The list of them is open, from so many on.
    listed: Option<usize>,
    /// The page of the characters is a tab of the settings now, not the way
    /// into a match.
    picking: bool,
    // What a saved game keeps besides.
    phase: Phase,
    /// Ticks of the match so far, or since it was over.
    ticks: u32,
    fighters: Vec<Fighter>,
    flags: [Flag; 2],
    /// What the announcer has yet to say, and for how many ticks something
    /// else is heard. (Not kept: a saved game goes on without a word.)
    calls: Vec<&'static str>,
    quiet: u32,
    /// Which of [`TRACKS`] this match has, once there was one.
    track: Option<usize>,
    /// The first player flies about and is in no match.
    watching: bool,
    /// The menu is up.
    menu: bool,
    /// Who hold Tab, each at a machine of their own.
    looking: Vec<String>,
    /// The player whose character the menu is about.
    whose: usize,
    /// The next match begins in so many ticks: when the second player has
    /// come, or in the next arena.
    going: Option<u32>,
    // What is found again after a load.
    world: String,
    /// The arena's name, as the book has it.
    arena: String,
    supplies: Vec<Lies>,
    /// It is a map of the player's own, with the kit in it; and those of its
    /// monsters that were put away: they take no part.
    guest: bool,
    idle: Vec<Object>,
    /// What each bot knows of every arena, as Fio remembers it.
    book: Book,
    /// It is being written for Fio.
    writes: bool,
    /// What the bots weigh with, and every other one if it is to be another
    /// way (`rules.rs`).
    rules: [Rules; 2],
    /// The busiest places of the navigation, how busy each is, and how busy
    /// it is at each supply.
    busy: Vec<([f64; 3], f32)>,
    warm: Vec<f32>,
    spots: Vec<(Object, String, Spot)>,
    /// The places on the floor that were found besides the Player Starts, in
    /// a map with few: they are the last of `spots`, with no object.
    found: Vec<[f64; 3]>,
    /// Where one begins when every start of theirs is taken. They are looked
    /// for once, as the world begins: a button may not take that long.
    beside: Vec<Beside>,
    /// What the bots of a team tell each other: the LogicStates `Red knows`
    /// and `Blue knows`.
    told: [Object; 2],
    /// The LogicCameras whose view stands behind the scores of a match that is
    /// over (**Show when it ends**).
    ends: Vec<Object>,
    /// The map's triggers that delete what falls in.
    pits: Vec<flags::Pit>,
    /// Over the sea of a map that has them.
    storms: storms::Storms,
    flag_props: [Object; 2],
    state: Object,
    /// The primary Player Start: it says who the players are.
    start: Object,
    screens: [Object; SCREENS.len()],
    // Kept from tick to tick, so that a tick makes no new lists.
    near: Vec<Near>,
    places: Vec<Option<[f64; 3]>>,
    events: Vec<Event>,
}

/// `x y z`, and a tick, as a LogicState keeps them.
fn told_at(text: &str) -> Option<Last> {
    let mut n = text.split(' ').map_while(|v| v.parse::<f64>().ok());
    let at = [n.next()?, n.next()?, n.next()?];
    Some(Last {
        at,
        tick: n.next()? as u32,
    })
}

fn ticks(seconds: f64) -> u32 {
    (seconds * TICKS) as u32
}

/// The object of a type that has this name: the last, for what the kit has
/// comes after the map's own. (Fio finds one by its UUID.)
fn named(fio: &Fio, kind: &str, name: &str) -> Object {
    let is = |who: &Object| fio.property(*who, "name").as_deref() == Some(name);
    let found = fio.find(kind).into_iter().rfind(is);
    found.unwrap_or(Object::NONE)
}

/// What a team has: `Red flag`, or `Orange flag`; `Blue`, `Avocado` or
/// `Green flag`.
fn of_team(fio: &Fio, kind: &str, team: &Team, what: &str) -> Object {
    let of = |name: &str| named(fio, kind, &format!("{name} {what}"));
    let names = [team.id, team.title, team.word];
    let found = names.into_iter().map(of).find(|o| !o.is_none());
    found.unwrap_or(Object::NONE)
}

/// The object needed: without it the console says so.
fn needed(fio: &Fio, kind: &str, name: &str) -> Object {
    let found = named(fio, kind, name);
    if found.is_none() {
        fio.log(&format!("The map has no {kind} named {name}"));
    }
    found
}

/// The brushes with the match's GUIs. All are looked for at once: a map can
/// have thousands of brushes, and to go over them for each is more than Fio
/// lets a game do while a map loads.
fn screens(fio: &Fio) -> [Object; SCREENS.len()] {
    let mut found = [Object::NONE; SCREENS.len()];
    for brush in fio.find("brush") {
        let name = fio.property(brush, "name").unwrap_or_default();
        if let Some(n) = SCREENS.iter().position(|s| *s == name) {
            found[n] = brush;
        }
    }
    for (name, _) in SCREENS.iter().zip(found).filter(|f| f.1.is_none()) {
        fio.log(&format!("The map has no brush named {name}"));
    }
    found
}

/// Everybody there is.
fn bodies(fio: &Fio) -> Vec<Object> {
    let mut all = fio.find("monster");
    all.extend(fio.find("player"));
    all
}

/// What of the map a line meets first, whoever of `bodies` stands in it.
fn built(fio: &Fio, bodies: &[Object], from: [f64; 3], to: [f64; 3]) -> Option<[f64; 3]> {
    let (mut at, mut past) = (from, Object::NONE);
    // (Two who stand in each other are left bit by bit: their feet are on the
    // ground, which is not to be missed.)
    for _ in 0..200 {
        let hit = fio.ray(at, to, past)?;
        if !bodies.contains(&hit.what) {
            return Some(hit.at);
        }
        let left = f64::from(apart(hit.at, to));
        let on = if past.is_none() || hit.distance > 0.0 {
            0.0
        } else {
            1.0
        };
        if left <= on {
            return None;
        }
        at = [0, 1, 2].map(|k| hit.at[k] + (to[k] - hit.at[k]) * on / left);
        past = hit.what;
    }
    None
}

/// Whether monster `who` is one the kit has for a bot.
fn from_kit(fio: &Fio, who: Object) -> bool {
    fio.property(who, "bot").as_deref() == Some("true")
}

/// What the player `id` is called whose machine says `name`. It comes from
/// another computer: only what is letters and the like is left of it, so that
/// no text or command it is put in reads anything else in it.
fn called(name: &str, first: bool) -> String {
    let plain = |c: &char| c.is_alphanumeric() || " -_.'".contains(*c);
    let kept: String = name.chars().filter(plain).collect();
    let words: Vec<&str> = kept.split_whitespace().collect();
    let short: String = words.join(" ").chars().take(NAME).collect();
    match (short.trim(), first) {
        // (`Player` is Fio's word for who has set no name.)
        ("" | "Player", true) => "Host".into(),
        ("" | "Player", false) => "Guest".into(),
        (name, _) => name.into(),
    }
}

fn lower([x, y, z]: [f64; 3], by: f64) -> [f64; 3] {
    [x, y - by, z]
}

fn at32(at: [f64; 3]) -> [f32; 3] {
    at.map(|v| v as f32)
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f32 {
    let d: f64 = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum();
    d.sqrt() as f32
}

impl Multiplayer {
    /// What a new game, a loaded one and one gone on to another arena need.
    fn begin(&mut self, fio: &Fio) {
        let (settings, mut wrong) =
            Settings::read(&fio.data_text(settings::RULES).unwrap_or_default());
        let (arenas, more) = settings::arenas(&fio.data_text(settings::ARENAS).unwrap_or_default());
        wrong.extend(more);
        let own = fio.data_text(settings::OWN_MAPS).unwrap_or_default();
        let names = fio.data_text(settings::BY_NAME).unwrap_or_default();
        let arenas = settings::all_maps(arenas, &own, &names);
        self.rules[0] = Rules::default();
        for (n, file) in [rules::BRAIN, rules::RIVAL].into_iter().enumerate() {
            let said = fio.data_text(file).unwrap_or_default();
            let bad = self.rules[n].read(&said);
            wrong.extend(
                bad.iter()
                    .map(|l| format!("{file}: '{l}' is no number of theirs")),
            );
            self.rules[1] = self.rules[n];
        }
        wrong.iter().for_each(|line| fio.log(line));
        (self.settings, self.arenas) = (settings, arenas);
        fio.helpers(1);
        fio.command("always_run on");
        fio.command("damage_numbers on");
        fio.command("alert_marks off");
        for output in [
            "OnDeath",
            "OnPlayerDeath",
            "OnPickup",
            "OnAttack",
            "OnCollected",
            "OnGuiPress",
            "OnGuiScroll",
            "OnGuiShown",
            "OnGuiHidden",
            "OnMapChange",
            "OnBotsChange",
            "OnLimitChange",
            "OnTimeChange",
        ] {
            fio.listen(Object::NONE, output);
        }
        self.state = needed(fio, "logic_state", "Match");
        let first = |who: &Object| fio.property(*who, "primary").as_deref() == Some("true");
        let starts = fio.find("playerstart");
        self.start = starts.into_iter().find(first).unwrap_or(Object::NONE);
        self.put_value(
            fio,
            "maps",
            &self.arenas.len().saturating_sub(1).to_string(),
        );
        self.guest = fio.find("monster").into_iter().any(|m| from_kit(fio, m));
        self.screens = screens(fio);
        self.flag_props = TEAMS.map(|team| of_team(fio, "prop_physics", &team, "flag"));
        let team_of = |who: Object| {
            let whose = fio.property(who, "team").unwrap_or_default();
            TEAMS.iter().position(|t| {
                [t.id, t.title]
                    .iter()
                    .any(|n| whose.eq_ignore_ascii_case(n))
            })
        };
        let spot = |who: Object| {
            Some((
                who,
                fio.property(who, "name").unwrap_or_default(),
                Spot {
                    at: self.stands(fio, fio.position(who)?),
                    team: team_of(who),
                },
            ))
        };
        self.spots = fio
            .find("playerstart")
            .into_iter()
            .filter_map(spot)
            .collect();
        self.world = self
            .spots
            .first()
            .and_then(|s| fio.name(s.0))
            .unwrap_or_default();
        let kind = |who: &Object| {
            let says = |key| fio.property(*who, key).unwrap_or_default();
            let kind = match says("collect_type").as_str() {
                _ if says("collect_enabled") != "true" => return None,
                "health" => Kind::Health,
                "sml_health" => Kind::Small,
                "ammo" => Kind::Ammo,
                "rockets" => Kind::Reload,
                "event" if says("name").starts_with("Haste") => Kind::Haste,
                "event" if says("name").starts_with("Rage") => Kind::Rage,
                "item" if says("collect_item") == "gun3" => Kind::Rockets,
                // (Everybody has a pistol: nobody goes for one.)
                "item" if says("collect_item") == "gun1" => return None,
                "item" => Kind::Shotgun,
                _ => return None,
            };
            Some(Lies {
                who: *who,
                kind,
                name: says("name"),
                at: fio.position(*who)?,
                wait: match says("collect_respawns").as_str() {
                    "true" => ticks(says("collect_respawn_time").parse().unwrap_or(20.0)),
                    _ => NEVER,
                },
                due: 0,
            })
        };
        self.supplies = fio.find("prop_physics").iter().filter_map(kind).collect();
        self.supplies.truncate(brain::MOST_SUPPLIES);
        // (Rage shines red wherever a map has it.)
        for s in self.supplies.iter().filter(|s| s.kind == Kind::Rage) {
            fio.set_property(s.who, "glow", RAGE_RED);
            fio.set_property(s.who, "collect_lit", "false");
        }
        let mut known = fio.remembered();
        if known.is_empty() && self.settings.practised {
            known = fio.data_text(lessons::PRACTICE).unwrap_or_default();
        }
        self.book = Book::read(&known);
        // Which arena this is: past the list's end when it is none of them.
        let file = fio.property(self.state, "arena").unwrap_or_default();
        let place = self.arenas.iter().position(|a| a.file == file);
        self.arena = file;
        if self.guest {
            // (A copy of a map has the same Player Start.)
            self.world += &format!(" {}", self.arena);
        }
        self.told = TEAMS.map(|team| of_team(fio, "logic_state", &team, "knows"));
        self.settings.arena = place.unwrap_or(self.arenas.len());
        let here = place.map(|i| &self.arenas[i]);
        if let Some(here) = here.filter(|a| !a.plays(self.settings.mode)) {
            self.settings.mode = here.mode;
        }
        self.chosen = self.settings.clone();
        // (One that plays a cutscene or follows a path is no such view.)
        let says = |c: Object, key: &str| fio.property(c, key).unwrap_or_default();
        self.pits = pits(fio);
        self.storms = storms::Storms::new(fio);
        self.ends = fio.find("logic_camera");
        self.ends.retain(|&c| {
            says(c, "view_at_end").eq_ignore_ascii_case("true")
                && ["cutscene_file", "path_target"]
                    .iter()
                    .all(|key| says(c, key).trim().is_empty())
        });
    }

    /// The map as it is before anybody has touched it.
    fn begin_world(&mut self, fio: &Fio) {
        for (flag, prop) in self.flags.iter_mut().zip(self.flag_props) {
            *flag = Flag {
                home: fio.position(prop).unwrap_or_default(),
                at: At::Home,
            };
        }
        let mut bots = fio.find("monster");
        if self.guest {
            bots.retain(|&m| from_kit(fio, m));
        }
        for who in bots.into_iter().take(settings::MOST_BOTS) {
            let Some(id) = fio.name(who) else { continue };
            let title = fio.property(who, "name").unwrap_or_default();
            self.fighters.push(Fighter {
                who,
                id,
                mind: Mind {
                    knows: self.book.knows(&title, &self.arena),
                    ..Mind::default()
                },
                title,
                bot: true,
                tint: fio.property(who, "tint").unwrap_or_default(),
                flies: fio.property(who, "monster_type").as_deref() == Some("flying"),
                out: true,
                ..Fighter::default()
            });
        }
        self.put_away(fio);
        if self.guest && self.spots.len() < FEW {
            let starts: Vec<[f64; 3]> = self.spots.iter().map(|s| s.2.at).collect();
            let bodies = bodies(fio);
            let meets = |a, b| built(fio, &bodies, a, b);
            let found = spots::more(&starts, PLACES - starts.len(), &meets);
            found.into_iter().for_each(|at| self.add_place(at));
        }
        self.find_beside(fio);
    }

    /// Places beside the starts, one after the other for each of them, until
    /// each side has [`ENOUGH`] in all.
    fn find_beside(&mut self, fio: &Fio) {
        self.beside.clear();
        let bodies = bodies(fio);
        let meets = |a, b| built(fio, &bodies, a, b);
        let sides: Vec<Option<usize>> = match self.spots.iter().any(|s| s.2.team.is_some()) {
            true => vec![Some(0), Some(1)],
            false => vec![None],
        };
        for side in sides {
            let starts = self.spots.iter().filter(|s| s.2.team == side);
            let starts: Vec<[f64; 3]> = starts.map(|s| s.2.at).collect();
            let most = ENOUGH * if side.is_none() { 2 } else { 1 };
            let mut taken: Vec<([f64; 3], bool)> =
                self.spots.iter().map(|s| (s.2.at, false)).collect();
            taken.extend(self.beside.iter().map(|p| (p.at, false)));
            let mut left = starts.clone();
            let mut n = starts.len();
            while n < most && !left.is_empty() {
                left.retain(|start| {
                    if n >= most {
                        return false;
                    }
                    let floor = lower(*start, PLAYER_UP);
                    let place = spots::beside(floor, PLAYER_UP, &taken, &meets);
                    if let Some((floor, aloft)) = place {
                        let at = lower(floor, -PLAYER_UP);
                        taken.push((at, false));
                        self.beside.push(Beside {
                            at,
                            team: side,
                            aloft,
                        });
                        n += 1;
                    }
                    place.is_some()
                });
            }
        }
    }

    /// The map's own monsters take no part, nor does one that comes later
    /// (from a LogicSpawner).
    fn put_away(&mut self, fio: &Fio) {
        if !self.guest {
            return;
        }
        for who in fio.find("monster") {
            if self.place_of(who).is_none() && !self.idle.contains(&who) {
                fio.input(who, "Disable", "");
                fio.input(who, "Hide", "");
                self.idle.push(who);
            }
        }
    }

    /// Where a player's middle is who stands at the Player Start at `at`: in a
    /// map of ours it is there.
    fn stands(&self, fio: &Fio, at: [f64; 3]) -> [f64; 3] {
        if !self.guest {
            return at;
        }
        let bodies = bodies(fio);
        let meets = |a, b| built(fio, &bodies, a, b);
        spots::floor(at, &meets).map_or(at, |floor| lower(floor, -PLAYER_UP))
    }

    /// A place on the floor to come back at, with no Player Start.
    fn add_place(&mut self, floor: [f64; 3]) {
        self.found.push(floor);
        let (name, at) = (
            format!("Place {}", self.found.len()),
            lower(floor, -PLAYER_UP),
        );
        self.spots
            .push((Object::NONE, name, Spot { at, team: None }));
    }

    fn place_of(&self, who: Object) -> Option<usize> {
        self.fighters.iter().position(|f| f.who == who)
    }

    fn flags_on(&self) -> bool {
        self.settings.mode.on_foot() == Mode::Flags
    }

    fn foes(&self, a: usize, b: usize) -> bool {
        a != b && (!self.settings.teams() || self.fighters[a].team != self.fighters[b].team)
    }

    /// The players who are there: a second one may come or go at any time.
    /// Whoever has come into a match gets a place in it.
    fn join(&mut self, fio: &Fio) {
        let here = fio.find("player");
        for i in 0..self.fighters.len() {
            let f = &self.fighters[i];
            if !f.bot && !here.contains(&f.who) {
                self.fighters[i].named = false;
                if !self.fighters[i].out {
                    self.leave(fio, i);
                }
            }
        }
        if here.len() > 1 && self.watching {
            self.watch(fio, false);
        }
        for who in here {
            let i = match self.place_of(who) {
                // (Somebody who left and is here again.)
                Some(i) if self.fighters[i].out && !self.fighters[i].first() => {
                    let f = &mut self.fighters[i];
                    (f.out, f.team) = (false, self.settings.side);
                    (f.frags, f.deaths, f.captures) = (0, 0, 0);
                    i
                }
                Some(_) => continue,
                None => {
                    let Some(id) = fio.name(who) else { continue };
                    self.fighters.push(Fighter {
                        who,
                        out: id == "!player" && self.watching,
                        id,
                        team: self.settings.side,
                        ..Fighter::default()
                    });
                    self.fighters.len() - 1
                }
            };
            let was = self.apart();
            if self.name_players(fio) && (was || self.apart()) {
                self.show_all(fio);
            }
            let playing = matches!(self.phase, Phase::Fighting | Phase::Counting);
            if playing && !self.fighters[i].out {
                self.bring_back(fio, i);
                if self.phase == Phase::Counting {
                    self.hold(fio, i);
                }
                self.show_scores(fio);
            }
        }
        let was = self.apart();
        if self.name_players(fio) && (was || self.apart()) {
            self.show_all(fio);
        }
    }

    /// Everybody's title: at one computer they are `You` and `Player 2`; each
    /// at a machine of their own they have the name that is set there.
    /// Whether any is another than before.
    fn name_players(&mut self, fio: &Fio) -> bool {
        let mut changed = false;
        // (Then the first has one, and who sent an empty one is no `Player 2`.)
        let apart = fio.property(fio.object("!player"), "name").is_some();
        for i in 0..self.fighters.len() {
            let f = &self.fighters[i];
            if f.bot || (f.out && !f.first()) {
                continue;
            }
            let name = fio.property(f.who, "name").filter(|_| apart);
            let name = name.or(apart.then(String::new));
            let mut title = match (&name, f.first()) {
                (Some(name), first) => called(name, first),
                (None, true) => "You".into(),
                (None, false) => "Player 2".into(),
            };
            // (No two are called the same.)
            let others = self.fighters.iter().enumerate();
            let taken: Vec<String> = others
                .filter(|(o, f)| *o != i && (f.bot || (*o < i && !f.out)))
                .map(|(_, f)| f.title.to_lowercase())
                .collect();
            let own = title.clone();
            let mut n = 2;
            while taken.contains(&title.to_lowercase()) {
                let short: String = own.chars().take(NAME - 2).collect();
                title = format!("{} {n}", short.trim_end());
                n += 1;
            }
            let f = &mut self.fighters[i];
            changed |= f.named != name.is_some() || f.title != title;
            (f.named, f.title) = (name.is_some(), title);
        }
        changed
    }

    /// Whether the players are each at a machine of their own.
    fn apart(&self) -> bool {
        self.fighters.iter().any(|f| f.named)
    }

    /// Those whose screens say something to them alone.
    fn each(&self) -> impl Iterator<Item = (usize, &Fighter)> {
        self.fighters.iter().enumerate().filter(|(_, f)| f.named)
    }

    /// All screens again, for those who are there now.
    fn show_all(&self, fio: &Fio) {
        self.show_menu(fio);
        // (`{match.leader}` is what the map has there.)
        self.write(fio, CLOCK, "leader", "{match.leader}");
        self.show_scores(fio);
        self.show_clock(fio);
        self.keep_screens(fio);
        self.show_status(fio);
    }

    /// Over a network the menu is the host's, who has the line that says how
    /// things are only while it is away; and who holds Tab sees the scores.
    fn keep_screens(&self, fio: &Fio) {
        let only = |screen: usize, who: &[&str]| {
            fio.input(self.screens[screen], "GuiFor", &who.join(" "));
        };
        let apart = self.apart();
        only(MENU, if apart { &["!player"] } else { &[] });
        let guests: Vec<&str> = self
            .each()
            .filter(|(_, f)| !f.first())
            .map(|(_, f)| &f.id[..])
            .collect();
        let status = apart && self.menu;
        only(STATUS, if status { &guests } else { &[] });
        self.show(fio, STATUS, !self.menu || !guests.is_empty());
        let looking: Vec<&str> = self.looking.iter().map(|id| &id[..]).collect();
        only(BOARD, &looking);
    }

    /// `i` is no longer in the match.
    fn leave(&mut self, fio: &Fio, i: usize) {
        self.let_fall(fio, i);
        let over = self.phase == Phase::Over;
        let f = &mut self.fighters[i];
        f.late = over && (f.late || !f.out);
        (f.out, f.away, f.safe) = (true, None, 0);
        self.looking.retain(|id| *id != f.id);
        self.show_scores(fio);
    }

    /// Teams, colours and how good they are, for as many bots as are to play.
    fn line_up(&mut self, fio: &Fio) {
        let side = self.settings.side;
        let mut sizes = [0; 2];
        for f in self.fighters.iter_mut().filter(|f| !f.bot) {
            f.team = side;
            sizes[side] += usize::from(!f.out);
        }
        let mut guards = [0; 2];
        let mut left = self.settings.bots;
        for i in 0..self.fighters.len() {
            let f = &mut self.fighters[i];
            if !f.bot {
                continue;
            }
            f.out = left == 0;
            if f.out {
                fio.input(f.who, "Disable", "");
                fio.input(f.who, "Hide", "");
                continue;
            }
            left -= 1;
            f.team = usize::from(sizes[1] < sizes[0]);
            sizes[f.team] += 1;
            guards[f.team] += 1;
            let of = guards[f.team];
            self.make_ready(fio, i, of);
        }
        for i in 0..self.fighters.len() {
            if self.fighters[i].bot && !self.fighters[i].out {
                self.pace(fio, i);
            }
        }
        self.show_whom(fio);
    }

    /// Bot `i`, the `of`th of its side, as the rules have it.
    fn make_ready(&mut self, fio: &Fio, i: usize, of: usize) {
        let (teams, side) = (self.settings.teams(), self.settings.side);
        let f = &mut self.fighters[i];
        f.guard = of % GUARDS == 0;
        f.skill = match self.settings.skill {
            Skill::Normal => {
                let own = fio.property(f.who, "skill").unwrap_or_default();
                Skill::of(&own).unwrap_or(Skill::Normal)
            }
            all => all,
        };
        // Each a side of its own, unless there are teams.
        let whose = match (teams, f.team == side) {
            (false, _) => f.title.as_str(),
            (true, true) => OURS,
            (true, false) => THEIRS,
        };
        fio.set_property(f.who, "team", whose);
        fio.set_property(f.who, "careful_fire", "true");
        // Whoever keeps to the shadows is seen late.
        fio.set_property(f.who, "fooled_by_dark", "true");
        // The better, the more often by a rocket up to a ledge.
        let jumps = f.skill.rocket_jumps();
        fio.set_property(f.who, "rocket_jumps", jumps);
        fio.set_property(f.who, "jumps", f.skill.jumps());
        let easy = self.settings.skill == Skill::Easy;
        let every = f.skill.shoots_every() / if easy { HANDICAP } else { 1.0 };
        fio.set_property(f.who, "shoots_every", &format!("{every:.2}"));
        // They use a map's lifts as players do.
        fio.set_property(f.who, "calls_lifts", "true");
        fio.set_property(f.who, "moves_props", "true");
        // Mixed, every other one of a side flies.
        let mixed = self.settings.mixed && of % 2 == 1;
        f.flies = self.settings.mode.flies() || mixed;
        let angel = f.flies && fio.random() * ANGELS < 1.0;
        let [kind, variant, wide, high] = BODIES[usize::from(f.flies) + usize::from(angel)];
        for (key, value) in [
            ("monster_type", kind),
            ("sprite_width", wide),
            ("sprite_height", high),
            ("variant", variant),
        ] {
            fio.set_property(f.who, key, value);
        }
        if f.flies {
            fio.set_property(f.who, "damage", MOUTH);
        }
    }

    /// How many bots play, or would.
    fn bots_in(&self) -> usize {
        match self.phase {
            Phase::Fighting | Phase::Counting => {
                self.fighters.iter().filter(|f| f.bot && !f.out).count()
            }
            _ => self.settings.bots,
        }
    }

    /// One bot more, on the side that has fewer, or one fewer, of the side
    /// that has more. The match goes on, and the next has as many.
    fn change_bots(&mut self, fio: &Fio, more: bool) {
        let mut sizes = [0; 2];
        for f in self.fighters.iter().filter(|f| !f.out) {
            sizes[f.team] += 1;
        }
        let playing = matches!(self.phase, Phase::Fighting | Phase::Counting);
        let is = |f: &Fighter| f.bot && f.out == more;
        let there = self.fighters.iter().filter(|f| f.bot).count();
        let now = self.bots_in();
        if if more { now >= there } else { now == 0 } {
            return;
        }
        if playing && more {
            let Some(i) = self.fighters.iter().position(is) else {
                return;
            };
            let team = usize::from(sizes[1] < sizes[0]);
            let f = &mut self.fighters[i];
            (f.out, f.team) = (false, team);
            (f.frags, f.deaths, f.captures, f.round) = (0, 0, 0, (0, 0));
            let of = self
                .fighters
                .iter()
                .filter(|f| f.bot && !f.out && f.team == team)
                .count();
            self.make_ready(fio, i, of);
            self.pace(fio, i);
            fio.input(self.fighters[i].who, "Enable", "");
            self.bring_back(fio, i);
            if self.phase == Phase::Counting {
                self.hold(fio, i);
            }
            fio.log(&format!("{} has joined", self.fighters[i].title));
        } else if playing {
            let larger = self
                .settings
                .teams()
                .then(|| usize::from(sizes[1] > sizes[0]));
            let last = |team: Option<usize>| {
                self.fighters
                    .iter()
                    .rposition(|f| is(f) && team.is_none_or(|t| f.team == t))
            };
            let Some(i) = last(larger).or_else(|| last(None)) else {
                return;
            };
            self.calm(fio, i);
            self.settle(fio, i);
            self.leave(fio, i);
            fio.input(self.fighters[i].who, "Disable", "");
            fio.input(self.fighters[i].who, "Hide", "");
            fio.log(&format!("{} has left", self.fighters[i].title));
        }
        let now = if more { now + 1 } else { now - 1 };
        (self.settings.bots, self.chosen.bots) = (now, now);
        self.show_whom(fio);
        self.show_scores(fio);
        self.show_status(fio);
    }

    /// The match is given up: the arena is as before the first, with the menu
    /// over it.
    fn quit_match(&mut self, fio: &Fio) {
        for &camera in &self.ends {
            fio.input(camera, "EndView", "");
        }
        (self.phase, self.ticks, self.going) = (Phase::Waiting, 0, None);
        self.watch(fio, false);
        for i in 0..self.fighters.len() {
            self.calm(fio, i);
            self.settle(fio, i);
            let f = &mut self.fighters[i];
            (f.frags, f.deaths, f.captures, f.round) = (0, 0, 0, (0, 0));
            if f.bot {
                (f.out, f.away, f.safe) = (true, None, 0);
            } else if !f.out {
                self.bring_back(fio, i);
                let id = &self.fighters[i].id;
                fio.command(&format!("take {id} all"));
                fio.command(&format!("speed {id} 1"));
            }
        }
        self.flags.iter_mut().for_each(|f| f.at = At::Home);
        self.line_up_none(fio);
        for state in self.told {
            fio.input(state, "ClearAll", "");
        }
        self.music(fio, false);
        self.calls.clear();
        self.quiet = 0;
        self.look_at_scores(fio, None, false);
        self.show(fio, BOARD, false);
        self.show(fio, CLOCK, false);
        // (`chosen` is still what was played: START has it all again.)
        fio.input(self.screens[MENU], "SetGuiPage", "Start");
        self.show_all(fio);
        self.show(fio, MENU, true);
    }

    /// Who spectates may look through the eyes of these.
    fn show_whom(&self, fio: &Fio) {
        if !self.watching {
            return;
        }
        let bots = self.fighters.iter().filter(|f| f.bot && !f.out);
        let ids: Vec<&str> = bots.map(|f| &f.id[..]).collect();
        fio.command(&format!("spectate {} | V: join", ids.join(" ")));
    }

    /// How fast fighter `i` is, and how fast it shoots.
    fn pace(&self, fio: &Fio, i: usize) {
        let f = &self.fighters[i];
        let times = if f.haste > 0 { HASTENS } else { 1.0 };
        let own = match f.bot {
            true => RUNS,
            false => 1.0,
        };
        fio.command(&format!("speed {} {:.5}", f.id, own * times));
        fio.command(&format!("firing {} {times:.3}", f.id));
    }

    /// Fighter `i` has taken Haste.
    fn hasten(&mut self, fio: &Fio, i: usize) {
        self.fighters[i].haste = HASTE * TICKS as u32;
        let id = &self.fighters[i].id;
        fio.command(&format!("trail {id} on"));
        // (A bot too: for who sees through its eyes.)
        fio.command(&format!("give {id} key {HASTE_ICON}"));
        // (Rage's scream goes on: then it is heard where it was taken.)
        fio.command(&match self.fighters[i].rage {
            0 => format!("voice {id} {HASTE_SOUND}"),
            _ => format!("sound {HASTE_SOUND} {id}"),
        });
        self.wear(fio, i);
        self.pace(fio, i);
        self.show_status(fio);
    }

    /// What fighter `i` is seen with: over the head how long Haste lasts, and
    /// on the body the flag they carry.
    fn wear(&self, fio: &Fio, i: usize) {
        let f = &self.fighters[i];
        // (Of both, Rage: Haste is seen by its trail.)
        let left = [f.rage, f.haste].map(|n| n.div_ceil(TICKS as u32));
        let over = match left {
            [0, 0] => String::new(),
            [0, left] => format!("{NUMBERS}/{left}.png"),
            [left, _] => format!("{RAGE_NUMBERS}/{left}.png"),
        };
        let on = match self.flags.iter().position(|flag| flag.at == At::With(i)) {
            Some(flag) => format!("| {}", FLAGS[flag]),
            None => String::new(),
        };
        fio.command(&format!("above {} {over} {on}", f.id));
    }

    /// Fighter `i` has taken Rage: it screams until that is over.
    fn enrage(&mut self, fio: &Fio, i: usize) {
        if self.fighters[i].rage == 0 {
            // (Not as another does now.)
            let busy = |n: usize| self.fighters.iter().any(|f| f.rage > 0 && f.screams == n);
            let own = (fio.random() * SCREAMS.len() as f64) as usize % SCREAMS.len();
            let next = (own + 1) % SCREAMS.len();
            let scream = if busy(own) && !busy(next) { next } else { own };
            self.fighters[i].screams = scream;
        }
        self.fighters[i].rage = RAGE * TICKS as u32;
        let f = &self.fighters[i];
        fio.command(&format!("give {} key {RAGE_ICON}", f.id));
        fio.command(&format!("glow {} {RAGE_RED}", f.id));
        fio.command(&format!("overlay {} {RAGE_EDGES}", f.id));
        self.scream(fio, i);
        self.wear(fio, i);
        self.show_status(fio);
    }

    fn scream(&self, fio: &Fio, i: usize) {
        let f = &self.fighters[i];
        let own = match self.is_flyer(i) {
            true => FLYER_SCREAMS,
            false => SCREAMS,
        };
        if f.rage > 0 {
            fio.command(&format!("voice {} {}", f.id, own[f.screams]));
        }
    }

    /// Fighter `i` is itself again: its scream comes to its end.
    fn settle(&mut self, fio: &Fio, i: usize) {
        if std::mem::take(&mut self.fighters[i].rage) == 0 {
            return;
        }
        let id = &self.fighters[i].id;
        fio.command(&format!("voice {id}"));
        fio.command(&format!("take {id} key {RAGE_ICON}"));
        fio.command(&format!("glow {id}"));
        fio.command(&format!("overlay {id}"));
        self.wear(fio, i);
    }

    /// A tick of Rage, for those who have it.
    fn step_rage(&mut self, fio: &Fio) {
        for i in 0..self.fighters.len() {
            match self.fighters[i].rage {
                0 => continue,
                1 => self.settle(fio, i),
                left => {
                    self.fighters[i].rage = left - 1;
                    if (left - 1) % TICKS as u32 != 0 {
                        continue;
                    }
                    self.wear(fio, i);
                }
            }
            self.show_status(fio);
        }
    }

    /// It is over for fighter `i`: all as it was.
    fn calm(&mut self, fio: &Fio, i: usize) {
        if std::mem::take(&mut self.fighters[i].haste) == 0 {
            return;
        }
        let id = &self.fighters[i].id;
        fio.command(&format!("trail {id} off"));
        if self.fighters[i].rage == 0 {
            fio.command(&format!("voice {id}"));
        }
        self.wear(fio, i);
        fio.command(&format!("take {id} key {HASTE_ICON}"));
        self.pace(fio, i);
    }

    /// A tick of Haste, for those who have it.
    fn step_haste(&mut self, fio: &Fio) {
        for i in 0..self.fighters.len() {
            let f = &mut self.fighters[i];
            match f.haste {
                0 => continue,
                1 => self.calm(fio, i),
                left => {
                    f.haste = left - 1;
                    if f.haste % TICKS as u32 != 0 {
                        continue;
                    }
                    if f.haste == (HASTE - HASTE_SOUNDS) * TICKS as u32 && f.rage == 0 {
                        fio.command(&format!("voice {}", f.id));
                    }
                    self.wear(fio, i);
                }
            }
            self.show_status(fio);
        }
    }

    /// Which of [`KINDS`] the character `look` of a cast is.
    fn kind(cast: usize, look: usize) -> Option<usize> {
        let who = CASTS[cast].get(look)?.1;
        KINDS.iter().position(|k| who.starts_with(k.0))
    }

    /// The character `look` of the cast is, for a team or in the colour the
    /// player at `place` picked.
    fn character(of: &Settings, place: usize, look: usize, team: Option<usize>) -> String {
        let all = CASTS[of.cast()];
        let look = look.min(all.len() - 1);
        let one = all[look];
        let Some(team) = team else {
            let kind = Self::kind(of.cast(), look);
            let picked = kind.map(|k| (of.colours[k][place], KINDS[k].1));
            return match picked.filter(|(colour, own)| colour != own) {
                Some((colour, _)) => format!("{}, {}", one.1, COLOURS[colour]),
                None => one.1.into(),
            };
        };
        format!("{}, {}", one.1, TEAMS[team].colour)
    }

    /// How `i` is seen: in the team's colour, else in its own, and with the
    /// flag it carries.
    fn dress(&self, fio: &Fio, i: usize) {
        let f = &self.fighters[i];
        self.wear(fio, i);
        if !f.bot {
            let team = self.settings.teams().then_some(f.team);
            let place = f.place();
            let look = self.settings.look(place);
            let key = match place {
                0 => "character".into(),
                n => format!("character_{}", n + 1),
            };
            let who = match (Self::character(&self.settings, place, look, team), place) {
                (who, n) if who == "Player" && n > 0 => format!("Player {}", n + 1),
                (who, _) => who,
            };
            if fio.property(self.start, &key).as_deref() != Some(&*who) {
                fio.set_property(self.start, &key, &who);
            }
        } else {
            let tint = match self.settings.teams() {
                true => &tint(TEAMS[f.team].colour),
                false => &f.tint,
            };
            fio.set_property(f.who, "tint", tint);
        }
    }

    /// Fighter `i` flies, or is seen as one that does.
    fn is_flyer(&self, i: usize) -> bool {
        let f = &self.fighters[i];
        if f.bot || self.settings.mode.flies() {
            return f.flies || self.settings.mode.flies();
        }
        let look = self.settings.look(f.place());
        let who = Self::character(&self.settings, f.place(), look, None).to_lowercase();
        ["flyer", "angel"].iter().any(|kind| who.starts_with(kind))
    }

    fn begin_match(&mut self, fio: &Fio) {
        if self.phase == Phase::Over {
            for &camera in &self.ends {
                fio.input(camera, "EndView", "");
            }
        }
        for i in 0..self.fighters.len() {
            self.calm(fio, i);
            self.settle(fio, i);
        }
        self.settings = self.chosen.clone();
        if self.flags_on() && self.flag_props.iter().any(|p| p.is_none()) {
            let mode = match self.settings.mode.flies() {
                true => Mode::Flying,
                false => Mode::Teams,
            };
            let title = mode.title();
            fio.log(&format!("This arena has no flags: it is played as {title}"));
            (self.settings.mode, self.chosen.mode) = (mode, mode);
        }
        // What the map has for one kind of match only (a fence, a door, links
        // of the navigation) hangs on these two relays, if it has them.
        let relay = ["Flags off", "Flags on"][usize::from(self.flags_on())];
        let relay = named(fio, "logic_relay", relay);
        if !relay.is_none() {
            fio.input(relay, "Trigger", "");
        }
        self.going = None;
        // (Whoever comes now is placed with all the others.)
        self.phase = Phase::Waiting;
        self.join(fio);
        (self.phase, self.ticks) = (Phase::Fighting, 0);
        for state in self.told {
            fio.input(state, "ClearAll", "");
        }
        let sizes = (self.fighters.len(), self.supplies.len(), self.spots.len());
        for f in &mut self.fighters {
            f.mind.begin(sizes.0, sizes.1, sizes.2);
        }
        self.line_up(fio);
        for flag in 0..2 {
            self.flags[flag].at = At::Home;
            self.put_flag(fio, flag);
        }
        for f in &mut self.fighters {
            (f.frags, f.deaths, f.captures, f.round) = (0, 0, 0, (0, 0));
            // (Nobody is anywhere yet.)
            f.away = Some(0);
        }
        for i in 0..self.fighters.len() {
            if !self.fighters[i].out {
                if self.fighters[i].bot {
                    fio.input(self.fighters[i].who, "Enable", "");
                    let visited = format!("{}{}", lessons::VISITED, self.arena);
                    self.learns(fio, i, &visited, 1);
                }
                self.bring_back(fio, i);
            }
        }
        for supply in &mut self.supplies {
            supply.due = 0;
            fio.input(supply.who, "Respawn", "");
        }
        // (Escape shows the first page again, not where the menu ended.)
        fio.input(self.screens[MENU], "SetGuiPage", "Start");
        self.show_start(fio);
        for (screen, on) in [(MENU, false), (BOARD, false), (CLOCK, true)] {
            self.show(fio, screen, on);
        }
        self.look_at_scores(fio, None, false);
        self.calls.clear();
        self.quiet = 0;
        // (Any of them, but not the same twice in a row.)
        let any = |of: usize| ((fio.random() * of as f64) as usize).min(of - 1);
        self.track = Some(match self.track {
            Some(last) => (last + 1 + any(TRACKS.len() - 1)) % TRACKS.len(),
            None => any(TRACKS.len()),
        });
        // (Not a note before the klaxon.)
        self.music(fio, false);
        if self.settings.countdown > 0.0 {
            self.phase = Phase::Counting;
            for i in 0..self.fighters.len() {
                self.hold(fio, i);
            }
        } else {
            self.sound(fio, FLAG_TAKEN, FLAG_TAKEN_LASTS);
            self.music(fio, true);
        }
        self.show_scores(fio);
        self.show_clock(fio);
        self.show_status(fio);
    }

    /// Fighter `i` stands where they are, with nothing in their hands.
    fn hold(&self, fio: &Fio, i: usize) {
        let f = &self.fighters[i];
        if f.out {
            return;
        }
        if f.bot {
            fio.input(f.who, "Disable", "");
        } else {
            fio.command(&format!("speed {} 0", f.id));
            fio.command(&format!("take {} all", f.id));
        }
    }

    /// The announcer has counted: the match begins.
    fn let_go(&mut self, fio: &Fio) {
        (self.phase, self.ticks) = (Phase::Fighting, 0);
        self.sound(fio, FLAG_TAKEN, FLAG_TAKEN_LASTS);
        self.music(fio, true);
        for i in 0..self.fighters.len() {
            let (flies, f) = (self.is_flyer(i), &self.fighters[i]);
            if f.out {
                continue;
            }
            if f.bot {
                fio.input(f.who, "Enable", "");
                continue;
            }
            fio.command(&format!("speed {} 1", f.id));
            if !flies {
                fio.command(&format!("give {} gun1", f.id));
            }
        }
        self.show_clock(fio);
        self.show_status(fio);
    }

    /// This match's track from its beginning; or it comes to its end.
    fn music(&self, fio: &Fio, on: bool) {
        let track = self.track.filter(|_| on).map(|t| TRACKS[t]);
        fio.command(&match track {
            Some(file) => format!("music \"{file}\" {MUSIC}"),
            None => "music".into(),
        });
    }

    /// `3`, `2` or `1`, while the announcer counts.
    fn counted(&self) -> u32 {
        let left = ticks(self.settings.countdown).saturating_sub(self.ticks);
        left.div_ceil(TICKS as u32).clamp(1, 3)
    }

    /// The announcer counts the last three seconds of `whole`, before a match
    /// begins and before it ends; nothing else is said over that.
    fn count(&mut self, fio: &Fio, whole: u32) {
        let left = whole.saturating_sub(self.ticks);
        if left == ticks(COUNTING).min(whole.saturating_sub(1)) {
            self.calls.clear();
            self.sound(fio, COUNT, COUNTING);
        }
    }

    /// Everybody hears `file`, and the announcer waits until it is over.
    fn sound(&mut self, fio: &Fio, file: &str, lasts: f64) {
        fio.command(&format!("sound \"{file}\""));
        self.quiet = self.quiet.max(ticks(lasts));
    }

    /// The announcer says `what`, after all that is to be said before it.
    fn say(&mut self, what: &'static str) {
        if self.calls.len() < WAITING && !self.calls.contains(&what) {
            self.calls.push(what);
        }
    }

    /// Ten minutes to go, five or one: that is said before all else, being
    /// true only now. (A match of just so long does not begin with it.)
    fn tell_time(&mut self) {
        let left = self.left();
        let now = REMAINING.iter().find(|(s, _)| left == Some(ticks(*s)));
        if let Some((_, word)) = now {
            self.calls.insert(0, word);
        }
    }

    fn step_calls(&mut self, fio: &Fio) {
        let ends = self.phase == Phase::Fighting
            && self
                .left()
                .is_some_and(|left| left < ticks(COUNTING + SAYING));
        if self.quiet > 0 {
            self.quiet -= 1;
        } else if !self.calls.is_empty() && !ends {
            let what = self.calls.remove(0);
            self.sound(fio, what, SAYING);
        }
    }

    fn end_match(&mut self, fio: &Fio) {
        (self.phase, self.ticks) = (Phase::Over, 0);
        for i in 0..self.fighters.len() {
            self.calm(fio, i);
            self.settle(fio, i);
        }
        for f in self.fighters.iter().filter(|f| f.bot && !f.out) {
            fio.input(f.who, "Disable", "");
        }
        self.show_scores(fio);
        self.show_clock(fio);
        fio.log(&format!("The match is over. {}", self.leader(self.me())));
        self.look_at_scores(fio, None, false);
        self.show(fio, BOARD, true);
        self.show_end(fio);
        self.music(fio, false);
        let [orange, green] = [0, 1].map(|t| self.team_score(t));
        if self.settings.teams() && orange != green {
            self.say(WINS[usize::from(green > orange)]);
        }
    }

    /// Everybody sees the arena behind the scores. Of several cameras the
    /// match itself says which: the same after a saved game is loaded.
    fn show_end(&self, fio: &Fio) {
        let number = self
            .fighters
            .iter()
            .map(|f| i64::from(f.frags) + i64::from(f.deaths));
        let number = number.sum::<i64>().unsigned_abs() as usize;
        if let Some(&camera) = self.ends.get(number % self.ends.len().max(1)) {
            fio.input(camera, "ShowView", "");
        }
    }

    fn bring_back(&mut self, fio: &Fio, i: usize) {
        let others: Vec<([f64; 3], bool)> = (0..self.fighters.len())
            .filter(|&o| o != i && self.fighters[o].here())
            .map(|o| (self.fighters[o].at, self.foes(i, o)))
            .collect();
        let team = self.settings.teams().then_some(self.fighters[i].team);
        let spots: Vec<Spot> = self
            .spots
            .iter()
            .map(|(.., s)| Spot {
                at: s.at,
                team: s.team,
            })
            .collect();
        let spot = spots::choose(&spots, team, &others, fio.random());
        let safe = ticks(self.settings.protection);
        if !self.fighters[i].bot {
            // (Chosen while it was in the match: `restyle`.)
            self.settings.looks = self.chosen.looks;
            self.settings.colours = self.chosen.colours;
        }
        let flies = self.is_flyer(i);
        let f = &mut self.fighters[i];
        (f.away, f.safe, f.arms, f.wants) = (None, safe, 0, Want::Fight);
        if f.first() {
            fio.command("deathcam off");
        } else if f.named {
            fio.command(&format!("deathcam off | {}", f.id));
        }
        (f.mind.view, f.mind.goes) = (None, None);
        f.bare = if f.bot { BARE } else { 0 };
        let Some((start, _, spot)) = self.spots.get(spot) else {
            return;
        };
        f.at = spot.at;
        // With more of a side than it has Player Starts one stands beside
        // who is there, not in them.
        let beside = spots::taken(spot.at, &others).then(|| {
            let free = |p: &&Beside| {
                (team.is_none() || p.team == team)
                    && (flies || !p.aloft)
                    && !spots::taken(p.at, &others)
            };
            self.beside.iter().find(free).map(|p| p.at)
        });
        let beside = beside.flatten();
        if let Some(at) = beside {
            f.at = at;
        }
        let to = match fio.name(*start).filter(|_| beside.is_none()) {
            Some(start) if !f.bot || (!self.guest && !f.flies) => start,
            // (A Player Start may be too low for a bot, which is taller: who
            // walks is put on the floor, but one that flies would be in it.)
            _ => {
                let up = f.up() - PLAYER_UP;
                let [x, y, z] = lower(f.at, -up);
                format!("{x} {y} {z}")
            }
        };
        fio.command(&format!("respawn {} {to}", f.id));
        if !f.bot {
            // With a pistol, not with what one died with: a flyer has its
            // mouth. (One who is it in Settings alone has both, in one slot,
            // and shoots with its mouth.)
            let id = &f.id;
            fio.command(&format!("take {id} all"));
            if !flies {
                fio.command(&format!("give {id} gun1"));
            }
        }
        self.dress(fio, i);
        self.arrive(fio, i, *start);
    }

    /// Fio's spawn effect round fighter `i`, who has come at `start`. In a
    /// game with teams, and at a team's own Player Start, it is the team's
    /// colour and always there; else the Player Start says.
    fn arrive(&self, fio: &Fio, i: usize, start: Object) {
        let f = &self.fighters[i];
        let whose = fio.property(start, "team").unwrap_or_default();
        let of_start = TEAMS.iter().position(|t| {
            let names = [t.id, t.title, t.word];
            names.iter().any(|n| whose.eq_ignore_ascii_case(n))
        });
        let team = if self.settings.teams() {
            Some(f.team)
        } else {
            of_start
        };
        let colour = match team {
            Some(team) => tint(TEAMS[team].glow),
            None if fio.property(start, "spawn_effect").as_deref() == Some("false") => return,
            None => fio.property(start, "spawn_colour").unwrap_or_default(),
        };
        let colour = colour.replace(['[', ']', ','], " ");
        fio.command(&format!("arrive {} {}", f.id, colour.trim()));
    }

    /// `victim` has died, and who did it is known, or nobody did.
    fn died(&mut self, fio: &Fio, victim: usize, killer: Option<usize>) {
        if self.phase != Phase::Fighting || !self.fighters[victim].here() {
            return;
        }
        self.calm(fio, victim);
        self.settle(fio, victim);
        self.fighters[victim].cries = false;
        if self.fighters[victim].bot {
            fio.command(&format!("sound {DEATH} {}", self.fighters[victim].id));
        }
        if std::mem::take(&mut self.fighters[victim].overkilled) {
            let by = killer.map_or("nobody", |k| &self.fighters[k].id[..]);
            fio.command(&format!("gib {} by {by}", self.fighters[victim].id));
        }
        // (A player clicks to come back, and sees to it before long.)
        let own = self.fighters[victim].first() || self.fighters[victim].named;
        let wait = match own {
            true => PLAYER_WAITS,
            false => ticks(self.settings.respawn),
        };
        let v = &mut self.fighters[victim];
        (v.deaths, v.away) = (v.deaths + 1, Some(wait));
        let died = v.title.clone();
        let line = match killer {
            Some(k) if k != victim => {
                let foe = self.foes(k, victim);
                if foe {
                    self.fought(fio, k, victim);
                }
                self.fighters[k].frags += if foe { 1 } else { -1 };
                format!("{} killed {died}", self.fighters[k].title)
            }
            _ => {
                self.fighters[victim].frags -= 1;
                format!("{died} died")
            }
        };
        let with = self.fighters[victim].hurt_with;
        let said = match (killer, with) {
            (Some(k), "") if k != victim => format!("Killed by {}", self.fighters[k].title),
            (Some(k), _) if k != victim => {
                format!("Killed by {} with {with}", self.fighters[k].title)
            }
            (_, "a fall" | "") => "Killed by a fall".into(),
            (_, _) => format!("Killed by your own {with}"),
        };
        if own {
            let who = killer
                .filter(|&k| k != victim)
                .map(|k| &self.fighters[k].id);
            let who = who.map_or("none", |id| id);
            let dead = &self.fighters[victim].id;
            fio.command(&format!("deathcam {who} | {said} | {dead}"));
        }
        fio.log(&line);
        self.let_fall(fio, victim);
        self.show_status(fio);
        self.scored(fio);
    }

    /// Somebody's score is another: it may be the last.
    fn scored(&mut self, fio: &Fio) {
        self.show_scores(fio);
        let limit = self.settings.limit();
        if limit > 0 && self.phase == Phase::Fighting && self.best().1 >= limit {
            self.end_match(fio);
        }
    }

    /// What a team has: captures, or its fighters' frags.
    fn team_score(&self, team: usize) -> i32 {
        let of = self.fighters.iter().filter(|f| f.team == team);
        match self.flags_on() {
            true => of.map(|f| f.captures as i32).sum(),
            false => of.map(|f| f.frags).sum(),
        }
    }

    /// Who leads and with how many, and whether another has as many.
    fn best(&self) -> (&str, i32, bool) {
        let scores: Vec<(&str, i32)> = match self.settings.teams() {
            true => (0..2)
                .map(|t| (TEAMS[t].title, self.team_score(t)))
                .collect(),
            false => {
                let over = self.phase == Phase::Over;
                let of = self.fighters.iter().filter(|f| !f.out || f.late && over);
                of.map(|f| (f.title.as_str(), f.frags)).collect()
            }
        };
        let most = scores.iter().map(|s| s.1).max().unwrap_or(0);
        let mut first = scores.into_iter().filter(|s| s.1 == most);
        let name = first.next().map_or("Nobody", |s| s.0);
        (name, most, first.next().is_some())
    }

    /// How it stands, or ended, as `me` reads it.
    fn leader(&self, me: Option<&Fighter>) -> String {
        let me = me.map(|f| &f.title[..]);
        let of = match self.settings.limit() {
            0 => String::new(),
            limit => format!(" of {limit}"),
        };
        match (self.best(), self.phase, self.settings.teams()) {
            ((_, most, true), Phase::Over, _) => format!("A draw at {most}"),
            ((name, most, _), Phase::Over, true) => format!("{name} wins with {most}"),
            ((name, most, _), Phase::Over, _) if Some(name) == me => format!("You win with {most}"),
            ((name, most, _), Phase::Over, _) => format!("{name} wins with {most}"),
            (_, _, true) => {
                let [one, two] = [0, 1].map(|t| self.team_score(t));
                format!(
                    "{} {one} : {two} {}{}",
                    TEAMS[0].title,
                    TEAMS[1].title,
                    if of.is_empty() { of } else { format!(",{of}") }
                )
            }
            ((_, most, true), _, _) => format!("Level at {most}{of}"),
            ((name, most, _), _, _) => format!("{name}: {most}{of}"),
        }
    }

    /// The player at this computer, when all of them are.
    fn me(&self) -> Option<&Fighter> {
        self.fighters.iter().find(|f| f.first() && !f.named)
    }

    // The flags.

    fn put_flag(&self, fio: &Fio, flag: usize) {
        let prop = self.flag_props[flag];
        let Some(id) = fio.name(prop) else { return };
        match self.flags[flag].place().filter(|_| self.flags_on()) {
            Some([x, y, z]) => {
                fio.command(&format!("setpos {id} {x} {y} {z}"));
                fio.input(prop, "Show", "");
            }
            None => drop(fio.input(prop, "Hide", "")),
        }
    }

    /// Every bot that was hurt cries out, one of three ways.
    fn cry(&mut self, fio: &Fio) {
        for (i, f) in self.fighters.iter_mut().enumerate() {
            if std::mem::take(&mut f.cries) {
                let pain = PAIN[(self.ticks as usize / 7 + i) % PAIN.len()];
                fio.command(&format!("sound {pain} {}", f.id));
            }
        }
    }

    /// Whatever flag `i` has falls where they are.
    fn let_fall(&mut self, fio: &Fio, i: usize) {
        // (To the floor: who had it may have been flying.)
        let f = &self.fighters[i];
        let floor = fio.ray(f.at, lower(f.at, DEEP), f.who);
        // (With nothing under them it falls to the end of the world.)
        let end = lower(f.at, if self.pits.is_empty() { 0.0 } else { DEEP });
        let lost = flags::swallowed(&self.pits, f.at, floor.map_or(end, |hit| hit.at));
        let at = lower(floor.map_or(f.floor(), |hit| hit.at), -FLAG_UP);
        let wait = ticks(self.settings.flag_return);
        if let Some(flag) = flags::drop(&mut self.flags, i, at, wait) {
            self.wear(fio, i);
            if lost {
                flags::send_home(&mut self.flags, flag);
            }
            self.put_flag(fio, flag);
            let line = format!(
                "{} dropped the {} flag",
                self.fighters[i].title, TEAMS[flag].title
            );
            fio.log(&line);
            if lost {
                fio.log(&format!("The {} flag is home again", TEAMS[flag].title));
                self.say(RETURNED[flag]);
            }
        }
    }

    /// `by` has taken supply `which`: who was on the way there and sees it
    /// may not forget that.
    fn taken(&mut self, fio: &Fio, which: usize, by: usize) {
        let wait = self.supplies[which].wait;
        let mind = &mut self.fighters[by].mind;
        if let Some(back) = mind.back.get_mut(which) {
            *back = self.ticks + wait;
        }
        let (at, floor) = (self.fighters[by].at, self.fighters[by].floor());
        for (i, f) in self.fighters.iter_mut().enumerate() {
            let d = [0, 1, 2].map(|k| f.at[k] - at[k]);
            let near = d.iter().map(|n| n * n).sum::<f64>() < COLLECTS * COLLECTS;
            if i != by && f.bot && f.away.is_none() && near {
                f.mind.notice(by, floor, self.ticks);
            }
        }
        for i in 0..self.fighters.len() {
            let f = &self.fighters[i];
            let sees = f.mind.where_was(by, self.ticks, THINK + 1).is_some();
            if i != by && f.bot && f.here() && f.wants == Want::Supply(which as u8) && sees {
                self.almost(fio, i, which, by);
            }
        }
    }

    fn step_flags(&mut self, fio: &Fio) {
        let here = |(who, f): (usize, &Fighter)| {
            f.here().then_some(Toucher {
                who,
                team: f.team,
                at: f.at,
            })
        };
        let touching: Vec<Toucher> = self.fighters.iter().enumerate().filter_map(here).collect();
        let mut events = std::mem::take(&mut self.events);
        flags::tick(&mut self.flags, &touching, &mut events);
        let (any, mut captured) = (!events.is_empty(), false);
        for event in events.drain(..) {
            let (flag, by, did) = match event {
                Event::Taken { flag, by, home } => {
                    if home {
                        self.sound(fio, FLAG_TAKEN, FLAG_TAKEN_LASTS);
                    }
                    (flag, Some(by), "took")
                }
                Event::Returned { flag, by } => {
                    self.say(RETURNED[flag]);
                    (flag, by, "brought back")
                }
                Event::Captured { flag, by } => {
                    self.fighters[by].captures += 1;
                    captured = true;
                    let team = self.fighters[by].team;
                    let title = TEAMS[team].title;
                    fio.command(&format!("message \"{title} team captured the flag!\""));
                    self.sound(fio, CAPTURED, CAPTURED_LASTS);
                    self.say(SCORES[team]);
                    (flag, Some(by), "captured")
                }
            };
            self.put_flag(fio, flag);
            let line = match by {
                Some(by) => {
                    self.dress(fio, by);
                    format!(
                        "{} {did} the {} flag",
                        self.fighters[by].title, TEAMS[flag].title
                    )
                }
                None => format!("The {} flag is home again", TEAMS[flag].title),
            };
            fio.log(&line);
        }
        self.events = events;
        if any {
            self.show_status(fio);
        }
        if captured {
            self.scored(fio);
        }
    }

    // What the screens show.

    fn show(&self, fio: &Fio, screen: usize, on: bool) {
        fio.input(
            self.screens[screen],
            if on { "GuiOn" } else { "GuiOff" },
            "",
        );
    }

    fn write(&self, fio: &Fio, screen: usize, element: &str, text: &str) {
        fio.input(
            self.screens[screen],
            "SetGuiText",
            &format!("{element},{text}"),
        );
    }

    /// The same on the screen of `of` alone.
    fn write_for(&self, fio: &Fio, of: &Fighter, screen: usize, element: &str, text: &str) {
        self.write(fio, screen, &format!("@{} {element}", of.id), text);
    }

    fn put_value(&self, fio: &Fio, key: &str, text: &str) {
        fio.input(self.state, "SetValue", &format!("{key}:string={text}"));
    }

    /// Ticks until the match is over, or the next one begins; `None`: no end.
    fn left(&self) -> Option<u32> {
        let whole = match self.phase {
            Phase::Over => ticks(self.settings.intermission).max(1),
            _ if self.settings.time_limit == 0 => return None,
            _ => ticks(f64::from(self.settings.time_limit)),
        };
        Some(whole.saturating_sub(self.played()))
    }

    /// Ticks since the match began: none while the announcer counts.
    fn played(&self) -> u32 {
        match self.phase {
            Phase::Counting => 0,
            _ => self.ticks,
        }
    }

    fn show_clock(&self, fio: &Fio) {
        let seconds = self.left().unwrap_or(self.played()).div_ceil(TICKS as u32);
        self.put_value(
            fio,
            "clock",
            &format!("{}:{:02}", seconds / 60, seconds % 60),
        );
        let foot = match self.phase {
            Phase::Over => format!("The next match begins in {seconds}, or with R.  M: menu"),
            _ if self.apart() => "R: restart    M: change match    Esc: menu".into(),
            _ => "R: restart    M: change match    V: spectate    Esc: menu".into(),
        };
        self.write(fio, BOARD, "foot", &foot);
        // (What only the host may do is not said to the others.)
        for (_, f) in self.each().filter(|(_, f)| !f.first()) {
            let foot = match self.phase {
                Phase::Over => &format!("The next match begins in {seconds}"),
                _ => "Esc: menu",
            };
            self.write_for(fio, f, BOARD, "foot", foot);
        }
    }

    fn show_scores(&self, fio: &Fio) {
        self.show_standing(fio);
        let teams = self.settings.teams();
        let mut rows: Vec<&Fighter> = self.fighters.iter().filter(|f| !f.out).collect();
        rows.sort_by_key(|f| {
            (
                teams.then_some(f.team),
                -(f.captures as i32),
                -f.frags,
                f.deaths,
            )
        });
        // (The last of more than there is room for are not shown.)
        rows.truncate(SCORE_LINES);
        let column = |of: &dyn Fn(&Fighter) -> String| {
            rows.iter().map(|f| of(f)).collect::<Vec<_>>().join("\\n")
        };
        let show = |on: bool, element: &str| {
            let input = if on { "ShowElement" } else { "HideElement" };
            fio.input(self.screens[BOARD], input, element);
        };
        // A band across lines `from` and on, behind them.
        let band = |element: &str, x: usize, wide: usize, from: usize, lines: usize| {
            show(lines > 0, element);
            let (y, high) = (SCORES_AT + from * SCORE_HIGH, lines * SCORE_HIGH);
            let place = format!("{element},{x},{y},{wide},{high}");
            if lines > 0 {
                fio.input(self.screens[BOARD], "MoveElement", &place);
            }
        };
        let line = |of: &Fighter| rows.iter().position(|f| f.id == of.id);
        let me = self.me().and_then(line);
        band(
            "You",
            30,
            SCORES_WIDE - 60,
            me.unwrap_or(0),
            usize::from(me.is_some()),
        );
        let first = rows.iter().filter(|f| f.team == 0).count();
        for (team, from, lines) in [(0, 0, first), (1, first, rows.len() - first)] {
            let lines = if teams { lines } else { 0 };
            band(&format!("Side{}", team + 1), 30, 10, from, lines);
        }
        for (element, x, wide) in [
            ("names", 56, 290),
            ("teams", 356, 150),
            ("captures", 500, 120),
            ("frags", 620, 110),
            ("deaths", 730, 120),
        ] {
            band(element, x, wide, 0, rows.len());
        }
        for element in ["teams", "head_teams"] {
            show(teams, element);
        }
        let arena = self.arenas.get(self.settings.arena);
        let arena = arena.map_or("This map", |a| &a.title);
        let about = format!("{arena}   {}", self.settings.mode.title());
        self.write(fio, BOARD, "about", &about);
        self.write(fio, BOARD, "title", &self.leader(self.me()));
        // Each at a machine of their own sees their own line marked.
        for (_, f) in self.each() {
            self.write_for(fio, f, BOARD, "title", &self.leader(Some(f)));
            if let Some(at) = line(f) {
                let place = format!(
                    "@{} You,30,{},{},{SCORE_HIGH}",
                    f.id,
                    SCORES_AT + at * SCORE_HIGH,
                    SCORES_WIDE - 60
                );
                fio.input(self.screens[BOARD], "MoveElement", &place);
                let you = format!("@{} You", f.id);
                fio.input(self.screens[BOARD], "ShowElement", &you);
            }
        }
        self.write(fio, BOARD, "names", &column(&|f| f.title.clone()));
        self.write(
            fio,
            BOARD,
            "teams",
            &column(&|f| TEAMS[f.team].title.into()),
        );
        self.write(fio, BOARD, "frags", &column(&|f| f.frags.to_string()));
        self.write(fio, BOARD, "deaths", &column(&|f| f.deaths.to_string()));
        self.write(fio, BOARD, "captures", &column(&|f| f.captures.to_string()));
        for element in ["captures", "head_captures"] {
            show(self.flags_on(), element);
        }
    }

    /// Beside the clock: the teams' scores and where their flags are; without
    /// teams, how the player does and who leads.
    fn show_standing(&self, fio: &Fio) {
        let show = |on: bool, element: &str| {
            let input = if on { "ShowElement" } else { "HideElement" };
            fio.input(self.screens[CLOCK], input, element);
        };
        let (teams, flags) = (self.settings.teams(), self.flags_on());
        for team in 0..2 {
            let n = team + 1;
            show(teams, &format!("Score{n}"));
            show(flags, &format!("Flag{n}"));
            show(flags, &format!("State{n}"));
            if teams {
                let score = self.team_score(team).to_string();
                self.write(fio, CLOCK, &format!("Score{n}"), &score);
            }
            if flags {
                let state = match self.flags[team].at {
                    At::Home => "HOME".into(),
                    At::Down(..) => "DROPPED".into(),
                    At::With(who) => self.fighters[who].title.to_uppercase(),
                };
                self.write(fio, CLOCK, &format!("State{n}"), &state);
            }
        }
        let standing = self.standing(self.me());
        show(!standing.is_empty(), "leader");
        self.put_value(fio, "leader", &standing);
        for (_, f) in self.each() {
            self.write_for(fio, f, CLOCK, "leader", &self.standing(Some(f)));
        }
    }

    /// A few words on how it stands: what the scores beside the clock do not
    /// say, as `me` reads it.
    fn standing(&self, me: Option<&Fighter>) -> String {
        let limit = self.settings.limit();
        if self.settings.teams() {
            return match limit {
                0 => String::new(),
                _ => format!("First to {limit}"),
            };
        }
        let of = match limit {
            0 => String::new(),
            _ => format!(" of {limit}"),
        };
        let (leads, most, level) = self.best();
        match me.filter(|f| !f.out) {
            _ if level => format!("Level at {most}{of}"),
            Some(me) if me.title == leads => format!("You lead with {most}{of}"),
            Some(me) => {
                let ahead = |f: &&Fighter| !f.out && f.frags > me.frags;
                let place = self.fighters.iter().filter(ahead).count() + 1;
                let th = ["", "st", "nd", "rd"].get(place).unwrap_or(&"th");
                format!("You: {place}{th} with {}   {leads}: {most}{of}", me.frags)
            }
            None => format!("{leads}: {most}{of}"),
        }
    }

    /// Where the flags are, and what holds a player up.
    fn show_status(&self, fio: &Fio) {
        if self.phase != Phase::Waiting && self.flags_on() {
            self.show_standing(fio);
        }
        if !self.apart() {
            let me = self.fighters.iter().position(Fighter::first);
            return self.write(fio, STATUS, "status", &self.status(me));
        }
        self.write(fio, STATUS, "status", "");
        for (i, f) in self.each() {
            self.write_for(fio, f, STATUS, "status", &self.status(Some(i)));
        }
    }

    /// The same as player `me` reads it.
    fn status(&self, me: Option<usize>) -> String {
        let mut lines = Vec::new();
        if self.phase != Phase::Waiting && self.flags_on() {
            for (flag, team) in self.flags.iter().zip(&TEAMS) {
                if matches!(flag.at, At::With(who) if Some(who) == me) {
                    lines.push(format!(
                        "You have the {} flag: take it to yours",
                        team.title
                    ));
                }
            }
        }
        let me = me.map(|i| &self.fighters[i]);
        let guest = me.is_some_and(|f| f.named && !f.first());
        match self.phase {
            // (As the host's menu has it so far.)
            Phase::Waiting if guest => {
                let arena = self.arenas.get(self.chosen.arena);
                let arena = arena.map_or("This map", |a| &a.title);
                lines.push("Waiting for the host".into());
                lines.push(format!("{arena}   {}", self.chosen.mode.title()));
            }
            Phase::Waiting => lines.push("Esc: the menu".into()),
            Phase::Counting => lines.push(format!("The match begins in {}", self.counted())),
            // (Fio shows the controls, for a while.)
            _ if self.watching => {}
            Phase::Fighting => {
                if let Some(f) = me.filter(|f| !f.out) {
                    if f.rage > 0 {
                        lines.push(format!("RAGE: {}", f.rage.div_ceil(TICKS as u32)));
                    }
                    if f.haste > 0 {
                        // (One does not see what is above one's own head.)
                        lines.push(format!("Haste: {}", f.haste.div_ceil(TICKS as u32)));
                    }
                }
                // (Fio shows whoever sees their killer who that was, and that
                // a click brings them back.)
                let with = |f: &&Fighter| !f.bot && !f.out && !f.first() && !f.named;
                for f in self.fighters.iter().filter(with) {
                    let Some(left) = f.away else { continue };
                    lines.push(format!(
                        "{} is down: back in {}",
                        f.title,
                        left / TICKS as u32 + 1
                    ));
                }
            }
            Phase::Over => {}
        }
        lines.join("\\n")
    }

    /// The chosen arena, its name and its picture, at `place`; and, when it
    /// is open, the list of all below it. `None`: neither is to be seen.
    fn show_arenas(&self, fio: &Fio, place: Option<[usize; 4]>) {
        let menu = self.screens[MENU];
        let show = |on: bool, element: &str| {
            let input = if on { "ShowElement" } else { "HideElement" };
            fio.input(menu, input, element);
        };
        let put = |element: &str, [x, y, w, h]: [usize; 4]| {
            show(true, element);
            fio.input(menu, "MoveElement", &format!("{element},{x},{y},{w},{h}"));
        };
        let line = |button: &str, picture: &str, arena: usize, [x, y, w, h]: [usize; 4]| {
            let is = self.arenas.get(arena);
            let file = is.map_or(&self.arena, |a| &a.file);
            let title = is.map_or("This map", |a| &a.title).to_uppercase();
            put(button, [x, y, w, h]);
            let wide = (h - 8) * 16 / 9;
            put(picture, [x + 4, y + 4, wide, h - 8]);
            self.write(fio, MENU, picture, &format!("maps/{file}"));
            // (The name stands beside the picture.)
            let name = format!("{button}Name");
            put(&name, [x + wide + 24, y, w - wide - 84, h]);
            self.write(fio, MENU, &name, &title);
        };
        let Some([x, y, w, h]) = place else {
            for element in [
                "ArenaPick",
                "ArenaPickName",
                "ArenaPicture",
                "ArenaArrow",
                "ArenaUp",
                "ArenaDown",
            ] {
                show(false, element);
            }
            for n in 1..=ARENAS_SHOWN {
                show(false, &format!("Arena{n}"));
                show(false, &format!("Arena{n}Picture"));
                show(false, &format!("Arena{n}Name"));
            }
            return;
        };
        line("ArenaPick", "ArenaPicture", self.chosen.arena, [x, y, w, h]);
        put("ArenaArrow", [x + w - 46, y + h / 2 - 11, 26, 22]);
        let Some(from) = self.listed else { return };
        let open = self.chosen.open(&self.arenas);
        let all = open.len();
        let (top, seen) = (y + h + 6, all.min(ARENAS_SHOWN));
        let high = ((TOP + ROOM - top) / seen.max(1)).min(ARENA);
        // (Room for the two buttons, when there are more.)
        let w = if all > seen { w - 60 } else { w };
        for n in 0..seen {
            let button = format!("Arena{}", n + 1);
            let at = [x, top + n * high, w, high - 4];
            line(&button, &format!("{button}Picture"), open[from + n], at);
        }
        if all > seen {
            let half = seen * high / 2;
            put("ArenaUp", [x + w + 6, top, 54, half - 4]);
            put("ArenaDown", [x + w + 6, top + half, 54, half - 4]);
        }
        let chosen = open.iter().position(|&i| i == self.chosen.arena);
        let chosen = chosen
            .and_then(|n| n.checked_sub(from))
            .filter(|n| *n < seen);
        // (It may be one that the list does not show just now.)
        let line = chosen.map_or("-Arena1".into(), |n| format!("Arena{}", n + 1));
        fio.input(menu, "ChooseCharacter", &line);
    }

    fn show_menu(&self, fio: &Fio) {
        let menu = self.screens[MENU];
        let shown = |on: bool, element: &str| {
            fio.input(
                menu,
                if on { "ShowElement" } else { "HideElement" },
                element,
            );
        };
        let rows = self.chosen.rows(&self.arenas);
        let lines = |r: &Row| match &r.shown {
            Shown::Pick { .. } if r.name == "Arena" => 1,
            Shown::Pick { options, .. } => options.len().div_ceil(a_line(options.len())),
            Shown::Slide { .. } => 1,
        };
        let pitch = ((ROOM - TALLER) / rows.iter().map(lines).sum::<usize>()).min(PITCH);
        let high = pitch - 12;
        let mut y = TOP;
        self.show_arenas(fio, None);
        for name in ROWS {
            // (What is below the open list is under it.)
            let below = y > TOP && self.listed.is_some() && !matches!(name, "Humans" | "Arena");
            let row = rows.iter().find(|r| r.name == name && !below);
            shown(row.is_some(), &format!("{name}Label"));
            let (slides, most) = parts(name);
            if slides {
                shown(row.is_some(), name);
                shown(row.is_some(), &format!("{name}Value"));
            }
            let picks = match row.map(|r| &r.shown) {
                Some(Shown::Pick { options, .. }) => options.len(),
                _ => 0,
            };
            for n in 0..most {
                shown(n < picks, &format!("{name}{}", n + 1));
            }
            let Some(row) = row else { continue };
            let put = |element: &str, [x, y, w, h]: [usize; 4]| {
                let place = format!("{element},{x},{y},{w},{h}");
                fio.input(menu, "MoveElement", &place);
            };
            put(&format!("{name}Label"), [LEFT, y, LABEL, high]);
            let at = LEFT + LABEL;
            match &row.shown {
                Shown::Pick { .. } if name == "Arena" => {
                    put("ArenaLabel", [LEFT, y, LABEL, high + TALLER]);
                    self.show_arenas(fio, Some([at, y, WIDE, high + TALLER]));
                    y += TALLER;
                }
                Shown::Slide { at: to, text } => {
                    put(name, [at, y + high / 2 - 17, WIDE - 180, 34]);
                    put(&format!("{name}Value"), [at + WIDE - 164, y, 164, high]);
                    self.write(fio, MENU, name, &to.to_string());
                    self.write(fio, MENU, &format!("{name}Value"), text);
                }
                Shown::Pick { options, chosen } => {
                    for (line, of) in options.chunks(a_line(options.len())).enumerate() {
                        let wide = (WIDE + 6) / of.len();
                        for (n, text) in of.iter().enumerate() {
                            let button = format!("{name}{}", line * a_line(options.len()) + n + 1);
                            put(&button, [at + n * wide, y + line * pitch, wide - 6, high]);
                            self.write(fio, MENU, &button, text);
                        }
                    }
                    let chosen = format!("{name}{}", chosen + 1);
                    fio.input(menu, "ChooseCharacter", &chosen);
                }
            }
            y += lines(row) * pitch;
        }
        // The arena itself: behind it all, and in full beside the rows.
        let arena = self.arenas.get(self.chosen.arena);
        let file = arena.map_or(&self.arena, |a| &a.file);
        fio.input(menu, "SetGuiBackground", &format!("maps/{file}"));
        self.write(fio, MENU, "Preview", &format!("maps/{file}"));
        let title = arena.map_or("This map", |a| &a.title).to_uppercase();
        self.write(fio, MENU, "PreviewName", &title);
        let about = arena.map_or("", |a| &a.about);
        let about = in_lines(about, PREVIEW_LETTERS).join("\\n");
        self.write(fio, MENU, "PreviewAbout", &about);
        self.show_start(fio);
        // One NEXT for each: Fio hosts by the player's own press of it.
        let game = self.chosen.game;
        for (next, of) in [
            ("Next", With::Single),
            ("NextLocal", With::Local),
            ("NextInternet", With::Internet),
        ] {
            shown(game == of, next);
        }
        // (Whoever plays alone may go straight in, as who they were last.)
        shown(game == With::Single, "PlayNow");
        // (Whoever watches can always come back.)
        let watch = (game == With::Single && !self.apart()) || self.watching;
        shown(watch, "Watch");
        shown(!watch, "Networking");
        self.write(
            fio,
            MENU,
            "Watch",
            if self.watching { "PLAY" } else { "SPECTATE" },
        );
        self.show_characters(fio);
        if self.apart() && self.phase == Phase::Waiting {
            // (Who waits reads what is chosen.)
            self.show_status(fio);
        }
    }

    /// The first page: how a game begins, and over a match how it goes on.
    fn show_start(&self, fio: &Fio) {
        let menu = self.screens[MENU];
        let on = self.phase != Phase::Waiting;
        for element in [
            "Resume",
            "Restart",
            "AddBot",
            "RemoveBot",
            "MatchSettings",
            "Exit",
            "Now",
        ] {
            let input = if on { "ShowElement" } else { "HideElement" };
            fio.input(menu, input, element);
        }
        // (Only one who plays alone can watch.)
        let watch = on && fio.find("player").len() < 2;
        let input = if watch { "ShowElement" } else { "HideElement" };
        fio.input(menu, input, "Spectate");
        let text = if self.watching { "PLAY" } else { "SPECTATE" };
        self.write(fio, MENU, "Spectate", text);
        let places = match on {
            true => [
                "Host,100,410,520,68",
                if watch {
                    "Restart,366,566,254,68"
                } else {
                    "Restart,100,566,520,68"
                },
                "Join,366,644,254,68",
            ],
            false => [
                "Host,100,380,520,140",
                "Restart,366,566,254,68",
                "Join,100,556,520,140",
            ],
        };
        for place in places {
            fio.input(menu, "MoveElement", place);
        }
        self.write(fio, MENU, "Host", if on { "NEW MATCH" } else { "START" });
        let arena = self.arenas.get(self.settings.arena);
        let arena = arena.map_or("This map", |a| &a.title);
        let bots = match self.bots_in() {
            1 => "1 bot".into(),
            n => format!("{n} bots"),
        };
        let now = format!("{arena}   {}   {bots}", self.settings.mode.title());
        self.write(fio, MENU, "Now", &now.to_uppercase());
    }

    /// The page of the characters, for the player it is about.
    fn show_characters(&self, fio: &Fio) {
        let (menu, chosen) = (self.screens[MENU], &self.chosen);
        let team = chosen.teams().then_some(chosen.side);
        let names = CASTS[chosen.cast()];
        let look = chosen.look(self.whose).min(names.len() - 1);
        // (Many of them lie over one another a little.)
        let more = names.len().max(2) - 1;
        let step = ((SCREEN - 68 - TILE) / more).min(TILE + TILE_GAP);
        let first = (SCREEN - TILE - (names.len() - 1) * step) / 2;
        for tile in 0..TILES {
            let button = format!("Look{}", tile + 1);
            let there = tile < names.len();
            fio.input(
                menu,
                if there { "ShowElement" } else { "HideElement" },
                &button,
            );
            if !there {
                continue;
            }
            let who = match (Self::character(chosen, self.whose, tile, team), self.whose) {
                (who, n) if who == "Player" && n > 0 => format!("Player {}", n + 1),
                (who, _) => who,
            };
            fio.input(menu, "SetGuiCharacter", &format!("{button},{who}"));
            self.write(fio, MENU, &button, names[tile].0);
            let x = first + tile * step;
            fio.input(menu, "MoveElement", &format!("{button},{x},{TILES_AT}"));
        }
        fio.input(menu, "ChooseCharacter", &format!("Look{}", look + 1));
        // A colour to pick, for whom takes one and is in no team.
        let kind = Self::kind(chosen.cast(), look).filter(|_| team.is_none());
        let input = if kind.is_some() {
            "ShowElement"
        } else {
            "HideElement"
        };
        fio.input(menu, input, "ColourLabel");
        for n in 0..COLOURS.len() {
            let button = format!("Colour{}", n + 1);
            fio.input(menu, input, &button);
            let mark = kind.is_some_and(|k| chosen.colours[k][self.whose] == n);
            self.write(fio, MENU, &button, if mark { "\u{221a}" } else { "" });
        }
        let mut whose = match team {
            Some(team) => format!("{} team", TEAMS[team].title),
            None => chosen.mode.title().into(),
        };
        if self.picking {
            whose = "Choose your fighter".into();
        }
        let two = chosen.two() && !self.apart();
        if two {
            whose = format!("Player {}: {whose}", self.whose + 1);
        }
        self.write(fio, MENU, "Whose", &whose);
        for (elements, on) in [
            ("CharacterStep1 CharacterLine1 CharacterStep2 CharacterLine2 CharacterTitle Play CharacterBack", !self.picking),
            (
                "CharacterDone CharacterSettings TabCharacterSettings TabCharacterSound TabCharacterGame \
                 TabCharacterCharacter",
                self.picking,
            ),
        ] {
            let input = if on { "ShowElement" } else { "HideElement" };
            for element in elements.split_whitespace() {
                fio.input(menu, input, element);
            }
        }
        let me = self
            .fighters
            .iter()
            .position(|f| !f.bot && f.place() == self.whose);
        // (Another way to move is not for the middle of a life.)
        let later = self.picking
            && self.phase != Phase::Waiting
            && me.is_some_and(|i| {
                let who = Self::character(chosen, self.whose, look, None).to_lowercase();
                let flies = chosen.mode.flies()
                    || ["flyer", "angel"].iter().any(|kind| who.starts_with(kind));
                flies != self.is_flyer(i)
            });
        let hint = match names[look].0 {
            _ if later => "You are this fighter from when you come back next.",
            "Flyer" | "Angel" => "Look where you want to go. Space up, C down. Touch to bite.",
            _ => "",
        };
        self.write(fio, MENU, "Hint", hint);
        let other = format!("PLAYER {}'S FIGHTER", 2 - self.whose);
        self.write(fio, MENU, "Other", &other);
        fio.input(
            menu,
            if two { "ShowElement" } else { "HideElement" },
            "Other",
        );
    }

    // The menu and the keys.

    /// Player `who` holds Tab, or no more; `None`: nobody does. Each at a
    /// machine of their own, the scores are for those alone who do.
    fn look_at_scores(&mut self, fio: &Fio, who: Option<&str>, down: bool) {
        let had = !self.looking.is_empty();
        match who {
            Some(who) => self.looking.retain(|id| id != who),
            None => self.looking.clear(),
        }
        self.looking.extend(who.filter(|_| down).map(String::from));
        if had || who.is_some() {
            fio.input(self.screens[BOARD], "GuiFor", &self.looking.join(" "));
        }
        if who.is_some() {
            self.show(fio, BOARD, !self.looking.is_empty());
        }
    }

    /// The mouse wheel, so many notches down: the open list of arenas goes
    /// along by as many.
    fn scrolled(&mut self, fio: &Fio, notches: &str) {
        let (Some(from), Ok(by)) = (self.listed, notches.parse::<isize>()) else {
            return;
        };
        let last = self.chosen.open(&self.arenas).len().saturating_sub(ARENAS_SHOWN);
        let to = from.saturating_add_signed(by).min(last);
        if to != from {
            self.listed = Some(to);
            self.show_menu(fio);
        }
    }

    fn pressed(&mut self, fio: &Fio, button: &str) {
        // The list of arenas: it closes on whatever else is pressed.
        let open = self.listed.take();
        let all = self.chosen.open(&self.arenas);
        let last = all.len().saturating_sub(ARENAS_SHOWN);
        match (button, open) {
            ("ArenaPick", None) => {
                let at = all
                    .iter()
                    .position(|&i| i == self.chosen.arena)
                    .unwrap_or(all.len());
                self.listed = Some(at.saturating_sub(2).min(last));
                return self.show_menu(fio);
            }
            ("ArenaPick", _) => return self.show_menu(fio),
            ("ArenaUp", Some(from)) => {
                self.listed = Some(from.saturating_sub(ARENAS_SHOWN - 1));
                return self.show_menu(fio);
            }
            ("ArenaDown", Some(from)) => {
                self.listed = Some((from + ARENAS_SHOWN - 1).min(last));
                return self.show_menu(fio);
            }
            (_, Some(from)) => {
                let n = button
                    .strip_prefix("Arena")
                    .and_then(|n| n.parse::<usize>().ok());
                if let Some(n) = n {
                    self.chosen
                        .set_row("Arena", from + n.max(1) - 1, &self.arenas);
                    self.show_menu(fio);
                    return self.light(fio, "ArenaPickName");
                }
            }
            _ => {}
        }
        match button {
            "Play" | "PlayNow" => return self.go(fio),
            "Resume" => return self.show(fio, MENU, false),
            "Restart" => {
                self.chosen.arena = self.settings.arena;
                return self.begin_match(fio);
            }
            "AddBot" | "RemoveBot" => {
                self.change_bots(fio, button == "AddBot");
                self.show_menu(fio);
                return self.light(fio, "Now");
            }
            "Spectate" => {
                // (There is to be a fight to see.)
                while !self.watching && self.bots_in() < FIGHT {
                    let had = self.bots_in();
                    self.change_bots(fio, true);
                    if self.bots_in() == had {
                        break;
                    }
                }
                self.watch(fio, !self.watching);
                self.show_menu(fio);
                return self.show(fio, MENU, false);
            }
            "Exit" => return self.quit_match(fio),
            "Other" => self.whose = 1 - self.whose,
            "Next" | "NextLocal" | "NextInternet" => (self.whose, self.picking) = (0, false),
            tab if tab.starts_with("Tab") && tab.ends_with("Character") => {
                (self.whose, self.picking) = (0, true);
                if self.phase != Phase::Waiting {
                    // (Of those who play here now, whatever the next match is.)
                    self.chosen.mode = self.settings.mode;
                    self.chosen.side = self.settings.side;
                }
            }
            "Watch" => {
                self.show(fio, MENU, false);
                // (There is to be a fight to see.)
                let empty = !self.watching && self.chosen.bots < FIGHT;
                if empty {
                    self.chosen.bots = FIGHT;
                }
                self.watch(fio, !self.watching);
                if self.phase == Phase::Waiting || empty {
                    self.go(fio);
                }
                return;
            }
            _ => {}
        }
        if let Some(n) = button
            .strip_prefix("Colour")
            .and_then(|n| n.parse::<usize>().ok())
        {
            let look = self.chosen.look(self.whose);
            if let Some(k) = Self::kind(self.chosen.cast(), look) {
                self.chosen.colours[k][self.whose] = n.clamp(1, COLOURS.len()) - 1;
            }
            self.restyle(fio);
            return self.show_menu(fio);
        }
        if let Some(n) = button
            .strip_prefix("Look")
            .and_then(|n| n.parse::<usize>().ok())
        {
            self.chosen.choose_look(self.whose, n.max(1) - 1);
            self.restyle(fio);
            return self.show_menu(fio);
        }
        for end in ["Less", "More"] {
            if let Some(row) = button.strip_suffix(end).filter(|r| OPTIONS.contains(r)) {
                self.light(fio, row);
            }
        }
        let row = button.trim_end_matches(|c: char| c.is_ascii_digit());
        if let Ok(n) = button[row.len()..].parse::<usize>() {
            if self.chosen.set_row(row, n.max(1) - 1, &self.arenas) {
                self.show_menu(fio);
                return self.light(fio, button);
            }
        }
        self.show_menu(fio);
    }

    /// Who the players chose to be in a match that goes on: at once, or, who
    /// is to fly now or no more, from when they are next brought back.
    fn restyle(&mut self, fio: &Fio) {
        if !self.picking || self.phase == Phase::Waiting {
            return;
        }
        let me = self
            .fighters
            .iter()
            .position(|f| !f.bot && f.place() == self.whose);
        let Some(i) = me else { return };
        let was = self.settings.clone();
        let flew = self.is_flyer(i);
        self.settings.looks = self.chosen.looks;
        self.settings.colours = self.chosen.colours;
        if self.is_flyer(i) == flew {
            self.dress(fio, i);
        } else {
            self.settings = was;
        }
    }

    /// What was just changed is green for a while.
    fn light(&self, fio: &Fio, element: &str) {
        let lit = format!("{element},{CHANGED}");
        fio.input(self.screens[MENU], "HighlightElement", &lit);
    }

    /// The menu's slider `row` was dragged to `to`.
    fn slid(&mut self, fio: &Fio, row: &str, to: &str) {
        if let Ok(at) = to.parse::<f32>() {
            self.chosen.set_row(row, at.max(0.0) as usize, &self.arenas);
            self.show_menu(fio);
            self.light(fio, &format!("{row}Value"));
        }
    }

    /// The match the menu says, when all it needs is there: another player,
    /// another arena.
    fn go(&mut self, fio: &Fio) {
        self.show(fio, MENU, false);
        let two = fio.find("player").len() > 1;
        self.going = Some(2);
        // (Who comes and goes over a network is not the menu's to say.)
        if two != self.chosen.two() && !self.apart() {
            if self.watching {
                self.watch(fio, false);
            }
            fio.command("ss");
        }
        if let Some(arena) = self.arenas.get(self.chosen.arena) {
            if self.chosen.arena != self.settings.arena {
                // (What `save` keeps goes along, and begins the match there.)
                let (with, wait) = match arena.own {
                    true => (format!(" with {KIT}"), GOING_OUT),
                    false => (String::new(), GOING),
                };
                fio.command(&format!("map {}{with}", arena.file));
                self.going = Some(wait);
            }
        }
    }

    /// The first player leaves the match to fly about, or comes back into it.
    fn watch(&mut self, fio: &Fio, on: bool) {
        if on == self.watching {
            return;
        }
        if on && fio.find("player").len() > 1 {
            fio.log("Only one who plays alone can watch");
            return;
        }
        let me = self.place_of(fio.object("!player"));
        self.watching = on;
        if on {
            if let Some(i) = me.filter(|&i| self.fighters[i].away.is_some()) {
                self.bring_back(fio, i);
            }
        }
        fio.command(if on { "physics off" } else { "physics on" });
        if on {
            // At a LogicCamera for spectators, where the arena has one.
            fio.command("respawn !player !spectator");
        }
        fio.command("notarget");
        match (me, on) {
            (Some(i), true) => {
                self.leave(fio, i);
                fio.command("take !player all");
            }
            (Some(i), false) => {
                self.fighters[i].out = false;
                if self.phase == Phase::Fighting {
                    self.bring_back(fio, i);
                }
            }
            _ => {}
        }
        if on {
            self.show_whom(fio);
        } else {
            fio.command("spectate off");
        }
        self.show_scores(fio);
        self.show_status(fio);
    }

    // The bots.

    /// `by` more of an item for bot `i`: in its mind, in the book, and in its
    /// inventory.
    fn learns(&mut self, fio: &Fio, i: usize, item: &str, by: i64) {
        let f = &mut self.fighters[i];
        lessons::change(&mut f.mind.knows, item, by);
        self.book.learn(&f.title, &self.arena, item, by);
        // (Else it is given all it knows when it is back.)
        if f.here() && f.bare == 0 {
            let input = if by > 0 { "GiveItem" } else { "TakeItem" };
            fio.input(f.who, input, &format!("{item} {}", by.abs()));
        }
    }

    /// Between two who fought each other: what both learn.
    fn fought(&mut self, fio: &Fio, killer: usize, victim: usize) {
        for (i, won) in [(killer, true), (victim, false)] {
            let f = &self.fighters[i];
            if let Some(place) = self.landmark(f.floor()).filter(|_| f.bot) {
                for (item, by) in lessons::fought(&f.mind.knows, &place, won) {
                    self.learns(fio, i, &item, by);
                }
            }
        }
        if self.fighters[killer].bot {
            // That is settled.
            let settled = format!("{}{}", lessons::AGGRO, self.fighters[victim].title);
            let mind = &mut self.fighters[killer].mind;
            mind.revenge = mind.revenge.filter(|r| r.0 != victim);
            if mind.knows.contains_key(&settled) {
                self.learns(fio, killer, &settled, -1);
            }
        }
        if self.fighters[victim].bot {
            self.hates(fio, victim, killer);
            // (Who did it is told to all.)
            let v = &self.fighters[victim];
            if let Want::Supply(which) = v.wants {
                self.almost(fio, victim, usize::from(which), killer);
            }
        }
    }

    /// `who` has one more coming from bot `i`.
    fn hates(&mut self, fio: &Fio, i: usize, who: usize) {
        let name = &self.fighters[who].title;
        let knows = &self.fighters[i].mind.knows;
        if lessons::count(knows, lessons::AGGRO, name) < MOST_AGGRO {
            let item = format!("{}{name}", lessons::AGGRO);
            if let Some((least, n)) = lessons::lets_off(knows, name) {
                self.learns(fio, i, &least, -n);
            }
            self.learns(fio, i, &item, 1);
        }
    }

    /// Bot `i` was all but at the supply it wanted when `by` took it, or
    /// killed it there: a roll of the dice says whether it wants revenge.
    fn almost(&mut self, fio: &Fio, i: usize, which: usize, by: usize) {
        let f = &self.fighters[i];
        let far = apart(f.at, self.supplies[which].at);
        if far > ALMOST || !self.foes(i, by) {
            return;
        }
        let health = fio.number(f.who, "health").unwrap_or(0.0) as f32;
        let need = match self.supplies[which].kind {
            Kind::Health => 1.0 - (health / 100.0).clamp(0.0, 1.0),
            Kind::Small => 0.1,
            _ => 0.5,
        };
        let chance = mind::takes_it_ill(1.0 - far / ALMOST, need, f.skill.nerve());
        let target = fio_dice::check_target(chance, 20);
        let rolled = 1 + (fio.random() * 20.0) as i64;
        let (name, foe) = (&f.title, &self.fighters[by].title);
        let (says, won) = (fio_dice::SAYS, rolled >= target);
        let end = if won { "SUCCESS" } else { "FAILED" };
        fio.log(&format!(
            "{says} {name} wants revenge on {foe}: {rolled} (need {target}+): {end}"
        ));
        if won {
            self.fighters[i].mind.revenge = Some((by, self.ticks + REVENGE));
            self.hates(fio, i, by);
        }
    }

    /// The nearest place with a name: a supply, or where fighters come back.
    fn landmark(&self, at: [f64; 3]) -> Option<String> {
        let supplies = self.supplies.iter().map(|s| (&s.name, s.at));
        let all = supplies.chain(self.spots.iter().map(|s| (&s.1, s.2.at)));
        let all = all.map(|(name, there)| (apart(there, at), name));
        let near = all.filter(|a| a.0 < NEAR_PLACE && !a.1.is_empty());
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|a| a.1.clone())
    }

    /// What `team` was told under `key`.
    fn told(&self, fio: &Fio, team: usize, key: &str) -> Option<Last> {
        told_at(&fio.property(self.told[team], key)?)
    }

    fn tell_team(&self, fio: &Fio, team: usize, key: &str, [x, y, z]: [f64; 3]) {
        let line = format!("{key}:string={x:.0} {y:.0} {z:.0} {}", self.ticks);
        fio.input(self.told[team], "SetValue", &line);
    }

    /// Where bot `i` thinks `who` is, who has a flag: as it last saw them
    /// itself, or was told by its team.
    fn thinks(&self, fio: &Fio, i: usize, who: usize, key: &str) -> Option<[f64; 3]> {
        let f = &self.fighters[i];
        let own = f.mind.where_was(who, self.ticks, THIEF);
        let told = self.told(fio, f.team, key);
        let told = told.filter(|t| self.ticks.saturating_sub(t.tick) <= THIEF);
        let newest = own.into_iter().chain(told).max_by_key(|l| l.tick);
        newest.map(|l| l.at)
    }

    /// What its team has for bot `i` to do, and on what floor. Who has a flag
    /// all are told; where they are, or where it lies, somebody has to see.
    fn task(&self, fio: &Fio, i: usize) -> (Task, [f64; 3]) {
        let f = &self.fighters[i];
        if !self.flags_on() {
            return (Task::None, f.floor());
        }
        let (own, theirs) = (&self.flags[f.team], &self.flags[1 - f.team]);
        let floor = |at| lower(at, FLAG_UP);
        // With nothing to go by: where a thief has to go, or some place else;
        // half of a side here and half there, and both sides alike (they
        // are at every other place).
        let search = |home: [f64; 3]| {
            let turn = (self.ticks / (15 * TICKS as u32)) as usize + i / 2;
            match f.mind.goes.filter(|_| turn % 2 == 1) {
                Some((spot, _)) => lower(self.spots[spot].2.at, PLAYER_UP),
                None => floor(home),
            }
        };
        // A guard goes about near its flag: there, then to some supply not
        // far from it, and back.
        let watch = |home: [f64; 3]| {
            let turn = f.round.0 as usize + i / 2;
            let all = self.spots.iter().map(|s| lower(s.2.at, PLAYER_UP));
            let near = all.filter(|at| turn % 2 == 1 && apart(*at, floor(home)) < WATCHED);
            let many = near.clone().count().max(1);
            near.clone().nth(turn / 2 % many).unwrap_or(floor(home))
        };
        let lies = |at, key: &str| {
            let told = self.told(fio, f.team, key);
            told.is_some_and(|t| apart(t.at, floor(at)) < THERE)
        };
        let thief = |who| {
            let at = self.thinks(fio, i, who, "thief");
            at.unwrap_or_else(|| search(theirs.home))
        };
        let take = || match theirs.at {
            // A friend has it: along with them, or home, where they come.
            At::With(who) => {
                let at = self.thinks(fio, i, who, "friend");
                (Task::Guard, at.unwrap_or(floor(own.home)))
            }
            At::Down(at, _) if lies(at, "theirs") => (Task::Take, floor(at)),
            // (All are told when a flag is home again.)
            At::Home => (Task::Take, floor(theirs.home)),
            At::Down(..) => (Task::Take, search(theirs.home)),
        };
        match own.at {
            // (Home with it while their own is gone, it goes about there.)
            _ if theirs.at == At::With(i) && own.at != At::Home => (Task::Carry, watch(own.home)),
            _ if theirs.at == At::With(i) => (Task::Carry, floor(own.home)),
            At::Down(at, _) if lies(at, "own") => (Task::Recover, floor(at)),
            At::Down(..) if f.guard => (Task::Chase, search(theirs.home)),
            At::With(who) if theirs.carrier().is_some() => (Task::Break, thief(who)),
            At::With(who) if f.guard => (Task::Chase, thief(who)),
            At::Home if f.guard => (Task::Guard, watch(own.home)),
            _ => take(),
        }
    }

    /// Guard `i`, or who waits at home with the others' flag, does not stand
    /// about: a look round where it is, and on to the next place of its round.
    fn goes_round(&mut self, fio: &Fio, i: usize) {
        let f = &self.fighters[i];
        let (now, (place, until)) = (self.ticks, f.round);
        let (task, at) = self.task(fio, i);
        if !f.guard && task != Task::Carry {
            return;
        }
        let there = matches!(task, Task::Guard | Task::Carry) && apart(at, f.floor()) < POST;
        self.fighters[i].round = match () {
            _ if now >= until => (place.wrapping_add(1), now + ROUND),
            _ if there => (place, until.min(now + LOOKS)),
            _ => (place, until),
        };
    }

    /// What the bots see and hear now: with no wall between, and to be seen
    /// it has to be before them, and the nearer the darker it is where it
    /// stands. `near` has who is about.
    fn sense(&mut self, fio: &Fio, bots: &[usize], here: &[usize]) {
        let who = |list: &[usize]| -> Vec<Object> {
            list.iter().map(|&i| self.fighters[i].who).collect()
        };
        let (eyes, all) = (who(bots), who(here));
        let most = here.len() as u32;
        fio.sees(&eyes, &all, SIGHT, most, &mut self.near);
        let shoots = |i: &usize| {
            let f = &self.fighters[*i];
            f.bot && fio.property(f.who, "is_shooting").as_deref() == Some("true")
        };
        let shoots: Vec<bool> = here.iter().map(shoots).collect();
        let faces = |i: &usize| {
            let angle = fio.number(self.fighters[*i].who, "angle").unwrap_or(0.0);
            angle.to_radians().sin_cos()
        };
        let faces: Vec<(f64, f64)> = bots.iter().map(faces).collect();
        let from: Vec<[f64; 3]> = bots.iter().map(|&i| self.fighters[i].at).collect();
        let now = self.ticks;
        let sees = |n: usize, at: [f64; 3], far: f32| {
            let from = from[n];
            let (dx, dz) = (at[0] - from[0], at[2] - from[2]);
            let (sin, cos) = faces[n];
            dx * sin + dz * cos >= VIEW * f64::from(far)
        };
        // How far each is to be seen, asked when it matters.
        let mut shows: Vec<Option<f32>> = vec![None; here.len()];
        let mut shows = |to: usize| {
            *shows[to].get_or_insert_with(|| {
                let light = fio.value(all[to], "light");
                let light = light.and_then(|l| l.trim().parse().ok()).unwrap_or(1.0);
                (SIGHT * fio_mind::seen_in(light)) as f32
            })
        };
        let near = std::mem::take(&mut self.near);
        let mut noticed = Vec::new();
        for s in &near {
            let (n, o) = (s.from as usize, here[s.to as usize]);
            let i = bots[n];
            let turned = here.iter().position(|h| *h == i).is_some_and(|h| shoots[h]);
            // (Who is fighting back has turned to them.)
            let mind = &self.fighters[i].mind;
            let watched = mind.where_was(o, now, mind::KEEPS).is_some();
            let heard = s.distance < STEPS || shoots[s.to as usize];
            let faces = watched || turned || sees(n, self.fighters[o].at, s.distance);
            if heard || (faces && s.distance <= shows(s.to as usize)) {
                noticed.push((i, o, self.fighters[o].floor()));
            }
        }
        self.near = near;
        for &(i, o, at) in &noticed {
            self.fighters[i].mind.notice(o, at, now);
        }
        // What lies in sight: there, or gone.
        let lie: Vec<Object> = self.supplies.iter().map(|s| s.who).collect();
        let mut found = Vec::new();
        fio.sees(&eyes, &lie, NOTICES, 8, &mut found);
        // (Fio's sight ends at the box round a ramp or a rail, and one that
        // stood in it waited for what was gone.)
        for (n, &i) in bots.iter().enumerate() {
            let Want::Supply(which) = self.fighters[i].wants else {
                continue;
            };
            let Some(s) = self.supplies.get(usize::from(which)) else {
                continue;
            };
            let distance = apart(self.fighters[i].at, s.at);
            if distance < AT_IT {
                found.push(Near {
                    from: n as u32,
                    to: u32::from(which),
                    distance,
                });
            }
        }
        for s in &found {
            let (n, which) = (s.from as usize, s.to as usize);
            let (at, i) = (self.supplies[which].at, bots[n]);
            if s.distance > THERE && !sees(n, at, s.distance) {
                continue;
            }
            let lies = &self.supplies[which];
            let gone = fio.property(lies.who, "collect_collected").as_deref() == Some("true");
            let (name, wait, due) = (lies.name.clone(), lies.wait, lies.due);
            let counts = gone
                && wait != NEVER
                && fio
                    .property(lies.who, "respawn_timer")
                    .is_none_or(|on| on != "false");
            let mind = &mut self.fighters[i].mind;
            if mind.sees_supply(which, &name, gone, wait, now) {
                self.learns(fio, i, &format!("{}{name}", lessons::KNOWS), 1);
            }
            if counts {
                // It says itself when it is back, to whoever looks. (Nobody
                // stands and waits for health: that is no place to be hurt.)
                let early = match self.supplies[which].kind {
                    Kind::Health | Kind::Small => 0,
                    _ => EARLY,
                };
                self.fighters[i].mind.back[which] = due.saturating_sub(early);
            }
        }
        if self.flags_on() {
            self.sense_flags(fio, bots, &eyes, &noticed);
        }
        let near = |a, b| apart(a, b) < THERE;
        for &i in bots {
            let foes: Vec<bool> = (0..self.fighters.len()).map(|o| self.foes(i, o)).collect();
            let luck = fio.random() as f32;
            let f = &mut self.fighters[i];
            let (at, mind) = (f.floor(), &mut f.mind);
            mind.luck = luck;
            mind.revenge = mind.revenge.filter(|r| now < r.1);
            let views = |(o, l): (usize, &Option<Last>)| {
                foes[o] && l.is_some_and(|l| l.tick + mind::KEEPS / 2 >= now)
            };
            let views = mind.last.iter().enumerate().any(views);
            mind.view = views.then(|| mind.view.unwrap_or(now));
            mind.forget_near(at, now, near);
            // A place it has been to, on whatever errand.
            for (spot, s) in self.spots.iter().enumerate() {
                if near(lower(s.2.at, PLAYER_UP), at) {
                    mind.been[spot] = now.max(1);
                }
            }
            let spots = &self.spots;
            let there = |s: usize| near(lower(spots[s].2.at, PLAYER_UP), at);
            mind.explore(now, there, f64::from(luck));
        }
    }

    /// Who sees a thief, or a flag that lies about, tells their team.
    fn sense_flags(
        &mut self,
        fio: &Fio,
        bots: &[usize],
        eyes: &[Object],
        noticed: &[(usize, usize, [f64; 3])],
    ) {
        for &(i, o, at) in noticed {
            let team = self.fighters[i].team;
            for (flag, key) in [(team, "thief"), (1 - team, "friend")] {
                if self.flags[flag].at == At::With(o) {
                    self.tell_team(fio, team, key, at);
                }
            }
        }
        for flag in 0..2 {
            // (Who has one knows where they are themselves.)
            if let At::With(i) = self.flags[flag].at {
                self.tell_team(fio, 1 - flag, "friend", self.fighters[i].floor());
            }
        }
        let mut found = Vec::new();
        fio.sees(eyes, &self.flag_props, SIGHT, 2, &mut found);
        for s in &found {
            let (team, flag) = (self.fighters[bots[s.from as usize]].team, s.to as usize);
            if let At::Down(at, _) = self.flags[flag].at {
                let key = if flag == team { "own" } else { "theirs" };
                self.tell_team(fio, team, key, lower(at, FLAG_UP));
            }
        }
    }

    /// The foes of `i` who are there, and their names.
    fn foes_of(&self, i: usize) -> impl Iterator<Item = (usize, &str)> {
        let all = self.fighters.iter().enumerate();
        let foes = all.filter(move |(o, f)| f.here() && self.foes(i, *o));
        foes.map(|(o, f)| (o, f.title.as_str()))
    }

    /// Tell the helper how things are for each bot; what it answers comes to
    /// `helped` in the next tick.
    fn ask(&mut self, fio: &Fio) {
        let here: Vec<usize> = (0..self.fighters.len())
            .filter(|&i| self.fighters[i].here())
            .collect();
        let bots: Vec<usize> = here
            .iter()
            .copied()
            .filter(|&i| self.fighters[i].bot)
            .collect();
        self.sense(fio, &bots, &here);
        for &i in &bots {
            self.goes_round(fio, i);
        }
        let mut cases = Vec::new();
        for &i in &bots {
            let f = &self.fighters[i];
            let sees = |o: &usize| {
                let last = f.mind.where_was(*o, self.ticks, mind::KEEPS / 2)?;
                Some((*o, last, apart(last.at, f.floor())))
            };
            let seen: Vec<(usize, Last, f32)> = here.iter().filter_map(sees).collect();
            let foes = || seen.iter().filter(|s| self.foes(i, s.0));
            let count = foes().count();
            let ill = |o: usize| f.mind.grudge(o, &self.fighters[o].title);
            // The nearest, or one not much farther whom it has it in for.
            let nearest = foes().min_by(|a, b| {
                let of = |s: &(usize, Last, f32)| s.2 * (1.0 - 0.4 * ill(s.0));
                of(a).total_cmp(&of(b))
            });
            // Fio's allies leave alone who does not fight, though that be a
            // thief with their flag: this one they are told of.
            let target = nearest.map(|s| &self.fighters[s.0]);
            let target = target.filter(|t| t.bot && self.settings.teams());
            fio.set_property(f.who, "target_name", target.map_or("", |t| &t.id));
            let trail = match nearest {
                Some(_) => None,
                None => f.mind.quarry(self.foes_of(i), self.ticks),
            };
            let whom = nearest.map(|s| s.0).or(trail.map(|t| t.0));
            let (task, to) = self.task(fio, i);
            let bot = Bot {
                who: i as u8,
                arms: f.arms,
                at: at32(f.at),
                health: fio.number(f.who, "health").unwrap_or(0.0) as f32,
                ammo: fio.number(f.who, "ammo").unwrap_or(0.0) as f32,
                rockets: f.rockets(fio),
                enemy: nearest.map_or(f32::MAX, |s| s.2),
                trail: trail.map_or(f32::MAX, |t| apart(t.1.at, f.floor())),
                grudge: whom.map_or(0.0, ill),
                aim: f.mind.aim(f.skill),
                foes: count as u8,
                mates: (seen.len() - count) as u8,
                nerve: f.skill.nerve(),
                guard: f.guard,
                flies: f.flies,
                spit: lessons::spit_hits(&f.mind.knows, nearest.map_or(f32::MAX, |s| s.2)),
                hasty: f.haste > 0,
                raging: f.rage > 0,
                foe_raging: nearest.is_some_and(|s| self.fighters[s.0].rage > 0),
                foe_hasty: nearest.is_some_and(|s| self.fighters[s.0].haste > 0),
                task,
                task_far: apart(f.floor(), to),
                wants: f.wants,
            };
            let supplies = self.supplies.iter().enumerate();
            let supplies = supplies.filter(|(w, s)| f.mind.thinks_there(*w, &s.name, self.ticks));
            let supply = |(which, s): (usize, &Lies)| Supply {
                which: which as u8,
                kind: s.kind,
                at: at32(s.at),
                heat: self.warm.get(which).copied().unwrap_or_default(),
            };
            let busy = self.busy.iter().enumerate();
            let busy = busy.map(|(n, (at, heat))| Busy {
                at: at32(*at),
                heat: *heat,
                chance: f.mind.chances.get(n).copied().unwrap_or(0.5),
            });
            cases.push(Case {
                bot,
                supplies: supplies.map(supply).collect(),
                busy: busy.collect(),
                seen: seen.iter().map(|s| at32(s.1.at)).collect(),
            });
        }
        fio.give(0, &brain::job(&self.rules, &cases));
    }

    /// Fio counts who walks where over the navigation, bots and players
    /// alike: what is known of that by now.
    fn learn(&mut self, fio: &Fio) {
        let number = |who, key: &str| fio.value(who, key)?.trim().parse::<f32>().ok();
        // (A bot is told of the ways of its own kind: in the air, or on foot.)
        let Some(asks) = self.fighters.iter().find(|f| f.bot && !f.out) else {
            return;
        };
        let asks = asks.who;
        let place = |n: usize| {
            let at = fio.value(asks, &format!("busiest:{n}"))?;
            let at: Vec<f64> = at.split(' ').map_while(|v| v.parse().ok()).collect();
            let heat = number(asks, &format!("heat:{n}"))?;
            Some((<[f64; 3]>::try_from(at).ok()?, heat))
        };
        self.busy = (1..=brain::MOST_BUSY).map_while(place).collect();
        let warm = self.supplies.iter();
        self.warm = warm
            .map(|s| number(s.who, "heat").unwrap_or_default())
            .collect();
    }

    /// What bot `i` makes of the busy places by how it fared there, and of
    /// what wires gave it.
    fn weighs(&mut self, fio: &Fio, i: usize) {
        let f = &self.fighters[i];
        if !f.bot || f.out {
            return;
        }
        let mut dice = fio_dice::Random::new((fio.random() * 1e15) as u64);
        let mut unit = || dice.unit();
        let chance = |busy: &([f64; 3], f32)| {
            let place = self.landmark(busy.0);
            let of = |what| {
                let place = place.as_deref();
                place.map_or(0, |p| lessons::count(&f.mind.knows, what, p))
            };
            lessons::draw(of(lessons::WON), of(lessons::LOST), &mut unit)
        };
        let chances = self.busy.iter().map(chance).collect();
        let f = &mut self.fighters[i];
        f.mind.chances = chances;
        // What a wire taught it, or made it forget, counts for now.
        if f.here() && f.bare == 0 {
            let has = fio.property(f.who, "inventory").unwrap_or_default();
            let mut has = lessons::carried(&has);
            // (And a weapon that a wire gave it, or took.)
            let got = |gun, arm| {
                if has.get(gun).is_some_and(|n| *n > 0) {
                    arm
                } else {
                    0
                }
            };
            f.arms = got("gun2", brain::SHOTGUN) | got("gun3", brain::ROCKETS);
            has.retain(|k, n| {
                *n > 0 && !matches!(&**k, "gun1" | "gun2" | "gun3" | "ammo" | "rockets")
            });
            f.mind.knows = has;
        }
    }

    /// What is learned every [`LEARN`] ticks, a little in each of the first:
    /// how busy it is where, then what each bot makes of it, then what Fio is
    /// to remember. All in one tick is more than Fio lets a game do, once they
    /// know a few arenas.
    fn step_learning(&mut self, fio: &Fio) {
        match (self.ticks % LEARN) as usize {
            0 => {
                self.learn(fio);
                self.writes = true;
            }
            n if n <= self.fighters.len() => self.weighs(fio, n - 1),
            _ if self.writes => {
                if let Some(book) = self.book.write(&self.arena, lessons::LONGEST) {
                    self.writes = false;
                    fio.remember(&book);
                }
            }
            _ => {}
        }
    }

    /// Have bot `i` do as it wants. A monster goes for an enemy before it
    /// goes where it is told, so one that is not to stop is `non_hostile`
    /// for as long. `walk_to` is what the console's `walkto` sets: by the
    /// map's navigation, to a place, or after an object.
    fn order(&mut self, fio: &Fio, i: usize, wants: Want) {
        self.fighters[i].wants = wants;
        // Where its middle is when it stands there.
        let up = self.fighters[i].up();
        let spot = |[x, y, z]: [f64; 3]| format!("{x} {} {z}", y + up);
        let (task, at) = self.task(fio, i);
        let mind = &self.fighters[i].mind;
        let (to, runs) = match wants {
            // (To its place: it stops short of a thing.)
            Want::Supply(which) => {
                let supply = self.supplies.get(usize::from(which));
                // (While it waits for Haste it defends itself.)
                let waits = supply.is_some_and(|s| s.due > self.ticks);
                let runs = !waits || mind.view.is_none();
                (supply.map(|s| spot(lower(s.at, SUPPLY_UP))), runs)
            }
            Want::Task => (
                (task != Task::None).then(|| spot(at)),
                matches!(task, Task::Carry | Task::Take | Task::Recover),
            ),
            // (The AI has it stop for whomever it sees or hears.)
            Want::Prowl(which) => (self.busy.get(usize::from(which)).map(|b| spot(b.0)), false),
            Want::Fight => {
                let trail = mind.quarry(self.foes_of(i), self.ticks);
                let looks = mind.goes.map(|g| {
                    let place = lower(self.spots[g.0].2.at, PLAYER_UP);
                    self.aloft(fio, self.fighters[i].flies, place, g.0 + g.1 as usize)
                });
                (trail.map(|t| t.1.at).or(looks).map(spot), false)
            }
        };
        let bot = self.fighters[i].who;
        let yes = |is| if is { "true" } else { "false" };
        // (Fio's monsters see all round them. A bot has a foe only once it
        // has seen or heard one: until then it fights nobody.)
        let calm = self.fighters[i].mind.view.is_none();
        fio.set_property(bot, "non_hostile", yes(runs || calm));
        // Its own senses, for as long as it is not on an errand of ours.
        fio.set_property(bot, "can_hear", yes(!runs));
        fio.set_property(bot, "seeks_pickups", yes(!runs));
        fio.set_property(bot, "walk_to", &to.unwrap_or_default());
        // With the flag it keeps to the route; else that is only to come
        // back to.
        let strays = match task {
            Task::Carry => 0,
            _ => mind.strays(&self.arena),
        };
        fio.set_property(bot, "strays", &strays.to_string());
        // Not always the same way to a flag, home with one or back into the
        // fight. What it needs it fetches the shortest way; and that is how
        // it brings the flag home once it is hurt and somebody is after it.
        let hurt = || fio.number(bot, "health").unwrap_or(0.0) < HURT;
        let hurries = match wants {
            Want::Supply(_) => true,
            _ => task == Task::Carry && !calm && hurt(),
        };
        let detours = if hurries { 0 } else { DETOURS };
        fio.set_property(bot, "detours", &detours.to_string());
        if self.fighters[i].flies {
            let off = self.keeps_off(fio, i);
            let f = &self.fighters[i];
            fio.set_property(f.who, "keeps_off", &off.to_string());
            // The better it is, the better it aims ahead of who moves.
            let leads = (f.mind.aim(f.skill) * 100.0).round();
            fio.set_property(f.who, "leads", &leads.to_string());
        }
    }

    /// Bot `i` has shot or bitten: a flyer with only its mouth watches where
    /// its spit goes.
    fn spits(&mut self, i: usize) {
        let f = &self.fighters[i];
        if !f.flies || std::mem::take(&mut self.fighters[i].mind.bit) {
            return;
        }
        let f = &self.fighters[i];
        let foe = f.mind.quarry(self.foes_of(i), self.ticks);
        if let Some((_, last)) = foe.filter(|_| f.arms == 0 && f.mind.view.is_some()) {
            let far = apart(last.at, f.floor());
            // (It should be there by then, and a little more.)
            let due = self.ticks + (far / SPIT_FLIES * TICKS as f32 * 1.6) as u32 + 20;
            self.fighters[i].mind.balls.push((due, lessons::range(far)));
        }
    }

    /// How far flyer `i` stays from its enemy while it spits: what it learned
    /// by practice. For some seconds it fights one way; how that went it
    /// remembers, and then takes the one that looks best to it. (With another
    /// weapon it does as those on foot do.)
    fn keeps_off(&mut self, fio: &Fio, i: usize) -> u32 {
        let now = self.ticks;
        let mind = &mut self.fighters[i].mind;
        let spat = &mut mind.spat;
        mind.balls.retain(|(due, range)| {
            let flies = now < *due;
            spat[*range][1] += u32::from(!flies);
            flies
        });
        let f = &self.fighters[i];
        let foe = f.mind.quarry(self.foes_of(i), self.ticks);
        let foe = foe.filter(|_| f.arms == 0 && f.mind.view.is_some());
        let flyer = foe.map(|(who, _)| self.fighters[who].flies);
        if let Some(b) = f.mind.bout {
            let long = self.ticks.saturating_sub(b.since) >= BOUT;
            if flyer == Some(b.flyer) && !long {
                return lessons::WAYS[b.way].1;
            }
            // (Who hit nobody all the while did not do well.)
            if long || b.dealt + b.taken > 0.0 {
                let two = [lessons::WELL, lessons::BADLY];
                let way = lessons::way(b.way, b.flyer);
                let learned = lessons::went(two, &f.mind.knows, &way, b.dealt > b.taken);
                for (item, by) in learned {
                    self.learns(fio, i, &item, by);
                }
            }
            self.fighters[i].mind.bout = None;
            for range in 0..lessons::RANGES.len() {
                let mind = &mut self.fighters[i].mind;
                let n = std::mem::take(&mut mind.spat[range]);
                for (item, by) in lessons::spat(&mind.knows, range, n) {
                    self.learns(fio, i, &item, by);
                }
            }
        }
        let Some(flyer) = flyer else {
            return 0;
        };
        let mut dice = fio_dice::Random::new((fio.random() * 1e15) as u64);
        let mind = &mut self.fighters[i].mind;
        let way = lessons::best_way(&mind.knows, flyer, &mut || dice.unit());
        let since = self.ticks;
        mind.bout = Some(Bout {
            way,
            flyer,
            since,
            ..Bout::default()
        });
        lessons::WAYS[way].1
    }

    /// Who flies looks round from the floor at `place`, or from higher up, if
    /// there is room: by `turn`.
    fn aloft(&self, fio: &Fio, flies: bool, place: [f64; 3], turn: usize) -> [f64; 3] {
        let up = ALOFT * (turn % 3) as f64;
        if !flies || up == 0.0 {
            return place;
        }
        let roof = lower(place, -up - 2.0 * FLYER_UP);
        match fio.ray(lower(place, -FLAG_UP), roof, Object::NONE) {
            Some(_) => place,
            None => lower(place, -up),
        }
    }

    fn fight(&mut self, fio: &Fio) {
        let whos: Vec<Object> = self.fighters.iter().map(|f| f.who).collect();
        fio.positions(&whos, &mut self.places);
        for (f, at) in self.fighters.iter_mut().zip(&self.places) {
            // (Where the dead lie is where they fell; what is asked of the
            // console is only done after the tick.)
            if let Some(at) = at.filter(|_| f.here() && self.ticks > 1) {
                f.at = at;
            }
            f.bare = f.bare.saturating_sub(1);
            if f.here() && f.bare == 1 {
                f.bare = 0;
                if f.flies {
                    // (The map gave it a pistol: a flyer has its mouth.)
                    fio.input(f.who, "TakeItem", "gun1 1");
                }
                for (item, n) in &f.mind.knows {
                    fio.input(f.who, "GiveItem", &format!("{item} {n}"));
                }
            }
        }
        if self.ticks % MINUTE == 0 {
            let knowledge = format!("{}{}", lessons::KNOWLEDGE, self.arena);
            for i in 0..self.fighters.len() {
                if self.fighters[i].bot && !self.fighters[i].out {
                    self.learns(fio, i, lessons::EXPERIENCE, 1);
                    self.learns(fio, i, &knowledge, 1);
                }
            }
        }
        let mut waits = false;
        for i in 0..self.fighters.len() {
            let f = &mut self.fighters[i];
            f.safe = f.safe.saturating_sub(1);
            if f.out {
                continue;
            }
            match &mut f.away {
                Some(0) => {
                    self.bring_back(fio, i);
                    waits = true;
                }
                Some(left) => {
                    *left -= 1;
                    waits |= !f.bot && *left % TICKS as u32 == 0;
                }
                None => {}
            }
        }
        if waits {
            self.show_status(fio);
        }
        self.step_haste(fio);
        self.step_rage(fio);
        if self.flags_on() {
            self.step_flags(fio);
        }
        if self.phase == Phase::Fighting {
            self.step_learning(fio);
        }
        if self.phase == Phase::Fighting && self.ticks % THINK == 0 {
            self.ask(fio);
        }
    }
}

// A saved game. The world, the GUIs and Fio's own part of the monsters are in
// it without this; here is what only the match knows, as lines of text. The
// same goes along to the next arena, which takes no more of it than the
// settings.

impl Multiplayer {
    fn kept(&self) -> String {
        let phase = self.phase as u8;
        let mut text = format!("world\t{}\n", self.world);
        for (of, settings) in [("now", &self.settings), ("chosen", &self.chosen)] {
            for line in settings.kept().lines() {
                text += &format!("{of}\t{line}\n");
            }
        }
        // (By its name: the next time there may be other maps.)
        if let Some(arena) = self.arenas.get(self.chosen.arena) {
            text += &format!("arena\t{}\n", arena.file);
        }
        for [x, y, z] in &self.found {
            text += &format!("place\t{x}\t{y}\t{z}\n");
        }
        for Beside {
            at: [x, y, z],
            team,
            aloft,
        } in &self.beside
        {
            let team = team.map_or(-1, |t| t as i32);
            text += &format!("beside\t{x}\t{y}\t{z}\t{team}\t{}\n", u8::from(*aloft));
        }
        let (watching, going) = (u8::from(self.watching), self.going.map_or(-1, i64::from));
        if let Some(track) = self.track {
            text += &format!("track\t{track}\n");
        }
        text += &format!("match\t{phase}\t{}\t{watching}\t{going}\n", self.ticks);
        if self.menu {
            text += "menu\t1\n";
        }
        for Flag {
            home: [x, y, z],
            at,
        } in &self.flags
        {
            let (state, [a, b, c], n) = match *at {
                At::Home => (0, [0.0; 3], 0),
                At::With(who) => (1, [0.0; 3], who as u32),
                At::Down(at, left) => (2, at, left),
            };
            text += &format!("flag\t{x}\t{y}\t{z}\t{state}\t{a}\t{b}\t{c}\t{n}\n");
        }
        for ([x, y, z], heat) in &self.busy {
            text += &format!("busy\t{x}\t{y}\t{z}\t{heat}\n");
        }
        for heat in &self.warm {
            text += &format!("warm\t{heat}\n");
        }
        for f in &self.fighters {
            let away = f.away.map_or(-1, i64::from);
            let [bot, out, guard] = [f.bot, f.out, f.guard].map(u8::from);
            let arms = f.arms;
            let [x, y, z] = f.at;
            text += &format!(
                "fighter\t{}\t{bot}\t{}\t{}\t{}\t",
                f.id, f.team, f.frags, f.deaths
            );
            text += &format!(
                "{}\t{out}\t{away}\t{}\t{arms}\t{guard}\t",
                f.captures, f.safe
            );
            text += &format!("{}\t{}\t{x}\t{y}\t{z}\t", f.wants.byte(), f.skill.word());
            text += &format!("{}\t{}\n", f.tint, f.title);
            text += &f.mind.kept();
            if f.late {
                text += "late\t1\n";
            }
            if f.bare > 0 {
                text += &format!("bare\t{}\n", f.bare);
            }
            if f.guard {
                text += &format!("round\t{}\t{}\n", f.round.0, f.round.1);
            }
            if f.haste > 0 {
                text += &format!("haste\t{}\n", f.haste);
            }
            if f.rage > 0 {
                text += &format!("rage\t{}\t{}\n", f.rage, f.screams);
            }
        }
        for (n, s) in self.supplies.iter().enumerate().filter(|s| s.1.due > 0) {
            text += &format!("due\t{n}\t{}\n", s.due);
        }
        text
    }

    /// Whether it is this world's.
    fn give_back(&mut self, fio: &Fio, text: &str) -> Option<bool> {
        let mut flags = 0;
        let here = self.settings.arena;
        for line in text.lines() {
            let (what, rest) = line.split_once('\t')?;
            let mut words = rest.split('\t');
            macro_rules! next {
                () => {
                    words.next()?.parse().ok()?
                };
            }
            match what {
                "world" if rest != self.world => return Some(false),
                "world" => {}
                // (Which arena this is, is known.)
                "now" => self.settings.give_back(rest)?,
                "chosen" => self.chosen.give_back(rest)?,
                "arena" => {
                    let place = self.arenas.iter().position(|a| a.file == rest);
                    self.chosen.arena = place.unwrap_or(here);
                }
                "place" => self.add_place([next!(), next!(), next!()]),
                "beside" => {
                    let at = [next!(), next!(), next!()];
                    let (team, aloft): (i32, u8) = (next!(), next!());
                    self.beside.push(Beside {
                        at,
                        team: usize::try_from(team).ok(),
                        aloft: aloft != 0,
                    });
                }
                "match" => {
                    self.phase = match next!() {
                        0 => Phase::Waiting,
                        1 => Phase::Fighting,
                        3 => Phase::Counting,
                        _ => Phase::Over,
                    };
                    self.ticks = next!();
                    let watching: u8 = next!();
                    let going: i64 = next!();
                    (self.watching, self.going) = (watching != 0, u32::try_from(going).ok());
                }
                "menu" => self.menu = rest == "1",
                "flag" => {
                    let home = [next!(), next!(), next!()];
                    let state: u8 = next!();
                    let (at, n): ([f64; 3], u32) = ([next!(), next!(), next!()], next!());
                    let at = match state {
                        0 => At::Home,
                        1 => At::With(n as usize),
                        _ => At::Down(at, n),
                    };
                    *self.flags.get_mut(flags)? = Flag { home, at };
                    flags += 1;
                }
                "busy" => {
                    let at = [next!(), next!(), next!()];
                    self.busy.push((at, next!()));
                }
                "warm" => self.warm.push(next!()),
                "track" => self.track = Some(words.next()?.parse::<usize>().ok()? % TRACKS.len()),
                "fighter" => {
                    let id = words.next()?;
                    let yes = |n: u8| n != 0;
                    let mut f = Fighter {
                        who: fio.object(id),
                        id: id.into(),
                        ..Fighter::default()
                    };
                    f.bot = yes(next!());
                    f.team = usize::min(next!(), 1);
                    (f.frags, f.deaths, f.captures) = (next!(), next!(), next!());
                    f.out = yes(next!());
                    let away: i64 = next!();
                    f.away = u32::try_from(away).ok();
                    f.safe = next!();
                    f.arms = next!();
                    f.guard = yes(next!());
                    f.wants = Want::of(next!());
                    f.skill = Skill::of(words.next()?)?;
                    f.at = [next!(), next!(), next!()];
                    f.tint = words.next()?.into();
                    f.title = words.next()?.into();
                    let is = fio.property(f.who, "monster_type");
                    f.flies = f.bot && is.as_deref() == Some("flying");
                    self.fighters.push(f);
                }
                "late" => self.fighters.last_mut()?.late = rest == "1",
                "bare" => self.fighters.last_mut()?.bare = next!(),
                "round" => self.fighters.last_mut()?.round = (next!(), next!()),
                "haste" => self.fighters.last_mut()?.haste = next!(),
                "rage" => {
                    let f = self.fighters.last_mut()?;
                    (f.rage, f.screams) = (next!(), next!());
                    f.screams %= SCREAMS.len();
                }
                "due" => {
                    let n: usize = next!();
                    self.supplies.get_mut(n)?.due = next!();
                }
                _ => self.fighters.last_mut()?.mind.give_back(what, rest)?,
            }
        }
        self.settings.arena = here;
        let (all, spots, supplies) = (self.fighters.len(), self.spots.len(), self.supplies.len());
        let sound = |f: &Fighter| f.mind.fits(all, supplies, spots);
        if !self.fighters.iter().all(sound) {
            return None;
        }
        let carried = self.flags.iter().filter_map(Flag::carrier);
        (carried.max().is_none_or(|who| who < self.fighters.len())).then_some(true)
    }

    /// The settings of a match begun in another arena.
    fn come_from(&mut self, text: &str) -> Option<()> {
        let here = self.settings.arena;
        let mut watching = false;
        for line in text.lines() {
            let (what, rest) = line.split_once('\t')?;
            match what {
                "chosen" => self.chosen.give_back(rest)?,
                "match" => watching = rest.split('\t').nth(2)? == "1",
                _ => {}
            }
        }
        self.chosen.arena = here;
        self.watching = watching;
        Some(())
    }
}

impl Multiplayer {
    /// The rest of a start, once [`Multiplayer::begin`] has looked round.
    fn go_in(&mut self, fio: &Fio) {
        self.begin_world(fio);
        self.join(fio);
        self.line_up_none(fio);
        if self.settings.menu {
            self.show_menu(fio);
            self.show_status(fio);
            self.show(fio, MENU, true);
        } else {
            self.begin_match(fio);
        }
    }
}

impl Game for Multiplayer {
    fn start(&mut self, fio: &Fio) {
        self.begin(fio);
        self.go_in(fio);
    }

    fn tick(&mut self, fio: &Fio, _dt: f64) {
        self.ticks += 1;
        self.storms.tick(fio, self.ticks);
        self.step_calls(fio);
        if let Some(left) = &mut self.going {
            *left -= 1;
            if *left == 0 {
                // (Still here: there is no way to that arena. Fio says why.)
                self.chosen.arena = self.settings.arena;
                self.begin_match(fio);
                return;
            }
        }
        if self.ticks % TICKS as u32 == 0 {
            self.join(fio);
            self.put_away(fio);
            if self.phase != Phase::Waiting {
                self.show_clock(fio);
            }
        }
        match self.phase {
            Phase::Over if self.left() == Some(0) => {
                self.chosen.arena = self.settings.arena;
                self.begin_match(fio);
            }
            Phase::Fighting if self.left() == Some(0) => {
                self.sound(fio, BUZZER, BUZZER_LASTS);
                self.end_match(fio);
            }
            Phase::Counting if self.ticks >= ticks(self.settings.countdown) => self.let_go(fio),
            Phase::Counting => {
                self.count(fio, ticks(self.settings.countdown));
                self.show_status(fio);
            }
            Phase::Fighting => {
                self.tell_time();
                if self.settings.time_limit != 0 {
                    self.count(fio, ticks(f64::from(self.settings.time_limit)));
                }
                self.cry(fio);
                self.fight(fio);
            }
            _ => {}
        }
    }

    fn help(&mut self, job: &[u8]) -> Vec<u8> {
        brain::think(job)
    }

    fn helped(&mut self, fio: &Fio, _helper: u32, answer: &[u8]) {
        for (i, wants) in brain::answer(answer) {
            if self.phase == Phase::Fighting && self.fighters.get(i).is_some_and(Fighter::here) {
                self.order(fio, i, wants);
            }
        }
    }

    fn output(&mut self, fio: &Fio, source: Object, output: &str, value: &str, activator: Object) {
        let by = |id: &str| match id {
            "" => None,
            id => self.place_of(fio.object(id)),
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
            "OnAttack" => {
                if let Some(i) = self.place_of(source) {
                    self.spits(i);
                }
            }
            "OnPickup" => {
                if let Some(i) = self.place_of(source) {
                    self.fighters[i].arms |= match value {
                        "gun2" => brain::SHOTGUN,
                        "gun3" => brain::ROCKETS,
                        _ => 0,
                    };
                }
            }
            // Whoever watches leaves things where they are.
            "OnCollected"
                if self.watching
                    && self
                        .place_of(activator)
                        .is_some_and(|i| !self.fighters[i].bot) =>
            {
                fio.command("take !player all");
                fio.input(source, "Respawn", "");
            }
            "OnCollected" if self.phase == Phase::Fighting => {
                let which = self.supplies.iter().position(|s| s.who == source);
                if let (Some(which), Some(by)) = (which, self.place_of(activator)) {
                    self.taken(fio, which, by);
                    self.supplies[which].due = self.ticks + self.supplies[which].wait;
                    match self.supplies[which].kind {
                        Kind::Haste => self.hasten(fio, by),
                        Kind::Rage => self.enrage(fio, by),
                        _ => {}
                    }
                }
            }
            "OnGuiPress" if source == self.screens[MENU] => self.pressed(fio, value),
            "OnGuiScroll" if source == self.screens[MENU] => self.scrolled(fio, value),
            "OnMapChange" | "OnBotsChange" | "OnLimitChange" | "OnTimeChange"
                if source == self.screens[MENU] =>
            {
                self.slid(fio, &output[2..output.len() - "Change".len()], value);
            }
            // The menu lies over the line that says how things are.
            "OnGuiShown" | "OnGuiHidden" if source == self.screens[MENU] => {
                self.menu = output == "OnGuiShown";
                if !self.menu {
                    // (It opens at its first page again.)
                    fio.input(self.screens[MENU], "SetGuiPage", "Start");
                }
                match self.apart() {
                    true => self.keep_screens(fio),
                    false => self.show(fio, STATUS, !self.menu),
                }
            }
            _ => {}
        }
    }

    fn key(&mut self, fio: &Fio, player: Object, key: &str, down: bool) {
        let me = self.place_of(player).map(|i| &self.fighters[i]);
        let guest = me.is_some_and(|f| f.named && !f.first());
        match key {
            // The match is the host's to change.
            "R" | "M" | "V" if guest => {}
            "V" if self.apart() => {}
            "Tab" if self.phase == Phase::Fighting && self.apart() => {
                let id = me.map(|f| f.id.clone());
                if id.is_some() {
                    self.look_at_scores(fio, id.as_deref(), down);
                }
            }
            // A click brings the dead back.
            "Mouse1" if down && self.phase == Phase::Fighting => {
                let me = self.place_of(player);
                if let Some(i) = me.filter(|&i| self.fighters[i].away.is_some()) {
                    self.bring_back(fio, i);
                    self.show_status(fio);
                }
            }
            // (Not while the announcer counts: that is over in a moment.)
            "R" | "V" if self.phase == Phase::Counting => {}
            "R" if down && self.phase != Phase::Waiting => {
                self.chosen.arena = self.settings.arena;
                self.begin_match(fio);
            }
            // Straight to what is played; Escape is for the first page.
            "M" if down => {
                self.show_menu(fio);
                fio.input(self.screens[MENU], "SetGuiPage", "Match");
                fio.input(self.screens[MENU], "ToggleGui", "");
            }
            "V" if down && self.phase != Phase::Waiting => self.watch(fio, !self.watching),
            "Tab" if self.phase == Phase::Fighting => self.show(fio, BOARD, down),
            _ => {}
        }
    }

    /// Nothing hurts out of a match, nor those who have just come back, and
    /// nobody hurts their own side unless the rules let them.
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        let Some(v) = self.place_of(hit.victim) else {
            return hit.damage;
        };
        let attacker = self.place_of(hit.attacker);
        let victim = &self.fighters[v];
        let friend = attacker.is_some_and(|a| a != v && !self.foes(a, v));
        if self.phase != Phase::Fighting
            || victim.out
            || victim.safe > 0
            || (friend && !self.settings.friendly_fire)
        {
            return 0.0;
        }
        if let Some(a) = attacker.filter(|&a| a != v) {
            // (Whether it does harm is another matter: it got there.)
            let mind = &mut self.fighters[a].mind;
            if hit.kind == HitKind::Melee {
                mind.bit = true;
            } else if hit.weapon.is_empty() && !mind.balls.is_empty() {
                let (_, range) = mind.balls.remove(0);
                mind.spat[range][0] += 1;
            }
            let shooter = &self.fighters[a];
            if shooter.bot && !shooter.mind.hits(self.ticks, shooter.skill, &self.arena) {
                return 0.0;
            }
            // Whoever is hit knows where from.
            let (at, now) = (shooter.floor(), self.ticks);
            self.fighters[v].mind.notice(a, at, now);
        }
        let flies = attacker.is_some_and(|a| self.fighters[a].flies);
        self.fighters[v].hurt_with = match (hit.kind, hit.weapon) {
            (HitKind::Fall, _) => "a fall",
            (_, "gun3") => "Rocket Launcher",
            (_, "gun2") => "Shotgun",
            (HitKind::Explosion, _) => "Exploding Barrel",
            (HitKind::Impact | HitKind::Crush, _) => "Thrown Object",
            (HitKind::Melee, _) => "Bite",
            _ if flies => "Projectile",
            _ => "Pistol",
        };
        // (Of one's own rocket nobody rages at oneself.)
        let raging = attacker.is_some_and(|a| a != v && self.fighters[a].rage > 0);
        let does = hit.damage * if raging { f64::from(brain::RAGE) } else { 1.0 };
        // (Somebody who rages leaves no body of anybody they give too much.)
        let more = does - hit.health;
        self.fighters[v].cries = self.fighters[v].bot && does > 0.0 && more < 0.0;
        self.fighters[v].overkilled = more >= GIBBED_BY || raging && more > 0.0;
        // (What a flyer learns its way of fighting by.)
        if let Some(b) = &mut self.fighters[v].mind.bout {
            b.taken += does as f32;
        }
        let by = attacker.filter(|&a| a != v);
        if let Some(b) = by.and_then(|a| self.fighters[a].mind.bout.as_mut()) {
            b.dealt += does as f32;
        }
        does
    }

    fn save(&mut self) -> Cow<'_, [u8]> {
        self.kept().into_bytes().into()
    }

    fn load(&mut self, fio: &Fio, state: &[u8]) {
        // (Gone on from another arena, it has started in this one.)
        let mut game = Multiplayer::default();
        game.begin(fio);
        let text = std::str::from_utf8(state).unwrap_or_default();
        match game.give_back(fio, text) {
            Some(true) => {
                *self = game;
                // (Fio keeps what is worn and carried, no voices.)
                for i in 0..self.fighters.len() {
                    self.scream(fio, i);
                }
                // Over a network this is how every machine begins: who is
                // there now, what each reads, and who lies dead.
                if self.name_players(fio) || self.apart() {
                    self.show_all(fio);
                    for (_, f) in self.each().filter(|(_, f)| f.away.is_some()) {
                        fio.command(&format!("deathcam none | | {}", f.id));
                    }
                }
                // (Nor what plays.)
                match self.phase {
                    Phase::Over => self.show_end(fio),
                    Phase::Fighting => self.music(fio, true),
                    _ => {}
                }
            }
            Some(false) => {
                // (It has looked round: to do that twice is half of all that
                // Fio lets a game do while a map loads.)
                *self = game;
                self.go_in(fio);
                let read = self.come_from(text);
                if std::mem::take(&mut self.watching) && read.is_some() {
                    self.watch(fio, true);
                }
                self.begin_match(fio);
            }
            None => {
                fio.log("The saved match cannot be read: here is a new one");
                self.start(fio);
            }
        }
    }
}

impl Multiplayer {
    /// Before the first match there is nobody but the players.
    fn line_up_none(&mut self, fio: &Fio) {
        for f in self.fighters.iter().filter(|f| f.bot) {
            fio.input(f.who, "Disable", "");
            fio.input(f.who, "Hide", "");
        }
        for flag in 0..2 {
            fio.input(self.flag_props[flag], "Hide", "");
        }
    }
}

game!(Multiplayer, before_hit);

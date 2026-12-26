//! What the bots have learned, and what outlasts a play: Fio remembers it for
//! the game, on this computer. Each bot has its own, as items: a name and how
//! many. In a match a bot has them in its inventory, so that wires can ask
//! for them (`CheckItem`), teach (`GiveItem`) and see to it that it forgets.
//!
//! | item | how many |
//! |---|---|
//! | `experience` | minutes it has played, anywhere |
//! | `visited <arena>` | matches it began there |
//! | `knowledge <arena>` | minutes it played there |
//! | `knows <pickup>` | how often it came across that one |
//! | `won near <place>`, `lost near <place>` | how its fights went there |
//! | `aggro <name>` | what that one has coming |
//!
//! What is known of a place is never sure, and one that went badly once may
//! be a good one. So each is given a chance now and then, by what is known: a
//! draw from all the shares of wins that its count allows (Thompson
//! sampling). One tried often gets about what it earned; one hardly tried may
//! get anything.

use std::collections::BTreeMap;

use fio_json::{Map, Value};

pub type Items = BTreeMap<String, u32>;

pub const EXPERIENCE: &str = "experience";
pub const VISITED: &str = "visited ";
pub const KNOWLEDGE: &str = "knowledge ";
pub const KNOWS: &str = "knows ";
pub const WON: &str = "won near ";
pub const LOST: &str = "lost near ";
pub const AGGRO: &str = "aggro ";

/// What they knew when the game was shipped, from playing each other: what a
/// new player's bots begin with.
pub const PRACTICE: &str = "practice.json";

/// Of so many fights at a place each side is halved: the newer count more.
const MOST: u32 = 40;

/// Of so many a bot remembers what they have coming: with one more, the one
/// with the least is let off.
const GRUDGES: usize = 16;

/// The longest a book gets, in bytes. All of it is numbers, a fixed few for
/// each bot in each arena, so that playing on makes none of it longer; only
/// more arenas do. Then what they know of the one played least is forgotten.
pub const LONGEST: usize = 128 << 10;

/// It is about a place in one arena, and of no use in another.
fn of_a_place(item: &str) -> bool {
    [KNOWS, WON, LOST].iter().any(|k| item.starts_with(k))
}

/// How many of `item`.
pub fn count(items: &Items, item: &str, of: &str) -> u32 {
    items.get(&format!("{item}{of}")).copied().unwrap_or(0)
}

/// `items` with `by` more of `name`, or fewer.
pub fn change(items: &mut Items, name: &str, by: i64) {
    let n = items.get(name).map_or(0, |n| i64::from(*n)) + by;
    match u32::try_from(n) {
        Ok(n) if n > 0 => drop(items.insert(name.into(), n)),
        _ => drop(items.remove(name)),
    }
}

/// What a fight near `place` changes.
pub fn fought(items: &Items, place: &str, won: bool) -> Vec<(String, i64)> {
    let mut all = [(WON, won), (LOST, !won)].map(|(of, one)| {
        let had = i64::from(count(items, of, place));
        (format!("{of}{place}"), had, had + i64::from(one))
    });
    if all.iter().any(|a| a.2 > i64::from(MOST)) {
        all.iter_mut().for_each(|a| a.2 /= 2);
    }
    let all = all.into_iter().map(|(name, had, now)| (name, now - had));
    all.filter(|a| a.1 != 0).collect()
}

/// Whom to let off, so that there is room for a grudge against `who`.
pub fn lets_off(items: &Items, who: &str) -> Option<(String, i64)> {
    let grudges = || items.iter().filter(|i| i.0.starts_with(AGGRO));
    let new = !items.contains_key(&format!("{AGGRO}{who}"));
    let least = grudges().min_by_key(|i| i.1)?;
    (new && grudges().count() >= GRUDGES).then(|| (least.0.clone(), i64::from(*least.1)))
}

/// A bot's items by arena; those of none, under "".
type Pages = BTreeMap<String, Items>;

/// What all of them know, everywhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    bots: BTreeMap<String, Pages>,
}

/// What the numbers of a book are, for who reads it: Fio's Bot Brains window
/// says it beside them.
const ABOUT: [(&str, &str); 8] = [
    ("experience", "Minutes played, in any arena"),
    (
        "aggro",
        "How much each of these has coming: one more for each time they killed this bot",
    ),
    ("visited", "Matches begun here"),
    ("knowledge", "Minutes played here"),
    (
        "knows",
        "Pickups it has found, and how often it came across them",
    ),
    ("won near", "Fights won near this place"),
    ("lost near", "Fights lost near this place"),
    ("maps", "What it knows of each arena"),
];

/// The part of `map` called `key`, made if it has none.
fn part<'a>(map: &'a mut Map, key: &str) -> &'a mut Map {
    let part = map.entry_or_insert_with(key, || Value::Object(Map::new()));
    part.as_object_mut().expect("only parts are asked for")
}

/// The numbers in `of`, by name.
fn numbers(of: Option<&Value>) -> impl Iterator<Item = (&str, i64)> {
    let of = of
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(Map::iter);
    of.filter_map(|(k, v)| Some((k.as_str(), v.as_i64()?.clamp(0, 9_999_999))))
}

impl Book {
    /// What is not of a book is left out.
    pub fn read(text: &str) -> Book {
        let mut book = Book::default();
        let all = fio_json::parse(text).ok();
        let minds = all.as_ref().and_then(|a| a.get("minds")?.as_object());
        for (bot, mind) in minds.into_iter().flat_map(Map::iter) {
            let bot = bot.as_str();
            for (_, n) in numbers(Some(mind)).filter(|n| n.0 == EXPERIENCE) {
                book.learn(bot, "", EXPERIENCE, n);
            }
            for (name, n) in numbers(mind.get(AGGRO.trim_end())) {
                book.learn(bot, "", &format!("{AGGRO}{name}"), n);
            }
            let maps = mind.get("maps").and_then(Value::as_object);
            for (arena, page) in maps.into_iter().flat_map(Map::iter) {
                let arena = arena.as_str();
                for of in [VISITED, KNOWLEDGE] {
                    let n = page.get(of.trim_end()).and_then(Value::as_i64);
                    let n = n.unwrap_or(0).clamp(0, 9_999_999);
                    book.learn(bot, arena, &format!("{of}{arena}"), n);
                }
                for of in [KNOWS, WON, LOST] {
                    for (name, n) in numbers(page.get(of.trim_end())) {
                        book.learn(bot, arena, &format!("{of}{name}"), n);
                    }
                }
            }
        }
        book
    }

    /// As [`Book::json`], and no longer than `longest`: for that the arenas
    /// played least are forgotten, other than `here`.
    pub fn text(&mut self, here: &str, longest: usize) -> String {
        loop {
            let text = self.json();
            if text.len() <= longest || !self.forgets_an_arena(here) {
                return text;
            }
        }
    }

    /// False: there is none but `here`.
    fn forgets_an_arena(&mut self, here: &str) -> bool {
        // By arena, the minutes all of them played there.
        let mut played: BTreeMap<String, u64> = BTreeMap::new();
        for (page, items) in self.bots.values().flatten() {
            if !page.is_empty() {
                played.entry(page.clone()).or_default();
            }
            for (item, n) in items {
                for (of, minutes) in [(VISITED, 0), (KNOWLEDGE, u64::from(*n))] {
                    if let Some(arena) = item.strip_prefix(of) {
                        *played.entry(arena.into()).or_default() += minutes;
                    }
                }
            }
        }
        played.remove(here);
        let Some((arena, _)) = played.into_iter().min_by_key(|p| p.1) else {
            return false;
        };
        for pages in self.bots.values_mut() {
            pages.remove(&arena);
            for items in pages.values_mut() {
                for of in [VISITED, KNOWLEDGE] {
                    items.remove(&format!("{of}{arena}"));
                }
            }
        }
        true
    }

    /// As JSON: by bot, and in it by arena.
    pub fn json(&self) -> String {
        let (mut all, mut minds) = (Map::new(), Map::new());
        for (key, says) in ABOUT {
            part(&mut all, "about").insert(key, Value::Str(says.into()));
        }
        for (bot, pages) in &self.bots {
            let mind = part(&mut minds, bot);
            for (arena, items) in pages {
                for (name, n) in items {
                    let n = Value::Int(i64::from(*n));
                    let kinds = [AGGRO, VISITED, KNOWLEDGE, KNOWS, WON, LOST];
                    let kind = kinds.iter().find_map(|k| Some((*k, name.strip_prefix(k)?)));
                    let to = match kind {
                        None => mind.insert(name.as_str(), n),
                        Some((AGGRO, who)) => part(mind, AGGRO.trim_end()).insert(who, n),
                        Some((of @ (VISITED | KNOWLEDGE), arena)) => {
                            part(part(mind, "maps"), arena).insert(of.trim_end(), n)
                        }
                        Some((of, place)) => {
                            let page = part(part(mind, "maps"), arena);
                            part(page, of.trim_end()).insert(place, n)
                        }
                    };
                    debug_assert!(to.is_none(), "{name} twice");
                }
            }
        }
        all.insert("minds", Value::Object(minds));
        fio_json::dumps_compact(&Value::Object(all))
    }

    /// What `bot` knows, in `arena`.
    pub fn knows(&self, bot: &str, arena: &str) -> Items {
        let pages = self.bots.get(bot);
        let page = |of| pages.and_then(|p| p.get(of)).cloned().unwrap_or_default();
        let mut all: Items = page("");
        all.extend(page(arena));
        all
    }

    /// `by` more of an item, or fewer. Only what is new is told: who loads an
    /// older game goes on with what the bots knew then, and nothing they
    /// learned since is lost from here.
    pub fn learn(&mut self, bot: &str, arena: &str, item: &str, by: i64) {
        let page = if of_a_place(item) { arena } else { "" };
        let pages = self.bots.entry(bot.into()).or_default();
        change(pages.entry(page.into()).or_default(), item, by);
    }
}

/// One draw of how good a place is that has won and lost so often: the
/// Beta(won + 1, lost + 1) distribution, which is where the (won + 1)th of
/// won + lost + 1 random numbers lies. Only comparisons: every machine draws
/// the same.
pub fn draw(won: u32, lost: u32, random: &mut impl FnMut() -> f64) -> f32 {
    let mut all: Vec<f64> = (0..=won + lost).map(|_| random()).collect();
    all.sort_unstable_by(f64::total_cmp);
    all[won as usize] as f32
}

/// What an inventory has, as Fio says it: `{"gun1":1,"knows Ammo":2}`.
pub fn carried(text: &str) -> Items {
    let all = fio_json::parse(text).ok();
    let all = numbers(all.as_ref());
    all.map(|(name, n)| (name.into(), n as u32)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_that_pays_is_given_more_chances_but_never_all() {
        let mut dice = fio_dice::Random::new(7);
        let mut random = move || dice.unit();
        let mut better = [0; 2];
        for _ in 0..2000 {
            let (a, b) = (draw(8, 0, &mut random), draw(0, 8, &mut random));
            better[usize::from(b > a)] += 1;
        }
        assert!(better[0] > 1900, "{better:?}");
        // Not known yet: as likely the one as the other.
        let even = (0..2000).filter(|_| draw(0, 0, &mut random) > draw(0, 0, &mut random));
        assert!((900..1100).contains(&even.count()));
    }

    #[test]
    fn each_has_its_own_and_a_place_s_stays_in_its_arena() {
        let mut book = Book::default();
        book.learn("Rook", "courtyard", EXPERIENCE, 61);
        book.learn("Rook", "courtyard", "knows Health West", 2);
        book.learn("Rook", "crossfire", "knows Health West", 1);
        book.learn("Vex", "courtyard", "aggro Rook", 1);
        book.learn("Vex", "courtyard", "aggro Rook", -1);
        let book = Book::read(&book.json());
        let here = book.knows("Rook", "courtyard");
        assert_eq!((here[EXPERIENCE], here["knows Health West"]), (61, 2));
        let there = book.knows("Rook", "fortress");
        assert_eq!(there.keys().collect::<Vec<_>>(), [EXPERIENCE]);
        assert!(book.knows("Vex", "courtyard").is_empty());
        for odd in [
            "",
            "x",
            "[]",
            "What the bots know 1\nbot\ta",
            r#"{"minds": 3}"#,
        ] {
            assert_eq!(Book::read(odd), Book::default());
        }
        let odd = r#"{"minds": {"x": {"experience": "a", "aggro": {"y": null, "z": 2},
            "maps": {"m": [], "n": {"visited": -4, "knows": {"p": 1e300}}}}, "w": 1}}"#;
        let x = Book::read(odd).knows("x", "n");
        assert_eq!(x, Items::from([("aggro z".into(), 2)]));
    }

    #[test]
    fn a_book_is_json_that_anyone_can_read() {
        let mut book = Book::default();
        for (item, n) in [
            ("experience", 61),
            ("aggro Vex 2", 3),
            ("visited courtyard", 4),
            ("knowledge courtyard", 60),
            ("knows Health \"West\"", 2),
            ("won near Start 3", 5),
            ("lost near Start 3", 1),
        ] {
            book.learn("Rook", "courtyard", item, n);
        }
        let text = book.json();
        assert_eq!(Book::read(&text), book);
        let all = fio_json::parse(&text).unwrap();
        let rook = all.get("minds").and_then(|m| m.get("Rook")).unwrap();
        let n = |v: Option<&Value>| v.and_then(Value::as_i64);
        assert_eq!(n(rook.get("experience")), Some(61));
        assert_eq!(n(rook.get("aggro").unwrap().get("Vex 2")), Some(3));
        let there = rook.get("maps").unwrap().get("courtyard").unwrap();
        assert_eq!(n(there.get("visited")), Some(4));
        assert_eq!(n(there.get("won near").unwrap().get("Start 3")), Some(5));
        // Each key it uses is explained.
        let about = all.get("about").unwrap();
        for (key, _) in rook
            .as_object()
            .unwrap()
            .iter()
            .chain(there.as_object().unwrap().iter())
        {
            assert!(about.get(key.as_str()).is_some(), "{}", key.as_str());
        }
    }

    #[test]
    fn what_was_long_ago_counts_less_and_less() {
        let mut items = Items::new();
        let mut fight = |won| {
            for (name, by) in fought(&items, "Start 3", won) {
                change(&mut items, &name, by);
            }
            let of = |k| count(&items, k, "Start 3");
            (of(WON), of(LOST))
        };
        assert_eq!(fight(true), (1, 0));
        let end = (0..200).map(|_| fight(false)).last().unwrap();
        assert!(end.0 == 0 && (MOST / 2..=MOST).contains(&end.1), "{end:?}");
    }

    /// A bot may play for a thousand hours: what it knows is as long as after
    /// one, but for a digit or two.
    #[test]
    fn a_book_gets_no_longer_by_playing_on() {
        let mut book = Book::default();
        let mut play = |hours: std::ops::Range<u32>| {
            for hour in hours {
                for bot in ["Rook", "Viper", "Echo", "Blitz"] {
                    book.learn(bot, "courtyard", EXPERIENCE, 60);
                    book.learn(bot, "courtyard", "knowledge courtyard", 60);
                    for n in 0..20 {
                        let place = format!("Place {}", n % 10);
                        book.learn(bot, "courtyard", &format!("{KNOWS}{place}"), 1);
                        let knows = book.knows(bot, "courtyard");
                        for (item, by) in fought(&knows, &place, (n + hour) % 3 == 0) {
                            book.learn(bot, "courtyard", &item, by);
                        }
                    }
                    // Somebody new each hour, as on the internet.
                    let who = format!("Player {hour}");
                    if let Some((item, n)) = lets_off(&book.knows(bot, "courtyard"), &who) {
                        book.learn(bot, "courtyard", &item, -n);
                    }
                    book.learn(bot, "courtyard", &format!("{AGGRO}{who}"), 1);
                }
            }
            book.json().len()
        };
        let day = play(0..24);
        let long = play(24..1000);
        assert!(
            long < day * 5 / 4,
            "{day} bytes after a day, {long} after 1000 hours"
        );
        let grudges = book.knows("Rook", "");
        let grudges: Vec<_> = grudges.keys().filter(|k| k.starts_with(AGGRO)).collect();
        assert_eq!(grudges.len(), GRUDGES);
        assert!(grudges.iter().any(|g| g.ends_with("Player 999")));
    }

    #[test]
    fn with_too_many_arenas_the_one_played_least_is_forgotten() {
        let mut book = Book::default();
        for (n, arena) in ["often", "seldom", "here"].iter().enumerate() {
            for bot in ["Rook", "Vex"] {
                book.learn(bot, arena, &format!("{VISITED}{arena}"), 1);
                book.learn(bot, arena, &format!("{KNOWLEDGE}{arena}"), [60, 9, 1][n]);
                book.learn(bot, arena, &format!("{KNOWS}Ammo {}", "x".repeat(200)), 1);
            }
        }
        let all = book.json().len();
        assert_eq!(book.text("here", all).len(), all);
        assert!(book.text("here", all - 1).len() < all);
        let knows = |of: &str| book.knows("Vex", of).len();
        // (What it says of both that are left, and what is of the one.)
        assert_eq!((knows("often"), knows("here"), knows("seldom")), (5, 5, 4));
        // Never the one being played, however short it should be.
        assert!(book.text("here", 1).contains("knowledge") && book.knows("Vex", "here").len() == 3);
    }

    #[test]
    fn an_inventory_is_read() {
        let items = carried(r#"{"gun1":1,"won near Start 3":12}"#);
        assert_eq!((items["gun1"], items["won near Start 3"]), (1, 12));
        assert!(carried("{}").is_empty() && carried("").is_empty());
    }
}

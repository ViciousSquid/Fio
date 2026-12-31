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
//! | `hit from <range>`, `missed from <range>` | how its spit fared from there |
//! | `did well <way>`, `did badly <way>` | how a flyer's ways of fighting went |
//!
//! What is known of a place is never sure, and one that went badly once may
//! be a good one. So each is given a chance now and then, by what is known: a
//! draw from all the shares of wins that its count allows (Thompson
//! sampling). One tried often gets about what it earned; one hardly tried may
//! get anything.

use std::collections::{BTreeMap, BTreeSet};

use fio_json::{Map, Value};

pub type Items = BTreeMap<String, u32>;

pub const EXPERIENCE: &str = "experience";
pub const VISITED: &str = "visited ";
pub const KNOWLEDGE: &str = "knowledge ";
pub const KNOWS: &str = "knows ";
pub const WON: &str = "won near ";
pub const LOST: &str = "lost near ";
pub const AGGRO: &str = "aggro ";
/// How a flyer's ways of fighting went, by whom it fought: `did well spitting
/// from far at walkers`.
pub const WELL: &str = "did well ";
pub const BADLY: &str = "did badly ";

/// How often its spit got to whom it was meant for, by how far they were, and
/// how often it did not: `hit from near`.
pub const HIT: &str = "hit from ";
pub const MISSED: &str = "missed from ";

/// So far, each up to so many units; and the share that hits, as a flyer
/// takes it to be before it has tried.
pub const RANGES: [(&str, f32, f32); 4] = [
    ("up close", 120.0, 0.9),
    ("near", 250.0, 0.6),
    ("the middle", 400.0, 0.5),
    ("far", f32::MAX, 0.4),
];
/// It gives up what it took to be so after about so many shots.
const TRIES: f32 = 8.0;

pub fn range(far: f32) -> usize {
    RANGES.iter().position(|r| far <= r.1).unwrap_or(RANGES.len() - 1)
}

/// The share of its spit that hits from so far, by what it has seen.
pub fn spit_hits(items: &Items, far: f32) -> f32 {
    let (name, _, first) = RANGES[range(far)];
    let (hit, missed) = (count(items, HIT, name) as f32, count(items, MISSED, name) as f32);
    (hit + first * TRIES) / (hit + missed + TRIES)
}

/// What so many hits and misses from one range change.
pub fn spat(items: &Items, range: usize, n: [u32; 2]) -> Vec<(String, i64)> {
    let of = |k: &str| format!("{k}{}", RANGES[range].0);
    let had = [HIT, MISSED].map(|k| count(items, k, RANGES[range].0));
    let mut now = [had[0] + n[0], had[1] + n[1]];
    while now.iter().sum::<u32>() > MOST_SHOTS {
        now = now.map(|n| n / 2);
    }
    let all = [HIT, MISSED].into_iter().zip(had).zip(now);
    let all = all.map(|((k, had), now)| (of(k), i64::from(now) - i64::from(had)));
    all.filter(|a| a.1 != 0).collect()
}

/// The ways a flyer with only its mouth can fight, and how far it stays from
/// its enemy for each. It spits in all of them, as others shoot a pistol; it
/// bites whom it touches.
pub const WAYS: [(&str, u32); 4] = [
    ("up close", 0),
    ("spitting from near", 180),
    ("spitting from the middle", 300),
    ("spitting from far", 450),
];

/// Way `way` against one that flies, or one on foot.
pub fn way(way: usize, flyer: bool) -> String {
    let whom = if flyer { "at flyers" } else { "at walkers" };
    format!("{} {whom}", WAYS[way].0)
}

/// The way that looks best to a flyer: one draw for each ([`draw`]), so that
/// it does what went well, and still tries the others now and then.
pub fn best_way(items: &Items, flyer: bool, random: &mut impl FnMut() -> f64) -> usize {
    let looks = |w: usize| {
        let way = way(w, flyer);
        draw(count(items, WELL, &way), count(items, BADLY, &way), random)
    };
    let all: Vec<f32> = (0..WAYS.len()).map(looks).collect();
    (0..WAYS.len()).max_by(|a, b| all[*a].total_cmp(&all[*b])).unwrap_or(0)
}

/// What they knew when the game was shipped, from playing each other: what a
/// new player's bots begin with.
pub const PRACTICE: &str = "practice.json";

/// Of so many fights at a place each side is halved: the newer count more.
const MOST: u32 = 40;
/// The same of shots, of which there are more.
const MOST_SHOTS: u32 = 200;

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
    went([WON, LOST], items, place, won)
}

/// What it changes that something `place` went well, or not: how often it did
/// is the first of the `two`.
pub fn went(two: [&str; 2], items: &Items, place: &str, won: bool) -> Vec<(String, i64)> {
    let mut all = [(two[0], won), (two[1], !won)].map(|(of, one)| {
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
#[derive(Clone, Debug, Default)]
pub struct Book {
    bots: BTreeMap<String, Pages>,
    /// Each bot's page of each arena as it was last written, and which have
    /// changed since; of none, under "".
    written: BTreeMap<(String, String), String>,
    changed: BTreeSet<(String, String)>,
}

impl PartialEq for Book {
    fn eq(&self, other: &Book) -> bool {
        self.bots == other.bots
    }
}

/// What the numbers of a book are, for who reads it: Fio's Bot Brains window
/// says it beside them.
const ABOUT: [(&str, &str); 12] = [
    ("experience", "Minutes played, in any arena"),
    (
        "aggro",
        "How much each of these has coming: one more for each time they killed this bot",
    ),
    (
        "did well",
        "How often fighting this way did more harm than it took: flyers learn how far to stay",
    ),
    ("did badly", "How often it did not"),
    ("hit from", "Its spit that hit, by how far away they were"),
    ("missed from", "Its spit that did not"),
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

/// The numbers in `of`, by name.
fn numbers(of: Option<&Value>) -> impl Iterator<Item = (&str, i64)> {
    let of = of
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(Map::iter);
    of.filter_map(|(k, v)| Some((k.as_str(), v.as_i64()?.clamp(0, 9_999_999))))
}

/// These numbers as items: one that is 0 is none.
fn items(all: Vec<(String, i64)>) -> Items {
    let all = all.into_iter();
    let all = all.filter_map(|(name, n)| Some((name, u32::try_from(n).ok().filter(|n| *n > 0)?)));
    all.collect()
}

impl Book {
    /// What is not of a book is left out.
    pub fn read(text: &str) -> Book {
        let mut book = Book::default();
        let all = fio_json::parse(text).ok();
        let minds = all.as_ref().and_then(|a| a.get("minds")?.as_object());
        // (Page by page, not one item after the other as they are learned: a
        // long book is read while a map loads, and all of it at once.)
        for (bot, mind) in minds.into_iter().flat_map(Map::iter) {
            let bot = bot.as_str();
            let mut pages = Pages::new();
            let mut own: Vec<(String, i64)> = numbers(Some(mind))
                .filter(|n| n.0 == EXPERIENCE)
                .map(|(name, n)| (name.into(), n))
                .collect();
            for of in [AGGRO, WELL, BADLY, HIT, MISSED] {
                let of_it = numbers(mind.get(of.trim_end()));
                own.extend(of_it.map(|(name, n)| ([of, name].concat(), n)));
            }
            if !own.is_empty() {
                book.changed.insert((bot.into(), String::new()));
            }
            let maps = mind.get("maps").and_then(Value::as_object);
            for (arena, page) in maps.into_iter().flat_map(Map::iter) {
                let arena = arena.as_str();
                for of in [VISITED, KNOWLEDGE] {
                    let n = page.get(of.trim_end()).and_then(Value::as_i64);
                    let n = n.unwrap_or(0).clamp(0, 9_999_999);
                    own.push(([of, arena].concat(), n));
                }
                let mut here = Vec::new();
                for of in [KNOWS, WON, LOST] {
                    let of_it = numbers(page.get(of.trim_end()));
                    here.extend(of_it.map(|(name, n)| ([of, name].concat(), n)));
                }
                if !here.is_empty() {
                    pages.insert(arena.into(), items(here));
                }
                book.changed.insert((bot.into(), arena.into()));
            }
            if !own.is_empty() {
                // (A map without a name has the page of none.)
                pages.entry(String::new()).or_default().extend(items(own));
            }
            if !pages.is_empty() {
                book.bots.insert(bot.into(), pages);
            }
        }
        book
    }

    /// The book as JSON, once all of it is written: one page a call, since
    /// all of them at once are more than Fio lets a game do in a tick. `None`:
    /// there is more to write. It is no longer than `longest`: for that the
    /// arenas played least are forgotten, other than `here`.
    pub fn write(&mut self, here: &str, longest: usize) -> Option<String> {
        if let Some((bot, arena)) = self.changed.pop_first() {
            let page = self.page(&bot, &arena);
            self.written.insert((bot, arena), page);
        }
        if !self.changed.is_empty() {
            return None;
        }
        let long: usize = self.written.values().map(String::len).sum();
        if long <= longest {
            let text = bound(&self.written);
            if text.len() <= longest {
                return Some(text);
            }
        }
        let forgets = self.forgets_an_arena(here);
        (!forgets).then(|| bound(&self.written))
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
        self.written.retain(|of, _| of.1 != arena);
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

    /// What `bot` knows of `arena`, or of none, as the inside of an object.
    fn page(&self, bot: &str, arena: &str) -> String {
        let of = |page| self.bots.get(bot).and_then(|p| p.get(page));
        let mut text = String::new();
        let mut one = |name: &str, n: Option<&u32>| {
            if let Some(n) = n {
                quoted(&mut text, name);
                text += &format!(":{n},");
            }
        };
        let all = of("");
        let kinds: &[&str] = if arena.is_empty() {
            one(EXPERIENCE, all.and_then(|a| a.get(EXPERIENCE)));
            &[AGGRO, WELL, BADLY, HIT, MISSED]
        } else {
            for of in [KNOWLEDGE, VISITED] {
                let n = all.and_then(|a| a.get(&format!("{of}{arena}")));
                one(of.trim_end(), n);
            }
            &[KNOWS, WON, LOST]
        };
        for kind in kinds {
            let from = (*kind).to_string();
            let items = of(arena).into_iter().flat_map(|a| a.range(from.clone()..));
            let items = items.map_while(|(name, n)| Some((name.strip_prefix(kind)?, n)));
            let mut open = false;
            for (name, n) in items {
                if !open {
                    quoted(&mut text, kind.trim_end());
                    text += ":{";
                    open = true;
                }
                quoted(&mut text, name);
                text += &format!(":{n},");
            }
            if open {
                text.pop();
                text += "},";
            }
        }
        text.pop();
        text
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
        // (Where it is written: what is counted of an arena is beside what is
        // known of its places.)
        let of = [VISITED, KNOWLEDGE]
            .iter()
            .find_map(|k| item.strip_prefix(k));
        self.changed.insert((bot.into(), of.unwrap_or(page).into()));
        let pages = self.bots.entry(bot.into()).or_default();
        change(pages.entry(page.into()).or_default(), item, by);
    }
}

/// `text` with `name` after it, as JSON has a name.
fn quoted(text: &mut String, name: &str) {
    if name
        .bytes()
        .all(|b| (b' '..127).contains(&b) && !matches!(b, b'"' | b'\\'))
    {
        *text += "\"";
        *text += name;
        *text += "\"";
    } else {
        *text += &fio_json::dumps_compact(&Value::Str(name.into()));
    }
}

/// A book of these pages: by bot, and of each by arena.
fn bound(pages: &BTreeMap<(String, String), String>) -> String {
    let mut about = Map::new();
    for (key, says) in ABOUT {
        about.insert(key, Value::Str(says.into()));
    }
    let about = fio_json::dumps_compact(&Value::Object(about));
    let mut text = format!("{{\"about\":{about},\"minds\":{{");
    let (mut of, mut maps) = (None, false);
    // (A bot's page of no arena is its first: "" comes before any name.)
    for ((bot, arena), page) in pages.iter().filter(|p| !p.1.is_empty()) {
        if of != Some(bot) {
            if of.is_some() {
                text += if maps { "}}," } else { "}," };
            }
            quoted(&mut text, bot);
            text += ":{";
            (of, maps) = (Some(bot), false);
            if arena.is_empty() {
                text += page;
                continue;
            }
        }
        if maps {
            text += ",";
        } else {
            text += if text.ends_with(":{") {
                "\"maps\":{"
            } else {
                ",\"maps\":{"
            };
            maps = true;
        }
        quoted(&mut text, arena);
        text += ":{";
        text += page;
        text += "}";
    }
    if of.is_some() {
        text += if maps { "}}" } else { "}" };
    }
    text + "}}"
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

    /// All of it, however many calls it takes: one for each page, and one for
    /// each arena that is forgotten.
    fn text(book: &mut Book, here: &str, longest: usize) -> String {
        let calls = 4 * (book.changed.len() + 1);
        let text = (0..calls).find_map(|_| book.write(here, longest));
        text.expect("it is written in the end")
    }

    /// A flyer that did well one way takes it nearly always, against those it
    /// did well against; it tries the others too, and it is in the book.
    #[test]
    fn a_flyer_learns_how_far_to_stay() {
        let mut dice = fio_dice::Random::new(7);
        let mut took = |knows: &Items, flyer| {
            let mut n = [0; WAYS.len()];
            (0..400).for_each(|_| n[best_way(knows, flyer, &mut || dice.unit())] += 1);
            n
        };
        let mut book = Book::default();
        let fresh = took(&Items::new(), false);
        assert!(fresh.iter().all(|n| (60..140).contains(n)), "{fresh:?}");
        for way in 0..WAYS.len() {
            for _ in 0..12 {
                let knows = book.knows("Moat", "");
                let of = super::way(way, false);
                for (item, by) in went([WELL, BADLY], &knows, &of, way == 2) {
                    book.learn("Moat", "", &item, by);
                }
            }
        }
        let knows = book.knows("Moat", "");
        let walkers = took(&knows, false);
        assert!(walkers[2] > 360, "{walkers:?}");
        let flyers = took(&knows, true);
        assert!(flyers.iter().all(|n| (60..140).contains(n)), "{flyers:?}");
        let text = text(&mut book, "", LONGEST);
        assert_eq!(Book::read(&text), book);
    }

    /// What it thinks of its spit goes from a guess to what it has seen, for
    /// each range by itself, and never grows past a few numbers.
    #[test]
    fn a_flyer_learns_how_often_its_spit_hits() {
        let mut knows = Items::new();
        assert!(spit_hits(&knows, 50.0) > spit_hits(&knows, 900.0));
        for _ in 0..100 {
            for (item, by) in spat(&knows, range(300.0), [9, 1]) {
                change(&mut knows, &item, by);
            }
        }
        assert!(spit_hits(&knows, 300.0) > 0.83, "{knows:?}");
        assert_eq!(spit_hits(&knows, 900.0), RANGES[3].2);
        assert!(knows.values().sum::<u32>() <= MOST_SHOTS);
    }

    fn json(book: &Book) -> String {
        text(&mut book.clone(), "", usize::MAX)
    }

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
        let book = Book::read(&json(&book));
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
        let text = json(&book);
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
            json(&book).len()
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
        let all = json(&book).len();
        assert_eq!(text(&mut book, "here", all).len(), all);
        assert!(text(&mut book, "here", all - 1).len() < all);
        let knows = |of: &str| book.knows("Vex", of).len();
        // (What it says of both that are left, and what is of the one.)
        assert_eq!((knows("often"), knows("here"), knows("seldom")), (5, 5, 4));
        // Never the one being played, however short it should be.
        assert!(
            text(&mut book, "here", 1).contains("knowledge")
                && book.knows("Vex", "here").len() == 3
        );
    }

    #[test]
    fn it_is_written_a_page_at_a_time_and_only_what_is_new() {
        let mut book = Book::default();
        for bot in ["Rook", "Vex", "Wasp"] {
            book.learn(bot, "here", "knows Ammo", 1);
        }
        let all = [(); 3].map(|()| book.write("here", LONGEST).is_some());
        assert_eq!(all, [false, false, true]);
        assert!(book.write("here", LONGEST).is_some());
        book.learn("Vex", "here", "knows Ammo", 4);
        let text = book.write("here", LONGEST).expect("only one has changed");
        let read = Book::read(&text);
        for (bot, n) in [("Rook", 1), ("Vex", 5), ("Wasp", 1)] {
            assert_eq!(read.knows(bot, "here")["knows Ammo"], n);
        }
    }

    #[test]
    fn an_inventory_is_read() {
        let items = carried(r#"{"gun1":1,"won near Start 3":12}"#);
        assert_eq!((items["gun1"], items["won near Start 3"]), (1, 12));
        assert!(carried("{}").is_empty() && carried("").is_empty());
    }
}

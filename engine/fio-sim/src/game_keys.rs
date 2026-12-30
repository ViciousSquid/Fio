//! The keys a map gives its game: the primary Player Start's `game_keys`
//! (`Tab, R, I, Q`), empty unless its author has filled it in.
//!
//! Only a key listed there is ever told to the game, as the Player Start's
//! outputs `OnKeyDown` and `OnKeyUp` (value: the key's name), an output of
//! the key's own as it goes down (`OnKey_Tab`), and [`fio_game::Event::Key`]
//! to the game's code. The activator is the player who pressed it. The app
//! hands presses to [`PlaySession::queue_game_key`]; they wait in the
//! player's latch and are told at the head of the next tick, in order. What
//! is not listed is dropped here too, whoever sent it.

use fio_game::Event;
use fio_json::{Map, Value};
use fio_world::World;

use crate::session::{parts, PlaySession};

/// The property.
pub const GAME_KEYS: &str = "game_keys";
/// The same start's: players can hurt each other. Off unless ticked.
pub const FRIENDLY_FIRE: &str = "friendly_fire";

/// Every key a map may give its game, by the name it is told by, with what
/// else a person may write (small letters, no spaces or `-` or `_`).
const KEYS: &[(&str, &[&str])] = &[
    ("A", &[]), ("B", &[]), ("C", &[]), ("D", &[]), ("E", &[]), ("F", &[]), ("G", &[]),
    ("H", &[]), ("I", &[]), ("J", &[]), ("K", &[]), ("L", &[]), ("M", &[]), ("N", &[]),
    ("O", &[]), ("P", &[]), ("Q", &[]), ("R", &[]), ("S", &[]), ("T", &[]), ("U", &[]),
    ("V", &[]), ("W", &[]), ("X", &[]), ("Y", &[]), ("Z", &[]),
    ("0", &[]), ("1", &[]), ("2", &[]), ("3", &[]), ("4", &[]),
    ("5", &[]), ("6", &[]), ("7", &[]), ("8", &[]), ("9", &[]),
    ("Tab", &[]),
    ("Enter", &["return"]),
    ("Space", &["spacebar"]),
    ("Shift", &[]),
    ("Backspace", &[]),
    ("Insert", &["ins"]),
    ("Delete", &["del"]),
    ("Home", &[]),
    ("End", &[]),
    ("PageUp", &["pgup"]),
    ("PageDown", &["pgdown", "pgdn"]),
    ("Up", &["uparrow", "arrowup"]),
    ("Down", &["downarrow", "arrowdown"]),
    ("Left", &["leftarrow", "arrowleft"]),
    ("Right", &["rightarrow", "arrowright"]),
    ("Minus", &["-"]),
    ("Equals", &["=", "equal"]),
    ("LeftBracket", &["[", "bracketleft"]),
    ("RightBracket", &["]", "bracketright"]),
    ("Backslash", &["\\"]),
    ("Semicolon", &[";"]),
    ("Quote", &["'", "apostrophe"]),
    ("Comma", &[","]),
    ("Period", &[".", "fullstop"]),
    ("Slash", &["/"]),
    ("Mouse1", &["leftmouse", "mouseleft", "mousebutton1"]),
    ("Mouse2", &["rightmouse", "mouseright", "mousebutton2"]),
    ("Mouse3", &["middlemouse", "mousemiddle", "mousebutton3"]),
    ("Mouse4", &["mousebutton4"]),
    ("Mouse5", &["mousebutton5"]),
];

/// Keys that stay Fio's or the system's, as [`plain`] has them. (F1 to F35,
/// and anything with a `+`, as well.)
const RESERVED: &[&str] = &[
    "escape", "esc", "`", "~", "backquote", "backtick", "grave", "tilde", "ctrl", "control", "alt", "option", "cmd",
    "command", "meta", "super", "win", "windows",
];

fn plain(word: &str) -> String {
    let low = word.trim().to_lowercase();
    if low.chars().count() == 1 {
        return low;
    }
    low.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_')).collect()
}

/// The key `word` is a name of, as the game is told it.
pub fn named(word: &str) -> Option<&'static str> {
    let word = plain(word);
    let is = |k: &&(&'static str, &[&str])| k.0.eq_ignore_ascii_case(&word) || k.1.contains(&word.as_str());
    KEYS.iter().find(is).map(|k| k.0)
}

/// The number `key` goes by between machines, and the key of a number.
pub(crate) fn number_of(key: &str) -> Option<u8> {
    KEYS.iter().position(|k| k.0 == key).map(|n| n as u8)
}

pub(crate) fn numbered(n: u8) -> Option<&'static str> {
    KEYS.get(usize::from(n)).map(|k| k.0)
}

fn reserved(word: &str) -> bool {
    let p = plain(word);
    let function = p.strip_prefix('f').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let with_another = p.chars().count() > 1 && p.contains('+');
    function || with_another || RESERVED.contains(&p.as_str())
}

/// `game_keys` as read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameKeys {
    /// In the order written, each once.
    pub keys: Vec<&'static str>,
    /// What is wrong with the rest, a line for each.
    pub wrong: Vec<String>,
}

impl GameKeys {
    /// Names between commas; spaces do where each word is a key by itself.
    pub fn read(text: &str) -> GameKeys {
        let mut out = GameKeys::default();
        for part in text.split([',', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
            let whole = named(part).is_some() || reserved(part);
            let words: Vec<&str> = part.split_whitespace().collect();
            if !whole && words.iter().any(|w| named(w).is_some()) {
                words.into_iter().for_each(|w| out.add(w));
            } else {
                out.add(part);
            }
        }
        out
    }

    fn add(&mut self, word: &str) {
        match named(word) {
            Some(k) if self.keys.contains(&k) => {}
            Some(k) => self.keys.push(k),
            None if reserved(word) => self.wrong.push(format!("'{word}' stays Fio's own: a game cannot have it.")),
            None => self.wrong.push(format!("'{word}' is not a key Fio knows.")),
        }
    }
}

/// A Player Start's `game_keys` as written.
pub fn text_of(props: &Map) -> &str {
    props.get(GAME_KEYS).and_then(Value::as_str).unwrap_or("")
}

/// The output that is about `key` alone.
pub fn output_of(key: &str) -> String {
    format!("OnKey_{key}")
}

/// The outputs an object has for its keys, beyond its type's.
pub fn outputs_of(props: &Map) -> Vec<String> {
    let is_start = || props.get("type").and_then(Value::as_str).is_some_and(|t| t.eq_ignore_ascii_case("playerstart"));
    match text_of(props) {
        "" => Vec::new(),
        text if is_start() => GameKeys::read(text).keys.into_iter().map(output_of).collect(),
        _ => Vec::new(),
    }
}

/// The UUID of the Player Start that gives `world`'s keys: the primary one,
/// wherever Play begins.
pub(crate) fn giver(world: &World) -> String {
    crate::session::pick_start(world).map(|s| world.things.ids[s.row].to_string()).unwrap_or_default()
}

impl PlaySession {
    /// The keys the map gives its game, as its author wrote them.
    pub fn game_keys<'w>(&self, world: &'w World) -> &'w str {
        self.keys_giver(world).and_then(|h| world.things.row(h)).map_or("", |r| text_of(&world.things.props[r]))
    }

    /// What a dead player is shown ([`crate::hud::DeathScreen`]), as the
    /// primary Player Start has it now: Fio's own without one.
    pub fn death_screen(&self, world: &World) -> Option<crate::hud::DeathScreen> {
        match self.keys_giver(world).and_then(|h| world.things.row(h)) {
            Some(r) => crate::hud::DeathScreen::of(&world.things.props[r]),
            None => Some(Default::default()),
        }
    }

    /// Whether players' shots and blasts hurt the other players: the primary
    /// Player Start's [`FRIENDLY_FIRE`], as it is now.
    pub(crate) fn players_hurt_each_other(&self, world: &World) -> bool {
        self.first_start(world).is_some_and(|p| {
            p.get(FRIENDLY_FIRE).is_some_and(|v| *v != Value::Null) && crate::hud::switched_on(p, FRIENDLY_FIRE)
        })
    }

    /// The primary Player Start's properties, as they are now.
    pub(crate) fn first_start<'w>(&self, world: &'w World) -> Option<&'w Map> {
        self.keys_giver(world).and_then(|h| world.things.row(h)).map(|r| &world.things.props[r])
    }

    fn keys_giver(&self, world: &World) -> Option<fio_world::Handle> {
        match world.lookup_id(&self.keys_from)? {
            fio_world::ObjectRef::Thing(h) => Some(h),
            _ => None,
        }
    }

    /// `key` went down or up for the player at `place`: the game is told in
    /// the next tick, if the map gives it that key.
    pub fn queue_game_key(&mut self, place: usize, key: &'static str, down: bool) {
        if let Some(p) = self.players.get_mut(place) {
            p.input.game_key(key, down);
        }
    }

    pub(crate) fn tell_game_keys(&mut self, world: &mut World) {
        for place in 0..self.players.len() {
            let waiting = self.players[place].input.take_game_keys();
            if waiting.is_empty() {
                continue;
            }
            let listed = GameKeys::read(self.game_keys(world)).keys;
            let clicks = self.players[place].deathcam;
            self.players.act_as(place);
            let player = match self.players.acting_id() {
                0 => fio_logic::PLAYER_TOKEN.to_string(),
                n => format!("{}{n}", fio_logic::PLAYER_TOKEN),
            };
            for (key, down) in waiting {
                let held = &mut self.players.me().keys_down;
                // Down once, and up only after it.
                match (held.iter().position(|k| *k == key), down) {
                    (None, true) if listed.contains(&key) || (clicks && key == "Mouse1") => held.push(key),
                    (Some(at), false) => {
                        held.remove(at);
                    }
                    _ => continue,
                }
                if self.game.is_some() {
                    self.game_events.push(Event::Key { player: player.clone(), key: key.into(), down });
                }
                // (Looked up each time: a wire may have taken it away.)
                let Some(start) = self.keys_giver(world) else { continue };
                let output = if down { "OnKeyDown" } else { "OnKeyUp" };
                self.gameplay.fire_thing_output_value(parts!(self, world), start, output, Some(key));
                // The key's own output has no value: a wire from it that
                // gives no parameter runs its target's own.
                if let (true, Some(start)) = (down, self.keys_giver(world)) {
                    self.gameplay.fire_thing_output(parts!(self, world), start, &output_of(key));
                }
            }
        }
        self.players.act_as(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_read_forgivingly_and_mistakes_told() {
        let read = |t: &str| GameKeys::read(t);
        assert_eq!(read(""), GameKeys::default());
        assert_eq!(read(" tab,r ,  I,q,, TAB").keys, ["Tab", "R", "I", "Q"]);
        assert_eq!(read("Tab R page up").wrong, ["'page' is not a key Fio knows."]);
        assert_eq!(read("Page Up, arrow left, mouse button 4, Mouse-5, return, -, ;, comma").keys, [
            "PageUp", "Left", "Mouse4", "Mouse5", "Enter", "Minus", "Semicolon", "Comma"
        ]);
        let bad = read("R, Escape, F5, `, Ctrl, Ctrl+K, Wibble");
        assert_eq!(bad.keys, ["R"]);
        assert_eq!(bad.wrong.len(), 6);
        assert!(bad.wrong[..5].iter().all(|w| w.contains("stays Fio's own")), "{:?}", bad.wrong);
        assert_eq!(bad.wrong[5], "'Wibble' is not a key Fio knows.");
    }

    /// Every key is written as the game is told it, and is no reserved one.
    #[test]
    fn every_key_answers_to_its_own_name_and_no_two_to_one() {
        for (name, others) in KEYS {
            assert_eq!(named(name), Some(*name));
            assert!(!reserved(name), "{name}");
            for o in *others {
                assert_eq!(named(o), Some(*name), "{o}");
            }
        }
    }
}

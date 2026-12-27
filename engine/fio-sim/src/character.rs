//! Who a player is, by the word of the map or its game: the primary Player
//! Start's `character`, and `character_2` for the second player. Empty: as
//! chosen in Settings. The same words say whom a GUI's button shows
//! ([`crate::gui::character_of`]).
//!
//! `Marine, No helmet, #c62828`: a name, then what is to differ, in any order.
//! `Flyer, Angel`: the flyer whose pictures are in the folder `flying/angel`;
//! a game can bring more of them.

use std::sync::{Mutex, PoisonError};

use fio_entities::core_types::{helmets_of, HELMETS};
use fio_json::{Map, Value};
use fio_world::World;

use crate::session::PlaySession;

/// Every character: its name, and where its pictures are (a human monster's
/// variant, or a flying one's folder).
pub const CHARACTERS: [(&str, &str); 6] = [
    ("Marine", "<None>"),
    ("Brute", "variant1"),
    ("Hazmat", "hazmat"),
    ("Red flyer", FLYER),
    ("Blue flyer", FLYER),
    ("Angel", ANGEL),
];
pub const FLYER: &str = "flying";
pub const ANGEL: &str = "flying/angel";
/// What makes one a `Blue flyer`.
pub const BLUE: [u8; 3] = [33, 61, 255];
/// A new flying monster's colour, and of who is a `Flyer` without another
/// (owner). Those in maps without one are red or blue, by their variant.
pub const CHARCOAL: [u8; 3] = [64, 68, 75];
/// How the names begin of a flyer's pictures that always faces who looks at
/// it: `fly_1.png` and on, its wings' beat, and `fly_dead.png`.
pub const BEAT: &str = "fly_";
/// So many such flyers are known by name; more are plain ones.
const OWN_FLYERS: usize = 64;

/// The folder of such a flyer, kept for as long as Fio runs.
fn own_flyer(word: &str) -> &'static str {
    static KNOWN: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let folder = format!("{FLYER}/{word}");
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(k) = known.iter().find(|k| **k == folder) {
        return k;
    }
    if known.len() == OWN_FLYERS {
        return FLYER;
    }
    known.push(Box::leak(folder.into_boxed_str()));
    known[known.len() - 1]
}

/// Whether the pictures in this folder are of a flying monster.
pub fn is_flyers(variant: &str) -> bool {
    variant == FLYER || variant.starts_with("flying/")
}

/// Whether they are of one like the Angel: it always faces who looks at it.
pub fn is_own_flyers(variant: &str) -> bool {
    is_flyers(variant) && variant != FLYER
}
/// The property, for the first player.
pub const CHARACTER: &str = "character";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Character {
    pub variant: &'static str,
    /// `None`: the one it comes with.
    pub helmet: Option<&'static str>,
    /// The Marine's or Hazmat's suit, or a flyer; `None`: the usual colour.
    pub tint: Option<[u8; 3]>,
}

/// The property that says who the player at `place` is.
pub fn key(place: usize) -> String {
    match place {
        0 => CHARACTER.into(),
        n => format!("{CHARACTER}_{}", n + 1),
    }
}

fn plain(word: &str) -> String {
    word.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase()
}

/// `Player`, `Player 2`: as that player is in Settings; the player's place.
pub fn in_settings(text: &str) -> Option<usize> {
    let word = plain(text);
    match word.strip_prefix("player")? {
        "" => Some(0),
        n => n.parse::<usize>().ok()?.checked_sub(1),
    }
}

impl Character {
    /// `text` as a person writes it; `Err` for the word it does not know.
    pub fn read(text: &str) -> Result<Option<Character>, String> {
        let mut words = text.split(',').map(str::trim).filter(|w| !w.is_empty());
        let Some(name) = words.next() else {
            return Ok(None);
        };
        if in_settings(name).is_some() {
            return Ok(None);
        }
        // (A flyer of whatever colour comes after it.)
        let flyer = plain(name) == "flyer";
        let name = if flyer { "Red flyer" } else { name };
        let is = |c: &&(&str, &str)| plain(c.0) == plain(name);
        let variant = CHARACTERS
            .iter()
            .find(is)
            .ok_or_else(|| name.to_string())?
            .1;
        let mut who = Character {
            variant,
            helmet: None,
            tint: match plain(name).as_str() {
                "blueflyer" => Some(BLUE),
                _ => flyer.then_some(CHARCOAL),
            },
        };
        let mut coloured = false;
        for word in words {
            if let Some(hex) = word.strip_prefix('#').filter(|h| h.len() == 6) {
                let c = u32::from_str_radix(hex, 16).map_err(|_| word.to_string())?;
                who.tint = Some([(c >> 16) as u8, (c >> 8) as u8, c as u8]);
                coloured = true;
                continue;
            }
            let wanted = match plain(word).as_str() {
                "nohelmet" | "none" | "bare" => HELMETS[0].0,
                "helmet" | "variant1" => HELMETS[1].0,
                "hood" | "variant2" => HELMETS[2].0,
                own if who.flies() && !own.is_empty() => {
                    who.variant = own_flyer(own);
                    // (In its own colour, unless it is given one.)
                    who.tint = who.tint.filter(|_| coloured);
                    continue;
                }
                _ => return Err(word.into()),
            };
            // (One that he cannot wear he does not.)
            who.helmet = helmets_of(variant).iter().copied().find(|h| *h == wanted);
        }
        Ok(Some(who))
    }

    pub fn flies(&self) -> bool {
        is_flyers(self.variant)
    }
}

/// Who a Player Start says the player at `place` is; nobody it does not know.
pub fn of(start: &Map, place: usize) -> Option<Character> {
    let text = start.get(&key(place)).and_then(Value::as_str)?;
    Character::read(text).ok().flatten()
}

impl PlaySession {
    /// Who the map says the player at `place` is, as it is now.
    pub fn character(&self, world: &World, place: usize) -> Option<Character> {
        of(self.first_start(world)?, place)
    }

    /// Whether the player at `place` is a flyer: the map's, or in Settings
    /// where the map says `Player`.
    fn is_flyer(&self, world: &World, place: usize) -> bool {
        let Some(start) = self.first_start(world) else {
            return false;
        };
        let word = start.get(&key(place)).and_then(Value::as_str);
        match word.and_then(in_settings) {
            Some(p) => self.flyer_in_settings.get(p).is_some_and(|f| *f),
            None => of(start, place).is_some_and(|c| c.flies()),
        }
    }

    /// Those who are flyers fly, while they live, and shoot from their mouths.
    pub(crate) fn let_flyers_fly(&mut self, world: &World) {
        for place in 0..self.players.len() {
            let flies = self.is_flyer(world, place);
            let p = &mut self.players[place];
            p.body.flies = flies && !p.vitals.dead;
            p.arms.set_mouth(flies);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_is_read_as_a_person_writes_it() {
        let read = |t: &str| Character::read(t).unwrap().unwrap();
        let marine = Character {
            variant: "<None>",
            helmet: None,
            tint: None,
        };
        assert_eq!(Character::read(" "), Ok(None));
        assert_eq!(Character::read("Player 2"), Ok(None));
        assert_eq!(
            ["Player", "Player 2", "Brute"].map(in_settings),
            [Some(0), Some(1), None]
        );
        assert_eq!(read("marine"), marine);
        let red = Some([0xc6, 0x28, 0x28]);
        assert_eq!(
            read("Marine, #C62828, no helmet"),
            Character {
                helmet: Some("<None>"),
                tint: red,
                ..marine
            }
        );
        assert_eq!(read("Hazmat, helmet").helmet, None);
        assert_eq!(read("Hazmat, #c62828").tint, red);
        let flyer = read("Flyer, #c62828");
        assert!(flyer.flies() && flyer.tint == red);
        assert_eq!(read("Flyer").tint, Some(CHARCOAL));
        assert_eq!(read("Red flyer").tint, None);
        for (text, tint) in [
            ("Flyer, Angel", None),
            ("Angel", None),
            ("Angel, #c62828", red),
            ("Flyer, #c62828, angel", red),
            ("Flyer, Angel, #c62828", red),
        ] {
            let angel = read(text);
            assert_eq!((angel.variant, angel.tint), ("flying/angel", tint));
            assert!(angel.flies() && is_own_flyers(angel.variant));
        }
        for (text, flies) in [
            ("red flyer", true),
            ("Blue_Flyer", true),
            ("Brute, hood", false),
        ] {
            assert_eq!(read(text).flies(), flies, "{text}");
        }
        for (text, wrong) in [
            ("Ogre", "Ogre"),
            ("Marine, hat", "hat"),
            ("Marine, #12345g", "#12345g"),
        ] {
            assert_eq!(Character::read(text), Err(wrong.into()));
        }
    }
}

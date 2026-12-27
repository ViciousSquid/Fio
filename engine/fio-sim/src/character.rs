//! Who a player is, by the word of the map or its game: the primary Player
//! Start's `character`, and `character_2` for the second player. Empty: as
//! chosen in Settings. The same words say whom a GUI's button shows
//! ([`crate::gui::character_of`]).
//!
//! `Marine, No helmet, #c62828`: a name, then what is to differ, in any order.

use fio_entities::core_types::{helmets_of, HELMETS};
use fio_json::{Map, Value};
use fio_world::World;

use crate::session::PlaySession;

/// Every character: its name, and where its pictures are (a human monster's
/// variant, or a flying one's folder).
pub const CHARACTERS: [(&str, &str); 5] = [
    ("Marine", "<None>"),
    ("Brute", "variant1"),
    ("Hazmat", "hazmat"),
    ("Red flyer", RED_FLYER),
    ("Blue flyer", BLUE_FLYER),
];
pub const RED_FLYER: &str = "flying";
pub const BLUE_FLYER: &str = "flying/variant1";
/// A new flying monster's colour, and of who is a `Flyer` without another
/// (owner). Those in maps without one are red or blue, by their variant.
pub const CHARCOAL: [u8; 3] = [64, 68, 75];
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
            tint: flyer.then_some(CHARCOAL),
        };
        for word in words {
            if let Some(hex) = word.strip_prefix('#').filter(|h| h.len() == 6) {
                let c = u32::from_str_radix(hex, 16).map_err(|_| word.to_string())?;
                who.tint = Some([(c >> 16) as u8, (c >> 8) as u8, c as u8]);
                continue;
            }
            let wanted = match plain(word).as_str() {
                "nohelmet" | "none" | "bare" => HELMETS[0].0,
                "helmet" | "variant1" => HELMETS[1].0,
                "hood" | "variant2" => HELMETS[2].0,
                _ => return Err(word.into()),
            };
            // (One that he cannot wear he does not.)
            who.helmet = helmets_of(variant).iter().copied().find(|h| *h == wanted);
        }
        Ok(Some(who))
    }

    pub fn flies(&self) -> bool {
        matches!(self.variant, RED_FLYER | BLUE_FLYER)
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

//! Pictures of human monsters put together as they load (Rust only): the
//! other head on a body (`Helmet`), and the white suit made ready for its
//! colour.
//!
//! A head's folder (`helmet_none`, `helmet_variant1` or `helmet_variant2`,
//! beside the variant's own pictures) holds the top rows of each standing and shooting view, and whole
//! pictures for the rest that differ. The walking ones wear the standing
//! ones' heads, four rows higher on two of the steps, as their bodies are.
//!
//! The white suit's cloth is marked in its files by an alpha of 254. It is
//! loaded as magenta of the cloth's brightness, which the sprite shader turns
//! into the monster's colour: exact however the picture is filtered.
//!
//! The hazmat man has a white suit as well (`human/hazmat/white`), which he
//! wears once he is given a colour; without one he is as orange as ever. The
//! flying monsters, red and blue, are one white one (`flying/white`, owner)
//! in two colours, or in any other. Its lips are paler than the rest: each
//! step of alpha below 254, down to 246, is a tenth less of the colour.
//!
//! The Angel is a flyer of another kind (`flying/angel`; a game can bring more
//! of them, each in a folder of its name): one picture that always faces who
//! looks at it, `fly_1.png` and on for the beat of its wings, and
//! `fly_dead.png`. Its magenta takes the colour, and nothing else does.
//!
//! The default human is the man in that suit (owner): what is asked for as his
//! own picture, `human/<picture>`, is made of `human/custom`'s, in a helmet.
//! The files of that name are Python's green soldier, which it still draws.
//!
//! He wears a backpack; a player who looks like him does not (owner). The
//! views that would show it are in `human/custom/no_pack`, asked for as
//! `human/no_pack/<picture>`, their helmets' folders too.

use fio_entities::core_types::{helmets_of, HELMETS};
use fio_sim::character::{is_flyers, is_own_flyers, Character, ANGEL, BEAT, CHARCOAL, FLYER};
use fio_sim::entity_rows::WHITE_HAZMAT;
use image::RgbaImage;

const HUMAN: &str = "assets/sprites/monsters/human/";
const MONSTERS: &str = "assets/sprites/monsters/";
/// The folder of the default human, whose suit takes a colour.
const SUIT: &str = "custom";
/// His suit's colour until one is picked: the green soldier's.
pub const GREEN: [u8; 3] = [115, 195, 71];
/// The hazmat man's own, and the flying monsters': the red one's and the
/// blue one's.
pub const ORANGE: [u8; 3] = [255, 117, 20];
pub const RED: [u8; 3] = [255, 22, 18];
pub use fio_sim::character::BLUE;
/// The Angel's own, of pale silver.
pub const PALE: [u8; 3] = [153, 176, 186];
/// The most pictures in a beat of its wings, and how many a second.
const BEATS: usize = 32;
pub const BEAT_RATE: f64 = 14.0;
/// How bright its colour is at least.
const DARKEST: f32 = 0.5;
const CLOTH: u8 = 254;
/// The palest skin of a flying monster still marked as such.
const PALEST: u8 = 246;
/// The folder of the suit's views from behind without the backpack.
const NO_PACK: &str = "no_pack/";

/// Whether a picture is put together here rather than read as it is.
pub fn is_made(path: &str) -> bool {
    path.strip_prefix(HUMAN)
        .is_some_and(|p| head_folder(p).is_some())
        || (takes_colour(path) && own_flyer(path).is_none())
}

/// Whether a picture is of the suit that takes a colour.
pub fn takes_colour(path: &str) -> bool {
    own_colour(path).is_some()
}

/// The colour of a picture that takes one, until it is given another.
pub fn own_colour(path: &str) -> Option<[u8; 3]> {
    if own_flyer(path).is_some() {
        return Some(PALE);
    }
    if flyer(path).is_some() {
        return Some(RED);
    }
    let hazmat = path
        .strip_prefix(HUMAN)
        .and_then(|p| p.strip_prefix(WHITE_HAZMAT))
        .is_some_and(|p| p.starts_with('/'));
    if hazmat {
        return Some(ORANGE);
    }
    in_marines_suit(path).then_some(GREEN)
}

/// The file's name of a flying monster's own picture.
fn flyer(path: &str) -> Option<&str> {
    let (folder, name) = path.strip_prefix(MONSTERS)?.rsplit_once('/')?;
    (folder == FLYER).then_some(name)
}

/// The folder of an Angel, of one of its pictures.
pub fn own_flyer(path: &str) -> Option<&str> {
    let (folder, name) = path.strip_prefix(MONSTERS)?.rsplit_once('/')?;
    (is_own_flyers(folder) && name.starts_with(BEAT)).then_some(folder)
}

/// Whether whoever looks like `path` leaves nothing behind in Play: a dead
/// Angel (owner). (The editor shows its picture, to be seen and clicked.)
pub fn leaves_nothing(path: &str) -> bool {
    own_flyer(path).is_some() && path.ends_with("dead.png")
}

/// Its wings' beat, if `path` is the first picture of it: the others, as far
/// as `there` are any.
pub fn beat(path: &str, mut there: impl FnMut(&str) -> bool) -> Option<Vec<String>> {
    own_flyer(path)?;
    let folder = path.strip_suffix("1.png")?;
    let all = (1..=BEATS).map(|n| format!("{folder}{n}.png"));
    Some(all.take_while(|p| there(p)).collect())
}

/// Which of `pictures` a wing's beat is at, `time` seconds on; `phase`: not
/// all in step.
pub fn beat_at(pictures: usize, time: f64, phase: u32) -> usize {
    let at = (time * BEAT_RATE) as i64 + i64::from(phase) * 5;
    at.rem_euclid(pictures.max(1) as i64) as usize
}

/// The colour an Angel is seen in: nearly black it would
/// not be seen (owner).
pub fn seen_in(colour: [f32; 3]) -> [f32; 3] {
    let most = colour.iter().fold(0.0f32, |a, &c| a.max(c));
    match most < DARKEST {
        true => colour.map(|c| (c + DARKEST - most).min(1.0)),
        false => colour,
    }
}

fn in_marines_suit(path: &str) -> bool {
    path.strip_prefix(HUMAN)
        .map(|p| p.strip_prefix(NO_PACK).unwrap_or(p))
        .is_some_and(|p| {
            !p.contains('/') || HELMETS.iter().any(|h| p.split('/').next() == Some(h.1))
        })
}

fn head_folder(path: &str) -> Option<&'static str> {
    HELMETS
        .into_iter()
        .map(|h| h.1)
        .find(|h| path.split('/').rev().nth(1) == Some(h))
}

/// Where a picture comes from: the body's file, and the head's with how many
/// rows higher it sits.
#[derive(Debug, PartialEq)]
pub struct Parts {
    pub body: String,
    pub head: Option<(String, u32)>,
}

pub fn parts(path: &str) -> Parts {
    if let Some(name) = flyer(path) {
        return Parts {
            body: format!("{MONSTERS}{FLYER}/white/{name}"),
            head: None,
        };
    }
    if in_marines_suit(path) {
        let name = path.rsplit('/').next().unwrap_or(path);
        let folder = path
            .strip_prefix(HUMAN)
            .and_then(head_folder)
            .unwrap_or("helmet_variant1");
        let pack = if path[HUMAN.len()..].starts_with(NO_PACK) {
            NO_PACK
        } else {
            ""
        };
        // (His own head is bare.)
        if folder == "helmet_none" {
            return Parts {
                body: format!("{HUMAN}{SUIT}/{pack}{name}"),
                head: None,
            };
        }
        return of(&format!("{HUMAN}{SUIT}/{pack}{folder}/{name}"));
    }
    of(path)
}

fn of(path: &str) -> Parts {
    let Some(h) = path.strip_prefix(HUMAN).and_then(head_folder) else {
        return Parts {
            body: path.into(),
            head: None,
        };
    };
    let name = path.rsplit('/').next().unwrap_or(path);
    let folder = &path[..path.len() - name.len()];
    let body = format!("{}{name}", &folder[..folder.len() - h.len() - 1]);
    // `walk_<step>_<view>` and `shoot_walk_<step>_<view>`.
    let (still, walk) = match name.strip_prefix("shoot_") {
        Some(rest) if rest.starts_with("walk_") => ("shoot", rest),
        _ => ("idle", name),
    };
    let (head, up) = match walk.strip_prefix("walk_").and_then(|w| w.split_once('_')) {
        Some((step, view)) => (
            format!("{folder}{still}_{view}"),
            if matches!(step, "2" | "4") { 4 } else { 0 },
        ),
        None => (path.to_string(), 0),
    };
    Parts {
        body,
        head: Some((head, up)),
    }
}

/// The picture: `head` over the body's top rows (all of it, when it is as
/// tall), and the cloth keyed (`marks`: [`marks_of`]).
pub fn compose(body: &[u8], head: Option<(&[u8], u32)>, marks: Option<u8>) -> Option<RgbaImage> {
    let mut img = fio_sim::pictures::load(body).ok()?.into_rgba8();
    if let Some((head, up)) = head {
        let head = fio_sim::pictures::load(head).ok()?.into_rgba8();
        if head.height() == img.height() {
            img = head;
        } else if head.width() == img.width() {
            for (x, y, p) in head.enumerate_pixels() {
                if y >= up && y - up < img.height() {
                    img.put_pixel(x, y - up, *p);
                }
            }
        }
    }
    if let Some(palest) = marks {
        key_cloth(&mut img, palest);
    }
    Some(img)
}

/// The lowest alpha that marks what takes the colour in the files of a
/// picture; `None`: it takes none.
pub fn marks_of(path: &str) -> Option<u8> {
    // (An Angel's, as they are drawn, have the marks in their colours.)
    if own_flyer(path).is_some() {
        return None;
    }
    match flyer(path) {
        Some(_) => Some(PALEST),
        None => takes_colour(path).then_some(CLOTH),
    }
}

/// What a player looks like: a human monster's variant, the helmet on it and
/// the white suit's colour (Settings > Appearance).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub variant: &'static str,
    pub helmet: &'static str,
    pub tint: [u8; 3],
}

/// The monsters a player can be, too: (a human's variant as a map stores it,
/// or a flying one's folder; its name in the windows).
pub const CHARACTERS: [(&str, &str); 4] = [
    ("<None>", "Marine"),
    ("variant1", "Brute"),
    ("hazmat", "Hazmat"),
    (FLYER, "Flyer"),
];

/// Whom a flyer can be, by the folder of its pictures.
pub const FLYERS: [(&str, &str); 2] = [(FLYER, "Flyer"), (ANGEL, "Angel")];

/// The name a monster's variant goes by in the property editor.
pub fn variant_name<'a>(kind: &str, variant: &'a str) -> &'a str {
    if kind == "flying" {
        let which = usize::from(variant == fio_entities::core_types::ANGEL);
        return FLYERS[which].1;
    }
    let human = CHARACTERS
        .iter()
        .find(|c| kind == "human" && c.0 == variant);
    human.map_or(variant, |c| c.1)
}

impl Default for Look {
    fn default() -> Self {
        Look::new("", "", "")
    }
}

impl Look {
    /// The look named so; what a name does not know is the default one's.
    pub fn new(variant: &str, helmet: &str, tint: &str) -> Look {
        // (`custom` was the default's name for a day, bare-headed in white.)
        let (helmet, tint) = match variant.trim() {
            "custom" => (
                if helmet.is_empty() { "<None>" } else { helmet },
                if tint.is_empty() { "ffffff" } else { tint },
            ),
            _ => (helmet, tint),
        };
        let variant = CHARACTERS
            .iter()
            .chain(&FLYERS)
            .map(|c| c.0)
            .find(|c| *c == variant.trim())
            .unwrap_or(CHARACTERS[0].0);
        let can = helmets_of(variant);
        let helmet = can
            .iter()
            .find(|h| **h == helmet.trim())
            .or(can.first())
            .map_or("", |h| *h);
        let own = match variant {
            FLYER => CHARCOAL,
            ANGEL => PALE,
            _ => GREEN,
        };
        Look {
            variant,
            helmet,
            tint: hex(tint).unwrap_or(own),
        }
    }

    /// Who the map or its game says (`fio_sim::character`): without a colour
    /// of its own, in the usual one.
    pub fn of(who: &Character) -> Look {
        if who.flies() {
            let own = match who.variant {
                FLYER => RED,
                _ => PALE,
            };
            return Look {
                variant: who.variant,
                helmet: "",
                tint: who.tint.unwrap_or(own),
            };
        }
        let look = Look::new(who.variant, who.helmet.unwrap_or(""), "");
        Look {
            tint: who.tint.unwrap_or(look.tint),
            ..look
        }
        .in_white(who.tint)
    }

    /// The hazmat man in his white suit, if he is given a colour for it.
    fn in_white(self, colour: Option<[u8; 3]>) -> Look {
        match colour {
            Some(tint) if self.variant == "hazmat" => Look {
                variant: WHITE_HAZMAT,
                tint,
                ..self
            },
            _ => self,
        }
    }

    /// Which of [`CHARACTERS`] it is.
    pub fn who(&self) -> &'static str {
        match self.variant {
            WHITE_HAZMAT => "hazmat",
            v if is_flyers(v) => FLYER,
            v => v,
        }
    }

    /// The colour to choose from in Settings: what it is now, and whether it
    /// is the one it comes with. `None`: he takes none.
    pub fn suit(&self) -> Option<[u8; 3]> {
        match self.variant {
            "hazmat" => Some(ORANGE),
            _ => self.colour().map(|_| self.tint),
        }
    }

    /// By the word of a map; one it does not know is the default.
    pub fn named(text: &str) -> Look {
        Character::read(text)
            .ok()
            .flatten()
            .map_or_else(Look::default, |c| Look::of(&c))
    }

    /// The frame round it when it is chosen, if it has a colour to give one.
    pub fn mark(&self) -> Option<egui::Color32> {
        match self.variant {
            FLYER if self.tint == RED => Some(egui::Color32::from_rgb(215, 60, 50)),
            FLYER if self.tint == BLUE => Some(egui::Color32::from_rgb(60, 115, 225)),
            _ => (self.colour().is_some() && self.tint != GREEN).then(|| {
                let [r, g, b] = self.tint;
                egui::Color32::from_rgb(r, g, b)
            }),
        }
    }

    /// A flying monster's: it has no legs, no helmet and no suit.
    pub fn flies(&self) -> bool {
        is_flyers(self.variant)
    }

    /// An Angel, or one that a game brought: it always faces who looks at it.
    pub fn beats(&self) -> bool {
        is_own_flyers(self.variant)
    }

    /// The plain flyer instead of one whose pictures are not there.
    pub fn or_plain(self, there: impl FnOnce(&str) -> bool) -> Look {
        match self.beats() && !there(&self.picture("idle_1")) {
            true => Look {
                variant: FLYER,
                ..self
            },
            false => self,
        }
    }

    /// How many pictures there are of a beat of its wings.
    pub fn beat_of(&self, root: &std::path::Path) -> usize {
        let mut all = fio_sim::assets::Assets::new(root);
        beat(&self.picture("idle_1"), |p| all.exists(p)).map_or(0, |b| b.len())
    }

    /// The settings' keys for a player (0: the first), in `[Appearance]`.
    pub fn keys(player: usize) -> [&'static str; 5] {
        // (Each has a colour of its own: whoever chose Hazmat so far has the
        // marine's written beside him, and is orange.)
        if player == 0 {
            [
                "character",
                "helmet",
                "suit_colour",
                "hazmat_colour",
                "flyer_colour",
            ]
        } else {
            [
                "p2_character",
                "p2_helmet",
                "p2_suit_colour",
                "p2_hazmat_colour",
                "p2_flyer_colour",
            ]
        }
    }

    /// A player's, of the settings' five values. Player 1 is Hazmat until
    /// someone chooses (owner). The window's OK writes every value, so a
    /// Default without a helmet or a colour was never chosen: choosing him
    /// writes his helmet.
    pub fn of_player(player: usize, [v, h, t, white, skin]: [&str; 5]) -> Look {
        let none = |s: &str| s.trim().is_empty();
        let unchosen = none(v) || (v.trim() == CHARACTERS[0].0 && none(h) && none(t));
        let v = if player == 0 && unchosen { "hazmat" } else { v };
        let t = if is_flyers(v.trim()) { skin } else { t };
        Look::new(v, h, t).in_white(hex(white))
    }

    pub fn from_ini(text: &str, player: usize) -> Look {
        let v = Look::keys(player)
            .map(|k| crate::settings::get_ini(text, "Appearance", k).unwrap_or_default());
        Look::of_player(player, v.each_ref().map(String::as_str))
    }

    /// The path of one of the look's pictures.
    pub fn picture(&self, name: &str) -> String {
        if self.beats() {
            let dead = name.contains("dead");
            let beat = name.strip_prefix(BEAT).and_then(|n| n.split('_').next());
            let which = if dead { "dead" } else { beat.unwrap_or("1") };
            return format!("{MONSTERS}{}/{BEAT}{which}.png", self.variant);
        }
        if self.flies() {
            // It does not walk, and nothing is in its hands.
            let (top, rest) = name
                .strip_prefix("top_")
                .map_or(("", name), |r| ("top_", r));
            let view = rest
                .rsplit('_')
                .next()
                .filter(|v| top.is_empty() && v.parse::<u8>().is_ok());
            let does = ["dead", "shoot"]
                .into_iter()
                .find(|d| rest.contains(d))
                .unwrap_or("idle");
            let view = view.map(|v| format!("_{v}")).unwrap_or_default();
            return format!("{MONSTERS}{}/{top}{does}{view}.png", self.variant);
        }
        let mut p = HUMAN.to_string();
        if self.variant != "<None>" {
            p = p + self.variant + "/";
        } else if !name.starts_with("top_") && ["_4", "_5", "_6"].iter().any(|v| name.ends_with(v))
        {
            p += NO_PACK;
        }
        if self.helmet != helmets_of(self.who())[0] {
            if let Some(h) = HELMETS.iter().find(|h| h.0 == self.helmet) {
                p = p + h.1 + "/";
            }
        }
        p + name + ".png"
    }

    /// The suit's colour (0 to 1), for one that takes one.
    pub fn colour(&self) -> Option<[f32; 3]> {
        (self.variant == CHARACTERS[0].0 || self.variant == WHITE_HAZMAT || self.flies())
            .then(|| self.tint.map(|c| f32::from(c) / 255.0))
            .map(|c| if self.beats() { seen_in(c) } else { c })
    }

    /// The look from in front, `size` across and down, for a window: the
    /// whole figure, or only the head. `pose`: "idle", or a step ("walk_2").
    pub fn portrait(
        &self,
        root: &std::path::Path,
        pose: &str,
        size: [u32; 2],
        head_only: bool,
    ) -> Option<RgbaImage> {
        let mut img = self.image(root, &format!("{pose}_1"))?;
        if head_only {
            img = image::imageops::crop_imm(&img, 58, 0, 140, 130).to_image();
        }
        let [wide, high] = match self.flies() {
            true => [size[0], size[0] * img.height() / img.width().max(1)],
            false => size,
        };
        Some(image::imageops::resize(
            &img,
            wide,
            high,
            image::imageops::FilterType::Triangle,
        ))
    }

    /// One of the look's pictures, in its colour.
    pub fn image(&self, root: &std::path::Path, name: &str) -> Option<RgbaImage> {
        let path = self.picture(name);
        let from = parts(&path);
        let read = |p: &str| {
            let file = std::fs::read(root.join(p)).ok();
            file.or_else(|| fio_sim::assets::Assets::new(root).bytes(p))
        };
        let body = read(&from.body)?;
        let head = from.head.and_then(|(p, up)| Some((read(&p)?, up)));
        let mut img = compose(
            &body,
            head.as_ref().map(|(h, up)| (h.as_slice(), *up)),
            marks_of(&path),
        )?;
        if let Some(c) = self.colour() {
            for p in img.pixels_mut() {
                let [r, g, b, _] = p.0;
                let k = r.min(b).saturating_sub(g);
                p.0[0] = r - k;
                p.0[2] = b - k;
                for i in 0..3 {
                    p.0[i] = p.0[i].saturating_add((f32::from(k) * c[i]).round() as u8);
                }
            }
        }
        Some(img)
    }
}

/// `#c62828`, or without the `#`.
fn hex(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().trim_start_matches('#');
    let c = u32::from_str_radix(hex, 16)
        .ok()
        .filter(|_| hex.len() == 6)?;
    Some([(c >> 16) as u8, (c >> 8) as u8, c as u8])
}

fn key_cloth(img: &mut RgbaImage, palest: u8) {
    for p in img.pixels_mut() {
        let [r, g, b, a] = p.0;
        p.0 = if (palest..=CLOTH).contains(&a) {
            [r, (u32::from(r) * u32::from(CLOTH - a) / 10) as u8, r, 255]
        } else {
            [r, g.max(r.min(b)), b, a]
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walking_picture_wears_the_standing_ones_head() {
        let p = parts("assets/sprites/monsters/human/hazmat/helmet_none/walk_2_7.png");
        assert_eq!(p.body, "assets/sprites/monsters/human/hazmat/walk_2_7.png");
        assert_eq!(
            p.head,
            Some((
                "assets/sprites/monsters/human/hazmat/helmet_none/idle_7.png".into(),
                4
            ))
        );
        // The default is the man in the suit, with a helmet on.
        let p = parts("assets/sprites/monsters/human/walk_2_7.png");
        assert_eq!(p.body, "assets/sprites/monsters/human/custom/walk_2_7.png");
        assert_eq!(
            p.head,
            Some((
                "assets/sprites/monsters/human/custom/helmet_variant1/idle_7.png".into(),
                4
            ))
        );
        let p = parts("assets/sprites/monsters/human/helmet_none/shoot_walk_3_1.png");
        assert_eq!(
            (p.body.as_str(), p.head),
            (
                "assets/sprites/monsters/human/custom/shoot_walk_3_1.png",
                None
            )
        );
        let own = "assets/sprites/monsters/human/helmet_variant2/top_walk_2.png";
        let head = "assets/sprites/monsters/human/custom/helmet_variant2/top_walk_2.png";
        assert_eq!(parts(own).head, Some((head.into(), 0)));
        assert!(!takes_colour(
            "assets/sprites/monsters/human/variant1/idle_1.png"
        ));
        assert!(is_made(own) && takes_colour(own));
        assert!(!is_made("assets/sprites/monsters/human/hazmat/idle_1.png"));
    }

    /// The Angel is one picture from everywhere, its wings beat, it takes any
    /// colour and is never too dark to be seen.
    #[test]
    fn the_angel_beats_its_wings_and_takes_any_colour() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let angel = Look::named("Flyer, Angel");
        assert_eq!(
            (angel.variant, angel.tint, angel.who()),
            (ANGEL, PALE, FLYER)
        );
        assert!(angel.flies() && angel.beats() && angel.beat_of(&root) == 16);
        let first = angel.picture("idle_1");
        assert_eq!(first, "assets/sprites/monsters/flying/angel/fly_1.png");
        assert_eq!(angel.picture("shoot_7"), first);
        assert!(angel.picture("dead").ends_with("angel/fly_dead.png"));
        assert_eq!((is_made(&first), own_colour(&first)), (false, Some(PALE)));
        let beat = beat(&first, |p| root.join(p).is_file()).unwrap();
        assert_eq!(beat_at(16, 0.0, 0), beat_at(16, 16.0 / BEAT_RATE + 1e-6, 0));
        assert!(beat[15].ends_with("fly_16.png") && beat_at(16, 5.0 / BEAT_RATE + 1e-6, 0) == 5);
        // Charcoal on it is a grey that can be seen; red stays red.
        let charcoal = Look {
            tint: CHARCOAL,
            ..angel
        }
        .colour()
        .unwrap();
        assert!(
            charcoal.iter().all(|c| *c > 0.45 && *c < 0.55),
            "{charcoal:?}"
        );
        let red = Look { tint: RED, ..angel };
        assert_eq!(red.colour().unwrap()[0], f32::from(RED[0]) / 255.0);
        // As a player chooses it, in its own colour or another; and one whose
        // pictures are not there is the plain flyer.
        let of = |skin| Look::of_player(0, [ANGEL, "", "", "", skin]);
        assert_eq!(
            (of("").tint, of("#336699").tint),
            (PALE, [0x33, 0x66, 0x99])
        );
        assert_eq!(angel.or_plain(|_| false).variant, FLYER);
        assert_eq!(angel.or_plain(|_| true), angel);
        // Its eye keeps its colour whatever it is given.
        let at = |look: Look| {
            let p = look.portrait(&root, "fly_1", [256, 176], false).unwrap();
            (
                *p.get_pixel(p.width() / 2, p.height() / 2),
                *p.get_pixel(p.width() / 5, p.height() / 2),
            )
        };
        let (plain, dyed) = (at(angel), at(red));
        assert_eq!(plain.0, dyed.0);
        // Its wings do not: in a team's colour they are that colour, and so
        // they are as a game's menu asks for it.
        let menu = at(Look::named("Angel, #d73c32"));
        for (name, wing) in [("red", dyed.1), ("menu", menu.1)] {
            let [r, g, b, _] = wing.0;
            assert!(
                r > g.saturating_add(60) && r > b.saturating_add(60),
                "{name}: {wing:?}"
            );
        }
    }

    /// Red and blue are one white monster, and the hazmat man has a white
    /// suit for when he is given a colour.
    #[test]
    fn one_white_flyer_and_a_white_hazmat_suit() {
        let at = "assets/sprites/monsters";
        let p = format!("{at}/flying/top_idle.png");
        assert!(is_made(&p));
        assert_eq!(own_colour(&p), Some(RED));
        assert_eq!(parts(&p).body, format!("{at}/flying/white/top_idle.png"));
        assert_eq!(marks_of(&p), Some(PALEST));
        for other in [
            "flying/white/idle.png",
            "projectile.png",
            "human/hazmat/idle.png",
        ] {
            assert!(!is_made(&format!("{at}/{other}")), "{other}");
        }
        let look = Look::named("Hazmat, #3c73e1");
        assert_eq!(
            (look.variant, look.who(), look.helmet),
            (WHITE_HAZMAT, "hazmat", "variant2")
        );
        assert_eq!(look.suit(), Some([0x3c, 0x73, 0xe1]));
        let p = look.picture("walk_2_5");
        assert_eq!(p, format!("{at}/human/hazmat/white/walk_2_5.png"));
        assert_eq!((parts(&p).body, own_colour(&p)), (p.clone(), Some(ORANGE)));
        // Without one he is as he was.
        let plain = Look::named("Hazmat");
        assert_eq!(
            (plain.variant, plain.colour(), plain.suit()),
            ("hazmat", None, Some(ORANGE))
        );
        assert_eq!(Look::named("Flyer, #8020c0").tint, [0x80, 0x20, 0xc0]);
        assert_eq!(Look::named("Blue flyer").tint, BLUE);
        // In Settings it is charcoal until it is given another (owner).
        let ini = "[Appearance]\ncharacter = flying\nhelmet = \nsuit_colour = #73c347\n";
        assert_eq!(Look::from_ini(ini, 0), Look::named("Flyer"));
        assert_eq!(Look::from_ini(ini, 0).suit(), Some(CHARCOAL));
        let ini = format!("{ini}flyer_colour = #8020c0\n");
        assert_eq!(Look::from_ini(&ini, 0).tint, [0x80, 0x20, 0xc0]);
        // The marine's colour, written beside him, is not his.
        let ini = "[Appearance]\ncharacter = hazmat\nsuit_colour = #73c347\n";
        assert_eq!(Look::from_ini(ini, 0).variant, "hazmat");
        let ini = format!("{ini}hazmat_colour = #ffffff\n");
        assert_eq!(
            (
                Look::from_ini(&ini, 0).variant,
                Look::from_ini(&ini, 0).tint
            ),
            (WHITE_HAZMAT, [255; 3])
        );
    }

    /// The colours a flying monster and the white suit take are in the
    /// files: all of the body, none of the horns, and nothing else marked.
    #[test]
    fn the_white_pictures_are_marked_for_their_colour() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let share = |path: &str| {
            let p = format!("{MONSTERS}{path}");
            let file = std::fs::read(root.join(parts(&p).body)).unwrap();
            let img = compose(&file, None, marks_of(&p)).unwrap();
            let (mut all, mut some) = (0.0f32, 0.0f32);
            for p in img.pixels().filter(|p| p.0[3] > 200) {
                all += 1.0;
                some += f32::from(p.0[0].min(p.0[2]) > p.0[1]);
            }
            some / all
        };
        for n in [
            "idle_1", "idle_3", "idle_5", "shoot_1", "shoot_7", "top_idle", "idle", "shoot",
        ] {
            let s = share(&format!("flying/{n}.png"));
            assert!((0.5..0.98).contains(&s), "flyer {n}: {s}");
        }
        for n in [
            "idle_1",
            "idle_5",
            "shoot_2",
            "walk_2_3",
            "shoot_walk_4_8",
            "top_idle",
            "top_pistol_walk_1",
        ] {
            let s = share(&format!("human/hazmat/white/{n}.png"));
            assert!((0.35..0.95).contains(&s), "hazmat {n}: {s}");
        }
    }

    /// A player in the suit has no backpack; a monster in it has.
    #[test]
    fn a_player_has_no_backpack() {
        let at = "assets/sprites/monsters/human";
        let p = parts(&Look::default().picture("walk_2_5"));
        assert_eq!(p.body, format!("{at}/custom/no_pack/walk_2_5.png"));
        assert_eq!(
            p.head,
            Some((format!("{at}/custom/no_pack/helmet_variant1/idle_5.png"), 4))
        );
        let bare = Look::new("", "<None>", "").picture("shoot_4");
        assert!(is_made(&bare) && takes_colour(&bare));
        assert_eq!(
            parts(&bare),
            Parts {
                body: format!("{at}/custom/no_pack/shoot_4.png"),
                head: None
            }
        );
        assert_eq!(
            parts(&format!("{at}/walk_2_5.png")).body,
            format!("{at}/custom/walk_2_5.png")
        );
        for (name, look) in [("idle_1", ""), ("top_walk_4", ""), ("idle_5", "hazmat")] {
            assert!(
                !Look::new(look, "", "").picture(name).contains("no_pack"),
                "{name}"
            );
        }
    }

    /// Every look a player can choose has all its pictures.
    #[test]
    fn every_look_is_drawn() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut looks = 0;
        for (variant, _) in CHARACTERS {
            for helmet in helmets_of(variant) {
                looks += 1;
                let look = Look::new(variant, helmet, "#336699");
                assert_eq!((look.variant, look.helmet), (variant, *helmet));
                assert!(look.portrait(&root, "idle", [64, 96], false).is_some());
                for n in 1..=4 {
                    assert!(look
                        .portrait(&root, &format!("walk_{n}"), [64, 96], false)
                        .is_some());
                }
                let still = |v: u8, pose: &str| format!("{pose}_{v}");
                let views = (1..=8).flat_map(|v| {
                    [
                        still(v, "idle"),
                        still(v, "shoot"),
                        still(v, "walk_2"),
                        still(v, "shoot_walk_4"),
                    ]
                });
                for name in views.chain(
                    [
                        "dead",
                        "top_idle",
                        "top_shoot",
                        "top_walk_3",
                        "top_shoot_walk_1",
                    ]
                    .map(String::from),
                ) {
                    let p = parts(&look.picture(&name));
                    assert!(root.join(&p.body).is_file(), "{}", p.body);
                    if let Some((h, _)) = p.head.filter(|_| name != "dead") {
                        assert!(root.join(&h).is_file(), "{h}");
                    }
                }
            }
        }
        assert_eq!(looks, 7);
        // The hazmat man never wears the soldier's helmet, nor none.
        assert_eq!(Look::new("hazmat", "<None>", "").helmet, "variant2");
        assert_eq!(Look::new("hazmat", "variant1", "").helmet, "variant2");
        let ini =
            "[Appearance]\ncharacter = custom\nsuit_colour = #0080ff\np2_character = nobody\n";
        assert_eq!(Look::from_ini(ini, 0).tint, [0, 128, 255]);
        assert_eq!(
            (
                Look::from_ini(ini, 0).variant,
                Look::from_ini(ini, 0).helmet
            ),
            ("<None>", "<None>")
        );
        assert_eq!(Look::from_ini(ini, 1), Look::default());
        assert_eq!(Look::default().tint, GREEN);
    }

    #[test]
    fn player_1_is_hazmat_until_someone_chooses() {
        let who = |ini: &str, p| Look::from_ini(&format!("[Appearance]\n{ini}"), p).variant;
        assert_eq!((who("", 0), who("", 1)), ("hazmat", "<None>"));
        // Written by OK, not chosen; then chosen, by his helmet or his colour.
        assert_eq!(
            who("character = <None>\nhelmet = \nsuit_colour = \n", 0),
            "hazmat"
        );
        assert_eq!(who("character = <None>\nhelmet = variant1\n", 0), "<None>");
        assert_eq!(
            who("character = <None>\nsuit_colour = #0080ff\n", 0),
            "<None>"
        );
        assert_eq!(who("character = variant1\n", 0), "variant1");
        assert_eq!(who("p2_character = <None>\n", 1), "<None>");
    }

    #[test]
    fn a_head_goes_on_and_only_cloth_is_keyed() {
        let png = |w, h, f: &dyn Fn(u32) -> [u8; 4]| {
            let img = RgbaImage::from_fn(w, h, |_, y| image::Rgba(f(y)));
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let body = png(2, 8, &|_| [200, 200, 200, 254]);
        let head = png(2, 4, &|y| [90, 60, 80, if y == 3 { 254 } else { 255 }]);
        let made = compose(&body, Some((&head, 1)), Some(CLOTH)).unwrap();
        let at = |y| made.get_pixel(0, y).0;
        assert_eq!(at(0), [90, 80, 80, 255]); // not cloth: no magenta left in it
        assert_eq!(at(2), [90, 0, 90, 255]);
        assert_eq!(at(3), [200, 0, 200, 255]);
        // Pale skin takes less of it.
        let pale = png(1, 1, &|_| [200, 200, 200, 249]);
        assert_eq!(
            compose(&pale, None, Some(PALEST))
                .unwrap()
                .get_pixel(0, 0)
                .0,
            [200, 100, 200, 255]
        );
        assert_eq!(
            compose(&pale, None, Some(CLOTH)).unwrap().get_pixel(0, 0).0[3],
            249
        );
    }
}

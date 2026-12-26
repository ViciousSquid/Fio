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
//! The default human is the man in that suit (owner): what is asked for as his
//! own picture, `human/<picture>`, is made of `human/custom`'s, in a helmet.
//! The files of that name are Python's green soldier, which it still draws.
//!
//! He wears a backpack; a player who looks like him does not (owner). The
//! views that would show it are in `human/custom/no_pack`, asked for as
//! `human/no_pack/<picture>`, their helmets' folders too.

use fio_entities::core_types::{helmets_of, HELMETS};
use fio_sim::character::{Character, BLUE_FLYER, RED_FLYER};
use image::RgbaImage;

const HUMAN: &str = "assets/sprites/monsters/human/";
const MONSTERS: &str = "assets/sprites/monsters/";
/// The folder of the default human, whose suit takes a colour.
const SUIT: &str = "custom";
/// His suit's colour until one is picked: the green soldier's.
pub const GREEN: [u8; 3] = [115, 195, 71];
const CLOTH: u8 = 254;
/// The folder of the suit's views from behind without the backpack.
const NO_PACK: &str = "no_pack/";

/// Whether a picture is put together here rather than read as it is.
pub fn is_made(path: &str) -> bool {
    path.strip_prefix(HUMAN)
        .is_some_and(|p| takes_colour(path) || head_folder(p).is_some())
}

/// Whether a picture is of the suit that takes a colour.
pub fn takes_colour(path: &str) -> bool {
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
    if takes_colour(path) {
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
/// tall), and the cloth keyed.
pub fn compose(body: &[u8], head: Option<(&[u8], u32)>, colour: bool) -> Option<RgbaImage> {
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
    if colour {
        key_cloth(&mut img);
    }
    Some(img)
}

/// What a player looks like: a human monster's variant, the helmet on it and
/// the white suit's colour (Settings > Appearance).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub variant: &'static str,
    pub helmet: &'static str,
    pub tint: [u8; 3],
}

/// The human monsters a player can be, too: (the variant as a map stores it,
/// its name in the windows).
pub const CHARACTERS: [(&str, &str); 3] = [
    ("<None>", "Marine"),
    ("variant1", "Brute"),
    ("hazmat", "Hazmat"),
];

/// The name a monster's variant goes by in the property editor.
pub fn variant_name<'a>(kind: &str, variant: &'a str) -> &'a str {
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
            .map(|c| c.0)
            .find(|c| *c == variant.trim())
            .unwrap_or(CHARACTERS[0].0);
        let can = helmets_of(variant);
        let helmet = can
            .iter()
            .copied()
            .find(|h| *h == helmet.trim())
            .unwrap_or(can[0]);
        let hex = tint.trim().trim_start_matches('#');
        let rgb = (hex.len() == 6)
            .then(|| u32::from_str_radix(hex, 16).ok())
            .flatten();
        Look {
            variant,
            helmet,
            tint: rgb.map_or(GREEN, |c| [(c >> 16) as u8, (c >> 8) as u8, c as u8]),
        }
    }

    /// Who the map or its game says (`fio_sim::character`): a Marine's suit
    /// without a colour of its own is the usual one.
    pub fn of(who: &Character) -> Look {
        if who.flies() {
            return Look {
                variant: who.variant,
                helmet: "",
                tint: GREEN,
            };
        }
        let look = Look::new(who.variant, who.helmet.unwrap_or(""), "");
        Look {
            tint: who.tint.unwrap_or(look.tint),
            ..look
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
            RED_FLYER => Some(egui::Color32::from_rgb(215, 60, 50)),
            BLUE_FLYER => Some(egui::Color32::from_rgb(60, 115, 225)),
            _ => (self.colour().is_some() && self.tint != GREEN).then(|| {
                let [r, g, b] = self.tint;
                egui::Color32::from_rgb(r, g, b)
            }),
        }
    }

    /// A flying monster's: it has no legs, no helmet and no suit.
    pub fn flies(&self) -> bool {
        matches!(self.variant, RED_FLYER | BLUE_FLYER)
    }

    /// The settings' keys for a player (0: the first), in `[Appearance]`.
    pub fn keys(player: usize) -> [&'static str; 3] {
        if player == 0 {
            ["character", "helmet", "suit_colour"]
        } else {
            ["p2_character", "p2_helmet", "p2_suit_colour"]
        }
    }

    /// A player's, of the settings' three values. Player 1 is Hazmat until
    /// someone chooses (owner). The window's OK writes every value, so a
    /// Default without a helmet or a colour was never chosen: choosing him
    /// writes his helmet.
    pub fn of_player(player: usize, [v, h, t]: [&str; 3]) -> Look {
        let none = |s: &str| s.trim().is_empty();
        let unchosen = none(v) || (v.trim() == CHARACTERS[0].0 && none(h) && none(t));
        Look::new(if player == 0 && unchosen { "hazmat" } else { v }, h, t)
    }

    pub fn from_ini(text: &str, player: usize) -> Look {
        let [v, h, t] = Look::keys(player)
            .map(|k| crate::settings::get_ini(text, "Appearance", k).unwrap_or_default());
        Look::of_player(player, [&v, &h, &t])
    }

    /// The path of one of the look's pictures.
    pub fn picture(&self, name: &str) -> String {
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
        if self.helmet != helmets_of(self.variant)[0] {
            if let Some(h) = HELMETS.iter().find(|h| h.0 == self.helmet) {
                p = p + h.1 + "/";
            }
        }
        p + name + ".png"
    }

    /// The suit's colour (0 to 1), for one that takes one.
    pub fn colour(&self) -> Option<[f32; 3]> {
        (self.variant == CHARACTERS[0].0).then(|| self.tint.map(|c| f32::from(c) / 255.0))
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
        let path = self.picture(&format!("{pose}_1"));
        let from = parts(&path);
        let body = std::fs::read(root.join(&from.body)).ok()?;
        let head = from
            .head
            .and_then(|(p, up)| Some((std::fs::read(root.join(p)).ok()?, up)));
        let colour = takes_colour(&path);
        let mut img = compose(
            &body,
            head.as_ref().map(|(h, up)| (h.as_slice(), *up)),
            colour,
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
        if head_only {
            img = image::imageops::crop_imm(&img, 58, 0, 140, 130).to_image();
        }
        let [wide, high] = if self.flies() { [size[0]; 2] } else { size };
        Some(image::imageops::resize(
            &img,
            wide,
            high,
            image::imageops::FilterType::Triangle,
        ))
    }
}

fn key_cloth(img: &mut RgbaImage) {
    for p in img.pixels_mut() {
        let [r, g, b, a] = p.0;
        p.0 = if a == CLOTH {
            [r, 0, r, 255]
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
        assert!(!is_made("assets/sprites/monsters/flying/idle_1.png"));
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
        let made = compose(&body, Some((&head, 1)), true).unwrap();
        let at = |y| made.get_pixel(0, y).0;
        assert_eq!(at(0), [90, 80, 80, 255]); // not cloth: no magenta left in it
        assert_eq!(at(2), [90, 0, 90, 255]);
        assert_eq!(at(3), [200, 0, 200, 255]);
    }
}

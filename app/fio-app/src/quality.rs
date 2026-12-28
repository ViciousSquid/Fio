//! How much the renderer draws. There is one renderer; what it draws, how
//! finely and how it lights it follows from one level, [`Quality`], and from
//! the rows of `graphics.rs`, each of which can be set by hand besides.
//!
//! Automatic goes by the machine (`machine.rs`). A level is no more than a
//! column of the rows' values ([`crate::graphics::Row::auto`]): nothing asks
//! which level it is where it draws.
//!
//! [`Lighting`] is one of those rows. Full is physically based (sun, sky,
//! HDR). Simple is what a card that is slow, or that has too little for the
//! full one's shaders (`card::FULL_LIGHTING`), draws with; it is also what
//! draws while the full one is being made, and when that fails.

use std::sync::Mutex;

/// `[Renderer] quality`; missing or `auto`: [`Quality::automatic`].
pub const KEY: &str = "quality";
/// What it was before there were levels, read where there is no [`KEY`].
pub const LOW_POWER_KEY: &str = "lowpower_mode";

/// How much is drawn: a column of the rows' values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Quality {
    Low,
    Medium,
    /// The whole picture, as maps are made to be seen.
    #[default]
    High,
    /// Finer than that: never chosen by Fio.
    Ultra,
}

/// The levels, the least first, as the boxes list them.
pub const LEVELS: [Quality; 4] = [Quality::Low, Quality::Medium, Quality::High, Quality::Ultra];

impl Quality {
    pub const fn name(self) -> &'static str {
        match self {
            Quality::Low => "Low",
            Quality::Medium => "Medium",
            Quality::High => "High",
            Quality::Ultra => "Ultra",
        }
    }

    /// As settings.ini holds it.
    pub const fn stored(self) -> &'static str {
        match self {
            Quality::Low => "low",
            Quality::Medium => "medium",
            Quality::High => "high",
            Quality::Ultra => "ultra",
        }
    }

    /// The level `word` names, in any case; None is Automatic, or no word.
    pub fn parse(word: &str) -> Option<Quality> {
        let word = word.trim();
        LEVELS
            .into_iter()
            .find(|q| q.stored().eq_ignore_ascii_case(word))
    }

    /// The next one, round to the first after the last (F11).
    pub fn next(self) -> Quality {
        LEVELS[(self as usize + 1) % LEVELS.len()]
    }

    /// The one `up` or down, the ends staying where they are.
    pub fn step(self, up: bool) -> Quality {
        let at = self as usize;
        LEVELS[if up {
            (at + 1).min(LEVELS.len() - 1)
        } else {
            at.saturating_sub(1)
        }]
    }

    /// This machine's, as well as is known by now.
    pub fn automatic() -> Quality {
        crate::machine::low_power().suits
    }
}

/// What settings.ini's `text` asks for; None: Automatic. A file from before
/// the levels says it by `lowpower_mode`. (Its `renderer` is not read: the
/// file Fio came with had `Classic` in it, whoever chose nothing.)
pub fn asked(text: &str) -> Option<Quality> {
    let get = |key| crate::settings::get_ini(text, crate::graphics::SECTION, key);
    match get(KEY) {
        Some(word) => Quality::parse(&word),
        None => {
            let low = get(LOW_POWER_KEY).as_deref().and_then(low_power_word)?;
            Some(if low { Quality::Low } else { Quality::High })
        }
    }
}

fn low_power_word(word: &str) -> Option<bool> {
    crate::settings::parse_bool(word)
}

/// `text` with `asked` as its level, and the key it had before gone quiet.
pub fn set(text: &str, asked: Option<Quality>) -> String {
    use crate::graphics::{AUTO, SECTION};
    let word = asked.map_or(AUTO, Quality::stored);
    let out = crate::settings::set_ini(text, SECTION, KEY, word);
    match crate::settings::get_ini(&out, SECTION, LOW_POWER_KEY) {
        Some(_) => crate::settings::set_ini(&out, SECTION, LOW_POWER_KEY, AUTO),
        None => out,
    }
}

/// What a run was started with (`--quality`, `--lighting`): in effect till
/// the user chooses otherwise, and never in settings.ini.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ThisRun {
    pub quality: Option<Quality>,
    pub lighting: Option<Lighting>,
}

impl ThisRun {
    /// settings.ini's `text` as this run takes it.
    pub fn over(&self, text: String) -> String {
        let text = match self.quality {
            Some(q) => set(&text, Some(q)),
            None => text,
        };
        match self.lighting {
            Some(l) => {
                let word = l.name().to_lowercase();
                crate::settings::set_ini(&text, crate::graphics::SECTION, "lighting", &word)
            }
            None => text,
        }
    }
}

/// How the 3D view is lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Lighting {
    /// Display colours, times the lamps' light.
    #[default]
    Simple,
    /// Physically based: sun, sky, materials, HDR and what finishes it.
    Full,
}

impl Lighting {
    pub const fn name(self) -> &'static str {
        match self {
            Lighting::Simple => "Simple",
            Lighting::Full => "Full",
        }
    }

    /// `simple` or `full`.
    pub fn parse(word: &str) -> Option<Lighting> {
        [Lighting::Simple, Lighting::Full]
            .into_iter()
            .find(|l| l.name().eq_ignore_ascii_case(word.trim()))
    }
}

/// `--renderer`'s names, which scripts still give: how each of the two
/// renderers there were lit the view.
pub fn lighting_of_renderer(name: &str) -> Lighting {
    match name.trim().to_lowercase().replace('-', "_").as_str() {
        "advanced" | "hd_high" | "hd" | "hdhigh" => Lighting::Full,
        _ => Lighting::Simple,
    }
}

/// Why full lighting cannot run on this computer's graphics card, once that
/// is known.
static NOT_HERE: Mutex<Option<String>> = Mutex::new(None);

/// The card is known (`Card::open`): what of its needs it does not meet
/// (`card::FULL_LIGHTING`).
pub fn set_full_here(unmet: Option<String>) {
    *NOT_HERE.lock().unwrap_or_else(|e| e.into_inner()) = unmet;
}

/// `lighting`, or simple where this computer's card can do no other.
pub fn possible(lighting: Lighting) -> Lighting {
    match full_here() {
        Ok(()) => lighting,
        Err(_) => Lighting::Simple,
    }
}

/// Whether this computer can draw with full lighting, or why not in a
/// sentence. (Before the card is opened: that it can.)
pub fn full_here() -> Result<(), String> {
    match &*NOT_HERE.lock().unwrap_or_else(|e| e.into_inner()) {
        None => Ok(()),
        Some(why) => Err(not_here(why)),
    }
}

/// `why` (what of its needs is not met) as that sentence.
pub fn not_here(why: &str) -> String {
    format!("This graphics card cannot draw full lighting: {why}. Simple lighting is used.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::get_ini;

    #[test]
    fn a_level_is_read_as_it_is_written() {
        for q in LEVELS {
            assert_eq!(asked(&set("", Some(q))), Some(q));
            assert_eq!(Quality::parse(&q.name().to_uppercase()), Some(q));
        }
        for text in [
            "",
            "[Renderer]\nquality = auto\n",
            "[Renderer]\nquality = x\n",
        ] {
            assert_eq!(asked(text), None, "{text:?}");
        }
        assert_eq!(Quality::Ultra.next(), Quality::Low);
        assert_eq!(Quality::Ultra.step(true), Quality::Ultra);
        assert_eq!(Quality::Low.step(false), Quality::Low);
        assert_eq!(Quality::Medium.step(true), Quality::High);
    }

    /// Files from when there were two renderers: the choice between them is
    /// not read, Low-power Mode is, until a level is chosen.
    #[test]
    fn older_files() {
        for name in ["Classic", "Advanced", "HD_High"] {
            assert_eq!(asked(&format!("[Renderer]\nrenderer = {name}\n")), None);
        }
        let low = "[Renderer]\nrenderer = Classic\nlowpower_mode = True\n";
        assert_eq!(asked(low), Some(Quality::Low));
        assert_eq!(asked(&low.replace("True", "False")), Some(Quality::High));
        assert_eq!(asked(&low.replace("True", "auto")), None);
        // Automatic chosen anew is Automatic, whatever stood there.
        let now = set(low, None);
        assert_eq!(asked(&now), None);
        let was = get_ini(&now, "Renderer", LOW_POWER_KEY);
        assert_eq!(was.as_deref(), Some("auto"));
        assert_eq!(get_ini(&set("", None), "Renderer", LOW_POWER_KEY), None);
        assert_eq!(lighting_of_renderer(" hd-high "), Lighting::Full);
        assert_eq!(lighting_of_renderer("Forward"), Lighting::Simple);
        let run = ThisRun {
            quality: Some(Quality::High),
            lighting: Some(Lighting::Simple),
        };
        let g = crate::graphics::Graphics::read_on(&run.over(low.into()), Quality::Low);
        assert_eq!(g.lighting(), Lighting::Simple);
        assert_eq!(g.get(crate::graphics::Knob::RenderScale), 100.0);
        assert_eq!(ThisRun::default().over(low.into()), low);
    }
}

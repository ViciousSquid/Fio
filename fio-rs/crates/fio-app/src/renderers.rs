//! The two renderers and how settings name them (`engine/hd_graphics.py`:
//! `RENDERERS`, `normalise_renderer`, `renderer_from`, `RENDERER_LABELS`).
//! Python's HD_High is called Advanced here (the owner's name for it);
//! settings written by Python, or before the rename, still read as it.
//! View > Renderer and the banner of Settings > Advanced
//! choose between them; the 3D view switches at once (no restart), in the
//! editor and in Play.

use std::sync::Mutex;

/// Classic (Python's `ForwardRenderer`) or Advanced (`HDHighRenderer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Renderer {
    #[default]
    Classic,
    Advanced,
}

/// The renderers in the order the boxes list them.
pub const RENDERERS: [Renderer; 2] = [Renderer::Classic, Renderer::Advanced];

impl Renderer {
    /// The name people use, and `[Renderer] renderer` stores.
    pub const fn name(self) -> &'static str {
        match self {
            Renderer::Classic => "Classic",
            Renderer::Advanced => "Advanced",
        }
    }

    /// How Settings describes it (`RENDERER_LABELS`).
    pub fn label(self) -> &'static str {
        match self {
            Renderer::Classic => "Classic (Forward renderer, low-power targets)",
            Renderer::Advanced => "Advanced (Forward+ with advanced lighting)",
        }
    }

    /// The next in the box, round to the first after the last (F11,
    /// `cycle_renderer`).
    pub fn next(self) -> Renderer {
        let i = RENDERERS.iter().position(|&r| r == self).unwrap_or(0);
        RENDERERS[(i + 1) % RENDERERS.len()]
    }
}

/// Why Advanced cannot run on this computer's graphics card, once that is
/// known.
static NOT_HERE: Mutex<Option<String>> = Mutex::new(None);

/// The card is known (`Card::open`): what of Advanced's needs it does not
/// meet (`card::ADVANCED`).
pub fn set_advanced_here(unmet: Option<String>) {
    *NOT_HERE.lock().unwrap_or_else(|e| e.into_inner()) = unmet;
}

/// Whether Advanced can run on this computer's graphics card, or why not, as
/// a sentence for people. Whoever offers Advanced asks this (menus, F11,
/// Settings).
pub fn advanced_here() -> Result<(), String> {
    match &*NOT_HERE.lock().unwrap_or_else(|e| e.into_inner()) {
        None => Ok(()),
        Some(why) => Err(not_here(why)),
    }
}

/// `why` (what of its needs is not met) as that sentence.
pub fn not_here(why: &str) -> String {
    format!("This graphics card cannot run the Advanced renderer: {why}. Classic is used.")
}

/// `normalise_renderer`: the renderer a setting's text names, in any case
/// (`Forward` is Classic's registry name; `HD_High` is Advanced's old
/// name, as Python writes it); Classic for anything else.
pub fn normalise(value: &str) -> Renderer {
    match value.trim().to_lowercase().replace('-', "_").as_str() {
        "advanced" | "hd_high" | "hd" | "hdhigh" => Renderer::Advanced,
        _ => Renderer::Classic,
    }
}

/// `renderer_from`: what `[Renderer] renderer` asks for, on every machine;
/// Classic until someone chooses. (Python's low-power mode overrules a
/// renderer picked by hand: not here, by the owner's decision.)
pub fn from_settings(text: &str) -> Renderer {
    normalise(&crate::settings::get_ini(text, "Renderer", "renderer").unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_as_python_reads_them() {
        for (text, want) in [
            ("Classic", Renderer::Classic),
            ("forward", Renderer::Classic),
            ("Advanced", Renderer::Advanced),
            (" advanced ", Renderer::Advanced),
            ("HD_High", Renderer::Advanced),
            (" hd-high ", Renderer::Advanced),
            ("HD", Renderer::Advanced),
            ("hdhigh", Renderer::Advanced),
            ("", Renderer::Classic),
            ("Vulkan", Renderer::Classic),
        ] {
            assert_eq!(normalise(text), want, "{text:?}");
        }
        assert_eq!(
            from_settings("[Renderer]\nrenderer = Advanced\n"),
            Renderer::Advanced
        );
        assert_eq!(
            from_settings("[Renderer]\nrenderer = HD_High\n"),
            Renderer::Advanced
        );
        // Low-power mode leaves a renderer picked by hand alone.
        assert_eq!(
            from_settings("[Renderer]\nrenderer = HD_High\nlowpower_mode = True\n"),
            Renderer::Advanced
        );
        assert_eq!(
            from_settings("[Renderer]\nrenderer = auto\nlowpower_mode = True\n"),
            Renderer::Classic
        );
        assert_eq!(from_settings(""), Renderer::Classic);
        assert_eq!(Renderer::Classic.next(), Renderer::Advanced);
        assert_eq!(Renderer::Advanced.next(), Renderer::Classic);
        assert_eq!(RENDERERS.map(Renderer::name), ["Classic", "Advanced"]);
    }
}

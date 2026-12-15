//! The two renderers and how settings name them (`engine/hd_graphics.py`:
//! `RENDERERS`, `normalise_renderer`, `renderer_from`, `RENDERER_LABELS`).
//! The bottom bar's Renderer box and Settings > Display > Default renderer
//! choose between them; the 3D view switches at once (no restart), in the
//! editor and in Play.

/// Classic (Python's `ForwardRenderer`) or HD_High (`HDHighRenderer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Renderer {
    #[default]
    Classic,
    HdHigh,
}

/// The renderers in the order the boxes list them.
pub const RENDERERS: [Renderer; 2] = [Renderer::Classic, Renderer::HdHigh];

impl Renderer {
    /// The name people use, and `[Renderer] renderer` stores.
    pub fn name(self) -> &'static str {
        match self {
            Renderer::Classic => "Classic",
            Renderer::HdHigh => "HD_High",
        }
    }

    /// How Settings describes it (`RENDERER_LABELS`).
    pub fn label(self) -> &'static str {
        match self {
            Renderer::Classic => "Classic (Forward renderer, low-power targets)",
            Renderer::HdHigh => "HD_High (Forward+ with advanced lighting)",
        }
    }

    /// The next in the box, round to the first after the last (F11,
    /// `cycle_renderer`).
    pub fn next(self) -> Renderer {
        let i = RENDERERS.iter().position(|&r| r == self).unwrap_or(0);
        RENDERERS[(i + 1) % RENDERERS.len()]
    }
}

/// `normalise_renderer`: the renderer a setting's text names, in any case
/// (`Forward` is Classic's registry name); Classic for anything else.
pub fn normalise(value: &str) -> Renderer {
    match value.trim().to_lowercase().replace('-', "_").as_str() {
        "hd_high" | "hd" | "hdhigh" => Renderer::HdHigh,
        _ => Renderer::Classic,
    }
}

/// `renderer_from`: what `[Renderer] renderer` asks for; low-power mode
/// keeps Classic (its reduced shaders are Classic's).
pub fn from_settings(text: &str) -> Renderer {
    let lowpower = crate::settings::get_ini(text, "Renderer", "lowpower_mode")
        .is_some_and(|v| matches!(v.trim().to_lowercase().as_str(), "1" | "true" | "yes" | "on"));
    if lowpower {
        return Renderer::Classic;
    }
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
            ("HD_High", Renderer::HdHigh),
            (" hd-high ", Renderer::HdHigh),
            ("HD", Renderer::HdHigh),
            ("hdhigh", Renderer::HdHigh),
            ("", Renderer::Classic),
            ("Vulkan", Renderer::Classic),
        ] {
            assert_eq!(normalise(text), want, "{text:?}");
        }
        assert_eq!(from_settings("[Renderer]\nrenderer = HD_High\n"), Renderer::HdHigh);
        assert_eq!(from_settings("[Renderer]\nrenderer = HD_High\nlowpower_mode = True\n"), Renderer::Classic);
        assert_eq!(from_settings(""), Renderer::Classic);
        assert_eq!(Renderer::Classic.next(), Renderer::HdHigh);
        assert_eq!(Renderer::HdHigh.next(), Renderer::Classic);
        assert_eq!(RENDERERS.map(Renderer::name), ["Classic", "HD_High"]);
    }
}

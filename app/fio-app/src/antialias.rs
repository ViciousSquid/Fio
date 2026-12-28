//! `[Renderer] antialiasing`, and what the console's `antialiasing X` (`aa`)
//! takes (Rust only): none, the edge filter (FXAA) or that many samples a
//! pixel, however the view is lit. Until someone chooses, the level of
//! quality has its own (`graphics.rs`).

/// What was chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Antialias {
    /// The level of quality's own: at Low 0, at Ultra 4, else 1.
    #[default]
    Default,
    Off,
    /// The edge filter over the finished picture.
    Filter,
    /// 2, 4 or 8 samples a pixel.
    Samples(u32),
}

impl Antialias {
    /// The console's word, and the settings': `None` for what is not one.
    pub fn parse(word: &str) -> Option<Antialias> {
        Some(match word.to_ascii_lowercase().as_str() {
            "default" => Antialias::Default,
            "0" | "off" => Antialias::Off,
            "1" => Antialias::Filter,
            "2" => Antialias::Samples(2),
            "4" => Antialias::Samples(4),
            "8" => Antialias::Samples(8),
            _ => return None,
        })
    }

    /// As the settings hold it ([`Antialias::parse`] reads it back).
    pub fn word(self) -> String {
        match self {
            Antialias::Default => "default".into(),
            Antialias::Off => "0".into(),
            Antialias::Filter => "1".into(),
            Antialias::Samples(n) => n.to_string(),
        }
    }

    /// As the console says it.
    pub fn describe(self) -> String {
        match self {
            Antialias::Default => "default (it goes by the quality)".into(),
            Antialias::Off => "0 (off)".into(),
            Antialias::Filter => "1 (edge filter)".into(),
            Antialias::Samples(n) => format!("{n} ({n} samples a pixel)"),
        }
    }

    /// What the console says when the graphics card has this and not
    /// `wanted`.
    pub fn instead_of(self, wanted: Antialias) -> String {
        format!(
            "Antialiasing: {}; this graphics card cannot draw {}",
            self.describe(),
            wanted.word()
        )
    }

    /// Whether the edge filter ends a frame; `own`: whether it does until
    /// someone chooses.
    pub fn filters(self, own: bool) -> bool {
        match self {
            Antialias::Default => own,
            other => other == Antialias::Filter,
        }
    }

    /// This one, or the level's own (`row`: what `Knob::Antialiasing` came
    /// to) until someone chooses. (The filter is `own`: [`Antialias::filters`].)
    pub fn or_row(self, row: f32) -> Antialias {
        match self {
            Antialias::Default if row >= 2.0 => Antialias::Samples(row as u32),
            other => other,
        }
    }

    /// How many samples a pixel the opaque world is drawn with.
    pub fn samples(self) -> u32 {
        match self {
            Antialias::Samples(n) => n,
            _ => 1,
        }
    }

    /// The nearest at or below this one whose samples `can` be drawn.
    pub fn within(self, can: impl Fn(u32) -> bool) -> Antialias {
        let Antialias::Samples(wanted) = self else {
            return self;
        };
        [8, 4, 2]
            .into_iter()
            .find(|&n| n <= wanted && can(n))
            .map_or(Antialias::Filter, Antialias::Samples)
    }
}

/// `[Renderer] antialiasing`: Fio's own look when missing or unreadable.
pub fn from_settings(text: &str) -> Antialias {
    crate::settings::get_ini(text, "Renderer", "antialiasing")
        .and_then(|v| Antialias::parse(v.trim()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_words_meant_are_taken_and_read_back() {
        for w in ["default", "0", "1", "2", "4", "8"] {
            assert_eq!(Antialias::parse(w).unwrap().word(), w);
        }
        assert_eq!(Antialias::parse("OFF"), Some(Antialias::Off));
        for w in [
            "", "3", "5", "6", "7", "16", "-1", "1.0", "0.5", "+1", "01", "on", "x4", "4x", "nan",
        ] {
            assert_eq!(Antialias::parse(w), None, "{w}");
        }
        assert_eq!(
            from_settings("[Renderer]\nantialiasing = 4\n"),
            Antialias::Samples(4)
        );
        assert_eq!(
            from_settings("[Renderer]\nantialiasing = 3\n"),
            Antialias::Default
        );
        assert_eq!(from_settings(""), Antialias::Default);
    }

    #[test]
    fn a_choice_overrules_what_a_renderer_does_by_itself() {
        for own in [false, true] {
            assert_eq!(Antialias::Default.filters(own), own);
            assert!(Antialias::Filter.filters(own));
            assert!(!Antialias::Off.filters(own));
            assert!(!Antialias::Samples(4).filters(own));
        }
    }

    #[test]
    fn a_count_the_card_lacks_becomes_the_next_lower() {
        let all = |a: Antialias, can: &[u32]| a.within(|n| can.contains(&n));
        assert_eq!(
            all(Antialias::Samples(8), &[2, 4, 8]),
            Antialias::Samples(8)
        );
        assert_eq!(all(Antialias::Samples(8), &[4]), Antialias::Samples(4));
        assert_eq!(all(Antialias::Samples(4), &[2, 8]), Antialias::Samples(2));
        assert_eq!(all(Antialias::Samples(2), &[4]), Antialias::Filter);
        assert_eq!(all(Antialias::Default, &[]), Antialias::Default);
        assert_eq!(all(Antialias::Off, &[]), Antialias::Off);
        assert_eq!(
            Antialias::Samples(4).instead_of(Antialias::Samples(8)),
            "Antialiasing: 4 (4 samples a pixel); this graphics card cannot draw 8"
        );
    }
}

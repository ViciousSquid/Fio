//! The HUD's fonts and text, set as Qt sets them.
//!
//! Python reference: `engine/view_hud.py` (`_HUD_FONT_FILES`,
//! `_load_hud_font_families`, `_resolve_hud_font_family`, `_text`) and the
//! Qt font metrics the HUD's layout is made of.
//!
//! Qt (FreeType, 96 dpi) sizes a font of `pt` points at `round(pt * 4/3)`
//! pixels, and its `QFontMetrics` ascent and descent are the font's `hhea`
//! ascender and descender at that size, rounded up; `height()` is their
//! sum. The layout maths here uses those numbers (read from the font files'
//! own tables, see [`QtMetrics`]), not egui's, so every HUD line sits where
//! Python puts it; the glyphs themselves are egui's. Text is drawn by its
//! baseline, as `QPainter::drawText(x, y, text)` draws it.

use std::collections::HashMap;
use std::sync::OnceLock;

use egui::{pos2, Color32, FontFamily, FontId, Painter, Pos2};

/// `_HUD_FONT_FILES` (style -> file under `assets/fonts`) and the family
/// each is installed as in egui.
pub(crate) const HUD_FONT_FILES: [(u8, &str); 4] = [
    (1, "Rushfordclean-rgz89.otf"),
    (2, "O.K.Retro.otf"),
    (3, "HornetDisplay-Regular.ttf"),
    (4, "LCDAT&TPhoneTimeDate.ttf"),
];

/// A font the HUD draws with: an egui family and Qt's metrics for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Face {
    /// "Fio UI" (`QFont("Fio UI", pt)`).
    Ui,
    /// "Fio UI" bold.
    UiBold,
    /// A HUD style's font (1-4: `_HUD_FONT_FILES`).
    Hud(u8),
}

impl Face {
    pub(crate) fn family(self) -> FontFamily {
        match self {
            Face::Ui => FontFamily::Proportional,
            Face::UiBold => FontFamily::Name("bold".into()),
            Face::Hud(n) => FontFamily::Name(format!("hud{n}").into()),
        }
    }

    /// The font file whose `hhea` table gives Qt's metrics.
    fn file(self) -> &'static str {
        match self {
            Face::Ui => "assets/fonts/editor/FioUI-Regular.ttf",
            Face::UiBold => "assets/fonts/editor/FioUI-Bold.ttf",
            Face::Hud(1) => "assets/fonts/Rushfordclean-rgz89.otf",
            Face::Hud(2) => "assets/fonts/O.K.Retro.otf",
            Face::Hud(3) => "assets/fonts/HornetDisplay-Regular.ttf",
            Face::Hud(_) => "assets/fonts/LCDAT&TPhoneTimeDate.ttf",
        }
    }
}

/// Qt's pixel size for `pt` points at 96 dpi (`QFontInfo::pixelSize`).
pub(crate) fn qt_px(pt: f32) -> f32 {
    (pt * 96.0 / 72.0).round()
}

/// A font's vertical metrics in font units (`head.unitsPerEm`,
/// `hhea.ascender`, `-hhea.descender`, `hhea.lineGap`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Units {
    pub upem: f32,
    pub ascender: f32,
    pub descender: f32,
}

impl Units {
    /// Read from an OpenType / TrueType file's table directory.
    pub(crate) fn parse(b: &[u8]) -> Option<Units> {
        let be16 = |o: usize| -> Option<u16> { Some(u16::from_be_bytes([*b.get(o)?, *b.get(o + 1)?])) };
        let be32 = |o: usize| -> Option<u32> { Some(u32::from_be_bytes([*b.get(o)?, *b.get(o + 1)?, *b.get(o + 2)?, *b.get(o + 3)?])) };
        let n = be16(4)? as usize;
        let mut head = None;
        let mut hhea = None;
        for i in 0..n {
            let r = 12 + 16 * i;
            let tag = b.get(r..r + 4)?;
            let off = be32(r + 8)? as usize;
            match tag {
                b"head" => head = Some(off),
                b"hhea" => hhea = Some(off),
                _ => {}
            }
        }
        let (head, hhea) = (head?, hhea?);
        Some(Units {
            upem: be16(head + 18)? as f32,
            ascender: be16(hhea + 4)? as i16 as f32,
            descender: -(be16(hhea + 6)? as i16 as f32),
        })
    }
}

/// `QFontMetrics` of a font at a pixel size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct QtMetrics {
    pub ascent: f32,
    pub descent: f32,
}

impl QtMetrics {
    pub(crate) fn of(units: Units, px: f32) -> QtMetrics {
        QtMetrics {
            ascent: (units.ascender * px / units.upem).ceil(),
            descent: (units.descender * px / units.upem).ceil(),
        }
    }
    /// `height()`.
    pub(crate) fn height(&self) -> f32 {
        self.ascent + self.descent
    }
}

static UNITS: OnceLock<HashMap<Face, Units>> = OnceLock::new();

/// Read the fonts' metrics once (`root` is the project folder).
pub(crate) fn load_units(root: &std::path::Path) {
    UNITS.get_or_init(|| {
        let mut m = HashMap::new();
        for face in [Face::Ui, Face::UiBold, Face::Hud(1), Face::Hud(2), Face::Hud(3), Face::Hud(4)] {
            if let Some(u) = std::fs::read(root.join(face.file())).ok().as_deref().and_then(Units::parse) {
                m.insert(face, u);
            }
        }
        m
    });
}

/// A HUD font: its face at a pixel size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Font {
    pub face: Face,
    pub px: f32,
}

impl Font {
    /// `QFont(family, pt)`.
    pub(crate) fn pt(face: Face, pt: f32) -> Font {
        Font { face, px: qt_px(pt) }
    }
    pub(crate) fn id(&self) -> FontId {
        FontId::new(self.px, self.face.family())
    }
    /// Qt's metrics (a typical font's when its file could not be read).
    pub(crate) fn metrics(&self) -> QtMetrics {
        let units = UNITS.get().and_then(|m| m.get(&self.face)).copied().unwrap_or(Units {
            upem: 1000.0,
            ascender: 800.0,
            descender: 200.0,
        });
        QtMetrics::of(units, self.px)
    }
    /// A copy at `scale` times the size (`painter.scale` on text).
    pub(crate) fn scaled(&self, scale: f32) -> Font {
        Font { face: self.face, px: self.px * scale }
    }
}

/// `horizontalAdvance(text)`.
pub(crate) fn advance(painter: &Painter, font: Font, text: &str) -> f32 {
    painter.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.id(), Color32::WHITE).size().x)
}

/// How far the ink of `text` reaches below its baseline (`tightBoundingRect
/// (text).bottom()`, positive down).
pub(crate) fn ink_bottom(painter: &Painter, font: Font, text: &str) -> f32 {
    let galley = painter.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.id(), Color32::WHITE));
    let mut bottom = f32::NEG_INFINITY;
    for row in &galley.rows {
        for g in &row.glyphs {
            if g.uv_rect.is_nothing() {
                continue;
            }
            bottom = bottom.max(g.uv_rect.offset.y + g.uv_rect.size.y);
        }
    }
    // Qt measures the outline (a digit's ink ends on the baseline: 0);
    // the bitmap has a row of antialiasing more.
    if bottom.is_finite() { (bottom - 1.0).round().max(0.0) } else { 0.0 }
}

/// `painter.drawText(x, baseline, text)` in `colour`.
pub(crate) fn text_at(painter: &Painter, x: f32, baseline: f32, text: &str, font: Font, colour: Color32) {
    if text.is_empty() || colour.a() == 0 {
        return;
    }
    let galley = painter.layout_no_wrap(text.to_string(), font.id(), colour);
    let glyph_base = galley.rows.first().and_then(|r| r.glyphs.first()).map_or(font.metrics().ascent, |g| g.pos.y);
    painter.galley(pos2(x, baseline - glyph_base), galley, colour);
}

/// HUD text with its shadow `off` pixels down and right, as the HUD draws
/// every count and line: the shadow first, then the text.
pub(crate) fn shadowed(painter: &Painter, at: Pos2, off: f32, text: &str, font: Font, shadow: Color32, colour: Color32) {
    text_at(painter, at.x + off, at.y + off, text, font, shadow);
    text_at(painter, at.x, at.y, text, font, colour);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }

    /// Qt's own metrics (PyQt5 at 96 dpi, Xvfb `-dpi 96`): ascent and
    /// descent of the HUD fonts and Fio UI at the sizes the HUD uses.
    #[test]
    fn metrics_are_qts() {
        load_units(&root());
        let cases: [(Face, f32, f32, f32); 12] = [
            (Face::Hud(1), 24.0, 27.0, 16.0),
            (Face::Hud(1), 56.0, 62.0, 37.0),
            (Face::Hud(1), 68.0, 75.0, 45.0),
            (Face::Hud(2), 51.0, 57.0, 14.0),
            (Face::Hud(3), 24.0, 28.0, 4.0),
            (Face::Hud(4), 61.0, 57.0, 17.0),
            (Face::UiBold, 14.0, 19.0, 7.0),
            (Face::Ui, 10.0, 13.0, 5.0),
            (Face::UiBold, 64.0, 85.0, 29.0),
            (Face::Ui, 18.0, 24.0, 8.0),
            (Face::UiBold, 48.0, 64.0, 22.0),
            (Face::Ui, 12.0, 16.0, 6.0),
        ];
        for (face, pt, ascent, descent) in cases {
            let m = Font::pt(face, pt).metrics();
            assert_eq!((m.ascent, m.descent), (ascent, descent), "{face:?} {pt}pt");
        }
        assert_eq!(qt_px(14.0), 19.0);
        assert_eq!(qt_px(56.0), 75.0);
    }
}

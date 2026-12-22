//! Edit > Colours... (`ColoursDialog`): the 2D views' grid and the title bar
//! of the windows floating in the 3D view, kept in settings.ini as Python
//! keeps them (`[GridColours]`, `[WindowColours] header`).

use crate::settings::{get_ini, set_ini};

pub const GRID: &str = "GridColours";
pub const WINDOW: &str = "WindowColours";

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    pub major: Rgb,
    pub minor: Rgb,
    pub background: Rgb,
    /// SysMon, the pause menu.
    pub header: Rgb,
}

impl Default for Colours {
    /// This editor's own grid (Python's is grey: `#5a5a5a`, `#404040` on
    /// `#2b2b2b`); `floating_windows.DEFAULT_THEME`'s title bar.
    fn default() -> Self {
        Colours { major: [0x3a, 0x44, 0x55], minor: [0x29, 0x31, 0x3e], background: [0x1b, 0x21, 0x2b], header: [0x42, 0x5f, 0x5d] }
    }
}

/// `#rrggbb` (or `#rgb`), as `QColor` reads it.
pub fn parse(text: &str) -> Option<Rgb> {
    let h = text.trim().strip_prefix('#').filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let at = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
    match h.len() {
        6 => Some([at(0, 2)?, at(2, 2)?, at(4, 2)?]),
        3 => Some([at(0, 1)? * 17, at(1, 1)? * 17, at(2, 1)? * 17]),
        _ => None,
    }
}

pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

impl Colours {
    /// A key that is missing or unreadable is the default.
    pub fn from_ini(text: &str) -> Colours {
        let d = Colours::default();
        let read = |section, key, default| get_ini(text, section, key).and_then(|v| parse(&v)).unwrap_or(default);
        Colours {
            major: read(GRID, "major", d.major),
            minor: read(GRID, "minor", d.minor),
            background: read(GRID, "background", d.background),
            header: read(WINDOW, "header", d.header),
        }
    }

    /// `text` with these colours in it, and no `[WindowColours]` key the
    /// dialog does not offer (one an older version left could be neither
    /// seen nor reset).
    pub fn to_ini(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len() + 160);
        let mut inside = false;
        for line in text.split_inclusive('\n') {
            let t = line.trim();
            if t.starts_with('[') {
                inside = t.trim_matches(['[', ']']) == WINDOW;
            } else if inside && !t.is_empty() && !t.starts_with(['#', ';']) {
                let key = t.split(['=', ':']).next().unwrap_or_default().trim();
                if !key.eq_ignore_ascii_case("header") {
                    continue;
                }
            }
            out.push_str(line);
        }
        for (section, key, c) in
            [(GRID, "major", self.major), (GRID, "minor", self.minor), (GRID, "background", self.background), (WINDOW, "header", self.header)]
        {
            out = set_ini(&out, section, key, &hex(c));
        }
        out
    }

    /// The title bar of the window in front (`set_theme`'s
    /// `header_active`): the default pair's, else `QColor.lighter(135)`.
    pub fn header_active(&self) -> Rgb {
        if self.header == Colours::default().header {
            return [0x5a, 0x82, 0x80];
        }
        lighter(self.header, 135)
    }
}

/// `QColor.lighter(factor)`: the HSV value times `factor` percent, what goes
/// over full taken from the saturation.
fn lighter(c: Rgb, factor: u32) -> Rgb {
    let f = |x: u8| f64::from(x) / 255.0;
    let (max, min) = (f(*c.iter().max().unwrap()), f(*c.iter().min().unwrap()));
    if max == 0.0 {
        return c;
    }
    let sat = (max - min) / max;
    let value = max * f64::from(factor) / 100.0;
    let (new_value, new_sat) = if value > 1.0 { (1.0, (sat - (value - 1.0)).max(0.0)) } else { (value, sat) };
    c.map(|x| {
        // How far this channel is from the brightest, of the whole spread.
        let share = if max > min { (max - f(x)) / (max - min) } else { 0.0 };
        (new_value * (1.0 - new_sat * share) * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_read_and_written_as_python_keeps_them() {
        let ini = "[GridColours]\nmajor = #112233\nminor = nonsense\n\n[WindowColours]\nborder = #010203\nheader = #abc\n\n[Editor]\nx = 1\n";
        let c = Colours::from_ini(ini);
        assert_eq!((c.major, c.minor, c.header), ([0x11, 0x22, 0x33], Colours::default().minor, [0xaa, 0xbb, 0xcc]));
        let out = c.to_ini(ini);
        assert!(!out.contains("border") && out.contains("[Editor]\nx = 1\n") && out.contains("header = #aabbcc"));
        assert_eq!(Colours::from_ini(&out), c);
        assert_eq!(Colours::from_ini(&Colours::default().to_ini("")), Colours::default());
    }

    #[test]
    fn the_title_bar_in_front_is_lighter() {
        assert_eq!(Colours::default().header_active(), [0x5a, 0x82, 0x80]);
        let c = |header| Colours { header, ..Default::default() }.header_active();
        // PyQt5: QColor('#204060').lighter(135).name(), and '#ff8000' (full
        // already: paler), '#808080'.
        assert_eq!(hex(c([0x20, 0x40, 0x60])), "#2b5682");
        assert_eq!(hex(c([0xff, 0x80, 0x00])), "#ffac59");
        assert_eq!(hex(c([0x80, 0x80, 0x80])), "#adadad");
    }
}

//! Editor settings shared with the Python editor's `settings.ini`
//! (`configparser` format). The native editor reads and writes only its own
//! keys and leaves every other line of the file exactly as it was, so the
//! Python Settings dialog and this app can share one file.
//!
//! `[View] layout_2d`: `tabbed` (default: one 2D view at a time in a tab
//! strip, as `editor/ui.py` lays out its "2D Views" dock) or `three_panes`
//! (Top, Front and Side at once beside the 3D view).

use std::path::{Path, PathBuf};

pub const VIEW_SECTION: &str = "View";
pub const LAYOUT_KEY: &str = "layout_2d";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewLayout {
    /// The Python editor's layout: 3D view beside one tabbed 2D view.
    #[default]
    Tabbed,
    /// 3D, Top, Front and Side in a 2x2 grid.
    ThreePanes,
}

impl ViewLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            ViewLayout::Tabbed => "tabbed",
            ViewLayout::ThreePanes => "three_panes",
        }
    }
    pub fn parse(s: &str) -> Option<ViewLayout> {
        match s.trim().to_ascii_lowercase().as_str() {
            "tabbed" | "tabs" => Some(ViewLayout::Tabbed),
            "three_panes" | "three-panes" | "threepanes" | "3" => Some(ViewLayout::ThreePanes),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub path: PathBuf,
    pub layout: ViewLayout,
}

/// configparser section header: `[name]` (surrounding whitespace allowed).
fn section_name(line: &str) -> Option<&str> {
    let t = line.trim();
    t.strip_prefix('[')?.strip_suffix(']').map(str::trim)
}

/// configparser `key = value` / `key: value`; keys compare case-insensitively.
fn key_value(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with(';') || t.starts_with('[') {
        return None;
    }
    let i = t.find(['=', ':'])?;
    Some((t[..i].trim(), t[i + 1..].trim()))
}

/// The value of `key` in `section`, if present.
pub fn get_ini(text: &str, section: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        if let Some(name) = section_name(line) {
            inside = name == section;
            continue;
        }
        if inside {
            if let Some((k, v)) = key_value(line) {
                if k.eq_ignore_ascii_case(key) {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// `text` with `key` in `section` set to `value`: the existing line is
/// replaced in place, else the key is added after the section's last
/// non-blank line, else the section is appended. Every other line is kept
/// byte for byte.
pub fn set_ini(text: &str, section: &str, key: &str, value: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (mut header, mut key_at, mut last) = (None, None, None);
    let mut inside = false;
    for (i, line) in lines.iter().enumerate() {
        if let Some(name) = section_name(line) {
            inside = name == section && header.is_none();
            if inside {
                header = Some(i);
                last = Some(i);
            }
            continue;
        }
        if inside {
            if key_at.is_none() && key_value(line).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key))
            {
                key_at = Some(i);
            }
            if !line.trim().is_empty() {
                last = Some(i);
            }
        }
    }
    // configparser writes keys lower-cased (`optionxform`).
    let entry = format!("{} = {value}", key.to_ascii_lowercase());
    let mut out = String::with_capacity(text.len() + entry.len() + section.len() + 8);
    match (header, key_at, last) {
        (_, Some(k), _) => {
            for (i, line) in lines.iter().enumerate() {
                if i == k {
                    out.push_str(&entry);
                    if line.ends_with('\n') {
                        out.push('\n');
                    }
                } else {
                    out.push_str(line);
                }
            }
        }
        (Some(_), None, Some(l)) => {
            for (i, line) in lines.iter().enumerate() {
                out.push_str(line);
                if i == l {
                    if !line.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str(&entry);
                    out.push('\n');
                }
            }
        }
        _ => {
            out.push_str(text);
            if !out.is_empty() {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push('\n');
            }
            out.push_str(&format!("[{section}]\n{entry}\n"));
        }
    }
    out
}

impl Settings {
    /// The project's `settings.ini` (the Python editor's file).
    pub fn default_path(project_root: &Path) -> PathBuf {
        project_root.join("settings.ini")
    }

    /// Read the native editor's keys; a missing file or key is the default.
    pub fn load(path: &Path) -> Settings {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let layout = get_ini(&text, VIEW_SECTION, LAYOUT_KEY)
            .and_then(|v| ViewLayout::parse(&v))
            .unwrap_or_default();
        Settings {
            path: path.to_path_buf(),
            layout,
        }
    }

    /// Write the native editor's keys back, keeping the rest of the file.
    pub fn save(&self) -> std::io::Result<()> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        let out = set_ini(&text, VIEW_SECTION, LAYOUT_KEY, self.layout.as_str());
        let tmp = self.path.with_extension("ini.tmp");
        std::fs::write(&tmp, out)?;
        std::fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PY: &str = "[Display]\nshow_caulk = True\nfont_size = 11\n\n[Settings]\nphysics = True\n";

    #[test]
    fn appends_section_and_keeps_the_rest() {
        let out = set_ini(PY, "View", "layout_2d", "three_panes");
        assert!(out.starts_with(PY));
        assert!(out.ends_with("\n[View]\nlayout_2d = three_panes\n"));
        assert_eq!(
            get_ini(&out, "View", "layout_2d").as_deref(),
            Some("three_panes")
        );
        assert_eq!(get_ini(&out, "Display", "font_size").as_deref(), Some("11"));
    }

    #[test]
    fn replaces_in_place() {
        let text = "[View]\nlayout_2d = tabbed\nother = 1\n\n[Settings]\nphysics = True\n";
        let out = set_ini(text, "View", "LAYOUT_2D", "three_panes");
        assert_eq!(
            out,
            "[View]\nlayout_2d = three_panes\nother = 1\n\n[Settings]\nphysics = True\n"
        );
    }

    #[test]
    fn inserts_into_existing_section() {
        let text = "[View]\nother = 1\n\n[Settings]\nphysics = True";
        let out = set_ini(text, "View", "layout_2d", "tabbed");
        assert_eq!(
            out,
            "[View]\nother = 1\nlayout_2d = tabbed\n\n[Settings]\nphysics = True"
        );
        // A section at the very end without a trailing newline.
        let out = set_ini(
            "[A]\nx = 1\n[View]\nother = 1",
            "View",
            "layout_2d",
            "tabbed",
        );
        assert_eq!(out, "[A]\nx = 1\n[View]\nother = 1\nlayout_2d = tabbed\n");
    }

    #[test]
    fn empty_file_and_round_trip() {
        assert_eq!(
            set_ini("", "View", "layout_2d", "tabbed"),
            "[View]\nlayout_2d = tabbed\n"
        );
        let dir = std::env::temp_dir().join(format!("fio-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.ini");
        std::fs::write(&p, PY).unwrap();
        assert_eq!(Settings::load(&p).layout, ViewLayout::Tabbed);
        let mut s = Settings::load(&p);
        s.layout = ViewLayout::ThreePanes;
        s.save().unwrap();
        assert_eq!(Settings::load(&p).layout, ViewLayout::ThreePanes);
        assert!(std::fs::read_to_string(&p).unwrap().starts_with(PY));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

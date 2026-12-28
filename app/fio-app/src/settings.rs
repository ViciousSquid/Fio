//! Editor settings shared with the Python editor's `settings.ini`
//! (`configparser` format). The native editor reads and writes only its own
//! keys and leaves every other line of the file exactly as it was, so the
//! Python Settings dialog and this app can share one file.
//!
//! `[View] layout_2d`: `radiant` (default: one "2D Views" dock whose tabs
//! show Top, Side or Front, as `editor/ui.py` lays it out) or `hammer`
//! (Top, Side and Front each its own dock, docked as tabs of one area and
//! each free to float on its own). Earlier spellings (`tabbed`,
//! `three_panes`) still read.

use std::path::{Path, PathBuf};

use crate::graphics::{self, Graphics, Knob};
use crate::quality::{Quality, ThisRun};

pub const VIEW_SECTION: &str = "View";
pub const LAYOUT_KEY: &str = "layout_2d";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewLayout {
    /// "Radiant-inspired" (the Python editor's): one 2D Views dock, its
    /// tabs switching between Top, Side and Front.
    #[default]
    Radiant,
    /// "Hammer-inspired": each 2D view its own dock.
    Hammer,
}

impl ViewLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            ViewLayout::Radiant => "radiant",
            ViewLayout::Hammer => "hammer",
        }
    }
    pub fn parse(s: &str) -> Option<ViewLayout> {
        match s.trim().to_ascii_lowercase().as_str() {
            "radiant" | "tabbed" | "tabs" => Some(ViewLayout::Radiant),
            "hammer" | "three_panes" | "three-panes" | "threepanes" | "3" => {
                Some(ViewLayout::Hammer)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub path: PathBuf,
    pub layout: ViewLayout,
    /// `[Display] font_size` in points (main.py's fallback 11).
    pub font_size: f32,
    /// `[Display] locked_not_selectable_2d` (Python reads it with
    /// fallback False): locked objects are left out of 2D picking, the
    /// marquee and the area selections.
    pub locked_not_selectable_2d: bool,
    /// `[Display] big_toolbar_buttons` (fallback False): the tool strip's
    /// icon size and Play length.
    pub big_toolbar_buttons: bool,
    /// `[Display] show_model_collision` (fallback False): the Properties'
    /// collision Show box, drawing a selected model's collision in the 2D
    /// and 3D views.
    pub show_model_collision: bool,
    /// `[Renderer] anisotropy` (`engine/texture_filtering.read_anisotropy`):
    /// 0 for the renderer's default, else 2, 4, 8 or 16.
    pub anisotropy: u16,
    /// `[Display] ToolOpacity` as 0..1 ([`tool_opacity`]).
    pub tool_opacity: f32,
    /// `[Renderer] quality` as it stands; None: Automatic. The level the
    /// 3D view draws with.
    pub quality: Option<Quality>,
    /// What this run was started with instead.
    pub this_run: ThisRun,
    /// `[Controls] invert_mouse`: Play's mouse look turns up for down.
    pub invert_mouse: bool,
    /// `[Controls] mouse_speed`: how far Play's look turns with the mouse,
    /// in percent of the usual.
    pub mouse_speed: i32,
    /// `[Renderer] parallax` and `[Renderer] lodbias` (Rust-only keys, the
    /// owner's `r_parallax` / `r_lodbias`): Advanced's global parallax
    /// scale and texture LOD bias (`hd_material`).
    pub parallax: f32,
    pub lod_bias: f32,
    /// The Advanced tab's rows, as they come out on this computer
    /// ([`Graphics::read`]).
    pub graphics: Graphics,
    /// `[Renderer] antialiasing` (Rust-only, the console's `antialiasing`).
    pub antialias: crate::antialias::Antialias,
    /// What the editor and Play read as they go.
    pub prefs: crate::prefs::Prefs,
    /// Edit > Colours... (`[GridColours]`, `[WindowColours]`).
    pub colours: crate::colours::Colours,
}

/// `read_anisotropy`: one of 0 (Default), 2, 4, 8, 16; an unknown or
/// missing value is Default, under 2 is 2, between is the next lower.
pub fn read_anisotropy(text: &str) -> u16 {
    anisotropy(&get_ini(text, "Renderer", "anisotropy").unwrap_or_default())
}

pub fn anisotropy(stored: &str) -> u16 {
    let Ok(v) = stored.trim().parse::<f64>() else {
        return 0;
    };
    let v = if v.is_finite() { v.trunc() } else { return 0 };
    if v <= 0.0 {
        return 0;
    }
    [16u16, 8, 4, 2]
        .into_iter()
        .find(|&a| f64::from(a) <= v)
        .unwrap_or(2)
}

/// The surfaces' anisotropy: `setting`, or 8 until there is one.
pub fn surface_anisotropy(setting: u16) -> u16 {
    (if setting == 0 { 8 } else { setting }).min(16)
}

/// `[Display] locked_not_selectable_2d`, as `config.getboolean(..., fallback=False)`.
pub fn locked_not_selectable_2d(text: &str) -> bool {
    display_bool(text, "locked_not_selectable_2d")
}

/// `tool_textures.opacity`: how opaque trigger, gravity and clip brushes
/// are drawn while editing, 0..1, from `[Display] ToolOpacity` (0-100,
/// clamped; 30 when absent or unreadable).
pub fn tool_opacity(text: &str) -> f32 {
    let percent = get_ini(text, "Display", "ToolOpacity")
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| !v.is_nan())
        .unwrap_or(30.0);
    (percent.clamp(0.0, 100.0) / 100.0) as f32
}

/// `[Controls] mouse_speed`, 10 to 200 percent; 100 when it says nothing.
fn mouse_speed(text: &str) -> i32 {
    let percent = get_ini(text, "Controls", "mouse_speed").and_then(|v| v.trim().parse().ok());
    percent.unwrap_or(100).clamp(10, 200)
}

/// `config.getboolean('Display', key, fallback=False)`.
pub fn display_bool(text: &str, key: &str) -> bool {
    display_bool_or(text, key, false)
}

pub fn display_bool_or(text: &str, key: &str, otherwise: bool) -> bool {
    get_ini(text, "Display", key)
        .and_then(|v| parse_bool(&v))
        .unwrap_or(otherwise)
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

/// Every `(key, value)` of `section`, in file order (keys as written).
pub fn get_section(text: &str, section: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if let Some(name) = section_name(line) {
            inside = name == section;
        } else if let (true, Some((k, v))) = (inside, key_value(line)) {
            out.push((k.to_string(), v.to_string()));
        }
    }
    out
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
    // configparser writes keys lower-cased (`optionxform`); a key already in
    // the file keeps its spelling.
    let spelled = key_at
        .and_then(|k| key_value(lines[k]).map(|(k, _)| k.to_string()))
        .unwrap_or_else(|| key.to_ascii_lowercase());
    let entry = format!("{spelled} = {value}");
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

/// Windows-1252 from 0x80 to 0x9F; its other bytes are Latin-1's. The five
/// it leaves out stand for themselves, as Windows reads them.
const WINDOWS_1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

fn from_windows_1252(bytes: &[u8]) -> String {
    let char_of = |&b: &u8| match b {
        0x80..=0x9f => WINDOWS_1252[usize::from(b - 0x80)],
        _ => char::from(b),
    };
    bytes.iter().map(char_of).collect()
}

/// `None`: `text` has a character it does not know.
fn to_windows_1252(text: &str) -> Option<Vec<u8>> {
    let byte_of = |c: char| match WINDOWS_1252.iter().position(|w| *w == c) {
        Some(i) => Some(0x80 + i as u8),
        None => u8::try_from(u32::from(c))
            .ok()
            .filter(|b| !(0x80..=0x9f).contains(b)),
    };
    text.chars().map(byte_of).collect()
}

/// A settings file's text ("" when there is none). Python writes it in the
/// machine's own encoding, which on Windows is not UTF-8 but Windows-1252
/// (or near it): a file that is no UTF-8 is read as that. The mark Notepad's
/// "UTF-8 with BOM" begins with is no part of the text.
pub fn read_file(path: &Path) -> std::io::Result<String> {
    match std::fs::read(path) {
        Ok(mut b) => {
            if b.starts_with(BOM) {
                b.drain(..BOM.len());
            }
            Ok(String::from_utf8(b).unwrap_or_else(|e| from_windows_1252(e.as_bytes())))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// UTF-8's byte-order mark.
const BOM: &[u8] = b"\xef\xbb\xbf";

/// Whether nothing in `text` can be read as settings: it has zeros in it (a
/// write the power cut short, a file saved as UTF-16), or something and yet
/// no section. (Python refuses a whole file for one stray line; here the
/// rest of it is read, and the line is kept.)
fn is_damaged(text: &str) -> bool {
    let says = |line: &str| !matches!(line.trim().as_bytes().first(), None | Some(b'#' | b';'));
    text.contains('\0')
        || (text.lines().any(says) && !text.lines().any(|l| section_name(l).is_some()))
}

/// `read_settings`' care for a file it cannot use, before anything is read
/// from it: a damaged one is set aside as `<path>.corrupt`, so that the next
/// save starts clean and the user's values are still there to recover by
/// hand. What to say of it, if anything.
pub fn check_file(path: &Path) -> Option<String> {
    let name = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let text = match read_file(path) {
        Ok(text) => text,
        Err(e) => {
            return Some(format!(
                "{} could not be read ({e}); using the defaults",
                name(path)
            ))
        }
    };
    if !is_damaged(&text) {
        return None;
    }
    let mut backup = path.as_os_str().to_owned();
    backup.push(".corrupt");
    let backup = PathBuf::from(backup);
    let kept = match std::fs::rename(path, &backup) {
        Ok(()) => format!("; the file was kept as {}", name(&backup)),
        Err(_) => String::new(),
    };
    Some(format!(
        "{} is damaged (no settings can be read from it); using the defaults{kept}",
        name(path)
    ))
}

/// [`read_file`], "" when it cannot be read either: to read settings only.
pub fn read_ini(path: &Path) -> String {
    read_file(path).unwrap_or_default()
}

impl Settings {
    /// The `settings.ini` to use (`user_paths.settings_path`): the
    /// project's own (the Python editor's file) in a checkout; in a built
    /// Fio, the per-user copy.
    pub fn default_path(project_root: &Path) -> PathBuf {
        crate::user_paths::settings_path(project_root)
    }

    /// Read the native editor's keys; a missing file or key is the default.
    pub fn load(path: &Path) -> Settings {
        let text = read_ini(path);
        let layout = get_ini(&text, VIEW_SECTION, LAYOUT_KEY)
            .and_then(|v| ViewLayout::parse(&v))
            .unwrap_or_default();
        let font_size = font_size(&text);
        let graphics = Graphics::read(&text);
        Settings {
            path: path.to_path_buf(),
            layout,
            font_size,
            locked_not_selectable_2d: locked_not_selectable_2d(&text),
            big_toolbar_buttons: display_bool(&text, "big_toolbar_buttons"),
            show_model_collision: display_bool(&text, "show_model_collision"),
            anisotropy: graphics.get(Knob::Anisotropy) as u16,
            tool_opacity: tool_opacity(&text),
            quality: crate::quality::asked(&text),
            this_run: ThisRun::default(),
            mouse_speed: mouse_speed(&text),
            invert_mouse: get_ini(&text, "Controls", "invert_mouse").is_some_and(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "true" | "1" | "yes" | "on"
                )
            }),
            parallax: graphics.get(Knob::Parallax),
            lod_bias: graphics.get(Knob::LodBias),
            graphics,
            antialias: crate::antialias::from_settings(&text),
            prefs: crate::prefs::Prefs::load(&text),
            colours: crate::colours::Colours::from_ini(&text),
        }
    }

    /// The pause menu's window modes (`KIOSK_WINDOW_MODES`).
    pub const KIOSK_WINDOW_MODES: [&'static str; 3] = ["Fullscreen", "Borderless", "Windowed"];

    pub fn read_text(&self) -> String {
        read_ini(&self.path)
    }

    /// Write `[section] key = value`, keeping the rest of the file.
    pub fn save_key(&self, section: &str, key: &str, value: &str) -> std::io::Result<()> {
        let text = read_file(&self.path)?;
        let out = set_ini(&text, section, key, value);
        if out == text {
            return Ok(());
        }
        self.write_text(&out)
    }

    /// The whole file, written beside it and moved into place, in the
    /// encoding it has. A file there that cannot be read is left alone:
    /// `text` was made without what it holds.
    pub fn write_text(&self, text: &str) -> std::io::Result<()> {
        let now = match std::fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let western = std::str::from_utf8(&now)
            .is_err()
            .then(|| to_windows_1252(text))
            .flatten();
        let tmp = self.path.with_extension("ini.tmp");
        let mark = if now.starts_with(BOM) && western.is_none() {
            BOM
        } else {
            b""
        };
        std::fs::write(
            &tmp,
            [mark, western.as_deref().unwrap_or(text.as_bytes())].concat(),
        )?;
        std::fs::rename(&tmp, &self.path)
    }

    /// The collision Show box (`_set_show_model_collision`): `[Display]
    /// show_model_collision` written `True` / `False` and saved.
    pub fn set_show_model_collision(&mut self, on: bool) -> std::io::Result<()> {
        self.show_model_collision = on;
        self.save_key(
            "Display",
            "show_model_collision",
            if on { "True" } else { "False" },
        )
    }

    /// `phys_mode`: Settings > Physics, with the old switch beside it.
    pub fn set_physics(&mut self, on: bool) -> std::io::Result<()> {
        self.save_key("Settings", "physics_mode", if on { "soma" } else { "off" })?;
        self.save_key("Settings", "physics", if on { "True" } else { "False" })?;
        self.prefs.physics = on;
        Ok(())
    }

    /// `[Display] vsync` as Python's console reads it (on when absent).
    pub fn vsync(&self) -> bool {
        get_ini(&self.read_text(), "Display", "vsync")
            .and_then(|v| parse_bool(&v))
            .unwrap_or(true)
    }

    /// `_audio_volume`: `[Audio] key`, 0-100 (100 when missing or bad).
    pub fn audio_volume(&self, key: &str) -> i32 {
        get_ini(&self.read_text(), "Audio", key)
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(100)
            .clamp(0, 100)
    }

    /// `[Renderer] shadows_enabled`: Dynamic shadows (on when absent).
    pub fn dynamic_shadows(&self) -> bool {
        get_ini(&self.read_text(), "Renderer", "shadows_enabled")
            .and_then(|v| parse_bool(&v))
            .unwrap_or(true)
    }

    /// `_set_audio_volume`.
    pub fn set_audio_volume(&self, key: &str, percent: i32) -> std::io::Result<()> {
        self.save_key("Audio", key, &percent.clamp(0, 100).to_string())
    }

    /// `kiosk_window_mode`: `[Kiosk] window_mode`, Fullscreen when unknown.
    pub fn kiosk_window_mode(&self) -> &'static str {
        let v = get_ini(&self.read_text(), "Kiosk", "window_mode").unwrap_or_default();
        Self::KIOSK_WINDOW_MODES
            .into_iter()
            .find(|m| *m == v.trim())
            .unwrap_or("Fullscreen")
    }

    /// The file as this run takes it: the renderer's rows, and the textures'
    /// budget, are read from it.
    pub fn drawn_text(&self) -> String {
        self.this_run.over(self.read_text())
    }

    /// The rows of [`Settings::drawn_text`], again: the file has changed, or
    /// more is known of the machine.
    pub fn read_graphics(&mut self) {
        self.graphics_of(&self.drawn_text());
    }

    fn graphics_of(&mut self, text: &str) {
        self.quality = crate::quality::asked(text);
        self.graphics = Graphics::read(text);
        self.anisotropy = self.graphics.get(Knob::Anisotropy) as u16;
        self.parallax = self.graphics.get(Knob::Parallax);
        self.lod_bias = self.graphics.get(Knob::LodBias);
        self.antialias = crate::antialias::from_settings(text);
    }

    /// How edges are smoothed: as chosen, or as the level has it.
    pub fn edges(&self) -> crate::antialias::Antialias {
        self.antialias.or_row(self.graphics.get(Knob::Antialiasing))
    }

    /// The level in effect.
    pub fn level(&self) -> Quality {
        self.quality.unwrap_or_else(Quality::automatic)
    }

    /// View > Quality: save it, keeping the rest of the file.
    pub fn save_quality(&mut self, asked: Option<Quality>) -> std::io::Result<()> {
        self.this_run = ThisRun::default();
        let text = read_file(&self.path)?;
        let out = crate::quality::set(&text, asked);
        let written = self.write_text(&out);
        // (For this run, if it could not be written.)
        self.graphics_of(&out);
        written
    }

    /// `[Editor] texture_lock`, saved at once.
    pub fn save_texture_lock(&mut self, on: bool) -> std::io::Result<()> {
        self.prefs.texture_lock = on;
        let text = read_file(&self.path)?;
        self.write_text(&set_ini(&text, "Editor", "texture_lock", py_bool(on)))
    }

    /// `[Editor] navigation_guide`, saved at once.
    pub fn save_navigation_guide(&mut self, on: bool) -> std::io::Result<()> {
        self.prefs.navigation_guide = on;
        let text = read_file(&self.path)?;
        self.write_text(&set_ini(&text, "Editor", "navigation_guide", py_bool(on)))
    }

    /// `[Editor] swap_guide`, saved at once.
    pub fn save_swap_guide(&mut self, on: bool) -> std::io::Result<()> {
        self.prefs.swap_guide = on;
        let text = read_file(&self.path)?;
        self.write_text(&set_ini(&text, "Editor", "swap_guide", py_bool(on)))
    }

    /// `[Editor] scout_in_play`, saved at once.
    pub fn save_scout_in_play(&mut self, on: bool) -> std::io::Result<()> {
        self.prefs.scout_in_play = on;
        let text = read_file(&self.path)?;
        self.write_text(&set_ini(&text, "Editor", "scout_in_play", py_bool(on)))
    }

    /// Write the native editor's keys back, keeping the rest of the file.
    pub fn save(&self) -> std::io::Result<()> {
        let text = read_file(&self.path)?;
        let out = set_ini(&text, VIEW_SECTION, LAYOUT_KEY, self.layout.as_str());
        self.write_text(&out)
    }
}

/// File > Recent (`MainWindow.load_recent_files` / `add_recent_file`):
/// `[History] recent_files`, a `json.dumps` list of absolute paths, newest
/// first, at most five, with `%` doubled for configparser.
pub const HISTORY_SECTION: &str = "History";
pub const RECENT_KEY: &str = "recent_files";
pub const RECENT_MAX: usize = 5;

/// The recent files settings.ini lists (none if the value is not a list).
pub fn recent_files(text: &str) -> Vec<String> {
    let Some(raw) = get_ini(text, HISTORY_SECTION, RECENT_KEY) else {
        return Vec::new();
    };
    match fio_json::parse(&raw.replace("%%", "%")) {
        Ok(fio_json::Value::Array(a)) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

/// settings.ini's text with `path` first in the recent files.
pub fn with_recent(text: &str, path: &str) -> String {
    let mut list = recent_files(text);
    list.retain(|p| p != path);
    list.insert(0, path.to_string());
    list.truncate(RECENT_MAX);
    let v = fio_json::Value::Array(list.into_iter().map(fio_json::Value::Str).collect());
    let json = fio_json::dumps(&v, &fio_json::DumpOptions::default());
    set_ini(text, HISTORY_SECTION, RECENT_KEY, &json.replace('%', "%%"))
}

// ---------------------------------------------------------------------------
// The Settings window (`editor/SettingsWindow.py`), as data: its tabs, their
// groups and fields, each bound to the settings.ini key Python reads and
// writes, with Python's fallbacks and choices. The window is drawn from
// this table (`ui.rs`); `Form` holds the edited values until OK.
// ---------------------------------------------------------------------------

/// One control of the Settings window.
#[derive(Clone, Copy, Debug)]
pub enum Field {
    /// `QCheckBox`. `default` is the file's fallback (Python's
    /// `getboolean(..., fallback=)`), not the box's.
    Check {
        label: &'static str,
        section: &'static str,
        key: &'static str,
        default: bool,
    },
    /// `QSpinBox`.
    Int {
        label: &'static str,
        section: &'static str,
        key: &'static str,
        default: i64,
        min: i64,
        max: i64,
        suffix: &'static str,
    },
    /// A 0-100 `QSlider` with its "N%" label.
    Percent {
        label: &'static str,
        section: &'static str,
        key: &'static str,
        default: i64,
    },
    /// `QComboBox` of (stored value, label).
    Choice {
        label: &'static str,
        section: &'static str,
        key: &'static str,
        default: &'static str,
        options: &'static [(&'static str, &'static str)],
    },
    /// A word a page's own control sets.
    Text {
        section: &'static str,
        key: &'static str,
        default: &'static str,
    },
    /// Settings > Editor > Tooltips: one combo, two keys.
    Tooltips,
    /// Settings > Editor > Layout: Hammer or Radiant, by thumbnail.
    Layout,
    /// A line of help text (a `QLabel`); for the save mode, its description.
    Note(&'static str),
    SaveModeNote,
    /// Display's "Advanced Graphics Settings..." (shows the Advanced tab).
    GotoAdvanced,
}

#[derive(Clone, Copy, Debug)]
pub struct Group {
    /// `QGroupBox` title; None for controls straight on the tab.
    pub title: Option<&'static str>,
    pub fields: &'static [Field],
    /// Shown only while (section, key) has this value (Resolution:
    /// Windowed only).
    pub only_if: Option<(&'static str, &'static str, &'static str)>,
}

#[derive(Clone, Copy, Debug)]
pub struct Tab {
    pub title: &'static str,
    pub groups: &'static [Group],
}

const fn g(title: &'static str, fields: &'static [Field]) -> Group {
    Group {
        title: Some(title),
        fields,
        only_if: None,
    }
}
const fn bare(fields: &'static [Field]) -> Group {
    Group {
        title: None,
        fields,
        only_if: None,
    }
}
const fn check(
    label: &'static str,
    section: &'static str,
    key: &'static str,
    default: bool,
) -> Field {
    Field::Check {
        label,
        section,
        key,
        default,
    }
}

/// `TOOLTIP_CHOICES`: label -> ([Editor] property_editor_tooltips, toolbar_tooltips).
pub const TOOLTIP_CHOICES: [(&str, (bool, bool)); 4] = [
    ("Property Editor", (true, false)),
    ("Toolbar", (false, true)),
    ("Both", (true, true)),
    ("None", (false, false)),
];

const SAVE_MODES: &[(&str, &str)] = &[("full", "Full"), ("delta", "Delta"), ("both", "Both")];

/// `_SAVE_MODE_DESCS`.
pub fn save_mode_desc(mode: &str) -> &'static str {
    match mode {
        "delta" => "Saves only changes from the original world. Smallest file size but requires the base map.",
        "both" => "Saves a compact delta plus a complete fallback snapshot.",
        _ => "Complete, self-contained save. Largest file size.",
    }
}

/// The tabs in Python's order (`SettingsWindow.__init__`).
pub const SETTINGS_TABS: &[Tab] = &[
    Tab {
        title: "Editor",
        groups: &[
            g(
                "Autosave",
                &[
                    check("Enable Autosave", "Editor", "autosave_enabled", true),
                    Field::Int {
                        label: "Interval (min):",
                        section: "Editor",
                        key: "autosave_interval",
                        default: 10,
                        min: 5,
                        max: 60,
                        suffix: "",
                    },
                ],
            ),
            g(
                "3D View",
                &[
                    check(
                        "Highlight selected brushes",
                        "Display",
                        "sync_selection",
                        true,
                    ),
                    check(
                        "Click to select in 3D view",
                        "Display",
                        "click_select_3d",
                        true,
                    ),
                    check(
                        "Hidden lights give no light",
                        "Display",
                        "hide_hidden_lights",
                        false,
                    ),
                    check(
                        "Focus Player_Start on load",
                        "Display",
                        "place_camera_at_player_start",
                        true,
                    ),
                    Field::Percent {
                        label: "Tool Brush Opacity:",
                        section: "Display",
                        key: "ToolOpacity",
                        default: 30,
                    },
                ],
            ),
            g("Tooltips", &[Field::Tooltips]),
            g(
                "2D Views",
                &[
                    check("Show connection lines", "Display", "show_connections", true),
                    check(
                        "Locked items not selectable",
                        "Display",
                        "locked_not_selectable_2d",
                        true,
                    ),
                ],
            ),
            g("Layout", &[Field::Layout]),
            g(
                "Cache",
                &[
                    check(
                        "Load textures and models before a map opens",
                        "Editor",
                        "preload_assets",
                        true,
                    ),
                    Field::Int {
                        label: "Max size:",
                        section: "Editor",
                        key: "cache_limit_mb",
                        default: 1024,
                        min: 32,
                        max: 65536,
                        suffix: " MB",
                    },
                ],
            ),
        ],
    },
    Tab {
        title: "Display",
        groups: &[
            bare(&[
                check("Show FPS Counter", "Display", "show_fps", true),
                check(
                    "Always Show System Monitor (F3)",
                    "Display",
                    "always_show_sysmon",
                    false,
                ),
                // Python's "Always Show IO Debug Console" is left out by
                // decision: the Console is always there (a tab of the
                // Properties dock), so there is nothing to turn off.
                check(
                    "Enable High DPI Scaling",
                    "Display",
                    "high_dpi_scaling",
                    true,
                ),
                check(
                    "Large Toolbar Buttons",
                    "Display",
                    "big_toolbar_buttons",
                    false,
                ),
                Field::Int {
                    label: "UI Font Size:",
                    section: "Display",
                    key: "font_size",
                    default: 10,
                    min: 8,
                    max: 24,
                    suffix: "",
                },
                Field::Choice {
                    label: "UI Scale:",
                    section: "Display",
                    key: "ui_scale",
                    default: "auto",
                    options: &[
                        ("auto", "Auto"),
                        ("65", "65%"),
                        ("70", "70%"),
                        ("75", "75%"),
                        ("80", "80%"),
                        ("85", "85%"),
                        ("90", "90%"),
                        ("100", "100%"),
                        ("110", "110%"),
                        ("125", "125%"),
                        ("150", "150%"),
                    ],
                },
            ]),
            g(
                "Connection Visualization",
                &[check(
                    "Animate Connection Lines (Moving Arrows)",
                    "Display",
                    "animate_connections",
                    false,
                )],
            ),
            bare(&[Field::GotoAdvanced]),
        ],
    },
    Tab {
        title: "Play Modes",
        groups: &[
            g(
                "Gameplay",
                &[
                    Field::Choice {
                        label: "Physics:",
                        section: "Settings",
                        key: "physics_mode",
                        default: "soma",
                        options: &[("off", "Off"), ("soma", "Soma")],
                    },
                    Field::Choice {
                        label: "Gore:",
                        section: "Settings",
                        key: "gore",
                        default: "1",
                        options: &[
                            ("0", "Off"),
                            ("1", "Normal"),
                            ("2", "Heavy"),
                            ("3", "Verhoeven"),
                        ],
                    },
                    check("Show HUD (health, etc.)", "Display", "show_hud", true),
                    check(
                        "Restore the world when leaving Play",
                        "Settings",
                        "restore_world_on_stop",
                        true,
                    ),
                    // Rust only.
                    check("Corpses remain", "Settings", "corpses_remain", true),
                ],
            ),
            g(
                "Play-session Save Mode",
                &[
                    Field::Choice {
                        label: "Default save mode:",
                        section: "Settings",
                        key: "save_mode",
                        default: "full",
                        options: SAVE_MODES,
                    },
                    Field::SaveModeNote,
                ],
            ),
            g(
                "Audio",
                &[
                    Field::Percent {
                        label: "Sound volume:",
                        section: "Audio",
                        key: "sound_volume",
                        default: 100,
                    },
                    Field::Percent {
                        label: "Music volume:",
                        section: "Audio",
                        key: "music_volume",
                        default: 100,
                    },
                ],
            ),
            bare(&[
                check(
                    "Launch packages in editor mode",
                    "Kiosk",
                    "launch_in_editor",
                    false,
                ),
                // Rust only.
                check("Run games' own code", "Settings", "run_game_code", true),
            ]),
        ],
    },
    Tab {
        title: "Mouse",
        groups: &[g(
            "Mouse",
            &[
                check("Invert Mouse Look", "Controls", "invert_mouse", false),
                // (As [`mouse_speed`] reads it.)
                Field::Int {
                    label: "Mouse Speed:",
                    section: "Controls",
                    key: "mouse_speed",
                    default: 100,
                    min: 10,
                    max: 200,
                    suffix: " %",
                },
                check(
                    "Middle Click to Drag in 2D Views",
                    "Controls",
                    "middle_click_drag",
                    true,
                ),
            ],
        )],
    },
    Tab {
        title: "Appearance",
        groups: &[
            // Rust only (owner): who each player is, for Python's glasses.
            g(
                "Character",
                &[
                    Field::Text {
                        section: "Appearance",
                        key: "character",
                        default: "hazmat",
                    },
                    Field::Text {
                        section: "Appearance",
                        key: "helmet",
                        default: "",
                    },
                    Field::Text {
                        section: "Appearance",
                        key: "suit_colour",
                        default: "",
                    },
                    Field::Text {
                        section: "Appearance",
                        key: "hazmat_colour",
                        default: "",
                    },
                    Field::Text {
                        section: "Appearance",
                        key: "flyer_colour",
                        default: "",
                    },
                    Field::Text {
                        section: "Appearance",
                        key: "p2_character",
                        default: "<None>",
                    },
                    Field::Text {
                        section: "Appearance",
                        key: "p2_helmet",
                        default: "",
                    },
                    Field::Text {
                        section: "Appearance",
                        key: "p2_suit_colour",
                        default: "",
                    },
                    Field::Text {
                        section: "Appearance",
                        key: "p2_hazmat_colour",
                        default: "",
                    },
                    Field::Text {
                        section: "Appearance",
                        key: "p2_flyer_colour",
                        default: "",
                    },
                ],
            ),
            g(
                "Pickups",
                &[
                    Field::Choice {
                        label: "Pickup style:",
                        section: "Appearance",
                        key: "pickup_style",
                        // The owner's choice (Python: Neon first, and "Flat").
                        default: "flat",
                        options: &[("flat", "Coins"), ("neon", "Neon")],
                    },
                    check("Rotates", "Appearance", "pickup_rotates", true),
                ],
            ),
            g(
                "Player 2 (Split-Screen)",
                &[Field::Int {
                    label: "Turn Sensitivity:",
                    section: "Controls",
                    key: "p2_turn_sensitivity",
                    // (Python: 10, below what the box itself takes.)
                    default: 150,
                    min: 30,
                    max: 500,
                    suffix: " °/s",
                }],
            ),
        ],
    },
    Tab {
        title: "Advanced",
        groups: &[
            // The banner.
            bare(&[Field::Choice {
                label: "Quality",
                section: "Renderer",
                key: crate::quality::KEY,
                default: graphics::AUTO,
                options: &[
                    (graphics::AUTO, "Automatic"),
                    ("low", "Low"),
                    ("medium", "Medium"),
                    ("high", "High"),
                    ("ultra", "Ultra"),
                ],
            }]),
            bare(&[check("V-Sync", "Display", "vsync", true)]),
            g(
                "Window Mode (Fullscreen Mode F1)",
                &[Field::Choice {
                    label: "Display Mode:",
                    section: "Kiosk",
                    key: "window_mode",
                    default: "Fullscreen",
                    options: &[
                        ("Fullscreen", "Fullscreen"),
                        ("Borderless", "Borderless"),
                        ("Windowed", "Windowed"),
                    ],
                }],
            ),
            Group {
                title: Some("Resolution (Windowed Only)"),
                fields: &[
                    Field::Int {
                        label: "Width:",
                        section: "Kiosk",
                        key: "res_width",
                        default: 1280,
                        min: 640,
                        max: 7680,
                        suffix: "",
                    },
                    Field::Int {
                        label: "Height:",
                        section: "Kiosk",
                        key: "res_height",
                        default: 720,
                        min: 480,
                        max: 4320,
                        suffix: "",
                    },
                ],
                only_if: Some(("Kiosk", "window_mode", "Windowed")),
            },
            g(
                "Renderer Performance",
                // The user's alone: Fio switches shadows off nowhere.
                &[check(
                    "Dynamic shadows",
                    "Renderer",
                    "shadows_enabled",
                    true,
                )],
            ),
            // The rest of "Quality", and "Features", are `graphics::ROWS`.
            g(
                "Quality",
                &[
                    // `auto` or a number of MB: the page lists some, and the
                    // one in the file (`texture_budget.rs`).
                    Field::Text {
                        section: "Renderer",
                        key: "texture_memory",
                        default: graphics::AUTO,
                    },
                ],
            ),
        ],
    },
];

/// configparser `getboolean`.
pub fn parse_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "yes" | "true" | "on" => Some(true),
        "0" | "no" | "false" | "off" => Some(false),
        _ => None,
    }
}

fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

/// `[Display] font_size` in points (main.py's fallback 11).
fn font_size(text: &str) -> f32 {
    let set = get_ini(text, "Display", "font_size").and_then(|v| v.trim().parse::<f32>().ok());
    set.filter(|v| v.is_finite())
        .unwrap_or(11.0)
        .clamp(6.0, 48.0)
}

/// The window's edited values: every field's value as text, keyed by
/// (section, key) as Python stores it; `layout` apart.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub values: Vec<((&'static str, &'static str), String)>,
    pub layout: ViewLayout,
    /// Index into `TOOLTIP_CHOICES`.
    pub tooltips: usize,
}

fn fields() -> impl Iterator<Item = &'static Field> {
    SETTINGS_TABS
        .iter()
        .flat_map(|t| t.groups.iter())
        .flat_map(|g| g.fields.iter())
}

impl Form {
    /// `load_settings`: each field from the file, or Python's fallback
    /// (clamped to a spin box's range; an unknown choice is the default).
    pub fn load(text: &str) -> Form {
        let mut values = Vec::new();
        for f in fields() {
            let (sk, v) = match *f {
                Field::Check {
                    section,
                    key,
                    default,
                    ..
                } => {
                    let stored = get_ini(text, section, key)
                        .and_then(|v| parse_bool(&v))
                        .unwrap_or(default);
                    ((section, key), py_bool(stored).to_string())
                }
                Field::Int {
                    section,
                    key,
                    default,
                    min,
                    max,
                    ..
                } => {
                    let v = get_ini(text, section, key)
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        .map(|v| v as i64)
                        .unwrap_or(default);
                    ((section, key), v.clamp(min, max).to_string())
                }
                Field::Percent {
                    section,
                    key,
                    default,
                    ..
                } => {
                    let v = get_ini(text, section, key)
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        .filter(|v| v.is_finite());
                    (
                        (section, key),
                        (v.map(|v| v.round() as i64).unwrap_or(default))
                            .clamp(0, 100)
                            .to_string(),
                    )
                }
                Field::Choice {
                    section,
                    key,
                    default,
                    options,
                    ..
                } => {
                    let v = get_ini(text, section, key).map(|v| v.trim().to_string());
                    // (A switch with an Automatic: any of configparser's words.)
                    let v = v.map(|v| match parse_bool(&v) {
                        Some(on) if options.iter().any(|o| o.0 == "True") => {
                            py_bool(on).to_string()
                        }
                        _ => v,
                    });
                    // (The level, which an older file has by another name.)
                    let v = match key {
                        crate::quality::KEY => {
                            crate::quality::asked(text).map(|q| q.stored().to_string())
                        }
                        _ => v,
                    };
                    let v = v.filter(|v| options.iter().any(|(o, _)| o.eq_ignore_ascii_case(v)));
                    let v = v
                        .map(|v| {
                            options
                                .iter()
                                .find(|(o, _)| o.eq_ignore_ascii_case(&v))
                                .unwrap()
                                .0
                        })
                        .unwrap_or(default);
                    ((section, key), v.to_string())
                }
                Field::Text {
                    section,
                    key,
                    default,
                } => {
                    let v = get_ini(text, section, key).unwrap_or_else(|| default.into());
                    ((section, key), v.trim().to_string())
                }
                _ => continue,
            };
            values.push((sk, v));
        }
        for r in graphics::ROWS {
            let stored = get_ini(text, graphics::SECTION, r.key).unwrap_or_default();
            let v = match r.pick(&stored) {
                graphics::Pick::Auto => graphics::AUTO.to_string(),
                graphics::Pick::Listed(i) => r.choices[i].stored.to_string(),
                graphics::Pick::Own(v) => crate::hd_material::show(v),
            };
            values.push(((graphics::SECTION, r.key), v));
        }
        // The old `physics` switch, off, is Physics: Off (`physics_mode_from`).
        if !crate::prefs::physics_on(text) {
            for ((s, k), v) in &mut values {
                if (*s, *k) == ("Settings", "physics_mode") {
                    *v = "off".into();
                }
            }
        }
        let b = |k: &str| {
            get_ini(text, "Editor", k)
                .and_then(|v| parse_bool(&v))
                .unwrap_or(true)
        };
        let shown = (b("property_editor_tooltips"), b("toolbar_tooltips"));
        let tooltips = TOOLTIP_CHOICES
            .iter()
            .position(|(_, c)| *c == shown)
            .unwrap_or(2);
        let layout = get_ini(text, VIEW_SECTION, LAYOUT_KEY)
            .and_then(|v| ViewLayout::parse(&v))
            .unwrap_or_default();
        Form {
            values,
            layout,
            tooltips,
        }
    }

    pub fn get(&self, section: &str, key: &str) -> &str {
        self.values
            .iter()
            .find(|((s, k), _)| *s == section && *k == key)
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    }

    pub fn set(&mut self, section: &str, key: &str, v: String) {
        if let Some((_, slot)) = self
            .values
            .iter_mut()
            .find(|((s, k), _)| *s == section && *k == key)
        {
            *slot = v;
        }
    }

    /// The value a Check shows (its stored value).
    pub fn checked(&self, f: &Field) -> bool {
        match *f {
            Field::Check { section, key, .. } => {
                parse_bool(self.get(section, key)).unwrap_or(false)
            }
            _ => false,
        }
    }

    /// The gore level was `was` and has been chosen anew: Verhoeven has the
    /// corpses remain. (They can be switched off again.)
    pub fn gore_chosen(&mut self, was: &str) {
        let now = self.get("Settings", "gore");
        if now == "3" && now != was {
            self.set("Settings", "corpses_remain", py_bool(true).into());
        }
    }

    pub fn set_checked(&mut self, f: &Field, on: bool) {
        if let Field::Check { section, key, .. } = *f {
            self.set(section, key, py_bool(on).into());
        }
    }

    /// The level in the banner; None: Automatic.
    pub fn quality(&self) -> Option<Quality> {
        Quality::parse(self.get(graphics::SECTION, crate::quality::KEY))
    }

    /// The level in effect, as the form stands.
    pub fn level(&self) -> Quality {
        self.quality().unwrap_or_else(Quality::automatic)
    }

    /// What the renderer would draw with, as the form stands.
    pub fn graphics(&self) -> Graphics {
        let stored = |r: &graphics::Row| Some(self.get(graphics::SECTION, r.key).to_string());
        Graphics::new(stored, self.level())
    }

    /// Reset: every row of the graphics table and the textures' memory as the
    /// level has them, and shadows on. (The level stays.)
    pub fn all_automatic(&mut self) {
        let keys = graphics::ROWS.iter().map(|r| r.key);
        for key in keys.chain(["texture_memory"]) {
            self.set(graphics::SECTION, key, graphics::AUTO.into());
        }
        self.set(graphics::SECTION, "shadows_enabled", py_bool(true).into());
    }

    /// Detect: all of it as this computer has it, the level too. (Shadows are
    /// never switched off for it.)
    pub fn all_detected(&mut self) {
        self.set(
            graphics::SECTION,
            crate::quality::KEY,
            graphics::AUTO.into(),
        );
        self.all_automatic();
    }

    /// `_save_settings`: `text` with every field written (in Python's
    /// spelling: booleans as True/False), plus the keys Python derives
    /// (`[Settings] physics` beside `physics_mode`).
    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_string();
        for ((section, key), v) in &self.values {
            // (It has two keys, and stays as it is written if it is the same.)
            if (*section, *key) == (graphics::SECTION, crate::quality::KEY) {
                if crate::quality::asked(&out) != self.quality() {
                    out = crate::quality::set(&out, self.quality());
                }
                continue;
            }
            // Automatic is a key nobody wrote; one that is there says so.
            if *section == graphics::SECTION
                && v == graphics::AUTO
                && get_ini(&out, section, key).is_none()
            {
                continue;
            }
            out = set_ini(&out, section, key, v);
        }
        let (pe, tb) = TOOLTIP_CHOICES[self.tooltips.min(3)].1;
        out = set_ini(&out, "Editor", "property_editor_tooltips", py_bool(pe));
        out = set_ini(&out, "Editor", "toolbar_tooltips", py_bool(tb));
        out = set_ini(
            &out,
            "Settings",
            "physics",
            py_bool(self.get("Settings", "physics_mode") != "off"),
        );
        set_ini(&out, VIEW_SECTION, LAYOUT_KEY, self.layout.as_str())
    }
}

impl Settings {
    /// The Settings window's values, from the file as it is now.
    pub fn form(&self) -> Form {
        Form::load(&read_ini(&self.path))
    }

    /// OK: write the form into the file (keeping every other line) and take
    /// what this editor uses from it.
    pub fn save_form(&mut self, form: &Form) -> std::io::Result<()> {
        let text = read_file(&self.path)?;
        let out = form.apply(&text);
        self.write_text(&out)?;
        self.layout = form.layout;
        self.font_size = font_size(&out);
        self.locked_not_selectable_2d = locked_not_selectable_2d(&out);
        self.big_toolbar_buttons = display_bool(&out, "big_toolbar_buttons");
        self.show_model_collision = display_bool(&out, "show_model_collision");
        // (What was asked for on the command line gives way.)
        self.this_run = ThisRun::default();
        self.graphics_of(&out);
        self.tool_opacity = tool_opacity(&out);
        self.mouse_speed = mouse_speed(&out);
        self.invert_mouse = get_ini(&out, "Controls", "invert_mouse")
            .and_then(|v| parse_bool(&v))
            .unwrap_or(false);
        self.prefs = crate::prefs::Prefs::load(&out);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Settings > Editor > Cache (`editor/cache_housekeeping.py`).
// ---------------------------------------------------------------------------

/// `user_paths.user_data_dir`: Fio's per-user data folder.
pub fn user_data_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default();
    let base = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or(home)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"))
    };
    base.join("Fio")
}

/// `cache_folders`: thumbnails, then material maps (each overridable by
/// its environment variable, as in Python).
pub fn cache_folders() -> Vec<PathBuf> {
    let or = |var: &str, sub: &str| {
        std::env::var_os(var)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| user_data_dir().join("cache").join(sub))
    };
    vec![
        or("FIO_THUMBNAIL_CACHE", "thumbnails"),
        or("FIO_MATERIAL_CACHE", "materials"),
    ]
}

fn cache_files(dir: &Path, out: &mut Vec<(PathBuf, u64)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => cache_files(&p, out),
            Ok(_) if p.extension().is_none_or(|x| x != "tmp") => {
                out.push((p, e.metadata().map(|m| m.len()).unwrap_or(0)))
            }
            _ => {}
        }
    }
}

/// `disk_cache_bytes`.
pub fn disk_cache_bytes() -> u64 {
    let mut files = Vec::new();
    for d in cache_folders() {
        cache_files(&d, &mut files);
    }
    files.iter().map(|f| f.1).sum()
}

/// `clear_caches` (the disk part): the bytes freed.
pub fn clear_caches() -> u64 {
    let mut files = Vec::new();
    for d in cache_folders() {
        cache_files(&d, &mut files);
    }
    files
        .iter()
        .filter(|(p, _)| std::fs::remove_file(p).is_ok())
        .map(|f| f.1)
        .sum()
}

/// `prune`: hold `folders` together under `limit` bytes. Past it, the files
/// used longest ago go until three quarters of it is left; and so do writes
/// a crash left behind over a day ago. `on_full(total)` as the limit is met.
/// The bytes freed.
pub fn prune(folders: &[PathBuf], limit: u64, mut on_full: impl FnMut(u64)) -> u64 {
    use std::time::{Duration, SystemTime};
    fn walk(dir: &Path, files: &mut Vec<(SystemTime, u64, PathBuf)>, freed: &mut u64) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let path = e.path();
            let Ok(info) = e.metadata() else { continue };
            if info.is_dir() {
                walk(&path, files, freed);
                continue;
            }
            let when = info.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if path.extension().is_some_and(|x| x == "tmp") {
                let old = when
                    .elapsed()
                    .is_ok_and(|t| t > Duration::from_secs(24 * 3600));
                if old && std::fs::remove_file(&path).is_ok() {
                    *freed += info.len();
                }
                continue;
            }
            files.push((when, info.len(), path));
        }
    }
    let (mut files, mut freed) = (Vec::new(), 0);
    for dir in folders {
        walk(dir, &mut files, &mut freed);
    }
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total > limit {
        on_full(total);
        files.sort();
        for (_, size, path) in files {
            if total <= limit / 4 * 3 {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= size;
                freed += size;
            }
        }
    }
    freed
}

/// `full_message`.
pub fn full_message(total: u64, limit: u64) -> String {
    format!(
        "Cache full ({} of {}): deleting the oldest files.",
        size_text(total),
        size_text(limit)
    )
}

/// `size_text`: `0 B`, `12 KB`, `3.4 MB`.
pub fn size_text(count: u64) -> String {
    for (unit, scale) in [("GB", 1u64 << 30), ("MB", 1 << 20), ("KB", 1 << 10)] {
        if count >= scale {
            let v = count as f64 / scale as f64;
            return if v < 10.0 {
                format!("{v:.1} {unit}")
            } else {
                format!("{v:.0} {unit}")
            };
        }
    }
    format!("{count} B")
}

/// `shaders._arm_cpu_name`: the CPU's model name, as specifically as the
/// OS gives it (Windows: the registry's ProcessorNameString, since
/// PROCESSOR_IDENTIFIER is generic on ARM; Linux: /proc/cpuinfo). Empty
/// when unknown.
pub fn cpu_name() -> String {
    #[cfg(windows)]
    {
        if let Some(n) = windows_cpu_name() {
            return n;
        }
        return std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default();
    }
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        return cpuinfo_name(&text);
    }
    // (Every ARM in a Mac is Apple's; its graphics have the model's name.)
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        return "Apple silicon".into();
    }
    #[allow(unreachable_code)]
    String::new()
}

/// The fields of /proc/cpuinfo that name the part, joined, each said once.
pub fn cpuinfo_name(text: &str) -> String {
    let mut fields = Vec::new();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if ["model name", "hardware", "cpu part", "cpu implementer"]
                .contains(&k.trim().to_ascii_lowercase().as_str())
            {
                let v = v.trim().to_string();
                if !fields.contains(&v) {
                    fields.push(v);
                }
            }
        }
    }
    fields.join(" ")
}

#[cfg(windows)]
fn windows_cpu_name() -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let wide = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (key, value) = (
        wide("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
        wide("ProcessorNameString"),
    );
    let mut buf = [0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: the strings are NUL-terminated and `buf` holds `len` bytes.
    let err = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if err != 0 {
        return None;
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..n]);
    (!s.trim().is_empty()).then_some(s)
}

/// `shaders.detect_low_power_arm`: (is_low_power, reason), as `machine` has it.
pub fn detect_low_power() -> (bool, &'static str) {
    let a = crate::machine::low_power();
    (a.low_power, &a.reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PY: &str = "[Display]\nshow_caulk = True\nfont_size = 11\n\n[Settings]\nphysics = True\n";

    /// `engine/texture_filtering.read_anisotropy`, and the surfaces' own.
    #[test]
    fn anisotropy_as_python_reads_it() {
        let ini = |v: &str| format!("[Renderer]\nanisotropy = {v}\n");
        assert_eq!(read_anisotropy(""), 0);
        for (v, want) in [
            ("0", 0),
            ("-3", 0),
            ("x", 0),
            ("1", 2),
            ("2", 2),
            ("3", 2),
            ("4", 4),
            ("7.9", 4),
            ("8", 8),
            ("16", 16),
            ("99", 16),
        ] {
            assert_eq!(read_anisotropy(&ini(v)), want, "{v}");
        }
        assert_eq!([0, 2, 4, 8, 16].map(surface_anisotropy), [8, 2, 4, 8, 16]);
    }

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
        assert_eq!(Settings::load(&p).layout, ViewLayout::Radiant);
        let mut s = Settings::load(&p);
        s.layout = ViewLayout::Hammer;
        s.save().unwrap();
        assert_eq!(Settings::load(&p).layout, ViewLayout::Hammer);
        assert!(std::fs::read_to_string(&p).unwrap().starts_with(PY));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_byte_order_mark_is_no_part_of_the_first_section() {
        let dir = std::env::temp_dir().join(format!("fio-settings-bom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.ini");
        let body = "[Display]\r\nfont_size = 14\r\n\r\n[History]\r\nrecent_files = [\"C:/karté.json\"]\r\n";
        std::fs::write(&p, format!("\u{feff}{body}")).unwrap();
        assert_eq!(check_file(&p), None);
        assert_eq!(
            get_ini(&read_ini(&p), "Display", "font_size").as_deref(),
            Some("14")
        );
        let s = Settings::load(&p);
        s.save_key("Display", "font_size", "15").unwrap();
        // As it was but for that, in the encoding it had.
        let now = std::fs::read_to_string(&p).unwrap();
        assert_eq!(
            now.replace("font_size = 15\n", "font_size = 14\r\n"),
            format!("\u{feff}{body}")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_with_no_settings_in_it_is_set_aside_and_told_of() {
        let dir = std::env::temp_dir().join(format!("fio-settings-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (p, kept) = (dir.join("settings.ini"), dir.join("settings.ini.corrupt"));
        assert_eq!(check_file(&p), None, "none yet");
        let utf16: Vec<u8> = "[Display]\nfont_size = 14\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for bad in [&b"\0\0\0\0"[..], b"font_size = 14\n", &utf16] {
            std::fs::write(&p, bad).unwrap();
            let said = check_file(&p).unwrap();
            assert!(
                said.starts_with("settings.ini is damaged")
                    && said.ends_with("kept as settings.ini.corrupt"),
                "{said}"
            );
            assert!(!p.exists());
            assert_eq!(std::fs::read(&kept).unwrap(), bad);
        }
        for good in [
            "",
            "\n; mine\n# too\n",
            "stray\n[Display]\nfont_size = 14\n",
            "[Display]\nfont_si",
        ] {
            std::fs::write(&p, good).unwrap();
            assert_eq!(check_file(&p), None, "{good:?}");
            assert!(p.exists());
        }
        // One that is there and cannot be read stays where it is.
        std::fs::remove_file(&p).unwrap();
        std::fs::create_dir(&p).unwrap();
        assert!(check_file(&p).unwrap().contains("could not be read"));
        assert!(p.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn project_ini() -> String {
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../settings.ini")).unwrap()
    }

    #[test]
    fn form_round_trips_the_project_settings() {
        let text = project_ini();
        let form = Form::load(&text);
        let out = form.apply(&text);
        assert_eq!(Form::load(&out), form, "OK without edits changes no value");
        // Every line of the file that the form does not own is kept.
        let owned: Vec<String> = form
            .values
            .iter()
            .map(|((_, k), _)| k.to_ascii_lowercase())
            .collect();
        for line in text.lines() {
            let k = line
                .split('=')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if !owned.contains(&k)
                && !["property_editor_tooltips", "toolbar_tooltips", "physics"]
                    .contains(&k.as_str())
            {
                assert!(out.lines().any(|l| l == line), "lost line {line:?}");
            }
        }
    }

    #[test]
    fn a_processors_name_in_cpuinfo() {
        let info = "processor\t: 0\nmodel name\t: Neoverse-N1\nCPU implementer\t: 0x41\nCPU part\t: 0xd0c\n";
        assert_eq!(cpuinfo_name(info), "Neoverse-N1 0x41 0xd0c");
        assert_eq!(cpuinfo_name(&info.repeat(4)), "Neoverse-N1 0x41 0xd0c");
    }

    #[test]
    fn pruning_drops_the_oldest_files_first() {
        let dir = std::env::temp_dir().join(format!("fio-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let day = std::time::Duration::from_secs(24 * 3600);
        let put = |name: &str, days: u32| {
            let f = std::fs::File::create(dir.join(name)).unwrap();
            f.set_len(100).unwrap();
            f.set_modified(std::time::SystemTime::now() - day * days)
                .unwrap();
        };
        for (name, days) in [
            ("a", 4),
            ("sub/b", 3),
            ("c", 2),
            ("d", 1),
            ("old.tmp", 2),
            ("new.tmp", 0),
        ] {
            put(name, days);
        }
        let folders = [dir.clone()];
        let mut full = None;
        assert_eq!(
            prune(&folders, 400, |t| full = Some(t)),
            100,
            "the stale write only"
        );
        assert_eq!(full, None);
        assert_eq!(prune(&folders, 300, |t| full = Some(t)), 200);
        assert_eq!(full, Some(400));
        let left = |n: &str| dir.join(n).exists();
        assert!(!left("a") && !left("sub/b") && left("c") && left("d") && left("new.tmp"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn size_text_as_python() {
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(12 * 1024), "12 KB");
        assert_eq!(size_text(3_565_158), "3.4 MB");
        assert_eq!(size_text(5 << 30), "5.0 GB");
    }

    #[test]
    fn form_writes_python_spellings() {
        let mut form = Form::load("");
        assert_eq!(form.get("Editor", "autosave_interval"), "10");
        assert_eq!(form.get("Display", "ui_scale"), "auto");
        assert_eq!(form.tooltips, 2, "both shown by default");
        let f = check("", "Display", "show_connections", true);
        form.set_checked(&f, false);
        form.set("Settings", "physics_mode", "off".into());
        form.tooltips = 3;
        form.layout = ViewLayout::Hammer;
        let out = form.apply("[Display]\nShow_Connections = True\n");
        assert_eq!(
            get_ini(&out, "Display", "show_connections").as_deref(),
            Some("False")
        );
        assert!(
            out.contains("Show_Connections = False"),
            "existing spelling kept"
        );
        assert_eq!(
            get_ini(&out, "Settings", "physics").as_deref(),
            Some("False")
        );
        assert_eq!(
            get_ini(&out, "Editor", "toolbar_tooltips").as_deref(),
            Some("False")
        );
        assert_eq!(
            get_ini(&out, "View", "layout_2d").as_deref(),
            Some("hammer")
        );
        // Earlier spellings still read.
        assert_eq!(ViewLayout::parse("three_panes"), Some(ViewLayout::Hammer));
        assert_eq!(ViewLayout::parse(" Tabbed"), Some(ViewLayout::Radiant));
        // Out-of-range and unknown values fall back as Python's widgets do.
        let f2 = Form::load("[Editor]\nautosave_interval = 99\n[Display]\nui_scale = 33\n");
        assert_eq!(f2.get("Editor", "autosave_interval"), "60");
        assert_eq!(f2.get("Display", "ui_scale"), "auto");
    }

    #[test]
    fn recent_files_as_python_writes_them() {
        let t = "[History]\nrecent_files = [\"/m/a.json\", \"/m/100%% done/b.json\"]\n";
        assert_eq!(recent_files(t), vec!["/m/a.json", "/m/100% done/b.json"]);
        let t = with_recent(t, "/m/100% done/b.json");
        assert_eq!(
            get_ini(&t, "History", "recent_files").unwrap(),
            r#"["/m/100%% done/b.json", "/m/a.json"]"#
        );
        let mut t = t;
        for i in 0..7 {
            t = with_recent(&t, &format!("/m/{i}.json"));
        }
        assert_eq!(recent_files(&t).len(), RECENT_MAX);
        assert_eq!(recent_files(&t)[0], "/m/6.json");
        assert!(recent_files("[History]\nrecent_files = oops\n").is_empty());
    }

    #[test]
    fn verhoeven_has_the_corpses_remain() {
        let mut f = Form::load("[Settings]\ngore = 1\ncorpses_remain = False\n");
        let corpses = |f: &Form| f.get("Settings", "corpses_remain") == "True";
        f.set("Settings", "gore", "2".into());
        f.gore_chosen("1");
        assert!(!corpses(&f));
        f.set("Settings", "gore", "3".into());
        f.gore_chosen("2");
        assert!(corpses(&f));
        // Switched off again it stays off.
        f.set("Settings", "corpses_remain", "False".into());
        f.gore_chosen("3");
        assert!(!corpses(&f));
    }
}

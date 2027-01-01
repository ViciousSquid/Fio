//! The Debug Console's model (`editor/debug_console.py`,
//! `editor/console_commands.py`): the message history, the command line's
//! history, how a line is split into a command and its arguments, which
//! commands map logic may not run, `help`'s table and `condump`'s file.
//! GPU- and window-free; the app draws it (the Properties dock's "Debug
//! Console" tab, and an overlay in Play) and runs the commands.

use crate::console_text::{says_empty, Hide, ToastFades};
use fio_world::{ObjectRef, World};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// `HISTORY_LIMIT`: how many messages the history keeps.
pub const HISTORY_LIMIT: usize = 1000;

/// The categories and their colours (`DebugConsole.CATEGORY_COLORS`).
pub const CATEGORY_COLORS: [(&str, [u8; 3]); 15] = [
    ("IO", [0x4F, 0xC3, 0xF7]),
    ("Speaker", [0x81, 0xC7, 0x84]),
    ("Trigger", [0xFF, 0xB7, 0x4D]),
    ("Door", [0xBA, 0x68, 0xC8]),
    ("Timer", [0xF0, 0x62, 0x92]),
    ("Error", [0xEF, 0x53, 0x50]),
    ("Warning", [0xFF, 0xEE, 0x58]),
    ("Info", [0xFF, 0xFF, 0xFF]),
    ("MonsterAI", [0xFF, 0x70, 0x43]),
    ("Pathfinding", [0x26, 0xA6, 0x9A]),
    ("Cutscene", [0x66, 0xBB, 0x6A]),
    ("Toasts", [0xF0, 0x80, 0x00]),
    ("Renderer", [0x9F, 0xA8, 0xDA]),
    // Rust-only: what the console's `dice` rolled.
    ("Diceroll:", [0xFF, 0xD6, 0x82]),
    // Rust-only: the physics world's messages (a body given a default mass).
    ("Soma", [0x80, 0xCB, 0xC4]),
];

/// `TOAST_CATEGORY`: the filter category every toast is in ("All" and
/// "Toasts" show them; a toast given a category shows under it too).
pub const TOAST_CATEGORY: &str = "Toasts";

/// `TOAST_REPEAT_SECONDS`: a toast with the same level and words as one
/// logged less than this before (its last repeat) is counted on that card
/// (`×3`), not added again.
pub const TOAST_REPEAT: Duration = Duration::from_secs(2);

/// A toast's level (`TOAST_STYLES`' keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToastLevel {
    Success,
    Info,
    Warning,
    Notice,
    Error,
}

/// A toast card's colours and icon (`TOAST_STYLES`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToastStyle {
    pub accent: [u8; 3],
    pub text: [u8; 3],
    pub body: [u8; 3],
    pub icon: &'static str,
}

impl ToastLevel {
    pub fn style(self) -> ToastStyle {
        let (accent, text, body, icon) = match self {
            ToastLevel::Success => (
                [0x4C, 0xAF, 0x50],
                [0x8f, 0xdc, 0x98],
                [0x14, 0x23, 0x1a],
                "\u{2714}",
            ),
            ToastLevel::Info => (
                [0x3d, 0x8e, 0xe8],
                [0x82, 0xbd, 0xf6],
                [0x12, 0x1f, 0x2d],
                "i",
            ),
            ToastLevel::Warning => (
                [0xF0, 0x80, 0x00],
                [0xf7, 0xb8, 0x66],
                [0x2a, 0x1e, 0x0f],
                "!",
            ),
            ToastLevel::Notice => (
                [0xe6, 0xc6, 0x19],
                [0xf5, 0xe2, 0x7a],
                [0x27, 0x24, 0x0f],
                "!",
            ),
            ToastLevel::Error => (
                [0xe5, 0x53, 0x3d],
                [0xf3, 0x83, 0x6f],
                [0x2b, 0x16, 0x13],
                "\u{2716}",
            ),
        };
        ToastStyle {
            accent,
            text,
            body,
            icon,
        }
    }
}

/// A typed command's echo colour (`_ECHO_HTML`: Fio orange).
pub const ECHO_COLOR: [u8; 3] = [0xF0, 0x80, 0x00];

/// The colour of `category` (white for one not in the table).
pub fn category_color(category: &str) -> [u8; 3] {
    CATEGORY_COLORS
        .iter()
        .find(|(c, _)| *c == category)
        .map_or([0xFF; 3], |(_, rgb)| *rgb)
}

/// One history entry.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// `debug_log(category, message)`: shown as `[category] message`.
    Log { category: String, text: String },
    /// A command typed into a console: shown as `] command`.
    Echo(String),
    /// `debug_log_toast(message, level, category)`: a card in its level's
    /// colours; `count` is how many times it was logged (`×N` past one).
    Toast {
        level: ToastLevel,
        text: String,
        category: Option<String>,
        serial: u64,
        count: u32,
    },
    /// A file Fio wrote for the user: `[category] text path`, the path a
    /// link that opens it.
    File {
        category: String,
        text: String,
        path: PathBuf,
    },
    /// `debug_log_group(category, title, lines)`: a title and its lines in
    /// one outline.
    Group {
        category: String,
        title: String,
        lines: Vec<String>,
    },
}

impl Entry {
    /// The text the console shows for it (`console_plain_text`).
    pub fn plain(&self) -> String {
        match self {
            Entry::Log { category, text } => format!("[{category}] {text}"),
            Entry::File {
                category,
                text,
                path,
            } => format!("[{category}] {text} {}", path.display()),
            Entry::Echo(c) => format!("] {c}"),
            Entry::Toast { text, count, .. } if *count > 1 => format!("{text}  \u{d7}{count}"),
            Entry::Toast { text, .. } => text.clone(),
            Entry::Group { title, lines, .. } => {
                let mut s = title.clone();
                for l in lines {
                    s.push('\n');
                    s.push_str(l);
                }
                s
            }
        }
    }
    /// The category it is logged in (a toast's own, else "Toasts").
    pub fn category(&self) -> Option<&str> {
        match self {
            Entry::Log { category, .. }
            | Entry::Group { category, .. }
            | Entry::File { category, .. } => Some(category),
            Entry::Echo(_) => None,
            Entry::Toast { category, .. } => Some(category.as_deref().unwrap_or(TOAST_CATEGORY)),
        }
    }
    /// Whether the filter `f` shows it: its category's, or for a toast also
    /// "Toasts" (an echo shows under every filter).
    pub fn shown_under(&self, f: &str) -> bool {
        match self {
            Entry::Toast { .. } => f == TOAST_CATEGORY || self.category() == Some(f),
            _ => self.category().is_none_or(|c| c == f),
        }
    }
}

/// The console: what was logged, and the command line.
#[derive(Debug, Default)]
pub struct Console {
    entries: VecDeque<Entry>,
    /// A number for each entry, never reused: what the view keeps an
    /// entry's laid-out words under.
    ids: VecDeque<u64>,
    next_id: u64,
    /// Bumped on every change (the view redraws only then).
    pub revision: u64,
    /// Commands typed, oldest first (`COMMAND_HISTORY`, shared by the dock
    /// and the Play overlay).
    history: Vec<String>,
    /// Where Up/Down are in `history` (`len` = past the newest).
    history_idx: usize,
    /// The command line's text.
    pub input: String,
    /// The category filter ("All": `None`).
    pub filter: Option<String>,
    /// The entity filter ("Entity: NAME", from a click on a link): only
    /// what mentions it. It stands in place of the category's.
    pub entity: Option<String>,
    /// The filter column's boxes, and whether the column is open.
    pub hide: Hide,
    pub hide_open: bool,
    /// "Filter Empty" switched off: messages about 0 connections show.
    pub show_empty: bool,
    /// Whether the history should scroll to its end when next drawn.
    pub scroll_to_end: bool,
    /// `ConsoleCommandHandler._spawn_counter`: spawned names stay unique.
    pub spawn_counter: u64,
    /// `_toast_recent`: (level, words) -> the card's serial and when it was
    /// last logged.
    toast_recent: std::collections::HashMap<(ToastLevel, String), (u64, Instant)>,
    toast_serial: u64,
    /// How each toast's card is drawn: new, faint or under the pointer.
    pub fades: ToastFades,
}

impl Console {
    pub fn new() -> Self {
        Self::default()
    }

    fn push(&mut self, e: Entry) {
        if self.entries.len() == HISTORY_LIMIT {
            self.ids.pop_front();
            if let Some(Entry::Toast { serial, .. }) = self.entries.pop_front() {
                self.fades.remove(serial);
            }
        }
        self.entries.push_back(e);
        self.ids.push_back(self.next_id);
        self.next_id += 1;
        self.revision += 1;
        self.scroll_to_end = true;
    }

    /// `debug_log(category, message)`.
    pub fn log(&mut self, category: &str, message: impl Into<String>) {
        self.push(Entry::Log {
            category: category.into(),
            text: message.into(),
        });
    }

    /// Where a file is that Fio wrote for the user, to open it by.
    pub fn file(&mut self, category: &str, text: impl Into<String>, path: PathBuf) {
        self.push(Entry::File {
            category: category.into(),
            text: text.into(),
            path,
        });
    }

    /// `debug_log_group(category, title, lines)`.
    pub fn group(&mut self, category: &str, title: impl Into<String>, lines: Vec<String>) {
        self.push(Entry::Group {
            category: category.into(),
            title: title.into(),
            lines,
        });
    }

    /// The next entry's number, for [`Console::said_since`].
    pub fn mark(&self) -> u64 {
        self.next_id
    }

    /// Whether an entry since `mark` says `text`.
    pub fn said_since(&self, mark: u64, text: &str) -> bool {
        self.entries
            .iter()
            .zip(&self.ids)
            .rev()
            .take_while(|(_, id)| **id >= mark)
            .any(|(e, _)| e.plain().contains(text))
    }

    /// `debug_log_toast(message, level, category)`.
    pub fn toast(&mut self, level: ToastLevel, message: impl Into<String>, category: Option<&str>) {
        self.toast_at(level, message, category, Instant::now());
    }

    /// [`Console::toast`] at `now`: a repeat within [`TOAST_REPEAT`] of the
    /// last is counted on its card (if the card is still in the history).
    pub fn toast_at(
        &mut self,
        level: ToastLevel,
        message: impl Into<String>,
        category: Option<&str>,
        now: Instant,
    ) {
        let text = message.into();
        let key = (level, text);
        if let Some((serial, when)) = self.toast_recent.get_mut(&key) {
            if now.duration_since(*when) < TOAST_REPEAT {
                *when = now;
                let serial = *serial;
                let card = self.entries.iter_mut().rev().find_map(|e| match e {
                    Entry::Toast {
                        serial: s, count, ..
                    } if *s == serial => Some(count),
                    _ => None,
                });
                if let Some(count) = card {
                    *count += 1;
                    self.fades.logged(serial, now);
                    self.revision += 1;
                    self.scroll_to_end = true;
                    return;
                }
            }
        }
        if self.toast_recent.len() > 64 {
            self.toast_recent
                .retain(|_, (_, when)| now.duration_since(*when) < TOAST_REPEAT);
        }
        self.toast_serial += 1;
        let serial = self.toast_serial;
        self.toast_recent.insert(key.clone(), (serial, now));
        let category = category.filter(|c| !c.is_empty()).map(str::to_string);
        self.push(Entry::Toast {
            level,
            text: key.1,
            category,
            serial,
            count: 1,
        });
        self.fades.logged(serial, now);
    }

    /// `remove_toast(serial)`: a card's close button. It leaves the history,
    /// and the same words logged next are a new card.
    pub fn remove_toast(&mut self, serial: u64) -> bool {
        let Some(i) = self
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Toast { serial: s, .. } if *s == serial))
        else {
            return false;
        };
        self.entries.remove(i);
        self.ids.remove(i);
        self.toast_recent.retain(|_, (s, _)| *s != serial);
        self.fades.remove(serial);
        self.revision += 1;
        true
    }

    /// `toast_text(serial)`: a card's words (its copy button).
    pub fn toast_text(&self, serial: u64) -> Option<&str> {
        self.entries.iter().rev().find_map(|e| match e {
            Entry::Toast {
                serial: s, text, ..
            } if *s == serial => Some(text.as_str()),
            _ => None,
        })
    }

    /// `_apply_entity_filter`: a click on a name's link shows only what
    /// mentions it; a click on the name already filtered by shows all.
    pub fn click_entity(&mut self, name: &str) {
        self.entity = (self.entity.as_deref() != Some(name)).then(|| name.to_string());
        self.filter = None;
        self.scroll_to_end = true;
    }

    /// `log_command_echo(command)`.
    pub fn echo(&mut self, command: &str) {
        self.push(Entry::Echo(command.into()));
    }

    /// `clear`: the history is emptied (the command line's is kept).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.ids.clear();
        self.toast_recent.clear();
        self.fades.clear();
        self.revision += 1;
    }

    pub fn entries(&self) -> &VecDeque<Entry> {
        &self.entries
    }

    /// Each entry's number, as [`Console::entries`].
    pub fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.ids.iter().copied()
    }

    /// The entries the filters show.
    pub fn shown(&self) -> impl Iterator<Item = &Entry> {
        self.shown_with_ids().map(|(_, e)| e)
    }

    /// [`Console::shown`], each with its number.
    pub fn shown_with_ids(&self) -> impl Iterator<Item = (u64, &Entry)> {
        self.ids
            .iter()
            .copied()
            .zip(&self.entries)
            .filter(|(_, e)| self.shows(e))
    }

    /// Whether the filters show `e` (`_format_message_html`'s tests): an
    /// echo always; a toast unless another category is chosen; a line when
    /// it mentions the entity filtered by, or is in the category, and no
    /// hide box nor "Filter Empty" takes it.
    fn shows(&self, e: &Entry) -> bool {
        let category = |e: &Entry| self.filter.as_deref().is_none_or(|f| e.shown_under(f));
        match (e, self.entity.as_deref()) {
            (Entry::Echo(_), _) | (Entry::Toast { .. }, Some(_)) => true,
            (Entry::Toast { .. }, None) => category(e),
            (Entry::Group { .. } | Entry::File { .. }, Some(name)) => e.plain().contains(name),
            (Entry::Group { .. } | Entry::File { .. }, None) => category(e),
            (Entry::Log { category: c, text }, name) => {
                name.map_or_else(|| category(e), |n| text.contains(n) || c.contains(n))
                    && !self.hide.hides(c, text)
                    && (self.show_empty || !says_empty(text))
            }
        }
    }

    /// `CommandInput.add_history`: a repeat of the last is not added; the
    /// position goes past the newest.
    pub fn add_history(&mut self, command: &str) {
        if !command.is_empty() && self.history.last().is_none_or(|l| l != command) {
            self.history.push(command.into());
        }
        self.history_idx = self.history.len();
    }

    /// `reset_history_position`.
    pub fn reset_history_position(&mut self) {
        self.history_idx = self.history.len();
    }

    /// Up: the command before (the line's new text), if any.
    pub fn history_up(&mut self) -> Option<&str> {
        if !self.history.is_empty() && self.history_idx > 0 {
            self.history_idx -= 1;
            return Some(&self.history[self.history_idx]);
        }
        None
    }

    /// Down: the command after; past the newest, an empty line.
    pub fn history_down(&mut self) -> Option<&str> {
        let n = self.history.len();
        if n > 0 && self.history_idx + 1 < n {
            self.history_idx += 1;
            return Some(&self.history[self.history_idx]);
        }
        if n > 0 && self.history_idx + 1 == n {
            self.history_idx = n;
            return Some("");
        }
        None
    }

    /// `condump [N]`'s entries: the history without the `condump` line's
    /// own echo, the last `last` of them when given.
    pub fn dump_entries(&self, last: Option<usize>) -> Vec<Entry> {
        let mut v: Vec<Entry> = self.entries.iter().cloned().collect();
        if let Some(Entry::Echo(c)) = v.last() {
            if parse(c).is_some_and(|(cmd, _)| cmd == "condump") {
                v.pop();
            }
        }
        if let Some(n) = last {
            let skip = v.len().saturating_sub(n);
            v.drain(..skip);
        }
        v
    }
}

/// `handle_command`'s split: the command (lower-cased) and the rest of the
/// line (trimmed); `None` for a blank line.
pub fn parse(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let (cmd, rest) = match line.find(char::is_whitespace) {
        Some(i) => (&line[..i], line[i..].trim()),
        None => (line, ""),
    };
    Some((cmd.to_lowercase(), rest.to_string()))
}

/// The commands this console runs (`accepted_commands`).
pub const ACCEPTED: &[&str] = &[
    "help",
    "clear",
    "condump",
    "play",
    "stop",
    "quit",
    "map",
    "list",
    "ents",
    "ls",
    "entities",
    "ent",
    "info",
    "get",
    "getprop",
    "set",
    "setprop",
    "fire",
    "ent_fire",
    "send",
    "toggle",
    "trigger",
    "hide",
    "show",
    "connections",
    "list_connections",
    "monster_kill",
    "kill_monster",
    "monster_revive",
    "monster_revive_all",
    "god",
    "buddha",
    "notarget",
    "setpos",
    "teleport",
    "walkto",
    "give",
    "hurt",
    "each",
    "angle",
    "take",
    "push",
    "respawn",
    "clone",
    "speed",
    "firing",
    "trail",
    "above",
    "glow",
    "arrive",
    "overlay",
    "voice",
    "gib",
    "spectate",
    "always_run",
    "damage_numbers",
    "alert_marks",
    "deathcam",
    "sound",
    "music",
    "pause",
    "quitgame",
    "r_quality",
    "r_renderer",
    "r_list",
    "r_info",
    "skycycle",
    "r_skycycle",
    "tip",
    // The HUD and Play's messages (`hud.rs`, `view_messages.rs`).
    "hudstyle",
    "hudtext",
    "hudopacity",
    "hudfade",
    "fps",
    "message",
    "message2",
    "message3",
    // Entities and I/O (`console_io.rs`).
    "outputs",
    "inputs",
    "connect",
    "disconnect",
    "spawn",
    "delete",
    "kill",
    "tint",
    "portal_list",
    "portal_create",
    "portal_link",
    "portal_color",
    "portal_enable",
    "portal_disable",
    "portal_delete",
    // Play, saves, view distance and fog (`console_view.rs`).
    "noclip",
    "physics",
    "saves",
    "listsaves",
    "cam",
    "camera",
    // Save games (`savegame_ui.rs`).
    "save",
    "savegame",
    "load",
    "loadgame",
    "quicksave",
    "qs",
    "quickload",
    "ql",
    // Soma's controls (`fio_sim::phys_console`).
    "phys_gravity",
    "phys_timescale",
    "phys_friction",
    "phys_damping",
    "phys_sleep",
    "phys_info",
    "phys",
    "phys_reset",
    "phys_mode",
    "r_viewdistance",
    "r_culldistance",
    "r_cullfogdist",
    "r_cullfogdistance",
    "viewdistance",
    "culldistance",
    "cullfogdist",
    "cullfogdistance",
    "farplane",
    "r_distancefog",
    "distancefog",
    "r_fogdistance",
    "fogdistance",
    "fogdist",
    "r_fogstart",
    "fogstart",
    "r_fogend",
    "fogend",
    "r_fogdensity",
    "fogdensity",
    "r_fogcolor",
    "r_fogcolour",
    "fogcolor",
    "fogcolour",
    "r_clearcolor",
    "r_ambient",
    "ambient",
    // The map's picture (the Player Start's), for a while.
    "r_brightness",
    "brightness",
    "r_contrast",
    "contrast",
    "r_exposure",
    "exposure",
    // Advanced's material maps (owner additions, [`RUST_COMMANDS`]).
    "r_parallax",
    "r_lodbias",
    "image_lodbias",
    // The edges (`antialias.rs`).
    "antialiasing",
    "aa",
    "r_shadows",
    "shadows",
    "r_wireframe",
    "wireframe",
    // Collision (`collision_ui.rs`).
    "showcollision",
    "collisionvis",
    "collision",
    "collisions",
    "pick",
    // The program itself, and the debug drawing (`console_tools.rs`).
    "bind",
    "use",
    "missing",
    "dice",
    "diceroll",
    "random",
    "seed",
    "achievements",
    "pos",
    "r_presentation",
    "r_vsync",
    "vsync",
    "r_waterquality",
    "waterquality",
    "reflections",
    "playershadows",
    "radiosity",
    "decalfade",
    "sg",
    "hitboxes",
    "debugsounds",
    // The players.
    "screenshot",
    "ss",
    // The AI (`ai_debug_ui.rs`).
    "monsterdebug",
    "botbrains",
    "botdebug",
    "nav_record",
    "nav_show",
];

/// Python's commands this console does not run, and why: each works on a
/// part of Fio the Rust version does not have. Typed, they say so.
pub const UNAVAILABLE: &[(&[&str], &str)] = &[];

/// Why Python's `cmd` does not run here (`None`: it does, or is not one).
pub fn unavailable(cmd: &str) -> Option<&'static str> {
    UNAVAILABLE
        .iter()
        .find(|(names, _)| names.contains(&cmd))
        .map(|(_, why)| *why)
}

/// The words Python's `pick` takes that this one does not, and why.
pub const PICK_UNAVAILABLE: &[(&str, &str)] = &[];

/// Commands this console has that Python's does not: features of Rust Fio
/// alone, added at the owner's request (each in [`ACCEPTED`] and worded in
/// [`HELP_SECTIONS`]): Advanced's global parallax scale and its texture LOD
/// bias (Doom 3's `image_lodBias` is accepted as a name for the latter), and
/// the bounces of its sky light (`radiosity`);
/// antialiasing; and sending a monster somewhere.
pub const RUST_COMMANDS: &[&str] = &[
    "screenshot",
    // What the right mouse button does, for a key of the user's (`bind E use`).
    "use",
    "r_brightness",
    "brightness",
    "r_contrast",
    "contrast",
    "r_exposure",
    "exposure",
    "r_parallax",
    "r_lodbias",
    "image_lodbias",
    "antialiasing",
    "aa",
    "playershadows",
    "radiosity",
    "walkto",
    "give",
    "hurt",
    "each",
    "angle",
    "take",
    "push",
    "respawn",
    "clone",
    "speed",
    "firing",
    "trail",
    "above",
    "glow",
    "arrive",
    "overlay",
    "voice",
    "gib",
    "spectate",
    "always_run",
    "damage_numbers",
    "alert_marks",
    "deathcam",
    "sound",
    "music",
    "pause",
    "quitgame",
    "nav_record",
    "nav_show",
    "dice",
    "diceroll",
    "random",
    "seed",
    "achievements",
];

pub use fio_logic::commands::{user_only, USER_ONLY};

/// Every command Python's console accepts (`ConsoleCommandHandler.commands`):
/// one the app has not ported says so instead of "Unknown command".
pub const PYTHON_COMMANDS: &[&str] = &[
    "bind",
    "help",
    "play",
    "stop",
    "list",
    "entities",
    "ents",
    "ls",
    "monster_kill",
    "kill_monster",
    "monster_revive",
    "monster_revive_all",
    "botbrains",
    "botdebug",
    "monsterdebug",
    "debugsounds",
    "missing",
    "ent",
    "info",
    "fire",
    "ent_fire",
    "trigger",
    "send",
    "toggle",
    "setprop",
    "set",
    "getprop",
    "get",
    "outputs",
    "inputs",
    "connect",
    "disconnect",
    "spawn",
    "pick",
    "delete",
    "kill",
    "list_connections",
    "connections",
    "physics",
    "phys_gravity",
    "phys_timescale",
    "phys_friction",
    "phys_damping",
    "phys_sleep",
    "phys_info",
    "phys_reset",
    "phys_mode",
    "phys",
    "setpos",
    "pos",
    "teleport",
    "ss",
    "hudstyle",
    "hudtext",
    "hudopacity",
    "hudfade",
    "message",
    "tip",
    "message2",
    "message3",
    "cam",
    "camera",
    "noclip",
    "god",
    "buddha",
    "clear",
    "condump",
    "quit",
    "fps",
    "map",
    "save",
    "savegame",
    "load",
    "loadgame",
    "quicksave",
    "qs",
    "quickload",
    "ql",
    "saves",
    "listsaves",
    "r_list",
    "r_quality",
    "r_renderer",
    "r_presentation",
    "r_wireframe",
    "r_shadows",
    "r_waterquality",
    "r_vsync",
    "r_clearcolor",
    "r_info",
    "r_viewdistance",
    "r_culldistance",
    "r_cullfogdist",
    "r_cullfogdistance",
    "r_distancefog",
    "r_fogdistance",
    "r_fogstart",
    "r_fogend",
    "r_fogdensity",
    "r_fogcolor",
    "r_fogcolour",
    "r_ambient",
    "skycycle",
    "r_skycycle",
    "wireframe",
    "shadows",
    "waterquality",
    "vsync",
    "viewdistance",
    "culldistance",
    "cullfogdist",
    "cullfogdistance",
    "farplane",
    "distancefog",
    "fogdistance",
    "fogdist",
    "fogstart",
    "fogend",
    "fogdensity",
    "fogcolor",
    "fogcolour",
    "ambient",
    "hide",
    "show",
    "tint",
    "notarget",
    "sg",
    "hitboxes",
    "reflections",
    "decalfade",
    "showcollision",
    "collisionvis",
    "collision",
    "collisions",
    "portal_list",
    "portal_create",
    "portal_link",
    "portal_color",
    "portal_enable",
    "portal_disable",
    "portal_delete",
];

/// `help`'s wording (`HELP_SECTIONS`, as plain text): (title, intro,
/// [(names, usage)]). Only the words: what is listed is what the app's
/// dispatcher accepts ([`help_text`]).
pub type HelpSection = (
    Option<&'static str>,
    Option<&'static str>,
    &'static [(&'static [&'static str], &'static str)],
);

pub const HELP_SECTIONS: &[HelpSection] = &[
    (None, None, &[
        (&["clear"], "- Clear console"),
        (&["help"], "- Show this help"),
        (&["play"], "- Start Play, as the Play button does"),
        (&["stop"], "- Stop the Play that is running and return to the editor"),
        (&["condump"], "[N] - Write the console history (or only its last N messages) to logs/console.txt; an existing file is never overwritten"),
        (&["screenshot"], "- Save what the view shows as a JPEG; the console says where, with a link that opens it"),
        (&["fps"], "- Toggle FPS display"),
        (&["bind"], "<key> <command> - Bind a key to a console command (no arguments opens the bind dialog)"),
        (&["use"], "- Use, pick up or put down, as the right mouse button does in Play; after 'bind E use' the prompts show E"),
        (&["pos"], "- Show the camera's position over the 3D view, or hide it"),
        (&["hudstyle", "hudtext"], "0|1|2|3|4 [font] - Hide/select the HUD font (1 Rushford, 2 O.K. Retro, 3 HornetDisplay, 4 LCD/custom)"),
        (&["hudopacity"], "0..100 - Set HUD opacity"),
        (&["hudfade"], "0|1 - Enable/disable damage-driven HUD fading"),
        (&["message"], "\"text\" - Show a timed message on the first play-view line"),
        (&["tip"], "\"[KEY] words\" - Show a key tip: the keycap with the words beside it"),
        (&["message2"], "\"text\" - Show a timed message on the second play-view line"),
        (&["message3"], "\"text\" - Show a timed Rushford-font message on the third play-view line"),
        (&["map"], "<name> [with <kit>] - Load a different map; in a game, a map of yours with what the game needs"),
        (&["achievements"], "[clear] - The achievements the player has in this map or game; clear forgets them, so that each can be given again"),
        (&["dice", "diceroll"], "[2d6+3 [target] [advantage|disadvantage]] [silent|text|console|window [view|NAME]] [scale N] [size WxH] [speed N] [hold S] [times N] [for WORDS] [seed N] - Roll dice (alone: the Dice window); dice help, dice odds 2d6+3 10, dice results, dice clear"),
        (&["random"], "[low high] - A random number, 1 to 100 unless told otherwise"),
        (&["seed"], "[number or word|new] - What the random numbers come from: show it, keep every Play at one, or a new one each Play"),
        (&["quit"], "- Quit Fio at once (no confirmation; unsaved changes are lost)"),
    ]),
    (Some("Save / Load (Play Session)"), None, &[
        (&["save", "savegame"], "[name] - Save the current play session (Play Mode only)"),
        (&["load", "loadgame"], "[name] - Load a saved play session"),
        (&["quicksave", "qs"], "- Save to the quicksave slot"),
        (&["quickload", "ql"], "- Load the quicksave slot"),
        (&["saves", "listsaves"], "- List available save files"),
    ]),
    (Some("Entity / I/O Commands"), None, &[
        (&["list", "ents", "ls", "entities"], "- List all entities"),
        (&["ent", "info"], "<name> - Show entity details"),
        (&["spawn"], "<type> - Spawn a new entity: prop, light, worldchanger or playerstart"),
        (&["delete", "kill"], "<name> - Remove an entity from the scene; delete all <type> - Remove all entities of a type (with confirmation)"),
        (&["set", "setprop"], "<ent> <prop> <val> - Modify a property"),
        (&["get", "getprop"], "<ent> <prop> - Read a property value"),
        (&["fire", "ent_fire"], "<ent> <output> [param]"),
        (&["send"], "<ent> <input> [param]"),
        (&["trigger"], "- Smart toggle for doors/triggers"),
        (&["toggle"], "- Flip an entity's state"),
    ]),
    (Some("Connection Management"), None, &[
        (&["outputs"], "<ent> - List available outputs for type"),
        (&["inputs"], "<ent> - List available inputs for type"),
        (&["connections", "list_connections"], "<ent> - Show active I/O links"),
        (&["connect"], "<src> <out> <tgt> <in> [delay]"),
        (&["disconnect"], "<src> <out> <tgt> <in>"),
    ]),
    (Some("Monsters"), None, &[
        (&["botbrains"], "- What the bots of a game have learned: opens or closes the window"),
        (&["botdebug"], "[on|off] - Floating live decisions: overview and one tab per bot"),
        (&["monsterdebug"], "[on|off] - Floating Monster Debug window: overview, inspector, perception, combat, patrol (F7 in play)"),
        (&["debugsounds"], "[on|off] - Play: draw each noise as a fading disc on the floor, as far as monsters can hear it and cut by walls; no argument switches it"),
        (&["monster_kill", "kill_monster"], "<name> - Instantly kill a named monster"),
        (&["walkto"], "<monster> <place> - Play: walk to an object, !player or x y z; no place: stop"),
        (&["pick"], "- Play: pause the world and select a monster, door, mover or physics Prop; show its name and UUID in the view. Then type what to do to it (monster: kill, unkill, debug; door: open, close; mover: fire; Prop: freeze, unfreeze): it happens when the console closes"),
    ]),
    (Some("Game"), Some("For the console and for a LogicCommand. <who> is a name, a UUID, !player or !activator; a <place> is any of those, or x y z."), &[
        (&["give"], "<who> <what> [amount] - Play: a monster or !player gets health, ammo, armour, key <name> or an item"),
        (&["take"], "<who> <what> [amount or all] - Play: take ammo, armour, key <name>, an item or all from a monster or !player"),
        (&["hurt"], "<who> <amount> [by <whom>] [with <kind>] - Play: damage a monster, !player or an explosive Prop; below 0 heals. by: who did it, as if they had struck. with: melee, bullet, projectile, explosion..."),
        (&["push"], "<who> <way> <speed> - Play: push a monster, !player or physics Prop up, down, forward, back, left, right or toward a place (below 0: away)"),
        (&["angle"], "[who] <degrees or entity> - Play: turn the player, or an entity, that far to the right (below 0: left), or to face an entity"),
        (&["respawn", "monster_revive"], "<who> [place] - Bring a monster, !player or Prop back, there or where it began (the old name monster_revive: where it fell). In the editor: a monster alive again"),
        (&["monster_revive_all"], "- Every monster alive again where it fell (each monster respawn: where it began)"),
        (&["clone"], "<entity> [place] - Another one with a UUID of its own, there or beside it; in Play for that Play alone, as the original began it"),
        (&["speed"], "<world, sky, !player or monster> <times> - Play: how fast it goes, 1 as usual: all of the world, day and night alone, or one of them"),
        (&["firing"], "<!player or monster> <times> - Play: how fast it shoots, 1 as usual"),
        (&["trail"], "<!player or monster> [on|off] - Play: it leaves the trail behind it that flyers do"),
        (&["above"], "<!player or monster> [picture] [| picture] - Play: a picture of assets/ over its head and, after the bar, one on its body; without one, nothing"),
        (&["glow"], "<!player or monster> [red green blue] - Play: they give off light in that colour; without one, no more   (example: glow !player 255 31 26)"),
        (&["arrive"], "<who or place> [red green blue] - Play: light, fire and rings of that colour rise round them, as round who has just come; without a colour they are white   (example: arrive Goblin 255 125 8)"),
        (&["overlay"], "<!player or monster> [red green blue] - Play: something in that colour writhes round the edges of their screen; it comes in a second and, without a colour, goes in two   (example: overlay !player 255 72 20)"),
        (&["voice"], "<!player or monster> [sound] - Play: a sound of assets/sounds goes along with them, over and over; without one it comes to its end   (example: voice !player engine-room.wav)"),
        (&["gib"], "<!player or monster> [by <whom>] - Play: a dead body is blown to pieces: blood, a shake of the view, no corpse   (example: gib Goblin by !player)"),
        (&["spectate"], "<who> ... [| more] - Play: left click sees through the eyes of these, right click from behind them, Space flies free; off: no more   (example: spectate Rook Fern | V: join)"),
        (&["always_run"], "[on|off] - Play: players run, and walk with Shift held"),
        (&["damage_numbers"], "[on|off] - Play: what a hit took is seen over the head of whoever it hit, as -14"),
        (&["deathcam"], "<killer or none> [| what is said [| who is dead]] - Play: the dead player follows them, turning the camera with the mouse; a click is the game's Mouse1; off: no more   (example: deathcam Gooch | Killed by Gooch with Pistol)"),
        (&["alert_marks"], "[on|off] - Play: the ? and ! over monsters that have noticed something"),
        (&["music"], "[file] [times] - Play: music of assets/music over and over, everywhere, as loud as the Music volume times so much; without a file it comes to its end. \"Track 01 Intro.ogg\" and \"Track 01 Ending.ogg\" beside it are heard once, first and last   (example: music \"Track 01.ogg\" 0.4)"),
        (&["sound"], "<file> [place] - Play: play a sound of assets/sounds or assets/music once, there or everywhere"),
        (&["pause"], "[on|off] - Play: open or close the pause menu; no argument switches it"),
        (&["quitgame"], "- Play: ask the player whether to quit the game, as the pause menu's Quit does; Yes stops Play, and closes Fio only where it was started for the game alone"),
        (&["each"], "<type or tag colour> <command> - Run a command on every one: each monster setprop team 2"),
    ]),
    (Some("Visibility & Tint"), None, &[
        (&["hide"], "<name> - Hide a brush or entity"),
        (&["show"], "<name> - Show a hidden brush or entity"),
        (&["tint"], "<name> <R> <G> <B> - Set tint colour (0-255) or 'clear'"),
    ]),
    (Some("Rendering"), None, &[
        (&["ss"], "- Toggle split-screen mode (F9)"),
        (&["r_list"], "- Show all current render settings"),
        (&["r_info"], "- Detailed renderer status (same as r_list)"),
        (&["r_quality"], "[auto|low|medium|high|ultra] - How much is drawn, for this computer's graphics (saved to settings)"),
        (&["r_renderer"], "- Says that there is one renderer: how much it draws is r_quality"),
        (&["r_parallax"], "[scale] - Full lighting: depth of parallax mapping, times each texture's own (0 off, 1 default, at most 4; saved to settings)"),
        (&["r_lodbias", "image_lodbias"], "[bias] - Full lighting: texture mip bias, negative sharper, positive blurrier (-16..16, 0 default; saved to settings)"),
        (&["antialiasing", "aa"], "[0|1|2|4|8|default] - Smooth edges: 0 or off none, 1 an edge filter (what no number means), 2, 4 or 8 that many samples a pixel; default: goes by the quality (saved to settings)"),
        (&["r_presentation"], "[reset] - Frame timings of Fio's window"),
        (&["r_wireframe", "wireframe"], "[on|off] - Wireframe display (View > Display); off returns to the previous mode"),
        (&["r_shadows", "shadows"], "- Toggle shadows"),
        (&["r_waterquality", "waterquality"], "[cheap|expensive] - Debug cap: cheap forces all water cheap; expensive lets each brush's High quality decide"),
        (&["r_vsync", "vsync"], "- Toggle VSync (saved to settings)"),
        (&["r_clearcolor"], "r g b - Set background colour (the fog colour: r_fogcolor)"),
    ]),
    (Some("View Distance & Far-Plane Fog"),
     Some("Fog always reaches full opacity before the clip, so pulling the view distance in never makes geometry pop. Fire these from a logic_command entity to drive them from the I/O system."), &[
        (&["r_viewdistance", "viewdistance", "r_culldistance", "culldistance", "r_cullfogdist", "cullfogdist", "r_cullfogdistance", "cullfogdistance", "farplane"], "<units> - Max render/cull/fog distance"),
        (&["r_distancefog", "distancefog"], "[on|off] - Toggle far-plane fog"),
        (&["r_fogdistance", "fogdistance", "fogdist"], "<start> <end> | auto - Where fog ramps up and goes opaque"),
        (&["r_fogstart", "fogstart"], "<units> | auto - Where fog begins"),
        (&["r_fogend", "fogend"], "<units> | auto - Where fog is fully opaque"),
        (&["r_fogdensity", "fogdensity"], "<value> - 0 = linear ramp; higher thickens the near half"),
        (&["r_fogcolor", "r_fogcolour", "fogcolor", "fogcolour"], "<R> <G> <B> - Fog colour, and the sky behind it"),
        (&["r_ambient", "ambient"], "<level> | <R> <G> <B> | off | default - Global omnidirectional light (no entity added); default: the map's own"),
        (&["r_brightness", "brightness"], "[<0 to 3> | default] - How bright the picture is: 1 as made; default: the map's own (not saved)"),
        (&["r_contrast", "contrast"], "[<0.5 to 2> | default] - Full lighting: how far light and dark are apart; default: the map's own (not saved)"),
        (&["r_exposure", "exposure"], "[<-4 to 4> | default] - Full lighting: each 1 up takes in twice the light; default: the map's own (not saved)"),
        (&["skycycle", "r_skycycle"], "[speed <x> | stage <n> | seek <seconds> | hold | go | restart] - Play: the map's sky cycle (time of day)"),
    ]),
    (Some("Movement & Physics"), None, &[
        (&["physics"], "on/off/toggle - Player movement physics"),
        (&["phys_gravity"], "<units/s2> - Global dynamic-body gravity"),
        (&["phys_timescale"], "<multiplier> - Dynamic-body simulation speed (0 pauses)"),
        (&["phys_friction"], "<multiplier> - Global friction multiplier"),
        (&["phys_damping"], "<multiplier> - Global damping multiplier"),
        (&["phys_sleep"], "on/off/toggle - Automatic body sleeping"),
        (&["phys_info", "phys"], "- Show global physics controls"),
        (&["phys_reset"], "- Restore physics defaults"),
        (&["phys_mode"], "[off|soma] - The Physics setting (saved): Off or Soma, from the next Play"),
        (&["setpos", "teleport"], "x y z, or <ent> <place>: an object, !player or x y z"),
        (&["cam", "camera"], "[1|2|3] [seconds] - Play's camera: 1 first person, 2 third person, 3 overhead; alone, the next one"),
    ]),
    (Some("Portals"), None, &[
        (&["portal_list"], "- List all portals and their links"),
        (&["portal_create"], "<name1> <name2> [x y z] - Create a linked portal pair"),
        (&["portal_link"], "<name> <target> - Link an existing portal to another"),
        (&["portal_color"], "<name> <R> <G> <B> - Set rim colour (0-255)"),
        (&["portal_enable"], "<name> - Activate a portal"),
        (&["portal_disable"], "<name> - Deactivate a portal"),
        (&["portal_delete"], "<name> [and_pair] - Remove portal(s)"),
    ]),
    (Some("Debug"), None, &[
        (&["sg"], "- Toggle spatial grid visualisation"),
        (&["hitboxes"], "[1|0] - Outline monsters' actual hit spheres (pink)"),
        (&["reflections"], "[1|0] - All screen-space reflections (water, and shiny surfaces with full lighting) on or off"),
        (&["playershadows"], "[1|0] - Players and monsters throw shadows (off by default; alone it switches; saved to settings)"),
        (&["radiosity"], "[1|0] - Full lighting, under a sky: bounce lighting from the sky (off as Fio starts, unless the map has it on)"),
        (&["decalfade"], "[distance] - How far wet decals reflect (default 1536; 0 = never)"),
        (&["showcollision", "collisionvis", "collision", "collisions"], "[on|off|mesh|aabb|all] - Collision wireframes"),
        (&["god"], "- Toggle invincibility"),
        (&["buddha"], "- Toggle buddha mode (health cannot go below 2)"),
        (&["noclip"], "- Toggle noclip"),
        (&["nav_record"], "[mesh|patrol|pause|resume|undo|node|stop] - Record navigation as you walk"),
        (&["nav_show"], "[on|off|toggle|next|prev|all|patrols|movers|mesh] - See the navigation in Play"),
        (&["notarget"], "- Toggle notarget (monsters ignore the player)"),
        (&["missing"], "[clear] - List every file asked for this session and not found; missing clear forgets them"),
    ]),
];

/// `help`'s text (`help_sections` + `cmd_help`): the table with every name
/// the dispatcher does not accept dropped, then "Other Commands" for any
/// accepted name the table does not word.
pub fn help_text(accepted: &[&str]) -> String {
    let mut out = vec![
        "Here is a full list of all available commands:".to_string(),
        String::new(),
    ];
    let mut worded: Vec<&str> = Vec::new();
    for (title, intro, entries) in HELP_SECTIONS {
        let kept: Vec<(Vec<&str>, &str)> = entries
            .iter()
            .filter_map(|(names, usage)| {
                let names: Vec<&str> = names
                    .iter()
                    .copied()
                    .filter(|n| accepted.contains(n))
                    .collect();
                (!names.is_empty()).then_some((names, *usage))
            })
            .collect();
        if kept.is_empty() {
            continue;
        }
        if let Some(t) = title {
            out.push(format!("=== {t} ==="));
        }
        if let Some(i) = intro {
            out.push(i.to_string());
        }
        for (names, usage) in kept {
            worded.extend(&names);
            let label = names.join(" / ");
            out.push(if usage.is_empty() {
                label
            } else {
                format!("{label} {usage}")
            });
        }
    }
    let mut others: Vec<&str> = accepted
        .iter()
        .copied()
        .filter(|n| !worded.contains(n))
        .collect();
    others.sort_unstable();
    others.dedup();
    if !others.is_empty() {
        out.push("=== Other Commands ===".into());
        out.extend(others.iter().map(|s| s.to_string()));
    }
    out.join("\n")
}

/// `write_console_dump`: the entries as plain text in a new file in `dir`
/// (`console.txt`, else `console_1.txt` ...; never overwritten). Returns
/// its path.
pub fn write_dump(dir: &Path, entries: &[Entry]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let mut text = String::new();
    for e in entries {
        text.push_str(&e.plain());
        text.push('\n');
    }
    let mut index = 0;
    loop {
        let name = if index == 0 {
            "console.txt".to_string()
        } else {
            format!("console_{index}.txt")
        };
        let path = dir.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(text.as_bytes())?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => index += 1,
            Err(e) => return Err(e),
        }
    }
}

/// `find_entity_by_name`: the first brush with that name, else the first
/// thing.
pub fn find_by_name(world: &World, name: &str) -> Option<ObjectRef> {
    if name.is_empty() {
        return None;
    }
    let brush = world
        .brushes
        .named(name)
        .first()
        .map(|&r| ObjectRef::Brush(world.brushes.handle(r)));
    brush.or_else(|| {
        Some(ObjectRef::Thing(
            world.things.handle(*world.things.named(name).first()?),
        ))
    })
}

/// The object `word` means: by its name, else by its UUID (Rust only).
pub fn find_object(world: &World, word: &str) -> Option<ObjectRef> {
    find_by_name(world, word).or_else(|| world.lookup_id(word))
}

/// `on`/`off`-style switch words (`_parse_switch`): `Some(true)` for on.
pub fn switch(arg: &str) -> Option<bool> {
    match arg.trim().to_lowercase().as_str() {
        "on" | "1" | "true" | "yes" => Some(true),
        "off" | "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_here_is_one_of_pythons_and_has_help() {
        let help = help_text(ACCEPTED);
        for c in ACCEPTED {
            assert!(
                PYTHON_COMMANDS.contains(c) || RUST_COMMANDS.contains(c),
                "'{c}' is neither a Python console command nor one of Rust Fio's own"
            );
        }
        // Every one is in `help`, in a section of its own words.
        assert!(!help.contains("Other Commands"), "{help}");
        for c in RUST_COMMANDS {
            assert!(
                ACCEPTED.contains(c) && !PYTHON_COMMANDS.contains(c),
                "'{c}'"
            );
            assert!(
                help.lines().any(|l| l.split([' ', '/']).any(|w| w == *c)),
                "help has no line for '{c}'"
            );
        }
        for c in [
            "help",
            "list",
            "getprop",
            "setprop",
            "ent_fire",
            "notarget",
            "setpos",
            "r_quality",
            "r_renderer",
            "skycycle",
            "r_parallax",
            "r_lodbias",
            "image_lodbias",
        ] {
            assert!(
                help.lines().any(|l| l.split([' ', '/']).any(|w| w == c)),
                "help has no line for '{c}'"
            );
        }
        // What map logic may not run is still a command a person can.
        for c in ["r_quality", "r_renderer", "quit", "condump", "play", "stop"] {
            assert!(user_only(c) && ACCEPTED.contains(&c));
        }
    }

    /// A new command is the user's alone until somebody puts it in one of
    /// `fio_logic::commands`' lists.
    #[test]
    fn whether_a_map_may_run_it_is_decided_for_every_command() {
        use fio_logic::commands::MAP_MAY;
        for c in ACCEPTED {
            let (may, not) = (MAP_MAY.contains(c), USER_ONLY.contains(c));
            assert!(
                may != not,
                "'{c}': may a map or a game's code run it? Say so in fio_logic::commands"
            );
            assert_eq!(user_only(c), not, "'{c}'");
        }
        for c in MAP_MAY.iter().chain(&USER_ONLY) {
            assert!(ACCEPTED.contains(c), "'{c}' is no command");
        }
        assert!(user_only("a_new_one"));
    }

    #[test]
    fn lines_split_into_a_lower_case_command_and_its_arguments() {
        assert_eq!(parse("  "), None);
        assert_eq!(parse("HELP"), Some(("help".into(), "".into())));
        assert_eq!(
            parse("set  door1 hidden   true "),
            Some(("set".into(), "door1 hidden   true".into()))
        );
        assert_eq!(
            parse("message \"Hi there\""),
            Some(("message".into(), "\"Hi there\"".into()))
        );
    }

    #[test]
    fn history_browses_as_quake_does() {
        let mut c = Console::new();
        assert_eq!(c.history_up(), None);
        c.add_history("help");
        c.add_history("list");
        c.add_history("list"); // a repeat is not added
        assert_eq!(c.history_up(), Some("list"));
        assert_eq!(c.history_up(), Some("help"));
        assert_eq!(c.history_up(), None);
        assert_eq!(c.history_down(), Some("list"));
        assert_eq!(c.history_down(), Some("")); // past the newest: an empty line
        assert_eq!(c.history_down(), None);
    }

    #[test]
    fn the_history_keeps_its_last_thousand_and_dumps_without_its_own_echo() {
        let mut c = Console::new();
        for i in 0..HISTORY_LIMIT + 5 {
            c.log("Info", format!("m{i}"));
        }
        assert_eq!(c.entries().len(), HISTORY_LIMIT);
        assert_eq!(c.entries()[0].plain(), "[Info] m5");
        c.echo("condump 2");
        let d = c.dump_entries(Some(2));
        assert_eq!(
            d.iter().map(Entry::plain).collect::<Vec<_>>(),
            ["[Info] m1003", "[Info] m1004"]
        );
        let dir = std::env::temp_dir().join(format!("fio-condump-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = write_dump(&dir, &d).unwrap();
        let b = write_dump(&dir, &d).unwrap();
        assert!(a.ends_with("console.txt") && b.ends_with("console_1.txt"));
        assert_eq!(
            std::fs::read_to_string(&a).unwrap(),
            "[Info] m1003\n[Info] m1004\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn help_lists_only_what_runs_and_words_the_rest_as_other() {
        let t = help_text(&["help", "clear", "set", "zzz_new"]);
        assert!(t.contains("\nclear - Clear console"));
        assert!(
            t.contains("=== Entity / I/O Commands ===\nset <ent> <prop> <val> - Modify a property")
        );
        assert!(
            !t.contains("setprop"),
            "a name the dispatcher does not take is dropped"
        );
        assert!(
            !t.contains("Portals"),
            "a section with nothing accepted is dropped"
        );
        assert!(t.ends_with("=== Other Commands ===\nzzz_new"));
    }

    #[test]
    fn the_filter_shows_one_category_and_every_echo() {
        let mut c = Console::new();
        c.log("Info", "a");
        c.log("Error", "b");
        c.echo("x");
        c.filter = Some("Error".into());
        assert_eq!(
            c.shown().map(Entry::plain).collect::<Vec<_>>(),
            ["[Error] b", "] x"]
        );
    }

    /// A toast shows under All, "Toasts" and its own category; a repeat
    /// within TOAST_REPEAT is counted on its card, a later one is new.
    #[test]
    fn a_toast_shows_under_toasts_and_its_category_and_counts_repeats() {
        let mut c = Console::new();
        let t0 = Instant::now();
        let msg = "Soma: Object Crate has no mass (defaulting to 20KG)";
        c.toast_at(ToastLevel::Warning, msg, Some("Soma"), t0);
        c.log("Info", "a");
        c.toast_at(
            ToastLevel::Warning,
            msg,
            Some("Soma"),
            t0 + Duration::from_millis(1500),
        );
        c.toast_at(
            ToastLevel::Warning,
            msg,
            Some("Soma"),
            t0 + Duration::from_millis(3000),
        );
        assert_eq!(
            c.entries().len(),
            2,
            "both repeats were within 2 s of the last"
        );
        assert_eq!(c.entries()[0].plain(), format!("{msg}  \u{d7}3"));
        c.toast_at(
            ToastLevel::Warning,
            msg,
            Some("Soma"),
            t0 + Duration::from_millis(5500),
        );
        assert_eq!(c.entries().len(), 3);
        assert_eq!(c.entries()[2].plain(), msg);
        c.toast_at(ToastLevel::Info, "plain", None, t0);
        for (f, n) in [
            (None, 4),
            (Some("Toasts"), 3),
            (Some("Soma"), 2),
            (Some("Info"), 1),
            (Some("Error"), 0),
        ] {
            c.filter = f.map(str::to_string);
            assert_eq!(c.shown().count(), n, "{f:?}");
        }
        assert_eq!(ToastLevel::Warning.style().accent, [0xF0, 0x80, 0x00]);
    }
}

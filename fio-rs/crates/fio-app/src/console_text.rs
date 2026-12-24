//! How the Debug Console words and colours what it shows
//! (`editor/debug_console.py`): the colours, bold file names and links in a
//! line ([`highlight`]), what the toolbar and the filter column hide
//! ([`Hide`]), which names may be links ([`LinkedNames`]) and how a toast's
//! card fades ([`ToastFades`]). Window-free; `console_ui.rs` draws it.

use crate::console::ToastLevel;
use fio_json::Value;
use fio_world::journal::{Cursor, Drained, STATE};
use fio_world::World;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

type Rgb = [u8; 3];

/// `ENT_STYLE` / `FIRE_STYLE` / `EMPTY_STYLE`, `[Delayed]`, the arrow and a
/// web link.
const ENTITY: Rgb = [0xF0, 0x80, 0x00];
const FIRE: Rgb = [0x66, 0xBB, 0x6A];
const EMPTY: Rgb = [0xE3, 0x53, 0x35];
const DELAYED: Rgb = [0xFF, 0xB7, 0x4D];
const URL: Rgb = [0x26, 0xA6, 0x9A];

/// The log's ground (`_CONSOLE_BG`) and a card's (`_tint`'s).
pub const CONSOLE_BG: Rgb = [0x1a, 0x1a, 0x1a];
const CARD_GROUND: Rgb = [0x1b, 0x1b, 0x1b];
/// A group's outline and body (`BANNER_BORDER`, `BANNER_BODY`).
pub const GROUP_BORDER: Rgb = [0x4A, 0x6B, 0x73];
pub const GROUP_BODY: Rgb = [0x14, 0x1b, 0x1c];

/// `CARD_CATEGORIES`: lines drawn as cards, like a toast's.
pub const CARD_CATEGORIES: [&str; 3] = ["IO", "Collision", "Speaker"];

/// `_FILE_EXTENSIONS`.
const FILE_EXTENSIONS: [&str; 36] = [
    "png", "jpg", "jpeg", "gif", "bmp", "tga", "webp", "hdr", "exr", "dds", "ktx", "svg", "ico",
    "wav", "mp3", "ogg", "flac", "json", "obj", "mtl", "glb", "gltf", "bin", "fbx", "ttf", "otf",
    "fiopak", "txt", "md", "csv", "py", "cfg", "ini", "log", "mp4", "webm",
];

/// `_mix` / `_tint`: `colour` moved `amount` (0..1) of the way to `toward`.
pub fn mix(colour: Rgb, toward: Rgb, amount: f32) -> Rgb {
    std::array::from_fn(|i| {
        (colour[i] as f32 + (toward[i] as f32 - colour[i] as f32) * amount).round_ties_even() as u8
    })
}

/// A card's (bar, ink, body) for a line of `category`: I/O in the info
/// toast's blue, the others in their own colour.
pub fn card_colours(category: &str, colour: Rgb) -> Option<(Rgb, Rgb, Rgb)> {
    if !CARD_CATEGORIES.contains(&category) {
        return None;
    }
    if category == "IO" {
        let s = ToastLevel::Info.style();
        return Some((s.accent, s.text, s.body));
    }
    Some((colour, colour, mix(CARD_GROUND, colour, 0.16)))
}

/// The colour of a line of `category` saying `text`: a plugin's by what it
/// says (`_plugin_message_color`: errors before loads), a cutscene's red
/// when it failed, else the category's own.
pub fn line_colour(category: &str, text: &str) -> Rgb {
    match category {
        "Plugins" => {
            let t = text.to_lowercase();
            let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
            // The words are looked for after the "[Plugins]" tag, as well
            // as in it (it holds none of them).
            if has(&[
                "fail",
                "error",
                "exception",
                "traceback",
                "not a fioplugin",
                "exposes no",
                "skipped",
            ]) {
                [0xEF, 0x53, 0x50]
            } else if has(&["load", "enabled", "bundled", "register"]) {
                [0x66, 0xBB, 0x6A]
            } else {
                [0x42, 0xA5, 0xF5]
            }
        }
        "Cutscene" if text.to_uppercase().starts_with("FAILED:") => [0xEF, 0x53, 0x50],
        _ => crate::console::category_color(category),
    }
}

/// What a click on part of a line does.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// Show only the lines about this brush or entity (`filter:NAME`).
    Entity(String),
    /// Open the page in the browser.
    Url(String),
}

/// A run of a line in one look.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub text: String,
    /// `None`: the line's own colour.
    pub color: Option<Rgb>,
    pub bold: bool,
    pub link: Option<Link>,
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `\w` (Unicode, as Python's `re`), for word boundaries.
fn is_wide_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether a file extension starts at the "." at byte `at`
/// (`_RE_EXTENSION_AT`).
fn extension_at(s: &str, at: usize) -> Option<usize> {
    let rest = s.get(at..)?.strip_prefix('.')?;
    let n = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
    let ext = rest[..n].to_ascii_lowercase();
    let next = rest[n..].chars().next();
    (FILE_EXTENSIONS.contains(&ext.as_str()) && next.is_none_or(|c| !is_wide_word(c) && c != '-'))
        .then_some(at + 1 + n)
}

/// `text` (one shown line or more) cut into runs: wired names become links
/// (`Name.Input`, `Name (type=…)`, `'Name'`; `linked` says which names are),
/// web addresses links to the browser, a file's name bold, and
/// `fire_output`, `no connections`, `[Delayed]` and `->` in their colours.
pub fn highlight(text: &str, linked: &HashSet<String>) -> Vec<Piece> {
    // (start, end, shown instead, colour, bold, link), none overlapping:
    // the first to claim a run keeps it, in Python's order of passes.
    type Mark = (
        usize,
        usize,
        Option<&'static str>,
        Option<Rgb>,
        bool,
        Option<Link>,
    );
    let mut marks: Vec<Mark> = Vec::new();
    fn add(marks: &mut Vec<Mark>, m: Mark) {
        if marks.iter().all(|o| m.1 <= o.0 || o.1 <= m.0) {
            marks.push(m);
        }
    }
    let before = |i: usize| text[..i].chars().next_back();
    let after = |i: usize| text[i..].chars().next();
    // Web addresses.
    for lead in ["https://", "http://", "github.com/"] {
        for (i, _) in text.match_indices(lead) {
            if before(i).is_some_and(|c| is_wide_word(c) || c == '/') {
                continue;
            }
            let tail = i + lead.len();
            let end = text[tail..]
                .find(|c: char| c.is_whitespace() || "<>\"'".contains(c))
                .map_or(text.len(), |n| tail + n);
            if end > tail {
                let url = if lead.starts_with("http") {
                    text[i..end].to_string()
                } else {
                    format!("https://{}", &text[i..end])
                };
                add(
                    &mut marks,
                    (i, end, None, Some(URL), true, Some(Link::Url(url))),
                );
            }
        }
    }
    // The words: names first.
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (is_wide_word(c) && i < text.len(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                words.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    for &(s, e) in &words {
        let word = &text[s..e];
        let quoted = before(s) == Some('\'') && after(e) == Some('\'');
        if word == "help" && (quoted || before(s) == Some('"') && after(e) == Some('"')) {
            add(&mut marks, (s, e, None, Some(ENTITY), false, None));
            continue;
        }
        if !linked.contains(word) || !word.chars().all(is_word) {
            continue;
        }
        let dotted = after(e) == Some('.')
            && !before(s).is_some_and(|c| "=/\\".contains(c))
            && extension_at(text, e).is_none();
        let rest = text[e..].trim_start();
        let typed = rest.len() < text.len() - e && rest.starts_with("(type=");
        if quoted || dotted || typed {
            add(
                &mut marks,
                (
                    s,
                    e,
                    None,
                    Some(ENTITY),
                    true,
                    Some(Link::Entity(word.into())),
                ),
            );
        }
    }
    for &(s, e) in &words {
        if &text[s..e] == "fire_output" {
            add(&mut marks, (s, e, None, Some(FIRE), false, None));
        }
    }
    for (what, colour) in [
        ("no connections", EMPTY),
        ("0 connections", EMPTY),
        ("[Delayed]", DELAYED),
    ] {
        for (i, m) in text.match_indices(what) {
            add(
                &mut marks,
                (i, i + m.len(), None, Some(colour), false, None),
            );
        }
    }
    for (i, _) in text.match_indices(" -> ") {
        add(
            &mut marks,
            (i + 1, i + 3, Some("\u{2192}"), Some(FIRE), false, None),
        );
    }
    // A file's name (not its folders) in bold.
    for (i, c) in text.char_indices() {
        let Some(end) = (c == '.').then(|| extension_at(text, i)).flatten() else {
            continue;
        };
        let name = |c: char| is_wide_word(c) || c == '-' || c == '.';
        let s = text[..i]
            .char_indices()
            .rev()
            .take_while(|(_, c)| name(*c))
            .last()
            .map_or(i, |(j, _)| j);
        let s = s + text[s..i].len() - text[s..i].trim_start_matches('.').len();
        if s < i {
            add(&mut marks, (s, end, None, None, true, None));
        }
    }
    marks.sort_unstable_by_key(|m| m.0);
    let mut out = Vec::new();
    let mut at = 0;
    let plain = |t: &str| Piece {
        text: t.into(),
        color: None,
        bold: false,
        link: None,
    };
    for (s, e, instead, color, bold, link) in marks {
        if s > at {
            out.push(plain(&text[at..s]));
        }
        out.push(Piece {
            text: instead.unwrap_or(&text[s..e]).into(),
            color,
            bold,
            link,
        });
        at = e;
    }
    if at < text.len() {
        out.push(plain(&text[at..]));
    }
    out
}

/// The filter column's boxes ("Hide:", all off to begin with). No toast is
/// ever hidden by one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hide {
    pub movers: bool,
    pub triggers: bool,
    pub doors: bool,
    pub monsters: bool,
    pub pathfinding: bool,
    pub cutscenes: bool,
    pub plugins: bool,
}

impl Hide {
    /// Each box: its words, its tooltip and its switch.
    pub fn boxes(&mut self) -> [(&'static str, &'static str, &mut bool); 7] {
        [
            ("Movers", "Hide I/O messages from Movers", &mut self.movers),
            (
                "Triggers",
                "Hide I/O messages from Triggers",
                &mut self.triggers,
            ),
            ("Doors", "Hide I/O messages from Doors", &mut self.doors),
            (
                "Monsters",
                "Hide MonsterAI debug messages",
                &mut self.monsters,
            ),
            (
                "Pathfinding",
                "Hide monster pathfinding / patrol debug messages",
                &mut self.pathfinding,
            ),
            (
                "Cutscenes",
                "Hide cutscene load / error messages",
                &mut self.cutscenes,
            ),
            (
                "Plugins",
                "Hide plugin load / error / debug messages",
                &mut self.plugins,
            ),
        ]
    }

    /// Whether a line of `category` saying `text` is hidden.
    pub fn hides(&self, category: &str, text: &str) -> bool {
        match category {
            "IO" => {
                // `[IO] Name.Output …`: by how the source's name starts; a
                // line with no name is an unnamed trigger's.
                if text.starts_with('.') {
                    return self.triggers;
                }
                let t = text.trim_start();
                let n = t.find(|c| !is_word(c)).unwrap_or(t.len());
                n > 0
                    && t[n..].starts_with('.')
                    && (self.movers && t.starts_with("Mover")
                        || self.triggers && t.starts_with("Trigger")
                        || self.doors && t.starts_with("Door"))
            }
            "MonsterAI" => self.monsters,
            "Pathfinding" => self.pathfinding,
            "Cutscene" => self.cutscenes,
            "Plugins" => self.plugins,
            _ => false,
        }
    }
}

/// "Filter Empty": whether a line only says that nothing is connected.
pub fn says_empty(text: &str) -> bool {
    // Python writes "(no connections)", which its own filter misses.
    text.contains("(0 connections)") || text.contains("(no connections")
}

/// What the links read of one object: its name, whether it has a wire of its
/// own, and what its wires aim at. There is none of a nameless one that aims
/// at nothing: no link comes of it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Wiring {
    name: Box<str>,
    id: Box<str>,
    wired: bool,
    aims: Vec<Box<str>>,
}

impl Wiring {
    fn of(
        rec: &fio_json::Map,
        id: &str,
        io: &[Value],
        old_target: bool,
        aimed: bool,
    ) -> Option<Wiring> {
        let text = |v: Option<&Value>| {
            v.and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(Box::from)
        };
        let mut aims: Vec<Box<str>> = Vec::new();
        for c in io {
            aims.extend(
                ["target", "target_name", "target_id"]
                    .iter()
                    .filter_map(|k| text(c.get(k))),
            );
        }
        let old = text(rec.get("target")).filter(|_| old_target);
        let wired = !io.is_empty() || old.is_some();
        aims.extend(old.filter(|_| aimed));
        let name: Box<str> = text(rec.get("name")).unwrap_or_default();
        (!name.is_empty() || !aims.is_empty()).then(|| Wiring {
            name,
            id: id.into(),
            wired,
            aims,
        })
    }

    fn of_brush(w: &World, r: usize) -> Option<Wiring> {
        let rec = &w.brushes.records[r];
        let list = |k: &str| rec.get(k).and_then(Value::as_array).map_or(&[][..], |a| a);
        // (Either list wires it; the first there is aims.)
        let io = if rec.contains_key("_io_connections") {
            list("_io_connections")
        } else {
            list("io_connections")
        };
        // The older `target` property of a trigger or a mover aims too.
        let aims = ["is_trigger", "is_mover"]
            .iter()
            .any(|k| rec.get(k).is_some_and(Value::truthy));
        let mut e = Wiring::of(rec, &w.brushes.ids[r], io, true, aims)?;
        e.wired |= !list("io_connections").is_empty();
        Some(e)
    }

    fn of_thing(w: &World, r: usize) -> Option<Wiring> {
        Wiring::of(
            &w.things.props[r],
            &w.things.ids[r],
            &w.things.io[r],
            false,
            false,
        )
    }
}

/// `linked_entity_names`: the names of the brushes and entities that are
/// wired -- a name, and an I/O connection out of them or into them (the older
/// `target` included). Only these are links. Kept from one edit to the next:
/// the journals say whose wires and name to read again, and the names are
/// gathered again only when one of those is another.
#[derive(Default)]
pub struct LinkedNames {
    pub names: HashSet<String>,
    cursors: Option<(Cursor, Cursor)>,
    /// By journal slot.
    brushes: Vec<Option<Wiring>>,
    things: Vec<Option<Wiring>>,
    /// Some records were away when they were all read.
    partial: bool,
    /// How often the names were gathered.
    pub gathered: usize,
}

impl LinkedNames {
    /// The names as `world` has them now; whether they changed.
    pub fn sync(&mut self, world: &mut World) -> bool {
        let ours =
            |c: &(Cursor, Cursor)| world.owns_brush_cursor(c.0) && world.owns_thing_cursor(c.1);
        let known = self.cursors.filter(ours);
        let (b, t) = *self.cursors.insert(known.unwrap_or_else(|| {
            (
                world.subscribe_brushes(STATE),
                world.subscribe_things(STATE),
            )
        }));
        let drained = (world.drain_brushes(b), world.drain_things(t));
        let w = &*world;
        let mut stale = false;
        match drained {
            (Drained::Rows(b), Drained::Rows(t))
                if known.is_some() && !(self.partial && w.away() == 0) =>
            {
                for (slot, _) in b {
                    let now = w
                        .brushes
                        .slot_row(slot)
                        .and_then(|r| Wiring::of_brush(w, r));
                    stale |= put(&mut self.brushes, slot, now);
                }
                for (slot, _) in t {
                    let now = w.things.slot_row(slot).and_then(|r| Wiring::of_thing(w, r));
                    stale |= put(&mut self.things, slot, now);
                }
            }
            _ => {
                self.partial = w.away() > 0;
                self.brushes.clear();
                self.things.clear();
                for r in 0..w.brushes.len() {
                    put(
                        &mut self.brushes,
                        w.brushes.handle(r).slot,
                        Wiring::of_brush(w, r),
                    );
                }
                for r in 0..w.things.len() {
                    put(
                        &mut self.things,
                        w.things.handle(r).slot,
                        Wiring::of_thing(w, r),
                    );
                }
                stale = true;
            }
        }
        if !stale {
            return false;
        }
        self.gathered += 1;
        let every = || self.brushes.iter().chain(&self.things).flatten();
        let aimed: HashSet<&str> = every().flat_map(|e| &e.aims).map(|a| &**a).collect();
        let linked = |e: &&Wiring| {
            !e.name.is_empty() && (e.wired || aimed.contains(&*e.name) || aimed.contains(&*e.id))
        };
        let names: HashSet<String> = every().filter(linked).map(|e| e.name.to_string()).collect();
        let changed = names != self.names;
        self.names = names;
        changed
    }
}

/// Whether what is held of `slot` is another now.
fn put(table: &mut Vec<Option<Wiring>>, slot: u32, now: Option<Wiring>) -> bool {
    let s = slot as usize;
    if table.len() <= s {
        if now.is_none() {
            return false;
        }
        table.resize(s + 1, None);
    }
    let other = table[s] != now;
    table[s] = now;
    other
}

/// `TOAST_FADE_SECONDS`: how long a card stays in full colour;
/// `TOAST_FAINT`: how far toward the log's ground it then sinks;
/// `TOAST_TRANSITION_SECONDS`: how long any change takes.
pub const TOAST_FADE: Duration = Duration::from_secs(3);
pub const TOAST_FAINT: f32 = 0.8;
pub const TOAST_TRANSITION: f32 = 0.5;

/// One card's state: when it was last in full colour with nobody on it, and
/// how it is drawn.
#[derive(Clone, Copy, Debug)]
struct Fade {
    since: Instant,
    /// The (faint, close) amounts drawn, each 0..1, and when they were.
    shown: (f32, f32),
    at: Instant,
}

/// The toast cards' fading: full colour when new, faint after
/// [`TOAST_FADE`], full again (with a close button) while the pointer is on
/// one.
#[derive(Clone, Debug, Default)]
pub struct ToastFades {
    cards: HashMap<u64, Fade>,
    highlighted: Option<u64>,
}

impl ToastFades {
    /// Card `serial` was logged (again) at `now`: full colour, its time
    /// starting over.
    pub fn logged(&mut self, serial: u64, now: Instant) {
        let on = self.highlighted == Some(serial);
        self.cards.insert(
            serial,
            Fade {
                since: now,
                shown: (0.0, on as u8 as f32),
                at: now,
            },
        );
    }

    pub fn remove(&mut self, serial: u64) {
        self.cards.remove(&serial);
        if self.highlighted == Some(serial) {
            self.highlighted = None;
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn highlighted(&self) -> Option<u64> {
        self.highlighted
    }

    /// The pointer is on card `serial` (or on none): it shows in full with
    /// its close button; the one it left starts its time over.
    pub fn highlight(&mut self, serial: Option<u64>, now: Instant) {
        let serial = serial.filter(|s| self.cards.contains_key(s));
        if serial == self.highlighted {
            return;
        }
        if let Some(c) = self.highlighted.and_then(|s| self.cards.get_mut(&s)) {
            c.since = now;
            c.at = now;
        }
        if let Some(c) = serial.and_then(|s| self.cards.get_mut(&s)) {
            c.at = now;
        }
        self.highlighted = serial;
    }

    /// Bring every card to `now`. When to do so next: at once while one is
    /// between two states, the time to the next one's fade while one waits,
    /// never when all are settled.
    pub fn step(&mut self, now: Instant) -> Option<Duration> {
        let mut next: Option<Duration> = None;
        for (serial, c) in self.cards.iter_mut() {
            let on = self.highlighted == Some(*serial);
            let due = c.since + TOAST_FADE;
            let faint = !on && now >= due;
            let target = (faint as u8 as f32, on as u8 as f32);
            // A fade begins when it falls due, not when it is first drawn.
            let from = if faint && c.shown.0 == 0.0 {
                c.at.max(due)
            } else {
                c.at
            };
            let step = now.saturating_duration_since(from).as_secs_f32() / TOAST_TRANSITION;
            let ease = |v: f32, t: f32| {
                if (t - v).abs() <= step {
                    t
                } else {
                    v + step * (t - v).signum()
                }
            };
            c.shown = (ease(c.shown.0, target.0), ease(c.shown.1, target.1));
            c.at = now;
            let wait = if c.shown != target {
                Duration::ZERO
            } else if !on && !faint {
                due - now
            } else {
                continue;
            };
            next = Some(next.map_or(wait, |n| n.min(wait)));
        }
        next
    }

    /// Card `serial`'s (faint, close) amounts as last stepped.
    pub fn amounts(&self, serial: u64) -> (f32, f32) {
        self.cards.get(&serial).map_or((0.0, 0.0), |c| c.shown)
    }
}

/// A toast card's colours at its [`ToastFades::amounts`] (`_toast_colours`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardColours {
    pub bar: Rgb,
    pub ink: Rgb,
    pub body: Rgb,
    pub close: Rgb,
}

pub fn toast_colours(level: ToastLevel, (faint, close): (f32, f32)) -> CardColours {
    let s = level.style();
    let sink = |c: Rgb| {
        if faint > 0.0 {
            mix(c, CONSOLE_BG, TOAST_FAINT * faint)
        } else {
            c
        }
    };
    let (bar, ink, body) = (sink(s.accent), sink(s.text), sink(s.body));
    CardColours {
        bar,
        ink,
        body,
        close: mix(body, ink, close),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> HashSet<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// `linked_entity_names` as Python has it: every object read.
    fn linked_names(world: &World) -> HashSet<String> {
        let text = |v: Option<&Value>| {
            v.and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let list = |v: Option<&Value>| v.and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        let mut aimed: HashSet<String> = HashSet::new();
        let mut aim = |c: &Value| {
            for k in ["target", "target_name", "target_id"] {
                if let Some(s) = text(c.get(k)) {
                    aimed.insert(s);
                }
            }
        };
        for rec in world.brushes.records.iter() {
            for c in rec
                .get("_io_connections")
                .or_else(|| rec.get("io_connections"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                aim(c);
            }
        }
        for io in world.things.io.iter() {
            io.iter().for_each(&mut aim);
        }
        // The older `target` property of a trigger or a mover aims too.
        for rec in world.brushes.records.iter() {
            if ["is_trigger", "is_mover"]
                .iter()
                .any(|k| rec.get(k).is_some_and(Value::truthy))
            {
                aimed.extend(text(rec.get("target")));
            }
        }
        let mut names = HashSet::new();
        for (r, rec) in world.brushes.records.iter().enumerate() {
            let Some(name) = text(rec.get("name")) else {
                continue;
            };
            let wired = list(rec.get("_io_connections"))
                || list(rec.get("io_connections"))
                || text(rec.get("target")).is_some();
            if wired || aimed.contains(&name) || aimed.contains(&*world.brushes.ids[r].to_string())
            {
                names.insert(name);
            }
        }
        for (r, p) in world.things.props.iter().enumerate() {
            let Some(name) = text(p.get("name")) else {
                continue;
            };
            if !world.things.io[r].is_empty()
                || aimed.contains(&name)
                || aimed.contains(&*world.things.ids[r].to_string())
            {
                names.insert(name);
            }
        }
        names
    }

    /// The names kept over any edits are those of a whole reading.
    #[test]
    fn the_names_kept_are_those_read_anew() {
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut below = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as usize % n
        };
        let obj = |text: &str| match fio_json::parse(text).unwrap() {
            Value::Object(m) => m,
            _ => unreachable!(),
        };
        let mut w = World::new();
        let mut kept = LinkedNames::default();
        let (mut linked, mut quiet) = (0, 0);
        for step in 0..3000 {
            let (n, to) = (below(9), below(9));
            let wire = [
                format!(r#"[{{"target":"n{to}"}}]"#),
                format!(r#"[{{"target_id":"i{to}"}}]"#),
                "[]".into(),
                "3".into(),
            ];
            let wire = fio_json::parse(&wire[below(4)]).unwrap();
            let name = [
                Value::from(format!("n{n}").as_str()),
                Value::from(""),
                Value::Null,
            ][below(3)]
            .clone();
            let (brush, thing) = (
                (w.brushes.len() > 0).then(|| w.brushes.handle(below(w.brushes.len()))),
                (w.things.len() > 0).then(|| w.things.handle(below(w.things.len()))),
            );
            match (below(11), brush, thing) {
                (0, ..) => {
                    let _ = w.add_brush(obj(&format!(
                        r#"{{"id":"i{step}","pos":[0,0,0],"size":[8,8,8]}}"#
                    )));
                }
                (1, ..) => {
                    let _ = w.add_thing_record(&obj(&format!(
                        r#"{{"type":"light","pos":[0,0,0],"properties":{{"id":"i{}"}}}}"#,
                        step % 40
                    )));
                }
                (2, Some(h), _) if below(3) == 0 => {
                    let _ = w.remove_brush(h);
                }
                (3, _, Some(h)) if below(3) == 0 => {
                    let _ = w.remove_thing(h);
                }
                (4, Some(h), _) => {
                    let _ = w.set_brush_field(h, "name", name);
                }
                (5, _, Some(h)) => {
                    let _ = w.set_thing_property(h, "name", name);
                }
                (6, Some(h), _) => {
                    let _ =
                        w.set_brush_field(h, ["io_connections", "_io_connections"][below(2)], wire);
                }
                (7, _, Some(h)) => {
                    let _ = w.set_thing_io(h, wire.as_array().cloned().unwrap_or_default());
                }
                (8, Some(h), _) => {
                    let _ = w.set_brush_field(h, "target", Value::from(format!("n{to}").as_str()));
                }
                (9, Some(h), _) => {
                    let _ = w.set_brush_field(h, "is_trigger", Value::Bool(below(2) == 0));
                }
                (_, Some(h), Some(t)) => {
                    w.set_brush_field(h, "shader", Value::Int(step));
                    w.set_thing_property(t, "radius", Value::Int(step));
                    // What no link comes of is not gathered for.
                    kept.sync(&mut w);
                    let before = kept.gathered;
                    w.set_brush_field(h, "shader", Value::Int(-step));
                    assert!(!kept.sync(&mut w) && kept.gathered == before);
                    quiet += 1;
                }
                _ => {}
            }
            let before = kept.names.clone();
            assert_eq!(kept.sync(&mut w), before != kept.names, "{step}");
            assert_eq!(kept.names, linked_names(&w), "{step}");
            linked += kept.names.len();
        }
        assert!(linked > 3000 && quiet > 100, "{linked} {quiet}");
        // Another map's journals are not these.
        let mut other = World::new();
        assert!(kept.sync(&mut other) && kept.names.is_empty());
        kept.sync(&mut w);
        assert_eq!(kept.names, linked_names(&w));
    }

    /// The runs that are not plain, as (text, link target or colour).
    fn marked(text: &str, linked: &[&str]) -> Vec<(String, String)> {
        let p = highlight(text, &names(linked));
        let whole: String = p.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(whole, text.replace(" -> ", " \u{2192} "));
        p.into_iter()
            .filter(|p| p.color.is_some() || p.bold || p.link.is_some())
            .map(|p| {
                let what = match p.link {
                    Some(Link::Entity(n)) => format!("entity {n}"),
                    Some(Link::Url(u)) => format!("url {u}"),
                    None => p.color.map_or("bold".into(), |c| {
                        format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2])
                    }),
                };
                (p.text, what)
            })
            .collect()
    }

    fn m(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    /// `_format_message_html`'s passes: the three ways a name is written,
    /// and only for a wired name.
    #[test]
    fn a_wired_name_is_a_link_and_nothing_else_is() {
        let l = ["Door1", "lamp"];
        assert_eq!(
            marked("[IO] Door1.Open -> lamp.TurnOn", &l),
            m(&[
                ("Door1", "entity Door1"),
                ("\u{2192}", "66bb6a"),
                ("lamp", "entity lamp")
            ])
        );
        assert_eq!(
            marked("[Info]   lamp  (type=light)", &l),
            m(&[("lamp", "entity lamp")])
        );
        assert_eq!(
            marked("[Error] Entity 'Door1' not found, 'other' neither", &l),
            m(&[("Door1", "entity Door1")])
        );
        // A word alone, a value after "=", a path and a file of that name.
        assert_eq!(marked("[Info] Door1 opened; x=Door1.5", &l), m(&[]));
        assert_eq!(marked("[Info] sounds/Door1.x", &l), m(&[]));
        assert_eq!(
            marked("[Info] Loaded maps/Door1.json", &l),
            m(&[("Door1.json", "bold")])
        );
        assert_eq!(marked("[Info] Door1.Open", &[]), m(&[]));
        // Part of a longer word is not the name.
        assert_eq!(marked("[Info] xDoor1.Open Door12.Open", &l), m(&[]));
    }

    #[test]
    fn the_words_python_colours() {
        assert_eq!(
            marked(
                "[IO] [Delayed] fire_output (no connections) \u{e9}t\u{e9}",
                &[]
            ),
            m(&[
                ("[Delayed]", "ffb74d"),
                ("fire_output", "66bb6a"),
                ("no connections", "e35335")
            ])
        );
        assert_eq!(
            marked("Type 'help' for list", &["help"]),
            m(&[("help", "f08000")]),
            "a command, not an entity"
        );
        assert_eq!(
            marked(
                "see https://example.org/a?b=1 or github.com/ViciousSquid/Fio",
                &["github"]
            ),
            m(&[
                ("https://example.org/a?b=1", "url https://example.org/a?b=1"),
                (
                    "github.com/ViciousSquid/Fio",
                    "url https://github.com/ViciousSquid/Fio"
                )
            ])
        );
        // The folders are not bold, the name is; a version number is no file.
        assert_eq!(
            marked("assets/textures/wall.v2.PNG at 1.20.3", &[]),
            m(&[("wall.v2.PNG", "bold")])
        );
        assert_eq!(marked("a.pngx .json", &[]), m(&[]));
    }

    #[test]
    fn a_hide_box_hides_its_own_lines_only() {
        let lines = [
            ("IO", "Mover1.OnStart"),
            ("IO", "Trigger_2.OnTouch"),
            ("IO", "Door9.OnOpen"),
            ("IO", ".OnTouch"),
            ("IO", "Doorbell rang"),
            ("MonsterAI", "x"),
            ("Pathfinding", "x"),
            ("Cutscene", "x"),
            ("Plugins", "x"),
            ("Info", "Door9.OnOpen"),
        ];
        let hidden = |h: Hide| {
            lines
                .iter()
                .enumerate()
                .filter(|(_, (c, t))| h.hides(c, t))
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        let want: [&[usize]; 7] = [&[0], &[1, 3], &[2], &[5], &[6], &[7], &[8]];
        assert_eq!(hidden(Hide::default()), Vec::<usize>::new());
        for (i, w) in want.iter().enumerate() {
            let mut h = Hide::default();
            let [ref mut b @ ..] = h.boxes();
            *b[i].2 = true;
            let name = b[i].0;
            assert_eq!(hidden(h), *w, "{name}");
        }
        assert!(
            says_empty("Door1.OnOpen fired (0 connections)")
                && says_empty("a (no connections for output 'x')")
        );
        assert!(says_empty("Door1.OnOpen (no connections)") && !says_empty("0 connections"));
    }

    #[test]
    fn plugin_and_cutscene_lines_are_coloured_by_what_they_say() {
        assert_eq!(
            line_colour("Plugins", "register() failed"),
            [0xEF, 0x53, 0x50]
        );
        assert_eq!(line_colour("Plugins", "Loaded bots"), [0x66, 0xBB, 0x6A]);
        assert_eq!(line_colour("Plugins", "hello"), [0x42, 0xA5, 0xF5]);
        assert_eq!(line_colour("Cutscene", "FAILED: x"), [0xEF, 0x53, 0x50]);
        assert_eq!(line_colour("Cutscene", "intro"), [0x66, 0xBB, 0x6A]);
        // `_tint('#81C784', 0.16)` as Python gives it.
        assert_eq!(
            card_colours("Speaker", [0x81, 0xC7, 0x84]).unwrap().2,
            [0x2b, 0x37, 0x2c]
        );
        assert_eq!(card_colours("Info", [255; 3]), None);
    }

    /// Full for three seconds, then half a second to faint; under the
    /// pointer full again with its button; then three seconds more.
    #[test]
    fn a_card_fades_and_comes_back_under_the_pointer() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut f = ToastFades::default();
        f.logged(1, t0);
        assert_eq!(f.step(at(1000)), Some(Duration::from_secs(2)));
        assert_eq!(f.amounts(1), (0.0, 0.0));
        // Drawn first in the middle of the change: where it should be.
        assert_eq!(f.step(at(3250)), Some(Duration::ZERO));
        assert!((f.amounts(1).0 - 0.5).abs() < 1e-3);
        assert_eq!(f.step(at(3600)), None, "settled: nothing to repaint for");
        assert_eq!(f.amounts(1), (1.0, 0.0));
        f.highlight(Some(1), at(5000));
        f.step(at(5250));
        assert!((f.amounts(1).0 - 0.5).abs() < 1e-3 && (f.amounts(1).1 - 0.5).abs() < 1e-3);
        f.step(at(5500));
        assert_eq!(f.amounts(1), (0.0, 1.0));
        assert_eq!(
            f.step(at(20_000)),
            None,
            "it stays while the pointer is on it"
        );
        f.highlight(None, at(20_000));
        f.step(at(20_600));
        assert_eq!(f.amounts(1), (0.0, 0.0));
        f.step(at(23_600));
        assert_eq!(f.amounts(1), (1.0, 0.0));
        // Logged again: full at once.
        f.logged(1, at(24_000));
        assert_eq!(f.amounts(1), (0.0, 0.0));
        f.remove(1);
        assert_eq!(f.step(at(40_000)), None);
    }

    /// `DebugConsole._toast_colours('error', …)`'s own values.
    #[test]
    fn a_faint_card_is_mixed_into_the_ground() {
        let full = toast_colours(ToastLevel::Error, (0.0, 0.0));
        assert_eq!(
            (full.bar, full.ink, full.body, full.close),
            (
                [0xe5, 0x53, 0x3d],
                [0xf3, 0x83, 0x6f],
                [0x2b, 0x16, 0x13],
                [0x2b, 0x16, 0x13]
            )
        );
        let faint = toast_colours(ToastLevel::Error, (1.0, 0.0));
        assert_eq!(
            (faint.bar, faint.ink, faint.body),
            ([0x43, 0x25, 0x21], [0x45, 0x2f, 0x2b], [0x1d, 0x19, 0x19])
        );
        assert_eq!(toast_colours(ToastLevel::Error, (0.0, 1.0)).close, full.ink);
    }
}

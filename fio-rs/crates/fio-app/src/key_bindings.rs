//! The user's own keys (`[KeyBindings]` in settings.ini): a key's name, as
//! Qt spells it (`QKeySequence.toString()`: "F5", "Ctrl+K"), to the console
//! command it runs. The console's `bind` writes them
//! (`editor/console_commands.py` `cmd_bind`, `editor/main_window.py`
//! `load_key_bindings` / `save_key_bindings`).
//!
//! On disk a name is percent-encoded and a `%` in a command doubled, as
//! Python stores them, so either editor reads the other's.

use crate::settings::{get_section, set_ini};

/// Qt's names for the keys that are not one character, by what a person
/// may type for them.
const NAMED: &[(&[&str], &str)] = &[
    (&["esc", "escape"], "Esc"),
    (&["tab"], "Tab"),
    (&["backtab"], "Backtab"),
    (&["backspace"], "Backspace"),
    (&["return"], "Return"),
    (&["enter"], "Enter"),
    (&["ins", "insert"], "Ins"),
    (&["del", "delete"], "Del"),
    (&["pause"], "Pause"),
    (&["print"], "Print"),
    (&["home"], "Home"),
    (&["end"], "End"),
    (&["left"], "Left"),
    (&["up"], "Up"),
    (&["right"], "Right"),
    (&["down"], "Down"),
    (&["pgup", "page up"], "PgUp"),
    (&["pgdown", "page down"], "PgDown"),
    (&["capslock"], "CapsLock"),
    (&["menu"], "Menu"),
    (&["space"], "Space"),
];

/// Modifiers, in the order Qt writes them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub meta: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Mods {
    fn name(self, key: &str) -> String {
        let mut out = String::new();
        for (on, m) in [(self.meta, "Meta+"), (self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if on {
                out.push_str(m);
            }
        }
        out + key
    }
}

/// `QKeySequence(text).toString()` for one key with its modifiers; None
/// where Qt finds no key in it, or more than one.
pub fn normalise(text: &str) -> Option<String> {
    let mut rest = text.trim();
    let mut mods = Mods::default();
    'mods: loop {
        // "Ctrl++": what is left is the plus key.
        for (name, set) in [("meta+", 0), ("ctrl+", 1), ("alt+", 2), ("shift+", 3)] {
            if rest.len() > name.len() && rest.is_char_boundary(name.len()) && rest[..name.len()].eq_ignore_ascii_case(name) {
                *[&mut mods.meta, &mut mods.ctrl, &mut mods.alt, &mut mods.shift][set] = true;
                rest = &rest[name.len()..];
                continue 'mods;
            }
        }
        break;
    }
    let mut chars = rest.chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() && !c.is_whitespace() => {
            let up: String = c.to_uppercase().collect();
            if up.chars().count() == 1 { up } else { c.to_string() }
        }
        (None, _) if text.contains(' ') => "Space".to_string(),
        _ => {
            let low = rest.to_lowercase();
            if let Some((_, name)) = NAMED.iter().find(|(typed, _)| typed.contains(&low.as_str())) {
                name.to_string()
            } else {
                let n: u32 = low.strip_prefix('f').filter(|d| !d.starts_with('0') && d.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
                (1..=35).contains(&n).then(|| format!("F{n}"))?
            }
        }
    };
    Some(mods.name(&key))
}

/// The names a press of `key` (its Qt name) with `mods` answers to: a
/// symbol typed with Shift is also just that symbol.
pub fn pressed(mods: Mods, key: &str) -> Vec<String> {
    let mut out = vec![mods.name(key)];
    let symbol = key.chars().count() == 1 && !key.chars().all(char::is_alphanumeric);
    if mods.shift && symbol {
        out.push(Mods { shift: false, ..mods }.name(key));
    }
    out
}

/// `urllib.parse.quote(key, safe='+')`.
fn quote(key: &str) -> String {
    let mut out = String::new();
    for b in key.bytes() {
        if b.is_ascii_alphanumeric() || b"_.-~+".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn unquote(key: &str) -> String {
    let b = key.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| key.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `load_key_bindings`: settings.ini's bindings, `(key, command)`, in file
/// order. A name that is no key is dropped (it could never fire).
pub fn load(ini: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (key, value) in get_section(ini, "KeyBindings") {
        let Some(key) = normalise(&unquote(&key)) else { continue };
        let command = value.replace("%%", "%");
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some(b) => b.1 = command,
            None => out.push((key, command)),
        }
    }
    out
}

/// settings.ini's text with `key` running `command`.
pub fn with_binding(ini: &str, key: &str, command: &str) -> String {
    set_ini(ini, "KeyBindings", &quote(key), &command.replace('%', "%%"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each as `QKeySequence(text).toString()` gives it (run in PyQt5).
    #[test]
    fn key_names_are_spelled_as_qt_spells_them() {
        for (typed, name) in [
            ("f5", "F5"),
            ("F35", "F35"),
            ("k", "K"),
            ("ctrl+k", "Ctrl+K"),
            ("shift+ctrl+k", "Ctrl+Shift+K"),
            ("alt+shift+ctrl+meta+x", "Meta+Ctrl+Alt+Shift+X"),
            ("ctrl+ctrl+k", "Ctrl+K"),
            ("Ctrl++", "Ctrl++"),
            ("+", "+"),
            ("%", "%"),
            ("\\", "\\"),
            ("\u{e9}", "\u{c9}"),
            ("escape", "Esc"),
            ("return", "Return"),
            ("enter", "Enter"),
            ("space", "Space"),
            ("delete", "Del"),
            ("insert", "Ins"),
            ("pgup", "PgUp"),
            ("Ctrl+pgdown", "Ctrl+PgDown"),
        ] {
            assert_eq!(normalise(typed).as_deref(), Some(name), "{typed}");
        }
        for bad in ["", "ctrl", "foo", "ctrl+foo", "ctrl-k", "a,b", "f36", "f0", "control+k", "pageup"] {
            assert_eq!(normalise(bad), None, "{bad}");
        }
    }

    #[test]
    fn bindings_round_trip_through_settings_ini() {
        let ini = "[Display]\nvsync = True\n";
        let ini = with_binding(ini, "Ctrl+=", "message \"50% off\"");
        let ini = with_binding(&ini, "F6", "god");
        let ini = with_binding(&ini, "F6", "noclip");
        assert!(ini.contains("ctrl+%3d = message \"50%% off\"\n"), "{ini}");
        assert!(ini.starts_with("[Display]\nvsync = True\n"));
        assert_eq!(load(&ini), [("Ctrl+=".to_string(), "message \"50% off\"".to_string()), ("F6".into(), "noclip".into())]);
    }

    #[test]
    fn a_shifted_symbol_answers_to_itself_too() {
        let shift = Mods { shift: true, ..Default::default() };
        assert_eq!(pressed(shift, "!"), ["Shift+!", "!"]);
        assert_eq!(pressed(shift, "K"), ["Shift+K"]);
        assert_eq!(pressed(Mods { ctrl: true, alt: true, ..Default::default() }, "Del"), ["Ctrl+Alt+Del"]);
    }
}

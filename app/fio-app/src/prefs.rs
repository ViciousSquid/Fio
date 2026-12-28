//! The settings the editor and Play read as they go, each from the
//! settings.ini key Python reads it from: held read (`Settings::prefs`),
//! read again when the Settings window saves.
//!
//! Where Python's fallback for a missing key would change what this editor
//! has always done, the fallback here is what it does (said at the field).

use crate::key_bindings::normalise;
use crate::settings::{get_ini, parse_bool};

/// Python's `configparser` boolean, `default` when missing or unreadable.
fn flag(text: &str, section: &str, key: &str, default: bool) -> bool {
    get_ini(text, section, key).and_then(|v| parse_bool(&v)).unwrap_or(default)
}

fn number(text: &str, section: &str, key: &str) -> Option<f64> {
    get_ini(text, section, key)?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// `[Shortcuts]`: the keys a user may move, by their settings.ini names,
/// as Qt spells them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub show_connections: String,
    pub toggle_wireframe: String,
    pub sysmon: String,
    pub play_mode: String,
    pub cycle_renderer: String,
    /// Play's console (`key_console`).
    pub console: String,
}

/// `(settings key, what it does, default)` (`shortcuts._CONFIG_SHORTCUTS`,
/// and Play's console key).
pub const SHORTCUTS: [(&str, &str, &str); 6] = [
    ("key_show_connections", "Show connection lines", "F12"),
    ("key_toggle_wireframe", "Toggle wireframe", "F2"),
    ("key_sysmon", "System monitor", "F3"),
    ("key_play_mode", "Play / Stop", "F5"),
    ("key_cycle_renderer", "Next level of quality", "F11"),
    ("key_console", "Console, in Play", "`"),
];

/// `update_shortcuts`: the keys of View's three Layout items.
fn layout_keys(text: &str) -> [&'static str; 3] {
    [("save_layout", "Ctrl+Shift+S"), ("restore_layout", "Ctrl+Shift+L"), ("reset_layout", "Ctrl+Shift+R")].map(|(name, default)| {
        match get_ini(text, "Controls", name).and_then(|k| normalise(&k)) {
            Some(k) if k != default => kept(k),
            _ => default,
        }
    })
}

/// `k` for as long as Fio runs (the menus hold their keys so), once each.
fn kept(k: String) -> &'static str {
    static KEPT: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut all = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(same) = all.iter().find(|s| ***s == *k) {
        return same;
    }
    all.push(Box::leak(k.into_boxed_str()));
    all[all.len() - 1]
}

impl Keys {
    fn load(text: &str) -> Keys {
        // `configured_keys`: F1, once Show connections' default, is read as
        // F12 (F1 became Play's fullscreen key).
        let key = |i: usize| -> String {
            let (name, _, default) = SHORTCUTS[i];
            let set = get_ini(text, "Shortcuts", name).unwrap_or_default();
            match normalise(&set) {
                Some(k) if !(i == 0 && k == "F1") => k,
                _ => default.to_string(),
            }
        };
        Keys {
            show_connections: key(0),
            toggle_wireframe: key(1),
            sysmon: key(2),
            play_mode: key(3),
            cycle_renderer: key(4),
            console: key(5),
        }
    }

    /// The keys in [`SHORTCUTS`]' order.
    pub fn list(&self) -> [&str; 6] {
        [&self.show_connections, &self.toggle_wireframe, &self.sysmon, &self.play_mode, &self.cycle_renderer, &self.console]
    }
}

/// `[Display] ui_scale`: percent, `None` for auto.
pub fn parse_ui_scale(value: &str) -> Option<u32> {
    let text = value.trim().to_lowercase();
    let v: f64 = text.trim_end_matches('%').parse().ok().filter(|v: &f64| v.is_finite())?;
    Some((v.round() as i64).clamp(50, 200) as u32)
}

/// `gore_level_from(config)`: 0 off, 1 normal, to 3.
pub fn gore_level(text: &str) -> usize {
    let raw = get_ini(text, "Settings", "gore").unwrap_or_default().trim().to_lowercase();
    match raw.as_str() {
        "true" | "yes" | "on" => 1,
        "false" | "no" | "off" => 0,
        t => t.parse::<f64>().ok().filter(|v| v.is_finite()).map_or(1, |v| v.trunc().clamp(0.0, 3.0) as usize),
    }
}

/// `physics_mode_from(config)`: whether Play runs the physics. The old
/// `physics` switch set off is off whatever the mode says.
pub fn physics_on(text: &str) -> bool {
    let on = |v: String| !matches!(v.trim().to_lowercase().as_str(), "off" | "false" | "no" | "0" | "none");
    get_ini(text, "Settings", "physics").is_none_or(on) && get_ini(text, "Settings", "physics_mode").is_none_or(on)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// A selected brush is tinted (and outlined) in the 3D view.
    pub sync_selection: bool,
    /// A plain click in the 3D view selects; off, Shift+click does.
    /// (Python's fallback is off; this editor has always selected.)
    pub click_select_3d: bool,
    /// While editing, a hidden light gives no light.
    pub hide_hidden_lights: bool,
    /// The 3D camera goes to the PlayerStart when a map opens.
    pub camera_at_start: bool,
    /// A middle drag pans the 2D views. (Python's fallback is off; this
    /// editor has always panned.)
    pub middle_click_drag: bool,
    /// The links between wired objects are drawn in the 2D views.
    pub show_connections: bool,
    /// Arrows travel along them.
    pub animate_connections: bool,
    /// Percent; `None`: auto, which is 100%.
    pub ui_scale: Option<u32>,
    /// The screen's own scale is followed.
    pub high_dpi: bool,
    pub gore: usize,
    /// Whoever comes back to life leaves their body behind
    /// (`Sprites::BODIES` at most).
    pub corpses_remain: bool,
    /// The voice of a game's announcer, a man's else (`{options.announcer}`).
    pub female_announcer: bool,
    pub physics: bool,
    /// Leaving Play puts the world back as authored; off, what Play changed
    /// stays. (Python's fallback is off; this editor has always restored.)
    pub restore_world: bool,
    /// `[Settings] run_game_code` (Rust only): a game's own code runs in
    /// Play (`game_code`).
    pub run_game_code: bool,
    /// `[Editor] texture_lock` (Rust only): textures go with their brush.
    pub texture_lock: bool,
    /// `[Editor] navigation_guide` (Rust only): the Navigation tab opens on
    /// Start here while the map has no links.
    pub navigation_guide: bool,
    /// `[Editor] swap_guide` (Rust only): the page of a LogicSwap with nothing
    /// to swap yet has Start here.
    pub swap_guide: bool,
    /// `[Editor] scout_in_play` (Rust only): a map without navigation is
    /// scouted while it is played (`nav_itself`).
    pub scout_in_play: bool,
    pub editor_tooltips: bool,
    pub toolbar_tooltips: bool,
    /// `[Editor] cache_limit_mb`, in bytes.
    pub cache_limit: u64,
    /// `[Editor] preload_assets` (Rust only): a map opens once its pictures
    /// and models are loaded. Off, it opens at once and they load as it is
    /// used.
    pub preload_assets: bool,
    pub keys: Keys,
    /// `[Controls]`: Save, Restore and Reset Layout's keys.
    pub layout_keys: [&'static str; 3],
}

impl Prefs {
    pub fn load(text: &str) -> Prefs {
        let mid = flag(text, "Controls", "MiddleClickDrag", true);
        let mb = number(text, "Editor", "cache_limit_mb").unwrap_or(1024.0);
        Prefs {
            sync_selection: flag(text, "Display", "sync_selection", true),
            click_select_3d: flag(text, "Display", "click_select_3d", true),
            hide_hidden_lights: flag(text, "Display", "hide_hidden_lights", false),
            preload_assets: flag(text, "Editor", "preload_assets", true),
            camera_at_start: flag(text, "Display", "place_camera_at_player_start", true),
            middle_click_drag: flag(text, "Controls", "middle_click_drag", mid),
            show_connections: flag(text, "Display", "show_connections", true),
            animate_connections: flag(text, "Display", "animate_connections", false),
            ui_scale: get_ini(text, "Display", "ui_scale").and_then(|v| parse_ui_scale(&v)),
            high_dpi: flag(text, "Display", "high_dpi_scaling", true),
            gore: gore_level(text),
            corpses_remain: flag(text, "Settings", "corpses_remain", true),
            female_announcer: get_ini(text, "Settings", "announcer").is_some_and(|v| v.trim().eq_ignore_ascii_case("female")),
            physics: physics_on(text),
            restore_world: flag(text, "Settings", "restore_world_on_stop", true),
            run_game_code: flag(text, "Settings", "run_game_code", true),
            texture_lock: flag(text, "Editor", "texture_lock", true),
            navigation_guide: flag(text, "Editor", "navigation_guide", true),
            swap_guide: flag(text, "Editor", "swap_guide", true),
            scout_in_play: flag(text, "Editor", "scout_in_play", true),
            editor_tooltips: flag(text, "Editor", "property_editor_tooltips", true),
            toolbar_tooltips: flag(text, "Editor", "toolbar_tooltips", true),
            cache_limit: (mb.clamp(32.0, 65536.0) as u64) << 20,
            keys: Keys::load(text),
            layout_keys: layout_keys(text),
        }
    }

    /// egui's zoom for a screen whose own scale is `native`.
    pub fn zoom(&self, native: f32) -> f32 {
        let scale = self.ui_scale.unwrap_or(100) as f32 / 100.0;
        if self.high_dpi { scale } else { scale / native.max(0.1) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keys_keep_what_the_editor_does() {
        let p = Prefs::load("");
        assert!(p.sync_selection && p.click_select_3d && p.restore_world && p.physics && p.middle_click_drag);
        assert!(!p.hide_hidden_lights);
        assert_eq!((p.gore, p.ui_scale, p.zoom(2.0), p.cache_limit), (1, None, 1.0, 1 << 30));
        assert_eq!(p.keys.list(), SHORTCUTS.map(|s| s.2));
    }

    #[test]
    fn values_read_as_python_reads_them() {
        let p = Prefs::load(
            "[Settings]\nphysics = False\nphysics_mode = soma\ngore = on\n[Display]\nui_scale = 300%\nhigh_dpi_scaling = no\nToolOpacity = 140\n\
             [Controls]\nmiddleclickdrag = false\n[Shortcuts]\nkey_show_connections = F1\nkey_play_mode = ctrl+p\nkey_sysmon = nonsense key\n\
             [Editor]\ncache_limit_mb = 1\n",
        );
        assert!(!p.physics && !p.middle_click_drag);
        assert_eq!((p.gore, p.ui_scale, p.cache_limit), (1, Some(200), 32 << 20));
        assert_eq!(p.zoom(2.0), 1.0);
        assert_eq!((p.keys.show_connections.as_str(), p.keys.play_mode.as_str(), p.keys.sysmon.as_str()), ("F12", "Ctrl+P", "F3"));
        assert_eq!(gore_level("[Settings]\ngore = 9\n"), 3);
        assert_eq!(parse_ui_scale("auto"), None);
    }
}

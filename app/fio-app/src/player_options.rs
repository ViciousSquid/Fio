//! The settings a game's own menu can show: a GUI button with an `option`
//! (`music more`), and `{options.music}` in its text. Only the player's own
//! press counts (`fio_sim::gui_runtime`): a game cannot press one, so what
//! is the user's alone stays so. Each is saved as Settings save it.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::App;

/// Offered besides the monitor's own size: wide ones first by height.
const SIZES: [(u32, u32); 12] = [
    (800, 600),
    (1024, 768),
    (1280, 720),
    (1280, 800),
    (1366, 768),
    (1600, 900),
    (1920, 1080),
    (1920, 1200),
    (2560, 1080),
    (2560, 1440),
    (3440, 1440),
    (3840, 2160),
];
/// What a press changes a volume by, in percent.
const STEP: i32 = 5;
/// The announcer's voices, as a game's files are named after them.
const VOICES: [&str; 2] = ["Male", "Female"];
/// The gore levels, as Settings call them.
const GORE: [&str; 4] = ["Off", "Normal", "Heavy", "Verhoeven"];

/// The size after `now` of those that fit `most`, or the one before; the
/// last and the first stay where they are.
fn next_size(now: (u32, u32), most: (u32, u32), on: bool) -> (u32, u32) {
    let mut all: Vec<_> = SIZES.into_iter().chain([most]).collect();
    all.retain(|s| s.0 <= most.0 && s.1 <= most.1);
    all.sort_unstable();
    all.dedup();
    let next = match on {
        true => all.iter().find(|s| **s > now),
        false => all.iter().rev().find(|s| **s < now),
    };
    next.or(if on { all.last() } else { all.first() })
        .copied()
        .unwrap_or(now)
}

impl App {
    fn screen_size(&self) -> (u32, u32) {
        let m = self.window.as_ref().and_then(|w| w.current_monitor());
        m.map_or((u32::MAX, u32::MAX), |m| m.size().into())
    }

    /// What the options are, for the GUIs of the Play that runs.
    pub(crate) fn tell_options(&mut self) {
        let s = &self.ui.settings;
        let yes = |on: bool| if on { "On" } else { "Off" }.to_string();
        let full = s.kiosk_window_mode() != "Windowed";
        // (All of the screen is as large as the screen.)
        let (w, h) = match self
            .window
            .as_ref()
            .and_then(|w| w.current_monitor())
            .filter(|_| full)
        {
            Some(m) => m.size().into(),
            None => crate::kiosk::resolution(&s.read_text()),
        };
        let size = format!("{w} x {h}");
        let percent = |key| format!("{} %", s.audio_volume(key));
        let all: BTreeMap<&'static str, String> = [
            ("quality", self.quality_name()),
            // (Its name from when there were two to choose from.)
            ("renderer", self.quality_name()),
            ("resolution", size),
            ("fullscreen", yes(full)),
            ("shadows", yes(s.dynamic_shadows())),
            ("sound", percent("sound_volume")),
            ("music", percent("music_volume")),
            ("gore", GORE[s.prefs.gore.min(3)].to_string()),
            ("corpses", yes(s.prefs.corpses_remain)),
            ("announcer", VOICES[usize::from(s.prefs.female_announcer)].to_string()),
            ("mouse", format!("{} %", s.mouse_speed)),
            ("invert", yes(s.invert_mouse)),
        ]
        .into();
        let all = Arc::new(all);
        if let Some(play) = self.session.as_mut() {
            for p in play.players.iter_mut() {
                p.gui.options = all.clone();
            }
        }
    }

    /// The options the players at this machine have pressed since.
    pub(crate) fn take_options(&mut self) {
        let Some(play) = self.session.as_mut() else {
            return;
        };
        // (Another machine's player sets their own there.)
        let (shared, seat) = (play.together.is_some() || play.whole_view, play.seat());
        let pressed: Vec<String> = play
            .players
            .iter_mut()
            .enumerate()
            .map(|(place, p)| (place, std::mem::take(&mut p.gui.options_pressed)))
            .filter(|p| !shared || p.0 == seat)
            .flat_map(|p| p.1)
            .collect();
        let told = play.players.iter().all(|p| !p.gui.options.is_empty());
        if pressed.is_empty() && told {
            return;
        }
        for press in &pressed {
            self.press_option(press);
        }
        self.tell_options();
    }

    fn press_option(&mut self, press: &str) {
        let (what, way) = press
            .trim()
            .split_once(' ')
            .unwrap_or((press.trim(), "more"));
        let on = !way.trim().eq_ignore_ascii_case("less");
        let mut saved = Ok(());
        match what.to_lowercase().as_str() {
            "networking" => self.net_wish(crate::net_ui::Wish::Window),
            "pause" => self.open_pause(),
            "host" => {
                if let Some((_, place)) = press.trim().split_once(' ') {
                    self.set_net_internet(place.eq_ignore_ascii_case("internet"));
                }
                self.net_wish(crate::net_ui::Wish::Host)
            }
            "join" => self.net_wish(crate::net_ui::Wish::Join),
            "quality" | "renderer" => {
                let now = self.ui.settings.level();
                // (`quality` alone, and the old `renderer`, go round.)
                let next = match press.contains(' ') && what.eq_ignore_ascii_case("quality") {
                    true => now.step(on),
                    false => now.next(),
                };
                self.choose_quality(Some(next));
            }
            "resolution" => {
                let text = self.ui.settings.read_text();
                if self.ui.settings.kiosk_window_mode() != "Windowed" {
                    return;
                }
                let (w, h) = next_size(crate::kiosk::resolution(&text), self.screen_size(), on);
                saved = self.ui.settings.save_key("Kiosk", "res_width", &w.to_string());
                saved = saved.and(self.ui.settings.save_key("Kiosk", "res_height", &h.to_string()));
                self.apply_kiosk_window();
            }
            "fullscreen" => {
                let full = self.ui.settings.kiosk_window_mode() != "Windowed";
                self.set_kiosk_mode(if full { "Windowed" } else { "Fullscreen" });
            }
            "shadows" => {
                let on = !self.ui.settings.dynamic_shadows();
                saved = self.ui.settings.save_key("Renderer", "shadows_enabled", if on { "True" } else { "False" });
                if let Some(g) = self.gfx_home() {
                    g.toggle_shadows(on);
                }
                self.request_redraw();
            }
            "gore" => {
                let now = self.ui.settings.prefs.gore;
                let to = if on { (now + 1).min(3) } else { now.saturating_sub(1) };
                self.ui.settings.prefs.gore = to;
                saved = self.ui.settings.save_key("Settings", "gore", &to.to_string());
                self.apply_prefs();
            }
            "corpses" => {
                let on = !self.ui.settings.prefs.corpses_remain;
                self.ui.settings.prefs.corpses_remain = on;
                saved = self.ui.settings.save_key("Settings", "corpses_remain", if on { "True" } else { "False" });
                self.apply_prefs();
            }
            "announcer" => {
                let to = !self.ui.settings.prefs.female_announcer;
                self.ui.settings.prefs.female_announcer = to;
                saved = self.ui.settings.save_key("Settings", "announcer", VOICES[usize::from(to)]);
            }
            "invert" => {
                let on = !self.ui.settings.invert_mouse;
                self.ui.settings.invert_mouse = on;
                saved = self.ui.settings.save_key("Controls", "invert_mouse", if on { "True" } else { "False" });
            }
            "mouse" => {
                let now = self.ui.settings.mouse_speed;
                let to = way.trim().parse::<f64>().ok().map(|v| v.round() as i32);
                let to = to.unwrap_or(now + if on { 10 } else { -10 }).clamp(10, 200);
                self.ui.settings.mouse_speed = to;
                saved = self.ui.settings.save_key("Controls", "mouse_speed", &to.to_string());
            }
            what @ ("sound" | "music") => {
                let key = format!("{what}_volume");
                let now = self.ui.settings.audio_volume(&key);
                // (A slider says how loud; a button, which way.)
                let to = way.trim().parse::<f64>().ok().map(|v| v.clamp(0.0, 100.0) as _);
                let to = to.unwrap_or(now + if on { STEP } else { -STEP });
                saved = self.ui.settings.set_audio_volume(&key, to);
                self.apply_audio_volumes();
            }
            _ => self.log("Warning", format!("A GUI button's option is '{press}': quality, resolution, fullscreen, shadows, sound, music, gore, corpses, announcer, mouse or invert, then less or more; or network, networking, host, join or pause")),
        }
        if let Err(e) = saved {
            self.ui.status = format!("Could not save the settings: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_goes_up_to_the_screen_s_own_and_down_to_the_smallest() {
        let most = (1680, 1050);
        let mut size = (1280, 720);
        let mut seen = Vec::new();
        for _ in 0..6 {
            size = next_size(size, most, true);
            seen.push(size);
        }
        assert_eq!(
            seen,
            [(1280, 800), (1366, 768), (1600, 900), most, most, most]
        );
        // One typed in Settings that is in no list, and one too large.
        assert_eq!(next_size((1300, 700), most, false), (1280, 800));
        assert_eq!(next_size((3840, 2160), most, false), most);
        assert_eq!(next_size((800, 600), most, false), (800, 600));
    }
}

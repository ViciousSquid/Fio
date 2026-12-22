//! Kiosk mode: the game alone in the window, fullscreen, borderless or in a
//! window of a set size (`MainWindow.enter_kiosk_mode`, `exit_kiosk_mode`,
//! `_apply_kiosk_window_mode`; `[Kiosk]` in settings.ini). F1 in Play goes
//! in and out of it without stopping Play; the pause menu's Video page
//! changes the window mode (and enters it), and its last row is Quit, which
//! asks first.
//!
//! Python has a second window for it (`engine/kiosk_surface.py`, `[Kiosk]
//! native_surface`), since Qt otherwise copies each frame into its own
//! window. Here the one window always presents straight from the renderer's
//! swapchain, so there is nothing to choose: `native_surface` and
//! `r_nativekiosk` are read and kept, and change nothing.

use crate::App;
use fio_app::settings::{get_ini, Settings};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::window::Fullscreen;

/// What kiosk mode has to put back when it ends.
#[derive(Default)]
pub(crate) struct Kiosk {
    /// The game has the window (`is_kiosk_mode`).
    pub on: bool,
    before: Option<Before>,
    /// `--kiosk`: go into it once there is a window.
    pub at_start: bool,
}

struct Before {
    size: PhysicalSize<u32>,
    pos: Option<PhysicalPosition<i32>>,
    maximised: bool,
    fullscreen: bool,
}

/// `[Kiosk] res_width`, `res_height` (1280 x 720), in the ranges of
/// Settings > Advanced.
pub(crate) fn resolution(ini: &str) -> (u32, u32) {
    let get = |key: &str, low: u32, high: u32, otherwise: u32| {
        get_ini(ini, "Kiosk", key)
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map_or(otherwise, |v| v.clamp(low, high))
    };
    (get("res_width", 640, 7680, 1280), get("res_height", 480, 4320, 720))
}

/// A window of `want` on the monitor at `at` of size `area`: no larger than
/// it, and in its middle.
pub(crate) fn centred(want: (u32, u32), at: (i32, i32), area: (u32, u32)) -> ((u32, u32), (i32, i32)) {
    let (w, h) = (want.0.min(area.0), want.1.min(area.1));
    ((w, h), (at.0 + ((area.0 - w) / 2) as i32, at.1 + ((area.1 - h) / 2) as i32))
}

impl App {
    /// F1 in Play.
    pub(crate) fn toggle_kiosk(&mut self) {
        if self.kiosk.on {
            self.exit_kiosk();
        } else {
            self.enter_kiosk();
        }
    }

    /// `enter_kiosk_mode`: the editor's bars, docks and windows go, the
    /// window takes the mode asked for, and Play starts unless it runs.
    pub(crate) fn enter_kiosk(&mut self) {
        if !self.kiosk.on {
            self.kiosk.on = true;
            // Out of the way (F3 brings it back).
            self.sysmon.on = false;
            self.kiosk.before = self.window.as_ref().map(|w| Before {
                size: w.inner_size(),
                pos: w.outer_position().ok(),
                maximised: w.is_maximized(),
                fullscreen: w.fullscreen().is_some(),
            });
        }
        self.apply_kiosk_window();
        if !self.playing() {
            self.toggle_play();
            if !self.playing() {
                // No PlayerStart: nothing to show in it.
                self.exit_kiosk();
                return;
            }
        }
        self.retake_mouse();
    }

    /// `exit_kiosk_mode(keep_play_mode=True)`: the window and the editor
    /// about the game are as they were; Play goes on if it runs.
    pub(crate) fn exit_kiosk(&mut self) {
        if !std::mem::take(&mut self.kiosk.on) {
            return;
        }
        if let (Some(w), Some(b)) = (self.window.clone(), self.kiosk.before.take()) {
            w.set_decorations(true);
            if !b.fullscreen {
                w.set_fullscreen(None);
            }
            if b.maximised {
                w.set_maximized(true);
            } else if !b.fullscreen {
                let _ = w.request_inner_size(b.size);
                if let Some(p) = b.pos {
                    w.set_outer_position(p);
                }
            }
        }
        self.retake_mouse();
    }

    /// Play carries on with the mouse taken (`last_mouse_pos` recentred and
    /// the blank cursor), unless a menu or the console has it.
    fn retake_mouse(&mut self) {
        if self.playing() && self.pause.is_none() && !self.ui.console_overlay && self.console_pick.is_none() {
            self.want_grab = true;
        }
        self.request_redraw();
    }

    /// Kiosk mode ends with its Play: called once a frame, so that a level
    /// change (which stops one Play and starts the next at once) stays in it.
    pub(crate) fn settle_kiosk(&mut self) {
        if self.kiosk.on && !self.playing() {
            self.exit_kiosk();
        }
    }

    /// `_apply_kiosk_window_mode`.
    pub(crate) fn apply_kiosk_window(&mut self) {
        let Some(w) = self.window.clone().filter(|_| self.kiosk.on) else { return };
        let mode = self.ui.settings.kiosk_window_mode();
        w.set_decorations(mode != "Borderless");
        if mode == "Fullscreen" {
            w.set_fullscreen(Some(Fullscreen::Borderless(w.current_monitor())));
            return;
        }
        w.set_fullscreen(None);
        w.set_maximized(false);
        let Some(m) = w.current_monitor().or_else(|| w.primary_monitor()) else {
            return;
        };
        let (at, area) = (m.position(), m.size());
        let want = match mode {
            "Borderless" => (area.width, area.height),
            _ => resolution(&self.ui.settings.read_text()),
        };
        let (size, pos) = centred(want, (at.x, at.y), (area.width, area.height));
        let _ = w.request_inner_size(PhysicalSize::new(size.0, size.1));
        w.set_outer_position(PhysicalPosition::new(pos.0, pos.1));
    }

    /// `set_kiosk_window_mode`: the pause menu's Video page. In Play outside
    /// kiosk mode, choosing a mode goes into it, as F1 does.
    pub(crate) fn set_kiosk_mode(&mut self, mode: &str) {
        if let Err(e) = self.ui.settings.save_key("Kiosk", "window_mode", mode) {
            self.ui.status = format!("Could not save the window mode: {e}");
        }
        if self.kiosk.on {
            self.apply_kiosk_window();
        } else if self.playing() {
            self.enter_kiosk();
        }
    }

    /// `cmd_native_kiosk`: `r_nativekiosk [on|off|toggle]`.
    pub(crate) fn cmd_native_kiosk(&mut self, a: &str) {
        let now = native_surface(&self.ui.settings);
        let wanted = match a.trim().to_ascii_lowercase().as_str() {
            "" => now,
            "on" | "1" | "true" => true,
            "off" | "0" | "false" => false,
            "toggle" => !now,
            _ => return self.log("Error", "Usage: r_nativekiosk [on|off|toggle]"),
        };
        if wanted != now {
            let word = if wanted { "True" } else { "False" };
            if let Err(e) = self.ui.settings.save_key("Kiosk", "native_surface", word) {
                return self.log("Error", format!("r_nativekiosk: could not save settings.ini: {e}"));
            }
        }
        self.log(
            "Info",
            format!(
                "Native kiosk presentation: {}. This Fio's window always presents directly, so it makes no difference here{}",
                if wanted { "on" } else { "off" },
                if self.kiosk.on { " (presenting in kiosk mode now)" } else { "" }
            ),
        );
    }
}

/// `[Kiosk] native_surface`, on when absent.
fn native_surface(s: &Settings) -> bool {
    get_ini(&s.read_text(), "Kiosk", "native_surface")
        .is_none_or(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "false" | "0" | "no" | "off"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_fits_its_monitor_and_sits_in_its_middle() {
        assert_eq!(centred((1280, 720), (0, 0), (1920, 1080)), ((1280, 720), (320, 180)));
        // The second monitor, smaller than what was asked.
        assert_eq!(centred((1280, 720), (1920, 40), (1024, 600)), ((1024, 600), (1920, 40)));
    }

    #[test]
    fn the_resolution_is_the_settings_own() {
        assert_eq!(resolution(""), (1280, 720));
        assert_eq!(resolution("[Kiosk]\nres_width = 1024\nres_height = 768\n"), (1024, 768));
        assert_eq!(resolution("[Kiosk]\nres_width = 10\nres_height = x\n"), (640, 720));
    }
}

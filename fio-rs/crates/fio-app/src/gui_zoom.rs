//! Play's GUI screens on the app's side: the right mouse button's use action
//! and the Zoom screen's leave key (Tab) handed to the session, the camera a
//! Zoom screen takes, and the screen's use prompt (drawn by `crate::key_hud`
//! as `[RMB] <action>`).
//!
//! The Zoom interaction is the port's own (`fio_sim::gui_runtime`). Escape
//! is not touched: it keeps its Play meaning (the pause menu) while a screen
//! is zoomed.

use fio_sim::gui_runtime::ViewShape;
use fio_sim::session::PlaySession;
use winit::keyboard::KeyCode;

/// What Play's GUI screens need from the app between hand-offs.
#[derive(Default)]
pub(crate) struct PlayGui {
    /// Right mouse pressed: the next ticks get the use action.
    use_key: bool,
    /// Tab pressed: the engaged Zoom screen is left.
    leave: bool,
    /// As of the last hand-off: the use prompt, and whether a Zoom screen
    /// holds the player.
    prompt: Option<&'static str>,
    pub(crate) holds: bool,
}

impl PlayGui {
    /// Tab leaves an engaged Zoom screen; use is supplied by the mouse.
    pub(crate) fn key(&mut self, k: KeyCode) -> bool {
        if k != KeyCode::Tab {
            return false;
        }
        self.leave = true;
        true
    }

    /// Queue one use action from Play's right mouse button.
    pub(crate) fn use_button(&mut self) {
        self.use_key = true;
    }

    /// Hand the keys to the session with the next ticks, and the view the
    /// Zoom pose is fitted to (`size` in pixels, `fov_y` degrees).
    pub(crate) fn feed(&mut self, s: &mut PlaySession, size: Option<[u32; 2]>, fov_y: f32) {
        if std::mem::take(&mut self.use_key) {
            s.queue_use_key();
        }
        if std::mem::take(&mut self.leave) {
            s.leave_gui();
        }
        if let Some([w, h]) = size {
            s.set_gui_view(ViewShape {
                aspect: w.max(1) as f64 / h.max(1) as f64,
                fov_y: (fov_y as f64).to_radians(),
                height_px: h.max(1) as f64,
            });
        }
    }

    /// Read what the frame draws from the session.
    pub(crate) fn read(&mut self, s: &PlaySession) {
        self.prompt = s.gui_prompt();
        self.holds = s.gui_holds_player();
    }

    /// Play stopped.
    pub(crate) fn clear(&mut self) {
        *self = PlayGui::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_is_mouse_only_and_tab_remains_a_keyboard_action() {
        let mut gui = PlayGui::default();
        assert!(!gui.key(KeyCode::KeyE));
        assert!(gui.key(KeyCode::Tab));
        assert!(gui.leave);

        gui.use_button();
        assert!(gui.use_key);
    }
}

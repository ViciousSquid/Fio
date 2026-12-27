//! The mouse on a GUI that takes the first player's pointer (a game's own
//! menu, `fio_sim::gui_on_screen`): the system's own pointer, let go for as
//! long as that is up and taken back after, so that it moves as it does
//! everywhere else and a press never goes amiss. The arrow keys and Enter do
//! the same without a mouse. A gamepad still moves the pointer drawn by
//! `gui_over`.

use egui::pos2;
use winit::keyboard::KeyCode;

use crate::App;

impl App {
    /// Let the mouse go, or take it back, as a GUI comes up or goes. Each
    /// frame of Play.
    pub(crate) fn sync_pointing(&mut self) {
        let wanted = self.playing()
            && self.pause.is_none()
            && self.gui_play.points()
            && !self.typing_over_play();
        if wanted && self.want_grab {
            self.want_grab = false;
        }
        if wanted && self.grabbed {
            self.grab(false);
        }
        if wanted == self.pointing {
            return;
        }
        self.pointing = wanted;
        self.gui_over.own_pointer = wanted;
        self.gui_play.held = false;
        if wanted {
            // Where the GUI's own pointer begins.
            let middle = self.gui_over.view.map(|v| v.center());
            if let (Some(w), Some(at)) = (self.look_window().cloned(), middle) {
                let at = at * self.egui_ctx.pixels_per_point();
                let _ = w.set_cursor_position(winit::dpi::PhysicalPosition::new(at.x, at.y));
            }
        } else if self.playing() && self.pause.is_none() && !self.typing_over_play() {
            self.want_grab = true;
        }
    }

    /// The system's pointer is at `position` of the window.
    pub(crate) fn point(&mut self, position: winit::dpi::PhysicalPosition<f64>) {
        let ppp = self.egui_ctx.pixels_per_point();
        self.pointer_at = pos2(position.x as f32 / ppp, position.y as f32 / ppp);
        if !self.pointing {
            return;
        }
        self.gui_over.own_pointer = true;
        if let Some(v) = self.gui_over.view.filter(|v| v.height() >= 1.0) {
            let at = (self.pointer_at - pos2(v.center().x, v.min.y)) / v.height();
            self.gui_play.at = Some((f64::from(at.x), f64::from(at.y)));
        }
        self.request_redraw();
    }

    /// Whether the pointer is over the first player's view, and not over a
    /// panel of the editor's.
    pub(crate) fn on_play_view(&self) -> bool {
        self.gui_over
            .view
            .is_none_or(|v| v.contains(self.pointer_at))
    }

    /// The arrow keys go from button to button of the GUI and set its
    /// sliders; Enter presses. Whether it was theirs.
    pub(crate) fn gui_key(&mut self, k: KeyCode, repeat: bool) -> bool {
        if !self.gui_play.points() || self.session.as_ref().is_some_and(|s| s.players.len() > 1) {
            return false;
        }
        if matches!(k, KeyCode::Enter | KeyCode::NumpadEnter) {
            self.shot |= !repeat;
            return true;
        }
        self.gui_play.arrow(k)
    }
}

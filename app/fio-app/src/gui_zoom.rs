//! Play's GUI screens on the app's side: the right mouse button's use action
//! and the Zoom screen's leave key (Tab) handed to the session, the camera a
//! Zoom screen takes, and the screen's use prompt (drawn by `crate::key_hud`
//! as `[RMB] <action>`).
//!
//! The Zoom interaction is the port's own (`fio_sim::gui_runtime`). Escape
//! is not touched: it keeps its Play meaning (the pause menu) while a screen
//! is zoomed. It hides a GUI on the screen that takes the pointer
//! ([`PlayGui::close`]) before it pauses.

use fio_sim::gui_runtime::ViewShape;
use fio_sim::session::PlaySession;
use winit::keyboard::KeyCode;

/// A view of `size` pixels, `fov_y` degrees high, as the Zoom pose fits it.
pub(crate) fn shape([w, h]: [u32; 2], fov_y: f32) -> ViewShape {
    ViewShape {
        aspect: w.max(1) as f64 / h.max(1) as f64,
        fov_y: (fov_y as f64).to_radians(),
        height_px: h.max(1) as f64,
    }
}

/// What Play's GUI screens need from the app between hand-offs.
#[derive(Default)]
pub(crate) struct PlayGui {
    /// Right mouse pressed: the next ticks get the use action.
    use_key: bool,
    /// Tab pressed: the engaged Zoom screen is left.
    leave: bool,
    /// Escape pressed: the GUI with the pointer is hidden.
    close: bool,
    /// The pause menu's row for the game's own menu: that is shown.
    open: bool,
    /// As of the last hand-off: a GUI on the screen has the pointer.
    pointer: bool,
    /// The system's own pointer has moved to there on the view, in view
    /// heights from the middle of its top edge; its button is held.
    pub(crate) at: Option<(f64, f64)>,
    pub(crate) held: bool,
    /// Arrow keys: right and down.
    arrows: Vec<(i8, i8)>,
    /// The mouse wheel in notches, down; what is no whole one yet stays.
    wheel: f32,
    /// As of the last hand-off: the game has its own menu, and it is not up.
    opens: bool,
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

    /// Escape, when a GUI on the screen (`fio_sim::gui_on_screen`) has the
    /// pointer: that GUI is hidden. False when none has: it pauses then.
    pub(crate) fn close(&mut self) -> bool {
        self.close |= self.pointer;
        self.pointer
    }

    /// The pause menu's row for the game's own menu: that is shown, where it
    /// is not up. Whether there was one to show.
    pub(crate) fn open(&mut self) -> bool {
        self.open |= self.opens;
        self.opens
    }

    /// Whether a GUI on the screen has the pointer.
    pub(crate) fn points(&self) -> bool {
        self.pointer
    }

    /// An arrow key, while a GUI on the screen has the pointer: whether it
    /// was one.
    pub(crate) fn arrow(&mut self, k: KeyCode) -> bool {
        let way = match k {
            KeyCode::ArrowLeft => (-1, 0),
            KeyCode::ArrowRight => (1, 0),
            KeyCode::ArrowUp => (0, -1),
            KeyCode::ArrowDown => (0, 1),
            _ => return false,
        };
        if self.pointer {
            self.arrows.push(way);
        }
        self.pointer
    }

    /// The mouse wheel, `notches` up: whether a GUI on the screen has the
    /// pointer, and so the wheel.
    pub(crate) fn scroll(&mut self, notches: f32) -> bool {
        if self.pointer && notches.is_finite() {
            self.wheel -= notches;
        }
        self.pointer
    }

    /// The whole notches of it since the last tick.
    fn notches(&mut self) -> i8 {
        let whole = self.wheel.trunc();
        self.wheel -= whole;
        whole as i8
    }

    /// Queue one use action from Play's right mouse button.
    pub(crate) fn use_button(&mut self) {
        self.use_key = true;
    }

    #[cfg(test)]
    pub(crate) fn wants_use(&self) -> bool {
        self.use_key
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
        if std::mem::take(&mut self.close) {
            s.close_screen_gui(0);
        }
        if std::mem::take(&mut self.open) {
            s.open_screen_gui(0);
        }
        s.point_at_gui(0, self.at.take(), self.held);
        for way in self.arrows.drain(..) {
            s.arrow_in_gui(0, way);
        }
        s.scroll_in_gui(0, i32::from(self.notches()));
        if let Some(size) = size {
            s.set_gui_view(0, shape(size, fov_y));
        }
    }

    /// The same for a player of a match on several machines: what their hand
    /// does goes there with the rest.
    pub(crate) fn hand(&mut self, does: &mut fio_sim::together::SeatInput) {
        does.input.actions.set(fio_sim::input::Action::Use, std::mem::take(&mut self.use_key));
        does.leave = std::mem::take(&mut self.leave);
        does.close = std::mem::take(&mut self.close);
        does.open = std::mem::take(&mut self.open);
        (does.point, does.held) = (self.at.take(), self.held);
        does.arrows.append(&mut self.arrows);
        does.wheel = does.wheel.saturating_add(self.notches());
    }

    /// Read what the frame draws from the session.
    pub(crate) fn read(&mut self, s: &PlaySession) {
        self.prompt = s.gui_prompt();
        self.holds = s.gui_holds_player();
        self.pointer = s.players[s.seat()].gui.pointer.is_some();
        self.opens = s.escape_opens_gui(s.seat());
    }

    /// Play stopped.
    pub(crate) fn clear(&mut self) {
        *self = PlayGui::default();
    }
}

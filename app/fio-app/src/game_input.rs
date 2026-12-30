//! Play's keys for the game (`fio_sim::game_keys`): which presses the app
//! hands to the session, and what Fio does with the same key.
//!
//! The rule. A key is the game's only if the map lists it, and only while
//! the game has the keyboard ([`App::game_has_keys`]). Those that walk, turn,
//! use and shoot do that as ever, and the game is told of them as well; any
//! other is the game's alone, before a weapon slot or a key of the user's
//! own (`bind`). The keys of Settings > Shortcuts are the user's before the
//! map's: the game is not told of those.
//!
//! What is held when the game loses the keyboard is let go of at once, as
//! far as the game can tell.

use crate::App;
use fio_app::console::ToastLevel;
use fio_sim::game_keys::GameKeys;
use fio_sim::session::PlaySession;
use fio_world::World;
use winit::event::MouseButton;
use winit::keyboard::{KeyCode, ModifiersState};

/// What is pressed: a key by its place on the keyboard, or a mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    Key(KeyCode),
    Mouse(MouseButton),
}

#[derive(Default)]
pub(crate) struct GameInput {
    /// The property as last read, and what it says.
    text: String,
    listed: Vec<&'static str>,
    /// Down now, as the game was told: the player's place and the key.
    held: Vec<(Press, usize, &'static str)>,
    /// For the next ticks, in order.
    waiting: Vec<(usize, &'static str, bool)>,
}

impl GameInput {
    fn down(&mut self, what: Press, place: usize, key: &'static str) {
        if self.held.iter().any(|h| h.0 == what) {
            return;
        }
        // (Both Shifts are one key, and so are both 3s.)
        let first = !self.held.iter().any(|h| (h.1, h.2) == (place, key));
        self.held.push((what, place, key));
        if first {
            self.waiting.push((place, key, true));
        }
    }

    fn up(&mut self, what: Press) {
        let Some(at) = self.held.iter().position(|h| h.0 == what) else { return };
        let (_, place, key) = self.held.remove(at);
        if !self.held.iter().any(|h| (h.1, h.2) == (place, key)) {
            self.waiting.push((place, key, false));
        }
    }

    /// Whether the map gives its game the key called `name`.
    pub(crate) fn takes(&self, name: &str) -> bool {
        fio_sim::game_keys::named(name).is_some_and(|k| self.listed.contains(&k))
    }

    /// The game no longer has the keyboard: nothing is held.
    pub(crate) fn let_go(&mut self) {
        while let Some(&(what, ..)) = self.held.first() {
            self.up(what);
        }
    }

    /// Read what the map gives. What is wrong with it, when it is new.
    fn read(&mut self, s: &PlaySession, w: &World) -> Vec<String> {
        let text = s.game_keys(w);
        if text == self.text {
            return Vec::new();
        }
        self.text = text.to_string();
        let read = GameKeys::read(text);
        self.listed = read.keys;
        read.wrong
    }

    fn feed(&mut self, s: &mut PlaySession) {
        for (place, key, down) in self.waiting.drain(..) {
            s.queue_game_key(place, key, down);
        }
    }

    /// The first player's, for the next tick.
    pub(crate) fn pressed(&mut self) -> Vec<(&'static str, bool)> {
        let all = self.waiting.drain(..);
        all.filter(|w| w.0 == 0).map(|(_, key, down)| (key, down)).collect()
    }

    /// `key` was pressed and let go of.
    pub(crate) fn tap(&mut self, key: &'static str) {
        self.waiting.extend([(0, key, true), (0, key, false)]);
    }

    /// The session these were for was replaced (a load): it is told nothing.
    pub(crate) fn forget(&mut self) {
        self.held.clear();
        self.waiting.clear();
    }

    /// Play began or stopped.
    pub(crate) fn clear(&mut self) {
        *self = GameInput::default();
    }
}

/// The key's name as the game is told it: by its place on a US keyboard, as
/// all of Play's keys go.
fn name_of(what: Press) -> Option<&'static str> {
    let word = match what {
        Press::Key(KeyCode::ShiftLeft | KeyCode::ShiftRight) => "Shift".into(),
        Press::Key(k) => crate::console_tools::code_name(k)?,
        Press::Mouse(MouseButton::Left) => "Mouse1".into(),
        Press::Mouse(MouseButton::Right) => "Mouse2".into(),
        Press::Mouse(MouseButton::Middle) => "Mouse3".into(),
        Press::Mouse(MouseButton::Back) => "Mouse4".into(),
        Press::Mouse(MouseButton::Forward) => "Mouse5".into(),
        Press::Mouse(MouseButton::Other(_)) => return None,
    };
    fio_sim::game_keys::named(&word)
}

/// Whether Fio goes on doing what it does with a key the game is told of.
fn fio_too(what: Press) -> bool {
    match what {
        Press::Key(k) => crate::play_ui::drive_key(k) || matches!(k, KeyCode::ShiftLeft | KeyCode::ShiftRight),
        Press::Mouse(_) => true,
    }
}

impl App {
    /// Whether what is pressed is for the game: it is being played, the
    /// mouse taken for it, and nothing of Fio's (the pause menu, the
    /// console, a Zoom screen, the end of a level) has the keyboard.
    pub(crate) fn game_has_keys(&self) -> bool {
        self.playing() && self.play_has_keys()
    }

    /// The same, of a Play whose session is in hand.
    fn play_has_keys(&self) -> bool {
        (self.grabbed || self.pointing)
            && !self.world_paused()
            && self.pause.is_none()
            && self.console_pick.is_none()
            && !self.typing_over_play()
            && !self.gui_play.holds
            && self.play_hud.state.level_complete.is_none()
    }

    /// `what` went down. True when that is the game's alone, and Fio does
    /// nothing with it.
    pub(crate) fn game_press(&mut self, what: Press, repeat: bool) -> bool {
        if self.game_input.listed.is_empty() || !self.game_has_keys() {
            return false;
        }
        // With Ctrl, Alt or Cmd it is the system's, or a key of Fio's. (The
        // second player jumps with the right Ctrl.)
        let mut mods = self.mods & (ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER);
        let two = self.split.shown.is_some();
        if two && self.keys.contains(&KeyCode::ControlRight) {
            mods.remove(ModifiersState::CONTROL);
        }
        if !mods.is_empty() {
            return false;
        }
        let Some(key) = name_of(what).filter(|k| self.game_input.listed.contains(k)) else { return false };
        let mut place = 0;
        let mut fio = fio_too(what);
        if let Press::Key(k) = what {
            if self.is_setting_key(k) {
                return false;
            }
            if two && crate::split_screen::is_second_key(k) {
                (place, fio) = (1, true);
            }
        }
        if !repeat {
            self.game_input.down(what, place, key);
        }
        !fio
    }

    pub(crate) fn game_release(&mut self, what: Press) {
        self.game_input.up(what);
    }

    /// What was pressed, to the session with the next ticks (`run`: there
    /// are some).
    pub(crate) fn feed_game_keys(&mut self, s: &mut PlaySession, run: bool) {
        for wrong in self.game_input.read(s, &self.ed.world) {
            self.ui.console.toast(ToastLevel::Warning, format!("Game keys: {wrong}"), Some("Input"));
        }
        if !self.play_has_keys() {
            self.game_input.let_go();
        }
        if run && s.together.is_none() {
            self.game_input.feed(s);
        }
    }
}

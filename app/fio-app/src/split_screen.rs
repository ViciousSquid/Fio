//! Split screen (F9, `ss`): a second player beside the first in the same
//! Play, each with half the view (`QtGameView._toggle_splitscreen`): with a
//! HUD, a weapon and a death of their own.
//!
//! The simulation knows nothing of it: it has a list of equal players
//! (`fio_sim::players`), and the second takes a [`PlayerInput`] as the first
//! does. This module fills it, from the gamepad when there is one, else from
//! keys of its own ([`HELD`], [`PRESSED`]).

use crate::gfx::Camera;
use crate::hud::{PlayHud, View};
use crate::key_hud::{KeyHud, PromptPlace};
use crate::{camera_from_eye, play_camera_of, App};
use fio_app::gamepad::{Pads, State};
use fio_app::lens_water::LensWater;
use fio_sim::explosions::Wobble;
use fio_sim::input::{Action, Actions, PlayerInput};
use fio_sim::session::PlaySession;
use winit::keyboard::KeyCode;

/// How fast the second player turns, in degrees a second, unless Settings
/// say (`[Controls] p2_turn_sensitivity`).
const TURN: f64 = 150.0;
/// How much slower a stick looks up and down.
const PITCH: f64 = 0.6;

/// The second player's keys: those held ...
const HELD: [(KeyCode, Action); 3] = [
    (KeyCode::ControlRight, Action::Jump),
    (KeyCode::End, Action::Crouch),
    (KeyCode::ShiftRight, Action::Attack),
];
/// ... and those pressed.
const PRESSED: [(KeyCode, Action); 5] = [
    (KeyCode::ShiftRight, Action::Fire),
    (KeyCode::Enter, Action::Use),
    (KeyCode::NumpadEnter, Action::Use),
    (KeyCode::PageDown, Action::NextWeapon),
    (KeyCode::PageUp, Action::PrevWeapon),
];

/// Whether `k` is the second player's, when there is one.
pub(crate) fn is_second_key(k: KeyCode) -> bool {
    use KeyCode::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
    matches!(k, ArrowUp | ArrowDown | ArrowLeft | ArrowRight) || HELD.iter().chain(&PRESSED).any(|h| h.0 == k)
}

#[derive(Default)]
pub(crate) struct Split {
    pads: Pads,
    /// The pad as the frame before found it: a button is a press once.
    pad: Option<State>,
    /// Presses since the last hand-off.
    pressed: Actions,
    /// Crouching as of the last hand-off: letting go of a GUI is a press.
    crouched: bool,
    /// A turn at full tilt, in radians a second.
    pub(crate) turn: f64,
    pub(crate) hud: PlayHud,
    pub(crate) key_hud: KeyHud,
    /// The water on this lens.
    pub(crate) lens: LensWater,
    /// What writhes round the edges of this screen.
    pub(crate) overlay: crate::overlay::Overlay,
    /// The second player as the frame shows them (the session may be away).
    pub(crate) shown: Option<Shown>,
}

#[derive(Clone, Copy)]
pub(crate) struct Shown {
    pub(crate) cam: Camera,
    pub(crate) ears: Camera,
    pub(crate) view: View,
    /// The water the eye is under.
    pub(crate) tint: Option<[f64; 3]>,
}

impl Split {
    /// Nobody beside the first.
    pub(crate) fn leave(&mut self) {
        if self.shown.take().is_some() {
            self.lens.clear();
            self.overlay.clear();
            self.pressed = Actions::NONE;
        }
    }

    /// How fast the second player turns, from settings.ini's text.
    pub(crate) fn read_turn(&mut self, ini: &str) {
        self.turn = turn_speed(ini);
    }
}

/// `p2_turn_sensitivity` in radians a second. Python takes its degrees for
/// radians, and 10 when it is not set; its Settings write 30, the least the
/// box takes, whenever they save anything: that counts as not set.
fn turn_speed(ini: &str) -> f64 {
    let set = fio_app::settings::get_ini(ini, "Controls", "p2_turn_sensitivity");
    let degrees = set.and_then(|v| v.trim().parse().ok()).filter(|v| *v > 30.0);
    degrees.unwrap_or(TURN).to_radians()
}

/// The pad (and as it was a frame ago), or the keys held, as the tick takes
/// them.
fn input_of(pad: Option<(State, State)>, turn: f64, held: impl Fn(KeyCode) -> bool) -> PlayerInput {
    let mut input = PlayerInput::default();
    let does = &mut input.actions;
    let Some((p, was)) = pad else {
        let axis = |more, less| f64::from(i8::from(held(more)) - i8::from(held(less)));
        input.move_z = axis(KeyCode::ArrowUp, KeyCode::ArrowDown);
        input.turn = (axis(KeyCode::ArrowRight, KeyCode::ArrowLeft) * turn, 0.0);
        for (key, action) in HELD {
            does.set(action, held(key));
        }
        return input;
    };
    for (action, down) in [(Action::Jump, p.jump), (Action::Crouch, p.crouch), (Action::Sprint, p.run), (Action::Attack, p.fire)] {
        does.set(action, down);
    }
    for (action, down, before) in [
        (Action::Fire, p.fire, was.fire),
        (Action::AltFire, p.alt_fire, was.alt_fire),
        (Action::Use, p.use_, was.use_),
        (Action::Reload, p.reload, was.reload),
        (Action::NextWeapon, p.next, was.next),
        (Action::PrevWeapon, p.prev, was.prev),
    ] {
        does.set(action, down && !before);
    }
    // The tick's `x` runs to the left, its look down.
    (input.move_x, input.move_z) = (-p.left[0], p.left[1]);
    input.turn = (p.right[0] * turn, -p.right[1] * turn * PITCH);
    input
}

impl App {
    /// F9, `ss`: a second player in, or out. Entering Play starts with one.
    pub(crate) fn toggle_split_screen(&mut self) {
        if self.shares_play() {
            return self.play_toast("No split screen while others play with you".into());
        }
        self.whole_world();
        let Some(s) = self.session.as_mut() else { return };
        let on = s.players.len() < 2;
        if on {
            s.add_player(&self.ed.world);
            let ini = fio_app::settings::read_ini(&fio_app::settings::Settings::default_path(&self.root));
            self.split.read_turn(&ini);
            self.split.hud = self.play_hud.another();
            self.split.key_hud.clear();
            self.split.key_hud.place = PromptPlace::Off;
            self.split.pressed = Actions::NONE;
        } else {
            while s.players.len() > 1 {
                s.remove_player(&mut self.ed.world, 1);
            }
        }
        self.play_toast(format!("Split-Screen: {}  [F9]", if on { "ON" } else { "OFF" }));
    }

    /// A press of key `k` in Play: true when it is the second player's,
    /// before it is anyone else's.
    pub(crate) fn second_key(&mut self, k: KeyCode, repeat: bool) -> bool {
        if self.split.shown.is_none() {
            return false;
        }
        if let Some(&(_, action)) = PRESSED.iter().find(|p| p.0 == k) {
            if !repeat {
                self.split.pressed.set(action, true);
            }
            return true;
        }
        let ours = is_second_key(k);
        if ours {
            self.keys.insert(k);
        }
        ours
    }

    /// Give the second player what they do in the next ticks. While the game
    /// stands still (`run` is false) a press is nothing.
    pub(crate) fn feed_second(&mut self, s: &mut PlaySession, run: bool) {
        if !s.split() {
            return;
        }
        let pad = self.split.pads.read();
        let was = std::mem::replace(&mut self.split.pad, pad).unwrap_or_default();
        let mut input = input_of(pad.map(|p| (p, was)), self.split.turn, |k| self.keys.contains(&k));
        input.actions = input.actions | std::mem::take(&mut self.split.pressed);
        if !run {
            return;
        }
        // (A click goes in as the first player's does.)
        if input.does(Action::Fire) {
            input.actions.set(Action::Fire, false);
            s.click_of(1);
        }
        // With no stick, the keys that walk move a GUI's pointer up and down.
        if pad.is_none() && s.players[1].gui.holds_player() {
            input.turn.1 = -input.move_z * self.split.turn;
        }
        // Crouching lets go of a Zoom screen (the first player's Tab).
        if input.does(Action::Crouch) && s.players[1].gui.holds_player() {
            s.players[1].gui.request_leave();
        }
        // It hides a GUI on their screen that takes the pointer (Escape).
        let crouched = std::mem::replace(&mut self.split.crouched, input.does(Action::Crouch));
        if input.does(Action::Crouch) && !crouched {
            s.close_screen_gui(1);
        }
        if let Some(size) = self.view_sizes[crate::gfx::SECOND_SLOT] {
            s.set_gui_view(1, crate::gui_zoom::shape(size, crate::PLAY_FOV));
        }
        s.set_input(1, input);
        let use_key = if pad.is_some() { "X" } else { "ENTER" };
        self.split.key_hud.name_use(Some(use_key));
    }

    /// What this frame shows of the second player; `dt` is how long the game
    /// went on.
    pub(crate) fn read_second(&mut self, wobble: Option<&Wobble>, dt: f64) {
        // (A cutscene, and a camera shown, has the whole view.)
        let Some(s) = self.session.as_ref().filter(|s| s.split() && !s.cutscene.takes_view()) else {
            self.split.leave();
            return;
        };
        let split = &mut self.split;
        let mut cam = play_camera_of(s, 1);
        if let Some(w) = wobble {
            cam = crate::shaken_camera(cam, w);
        }
        let me = &s.players[1];
        split.hud.read_of(&self.ed.world, s, 1);
        split.hud.smoking.wants = me.last.does(Action::Attack) && me.arms.smokes();
        split.key_hud.read(&me.hud.hud_message, me.hud.hud_key_name.as_deref(), me.gui.prompt());
        let under = me.body.eye_underwater;
        let look = s.render_eye_of(1);
        let wading = fio_app::lens_water::wets_bottom_half(me.body.water_depth_frac, under);
        split.overlay.frame(dt, me.overlay, None);
        split.lens.frame(dt, under, wading, [look.angle, look.pitch]);
        split.lens.bloodied(&s.explosions.gibs, cam.pos.map(f64::from), cam.forward().map(f64::from));
        split.shown = Some(Shown {
            cam,
            ears: camera_from_eye(&look),
            view: View::of(s, 1),
            tint: under.then(|| crate::water_tint(&me.body)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_pad_drive_the_second_player() {
        let keys = input_of(None, 2.0, |k| matches!(k, KeyCode::ArrowUp | KeyCode::ArrowLeft | KeyCode::ControlRight));
        assert_eq!((keys.move_z, keys.move_x, keys.turn), (1.0, 0.0, (-2.0, 0.0)));
        assert!(keys.does(Action::Jump) && !keys.does(Action::Crouch));
        let pad = State { left: [1.0, 0.5], right: [0.0, 1.0], crouch: true, fire: true, next: true, ..Default::default() };
        let i = input_of(Some((pad, State::default())), 2.0, |_| true);
        assert_eq!((i.move_x, i.move_z), (-1.0, 0.5));
        // Pushed up, the stick looks up, at a steady pace.
        assert_eq!(i.turn, (0.0, -1.2));
        assert!(i.does(Action::Crouch) && i.does(Action::Fire) && i.does(Action::NextWeapon) && !i.does(Action::Jump));
        // Kept down, a button is a press once.
        let i = input_of(Some((pad, pad)), 2.0, |_| true);
        assert!(i.does(Action::Crouch) && !i.does(Action::Fire) && !i.does(Action::NextWeapon));
    }

    #[test]
    fn the_turn_speed_is_in_degrees() {
        let ini = |v: &str| format!("[Controls]\np2_turn_sensitivity = {v}\n");
        assert_eq!(turn_speed(&ini("90")), std::f64::consts::FRAC_PI_2);
        assert_eq!(turn_speed(&ini("30")), TURN.to_radians());
        assert_eq!(turn_speed(""), TURN.to_radians());
    }
}

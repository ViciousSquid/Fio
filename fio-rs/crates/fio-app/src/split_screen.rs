//! Split screen (F9, `ss`): Player 2 beside Player 1 in the same Play, each
//! with half the view (`QtGameView._toggle_splitscreen`). Player 2 has the
//! gamepad when there is one, else the arrow keys: up and down walk, left
//! and right turn, and the right Ctrl key jumps.

use crate::gfx::Camera;
use crate::{camera_from_eye, App};
use fio_app::gamepad::{Pads, State};
use fio_sim::player2::Input;
use fio_sim::session::{PlaySession, TICK_DT};
use winit::keyboard::KeyCode;

/// How fast Player 2 turns, in degrees a second, unless Settings say
/// (`[Controls] p2_turn_sensitivity`).
const TURN: f64 = 150.0;
/// A radian of `Input::look_dy`.
const LOOK_UNIT: f64 = 0.002;

#[derive(Default)]
pub(crate) struct Split {
    pads: Pads,
    /// Player 2 as the frame shows it (the session may be away).
    pub(crate) shown: Option<Shown>,
}

#[derive(Clone, Copy)]
pub(crate) struct Shown {
    pub(crate) cam: Camera,
    pub(crate) health: f64,
    pub(crate) dead: bool,
    /// The water its eye is under.
    pub(crate) tint: Option<[f64; 3]>,
}

/// `p2_turn_sensitivity` in radians a second. Python takes its degrees for
/// radians, and 10 when it is not set; its Settings write 30, the least the
/// box takes, whenever they save anything: that counts as not set.
fn turn_speed(ini: &str) -> f64 {
    let set = fio_app::settings::get_ini(ini, "Controls", "p2_turn_sensitivity");
    let degrees = set.and_then(|v| v.trim().parse().ok()).filter(|v| *v > 30.0);
    degrees.unwrap_or(TURN).to_radians()
}

/// The pad's sticks, or the keys held, as the tick takes them.
fn input_of(pad: Option<State>, turn: f64, held: impl Fn(KeyCode) -> bool) -> Input {
    if let Some(p) = pad {
        return Input {
            // The tick's `x` runs to the left, its look down.
            move_x: -p.left[0],
            move_z: p.left[1],
            look_dx: p.right[0],
            look_dy: -p.right[1] * turn * 0.6 * TICK_DT / LOOK_UNIT,
            jump: p.jump,
            crouch: p.crouch,
        };
    }
    let axis = |more, less| f64::from(i8::from(held(more)) - i8::from(held(less)));
    Input {
        move_z: axis(KeyCode::ArrowUp, KeyCode::ArrowDown),
        look_dx: axis(KeyCode::ArrowRight, KeyCode::ArrowLeft),
        jump: held(KeyCode::ControlRight),
        ..Default::default()
    }
}

impl App {
    /// F9, `ss`: Player 2 in, or out. Entering Play always starts without.
    pub(crate) fn toggle_split_screen(&mut self) {
        self.whole_world();
        let Some(s) = self.session.as_mut() else { return };
        let on = s.player2().is_none();
        s.set_player2(on);
        if let Some(two) = s.player2_mut() {
            let ini = std::fs::read_to_string(fio_app::settings::Settings::default_path(&self.root));
            two.turn_sensitivity = turn_speed(&ini.unwrap_or_default());
        }
        self.play_toast(format!("Split-Screen: {}  [F9]", if on { "ON" } else { "OFF" }));
    }

    /// Whether key `k` is Player 2's, before it is anyone else's.
    pub(crate) fn player2_key(&self, k: KeyCode) -> bool {
        use KeyCode::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, ControlRight};
        self.split.shown.is_some() && matches!(k, ArrowUp | ArrowDown | ArrowLeft | ArrowRight | ControlRight)
    }

    /// Give Player 2 its input for the next ticks (`set_p2_input`).
    pub(crate) fn feed_player2(&mut self, s: &mut PlaySession) {
        let Some(two) = s.player2_mut() else { return };
        let pad = self.split.pads.read();
        two.input = input_of(pad, two.turn_sensitivity, |k| self.keys.contains(&k));
    }

    /// What this frame shows of Player 2.
    pub(crate) fn read_player2(&mut self) {
        // (A cutscene has the whole view.)
        let shown = self.session.as_ref().filter(|s| !s.cutscene.active()).and_then(|s| {
            let two = s.player2()?;
            Some(Shown {
                cam: camera_from_eye(&s.player2_eye()?),
                health: two.health,
                dead: two.dead,
                tint: two.body.eye_underwater.then(|| crate::water_tint(&two.body)),
            })
        });
        self.split.shown = shown;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_pad_drive_player_2() {
        let keys = input_of(None, 2.0, |k| matches!(k, KeyCode::ArrowUp | KeyCode::ArrowLeft | KeyCode::ControlRight));
        assert_eq!((keys.move_z, keys.move_x, keys.look_dx, keys.jump), (1.0, 0.0, -1.0, true));
        let pad = State { left: [1.0, 0.5], right: [0.0, 1.0], jump: false, crouch: true };
        let i = input_of(Some(pad), 2.0, |_| true);
        assert_eq!((i.move_x, i.move_z, i.look_dx, i.jump, i.crouch), (-1.0, 0.5, 0.0, false, true));
        // Pushed up, the stick looks up, at a steady pace.
        assert!((i.look_dy * LOOK_UNIT / TICK_DT + 1.2).abs() < 1e-9);
    }

    #[test]
    fn the_turn_speed_is_in_degrees() {
        let ini = |v: &str| format!("[Controls]\np2_turn_sensitivity = {v}\n");
        assert_eq!(turn_speed(&ini("90")), std::f64::consts::FRAC_PI_2);
        assert_eq!(turn_speed(&ini("30")), TURN.to_radians());
        assert_eq!(turn_speed(""), TURN.to_radians());
    }
}

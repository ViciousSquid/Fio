//! The second player's gamepad (`QtGameView._poll_gamepad`): the first one
//! there is, plugged in at any time. With none, or no way to ask, they have
//! keys of their own (`split_screen`).
//!
//! Linux reads the kernel's joystick devices itself (gilrs needs libudev's
//! headers to build there); Windows and macOS go through gilrs.

/// What the pad says: each stick to the right and up, -1 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub left: [f64; 2],
    pub right: [f64; 2],
    /// The lower and the right-hand face button (A and B).
    pub jump: bool,
    pub crouch: bool,
    /// The left-hand and the upper one (X and Y).
    pub use_: bool,
    pub reload: bool,
    /// The triggers, right and left, pulled past halfway.
    pub fire: bool,
    pub alt_fire: bool,
    /// The bumpers, right and left.
    pub next: bool,
    pub prev: bool,
    /// The left stick pressed in.
    pub run: bool,
}

/// A stick this near its middle is at rest.
pub const DEAD: f64 = 0.15;

/// A trigger past this is pulled (at rest its axis is at -1).
#[cfg(target_os = "linux")]
const TRIGGER: f64 = 0.0;

fn past_dead(v: f64) -> f64 {
    if v.abs() > DEAD {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// How long until a pad is looked for again when there is none.
#[cfg(target_os = "linux")]
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(target_os = "linux")]
mod linux {
    use super::{past_dead, State, TRIGGER};
    use std::fs::File;
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;

    // linux/joystick.h and linux/input-event-codes.h.
    const JSIOCGAXMAP: u32 = 0x8040_6a32;
    const JSIOCGBTNMAP: u32 = 0x8400_6a34;
    const EVENT_BUTTON: u8 = 1;
    const EVENT_AXIS: u8 = 2;
    const EVENT_INIT: u8 = 0x80;
    pub(super) const ABS_X: u8 = 0;
    pub(super) const ABS_Y: u8 = 1;
    const ABS_Z: u8 = 2;
    pub(super) const ABS_RX: u8 = 3;
    pub(super) const ABS_RY: u8 = 4;
    const ABS_RZ: u8 = 5;
    pub(super) const BTN_SOUTH: u16 = 0x130;
    const BTN_EAST: u16 = 0x131;
    // (The kernel's names for these two are the other way about.)
    const BTN_Y: u16 = 0x134;
    const BTN_X: u16 = 0x133;
    const BTN_TL: u16 = 0x136;
    const BTN_TR: u16 = 0x137;
    const BTN_TL2: u16 = 0x138;
    pub(super) const BTN_TR2: u16 = 0x139;
    const BTN_THUMBL: u16 = 0x13d;

    pub struct Pad {
        file: Option<File>,
        axis_map: [u8; 64],
        button_map: [u16; 512],
        axes: [f64; 64],
        buttons: [bool; 512],
    }

    impl Pad {
        pub fn find() -> Option<Pad> {
            (0..8).find_map(|n| {
                let mut options = std::fs::OpenOptions::new();
                options.read(true).custom_flags(libc::O_NONBLOCK);
                let file = options.open(format!("/dev/input/js{n}")).ok()?;
                let (mut axis_map, mut button_map) = ([0u8; 64], [0u16; 512]);
                // SAFETY: each request fills an array of the size its number
                // encodes, which these are.
                let known = unsafe {
                    libc::ioctl(file.as_raw_fd(), JSIOCGAXMAP as _, axis_map.as_mut_ptr()) >= 0
                        && libc::ioctl(file.as_raw_fd(), JSIOCGBTNMAP as _, button_map.as_mut_ptr()) >= 0
                };
                known.then(|| Pad::new(Some(file), axis_map, button_map))
            })
        }

        pub(super) fn new(file: Option<File>, axis_map: [u8; 64], button_map: [u16; 512]) -> Pad {
            Pad { file, axis_map, button_map, axes: [0.0; 64], buttons: [false; 512] }
        }

        /// Take what came in since; `None`: the pad is gone.
        pub fn read(&mut self) -> Option<State> {
            let mut e = [0u8; 8];
            while let Some(file) = &mut self.file {
                match file.read(&mut e) {
                    Ok(8) => self.event(e),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    _ => return None,
                }
            }
            Some(self.state())
        }

        /// One `struct js_event`: time, value, type, number.
        pub(super) fn event(&mut self, e: [u8; 8]) {
            let value = i16::from_ne_bytes([e[4], e[5]]);
            let number = usize::from(e[7]);
            match e[6] & !EVENT_INIT {
                EVENT_AXIS if number < 64 => self.axes[number] = f64::from(value) / 32767.0,
                EVENT_BUTTON => self.buttons[number] = value != 0,
                _ => {}
            }
        }

        pub(super) fn state(&self) -> State {
            let axis = |code: u8| {
                let n = self.axis_map.iter().enumerate().position(|(n, &c)| c == code && (n == 0 || c != 0));
                n.map(|n| self.axes[n])
            };
            let button = |code: u16| self.button_map.iter().position(|&c| c == code).is_some_and(|n| self.buttons[n]);
            // The right stick, on some pads named as the triggers are on others
            // (whose triggers are then buttons alone).
            let (right, pulled) = match (axis(ABS_RX), axis(ABS_RY)) {
                (Some(x), Some(y)) => ([x, y], [axis(ABS_RZ), axis(ABS_Z)]),
                _ => ([axis(ABS_Z).unwrap_or(0.0), axis(ABS_RZ).unwrap_or(0.0)], [None; 2]),
            };
            let pulled = pulled.map(|v| v.is_some_and(|v| v > TRIGGER));
            let left = [axis(ABS_X).unwrap_or(0.0), axis(ABS_Y).unwrap_or(0.0)];
            // The devices' axes run down.
            let up = |[x, y]: [f64; 2]| [past_dead(x), past_dead(-y)];
            State {
                left: up(left),
                right: up(right),
                jump: button(BTN_SOUTH),
                crouch: button(BTN_EAST),
                use_: button(BTN_X),
                reload: button(BTN_Y),
                fire: button(BTN_TR2) || pulled[0],
                alt_fire: button(BTN_TL2) || pulled[1],
                next: button(BTN_TR),
                prev: button(BTN_TL),
                run: button(BTN_THUMBL),
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Default)]
pub struct Pads {
    pad: Option<linux::Pad>,
    looked: Option<std::time::Instant>,
}

#[cfg(target_os = "linux")]
impl Pads {
    /// The pad now; `None`: there is none.
    pub fn read(&mut self) -> Option<State> {
        if self.pad.is_none() && self.looked.is_none_or(|t| t.elapsed() > LOOK_AGAIN) {
            self.looked = Some(std::time::Instant::now());
            self.pad = linux::Pad::find();
        }
        let state = self.pad.as_mut()?.read();
        if state.is_none() {
            self.pad = None;
        }
        state
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[derive(Default)]
pub struct Pads {
    /// Asked for once; `Some(None)`: there is no way to ask here.
    gilrs: Option<Option<gilrs::Gilrs>>,
}

#[cfg(any(windows, target_os = "macos"))]
impl Pads {
    /// The pad now; `None`: there is none.
    pub fn read(&mut self) -> Option<State> {
        use gilrs::{Axis, Button};
        let g = self.gilrs.get_or_insert_with(|| gilrs::Gilrs::new().ok()).as_mut()?;
        while g.next_event().is_some() {}
        let (_, pad) = g.gamepads().next()?;
        let axis = |a| past_dead(f64::from(pad.value(a)));
        Some(State {
            left: [axis(Axis::LeftStickX), axis(Axis::LeftStickY)],
            right: [axis(Axis::RightStickX), axis(Axis::RightStickY)],
            jump: pad.is_pressed(Button::South),
            crouch: pad.is_pressed(Button::East),
            use_: pad.is_pressed(Button::West),
            reload: pad.is_pressed(Button::North),
            fire: pad.is_pressed(Button::RightTrigger2),
            alt_fire: pad.is_pressed(Button::LeftTrigger2),
            next: pad.is_pressed(Button::RightTrigger),
            prev: pad.is_pressed(Button::LeftTrigger),
            run: pad.is_pressed(Button::LeftThumb),
        })
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
#[derive(Default)]
pub struct Pads;

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
impl Pads {
    pub fn read(&mut self) -> Option<State> {
        None
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::linux::*;
    use super::*;

    /// An Xbox pad's order: the triggers lie between the sticks.
    #[test]
    fn the_sticks_are_found_by_what_they_are() {
        let mut axes = [0u8; 64];
        axes[..8].copy_from_slice(&[ABS_X, ABS_Y, 2, ABS_RX, ABS_RY, 5, 16, 17]);
        let mut buttons = [0u16; 512];
        buttons[..2].copy_from_slice(&[BTN_SOUTH, BTN_SOUTH + 1]);
        let mut pad = Pad::new(None, axes, buttons);
        let event = |value: i16, kind: u8, number: u8| {
            let [a, b] = value.to_ne_bytes();
            [0, 0, 0, 0, a, b, kind, number]
        };
        assert_eq!(pad.read(), Some(State::default()));
        pad.event(event(-32767, 2 | 0x80, 1)); // left stick up
        pad.event(event(32767, 2, 3)); // right stick right
        pad.event(event(-32767, 2, 2)); // a trigger at rest
        pad.event(event(3000, 2, 0)); // hardly moved
        pad.event(event(1, 1, 0));
        let state = pad.read().unwrap();
        assert_eq!((state.left, state.right), ([0.0, 1.0], [1.0, 0.0]));
        assert!(state.jump && !state.crouch && !state.fire && !state.alt_fire);
        pad.event(event(20000, 2, 5)); // the right trigger pulled
        assert!(pad.read().unwrap().fire);
    }
}

//! Player input, without a window: what Qt's key handlers write into
//! `engine/threaded_game_state.py` and the logic tick consumes.
//!
//! [`TickInput`] is what a host feeds per tick (held keys, mouse delta, a
//! use press, a shot); [`InputState`] is the game state's latch: held keys
//! are read, the mouse delta accumulates until consumed, a use press and a
//! shot stay latched until a tick consumes them
//! (`consume_mouse_delta`/`consume_use_key`/`consume_shot`).

/// Held keys (`engine/logic_player.py`'s Qt key values, as bits).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Keys(pub u16);

impl Keys {
    pub const W: Keys = Keys(1);
    pub const S: Keys = Keys(2);
    pub const A: Keys = Keys(4);
    pub const D: Keys = Keys(8);
    pub const SPACE: Keys = Keys(16);
    pub const C: Keys = Keys(32);
    pub const SHIFT: Keys = Keys(64);
    pub const NONE: Keys = Keys(0);

    pub fn contains(self, k: Keys) -> bool {
        self.0 & k.0 == k.0 && k.0 != 0
    }
    pub fn with(self, k: Keys) -> Keys {
        Keys(self.0 | k.0)
    }
}

impl std::ops::BitOr for Keys {
    type Output = Keys;
    fn bitor(self, o: Keys) -> Keys {
        Keys(self.0 | o.0)
    }
}

/// One tick's input, as `tests/helpers/session.py::FioTestSession.step`
/// writes it: `set_keys`, `set_mouse_delta`, `queue_shot`,
/// `set_use_key_pressed`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TickInput {
    pub keys: Keys,
    /// Mouse delta in pixels (`set_mouse_delta(dx, dy)`: replaces, not adds).
    pub mouse: (f64, f64),
    pub use_key: bool,
    pub shoot: bool,
    /// Weapon slot keys pressed (`consume_weapon_slots`).
    pub weapon_slots: Vec<u8>,
}

impl TickInput {
    /// `tools/trace_play.py`'s scripted input for tick `tick` (1-based):
    /// W held from tick 5, D added while `tick % 90 > 60`, the mouse turning
    /// (3, 0) from tick 13, a shot every 23 ticks, use every 61.
    pub fn trace_play(tick: u64) -> TickInput {
        let mut keys = if tick > 4 { Keys::W } else { Keys::NONE };
        if tick % 90 > 60 {
            keys = keys | Keys::D;
        }
        TickInput {
            keys,
            mouse: if tick > 12 { (3.0, 0.0) } else { (0.0, 0.0) },
            use_key: tick % 61 == 0,
            shoot: tick % 23 == 0,
            weapon_slots: Vec::new(),
        }
    }
}

/// `ThreadedGameState`'s input latch.
#[derive(Clone, Debug, Default)]
pub struct InputState {
    keys: Keys,
    mouse: (f64, f64),
    use_pressed: bool,
    shot: bool,
    weapon_slots: Vec<u8>,
}

impl InputState {
    /// Write a tick's input as the test session does before `_step_frame`.
    pub fn feed(&mut self, input: &TickInput) {
        self.keys = input.keys;
        self.mouse = input.mouse;
        if input.use_key {
            self.use_pressed = true;
        }
        if input.shoot {
            self.shot = true;
        }
        self.weapon_slots.extend_from_slice(&input.weapon_slots);
    }
    /// Replace the continuously-held key state without touching queued edges.
    pub fn set_keys(&mut self, keys: Keys) {
        self.keys = keys;
    }
    /// Accumulate raw device motion until the next simulation tick consumes it.
    pub fn add_mouse_delta(&mut self, dx: f64, dy: f64) {
        self.mouse.0 += dx;
        self.mouse.1 += dy;
    }
    /// Mouse motion awaiting consumption by the next tick.
    pub fn pending_mouse_delta(&self) -> (f64, f64) {
        self.mouse
    }
    pub fn queue_use_key(&mut self) {
        self.use_pressed = true;
    }
    pub fn queue_shot(&mut self) {
        self.shot = true;
    }
    pub fn queue_weapon_slot(&mut self, slot: u8) {
        self.weapon_slots.push(slot);
    }

    pub fn keys(&self) -> Keys {
        self.keys
    }
    pub fn consume_mouse_delta(&mut self) -> (f64, f64) {
        std::mem::take(&mut self.mouse)
    }
    pub fn consume_use_key(&mut self) -> bool {
        std::mem::take(&mut self.use_pressed)
    }
    pub fn consume_shot(&mut self) -> bool {
        std::mem::take(&mut self.shot)
    }
    pub fn consume_weapon_slots(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.weapon_slots)
    }
    /// Snapshot the held keys and consume every one-shot input for one tick.
    pub fn consume_tick(&mut self) -> TickInput {
        TickInput {
            keys: self.keys,
            mouse: self.consume_mouse_delta(),
            use_key: self.consume_use_key(),
            shoot: self.consume_shot(),
            weapon_slots: self.consume_weapon_slots(),
        }
    }
    /// Drop everything latched (a session starting or stopping).
    pub fn clear(&mut self) {
        *self = InputState::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_play_script() {
        // tools/trace_play.py::_trace
        let t1 = TickInput::trace_play(1);
        assert_eq!(t1.keys, Keys::NONE);
        assert_eq!(t1.mouse, (0.0, 0.0));
        let t5 = TickInput::trace_play(5);
        assert!(t5.keys.contains(Keys::W) && !t5.keys.contains(Keys::D));
        let t60 = TickInput::trace_play(60);
        assert!(!t60.keys.contains(Keys::D));
        let t61 = TickInput::trace_play(61);
        // Tick 61 is both a use press and inside the D-held window:
        // 61 % 90 == 61, which is greater than 60.
        assert!(t61.use_key && t61.keys.contains(Keys::D));
        assert!(TickInput::trace_play(62).keys.contains(Keys::D));
        assert!(TickInput::trace_play(23).shoot && !TickInput::trace_play(23).use_key);
        assert_eq!(TickInput::trace_play(13).mouse, (3.0, 0.0));
        assert_eq!(TickInput::trace_play(12).mouse, (0.0, 0.0));
        assert!(!TickInput::trace_play(90).keys.contains(Keys::D));
    }

    #[test]
    fn accumulated_device_input_is_consumed_once_per_tick() {
        let mut s = InputState::default();
        s.set_keys(Keys::W | Keys::A);
        s.add_mouse_delta(2.0, 1.0);
        s.add_mouse_delta(3.0, -4.0);
        s.queue_use_key();
        s.queue_shot();
        s.queue_weapon_slot(2);
        let first = s.consume_tick();
        assert_eq!(first.keys, Keys::W | Keys::A);
        assert_eq!(first.mouse, (5.0, -3.0));
        assert!(first.use_key && first.shoot);
        assert_eq!(first.weapon_slots, [2]);
        let second = s.consume_tick();
        assert_eq!(second.keys, first.keys);
        assert_eq!(second.mouse, (0.0, 0.0));
        assert!(!second.use_key && !second.shoot);
        assert!(second.weapon_slots.is_empty());
    }

    #[test]
    fn latch_semantics() {
        let mut s = InputState::default();
        s.feed(&TickInput {
            use_key: true,
            mouse: (2.0, 1.0),
            ..Default::default()
        });
        // set_mouse_delta replaces; use stays latched until consumed.
        s.feed(&TickInput {
            mouse: (3.0, 0.0),
            ..Default::default()
        });
        assert_eq!(s.consume_mouse_delta(), (3.0, 0.0));
        assert_eq!(s.consume_mouse_delta(), (0.0, 0.0));
        assert!(s.consume_use_key());
        assert!(!s.consume_use_key());
    }
}

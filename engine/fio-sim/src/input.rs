//! What a player is asked to do, without a window: what Qt's key handlers
//! write into `engine/threaded_game_state.py` and the logic tick consumes.
//!
//! The simulation knows no key, button or axis. A player's input is one
//! [`PlayerInput`]: which way to walk, how to turn, and a set of named
//! [`Action`]s, whoever filled it (the keyboard, a pad, a bot, the network).
//! [`InputState`] is the game state's latch: what is held is read, a look
//! accumulates until consumed, a press stays latched until a tick consumes
//! it (`consume_mouse_delta`/`consume_use_key`/`consume_shot`).
//!
//! [`TickInput`] and [`Keys`] are the form the parity traces are written in:
//! one tick of Python's keys, which becomes a [`PlayerInput`] at the door.

/// Something a player does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Action {
    /// Held.
    Jump,
    /// Held.
    Crouch,
    /// Held.
    Sprint,
    /// The rest are presses: one tick takes each.
    Fire,
    AltFire,
    Use,
    Reload,
    NextWeapon,
    PrevWeapon,
    /// Held: the fire button, for what goes on while it is down.
    Attack,
}

impl Action {
    pub const ALL: [Action; 10] = [
        Action::Jump,
        Action::Crouch,
        Action::Sprint,
        Action::Fire,
        Action::AltFire,
        Action::Use,
        Action::Reload,
        Action::NextWeapon,
        Action::PrevWeapon,
        Action::Attack,
    ];

    /// Goes on for as long as it is held; another is a press.
    pub fn is_held(self) -> bool {
        Actions::HELD.has(self)
    }
}

/// A set of [`Action`]s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Actions(u16);

impl Actions {
    pub const NONE: Actions = Actions(0);
    const HELD: Actions = Actions(0b111 | 1 << Action::Attack as u8);

    pub fn has(self, a: Action) -> bool {
        self.0 & 1 << a as u8 != 0
    }
    pub fn with(self, a: Action) -> Actions {
        Actions(self.0 | 1 << a as u8)
    }
    pub fn set(&mut self, a: Action, on: bool) {
        let bit = 1 << a as u8;
        self.0 = if on { self.0 | bit } else { self.0 & !bit };
    }
    fn held(self) -> Actions {
        Actions(self.0 & Self::HELD.0)
    }
    fn pressed(self) -> Actions {
        Actions(self.0 & !Self::HELD.0)
    }
}

impl std::ops::BitOr for Actions {
    type Output = Actions;
    fn bitor(self, o: Actions) -> Actions {
        Actions(self.0 | o.0)
    }
}

/// What one player is asked to do in a tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerInput {
    /// Which way to walk, -1 to 1: left positive.
    pub move_x: f64,
    /// Forward positive.
    pub move_z: f64,
    /// A turn made since the last tick, right and down positive, in counts
    /// of [`crate::session::MOUSE_SENSITIVITY`] radians (a mouse's pixels;
    /// a Zoom screen's cursor moves by them).
    pub look: (f64, f64),
    /// A turn that goes on (a stick held over), right and down positive, in
    /// radians a second.
    pub turn: (f64, f64),
    pub actions: Actions,
    /// Weapon slots chosen (1 to 5), in order.
    pub slots: Vec<u8>,
    /// Keys the map gives its game ([`crate::game_keys`]) that went down or
    /// up, in order.
    pub keys: Vec<(&'static str, bool)>,
}

impl PlayerInput {
    pub fn does(&self, a: Action) -> bool {
        self.actions.has(a)
    }
}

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
    /// The fire button, down.
    pub const ATTACK: Keys = Keys(128);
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

/// `move_dir` and the flags, exactly as `update_primary` builds them.
impl From<Keys> for PlayerInput {
    fn from(keys: Keys) -> PlayerInput {
        let axis = |plus, minus| {
            f64::from(u8::from(keys.contains(plus))) - f64::from(u8::from(keys.contains(minus)))
        };
        let mut actions = Actions::NONE;
        for (key, action) in [
            (Keys::SPACE, Action::Jump),
            (Keys::C, Action::Crouch),
            (Keys::SHIFT, Action::Sprint),
            (Keys::ATTACK, Action::Attack),
        ] {
            actions.set(action, keys.contains(key));
        }
        PlayerInput {
            move_x: axis(Keys::A, Keys::D),
            move_z: axis(Keys::W, Keys::S),
            actions,
            ..Default::default()
        }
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

impl From<&TickInput> for PlayerInput {
    fn from(t: &TickInput) -> PlayerInput {
        let mut p = PlayerInput::from(t.keys);
        p.look = t.mouse;
        p.actions.set(Action::Use, t.use_key);
        p.actions.set(Action::Fire, t.shoot);
        p.slots.clone_from(&t.weapon_slots);
        p
    }
}

impl From<TickInput> for PlayerInput {
    fn from(t: TickInput) -> PlayerInput {
        (&t).into()
    }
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

/// `ThreadedGameState`'s input latch, one for each player.
#[derive(Clone, Debug, Default)]
pub struct InputState {
    now: PlayerInput,
}

impl InputState {
    /// Write a tick's input as the test session does before `_step_frame`:
    /// what is held and the look replace what was there, presses are added.
    pub fn feed(&mut self, input: PlayerInput) {
        let latched = self.now.actions.pressed();
        let mut slots = std::mem::take(&mut self.now.slots);
        slots.extend_from_slice(&input.slots);
        let mut keys = std::mem::take(&mut self.now.keys);
        keys.extend_from_slice(&input.keys);
        self.now = PlayerInput {
            actions: input.actions | latched,
            slots,
            keys,
            ..input
        };
    }
    /// Replace what is held (the way to walk, a turn that goes on, the held
    /// actions) without touching the look and the presses awaiting a tick;
    /// `input`'s own presses, look and slots are added.
    pub fn hold(&mut self, input: PlayerInput) {
        let look = self.now.look;
        self.feed(input);
        self.now.look.0 += look.0;
        self.now.look.1 += look.1;
    }
    /// Accumulate a look until the next simulation tick consumes it.
    pub fn look(&mut self, dx: f64, dy: f64) {
        self.now.look.0 += dx;
        self.now.look.1 += dy;
    }
    /// What awaits the next tick.
    pub fn pending(&self) -> &PlayerInput {
        &self.now
    }
    /// A press ([`Action::is_held`] ones are held until said otherwise).
    pub fn press(&mut self, a: Action) {
        self.now.actions.set(a, true);
    }
    pub fn select_slot(&mut self, slot: u8) {
        self.now.slots.push(slot);
    }
    /// A key of the game's went down or up.
    pub fn game_key(&mut self, key: &'static str, down: bool) {
        self.now.keys.push((key, down));
    }
    /// Consume the game's keys alone: they are told at the head of the tick,
    /// whatever becomes of the rest (a cutscene, a dead player).
    pub(crate) fn take_game_keys(&mut self) -> Vec<(&'static str, bool)> {
        std::mem::take(&mut self.now.keys)
    }
    /// Snapshot what is held and consume the rest for one tick.
    pub fn consume_tick(&mut self) -> PlayerInput {
        let held = PlayerInput {
            actions: self.now.actions.held(),
            look: (0.0, 0.0),
            slots: Vec::new(),
            keys: Vec::new(),
            ..self.now
        };
        std::mem::replace(&mut self.now, held)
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
    fn keys_build_move_dir() {
        let p = PlayerInput::from(Keys::W | Keys::A);
        assert_eq!((p.move_x, p.move_z), (1.0, 1.0));
        let p = PlayerInput::from(Keys::S | Keys::D | Keys::SHIFT);
        assert_eq!((p.move_x, p.move_z), (-1.0, -1.0));
        assert!(p.does(Action::Sprint) && !p.does(Action::Jump));
        assert_eq!(PlayerInput::from(Keys::W | Keys::S).move_z, 0.0);
    }

    #[test]
    fn accumulated_device_input_is_consumed_once_per_tick() {
        let mut s = InputState::default();
        s.hold((Keys::W | Keys::SPACE).into());
        s.look(2.0, 1.0);
        s.look(3.0, -4.0);
        s.press(Action::Use);
        s.press(Action::Fire);
        s.select_slot(2);
        // Told again what is held, it keeps what was pressed.
        s.hold((Keys::W | Keys::SPACE).into());
        let first = s.consume_tick();
        assert_eq!((first.move_z, first.look), (1.0, (5.0, -3.0)));
        assert!(first.does(Action::Use) && first.does(Action::Fire) && first.does(Action::Jump));
        assert_eq!(first.slots, [2]);
        let second = s.consume_tick();
        assert_eq!(second, (Keys::W | Keys::SPACE).into());
    }

    /// In the order pressed, and in the one tick after.
    #[test]
    fn the_games_keys_wait_in_order() {
        let mut s = InputState::default();
        s.game_key("R", true);
        s.game_key("R", false);
        s.hold(PlayerInput { keys: vec![("R", true)], ..Keys::W.into() });
        assert_eq!(s.pending().keys, [("R", true), ("R", false), ("R", true)]);
        assert_eq!(s.consume_tick().keys.len(), 3);
        assert_eq!(s.consume_tick(), Keys::W.into());
        s.game_key("Tab", true);
        assert_eq!(s.take_game_keys(), [("Tab", true)]);
        assert_eq!(s.consume_tick(), Keys::W.into());
    }

    #[test]
    fn latch_semantics() {
        let mut s = InputState::default();
        s.feed(TickInput { use_key: true, mouse: (2.0, 1.0), ..Default::default() }.into());
        // set_mouse_delta replaces; use stays latched until consumed.
        s.feed(TickInput { mouse: (3.0, 0.0), ..Default::default() }.into());
        let first = s.consume_tick();
        assert_eq!(first.look, (3.0, 0.0));
        assert!(first.does(Action::Use));
        assert_eq!(s.consume_tick(), PlayerInput::default());
    }

    #[test]
    fn what_is_held_and_what_is_a_press() {
        let held: Vec<_> = Action::ALL.into_iter().filter(|a| a.is_held()).collect();
        // (The fire button too: a cigarette is smoked for as long as it is down.)
        let all = [Action::Jump, Action::Crouch, Action::Sprint, Action::Attack];
        assert_eq!(held, all);
        assert!(!Actions::default().with(Action::Reload).has(Action::AltFire));
    }
}

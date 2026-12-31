//! The sounds a session asks for: `game_state.queue_sound(...)`.
//!
//! Python reference: `engine/threaded_game_state.py` (`queue_sound`,
//! `consume_sounds`), `engine/gameplay_sounds.py` (the names),
//! `engine/speaker_audio.py` (via `fio_format::audio_paths`), and every
//! call site: `editor/io_handlers.py` (Speaker inputs),
//! `engine/logic_session.py` (`start_speakers_on_spawn`),
//! `engine/logic_movers.py` (`_door_sounds`), `engine/logic_player.py`
//! (`update_water_sounds`), `engine/logic_triggers.py`
//! (`_apply_player_damage`'s cry), `engine/logic_combat.py` (weapon switch,
//! shot, hit), `engine/monster_ai.py` (a monster's shot),
//! `engine/logic_portals.py` (`_play_transit_sound`),
//! `engine/logic_gui.py` (`_beep_on_new_button`), `engine/explosions.py`
//! (explosions, burning barrels' loops).
//!
//! Sounds are simulation output: the requests, their tick and their
//! parameters. They queue on
//! [`crate::io_host::GameState::sounds`] in the order the systems ask, and
//! the embedding application drains them once a frame
//! ([`crate::PlaySession::take_sounds`]) for the audio layer (`fio-audio`),
//! which mixes them against the camera.

use std::borrow::Cow;

use fio_world::Handle;

/// Splashes and wading (`logic_player.update_water_sounds`).
pub const ENTER_WATER_SOUND: &str = "enterwater.wav";
pub const EXIT_WATER_SOUND: &str = "exitwater.wav";
pub const WATER_WALK_SOUND: &str = "waterwalk.wav";
/// `LogicPlayer.WATERWALK_INTERVAL`: seconds between wading splashes.
pub const WATERWALK_INTERVAL: f64 = 0.45;
/// `_WATER_LOUDNESS`: how far monsters hear a splash.
pub const WATER_LOUDNESS: f64 = 0.7;
/// The player's cries (`_apply_player_damage`).
pub const PAIN_SOUNDS: [&str; 3] = fio_ai::rng::PAIN_SOUNDS;
pub const DEATH_SOUND: &str = fio_ai::rng::DEATH_SOUND;
/// The radius of the player's cry (`_apply_player_damage`).
pub const PAIN_RADIUS: f64 = 512.0;
/// A monster struck by the player.
pub const HIT_SOUND: &str = "hit.mp3";
/// The player switching weapons, once as each switch starts.
pub const WEAPON_SWITCH_SOUND: &str = "weaponswitch.mp3";
/// Something is there anew: a pickup or a barrel that comes back, a player or
/// a monster that does, what a LogicSpawner makes. (Rust only.)
pub const SPAWN_SOUND: &str = "itemspawn.ogg";
/// The spawn effect (`combat::Arrival`), as far as an explosion. (Rust only.)
pub const ARRIVAL_SOUND: &str = "spawn.mp3";
pub const ARRIVAL_RADIUS: f64 = 1400.0;
/// Whoever collects something sounds so, and is heard by monsters as far as
/// the splash of water is. (Rust only.)
pub const COLLECT_SOUND: &str = "collect.ogg";
/// Of a weapon.
pub const COLLECT_WEAPON_SOUND: &str = "collect_weapon.ogg";
/// How far players hear it.
pub const COLLECT_RADIUS: f64 = 768.0;
pub const COLLECT_LOUDNESS: f64 = WATER_LOUDNESS;
/// The beep as the cursor comes onto a usable GUI button, and its volume.
pub const GUI_BEEP_SOUND: &str = "gui_beep.wav";
pub const GUI_BEEP_VOLUME: f64 = 0.5;
/// Doors starting to move (`_door_sounds`).
pub const DOOR_SWING_SOUND: &str = "door_swing_open.wav";
pub const DOOR_SLIDE_SOUND: &str = "door_slide.wav";
pub const DOOR_SOUND_VOLUME: f64 = 1.0;
pub const DOOR_SOUND_RADIUS: f64 = 900.0;
/// `_TRANSIT_SOUND_RADIUS` (`engine/logic_portals.py`).
pub const TRANSIT_SOUND_RADIUS: f64 = 512.0;
/// A monster's shot volume (`monster_ai`: `'volume': 0.6`).
pub const MONSTER_SHOT_VOLUME: f64 = 0.6;
/// A Speaker's radius when it has none (or not a number).
pub const SPEAKER_RADIUS: f64 = 512.0;

/// What a request's `entity_id` names: the channel a later request with
/// the same owner stops or replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Owner {
    /// `id(thing)`: a Speaker, a monster.
    Thing(Handle),
    /// `('barrel_fire', id(prop))`: a burning barrel's loop.
    Fire(Handle),
}

/// `{'action': 'play', ...}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    /// As asked: a bare name (`assets/sounds`), or an `assets/...` path.
    pub file: Cow<'static, str>,
    pub volume: f64,
    pub looping: bool,
    pub owner: Option<Owner>,
    /// Where it is heard from (`None`: not positional).
    pub position: Option<[f64; 3]>,
    /// `None`: the request has none (the audio layer's 512 applies).
    pub radius: Option<f64>,
    /// `'global'`: heard everywhere at full volume.
    pub global: bool,
}

impl Play {
    /// `{'file': file, 'volume': volume}`.
    pub fn new(file: impl Into<Cow<'static, str>>, volume: f64) -> Play {
        Play {
            file: file.into(),
            volume,
            looping: false,
            owner: None,
            position: None,
            radius: None,
            global: false,
        }
    }

    pub fn at(mut self, position: [f64; 3], radius: Option<f64>) -> Play {
        self.position = Some(position);
        self.radius = radius;
        self
    }

    pub fn owned(mut self, owner: Owner) -> Play {
        self.owner = Some(owner);
        self
    }
}

/// [`SPAWN_SOUND`] from `at`.
pub fn spawned(at: [f64; 3]) -> SoundRequest {
    SoundRequest::Play(Play::new(SPAWN_SOUND, 1.0).at(at, None))
}

/// One `game_state.queue_sound(request)`.
#[derive(Clone, Debug, PartialEq)]
pub enum SoundRequest {
    Play(Play),
    /// `{'action': 'stop', 'entity_id': ...}`.
    Stop(Owner),
    /// The owner's loop is heard from here now: a Speaker on a lift.
    Move(Owner, [f64; 3]),
}

impl SoundRequest {
    pub fn owner(&self) -> Option<Owner> {
        match self {
            SoundRequest::Play(p) => p.owner,
            SoundRequest::Stop(o) | SoundRequest::Move(o, _) => Some(*o),
        }
    }

    pub fn file(&self) -> Option<&str> {
        match self {
            SoundRequest::Play(p) => Some(&p.file),
            SoundRequest::Stop(_) | SoundRequest::Move(..) => None,
        }
    }
}

/// `gameplay_sounds.sound_key(name)`.
pub fn sound_key(name: &str) -> Option<String> {
    fio_format::audio_paths::speaker_sound_path(name).map(|p| p.to_lowercase())
}

/// `is_water_transition_sound(name)`: never a portal's transit sound.
pub fn is_water_transition_sound(name: &str) -> bool {
    let Some(key) = sound_key(name) else {
        return false;
    };
    [ENTER_WATER_SOUND, EXIT_WATER_SOUND]
        .iter()
        .any(|n| sound_key(n).as_deref() == Some(key.as_str()))
}

/// The player's position as Python's sounds read it (PyGLM's float32
/// components as Python floats).
pub fn player_at(p: &fio_physics::Player) -> [f64; 3] {
    [p.pos.x as f64, p.pos.y as f64, p.pos.z as f64]
}

/// The player's cry for a blow (`_apply_player_damage`): the death cry for
/// the one that kills, else the pain cry drawn.
pub fn cry(file: &'static str, at: [f64; 3]) -> SoundRequest {
    SoundRequest::Play(Play::new(file, 1.0).at(at, Some(PAIN_RADIUS)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_transitions_match_any_spelling() {
        assert!(is_water_transition_sound("enterwater.wav"));
        assert!(is_water_transition_sound("assets/sounds/EnterWater.wav"));
        assert!(is_water_transition_sound("sounds/exitwater.wav"));
        assert!(!is_water_transition_sound("waterwalk.wav"));
        assert!(!is_water_transition_sound("../enterwater.wav"));
    }
}

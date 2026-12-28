//! `engine/monster_constants.py`: distances in world units, times in seconds.

use fio_json::Map;

use crate::props::{get_f64_or, monster_type};

pub const MONSTER_SIGHT_RANGE: f64 = 1024.0;
pub const MONSTER_SHOOT_INTERVAL: f64 = 1.5;
pub const MONSTER_SHOOT_ANIM_TIME: f64 = 0.35;
pub const MONSTER_MOVE_SPEED: f64 = 90.0;
pub const MONSTER_STOP_DISTANCE: f64 = 85.0;

pub const MONSTER_TYPES: [&str; 2] = ["human", "flying"];
/// `engine/physics/rules.py`: a human type monster weighs the player's 85 kg.
pub const MONSTER_MASS: f64 = 85.0;
pub const FLYER_MASS: f64 = 45.0;

/// `monster_mass(props)`: from the type alone.
pub fn monster_mass(props: &Map) -> f64 {
    match monster_type(props) {
        "flying" => FLYER_MASS,
        _ => MONSTER_MASS,
    }
}

/// `monster_opens_doors(props)`: human types know doors.
pub fn monster_opens_doors(props: &Map) -> bool {
    monster_type(props) == "human"
}

pub const MONSTER_SPRITE_IDLE: &str = "idle.png";
pub const MONSTER_SPRITE_SHOOT: &str = "shoot.png";
pub const MONSTER_SPRITE_DEAD: &str = "dead.png";
pub const MONSTER_PROJECTILE_SPRITE: &str = "projectile.png";

/// `MONSTER_SPRITE_SIZES` (width, height).
pub fn monster_sprite_size(kind: &str) -> (f64, f64) {
    match kind {
        "human" => (128.0, 192.0),
        "flying" => (160.0, 160.0),
        _ => (128.0, 128.0),
    }
}

/// `MONSTER_EYE_RISE` by type (`MONSTER_EYE_RISE_DEFAULT` otherwise).
pub fn eye_rise_share(kind: &str) -> f64 {
    match kind {
        "flying" => 0.0,
        _ => 0.35,
    }
}
pub const MONSTER_EYE_RISE_HUMAN: f64 = 0.35;
pub const MONSTER_EYE_RISE_FLYING: f64 = 0.0;
pub const MONSTER_BODY_RISE: f64 = -0.05;

/// `monster_sprite_height(props)`: `float(props.get('sprite_height', 128.0))`,
/// 128 when that fails.
pub fn monster_sprite_height(props: &Map) -> f64 {
    get_f64_or(props, "sprite_height", 128.0)
}

/// `monster_eye_rise(props)`.
pub fn monster_eye_rise(props: &Map) -> f64 {
    eye_rise_share(monster_type(props)) * monster_sprite_height(props)
}

/// `monster_body_rise(props)`.
pub fn monster_body_rise(props: &Map) -> f64 {
    MONSTER_BODY_RISE * monster_sprite_height(props)
}

pub const MONSTER_PROJECTILE_SPEED: f64 = 512.0;
pub const MONSTER_PROJECTILE_MAX_DIST: f64 = 2048.0;
pub const MONSTER_PROJECTILE_SPRITE_SIZE: (f64, f64) = (40.0, 40.0);

pub const MONSTER_TERMINAL_VEL: f64 = -500.0;
pub const MONSTER_MIN_WIDTH: f64 = 200.0;
pub const MONSTER_WALL_MARGIN: f64 = 100.0;
pub const MONSTER_DEAD_FALL_SPEED: f64 = 300.0;

pub const MONSTER_STUCK_THRESHOLD: i64 = 30;
pub const MONSTER_DETOUR_RANGE: f64 = 1024.0;
pub const MONSTER_STUCK_PROGRESS: f64 = 0.25;
pub const MONSTER_SIDESTEP_AFTER: i64 = 5;
pub const MONSTER_SIDESTEP_TICKS: i64 = 20;
pub const MONSTER_STUCK_CLEAR: f64 = 32.0;

/// `MONSTER_SHOOT_SOUNDS` / `MONSTER_SHOOT_SOUND_DEFAULT`.
pub fn monster_shoot_sound(kind: &str) -> &'static str {
    match kind {
        "flying" => "shoot_flying.wav",
        _ => "shoot.wav",
    }
}

/// A flyer's bite, a player's as well (owner): paper being torn.
pub const BITE_SOUND: &str = "bite.wav";
pub const MONSTER_BITE_DISTANCE: f64 = 80.0;
/// How near its target's middle a flying monster `high` touches it, and bites.
/// Rust only (owner): it holds at [`MONSTER_STOP_DISTANCE`], where Python's 80
/// was out of its reach.
pub fn bite_reach(high: f64) -> f64 {
    (high * 0.5 + 16.0).max(96.0)
}
/// What the bite of anybody who flies does, monster or player, and how often
/// it comes while they touch somebody (owner; Python's does twice the
/// monster's damage, at the pace of its shots).
pub const BITE_DAMAGE: i64 = 15;
pub const BITE_INTERVAL: f64 = 1.0;
/// A shot of the pistol, or of a flyer's mouth where others have one: the
/// sixth kills whoever has 100 health (owner; Python's does 25).
pub const PISTOL_DAMAGE: i64 = 17;
/// The Damage of a monster whose weapons do as much as a player's.
pub const EVEN_DAMAGE: f64 = 25.0;

pub const ALERT_ICON_NONE: i64 = 0;
pub const ALERT_ICON_HEARD: i64 = 1;
pub const ALERT_ICON_SEEN: i64 = 2;
pub const ALERT_ICON_INVESTIGATING: i64 = 3;
pub const ALERT_ICON_LOST: i64 = 4;

pub const ALERT_SECONDS: f64 = 2.0;
pub const SEEN_ICON_SECONDS: f64 = 1.0;
pub const NOISE_HEARD_SECONDS: f64 = 2.0;
pub const INVESTIGATE_ARRIVE_DISTANCE: f64 = 64.0;
pub const INVESTIGATE_STUCK_SECONDS: f64 = 1.5;
pub const INVESTIGATE_PROGRESS: f64 = 1.0;
pub const INVESTIGATE_MAX_SECONDS: f64 = 20.0;
pub const LOOK_AROUND_TURNS: i64 = 4;
pub const LOOK_AROUND_TURN_SECONDS: f64 = 0.4;
pub const LOOK_AROUND_PAUSE_SECONDS: f64 = 0.6;
pub const INVESTIGATE_LOOK_RANGE: f64 = 2048.0;
pub const INVESTIGATE_LOOK_HALF_ANGLE: f64 = 50.0;
pub const HOME_ARRIVE_DISTANCE: f64 = 24.0;
pub const ALERT_ICON_SIZE: (f64, f64) = (36.0, 48.0);
pub const ALERT_ICON_GAP: f64 = 10.0;
pub const ALERT_ICON_BOB: f64 = 4.0;
pub const ALERT_ICON_BOB_HZ: f64 = 1.2;
pub const RETURN_STUCK_SECONDS: f64 = 6.0;

pub const AWARENESS_CALM: i64 = 0;
pub const AWARENESS_SUSPICIOUS: i64 = 1;
pub const AWARENESS_CERTAIN: i64 = 2;
pub const AWARENESS_NAMES: [&str; 3] = ["calm", "suspicious", "certain"];

pub const ALERTED_SECONDS: f64 = 30.0;
pub const ALERTED_HEARING_MULT: f64 = 1.5;
pub const ALERTED_ALERT_SECONDS: f64 = 1.0;

pub const BODY_LOOK_EXTRA_TURNS: i64 = 4;
pub const BODY_CAP_EXTRA_SECONDS: f64 = 10.0;
pub const BODY_CHECK_SECONDS: f64 = 0.25;
pub const DEATH_ALERT_SECONDS: f64 = 0.5;
pub const SHOT_NOTICE_RADIUS: f64 = 192.0;
pub const SOUND_RISE: f64 = 16.0;

pub const DOOR_REACH: f64 = 64.0;
pub const DOOR_WAIT_SECONDS: f64 = 6.0;
pub const DOOR_HOLD_SECONDS: f64 = 1.0;
pub const DOOR_TRAIL_MAX: usize = 8;
pub const DOOR_TRAIL_CLEAR: f64 = 32.0;
pub const DOOR_TRAIL_ARRIVE: f64 = 32.0;

/// `engine/physics/rules.py` `SV_GRAVITY`: `world_gravity()` with no Soma
/// is `-SV_GRAVITY`.
pub const DEFAULT_GRAVITY: f64 = -800.0;

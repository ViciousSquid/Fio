//! The game's physics rules (`engine/physics/rules.py`): numbers Soma, the
//! player, monsters and props share.

/// Quake 2's `sv_gravity`, units/s^2, pulling down.
pub const SV_GRAVITY: f64 = 800.0;
pub const STANDARD_MASS: f64 = 20.0;
pub const PLAYER_MASS: f64 = 85.0;
pub const MONSTER_MASS: f64 = PLAYER_MASS;
pub const FLYER_MASS: f64 = 45.0;
pub const HEAVY_MASS: f64 = 200.0;
pub const BOUNCE_MASS: f64 = STANDARD_MASS;
pub const MIN_MASS: f64 = 0.2;
pub const LEGACY_MASS_TO_KG: f64 = 20.0;
pub const CRUSH_DAMAGE: i64 = 100000;
pub const IMPACT_SAFE_MOMENTUM: f64 = 6000.0;
pub const IMPACT_DAMAGE_PER_MOMENTUM: f64 = 1.0 / 200.0;

/// `push_speed(speed, mass, pusher=PLAYER_MASS)`: momentum shared.
pub fn push_speed(speed: f64, mass: f64, pusher: f64) -> f64 {
    speed * pusher / (pusher + mass)
}

/// `impact_damage(mass, speed)`.
pub fn impact_damage(mass: f64, speed: f64) -> i64 {
    let momentum = mass * 0.0f64.max(speed);
    let over = momentum - IMPACT_SAFE_MOMENTUM;
    if !(over > 0.0) {
        return 0;
    }
    (over * IMPACT_DAMAGE_PER_MOMENTUM).ceil() as i64
}

/// `restitution(bounciness, mass)`.
pub fn restitution(bounciness: f64, mass: f64) -> f64 {
    // Python's max(0.0, nan) keeps 0.0 (nan > 0.0 is False).
    let b = py_min(1.0, py_max(0.0, bounciness));
    let weight = py_min(1.0, py_max(0.0, (HEAVY_MASS - mass) / (HEAVY_MASS - BOUNCE_MASS)));
    b * weight
}

/// `world_gravity(world)`: the session's gravity, or `-SV_GRAVITY`.
pub fn world_gravity(world: Option<f64>) -> f64 {
    match world {
        Some(g) => g,
        None => -SV_GRAVITY,
    }
}

/// The events Soma reports (`PHYSICS_EVENTS`), name and payload description.
pub const PHYSICS_EVENTS: [(&str, &str); 4] = [
    ("physics.rest", "entity: a body came to rest"),
    ("physics.landed", "entity, speed: a body came down onto the ground"),
    (
        "physics.contact",
        "entity, other (the entity it met, or None for the world), axis (0, 1 or 2), speed: a body ran into something",
    ),
    ("physics.toppled", "entity, axis, sign: a body that topples went over"),
];
pub const CROSSED_CELL_EVENT: &str = "physics.crossed_cell";

/// Python `max(a, b)`: `b` only when `b > a` (a NaN `b` loses).
#[inline]
pub(crate) fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// Python `min(a, b)`: `b` only when `b < a`.
#[inline]
pub(crate) fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/physics/test_quake2_movement.py::test_the_physics_world_holds_quake_2s_gravity
    #[test]
    fn gravity_is_quake_2s() {
        assert_eq!(SV_GRAVITY, 800.0);
        assert_eq!(world_gravity(None), -800.0);
        assert_eq!(world_gravity(Some(-123.0)), -123.0);
    }

    #[test]
    fn momentum_rules() {
        assert!((push_speed(105.0, 20.0, PLAYER_MASS) - 85.0).abs() < 1e-12);
        assert_eq!(impact_damage(20.0, 300.0), 0);
        // A 20 kg crate at 361 u/s: 7220 - 6000 = 1220 -> ceil(6.1) = 7.
        assert_eq!(impact_damage(20.0, 361.0), 7);
        assert_eq!(restitution(0.5, 20.0), 0.5);
        assert_eq!(restitution(0.5, 200.0), 0.0);
        assert_eq!(restitution(2.0, 110.0), 0.5);
        assert_eq!(restitution(f64::NAN, 10.0), 0.0);
    }
}

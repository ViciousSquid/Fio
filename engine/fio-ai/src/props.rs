//! Reading monster properties as the Python reads its property dicts, and
//! the few Python float operations whose results must match to the bit.

use fio_json::{Map, Value};

/// `bool(props.get(key, False))`.
#[inline]
pub fn truthy(props: &Map, key: &str) -> bool {
    props.get(key).is_some_and(Value::truthy)
}

/// `bool(props.get(key, default))`.
#[inline]
pub fn truthy_or(props: &Map, key: &str, default: bool) -> bool {
    props.get(key).map_or(default, Value::truthy)
}

/// Python's `float(v)` where it succeeds.
pub fn py_float(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Str(s) => {
            let t = s.trim();
            match t.to_ascii_lowercase().as_str() {
                "inf" | "+inf" | "infinity" | "+infinity" => Some(f64::INFINITY),
                "-inf" | "-infinity" => Some(f64::NEG_INFINITY),
                "nan" | "+nan" | "-nan" => Some(f64::NAN),
                _ => t
                    .replace('_', "")
                    .parse::<f64>()
                    .ok()
                    .filter(|_| !t.starts_with('_') && !t.ends_with('_')),
            }
        }
        Value::BigInt(s) => s.parse::<f64>().ok(),
        _ => None,
    }
}

/// `float(props.get(key, default))`, `default` where that fails.
pub fn get_f64_or(props: &Map, key: &str, default: f64) -> f64 {
    props.get(key).and_then(py_float).unwrap_or(default)
}

/// Python's `int(v)` where it succeeds (floats truncate toward zero).
pub fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        // Beyond 64 bits: as far as it goes (nothing here counts further).
        Value::BigInt(s) => Some(if s.starts_with('-') {
            i64::MIN
        } else {
            i64::MAX
        }),
        Value::Float(f) if f.is_finite() => Some(f.trunc() as i64),
        Value::Bool(b) => Some(*b as i64),
        Value::Str(s) => s.trim().replace('_', "").parse::<i64>().ok(),
        _ => None,
    }
}

/// `props.get(key, default)` as a string (`''` style defaults).
pub fn get_str<'a>(props: &'a Map, key: &str) -> &'a str {
    props.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `props.get('monster_type', 'human')`; a non-string type is no known type.
pub fn monster_type(props: &Map) -> &str {
    match props.get("monster_type") {
        None => "human",
        Some(Value::Str(s)) => s,
        Some(_) => "?",
    }
}

/// `props.get('team', '')` when it is a non-empty string (a team name).
pub fn team(props: &Map) -> Option<&str> {
    match props.get("team") {
        Some(Value::Str(s)) if !s.is_empty() => Some(s),
        _ => None,
    }
}

/// The team of the player's own side: its monsters are the player's allies
/// (Rust only; in Python it is a team like any other).
pub const TEAM_PLAYER: &str = "player";

/// Which side a monster is on. `T` is how a team is told apart: by name, or
/// by the table's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side<T> {
    /// No team: hostile to the player, and takes no side among monsters.
    None,
    Team(T),
    /// [`TEAM_PLAYER`].
    Player,
}

/// Somebody a monster may be hostile to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whom<T> {
    Player,
    Monster { side: Side<T>, non_hostile: bool },
}

/// The rule of who is whose enemy: whether a monster of side `me` goes for
/// `whom` of its own accord (one that hurts it, or that a `SetTarget` names,
/// it may fight all the same). A monster that is itself `non_hostile` goes
/// for nobody; the AI does not ask.
pub fn hostile<T: PartialEq>(me: Side<T>, whom: Whom<T>) -> bool {
    match (me, whom) {
        (me, Whom::Player) => me != Side::Player,
        (Side::None, _) => false,
        // An ally: whoever hunts the player, and all of an enemy team, as
        // between other teams (one that only runs, a flag in its hand, too).
        (Side::Player, Whom::Monster { side, non_hostile }) => match side {
            Side::Player => false,
            Side::None => !non_hostile,
            Side::Team(_) => true,
        },
        (me, Whom::Monster { side, .. }) => side != Side::None && side != me,
    }
}

/// The side of the monster with these properties.
pub fn side(props: &Map) -> Side<&str> {
    match team(props) {
        None => Side::None,
        Some(TEAM_PLAYER) => Side::Player,
        Some(name) => Side::Team(name),
    }
}

/// Whether the monster goes for the player.
pub fn hunts_player(props: &Map) -> bool {
    hostile(side(props), Whom::Player)
}

/// Python `==` between a stored value and a wanted one, for the flags the
/// AI republishes (`bool`/`int`/`float` compare numerically).
pub fn py_eq(have: Option<&Value>, want: &Value) -> bool {
    let Some(have) = have else { return false };
    let num = |v: &Value| match v {
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    };
    match (num(have), num(want)) {
        (Some(a), Some(b)) => a == b,
        _ => have == want,
    }
}

/// Python's float `a % b` (`float_rem`: the sign of the divisor).
pub fn py_mod(a: f64, b: f64) -> f64 {
    let mut m = a % b;
    if m != 0.0 {
        if (b < 0.0) != (m < 0.0) {
            m += b;
        }
    } else {
        m = 0.0f64.copysign(b);
    }
    m
}

/// `math.degrees(x)`: `x * (180 / pi)`.
#[inline]
pub fn degrees(x: f64) -> f64 {
    x * (180.0 / std::f64::consts::PI)
}

/// `math.radians(x)`: `x * (pi / 180)`.
#[inline]
pub fn radians(x: f64) -> f64 {
    x * (std::f64::consts::PI / 180.0)
}

/// Python's `math.floor(x)` as an integer.
#[inline]
pub fn floor_i(x: f64) -> i64 {
    x.floor() as i64
}

/// How much faster than usual a monster walks and flies: the console's
/// `speed` (Rust only), 1 unless it has been set.
pub const SPEED_SCALE: &str = "speed_scale";
/// The same for how fast it shoots: the console's `firing`.
pub const FIRE_SCALE: &str = "fire_scale";
/// It leaves a flyer's trail behind it as it goes: the console's `trail`.
pub const TRAIL: &str = "trail";
/// The picture shown above its head: the console's `above`.
pub const ABOVE: &str = "above";
/// The colour somebody gives off light in, `[r, g, b]` of 255 (the console's
/// `glow`).
pub const GLOW: &str = "glow";
/// The colour of what writhes round the edges of the screen of whoever sees
/// through its eyes, as [`GLOW`] has it (the console's `overlay`).
pub const OVERLAY: &str = "overlay";
/// The most `speed` multiplies by.
pub const MOST_SPEED: f64 = 8.0;
/// The least `firing` does.
pub const LEAST_FIRE: f64 = 0.05;

pub fn pace(p: &Map) -> f64 {
    p.get(SPEED_SCALE).map_or(1.0, pace_of)
}

/// [`pace`], of the value itself.
pub(crate) fn pace_of(v: &Value) -> f64 {
    let v = v.as_f64().filter(|v| v.is_finite());
    v.map_or(1.0, |v| v.clamp(0.0, MOST_SPEED))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn py_mod_follows_the_divisor() {
        assert_eq!(py_mod(-90.0, 360.0), 270.0);
        assert_eq!(py_mod(370.0, 360.0), 10.0);
        assert!(py_mod(-0.0, 360.0).is_sign_positive());
        // IEEE-754 rounds 360.0 - 1e-20 back to exactly 360.0,
        // matching Python's float modulo result for this input.
        assert_eq!(py_mod(-1e-20, 360.0), 360.0);
    }

    #[test]
    fn who_is_whose_enemy() {
        use Side::{None, Player, Team};
        let at = |side, non_hostile| Whom::Monster { side, non_hostile };
        for me in [None, Team(1), Team(2)] {
            assert!(hostile(me, Whom::Player));
        }
        assert!(!hostile(Side::<i32>::Player, Whom::Player));
        for (me, foes) in [
            (None, [false, false, false, false]),
            (Team(1), [false, false, true, true]),
            (Player, [true, true, true, false]),
        ] {
            let all = [None, Team(1), Team(2), Player];
            assert_eq!(all.map(|s| hostile(me, at(s, false))), foes, "{me:?}");
        }
        // A non-hostile one without a team is nobody's enemy; one of a team
        // is of its team still, to an ally as to other teams.
        for s in [None, Player] {
            assert!(!hostile(Player, at(s, true)));
        }
        assert!(hostile(Player, at(Team(1), true)));
        assert!(hostile(Team(2), at(Team(1), true)));
        assert!(!hostile(Team(2), at(None, true)));
    }

    #[test]
    fn python_conversions() {
        assert_eq!(py_int(&Value::Float(-49.9)), Some(-49));
        assert_eq!(py_int(&Value::Str(" 12 ".into())), Some(12));
        assert_eq!(py_int(&Value::Str("x".into())), None);
        assert_eq!(py_float(&Value::Str("1_0.5".into())), Some(10.5));
        assert!(py_eq(Some(&Value::Int(1)), &Value::Bool(true)));
        assert!(!py_eq(None, &Value::Bool(false)));
    }
}

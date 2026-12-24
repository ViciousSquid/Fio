//! `engine/gravity_volumes.py`'s readers of a gravity volume's settings:
//! the six directions and their aliases, `parse_direction`,
//! `direction_name` and the clamps of strength and blend time. Shared by
//! the 2D views' labels and the I/O host's gravity inputs.

use crate::py::py_float;
use fio_json::Value;

/// `MAX_STRENGTH`: the strongest multiple of world gravity.
pub const MAX_STRENGTH: f64 = 8.0;
/// `MAX_BLEND_TIME`: the longest blend, in seconds.
pub const MAX_BLEND_TIME: f64 = 30.0;

/// `gravity_volumes.DIRECTIONS`, in `DIRECTION_NAMES` order.
pub const DIRECTIONS: [(&str, [f64; 3]); 6] = [
    ("down", [0.0, -1.0, 0.0]),
    ("up", [0.0, 1.0, 0.0]),
    ("north", [0.0, 0.0, 1.0]),
    ("south", [0.0, 0.0, -1.0]),
    ("east", [1.0, 0.0, 0.0]),
    ("west", [-1.0, 0.0, 0.0]),
];

pub fn alias(word: &str) -> &str {
    match word {
        "floor" | "d" | "-y" => "down",
        "ceiling" | "u" | "+y" => "up",
        "n" | "+z" => "north",
        "s" | "-z" => "south",
        "e" | "+x" => "east",
        "w" | "-x" => "west",
        w => w,
    }
}

/// `gravity_volumes.parse_direction`: a direction name, alias or "x y z"
/// vector (turned to the world axis it lies closest to); None if none.
pub fn parse_direction(v: Option<&Value>) -> Option<[f64; 3]> {
    let parts: Vec<f64> = match v? {
        Value::Array(a) if a.len() == 3 => a.iter().map(py_float).collect::<Option<_>>()?,
        Value::Str(s) => {
            let word = s.trim().to_lowercase();
            if word.is_empty() {
                return None;
            }
            let word = alias(&word);
            if let Some((_, d)) = DIRECTIONS.iter().find(|(n, _)| *n == word) {
                return Some(*d);
            }
            let words: Vec<&str> = word.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()).collect();
            if words.len() != 3 {
                return None;
            }
            words.iter().map(|w| py_float(&Value::Str((*w).into()))).collect::<Option<_>>()?
        }
        // str() of anything else is one word that names no direction.
        _ => return None,
    };
    if !parts.iter().all(|c| c.is_finite()) {
        return None;
    }
    // max(range(3), key=abs): the first of equals.
    let mut i = 0;
    for k in 1..3 {
        if parts[k].abs() > parts[i].abs() {
            i = k;
        }
    }
    if parts[i].abs() < 1e-9 {
        return None;
    }
    let mut out = [0.0; 3];
    out[i] = if parts[i] > 0.0 { 1.0 } else { -1.0 };
    Some(out)
}


/// `direction_name(down)`: the name of a unit direction, "down" if none.
pub fn direction_name(down: [f64; 3]) -> &'static str {
    DIRECTIONS.iter().find(|(_, d)| *d == down).map_or("down", |(n, _)| n)
}

/// `_finite(value, default, lo, hi)`: `float(value)` clamped, `default`
/// when it is no finite number.
pub fn finite(v: Option<&Value>, default: f64, lo: f64, hi: f64) -> f64 {
    match v.and_then(py_float) {
        Some(f) if f.is_finite() => f.max(lo).min(hi),
        _ => default,
    }
}

/// `_flag(value, default)`: None (missing or null) is `default`; a string is false for "false", "0", "no",
/// "off" and "", anything else by its truth.
pub fn flag(v: Option<&Value>, default: bool) -> bool {
    match v {
        None | Some(Value::Null) => default,
        Some(Value::Str(s)) => !matches!(s.trim().to_lowercase().as_str(), "false" | "0" | "no" | "off" | ""),
        Some(v) => v.truthy(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_parse_flip_and_name() {
        let s = |t: &str| Value::Str(t.into());
        assert_eq!(parse_direction(Some(&s(" Ceiling "))), Some([0.0, 1.0, 0.0]));
        assert_eq!(parse_direction(Some(&s("0.2, -3 1"))), Some([0.0, -1.0, 0.0]));
        assert_eq!(parse_direction(Some(&s("sideways"))), None);
        assert_eq!(direction_name([0.0, 0.0, -1.0]), "south");
        assert_eq!(direction_name([0.5, 0.0, 0.0]), "down");
        assert_eq!(finite(Some(&s("12")), 1.0, 0.0, MAX_STRENGTH), 8.0);
        assert_eq!(finite(Some(&s("nan")), 1.0, 0.0, MAX_STRENGTH), 1.0);
        assert!(!flag(Some(&s(" Off ")), true));
        assert!(flag(None, true));
    }
}

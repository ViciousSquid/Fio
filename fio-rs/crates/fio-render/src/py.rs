//! The few Python semantics the table resolvers read authored values with:
//! `float(x)` with its fallbacks, truthiness, `str(x)`, `normalize_color`,
//! and `os.path` (posix) name splitting.

use fio_json::{Map, Value};

pub use fio_geometry::py::{py_float, py_str};

/// `float(value)`, or `default` where Python would raise.
pub fn float_or(v: Option<&Value>, default: f64) -> f64 {
    v.and_then(py_float).unwrap_or(default)
}

/// `_num(value, default)` (render_table): a finite float, else `default`.
pub fn finite_or(v: Option<&Value>, default: f64) -> f64 {
    match v.and_then(py_float) {
        Some(x) if x.is_finite() => x,
        _ => default,
    }
}

/// `bool(value)` of an optional value (absent is `False`).
pub fn truthy(v: Option<&Value>) -> bool {
    v.is_some_and(Value::truthy)
}

/// `bool(props.get(key, False))`.
pub fn flag(m: &Map, key: &str) -> bool {
    truthy(m.get(key))
}

/// The `_flag` / `_light_bool` / `_effect_bool` family: a string is on when
/// it is one of `on_words` (after strip/lower); anything else by truthiness.
pub fn word_flag(v: Option<&Value>, default: bool, on_words: &[&str]) -> bool {
    match v {
        None => default,
        Some(Value::Str(s)) => on_words.contains(&s.trim().to_lowercase().as_str()),
        Some(other) => other.truthy(),
    }
}

/// `('1', 'true', 'yes', 'on')`.
pub const ON_WORDS: [&str; 4] = ["1", "true", "yes", "on"];

/// `_bool_property(value, default)` (entity_table): a string is false only
/// when it is `false`, `0` or `no`; `None` is the default.
pub fn bool_property(v: Option<&Value>, default: bool) -> bool {
    match v {
        None | Some(Value::Null) => default,
        Some(Value::Str(s)) => !matches!(s.trim().to_lowercase().as_str(), "false" | "0" | "no"),
        Some(other) => other.truthy(),
    }
}

/// `constants._flag`: a string is off when `0`, `false`, `no`, `off` or empty.
pub fn constants_flag(v: Option<&Value>, default: bool) -> bool {
    match v {
        None => default,
        Some(Value::Str(s)) => !matches!(s.trim().to_lowercase().as_str(), "0" | "false" | "no" | "off" | ""),
        Some(other) => other.truthy(),
    }
}

/// Python `min(a, b)` (the first unless the second is smaller).
#[inline]
pub fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// Python `max(a, b)`.
#[inline]
pub fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// `max(lo, min(hi, x))`, Python order.
#[inline]
pub fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    py_max(lo, py_min(hi, x))
}

/// `constants.normalize_color(rgb, default)`: three 0..1 components (a
/// component above 1 is read as 0..255), or `default` for a missing or
/// malformed colour.
pub fn normalize_color(rgb: Option<&Value>, default: [f64; 3]) -> [f64; 3] {
    let Some(Value::Array(a)) = rgb else { return default };
    if a.len() < 3 {
        return default;
    }
    let mut out = [0.0; 3];
    for (o, v) in out.iter_mut().zip(a) {
        let c = fio_geometry::py::num(v).unwrap_or(0.0);
        *o = if c > 1.0 { c / 255.0 } else { c };
    }
    out
}

/// `os.path.basename` (posix).
pub fn basename(p: &str) -> &str {
    match p.rfind('/') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// `os.path.dirname` (posix).
pub fn dirname(p: &str) -> String {
    let i = p.rfind('/').map(|i| i + 1).unwrap_or(0);
    let head = &p[..i];
    if !head.is_empty() && !head.chars().all(|c| c == '/') {
        head.trim_end_matches('/').to_string()
    } else {
        head.to_string()
    }
}

/// `os.path.splitext` (posix): the extension starts at the last dot of the
/// last component, unless that component is all leading dots before it.
pub fn splitext(p: &str) -> (&str, &str) {
    let sep = p.rfind('/').map(|i| i + 1).unwrap_or(0);
    let Some(dot) = p.rfind('.') else { return (p, "") };
    if dot < sep {
        return (p, "");
    }
    // Skip leading dots of the file name.
    let name = &p[sep..];
    let leading = name.len() - name.trim_start_matches('.').len();
    if dot - sep < leading {
        return (p, "");
    }
    (&p[..dot], &p[dot..])
}

/// A number as NumPy reads it into a float array (numbers and booleans only).
pub fn num(v: &Value) -> Option<f64> {
    fio_geometry::py::num(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_path_posix() {
        assert_eq!(basename("sprites/monsters/human/idle.png"), "idle.png");
        assert_eq!(dirname("sprites/monsters/human/idle.png"), "sprites/monsters/human");
        assert_eq!(dirname("idle.png"), "");
        assert_eq!(dirname("/x"), "/");
        assert_eq!(dirname("a//b"), "a");
        assert_eq!(splitext("a/idle_3.png"), ("a/idle_3", ".png"));
        assert_eq!(splitext(".hidden"), (".hidden", ""));
        assert_eq!(splitext("a.b/c"), ("a.b/c", ""));
    }

    #[test]
    fn colours_and_flags() {
        let v = fio_json::parse("[255, 0.5, 2]").unwrap();
        assert_eq!(normalize_color(Some(&v), [0.8; 3]), [1.0, 0.5, 2.0 / 255.0]);
        assert_eq!(normalize_color(None, [0.8; 3]), [0.8; 3]);
        assert!(!bool_property(Some(&Value::Str(" No ".into())), true));
        assert!(bool_property(None, true));
        assert!(!constants_flag(Some(&Value::Str("off".into())), true));
        assert_eq!(py_min(f64::NAN, 10.0).is_nan(), true);
    }
}

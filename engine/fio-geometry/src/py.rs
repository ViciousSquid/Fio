//! Small pieces of Python semantics the geometry code leans on: `round(x, n)`,
//! `float(x)`, `int(x)`, `str(x)` / `repr(x)` of JSON values, and the
//! value <-> vector conversions brush records need.

use fio_json::{py_float_repr, Map, Value};
use fio_math::DVec3;

/// Python `round(x, ndigits)` for a float: the correctly rounded decimal
/// (ties to even on the exact binary value), read back as a float.
///
/// Rust's exact-precision float formatting rounds the exact binary value
/// half-to-even, which is what CPython's `_Py_dg_dtoa(mode 3)` does.
pub fn py_round(x: f64, ndigits: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let s = format!("{:.*}", ndigits, x);
    let r: f64 = s.parse().unwrap_or(x);
    // CPython keeps the sign of a zero result (round(-0.00001, 2) == -0.0).
    if r == 0.0 {
        return if x.is_sign_negative() { -0.0 } else { 0.0 };
    }
    r
}

/// A value usable as a hash/equality key component the way Python compares
/// floats in tuples: `-0.0 == 0.0`.
#[inline]
pub fn key_bits(x: f64) -> u64 {
    if x == 0.0 {
        0
    } else {
        x.to_bits()
    }
}

/// Python `float(s)` for a string: surrounding whitespace, a sign, digits
/// with single underscores between them, `inf`/`infinity`/`nan`.
pub fn py_float_str(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let body = t.trim_start_matches(['+', '-']);
    if t.len() - body.len() > 1 {
        return None;
    }
    let lower = body.to_ascii_lowercase();
    if lower == "inf" || lower == "infinity" || lower == "nan" {
        return t.parse::<f64>().ok();
    }
    // Underscores only between two digits.
    let bytes = t.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'_' {
            let ok = i > 0
                && i + 1 < bytes.len()
                && bytes[i - 1].is_ascii_digit()
                && bytes[i + 1].is_ascii_digit();
            if !ok {
                return None;
            }
        } else if !(b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E')) {
            return None;
        }
    }
    t.replace('_', "").parse::<f64>().ok()
}

/// Python `float(x)` for a JSON value (`bool` included); strings are parsed
/// as `float()` parses them. `None` where Python would raise.
pub fn py_float(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::BigInt(s) => s.parse::<f64>().ok(),
        Value::Str(s) => py_float_str(s),
        _ => None,
    }
}

/// A real number as NumPy's `asarray(..., dtype=float64)` reads one from a
/// JSON value (numbers and booleans).
#[inline]
pub fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::BigInt(s) => s.parse::<f64>().ok(),
        _ => None,
    }
}

/// Python `int(s)` for a string (base 10).
pub fn py_int_str(s: &str) -> Option<i64> {
    let t = s.trim();
    let (neg, body) = match t.as_bytes().first() {
        Some(b'+') => (false, &t[1..]),
        Some(b'-') => (true, &t[1..]),
        _ => (false, t),
    };
    if body.is_empty() {
        return None;
    }
    let bytes = body.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'_' {
            if i == 0 || i + 1 == bytes.len() || !bytes[i - 1].is_ascii_digit() || !bytes[i + 1].is_ascii_digit() {
                return None;
            }
        } else if !b.is_ascii_digit() {
            return None;
        }
    }
    let v: i64 = body.replace('_', "").parse().ok()?;
    Some(if neg { -v } else { v })
}

/// Python `int(x)` for a JSON value (floats truncate toward zero).
pub fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(*b as i64),
        Value::Int(i) => Some(*i),
        Value::Float(f) => {
            if f.is_finite() {
                Some(f.trunc() as i64)
            } else {
                None
            }
        }
        Value::Str(s) => py_int_str(s),
        _ => None,
    }
}

/// Python `str(x)` of a JSON value.
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        other => py_repr(other),
    }
}

/// Python `repr(x)` of a JSON value (close enough for messages: printable
/// ASCII and non-control characters pass through).
pub fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Int(i) => i.to_string(),
        Value::BigInt(s) => s.to_string(),
        Value::Float(f) => py_float_repr(*f),
        Value::Str(s) => repr_str(s),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(m) => {
            let parts: Vec<String> = m.iter().map(|(k, v)| format!("{}: {}", repr_str(k), py_repr(v))).collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if c.is_control() => {
                let cp = c as u32;
                if cp < 0x100 {
                    out.push_str(&format!("\\x{:02x}", cp));
                } else {
                    out.push('\\');
                    out.push('u');
                    out.push_str(&format!("{:04x}", cp));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `[x, y, z]` of real numbers as a vector.
pub fn vec3(v: &Value) -> Option<DVec3> {
    let a = v.as_array()?;
    if a.len() != 3 {
        return None;
    }
    Some(DVec3::new(num(&a[0])?, num(&a[1])?, num(&a[2])?))
}

/// The first two entries of a sequence as floats (Python `float(v[0]),
/// float(v[1])`; strings index to characters).
pub fn pair(v: &Value) -> Option<(f64, f64)> {
    match v {
        Value::Array(a) => {
            if a.len() < 2 {
                return None;
            }
            Some((py_float(&a[0])?, py_float(&a[1])?))
        }
        Value::Str(s) => {
            let mut chars = s.chars();
            let a = chars.next()?;
            let b = chars.next()?;
            Some((py_float_str(&a.to_string())?, py_float_str(&b.to_string())?))
        }
        _ => None,
    }
}

/// A vector as a JSON list of floats.
#[inline]
pub fn vval(v: DVec3) -> Value {
    Value::Array(vec![Value::Float(v.x), Value::Float(v.y), Value::Float(v.z)])
}

/// `[a, b]` as a JSON list of floats.
#[inline]
pub fn pval(a: f64, b: f64) -> Value {
    Value::Array(vec![Value::Float(a), Value::Float(b)])
}

/// Python `dict.get(key)` that treats an explicit `null` as missing.
#[inline]
pub fn get_some<'a>(m: &'a Map, key: &str) -> Option<&'a Value> {
    match m.get(key) {
        None | Some(Value::Null) => None,
        Some(v) => Some(v),
    }
}

/// `brush.get(key)` truthiness.
#[inline]
pub fn truthy(m: &Map, key: &str) -> bool {
    m.get(key).is_some_and(Value::truthy)
}

/// A brush's `pos` (Python `brush.get('pos') or (0, 0, 0)`; a malformed one
/// reads as the origin).
pub fn pos_of(m: &Map) -> DVec3 {
    m.get("pos").filter(|v| v.truthy()).and_then(vec3).unwrap_or(DVec3::ZERO)
}

/// A brush's `size` (Python `brush.get('size') or (64, 64, 64)`).
pub fn size_of(m: &Map) -> DVec3 {
    m.get("size").filter(|v| v.truthy()).and_then(vec3).unwrap_or(DVec3::splat(64.0))
}

/// Python `list(x)` of a JSON value, for a shallow list copy (a string
/// becomes its characters).
pub fn list_copy(v: &Value) -> Value {
    match v {
        Value::Str(s) => Value::Array(s.chars().map(|c| Value::Str(c.to_string())).collect()),
        Value::Object(m) => Value::Array(m.keys().map(|k| Value::Str(k.to_string())).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_matches_python() {
        assert_eq!(py_round(0.125, 2), 0.12);
        assert_eq!(py_round(0.375, 2), 0.38);
        assert_eq!(py_round(2.5, 0), 2.0);
        assert_eq!(py_round(1.23456789, 4), 1.2346);
        assert_eq!(py_round(-1e-9, 4).to_bits(), (-0.0f64).to_bits());
        assert_eq!(py_round(1e300, 6), 1e300);
    }

    #[test]
    fn float_and_int_parsing() {
        assert_eq!(py_float_str(" 1_0.5 "), Some(10.5));
        assert_eq!(py_float_str("1__0"), None);
        assert_eq!(py_float_str("-inf"), Some(f64::NEG_INFINITY));
        assert_eq!(py_float_str("abc"), None);
        assert_eq!(py_int_str(" -4_2 "), Some(-42));
        assert_eq!(py_int(&Value::Float(-3.9)), Some(-3));
        assert_eq!(pair(&Value::Str("12".into())), Some((1.0, 2.0)));
    }

    #[test]
    fn repr_of_values() {
        assert_eq!(py_repr(&Value::Str("a'b".into())), "\"a'b\"");
        assert_eq!(py_repr(&Value::Str("ab".into())), "'ab'");
        assert_eq!(py_repr(&Value::Null), "None");
        assert_eq!(py_repr(&Value::Float(1.0)), "1.0");
    }
}

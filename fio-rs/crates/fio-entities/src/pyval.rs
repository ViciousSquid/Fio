//! Python built-ins applied to JSON values: `str()`, `repr()`, `==`,
//! `float()`, `int()` and `round()`, as the entity constructors use them.
//!
//! Only the behaviour reachable from JSON-loaded values is modelled (None,
//! bool, int, float, str, list, dict).

use fio_json::{py_float_repr, Value};

/// A backslash, for building escape sequences without writing them literally.
pub(crate) const BS: char = '\\';

/// Python `str(value)`.
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        _ => py_repr(v),
    }
}

/// Python `repr(value)`.
pub fn py_repr(v: &Value) -> String {
    let mut out = String::new();
    write_repr(v, &mut out);
    out
}

fn write_repr(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("None"),
        Value::Bool(true) => out.push_str("True"),
        Value::Bool(false) => out.push_str("False"),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::BigInt(s) => out.push_str(s),
        Value::Float(f) => out.push_str(&py_float_repr(*f)),
        Value::Str(s) => out.push_str(&py_str_repr(s)),
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_repr(x, out);
            }
            out.push(']');
        }
        Value::Object(m) => {
            out.push('{');
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&py_str_repr(k));
                out.push_str(": ");
                write_repr(x, out);
            }
            out.push('}');
        }
    }
}

/// Whether CPython's `str.isprintable()` holds for `c`.
///
/// Approximation: Rust has no Unicode general-category tables, so this treats
/// as non-printable the control characters plus the separator (Zs/Zl/Zp,
/// except the ASCII space) and format (Cf) code points that CPython escapes in
/// practice. Unassigned code points are treated as printable.
pub(crate) fn is_py_printable(c: char) -> bool {
    let u = c as u32;
    if c.is_control() {
        return false;
    }
    if u == 0x20 {
        return true;
    }
    !matches!(u,
        0xA0 | 0xAD | 0x600..=0x605 | 0x61C | 0x6DD | 0x70F | 0x890..=0x891 | 0x8E2
        | 0x1680 | 0x180E | 0x2000..=0x200F | 0x2028..=0x202F | 0x205F..=0x2064
        | 0x2066..=0x206F | 0x3000 | 0xD800..=0xDFFF | 0xFEFF | 0xFFF9..=0xFFFB
        | 0x110BD | 0x110CD | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A
        | 0xE0001 | 0xE0020..=0xE007F | 0xE000..=0xF8FF | 0xF0000..=0x10FFFF)
}

/// Python `repr(str)`.
pub fn py_str_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            _ if c == quote || c == BS => {
                out.push(BS);
                out.push(c);
            }
            '\t' => {
                out.push(BS);
                out.push('t');
            }
            '\n' => {
                out.push(BS);
                out.push('n');
            }
            '\r' => {
                out.push(BS);
                out.push('r');
            }
            _ if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("{BS}x{:02x}", c as u32));
            }
            _ if (c as u32) < 0x7f => out.push(c),
            _ if is_py_printable(c) => out.push(c),
            _ => {
                let u = c as u32;
                if u <= 0xff {
                    out.push_str(&format!("{BS}x{:02x}", u));
                } else if u <= 0xffff {
                    out.push_str(&format!("{BS}{}{:04x}", 'u', u));
                } else {
                    out.push_str(&format!("{BS}U{:08x}", u));
                }
            }
        }
    }
    out.push(quote);
    out
}

/// Python `==` between two JSON-loaded values (`1 == 1.0 == True`).
pub fn py_eq(a: &Value, b: &Value) -> bool {
    use Value::*;
    match (a, b) {
        (Null, Null) => true,
        (Str(x), Str(y)) => x == y,
        (Array(x), Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q)),
        (Object(x), Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w)))
        }
        _ => match (num_of(a), num_of(b)) {
            (Some(x), Some(y)) => num_eq(&x, &y),
            _ => false,
        },
    }
}

/// A Python real number, as `==` compares them.
#[derive(Clone, Debug)]
pub(crate) enum Num {
    Int(i128),
    Big(String),
    Float(f64),
}

pub(crate) fn num_of(v: &Value) -> Option<Num> {
    match v {
        Value::Bool(b) => Some(Num::Int(*b as i128)),
        Value::Int(i) => Some(Num::Int(*i as i128)),
        Value::BigInt(s) => Some(Num::Big(s.to_string())),
        Value::Float(f) => Some(Num::Float(*f)),
        _ => None,
    }
}

pub(crate) fn num_eq(a: &Num, b: &Num) -> bool {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => x == y,
        (Num::Big(x), Num::Big(y)) => norm_dec(x) == norm_dec(y),
        (Num::Int(_), Num::Big(_)) | (Num::Big(_), Num::Int(_)) => false,
        (Num::Float(x), Num::Float(y)) => x == y,
        (Num::Int(i), Num::Float(f)) | (Num::Float(f), Num::Int(i)) => int_eq_float(*i, *f),
        (Num::Big(s), Num::Float(f)) | (Num::Float(f), Num::Big(s)) => {
            f.is_finite() && f.fract() == 0.0 && s.parse::<f64>().ok() == Some(*f)
                && float_to_dec(*f) == norm_dec(s)
        }
    }
}

fn int_eq_float(i: i128, f: f64) -> bool {
    if !f.is_finite() || f.fract() != 0.0 || f.abs() >= 1.7e38 {
        return false;
    }
    (f as i128) == i
}

/// A decimal integer string without `+` or leading zeros (`-0` is `0`).
pub(crate) fn norm_dec(s: &str) -> String {
    let (neg, mag) = match s.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let mag = mag.trim_start_matches('0');
    if mag.is_empty() {
        "0".into()
    } else if neg {
        format!("-{mag}")
    } else {
        mag.to_string()
    }
}

/// The exact decimal digits of an integral `f64`.
fn float_to_dec(f: f64) -> String {
    let s = format!("{:.0}", f);
    norm_dec(&s)
}

/// Python `float(value)` for a JSON value; `None` where Python raises.
pub fn py_float(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Int(i) => Some(*i as f64),
        Value::BigInt(s) => s.parse::<f64>().ok().filter(|f| f.is_finite()),
        Value::Float(f) => Some(*f),
        Value::Str(s) => py_float_from_str(s),
        _ => None,
    }
}

/// Python `float(str)`: surrounding whitespace, a sign, underscores between
/// digits, `inf`/`infinity`/`nan` in any case. ASCII digits only.
pub fn py_float_from_str(s: &str) -> Option<f64> {
    let t = s.trim();
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let lower = body.to_ascii_lowercase();
    let special = match lower.as_str() {
        "inf" | "infinity" => Some(f64::INFINITY),
        "nan" => Some(f64::NAN),
        _ => None,
    };
    if let Some(x) = special {
        return Some(if neg { -x } else { x });
    }
    let cleaned = strip_digit_underscores(body)?;
    // digits? ('.' digits?)? (e [+-]? digits)?  with a digit in the mantissa
    let b = cleaned.as_bytes();
    let mut i = 0;
    let mut mant_digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        mant_digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            mant_digits += 1;
        }
    }
    if mant_digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    let x: f64 = cleaned.parse().ok()?;
    Some(if neg { -x } else { x })
}

/// Remove underscores that sit between two ASCII digits; `None` for any other
/// underscore (Python's PEP 515 rule for `int()`/`float()`).
pub(crate) fn strip_digit_underscores(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in b.iter().enumerate() {
        if c == b'_' {
            let ok = i > 0 && b[i - 1].is_ascii_digit() && i + 1 < b.len() && b[i + 1].is_ascii_digit();
            if !ok {
                return None;
            }
        } else {
            out.push(c as char);
        }
    }
    Some(out)
}

/// `int(value) & 0xFFFFFFFF` (the integer modulo 2**32) for a JSON value;
/// `None` where `int()` raises. `int(inf)` raises OverflowError in Python,
/// which is reported as `None` here.
pub fn py_int_mod32(v: &Value) -> Option<u32> {
    const M: i128 = 1 << 32;
    match v {
        Value::Bool(b) => Some(*b as u32),
        Value::Int(i) => Some((*i as i128).rem_euclid(M) as u32),
        Value::BigInt(s) => dec_mod32(s),
        Value::Float(f) => {
            if !f.is_finite() {
                return None;
            }
            let t = f.trunc();
            if t.abs() < 1.0e38 {
                Some((t as i128).rem_euclid(M) as u32)
            } else {
                Some(0) // a multiple of 2**32
            }
        }
        Value::Str(s) => {
            let t = s.trim();
            let (neg, body) = match t.as_bytes().first() {
                Some(b'-') => (true, &t[1..]),
                Some(b'+') => (false, &t[1..]),
                _ => (false, t),
            };
            let digits = strip_digit_underscores(body)?;
            if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            dec_mod32(&if neg { format!("-{digits}") } else { digits })
        }
        _ => None,
    }
}

fn dec_mod32(s: &str) -> Option<u32> {
    let (neg, mag) = match s.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, s),
    };
    let mut r: u64 = 0;
    for c in mag.bytes() {
        if !c.is_ascii_digit() {
            return None;
        }
        r = (r * 10 + (c - b'0') as u64) % (1u64 << 32);
    }
    if neg && r != 0 {
        r = (1u64 << 32) - r;
    }
    Some(r as u32)
}

/// Python `min(a, b)` on floats: the first unless the second is smaller.
pub(crate) fn py_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// Python `max(a, b)` on floats: the first unless the second is larger.
pub(crate) fn py_max(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

/// Python `str.strip()` (Unicode whitespace).
pub(crate) fn py_strip(s: &str) -> &str {
    s.trim()
}

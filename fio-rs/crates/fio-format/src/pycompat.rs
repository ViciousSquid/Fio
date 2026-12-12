//! Small pieces of Python built-in behaviour the formats depend on:
//! `repr()` / `str()` of JSON values (error messages quote them), and the
//! `int()` / `float()` conversions the loaders apply to loosely typed fields.

use fio_json::{py_float_repr, Value};

/// A Python exception class, for the handful of places where the Python code
/// lets something other than `ValueError` escape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PyExc {
    ValueError,
    TypeError,
    OverflowError,
}

/// `repr(float)` (`nan`, `inf`, `-inf` for the non-finite ones).
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        "nan".into()
    } else if x.is_infinite() {
        if x > 0.0 { "inf".into() } else { "-inf".into() }
    } else {
        py_float_repr(x)
    }
}

/// Whether Python's `str.isprintable()` would call `c` printable.
///
/// Python consults the full Unicode database; this covers the categories that
/// actually occur (controls, format characters, separators other than the
/// ASCII space, surrogates, private use and noncharacters). Unassigned code
/// points are treated as printable — a documented approximation.
fn is_printable(c: char) -> bool {
    let u = c as u32;
    if u < 0x20 || (0x7f..=0xa0).contains(&u) || u == 0xad {
        return false;
    }
    let unprintable = matches!(u,
        0x0600..=0x0605 | 0x061c | 0x06dd | 0x070f | 0x0890..=0x0891 | 0x08e2 | 0x1680
        | 0x180e | 0x2000..=0x200f | 0x2028..=0x202f | 0x205f..=0x2064 | 0x2066..=0x206f
        | 0x3000 | 0xd800..=0xf8ff | 0xfdd0..=0xfdef | 0xfeff | 0xfff9..=0xfffb | 0x110bd
        | 0x110cd | 0x13430..=0x1343f | 0x1bca0..=0x1bca3 | 0x1d173..=0x1d17a | 0xe0001
        | 0xe0020..=0xe007f | 0xf0000..=0x10ffff);
    !unprintable && (u & 0xfffe) != 0xfffe
}

/// `repr(str)`.
pub fn str_repr(s: &str) -> String {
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
            c if is_printable(c) => out.push(c),
            c => {
                let u = c as u32;
                if u <= 0xff {
                    out.push_str(&format!("\\x{u:02x}"));
                } else if u <= 0xffff {
                    out.push('\\');
                    out.push_str(&format!("u{u:04x}"));
                } else {
                    out.push('\\');
                    out.push_str(&format!("U{u:08x}"));
                }
            }
        }
    }
    out.push(quote);
    out
}

/// `repr(value)` for a JSON value as Python holds it.
pub fn repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Int(i) => i.to_string(),
        Value::BigInt(s) => s.to_string(),
        Value::Float(f) => float_repr(*f),
        Value::Str(s) => str_repr(s),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(m) => {
            let parts: Vec<String> =
                m.iter().map(|(k, v)| format!("{}: {}", str_repr(k), repr(v))).collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// `str(value)`: like `repr` except a string is itself.
pub fn str_of(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        other => repr(other),
    }
}

/// An integer as Python's `int()` would produce it, clamped to `i128`.
/// Clamping keeps every comparison against Fio's small constants exact.
pub type PyInt = i128;

/// Python's `str.isspace()` for one character (Rust's `is_whitespace` plus
/// the four ASCII information separators).
pub fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `str.strip()`.
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

fn parse_int_text(s: &str) -> Option<PyInt> {
    // int(str): surrounding whitespace, a sign, decimal digits with single
    // underscores between them.
    let t = py_strip(s);
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    if body.is_empty() || body.starts_with('_') || body.ends_with('_') || body.contains("__") {
        return None;
    }
    let mut acc: i128 = 0;
    let mut saturated = false;
    for c in body.chars() {
        if c == '_' {
            continue;
        }
        let d = c.to_digit(10)? as i128;
        if !saturated {
            match acc.checked_mul(10).and_then(|x| x.checked_add(d)) {
                Some(x) => acc = x,
                None => saturated = true,
            }
        }
    }
    let mag = if saturated { i128::MAX } else { acc };
    Some(if neg { -mag } else { mag })
}

fn bigint_value(s: &str) -> PyInt {
    parse_int_text(s).unwrap_or(0)
}

/// Python's `int(x)` on a JSON value.
///
/// Errors are the exception Python raises: `TypeError` for `None`, lists and
/// dicts; `ValueError` for a non-numeric string or NaN; `OverflowError` for an
/// infinite float.
pub fn py_int(v: &Value) -> Result<PyInt, PyExc> {
    match v {
        Value::Bool(b) => Ok(*b as PyInt),
        Value::Int(i) => Ok(*i as PyInt),
        Value::BigInt(s) => Ok(bigint_value(s)),
        Value::Float(f) => {
            if f.is_nan() {
                Err(PyExc::ValueError)
            } else if f.is_infinite() {
                Err(PyExc::OverflowError)
            } else {
                let t = f.trunc();
                Ok(if t >= 1.7e38 { i128::MAX } else if t <= -1.7e38 { -i128::MAX } else { t as i128 })
            }
        }
        Value::Str(s) => parse_int_text(s).ok_or(PyExc::ValueError),
        Value::Null | Value::Array(_) | Value::Object(_) => Err(PyExc::TypeError),
    }
}

/// The whitespace `float()` skips around a number. CPython maps non-ASCII
/// whitespace to a space and then strips only ASCII `Py_ISSPACE`, so unlike
/// `str.strip()` the information separators U+001C..U+001F are *not* skipped
/// (`float(chr(0x1c) + '5')` raises).
fn float_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r') || ((c as u32) >= 127 && c.is_whitespace())
}

/// Python's `float(str)`: whitespace, `_` between digits, `inf`/`nan`.
/// (Non-ASCII decimal digits, which CPython also accepts, are not read.)
pub fn parse_float_text(s: &str) -> Option<f64> {
    let t = s.trim_matches(float_space);
    if t.is_empty() {
        return None;
    }
    // Underscores are only allowed between two digits.
    let b = t.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if c == b'_' {
            let ok = i > 0
                && i + 1 < b.len()
                && b[i - 1].is_ascii_digit()
                && b[i + 1].is_ascii_digit();
            if !ok {
                return None;
            }
        }
    }
    let cleaned: String = t.chars().filter(|&c| c != '_').collect();
    let lower = cleaned.to_ascii_lowercase();
    let body = lower.trim_start_matches(['+', '-']);
    if lower.len() - body.len() > 1 {
        return None;
    }
    if matches!(body, "inf" | "infinity" | "nan") {
        return cleaned.parse::<f64>().ok();
    }
    // Rust accepts exactly the decimal forms Python does once the special
    // words are handled (digits, '.', exponent).
    if !body.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'+' | b'-')) {
        return None;
    }
    cleaned.parse::<f64>().ok()
}

/// Python's `float(x)` on a JSON value. `OverflowError` for an integer too
/// large for a float.
pub fn py_float(v: &Value) -> Result<f64, PyExc> {
    match v {
        Value::Bool(b) => Ok(*b as i32 as f64),
        Value::Int(i) => Ok(*i as f64),
        Value::BigInt(s) => {
            let f: f64 = s.parse().map_err(|_| PyExc::ValueError)?;
            if f.is_finite() { Ok(f) } else { Err(PyExc::OverflowError) }
        }
        Value::Float(f) => Ok(*f),
        Value::Str(s) => parse_float_text(s).ok_or(PyExc::ValueError),
        _ => Err(PyExc::TypeError),
    }
}

/// `str.lower()` (full Unicode lowering, as Python does).
pub fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// `posixpath.normpath`.
pub fn normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let initial = if path.starts_with("//") && !path.starts_with("///") {
        2
    } else if path.starts_with('/') {
        1
    } else {
        0
    };
    let mut parts: Vec<&str> = Vec::new();
    for comp in path.split('/') {
        if comp.is_empty() || comp == "." {
            continue;
        }
        if comp != ".." || (initial == 0 && parts.is_empty()) || parts.last() == Some(&"..") {
            parts.push(comp);
        } else if !parts.is_empty() {
            parts.pop();
        }
    }
    let mut out = "/".repeat(initial);
    out.push_str(&parts.join("/"));
    if out.is_empty() { ".".into() } else { out }
}

/// `posixpath.dirname`.
pub fn dirname(path: &str) -> String {
    let i = path.rfind('/').map(|i| i + 1).unwrap_or(0);
    let head = &path[..i];
    if !head.is_empty() && head.chars().any(|c| c != '/') {
        head.trim_end_matches('/').to_string()
    } else {
        head.to_string()
    }
}

/// `posixpath.join(a, b)` for two components.
pub fn join(a: &str, b: &str) -> String {
    if b.starts_with('/') || a.is_empty() {
        b.to_string()
    } else if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

/// `os.path.splitext` (posix): `(root, ext)`.
pub fn splitext(path: &str) -> (&str, &str) {
    let sep = path.rfind('/').map(|i| i + 1).unwrap_or(0);
    let name = &path[sep..];
    match name.rfind('.') {
        Some(dot) if name[..dot].chars().any(|c| c != '.') => path.split_at(sep + dot),
        _ => (path, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reprs() {
        assert_eq!(str_repr("abc"), "'abc'");
        assert_eq!(str_repr("it's"), "\"it's\"");
        assert_eq!(str_repr("a'\""), "'a\\'\"'");
        assert_eq!(str_repr("a\nb\\"), "'a\\nb\\\\'");
        assert_eq!(str_repr("\u{1}"), "'\\x01'");
        assert_eq!(str_repr("\u{e9}"), "'\u{e9}'");
        assert_eq!(str_repr("\u{a0}"), "'\\xa0'");
        let v = fio_json::parse(r#"{"a": [1, 2.0, null, true, "x"]}"#).unwrap();
        assert_eq!(repr(&v), "{'a': [1, 2.0, None, True, 'x']}");
        assert_eq!(float_repr(f64::NAN), "nan");
        assert_eq!(float_repr(f64::NEG_INFINITY), "-inf");
    }

    #[test]
    fn int_and_float() {
        assert_eq!(py_int(&Value::Str(" 5 ".into())), Ok(5));
        assert_eq!(py_int(&Value::Str("1_0".into())), Ok(10));
        assert_eq!(py_int(&Value::Str("5.0".into())), Err(PyExc::ValueError));
        assert_eq!(py_int(&Value::Float(4.9)), Ok(4));
        assert_eq!(py_int(&Value::Float(-4.9)), Ok(-4));
        assert_eq!(py_int(&Value::Float(f64::NAN)), Err(PyExc::ValueError));
        assert_eq!(py_int(&Value::Float(f64::INFINITY)), Err(PyExc::OverflowError));
        assert_eq!(py_int(&Value::Null), Err(PyExc::TypeError));
        assert_eq!(py_float(&Value::Str("1.5".into())), Ok(1.5));
        assert_eq!(py_float(&Value::Str(" -Infinity ".into())), Ok(f64::NEG_INFINITY));
        assert!(py_float(&Value::Str("heavy".into())).is_err());
        assert!(py_float(&Value::Str("1__0".into())).is_err());
        assert_eq!(py_float(&Value::Str("1_0.5".into())), Ok(10.5));
        // float() strips Unicode whitespace but not U+001C..U+001F.
        assert_eq!(py_float(&Value::Str("\u{a0}2.5\u{3000}".into())), Ok(2.5));
        assert_eq!(py_float(&Value::Str(" \t2.5\r\n".into())), Ok(2.5));
        assert!(py_float(&Value::Str("\u{1c}2.5".into())).is_err());
        assert!(py_float(&Value::Str("2.5\u{1f}".into())).is_err());
    }

    #[test]
    fn paths() {
        assert_eq!(normpath("cutscenes/./intro.json"), "cutscenes/intro.json");
        assert_eq!(normpath("maps/../plugins/x"), "plugins/x");
        assert_eq!(normpath("../a"), "../a");
        assert_eq!(normpath("a/.."), ".");
        assert_eq!(normpath("/../a"), "/a");
        assert_eq!(normpath(""), ".");
        assert_eq!(dirname("maps/sub/a.json"), "maps/sub");
        assert_eq!(dirname("a.json"), "");
        assert_eq!(join("", "x.json"), "x.json");
        assert_eq!(join("maps", "x.json"), "maps/x.json");
        assert_eq!(splitext("maps/a.json"), ("maps/a", ".json"));
        assert_eq!(splitext("maps/.hidden"), ("maps/.hidden", ""));
        assert_eq!(splitext("maps.d/a"), ("maps.d/a", ""));
    }
}

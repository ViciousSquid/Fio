//! The handful of CPython string and number primitives the logic code leans
//! on, reproduced exactly: `str.strip()`, `str.lower()`, the `\d` class of a
//! `re` str pattern, `int(str)` and `float(str)`, and `str()`/`repr()` of the
//! values a JSON document can hold.
//!
//! These matter because `editor/state_values.py` mixes two parsers: its own
//! regular expressions (`\d` is *any* Unicode decimal digit, underscores are
//! not allowed) and the builtins `int()`/`float()` (which also accept Unicode
//! digits, and *do* accept single underscores between digits, plus `nan` and
//! `inf` for `float`). Which one a code path uses decides what it accepts.

use fio_json::{py_float_repr, Value};

/// The zero of every run of Unicode `Nd` (decimal digit) characters, as of
/// Unicode 15.0 (CPython 3.12/3.13). Each run is ten consecutive code points.
const ND_ZEROS: &[u32] = &[
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66,
    0x0CE6, 0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946,
    0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0,
    0xA9F0, 0xAA50, 0xABF0, 0xFF10, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0,
    0x112F0, 0x11450, 0x114D0, 0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50,
    0x11DA0, 0x11F50, 0x16A60, 0x16AC0, 0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6,
    0x1E140, 0x1E2F0, 0x1E4F0, 0x1E950, 0x1FBF0,
];

/// The decimal value of `c` if it is a Unicode decimal digit (what `\d`
/// matches in a `str` pattern, and what `int()`/`float()` accept as a digit).
pub fn decimal_value(c: char) -> Option<u32> {
    let cp = c as u32;
    if cp < 0x80 {
        return if c.is_ascii_digit() { Some(cp - 0x30) } else { None };
    }
    // Binary search for the run whose zero is <= cp.
    let i = match ND_ZEROS.binary_search(&cp) {
        Ok(i) => i,
        Err(0) => return None,
        Err(i) => i - 1,
    };
    let off = cp - ND_ZEROS[i];
    if off < 10 {
        Some(off)
    } else {
        None
    }
}

/// `\d` in a Python 3 `str` regular expression.
#[inline]
pub fn is_py_digit(c: char) -> bool {
    decimal_value(c).is_some()
}

/// `str.isspace()` for one character.
///
/// Python counts the characters with bidirectional class WS, B or S, or
/// general category Zs. That is Rust's `White_Space` set plus the four
/// information separators U+001C..U+001F.
#[inline]
pub fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.strip()` with no argument.
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

/// `str.lstrip(chars)`.
pub fn py_lstrip_chars<'a>(s: &'a str, chars: &str) -> &'a str {
    s.trim_start_matches(|c| chars.contains(c))
}

/// `str.lower()`.
pub fn py_lower(s: &str) -> String {
    s.to_lowercase()
}

/// `len(s)` (code points).
#[inline]
pub fn py_len(s: &str) -> usize {
    s.chars().count()
}

/// `_PyUnicode_TransformDecimalAndSpaceToASCII`: what `int()` and `float()`
/// see. ASCII below 127 is kept, other whitespace becomes a space, a decimal
/// digit becomes its ASCII digit, and anything else ends the string with `?`
/// (which no number grammar accepts).
fn transform_to_ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if (c as u32) < 127 {
            out.push(c);
        } else if py_isspace(c) {
            out.push(' ');
        } else if let Some(d) = decimal_value(c) {
            out.push(char::from(b'0' + d as u8));
        } else {
            out.push('?');
            break;
        }
    }
    out
}

/// `Py_ISSPACE`: the ASCII whitespace the number parsers skip.
#[inline]
fn ascii_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

/// `_Py_string_to_number_with_underscores`: underscores only between digits.
fn remove_underscores(s: &str) -> Option<String> {
    if !s.contains('_') {
        return Some(s.to_string());
    }
    let mut out = String::with_capacity(s.len());
    let mut prev = '\0';
    for c in s.chars() {
        if c == '_' {
            if !prev.is_ascii_digit() {
                return None;
            }
        } else {
            out.push(c);
            if prev == '_' && !c.is_ascii_digit() {
                return None;
            }
        }
        prev = c;
    }
    if prev == '_' {
        return None;
    }
    Some(out)
}

/// An integer as Python's `int(str)` reads it, kept exactly when it fits
/// in `i128` and otherwise reduced to its sign (every caller only needs to
/// know such a number is out of the 64-bit range).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PyInt {
    Small(i128),
    /// Beyond `i128`; `true` when negative.
    Huge(bool),
}

/// Accumulate ASCII digits into an `i128`, saturating to `Huge`.
fn digits_to_int(neg: bool, digits: &str) -> PyInt {
    let mut acc: i128 = 0;
    for b in digits.bytes() {
        let d = (b - b'0') as i128;
        match acc.checked_mul(10).and_then(|v| v.checked_add(d)) {
            Some(v) => acc = v,
            None => return PyInt::Huge(neg),
        }
    }
    PyInt::Small(if neg { -acc } else { acc })
}

/// Python's `int(text)` (base 10) on a `str`: `None` where it raises
/// `ValueError`. Surrounding whitespace is allowed, a single sign, digits
/// (any Unicode decimal digits), single underscores between digits.
pub fn py_int_parse(text: &str) -> Option<PyInt> {
    let ascii = transform_to_ascii(text);
    let s = ascii.trim_matches(ascii_space);
    let (neg, body) = match s.as_bytes().first() {
        Some(b'+') => (false, &s[1..]),
        Some(b'-') => (true, &s[1..]),
        _ => (false, s),
    };
    if body.is_empty() || !body.as_bytes()[0].is_ascii_digit() {
        return None;
    }
    let mut digits = String::with_capacity(body.len());
    let mut prev_underscore = false;
    for c in body.chars() {
        if c == '_' {
            if prev_underscore {
                return None;
            }
            prev_underscore = true;
        } else if c.is_ascii_digit() {
            digits.push(c);
            prev_underscore = false;
        } else {
            return None;
        }
    }
    if prev_underscore {
        return None;
    }
    Some(digits_to_int(neg, &digits))
}

/// Parse a decimal float literal exactly as `_Py_dg_strtod` accepts it:
/// `[sign] (digits [. [digits]] | . digits) [(e|E) [sign] digits]`, or one
/// of `inf`, `infinity`, `nan` (any case, optional sign).
fn strtod_full(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let rest = &s[i..];
    let lower = rest.to_ascii_lowercase();
    if lower == "inf" || lower == "infinity" {
        return Some(if neg { f64::NEG_INFINITY } else { f64::INFINITY });
    }
    if lower == "nan" {
        // CPython returns a NaN carrying the sign; the sign of a NaN is not
        // observable through anything the logic code does.
        return Some(if neg { -f64::NAN } else { f64::NAN });
    }
    let mut int_digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        int_digits += 1;
    }
    let mut frac_digits = 0;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            frac_digits += 1;
        }
    }
    if int_digits + frac_digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j == start {
            return None; // "1e" leaves the 'e' unconsumed: ValueError
        }
        i = j;
    }
    if i != b.len() {
        return None;
    }
    // Rust's parser is correctly rounded, as is David Gay's; but it rejects
    // a few spellings ("1." is fine, "+.5" is fine) -- normalise defensively.
    let mut norm = String::with_capacity(s.len() + 2);
    if neg {
        norm.push('-');
    }
    let body = &s[if s.starts_with(['+', '-']) { 1 } else { 0 }..];
    if body.starts_with('.') {
        norm.push('0');
    }
    norm.push_str(body);
    norm.parse::<f64>().ok()
}

/// Python's `float(text)` on a `str`: `None` where it raises `ValueError`.
pub fn py_float_parse(text: &str) -> Option<f64> {
    let ascii = transform_to_ascii(text);
    let s = ascii.trim_matches(ascii_space);
    let s = remove_underscores(s)?;
    strtod_full(&s)
}

/// `\A[+-]?\d+\Z` (state_values._INT_RE).
pub fn matches_int_re(token: &str) -> bool {
    let body = token.strip_prefix(['+', '-']).unwrap_or(token);
    !body.is_empty() && body.chars().all(is_py_digit)
}

/// `\A[+-]?(?:\d+\.\d*|\.\d+|\d+)(?:[eE][+-]?\d+)?\Z` (state_values._FLOAT_RE).
pub fn matches_float_re(token: &str) -> bool {
    let chars: Vec<char> = token.chars().collect();
    let mut i = 0;
    if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
        i += 1;
    }
    let mut int_digits = 0;
    while i < chars.len() && is_py_digit(chars[i]) {
        i += 1;
        int_digits += 1;
    }
    let mut frac_digits = 0;
    let mut dot = false;
    if i < chars.len() && chars[i] == '.' {
        dot = true;
        i += 1;
        while i < chars.len() && is_py_digit(chars[i]) {
            i += 1;
            frac_digits += 1;
        }
    }
    let mantissa_ok = if dot { int_digits > 0 || frac_digits > 0 } else { int_digits > 0 };
    if !mantissa_ok {
        return false;
    }
    if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
        i += 1;
        if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
            i += 1;
        }
        let start = i;
        while i < chars.len() && is_py_digit(chars[i]) {
            i += 1;
        }
        if i == start {
            return false;
        }
    }
    i == chars.len()
}

/// Python's `repr()` of a `str`.
///
/// Exact for ASCII and for the usual printable text. Python decides
/// printability from the full Unicode database; here every non-ASCII
/// character is printable except C1 controls, the Zs/Zl/Zp separators and
/// the common format characters, which covers everything a map file holds in
/// practice.
pub fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c if (c as u32) < 0x7f => out.push(c),
            c if !py_isprintable_approx(c) => {
                let cp = c as u32;
                if cp <= 0xff {
                    out.push_str(&format!("\\x{:02x}", cp));
                } else if cp <= 0xffff {
                    out.push_str(&format!("\\u{:04x}", cp));
                } else {
                    out.push_str(&format!("\\U{:08x}", cp));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_isprintable_approx(c: char) -> bool {
    let cp = c as u32;
    !((0x80..=0xa0).contains(&cp)
        || cp == 0xad
        || cp == 0x1680
        || (0x2000..=0x200f).contains(&cp)
        || (0x2028..=0x202f).contains(&cp)
        || (0x205f..=0x2064).contains(&cp)
        || cp == 0x3000
        || cp == 0xfeff
        || (0xfff9..=0xfffb).contains(&cp)
        || (0xe000..=0xf8ff).contains(&cp))
}

/// Python's `repr()` of a JSON-loaded value (`None`, `True`, `[1, 'a']`,
/// `{'k': 1.5}`).
pub fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Int(i) => i.to_string(),
        Value::BigInt(s) => s.trim_start_matches('+').to_string(),
        Value::Float(f) => py_float_repr(*f),
        Value::Str(s) => py_repr_str(s),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(m) => {
            let parts: Vec<String> =
                m.iter().map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr(v))).collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Python's `str()` of a JSON-loaded value: a string is itself, everything
/// else is its `repr()`.
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        other => py_repr(other),
    }
}

/// Python `float(x)` for a JSON value: `None` where it raises.
pub fn py_float_of(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::BigInt(s) => {
            // float(int) raises OverflowError past the float range.
            let f = s.parse::<f64>().ok()?;
            if f.is_finite() {
                Some(f)
            } else {
                None
            }
        }
        Value::Str(s) => py_float_parse(s),
        _ => None,
    }
}

/// Python `int(x)` for a JSON value: `Err(true)` for `OverflowError`
/// (`int(inf)`), `Err(false)` for `TypeError`/`ValueError`.
pub fn py_int_of(v: &Value) -> Result<PyInt, bool> {
    match v {
        Value::Bool(b) => Ok(PyInt::Small(*b as i128)),
        Value::Int(i) => Ok(PyInt::Small(*i as i128)),
        Value::BigInt(s) => {
            let neg = s.starts_with('-');
            let digits = s.trim_start_matches(['+', '-']);
            Ok(digits_to_int(neg, digits))
        }
        Value::Float(f) => float_to_pyint(*f),
        Value::Str(s) => py_int_parse(s).ok_or(false),
        _ => Err(false),
    }
}

/// `int(float)`: truncation toward zero; `nan` is a ValueError and an
/// infinity an OverflowError.
pub fn float_to_pyint(f: f64) -> Result<PyInt, bool> {
    if f.is_nan() {
        return Err(false);
    }
    if f.is_infinite() {
        return Err(true);
    }
    let t = f.trunc();
    if t.abs() < 1.7e38 {
        Ok(PyInt::Small(t as i128))
    } else {
        Ok(PyInt::Huge(t < 0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digit_runs_are_numeric_characters() {
        for &z in ND_ZEROS {
            for d in 0..10 {
                let c = char::from_u32(z + d).unwrap();
                assert!(c.is_numeric(), "{:x} is not numeric", z + d);
                assert_eq!(decimal_value(c), Some(d));
            }
        }
        assert_eq!(decimal_value('a'), None);
        assert_eq!(decimal_value('\u{b2}'), None); // superscript two is No, not Nd
    }

    #[test]
    fn int_parse_matches_python() {
        assert_eq!(py_int_parse(" 12 "), Some(PyInt::Small(12)));
        assert_eq!(py_int_parse("1_000"), Some(PyInt::Small(1000)));
        assert_eq!(py_int_parse("1__0"), None);
        assert_eq!(py_int_parse("_1"), None);
        assert_eq!(py_int_parse("1_"), None);
        assert_eq!(py_int_parse("+_1"), None);
        assert_eq!(py_int_parse("007"), Some(PyInt::Small(7)));
        assert_eq!(py_int_parse("-0"), Some(PyInt::Small(0)));
        assert_eq!(py_int_parse("- 5"), None);
        assert_eq!(py_int_parse("1.5"), None);
        assert_eq!(py_int_parse(""), None);
        assert_eq!(py_int_parse("\u{663}\u{662}"), Some(PyInt::Small(32)));
        assert_eq!(py_int_parse(&"9".repeat(50)), Some(PyInt::Huge(false)));
    }

    #[test]
    fn float_parse_matches_python() {
        assert_eq!(py_float_parse("1.5"), Some(1.5));
        assert_eq!(py_float_parse(" .5 "), Some(0.5));
        assert_eq!(py_float_parse("1."), Some(1.0));
        assert_eq!(py_float_parse("1_0.2_5"), Some(10.25));
        assert_eq!(py_float_parse("1e1_0"), Some(1e10));
        assert_eq!(py_float_parse("1_e5"), None);
        assert_eq!(py_float_parse("1e"), None);
        assert_eq!(py_float_parse("."), None);
        assert_eq!(py_float_parse("-Infinity"), Some(f64::NEG_INFINITY));
        assert!(py_float_parse("+nan").unwrap().is_nan());
        assert_eq!(py_float_parse("1e999"), Some(f64::INFINITY));
        assert_eq!(py_float_parse("0x10"), None);
        assert_eq!(py_float_parse("infx"), None);
    }

    #[test]
    fn regexes_match_python() {
        assert!(matches_int_re("+12"));
        assert!(!matches_int_re("+"));
        assert!(!matches_int_re("1_0"));
        assert!(matches_float_re("1."));
        assert!(matches_float_re(".5e-3"));
        assert!(!matches_float_re("."));
        assert!(!matches_float_re("1e"));
        assert!(!matches_float_re("inf"));
        assert!(matches_float_re("\u{663}.\u{665}"));
    }

    #[test]
    fn strip_includes_information_separators() {
        assert_eq!(py_strip("\u{1c} a \u{a0}"), "a");
    }

    #[test]
    fn repr_of_containers() {
        let v = fio_json::parse(r#"{"a": [1, "x'y", null, true, 1.0]}"#).unwrap();
        assert_eq!(py_repr(&v), r#"{'a': [1, "x'y", None, True, 1.0]}"#);
    }
}

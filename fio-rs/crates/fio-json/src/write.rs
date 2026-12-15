//! A writer with `json.dumps` semantics.

use crate::pyfloat::py_float_repr;
use crate::{py_str_cmp, Key, Value};

/// The `json.dumps` keyword arguments Fio uses.
#[derive(Clone, Debug)]
pub struct DumpOptions {
    /// `indent=` (`None`: single line).
    pub indent: Option<usize>,
    /// `separators=(item, key)`. `None` picks Python's default for the indent:
    /// `(", ", ": ")` without one, `(",", ": ")` with one.
    pub separators: Option<(&'static str, &'static str)>,
    pub sort_keys: bool,
    pub ensure_ascii: bool,
    /// `allow_nan=`. When false, a non-finite float is an error.
    pub allow_nan: bool,
}

impl Default for DumpOptions {
    fn default() -> Self {
        Self { indent: None, separators: None, sort_keys: false, ensure_ascii: true, allow_nan: true }
    }
}

/// `json.dumps(v, indent=n)`.
pub fn dumps_indent(v: &Value, n: usize) -> String {
    dumps(v, &DumpOptions { indent: Some(n), ..Default::default() })
}

/// `json.dumps(v, separators=(',', ':'))`.
pub fn dumps_compact(v: &Value) -> String {
    dumps(v, &DumpOptions { separators: Some((",", ":")), ..Default::default() })
}

/// `json.dumps(v, **opts)`. Panics on a non-finite float only when
/// `allow_nan` is false — use [`try_dumps`] to get the error instead.
pub fn dumps(v: &Value, opts: &DumpOptions) -> String {
    try_dumps(v, opts).expect("Out of range float values are not JSON compliant")
}

/// `json.dumps`, reporting a non-finite float under `allow_nan=False`.
pub fn try_dumps(v: &Value, opts: &DumpOptions) -> Result<String, String> {
    let (item_sep, key_sep) = opts
        .separators
        .unwrap_or(if opts.indent.is_some() { (",", ": ") } else { (", ", ": ") });
    let mut w = Writer { out: String::new(), opts, item_sep, key_sep };
    w.value(v, 0)?;
    Ok(w.out)
}

struct Writer<'o> {
    out: String,
    opts: &'o DumpOptions,
    item_sep: &'static str,
    key_sep: &'static str,
}

impl Writer<'_> {
    fn newline(&mut self, level: usize) {
        if let Some(n) = self.opts.indent {
            self.out.push('\n');
            for _ in 0..n * level {
                self.out.push(' ');
            }
        }
    }

    fn value(&mut self, v: &Value, level: usize) -> Result<(), String> {
        match v {
            Value::Null => self.out.push_str("null"),
            Value::Bool(true) => self.out.push_str("true"),
            Value::Bool(false) => self.out.push_str("false"),
            Value::Int(i) => self.out.push_str(&i.to_string()),
            Value::BigInt(s) => self.out.push_str(s),
            Value::Float(f) => self.float(*f)?,
            Value::Str(s) => self.string(s),
            Value::Array(a) => {
                if a.is_empty() {
                    self.out.push_str("[]");
                    return Ok(());
                }
                self.out.push('[');
                for (i, x) in a.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(self.item_sep);
                    }
                    self.newline(level + 1);
                    self.value(x, level + 1)?;
                }
                self.newline(level);
                self.out.push(']');
            }
            Value::Object(m) => {
                if m.is_empty() {
                    self.out.push_str("{}");
                    return Ok(());
                }
                self.out.push('{');
                let mut entries: Vec<&(Key, Value)> = m.entries().iter().collect();
                if self.opts.sort_keys {
                    entries.sort_by(|a, b| py_str_cmp(&a.0, &b.0));
                }
                for (i, (k, x)) in entries.into_iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(self.item_sep);
                    }
                    self.newline(level + 1);
                    self.string(k);
                    self.out.push_str(self.key_sep);
                    self.value(x, level + 1)?;
                }
                self.newline(level);
                self.out.push('}');
            }
        }
        Ok(())
    }

    fn float(&mut self, f: f64) -> Result<(), String> {
        if !f.is_finite() {
            if !self.opts.allow_nan {
                return Err(format!("Out of range float values are not JSON compliant: {}", py_float_repr(f)));
            }
            self.out.push_str(if f.is_nan() {
                "NaN"
            } else if f > 0.0 {
                "Infinity"
            } else {
                "-Infinity"
            });
            return Ok(());
        }
        self.out.push_str(&py_float_repr(f));
        Ok(())
    }

    fn string(&mut self, s: &str) {
        self.out.push('"');
        for ch in s.chars() {
            match ch {
                '"' => self.out.push_str("\\\""),
                '\\' => self.out.push_str("\\\\"),
                '\n' => self.out.push_str("\\n"),
                '\r' => self.out.push_str("\\r"),
                '\t' => self.out.push_str("\\t"),
                '\u{8}' => self.out.push_str("\\b"),
                '\u{c}' => self.out.push_str("\\f"),
                c if (c as u32) < 0x20 => self.push_u(c as u32),
                c if self.opts.ensure_ascii && !(' '..='~').contains(&c) => {
                    let cp = c as u32;
                    if cp >= 0x10000 {
                        let v = cp - 0x10000;
                        self.push_u(0xD800 | (v >> 10));
                        self.push_u(0xDC00 | (v & 0x3FF));
                    } else {
                        self.push_u(cp);
                    }
                }
                c => self.out.push(c),
            }
        }
        self.out.push('"');
    }

    fn push_u(&mut self, cp: u32) {
        self.out.push_str(&format!("\\u{:04x}", cp));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{obj, parse};

    #[test]
    fn default_layout() {
        // '%' stands for a backslash so no editor tooling decodes the escapes.
        let v = Value::Object(obj! {"a" => 1i64, "b" => vec![Value::Float(1.0), Value::Null], "c" => "\u{e9}"});
        let want = r#"{"a": 1, "b": [1.0, null], "c": "%u00e9"}"#.replace('%', "\\");
        assert_eq!(dumps(&v, &Default::default()), want);
    }

    #[test]
    fn indent_layout() {
        let v = parse(r#"{"a": [1, {"b": []}], "c": {}}"#).unwrap();
        assert_eq!(dumps_indent(&v, 2), "{\n  \"a\": [\n    1,\n    {\n      \"b\": []\n    }\n  ],\n  \"c\": {}\n}");
    }

    #[test]
    fn compact_and_sorted() {
        let v = parse(r#"{"b": 1, "a": 2.5e-7}"#).unwrap();
        let s = dumps(&v, &DumpOptions { sort_keys: true, separators: Some((",", ":")), ..Default::default() });
        assert_eq!(s, r#"{"a":2.5e-07,"b":1}"#);
    }

    #[test]
    fn non_ascii_and_controls() {
        let v = Value::Str("\u{1F600}\u{7f}\u{1}/".into());
        let want = r#""%ud83d%ude00%u007f%u0001/""#.replace('%', "\\");
        assert_eq!(v.to_string(), want);
        let s = dumps(&v, &DumpOptions { ensure_ascii: false, ..Default::default() });
        let want = "\"\u{1F600}\u{7f}%u0001/\"".replace('%', "\\");
        assert_eq!(s, want);
    }

    #[test]
    fn nan_handling() {
        let v = Value::Array(vec![Value::Float(f64::NAN), Value::Float(f64::NEG_INFINITY)]);
        assert_eq!(v.to_string(), "[NaN, -Infinity]");
        assert!(try_dumps(&v, &DumpOptions { allow_nan: false, ..Default::default() }).is_err());
    }

    #[test]
    fn round_trip_is_stable() {
        let src = r#"{"version": 3, "brushes": [{"pos": [0.0, 416.0, 16.0], "big": 123456789012345678901234567890, "f": 1e+16}]}"#;
        let v = parse(src).unwrap();
        assert_eq!(v.to_string(), src);
    }
}

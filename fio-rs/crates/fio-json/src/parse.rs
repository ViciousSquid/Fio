//! A reader with `json.loads` semantics.

use crate::{Map, Value};
use std::collections::HashMap;
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub struct ParseError {
    pub msg: String,
    /// Byte offset into the input.
    pub pos: usize,
    pub line: usize,
    pub col: usize,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: line {} column {} (char {})", self.msg, self.line, self.col, self.pos)
    }
}
impl std::error::Error for ParseError {}

/// Decode bytes the way Fio's package reader does (`engine.fiopak._decode`):
/// UTF-8 with an optional BOM, falling back to Latin-1, then parse.
pub fn parse_bytes(data: &[u8]) -> Result<Value, ParseError> {
    let body = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    match std::str::from_utf8(body) {
        Ok(s) => parse(s),
        Err(_) => {
            let s: String = data.iter().map(|&b| b as char).collect();
            parse(&s)
        }
    }
}

/// Parse a complete JSON document (`json.loads`).
pub fn parse(text: &str) -> Result<Value, ParseError> {
    let mut p = Parser { s: text.as_bytes(), i: 0, src: text, depth: 0, held: 0 };
    p.ws();
    let v = p.value()?;
    p.ws();
    if p.i != p.s.len() {
        return Err(p.err("Extra data"));
    }
    Ok(v)
}

/// Lists and objects inside each other (Python stops near 1000). Whoever
/// reads, copies, writes or drops a document goes in as deep, perhaps on a
/// thread of 1 MB; Fio's own go to about 20.
const MAX_DEPTH: usize = 200;
/// An object of more keys than this finds a key given twice by a table.
const FEW_KEYS: usize = 64;

/// What a document may take in memory once it is read: small values take
/// many times what their text does. The largest map Fio ships takes under a
/// tenth of it.
const MAX_HELD: usize = 384 << 20;
/// What is given for a small thing, and the notes that go with it.
const SMALL: usize = 16;

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    src: &'a str,
    depth: usize,
    /// The memory what was read takes, near enough.
    held: usize,
}

impl<'a> Parser<'a> {
    fn err(&self, msg: &str) -> ParseError {
        let upto = &self.s[..self.i.min(self.s.len())];
        let line = upto.iter().filter(|&&b| b == b'\n').count() + 1;
        let col = self.i - upto.iter().rposition(|&b| b == b'\n').map(|p| p + 1).unwrap_or(0) + 1;
        ParseError { msg: msg.to_string(), pos: self.i, line, col }
    }

    #[inline]
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    #[inline]
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn eat_lit(&mut self, lit: &str) -> bool {
        if self.s[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self) -> Result<Value, ParseError> {
        match self.peek() {
            None => Err(self.err("Expecting value")),
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => {
                let s = self.string()?;
                self.hold(s.capacity())?;
                Ok(Value::Str(s))
            }
            Some(b'n') if self.eat_lit("null") => Ok(Value::Null),
            Some(b't') if self.eat_lit("true") => Ok(Value::Bool(true)),
            Some(b'f') if self.eat_lit("false") => Ok(Value::Bool(false)),
            Some(b'N') if self.eat_lit("NaN") => Ok(Value::Float(f64::NAN)),
            Some(b'I') if self.eat_lit("Infinity") => Ok(Value::Float(f64::INFINITY)),
            Some(b'-') if self.s[self.i..].starts_with(b"-Infinity") => {
                self.i += 9;
                Ok(Value::Float(f64::NEG_INFINITY))
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            _ => Err(self.err("Expecting value")),
        }
    }

    /// Count `more` bytes; an error when they are too many.
    fn hold(&mut self, more: usize) -> Result<(), ParseError> {
        self.held += more + SMALL;
        if self.held > MAX_HELD {
            return Err(self.err(&format!("It holds too many values: they would take more than {} MB of memory", MAX_HELD >> 20)));
        }
        Ok(())
    }

    fn enter(&mut self) -> Result<(), ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err("maximum recursion depth exceeded"));
        }
        Ok(())
    }

    fn object(&mut self) -> Result<Value, ParseError> {
        self.enter()?;
        self.i += 1;
        let mut m = Map::new();
        let mut at: HashMap<crate::Key, usize> = HashMap::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            self.depth -= 1;
            return Ok(Value::Object(m));
        }
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("Expecting property name enclosed in double quotes"));
            }
            let k = self.key()?;
            if !k.is_shared() {
                self.hold(k.len())?;
            }
            self.ws();
            if self.peek() != Some(b':') {
                return Err(self.err("Expecting ':' delimiter"));
            }
            self.i += 1;
            self.ws();
            let v = self.value()?;
            if m.len() == m.capacity() {
                // (As it grows: to twice what it was.)
                self.hold(m.len().max(4) * size_of::<(crate::Key, Value)>())?;
            }
            // Duplicate: first position, last value.
            if m.len() < FEW_KEYS {
                m.insert(k, v);
            } else {
                if at.is_empty() {
                    at = m.keys().cloned().enumerate().map(|(i, k)| (k, i)).collect();
                }
                match at.get(&k) {
                    Some(&i) => *m.value_at_mut(i) = v,
                    None => {
                        self.hold(2 * size_of::<(crate::Key, usize)>())?;
                        at.insert(k.clone(), m.len());
                        m.push_new(k, v);
                    }
                }
            }
            self.ws();
            match self.peek() {
                Some(b',') => {
                    self.i += 1;
                }
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                _ => return Err(self.err("Expecting ',' delimiter")),
            }
        }
        self.depth -= 1;
        Ok(Value::Object(m))
    }

    fn array(&mut self) -> Result<Value, ParseError> {
        self.enter()?;
        self.i += 1;
        let mut a = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            self.depth -= 1;
            return Ok(Value::Array(a));
        }
        loop {
            self.ws();
            let v = self.value()?;
            if a.len() == a.capacity() {
                self.hold(a.len().max(4) * size_of::<Value>())?;
            }
            a.push(v);
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    break;
                }
                _ => return Err(self.err("Expecting ',' delimiter")),
            }
        }
        self.depth -= 1;
        Ok(Value::Array(a))
    }

    fn number(&mut self) -> Result<Value, ParseError> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        match self.peek() {
            Some(b'0') => self.i += 1,
            Some(c) if c.is_ascii_digit() => {
                while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                    self.i += 1;
                }
            }
            _ => {
                self.i = start;
                return Err(self.err("Expecting value"));
            }
        }
        let mut is_float = false;
        // Fraction: only if followed by at least one digit (Python's regex).
        if self.peek() == Some(b'.') && matches!(self.s.get(self.i + 1), Some(c) if c.is_ascii_digit()) {
            is_float = true;
            self.i += 1;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let save = self.i;
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                is_float = true;
                while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                    self.i += 1;
                }
            } else {
                self.i = save;
            }
        }
        let text = &self.src[start..self.i];
        if is_float {
            // Python's float() never fails on this grammar; overflow gives inf.
            Ok(Value::Float(text.parse::<f64>().unwrap_or(f64::NAN)))
        } else {
            match text.parse::<i64>() {
                Ok(i) => Ok(Value::Int(i)),
                Err(_) => Ok(Value::BigInt(text.into())),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, ParseError> {
        if self.i + 4 > self.s.len() {
            return Err(self.err("Invalid \\uXXXX escape"));
        }
        // (None: it is cut in the middle of a letter.)
        let h = self.src.get(self.i..self.i + 4).unwrap_or("");
        let v = u32::from_str_radix(h, 16).map_err(|_| self.err("Invalid \\uXXXX escape"))?;
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(self.err("Invalid \\uXXXX escape"));
        }
        self.i += 4;
        Ok(v)
    }

    /// An object key: shared ([`crate::Key`]); one without escapes is
    /// looked up straight from the source, with no `String` made for it.
    fn key(&mut self) -> Result<crate::Key, ParseError> {
        let start = self.i + 1;
        let mut j = start;
        while let Some(&c) = self.s.get(j) {
            if c == b'"' {
                self.i = j + 1;
                return Ok(crate::Key::new(&self.src[start..j]));
            }
            if c == b'\\' || c < 0x20 {
                break;
            }
            j += 1;
        }
        self.string().map(crate::Key::from)
    }

    fn string(&mut self) -> Result<String, ParseError> {
        self.i += 1; // opening quote
        let mut out = String::new();
        loop {
            let run_start = self.i;
            while let Some(c) = self.peek() {
                if c == b'"' || c == b'\\' || c < 0x20 {
                    break;
                }
                self.i += 1;
            }
            out.push_str(&self.src[run_start..self.i]);
            match self.peek() {
                None => return Err(self.err("Unterminated string starting at")),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.i += 1;
                    let c = self.peek().ok_or_else(|| self.err("Unterminated string starting at"))?;
                    self.i += 1;
                    match c {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) && self.s[self.i..].starts_with(b"\\u") {
                                let save = self.i;
                                self.i += 2;
                                let lo = self.hex4()?;
                                if (0xDC00..0xE000).contains(&lo) {
                                    cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                } else {
                                    self.i = save;
                                }
                            }
                            // A lone surrogate is legal in a Python str but not
                            // in Rust's: it becomes U+FFFD.
                            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                        }
                        _ => {
                            self.i -= 1;
                            return Err(self.err("Invalid \\escape"));
                        }
                    }
                }
                Some(_) => return Err(self.err("Invalid control character at")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars() {
        assert_eq!(parse("null").unwrap(), Value::Null);
        assert_eq!(parse(" true ").unwrap(), Value::Bool(true));
        assert_eq!(parse("5").unwrap(), Value::Int(5));
        assert_eq!(parse("-0").unwrap(), Value::Int(0));
        assert_eq!(parse("5.0").unwrap(), Value::Float(5.0));
        assert_eq!(parse("1e3").unwrap(), Value::Float(1000.0));
        assert_eq!(parse("1e999").unwrap(), Value::Float(f64::INFINITY));
        assert!(matches!(parse("NaN").unwrap(), Value::Float(f) if f.is_nan()));
        assert_eq!(parse("-Infinity").unwrap(), Value::Float(f64::NEG_INFINITY));
        assert_eq!(parse("123456789012345678901234567890").unwrap(), Value::BigInt("123456789012345678901234567890".into()));
    }

    #[test]
    fn python_rejects() {
        for bad in ["", "01", "1.", ".5", "[1,]", "{\"a\":1,}", "'a'", "tru", "\"a\nb\"", "[1] x", "+1"] {
            assert!(parse(bad).is_err(), "{bad:?} should fail");
        }
    }

    #[test]
    fn duplicate_keys_first_pos_last_value() {
        let v = parse(r#"{"a":1,"b":2,"a":3}"#).unwrap();
        let m = v.as_object().unwrap();
        let keys: Vec<_> = m.keys().cloned().collect();
        assert_eq!(keys, ["a", "b"]);
        assert_eq!(m.get("a"), Some(&Value::Int(3)));
    }

    #[test]
    fn strings_and_escapes() {
        // '%' stands for a backslash so no editor tooling decodes the escapes.
        let src = "\"a%u00e9%ud83d%ude00%n\"".replace('%', "\\");
        assert_eq!(parse(&src).unwrap(), Value::Str("a\u{e9}\u{1F600}\n".into()));
        assert_eq!(parse(r#""\ud800""#).unwrap(), Value::Str("\u{FFFD}".into()));
    }

    #[test]
    fn bom_and_latin1() {
        assert_eq!(parse_bytes(b"\xEF\xBB\xBF{\"a\":1}").unwrap().get("a"), Some(&Value::Int(1)));
        assert_eq!(parse_bytes(b"\"caf\xE9\"").unwrap(), Value::Str("café".into()));
    }
}

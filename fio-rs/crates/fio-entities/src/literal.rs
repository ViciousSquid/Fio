//! A faithful subset of Python's `ast.literal_eval`, for healing legacy
//! string-encoded entity properties (`editor/things.py` `_heal_legacy_strings`).
//!
//! # Coverage
//!
//! Accepted exactly as CPython 3 accepts them:
//!
//! * the input is `lstrip(" \t")`-ed first, as `literal_eval` does;
//! * integers: decimal (no leading zeros except all-zero), `0x`/`0o`/`0b`
//!   (any case), single underscores between digits, arbitrary size;
//! * floats: point and exponent forms, underscores, overflow to `inf`;
//! * imaginary literals (`2j`) and `int|float (+|-) complex` sums;
//! * one unary `+`/`-` on a number (`-5`, `-(5)`), never on bool;
//! * `True`, `False`, `None`, `...` (Ellipsis), `set()`;
//! * strings and bytes with the prefixes `r u b br rb` in any case, single and
//!   triple quotes, implicit concatenation, escapes `\\ \' \" \a \b \f \n \r
//!   \t \v \ooo \xhh` (and `\uXXXX \UXXXXXXXX` for str), unknown escapes kept,
//!   backslash-newline continuation;
//! * tuples (with or without parentheses, trailing commas), lists, sets,
//!   dicts (duplicate keys keep the first key and the last value, `1`,
//!   `1.0` and `True` being the same key), nested to any depth;
//! * whitespace, comments, newlines inside brackets, backslash line
//!   continuations, trailing newlines/comments, leading blank lines.
//!
//! Rejected (every one of these is also an error in CPython, except where
//! marked *divergence*):
//!
//! * names, calls (other than `set()`), operators other than the above,
//!   comprehensions, f-strings, starred items, `**` in dicts;
//! * unhashable set members / dict keys (TypeError in Python);
//! * *divergence*: `\N{NAME}` escapes and lone surrogates (`\ud800`) — CPython
//!   accepts both; Rust strings cannot hold a surrogate and no name table is
//!   bundled. Such strings stay unhealed.
//! * *divergence*: the order of a set's members in its `repr` is insertion
//!   order here, hash order in CPython.

use crate::pyval::{norm_dec, BS};
use fio_json::{py_float_repr, Map, Value};

/// A Python literal value.
#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    /// A Python int, as a normalised decimal string (`-12`, `0`).
    Int(String),
    Float(f64),
    Complex(f64, f64),
    Str(String),
    Bytes(Vec<u8>),
    Bool(bool),
    None,
    Ellipsis,
    List(Vec<Lit>),
    Tuple(Vec<Lit>),
    Set(Vec<Lit>),
    Dict(Vec<(Lit, Lit)>),
}

/// `ast.literal_eval(text)`; `Err(())` wherever Python raises.
pub fn literal_eval(text: &str) -> Result<Lit, ()> {
    if text.contains('\0') {
        return Err(());
    }
    let src = text.trim_start_matches([' ', '\t']);
    let mut p = Parser { s: src.chars().collect(), i: 0, depth: 0 };
    p.leading_lines()?;
    let node = p.testlist()?;
    p.trailing()?;
    eval(&node)
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum Node {
    Const(Lit),
    FString,
    Tuple(Vec<Node>),
    List(Vec<Node>),
    Set(Vec<Node>),
    Dict(Vec<(Node, Node)>),
    EmptySetCall,
    Unary(char, Box<Node>),
    Bin(char, Box<Node>, Box<Node>),
}

struct Parser {
    s: Vec<char>,
    i: usize,
    depth: usize,
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}
fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn peek_at(&self, k: usize) -> Option<char> {
        self.s.get(self.i + k).copied()
    }

    /// Skip a newline sequence at `i`; true if one was there.
    fn newline(&mut self) -> bool {
        match self.peek() {
            Some('\n') => {
                self.i += 1;
                true
            }
            Some('\r') => {
                self.i += 1;
                if self.peek() == Some('\n') {
                    self.i += 1;
                }
                true
            }
            _ => false,
        }
    }

    /// Whitespace, comments, continuations; newlines too inside brackets.
    fn skip(&mut self) -> Result<(), ()> {
        loop {
            match self.peek() {
                Some(' ' | '\t' | '\x0c') => self.i += 1,
                Some('#') => {
                    while !matches!(self.peek(), None | Some('\n' | '\r')) {
                        self.i += 1;
                    }
                }
                Some(c) if c == BS => {
                    self.i += 1;
                    if !self.newline() {
                        return Err(());
                    }
                }
                Some('\n' | '\r') if self.depth > 0 => {
                    self.newline();
                }
                _ => return Ok(()),
            }
        }
    }

    /// Blank and comment-only lines before the expression; an indented
    /// first content line after them is an IndentationError.
    fn leading_lines(&mut self) -> Result<(), ()> {
        let mut after_newline = false;
        loop {
            let line_start = self.i;
            while matches!(self.peek(), Some(' ' | '\t' | '\x0c')) {
                self.i += 1;
            }
            if self.peek() == Some('#') {
                while !matches!(self.peek(), None | Some('\n' | '\r')) {
                    self.i += 1;
                }
            }
            if self.newline() {
                after_newline = true;
                continue;
            }
            if self.peek().is_none() {
                return Ok(());
            }
            if after_newline && self.i != line_start {
                return Err(());
            }
            self.i = line_start;
            return self.skip();
        }
    }

    /// After the expression: only trivia and newlines until the end.
    fn trailing(&mut self) -> Result<(), ()> {
        loop {
            self.skip()?;
            if self.newline() {
                continue;
            }
            return if self.peek().is_none() { Ok(()) } else { Err(()) };
        }
    }

    fn eat(&mut self, c: char) -> Result<bool, ()> {
        self.skip()?;
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Whether the next token ends a comma-separated sequence.
    fn at_seq_end(&mut self, close: Option<char>) -> Result<bool, ()> {
        self.skip()?;
        Ok(match close {
            Some(c) => self.peek() == Some(c),
            None => matches!(self.peek(), None | Some('\n' | '\r')),
        })
    }

    /// `testlist`: an expression, or a tuple of them.
    fn testlist(&mut self) -> Result<Node, ()> {
        self.skip()?;
        let first = self.expr()?;
        if !self.eat(',')? {
            return Ok(first);
        }
        let mut items = vec![first];
        while !self.at_seq_end(None)? {
            items.push(self.expr()?);
            if !self.eat(',')? {
                break;
            }
        }
        Ok(Node::Tuple(items))
    }

    fn expr(&mut self) -> Result<Node, ()> {
        let mut left = self.unary()?;
        loop {
            self.skip()?;
            match self.peek() {
                Some(op @ ('+' | '-')) => {
                    if self.peek_at(1) == Some('=') {
                        return Err(());
                    }
                    self.i += 1;
                    let right = self.unary()?;
                    left = Node::Bin(op, Box::new(left), Box::new(right));
                }
                _ => return Ok(left),
            }
        }
    }

    fn unary(&mut self) -> Result<Node, ()> {
        self.skip()?;
        match self.peek() {
            Some(op @ ('+' | '-' | '~')) => {
                self.i += 1;
                let inner = self.unary()?;
                Ok(Node::Unary(op, Box::new(inner)))
            }
            _ => {
                let atom = self.atom()?;
                self.skip()?;
                // Any other operator or trailer makes it something
                // literal_eval refuses.
                match self.peek() {
                    Some('*' | '/' | '%' | '@' | '(' | '[' | '.' | '<' | '>' | '=' | '!' | '&' | '|' | '^' | ':')
                        if !(self.peek() == Some(':') && self.depth > 0) =>
                    {
                        Err(())
                    }
                    Some(c) if is_ident_start(c) => Err(()),
                    _ => Ok(atom),
                }
            }
        }
    }

    fn atom(&mut self) -> Result<Node, ()> {
        self.skip()?;
        let c = self.peek().ok_or(())?;
        if c.is_ascii_digit() || (c == '.' && self.peek_at(1).is_some_and(|d| d.is_ascii_digit())) {
            return self.number();
        }
        if c == '.' {
            if self.peek_at(1) == Some('.') && self.peek_at(2) == Some('.') {
                self.i += 3;
                return Ok(Node::Const(Lit::Ellipsis));
            }
            return Err(());
        }
        if c == '\'' || c == '"' || (is_ident_start(c) && self.string_prefix_len().is_some()) {
            return self.strings();
        }
        if is_ident_start(c) {
            let start = self.i;
            while self.peek().is_some_and(is_ident_continue) {
                self.i += 1;
            }
            let name: String = self.s[start..self.i].iter().collect();
            return match name.as_str() {
                "True" => Ok(Node::Const(Lit::Bool(true))),
                "False" => Ok(Node::Const(Lit::Bool(false))),
                "None" => Ok(Node::Const(Lit::None)),
                "set" => {
                    self.skip()?;
                    if self.peek() != Some('(') {
                        return Err(());
                    }
                    self.i += 1;
                    self.depth += 1;
                    self.skip()?;
                    if self.peek() != Some(')') {
                        return Err(());
                    }
                    self.i += 1;
                    self.depth -= 1;
                    Ok(Node::EmptySetCall)
                }
                _ => Err(()),
            };
        }
        match c {
            '(' => {
                self.i += 1;
                self.depth += 1;
                if self.eat(')')? {
                    self.depth -= 1;
                    return Ok(Node::Tuple(vec![]));
                }
                let first = self.expr()?;
                let node = if self.eat(',')? {
                    let mut items = vec![first];
                    let items = loop {
                        if self.at_seq_end(Some(')'))? {
                            break items;
                        }
                        items.push(self.expr()?);
                        if !self.eat(',')? {
                            break items;
                        }
                    };
                    Node::Tuple(items)
                } else {
                    first
                };
                if !self.eat(')')? {
                    return Err(());
                }
                self.depth -= 1;
                Ok(node)
            }
            '[' => {
                self.i += 1;
                self.depth += 1;
                let mut items = Vec::new();
                loop {
                    if self.at_seq_end(Some(']'))? {
                        break;
                    }
                    items.push(self.expr()?);
                    if !self.eat(',')? {
                        break;
                    }
                }
                if !self.eat(']')? {
                    return Err(());
                }
                self.depth -= 1;
                Ok(Node::List(items))
            }
            '{' => {
                self.i += 1;
                self.depth += 1;
                if self.eat('}')? {
                    self.depth -= 1;
                    return Ok(Node::Dict(vec![]));
                }
                let first = self.expr()?;
                let node = if self.eat(':')? {
                    let v = self.expr()?;
                    let mut pairs = vec![(first, v)];
                    while self.eat(',')? {
                        if self.at_seq_end(Some('}'))? {
                            break;
                        }
                        let k = self.expr()?;
                        if !self.eat(':')? {
                            return Err(());
                        }
                        let v = self.expr()?;
                        pairs.push((k, v));
                    }
                    Node::Dict(pairs)
                } else {
                    let mut items = vec![first];
                    while self.eat(',')? {
                        if self.at_seq_end(Some('}'))? {
                            break;
                        }
                        items.push(self.expr()?);
                    }
                    Node::Set(items)
                };
                if !self.eat('}')? {
                    return Err(());
                }
                self.depth -= 1;
                Ok(node)
            }
            _ => Err(()),
        }
    }

    // -- numbers ------------------------------------------------------------

    fn digits(&mut self, ok: impl Fn(char) -> bool) -> Result<String, ()> {
        // (["_"] digit)* after a first digit; returns the digits.
        let mut out = String::new();
        loop {
            match self.peek() {
                Some(c) if ok(c) => {
                    out.push(c);
                    self.i += 1;
                }
                Some('_') if !out.is_empty() && self.peek_at(1).is_some_and(&ok) => {
                    self.i += 1;
                }
                _ => return Ok(out),
            }
        }
    }

    fn number(&mut self) -> Result<Node, ()> {
        let lit = self.number_lit()?;
        if self.peek().is_some_and(|c| is_ident_continue(c) || c == '.') {
            // `1abc`, `0x1g`, `1_`, `1.2.3`, `1e`
            if self.peek() == Some('.') {
                return Err(());
            }
            return Err(());
        }
        Ok(Node::Const(lit))
    }

    fn number_lit(&mut self) -> Result<Lit, ()> {
        if self.peek() == Some('0') {
            let base = match self.peek_at(1) {
                Some('x' | 'X') => Some(16),
                Some('o' | 'O') => Some(8),
                Some('b' | 'B') => Some(2),
                _ => None,
            };
            if let Some(base) = base {
                self.i += 2;
                if self.peek() == Some('_') {
                    self.i += 1;
                }
                let ds = self.digits(|c| c.is_digit(base))?;
                if ds.is_empty() {
                    return Err(());
                }
                return Ok(Lit::Int(radix_to_dec(&ds, base)));
            }
        }
        let int_part = self.digits(|c| c.is_ascii_digit())?;
        let mut is_float = false;
        let mut text = int_part.clone();
        if self.peek() == Some('.') {
            self.i += 1;
            is_float = true;
            text.push('.');
            text.push_str(&self.digits(|c| c.is_ascii_digit())?);
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            let save = self.i;
            self.i += 1;
            let mut sign = String::new();
            if let Some(c @ ('+' | '-')) = self.peek() {
                sign.push(c);
                self.i += 1;
            }
            let exp = self.digits(|c| c.is_ascii_digit())?;
            if exp.is_empty() {
                self.i = save;
                return Err(());
            }
            is_float = true;
            text.push('e');
            text.push_str(&sign);
            text.push_str(&exp);
        }
        if matches!(self.peek(), Some('j' | 'J')) {
            self.i += 1;
            let x: f64 = text.parse().map_err(|_| ())?;
            return Ok(Lit::Complex(0.0, x));
        }
        if is_float {
            let x: f64 = text.parse().map_err(|_| ())?;
            return Ok(Lit::Float(x));
        }
        if int_part.len() > 1 && int_part.starts_with('0') && int_part.bytes().any(|b| b != b'0') {
            return Err(()); // leading zeros in a decimal integer
        }
        Ok(Lit::Int(norm_dec(&int_part)))
    }

    // -- strings ------------------------------------------------------------

    /// Length of a string prefix at `i` that is followed by a quote.
    fn string_prefix_len(&self) -> Option<usize> {
        let mut k = 0;
        while k < 3 && self.peek_at(k).is_some_and(|c| c.is_ascii_alphabetic()) {
            k += 1;
        }
        for len in (1..=k).rev() {
            if matches!(self.peek_at(len), Some('\'' | '"')) {
                let p: String = self.s[self.i..self.i + len].iter().collect::<String>().to_ascii_lowercase();
                if matches!(p.as_str(), "r" | "u" | "b" | "f" | "br" | "rb" | "fr" | "rf") {
                    return Some(len);
                }
                return None;
            }
        }
        None
    }

    fn strings(&mut self) -> Result<Node, ()> {
        let mut acc: Option<Lit> = None;
        let mut fstring = false;
        loop {
            self.skip()?;
            let c = match self.peek() {
                Some(c) => c,
                None => break,
            };
            let plen = if c == '\'' || c == '"' {
                0
            } else if is_ident_start(c) {
                match self.string_prefix_len() {
                    Some(n) => n,
                    None => break,
                }
            } else {
                break;
            };
            let prefix: String = self.s[self.i..self.i + plen].iter().collect::<String>().to_ascii_lowercase();
            self.i += plen;
            let raw = prefix.contains('r');
            let bytes = prefix.contains('b');
            if prefix.contains('f') {
                fstring = true;
            }
            let piece = self.string_body(raw, bytes)?;
            acc = Some(match (acc, piece) {
                (None, p) => p,
                (Some(Lit::Str(a)), Lit::Str(b)) => Lit::Str(a + &b),
                (Some(Lit::Bytes(mut a)), Lit::Bytes(b)) => {
                    a.extend(b);
                    Lit::Bytes(a)
                }
                _ => return Err(()), // cannot mix bytes and str
            });
        }
        if fstring {
            return Ok(Node::FString);
        }
        Ok(Node::Const(acc.ok_or(())?))
    }

    fn string_body(&mut self, raw: bool, bytes: bool) -> Result<Lit, ()> {
        let q = self.peek().ok_or(())?;
        let triple = self.peek_at(1) == Some(q) && self.peek_at(2) == Some(q);
        self.i += if triple { 3 } else { 1 };
        let mut out = String::new();
        loop {
            let c = self.peek().ok_or(())?;
            if c == q {
                if !triple {
                    self.i += 1;
                    break;
                }
                if self.peek_at(1) == Some(q) && self.peek_at(2) == Some(q) {
                    self.i += 3;
                    break;
                }
                out.push(c);
                self.i += 1;
                continue;
            }
            if (c == '\n' || c == '\r') && !triple {
                return Err(());
            }
            if c == '\r' {
                // universal newlines inside triple-quoted strings
                self.i += 1;
                if self.peek() == Some('\n') {
                    self.i += 1;
                }
                out.push('\n');
                continue;
            }
            if c == BS {
                let n = self.peek_at(1).ok_or(())?;
                if raw {
                    out.push(BS);
                    if n == '\r' {
                        self.i += 2;
                        if self.peek() == Some('\n') {
                            self.i += 1;
                        }
                        out.push('\n');
                    } else {
                        out.push(n);
                        self.i += 2;
                    }
                    continue;
                }
                self.i += 2;
                match n {
                    '\n' => {}
                    '\r' => {
                        if self.peek() == Some('\n') {
                            self.i += 1;
                        }
                    }
                    '\\' | '\'' | '"' => out.push(n),
                    'a' => out.push('\x07'),
                    'b' => out.push('\x08'),
                    'f' => out.push('\x0c'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'v' => out.push('\x0b'),
                    '0'..='7' => {
                        let mut v = n.to_digit(8).unwrap();
                        for _ in 0..2 {
                            match self.peek().and_then(|d| d.to_digit(8)) {
                                Some(d) => {
                                    v = v * 8 + d;
                                    self.i += 1;
                                }
                                None => break,
                            }
                        }
                        if bytes && v > 0xff {
                            return Err(());
                        }
                        out.push(char::from_u32(v).ok_or(())?);
                    }
                    'x' => out.push(char::from_u32(self.hex(2)?).ok_or(())?),
                    'u' if !bytes => out.push(char::from_u32(self.hex(4)?).ok_or(())?),
                    'U' if !bytes => out.push(char::from_u32(self.hex(8)?).ok_or(())?),
                    'N' if !bytes => return Err(()), // divergence: named escapes
                    other => {
                        out.push(BS);
                        out.push(other);
                    }
                }
                continue;
            }
            if bytes && !c.is_ascii() {
                return Err(());
            }
            out.push(c);
            self.i += 1;
        }
        if bytes {
            // Every char is < 256 here (ASCII text, or an escape).
            Ok(Lit::Bytes(out.chars().map(|c| c as u32 as u8).collect()))
        } else {
            Ok(Lit::Str(out))
        }
    }

    fn hex(&mut self, n: usize) -> Result<u32, ()> {
        let mut v = 0u32;
        for _ in 0..n {
            let d = self.peek().and_then(|c| c.to_digit(16)).ok_or(())?;
            v = v.checked_mul(16).ok_or(())? + d;
            self.i += 1;
        }
        Ok(v)
    }
}

/// Digits in `base` to a decimal string (arbitrary size).
fn radix_to_dec(digits: &str, base: u32) -> String {
    // little-endian limbs of 10**9
    let mut limbs: Vec<u64> = vec![0];
    for c in digits.chars() {
        let mut carry = c.to_digit(base).unwrap() as u64;
        for l in limbs.iter_mut() {
            let x = *l * base as u64 + carry;
            *l = x % 1_000_000_000;
            carry = x / 1_000_000_000;
        }
        while carry > 0 {
            limbs.push(carry % 1_000_000_000);
            carry /= 1_000_000_000;
        }
    }
    let mut s = limbs.last().unwrap().to_string();
    for l in limbs.iter().rev().skip(1) {
        s.push_str(&format!("{:09}", l));
    }
    norm_dec(&s)
}

// ---------------------------------------------------------------------------
// Evaluation (literal_eval's _convert)
// ---------------------------------------------------------------------------

fn eval(node: &Node) -> Result<Lit, ()> {
    match node {
        Node::Const(l) => Ok(l.clone()),
        Node::FString => Err(()),
        Node::Tuple(items) => Ok(Lit::Tuple(items.iter().map(eval).collect::<Result<_, _>>()?)),
        Node::List(items) => Ok(Lit::List(items.iter().map(eval).collect::<Result<_, _>>()?)),
        Node::Set(items) => {
            let mut out: Vec<Lit> = Vec::new();
            for it in items {
                let v = eval(it)?;
                if !hashable(&v) {
                    return Err(());
                }
                if !out.iter().any(|o| lit_eq(o, &v)) {
                    out.push(v);
                }
            }
            Ok(Lit::Set(out))
        }
        Node::EmptySetCall => Ok(Lit::Set(vec![])),
        Node::Dict(pairs) => {
            let mut out: Vec<(Lit, Lit)> = Vec::new();
            for (k, v) in pairs {
                let k = eval(k)?;
                let v = eval(v)?;
                if !hashable(&k) {
                    return Err(());
                }
                match out.iter_mut().find(|(ok, _)| lit_eq(ok, &k)) {
                    Some(slot) => slot.1 = v,
                    None => out.push((k, v)),
                }
            }
            Ok(Lit::Dict(out))
        }
        Node::Bin(op, l, r) => {
            let left = signed_num(l)?;
            let right = num(r)?;
            match (&left, &right) {
                (Lit::Int(_) | Lit::Float(_), Lit::Complex(re, im)) => {
                    let lf = match &left {
                        Lit::Int(s) => s.parse::<f64>().map_err(|_| ())?,
                        Lit::Float(f) => *f,
                        _ => unreachable!(),
                    };
                    if !lf.is_finite() && matches!(left, Lit::Int(_)) {
                        return Err(()); // int too large to convert to float
                    }
                    Ok(if *op == '+' {
                        Lit::Complex(lf + re, 0.0 + im)
                    } else {
                        Lit::Complex(lf - re, 0.0 - im)
                    })
                }
                _ => Err(()),
            }
        }
        Node::Unary(..) => signed_num(node),
    }
}

fn num(node: &Node) -> Result<Lit, ()> {
    match node {
        Node::Const(l @ (Lit::Int(_) | Lit::Float(_) | Lit::Complex(..))) => Ok(l.clone()),
        _ => Err(()),
    }
}

fn signed_num(node: &Node) -> Result<Lit, ()> {
    match node {
        Node::Unary(op @ ('+' | '-'), inner) => {
            let v = num(inner)?;
            if *op == '+' {
                return Ok(v);
            }
            Ok(match v {
                Lit::Int(s) => Lit::Int(norm_dec(&match s.strip_prefix('-') {
                    Some(m) => m.to_string(),
                    None => format!("-{s}"),
                })),
                Lit::Float(f) => Lit::Float(-f),
                Lit::Complex(a, b) => Lit::Complex(-a, -b),
                _ => unreachable!(),
            })
        }
        _ => num(node),
    }
}

fn hashable(l: &Lit) -> bool {
    match l {
        Lit::List(_) | Lit::Dict(_) | Lit::Set(_) => false,
        Lit::Tuple(items) => items.iter().all(hashable),
        _ => true,
    }
}

/// Python `==` between hashable literals (`1 == 1.0 == True == 1+0j`).
fn lit_eq(a: &Lit, b: &Lit) -> bool {
    fn as_complex(l: &Lit) -> Option<(f64, f64, Option<&str>)> {
        match l {
            Lit::Bool(b) => Some((*b as i64 as f64, 0.0, None)),
            Lit::Int(s) => Some((s.parse().ok()?, 0.0, Some(s.as_str()))),
            Lit::Float(f) => Some((*f, 0.0, None)),
            Lit::Complex(r, i) => Some((*r, *i, None)),
            _ => None,
        }
    }
    match (a, b) {
        (Lit::Str(x), Lit::Str(y)) => x == y,
        (Lit::Bytes(x), Lit::Bytes(y)) => x == y,
        (Lit::None, Lit::None) | (Lit::Ellipsis, Lit::Ellipsis) => true,
        (Lit::Tuple(x), Lit::Tuple(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| lit_eq(p, q)),
        (Lit::Int(x), Lit::Int(y)) => x == y,
        _ => match (as_complex(a), as_complex(b)) {
            (Some((ar, ai, _)), Some((br, bi, _))) => ar == br && ai == bi,
            _ => false,
        },
    }
}

// ---------------------------------------------------------------------------
// repr / str
// ---------------------------------------------------------------------------

/// CPython float formatting for a complex part: `repr` without a forced `.0`.
fn complex_part(x: f64) -> String {
    let s = py_float_repr(x);
    match s.strip_suffix(".0") {
        Some(t) => t.to_string(),
        None => s,
    }
}

/// Python `repr()` of a literal (`str()` is the same except for top-level str).
pub fn lit_repr(l: &Lit) -> String {
    match l {
        Lit::Int(s) => s.clone(),
        Lit::Float(f) => py_float_repr(*f),
        Lit::Complex(re, im) => {
            let imag_signed = if im.is_sign_negative() {
                format!("-{}", complex_part(-im))
            } else {
                format!("+{}", complex_part(*im))
            };
            if *re == 0.0 && re.is_sign_positive() {
                format!("{}j", complex_part(*im))
            } else {
                format!("({}{}j)", complex_part(*re), imag_signed)
            }
        }
        Lit::Str(s) => crate::pyval::py_str_repr(s),
        Lit::Bytes(b) => {
            let quote = if b.contains(&b'\'') && !b.contains(&b'"') { '"' } else { '\'' };
            let mut out = String::from("b");
            out.push(quote);
            for &c in b {
                match c {
                    _ if c as char == quote || c == b'\\' => {
                        out.push(BS);
                        out.push(c as char);
                    }
                    b'\t' => out.push_str(&format!("{BS}t")),
                    b'\n' => out.push_str(&format!("{BS}n")),
                    b'\r' => out.push_str(&format!("{BS}r")),
                    _ if !(0x20..0x7f).contains(&c) => out.push_str(&format!("{BS}x{:02x}", c)),
                    _ => out.push(c as char),
                }
            }
            out.push(quote);
            out
        }
        Lit::Bool(true) => "True".into(),
        Lit::Bool(false) => "False".into(),
        Lit::None => "None".into(),
        Lit::Ellipsis => "Ellipsis".into(),
        Lit::List(items) => format!("[{}]", join(items)),
        Lit::Tuple(items) if items.len() == 1 => format!("({},)", lit_repr(&items[0])),
        Lit::Tuple(items) => format!("({})", join(items)),
        Lit::Set(items) if items.is_empty() => "set()".into(),
        Lit::Set(items) => format!("{{{}}}", join(items)),
        Lit::Dict(pairs) => {
            let parts: Vec<String> = pairs.iter().map(|(k, v)| format!("{}: {}", lit_repr(k), lit_repr(v))).collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn join(items: &[Lit]) -> String {
    items.iter().map(lit_repr).collect::<Vec<_>>().join(", ")
}

/// A literal nested inside a list or dict, as `json.dumps` writes it; `None`
/// where `json.dumps` raises (sets, complex, bytes, Ellipsis, tuple keys).
pub fn lit_to_json(l: &Lit) -> Option<Value> {
    Some(match l {
        Lit::Int(s) => int_value(s),
        Lit::Float(f) => Value::Float(*f),
        Lit::Bool(b) => Value::Bool(*b),
        Lit::None => Value::Null,
        Lit::Str(s) => Value::Str(s.clone()),
        Lit::List(items) | Lit::Tuple(items) => Value::Array(items.iter().map(lit_to_json).collect::<Option<_>>()?),
        Lit::Dict(pairs) => {
            let mut m = Map::new();
            for (k, v) in pairs {
                let key = match k {
                    Lit::Str(s) => s.clone(),
                    Lit::Int(s) => s.clone(),
                    Lit::Float(f) if f.is_nan() => "NaN".into(),
                    Lit::Float(f) if f.is_infinite() => {
                        if *f > 0.0 { "Infinity".into() } else { "-Infinity".into() }
                    }
                    Lit::Float(f) => py_float_repr(*f),
                    Lit::Bool(true) => "true".into(),
                    Lit::Bool(false) => "false".into(),
                    Lit::None => "null".into(),
                    _ => return None,
                };
                m.insert(key, lit_to_json(v)?);
            }
            Value::Object(m)
        }
        Lit::Complex(..) | Lit::Bytes(_) | Lit::Set(_) | Lit::Ellipsis => return None,
    })
}

pub(crate) fn int_value(dec: &str) -> Value {
    match dec.parse::<i64>() {
        Ok(i) => Value::Int(i),
        Err(_) => Value::BigInt(dec.into()),
    }
}

/// What a healed string becomes.
#[derive(Clone, Debug, PartialEq)]
pub enum Healed {
    /// Not a literal (or not one JSON can carry): the string stays.
    Unchanged,
    /// A JSON value, in memory and on save.
    Value(Value),
    /// A Python tuple: held as a list in memory (what the constructors see)
    /// and saved as its `str()` — `to_dict` stringifies a top-level tuple.
    Tuple(Value, String),
}

/// `ast.literal_eval(text)` as `_heal_legacy_strings` then `to_dict` see it.
///
/// A top-level complex, bytes, set or Ellipsis is not JSON-native, so
/// `to_dict` writes its `str()`; it is that string here, in memory too
/// (*divergence*: Python holds the object until the save). A nested value
/// `json.dumps` cannot write (Python would fail the save) leaves the string
/// unhealed (*divergence*).
pub fn heal_string(text: &str) -> Healed {
    let Ok(lit) = literal_eval(text) else {
        return Healed::Unchanged;
    };
    match &lit {
        Lit::Tuple(_) => {
            let repr = lit_repr(&lit);
            match lit_to_json(&lit) {
                Some(v) => Healed::Tuple(v, repr),
                None => Healed::Value(Value::Str(repr)),
            }
        }
        Lit::Complex(..) | Lit::Bytes(_) | Lit::Set(_) | Lit::Ellipsis => Healed::Value(Value::Str(lit_repr(&lit))),
        _ => match lit_to_json(&lit) {
            Some(v) => Healed::Value(v),
            None => Healed::Unchanged,
        },
    }
}

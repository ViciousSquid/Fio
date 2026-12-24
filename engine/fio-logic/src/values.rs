//! `editor/state_values.py`: the six LogicState value types and everything
//! that gives them meaning -- parsing an I/O parameter, explicit coercion,
//! the canonical wire form, comparison, arithmetic, clamping, toggling and
//! the on-disk form of a store.
//!
//! Python integers are unbounded; a store's are the signed 64-bit range.
//! [`StateValue::Int`] is therefore an `i64`, and the transient over-range
//! integers the Python can produce on the way (a 30-digit literal, a product
//! that overflows) are [`Num::Big`], which keeps only the sign because every
//! path that meets one either refuses it or saturates it.

use std::cmp::Ordering;

use fio_json::{py_float_repr, py_str_cmp, Map, Value};

use crate::pystr::{
    float_to_pyint, matches_float_re, matches_int_re, py_float_parse, py_int_parse, py_len,
    py_lower, py_lstrip_chars, py_strip, py_str, PyInt,
};

/// `STATE_TYPES`.
pub const STATE_TYPES: [&str; 6] = ["string", "int", "float", "bool", "null", "uuid"];
/// `OPERATORS`, two-character operators first.
pub const OPERATORS: [&str; 6] = [">=", "<=", "==", "!=", ">", "<"];
/// `ARITHMETIC_OPS`.
pub const ARITHMETIC_OPS: [&str; 6] = ["add", "subtract", "multiply", "divide", "min", "max"];
/// `INT_MIN` / `INT_MAX`.
pub const INT_MIN: i64 = i64::MIN;
pub const INT_MAX: i64 = i64::MAX;
/// `_INT_LITERAL_DIGITS`.
const INT_LITERAL_DIGITS: usize = 64;

const TRUE_WORDS: [&str; 3] = ["true", "yes", "on"];
const FALSE_WORDS: [&str; 3] = ["false", "no", "off"];
const NULL_WORDS: [&str; 2] = ["null", "none"];

/// A value a LogicState store holds.
#[derive(Clone, Debug)]
pub enum StateValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// A `string` -- or a `uuid`, which is stored as its canonical string.
    Str(String),
}

impl PartialEq for StateValue {
    /// Python `==` between two stored values *of the same variant*, with one
    /// addition for tests: two NaNs are equal here (Python would say not).
    /// Cross-type numeric equality (`1 == True == 1.0`) is deliberately not
    /// modelled -- use [`same_value`] or [`num_eq`] for the semantics you
    /// mean.
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (StateValue::Null, StateValue::Null) => true,
            (StateValue::Bool(a), StateValue::Bool(b)) => a == b,
            (StateValue::Int(a), StateValue::Int(b)) => a == b,
            (StateValue::Float(a), StateValue::Float(b)) => a == b || (a.is_nan() && b.is_nan()),
            (StateValue::Str(a), StateValue::Str(b)) => a == b,
            _ => false,
        }
    }
}

impl From<bool> for StateValue {
    fn from(v: bool) -> Self {
        StateValue::Bool(v)
    }
}
impl From<i64> for StateValue {
    fn from(v: i64) -> Self {
        StateValue::Int(v)
    }
}
impl From<i32> for StateValue {
    fn from(v: i32) -> Self {
        StateValue::Int(v as i64)
    }
}
impl From<f64> for StateValue {
    fn from(v: f64) -> Self {
        StateValue::Float(v)
    }
}
impl From<&str> for StateValue {
    fn from(v: &str) -> Self {
        StateValue::Str(v.to_string())
    }
}
impl From<String> for StateValue {
    fn from(v: String) -> Self {
        StateValue::Str(v)
    }
}

impl StateValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            StateValue::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, StateValue::Null)
    }
    /// The JSON value this is saved as (no conversion: a store's values are
    /// JSON-native).
    pub fn to_json(&self) -> Value {
        match self {
            StateValue::Null => Value::Null,
            StateValue::Bool(b) => Value::Bool(*b),
            StateValue::Int(i) => Value::Int(*i),
            StateValue::Float(f) => Value::Float(*f),
            StateValue::Str(s) => Value::Str(s.clone()),
        }
    }
    /// Python truthiness.
    pub fn truthy(&self) -> bool {
        match self {
            StateValue::Null => false,
            StateValue::Bool(b) => *b,
            StateValue::Int(i) => *i != 0,
            StateValue::Float(f) => *f != 0.0,
            StateValue::Str(s) => !s.is_empty(),
        }
    }
}

/// A number as the arithmetic paths see it.
#[derive(Clone, Copy, Debug)]
pub enum Num {
    Int(i64),
    /// An integer outside the 64-bit range; `true` when negative.
    Big(bool),
    Float(f64),
}

impl PartialEq for Num {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a == b,
            (Num::Big(a), Num::Big(b)) => a == b,
            (Num::Float(a), Num::Float(b)) => a == b || (a.is_nan() && b.is_nan()),
            _ => false,
        }
    }
}

impl Num {
    fn from_pyint(v: PyInt) -> Num {
        match v {
            PyInt::Small(i) if i >= INT_MIN as i128 && i <= INT_MAX as i128 => Num::Int(i as i64),
            PyInt::Small(i) => Num::Big(i < 0),
            PyInt::Huge(neg) => Num::Big(neg),
        }
    }
    fn from_i128(v: i128) -> Num {
        Num::from_pyint(PyInt::Small(v))
    }
    /// A storable number as a stored value.
    fn to_value(self) -> StateValue {
        match self {
            Num::Int(i) => StateValue::Int(i),
            Num::Float(f) => StateValue::Float(f),
            Num::Big(neg) => StateValue::Int(if neg { INT_MIN } else { INT_MAX }),
        }
    }
    /// `float(n)`.
    fn as_f64(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
            Num::Big(neg) => {
                if neg {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            }
        }
    }
    fn storable(self) -> bool {
        match self {
            Num::Int(_) => true,
            Num::Big(_) => false,
            Num::Float(f) => f.is_finite(),
        }
    }
}

/// Exact comparison of an integer with a float, as Python's
/// `float_richcompare` does it (never rounding the integer). `None` for NaN.
fn cmp_int_float(i: i64, f: f64) -> Option<Ordering> {
    if f.is_nan() {
        return None;
    }
    if f >= 9.3e18 {
        return Some(Ordering::Less);
    }
    if f <= -9.3e18 {
        return Some(Ordering::Greater);
    }
    let t = f.trunc();
    let ti = t as i128;
    match (i as i128).cmp(&ti) {
        Ordering::Equal => {
            let frac = f - t;
            if frac > 0.0 {
                Some(Ordering::Less)
            } else if frac < 0.0 {
                Some(Ordering::Greater)
            } else {
                Some(Ordering::Equal)
            }
        }
        other => Some(other),
    }
}

/// Python's ordering of two (storable or saturated) numbers.
fn num_cmp(a: Num, b: Num) -> Option<Ordering> {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => Some(x.cmp(&y)),
        (Num::Float(x), Num::Float(y)) => x.partial_cmp(&y),
        (Num::Int(x), Num::Float(y)) => cmp_int_float(x, y),
        (Num::Float(x), Num::Int(y)) => cmp_int_float(y, x).map(Ordering::reverse),
        (Num::Big(n), Num::Big(m)) => Some(if n == m {
            Ordering::Equal
        } else if n {
            Ordering::Less
        } else {
            Ordering::Greater
        }),
        (Num::Big(n), Num::Int(_)) => Some(if n { Ordering::Less } else { Ordering::Greater }),
        (Num::Int(_), Num::Big(n)) => Some(if n { Ordering::Greater } else { Ordering::Less }),
        (Num::Big(n), Num::Float(f)) => {
            if f.is_nan() {
                None
            } else if f.is_infinite() {
                Some(if n == (f < 0.0) {
                    if n {
                        Ordering::Greater
                    } else {
                        Ordering::Less
                    }
                } else if n {
                    Ordering::Less
                } else {
                    Ordering::Greater
                })
            } else {
                Some(if n { Ordering::Less } else { Ordering::Greater })
            }
        }
        (Num::Float(_), Num::Big(_)) => num_cmp(b, a).map(Ordering::reverse),
    }
}

fn num_lt(a: Num, b: Num) -> bool {
    num_cmp(a, b) == Some(Ordering::Less)
}
fn num_gt(a: Num, b: Num) -> bool {
    num_cmp(a, b) == Some(Ordering::Greater)
}

/// Python `==` between two numeric state values (`1 == 1.0 == True`).
pub fn num_eq(a: &StateValue, b: &StateValue) -> bool {
    let n = |v: &StateValue| match v {
        StateValue::Bool(x) => Some(Num::Int(*x as i64)),
        StateValue::Int(i) => Some(Num::Int(*i)),
        StateValue::Float(f) => Some(Num::Float(*f)),
        _ => None,
    };
    match (n(a), n(b)) {
        (Some(x), Some(y)) => num_cmp(x, y) == Some(Ordering::Equal),
        _ => a == b,
    }
}

// ---------------------------------------------------------------------------
// Classification
// ---------------------------------------------------------------------------

/// `_UUID_RE`: `8-4-4-4-12` ASCII hex digits.
pub fn is_uuid(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, &c) in b.iter().enumerate() {
        let dash = matches!(i, 8 | 13 | 18 | 23);
        if dash {
            if c != b'-' {
                return false;
            }
        } else if !c.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// `type_of(value)`.
pub fn type_of(value: &StateValue) -> &'static str {
    match value {
        StateValue::Null => "null",
        StateValue::Bool(_) => "bool",
        StateValue::Int(_) => "int",
        StateValue::Float(_) => "float",
        StateValue::Str(s) if is_uuid(s) => "uuid",
        StateValue::Str(_) => "string",
    }
}

/// `storable(value)`.
pub fn storable(value: &StateValue) -> bool {
    match value {
        StateValue::Float(f) => f.is_finite(),
        _ => true,
    }
}

/// `_literal(text)`: the number a numeric literal denotes, never a huge
/// integer (an over-long one becomes `±inf`).
pub fn literal(text: &str) -> Option<Num> {
    let token = py_strip(text);
    if matches_int_re(token) {
        if py_len(token) <= INT_LITERAL_DIGITS {
            return py_int_parse(token).map(Num::from_pyint);
        }
        let digits = py_lstrip_chars(py_lstrip_chars(token, "+-"), "0");
        if py_len(digits) <= 19 {
            return py_int_parse(token).map(Num::from_pyint);
        }
        return Some(Num::Float(if token.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        }));
    }
    if matches_float_re(token) {
        return py_float_parse(token).map(Num::Float);
    }
    None
}

/// `out_of_range(raw)`.
pub fn out_of_range(raw: &StateValue) -> bool {
    match raw {
        StateValue::Str(s) => match literal(s) {
            Some(n) => !n.storable(),
            None => false,
        },
        other => !storable(other),
    }
}

/// `_saturated(value)` for a number: back into the storable range, `nan`
/// becoming the integer `0`.
fn saturated(n: Num) -> Num {
    match n {
        Num::Int(_) => n,
        Num::Big(neg) => Num::Int(if neg { INT_MIN } else { INT_MAX }),
        Num::Float(f) => {
            if f.is_nan() {
                Num::Int(0)
            } else if f.is_infinite() {
                Num::Float(f64::MAX.copysign(f))
            } else {
                n
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Parsing and formatting
// ---------------------------------------------------------------------------

/// `parse(raw)` for an I/O parameter (a `str`).
pub fn parse_str(raw: &str) -> StateValue {
    let token = py_strip(raw);
    if token.is_empty() {
        return StateValue::Str(raw.to_string());
    }
    let lowered = py_lower(token);
    if TRUE_WORDS.contains(&lowered.as_str()) {
        return StateValue::Bool(true);
    }
    if FALSE_WORDS.contains(&lowered.as_str()) {
        return StateValue::Bool(false);
    }
    if NULL_WORDS.contains(&lowered.as_str()) {
        return StateValue::Null;
    }
    if let Some(n) = literal(token) {
        if n.storable() {
            return n.to_value();
        }
    }
    StateValue::Str(raw.to_string())
}

/// `parse(raw)` for any value: text is typed, a typed value passes through
/// (a non-finite float becomes its text).
pub fn parse(raw: &StateValue) -> StateValue {
    match raw {
        StateValue::Str(s) => parse_str(s),
        StateValue::Float(f) if !f.is_finite() => StateValue::Str(py_float_repr(*f)),
        other => other.clone(),
    }
}

/// `coerce(raw, type_name)`: `None` where Python returns `(None, False)`.
///
/// `type_name` is the Python argument after `str(type_name or "")`.
pub fn coerce(raw: &StateValue, type_name: &str) -> Option<StateValue> {
    let name = py_lower(py_strip(type_name));
    if !STATE_TYPES.contains(&name.as_str()) {
        return Some(parse(raw));
    }
    let text: StateValue = match raw {
        StateValue::Str(s) => StateValue::Str(py_strip(s).to_string()),
        other => other.clone(),
    };
    match name.as_str() {
        "string" => Some(match raw {
            StateValue::Str(s) => StateValue::Str(s.clone()),
            other => StateValue::Str(format_value(other)),
        }),
        "null" => Some(StateValue::Null),
        "bool" => match &text {
            StateValue::Bool(b) => Some(StateValue::Bool(*b)),
            StateValue::Int(i) => Some(StateValue::Bool(*i != 0)),
            StateValue::Float(f) => Some(StateValue::Bool(*f != 0.0)),
            other => {
                let s = match other {
                    StateValue::Str(s) => s.clone(),
                    _ => "None".to_string(),
                };
                let lowered = py_lower(py_strip(&s));
                if TRUE_WORDS.contains(&lowered.as_str()) {
                    Some(StateValue::Bool(true))
                } else if FALSE_WORDS.contains(&lowered.as_str()) {
                    Some(StateValue::Bool(false))
                } else {
                    None
                }
            }
        },
        "int" => {
            let value = match &text {
                StateValue::Bool(b) => return Some(StateValue::Int(*b as i64)),
                StateValue::Float(f) => Num::from_pyint(float_to_pyint(*f).ok()?),
                StateValue::Int(i) => Num::Int(*i),
                StateValue::Null => return None, // int("None")
                StateValue::Str(s) => {
                    let token = py_strip(s);
                    if py_len(token) > INT_LITERAL_DIGITS {
                        return None;
                    }
                    Num::from_pyint(py_int_parse(token)?)
                }
            };
            match value {
                Num::Int(i) => Some(StateValue::Int(i)),
                _ => None,
            }
        }
        "float" => {
            let f = match &text {
                StateValue::Null => return None,
                StateValue::Bool(b) => *b as i64 as f64,
                StateValue::Int(i) => *i as f64,
                StateValue::Float(f) => *f,
                StateValue::Str(s) => py_float_parse(s)?,
            };
            if f.is_finite() {
                Some(StateValue::Float(f))
            } else {
                None
            }
        }
        _ => match &text {
            // uuid
            StateValue::Str(s) if is_uuid(s) => Some(StateValue::Str(s.clone())),
            _ => None,
        },
    }
}

/// `format_value(value)`: the canonical wire form.
pub fn format_value(value: &StateValue) -> String {
    match value {
        StateValue::Null => "null".into(),
        StateValue::Bool(true) => "true".into(),
        StateValue::Bool(false) => "false".into(),
        StateValue::Float(f) => py_float_repr(*f),
        StateValue::Int(i) => i.to_string(),
        StateValue::Str(s) => s.clone(),
    }
}

/// `split_typed_key(key)`.
pub fn split_typed_key(key: &str) -> (String, Option<&'static str>) {
    if !key.contains(':') {
        return (py_strip(key).to_string(), None);
    }
    let idx = key.rfind(':').unwrap();
    let (head, tail) = (&key[..idx], &key[idx + 1..]);
    let t = py_lower(py_strip(tail));
    if let Some(name) = STATE_TYPES.iter().find(|n| **n == t) {
        return (py_strip(head).to_string(), Some(name));
    }
    (py_strip(key).to_string(), None)
}

// ---------------------------------------------------------------------------
// Comparison
// ---------------------------------------------------------------------------

/// `_as_number(value)`.
fn as_number(value: &StateValue) -> Option<f64> {
    match value {
        StateValue::Bool(b) => Some(*b as i64 as f64),
        StateValue::Int(i) => Some(*i as f64),
        StateValue::Float(f) => Some(*f),
        StateValue::Str(s) => {
            let token = py_strip(s);
            if matches_int_re(token) || matches_float_re(token) {
                py_float_parse(token)
            } else {
                None
            }
        }
        StateValue::Null => None,
    }
}

/// `compare(actual, expected, operator)`.
pub fn compare(actual: &StateValue, expected: &StateValue, operator: &str) -> bool {
    let op = py_strip(operator);
    if !OPERATORS.contains(&op) {
        return false;
    }
    if actual.is_null() || expected.is_null() {
        let same = actual.is_null() && expected.is_null();
        return match op {
            "==" => same,
            "!=" => !same,
            _ => false,
        };
    }
    match (as_number(actual), as_number(expected)) {
        (Some(a), Some(b)) => match op {
            "==" => a == b,
            "!=" => a != b,
            ">" => a > b,
            "<" => a < b,
            ">=" => a >= b,
            _ => a <= b,
        },
        _ => {
            let a = format_value(actual);
            let b = format_value(expected);
            let ord = py_str_cmp(&a, &b);
            match op {
                "==" => a == b,
                "!=" => a != b,
                ">" => ord == Ordering::Greater,
                "<" => ord == Ordering::Less,
                ">=" => ord != Ordering::Less,
                _ => ord != Ordering::Greater,
            }
        }
    }
}

/// `split_comparison(text)`: `(key, operator, value)`.
pub fn split_comparison(text: &str) -> Option<(String, &'static str, String)> {
    for op in OPERATORS {
        if let Some(index) = text.find(op) {
            return Some((
                py_strip(&text[..index]).to_string(),
                op,
                py_strip(&text[index + op.len()..]).to_string(),
            ));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Arithmetic
// ---------------------------------------------------------------------------

/// The default of `to_number`, as a Python value would be passed.
pub fn to_number(value: &StateValue, default: Num) -> Num {
    match value {
        StateValue::Bool(b) => Num::Int(*b as i64),
        StateValue::Int(i) => Num::Int(*i),
        StateValue::Float(f) => Num::Float(*f),
        StateValue::Str(s) => literal(s).unwrap_or(default),
        StateValue::Null => default,
    }
}

impl Num {
    /// Python unary minus.
    pub fn negated(self) -> Num {
        match self {
            Num::Int(i) => Num::from_i128(-(i as i128)),
            Num::Big(n) => Num::Big(!n),
            Num::Float(f) => Num::Float(-f),
        }
    }
    /// The stored value a storable number is (an over-range integer
    /// saturates).
    pub fn into_value(self) -> StateValue {
        self.to_value()
    }
    pub fn is_storable(self) -> bool {
        self.storable()
    }
}

/// `arithmetic(current, operation, operand)`: `Ok(result)` or, refused,
/// `Err(())` (Python returns `(current, False)`).
#[allow(clippy::result_unit_err)]
pub fn arithmetic(current: &StateValue, operation: &str, operand: &StateValue) -> Result<StateValue, ()> {
    arithmetic_num(current, operation, to_number(operand, Num::Int(0)))
}

/// [`arithmetic`] with the operand already a number (`to_number(operand)`
/// is idempotent, so this is the same function for a numeric operand).
#[allow(clippy::result_unit_err)]
pub fn arithmetic_num(current: &StateValue, operation: &str, b: Num) -> Result<StateValue, ()> {
    let op = py_lower(py_strip(operation));
    let a = to_number(current, Num::Int(0));
    if !a.storable() || !b.storable() {
        return Err(());
    }
    let result = match op.as_str() {
        "add" | "subtract" | "multiply" => match (a, b) {
            (Num::Int(x), Num::Int(y)) => {
                let (x, y) = (x as i128, y as i128);
                Num::from_i128(match op.as_str() {
                    "add" => x + y,
                    "subtract" => x - y,
                    _ => x * y,
                })
            }
            _ => {
                let (x, y) = (a.as_f64(), b.as_f64());
                Num::Float(match op.as_str() {
                    "add" => x + y,
                    "subtract" => x - y,
                    _ => x * y,
                })
            }
        },
        "divide" => {
            let zero = match b {
                Num::Int(y) => y == 0,
                Num::Float(y) => y == 0.0,
                Num::Big(_) => false,
            };
            if zero {
                return Err(());
            }
            Num::Float(a.as_f64() / b.as_f64())
        }
        // min/max return the first argument unless the second is strictly
        // smaller/larger, keeping its Python type.
        "min" => {
            if num_lt(b, a) {
                b
            } else {
                a
            }
        }
        "max" => {
            if num_gt(b, a) {
                b
            } else {
                a
            }
        }
        _ => return Err(()),
    };
    if !result.storable() {
        return Err(());
    }
    Ok(result.to_value())
}

/// `clamp(current, low, high)`.
pub fn clamp(current: &StateValue, low: &StateValue, high: &StateValue) -> StateValue {
    let value = saturated(to_number(current, Num::Int(0)));
    let mut lo = saturated(to_number(low, Num::Int(0)));
    let mut hi = saturated(to_number(high, Num::Int(0)));
    if num_gt(lo, hi) {
        std::mem::swap(&mut lo, &mut hi);
    }
    if num_lt(value, lo) {
        return lo.to_value();
    }
    if num_gt(value, hi) {
        return hi.to_value();
    }
    value.to_value()
}

/// `toggled(current)` (`None` is the Python `None`).
pub fn toggled(current: Option<&StateValue>) -> bool {
    match current {
        None | Some(StateValue::Null) => true,
        Some(StateValue::Bool(b)) => !b,
        Some(StateValue::Int(i)) => *i == 0,
        Some(StateValue::Float(f)) => *f == 0.0,
        Some(StateValue::Str(s)) => {
            let text = py_lower(py_strip(s));
            if TRUE_WORDS.contains(&text.as_str()) {
                false
            } else if FALSE_WORDS.contains(&text.as_str()) {
                true
            } else {
                text.is_empty()
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Store serialisation
// ---------------------------------------------------------------------------

/// An insertion-ordered `dict` of stored values (a store's runtime data).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StateMap {
    entries: Vec<(String, StateValue)>,
}

impl StateMap {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn get(&self, key: &str) -> Option<&StateValue> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }
    /// `d[key] = value`.
    pub fn insert(&mut self, key: impl Into<String>, value: StateValue) {
        let key = key.into();
        if let Some(slot) = self.entries.iter_mut().find(|(k, _)| *k == key) {
            slot.1 = value;
        } else {
            self.entries.push((key, value));
        }
    }
    /// `del d[key]`.
    pub fn remove(&mut self, key: &str) -> Option<StateValue> {
        let i = self.entries.iter().position(|(k, _)| k == key)?;
        Some(self.entries.remove(i).1)
    }
    pub fn clear(&mut self) {
        self.entries.clear();
    }
    pub fn retain(&mut self, mut f: impl FnMut(&str, &StateValue) -> bool) {
        self.entries.retain(|(k, v)| f(k, v));
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &StateValue)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(k, _)| k.as_str())
    }
}

impl<K: Into<String>> FromIterator<(K, StateValue)> for StateMap {
    fn from_iter<I: IntoIterator<Item = (K, StateValue)>>(iter: I) -> Self {
        let mut m = StateMap::new();
        for (k, v) in iter {
            m.insert(k, v);
        }
        m
    }
}

/// `_json_safe(value)` for a stored value.
pub fn json_safe(value: &StateValue) -> StateValue {
    match value {
        StateValue::Float(f) if !f.is_finite() => StateValue::Str(py_float_repr(*f)),
        other => other.clone(),
    }
}

/// `save_store(data)`: keys sorted (code point order), values JSON-safe.
pub fn save_store(data: &StateMap) -> Map {
    let mut keys: Vec<&(String, StateValue)> = data.entries.iter().collect();
    keys.sort_by(|a, b| py_str_cmp(&a.0, &b.0));
    let mut out = Map::with_capacity(keys.len());
    for (k, v) in keys {
        out.insert(k.clone(), json_safe(v).to_json());
    }
    out
}

/// One JSON value as `load_store` keeps it.
pub fn load_json_value(value: &Value) -> StateValue {
    match value {
        Value::Null => StateValue::Null,
        Value::Bool(b) => StateValue::Bool(*b),
        Value::Int(i) => StateValue::Int(*i),
        Value::BigInt(s) => StateValue::Int(if s.starts_with('-') { INT_MIN } else { INT_MAX }),
        Value::Float(f) if f.is_finite() => StateValue::Float(*f),
        Value::Float(f) => StateValue::Str(py_float_repr(*f)),
        Value::Str(s) => StateValue::Str(s.clone()),
        // format_value of a list/dict is str() of it.
        other => StateValue::Str(py_str(other)),
    }
}

/// `load_store(data)`: legacy data left as it was (a non-object is empty).
pub fn load_store(data: &Value) -> StateMap {
    match data {
        Value::Object(m) => {
            let mut out = StateMap::new();
            for (k, v) in m.iter() {
                out.insert(k.clone(), load_json_value(v));
            }
            out
        }
        _ => StateMap::new(),
    }
}

/// `load_store` over a registry dict that already holds stored values.
pub fn load_state_map(data: &StateMap) -> StateMap {
    data.iter().map(|(k, v)| (k.to_string(), json_safe(v))).collect()
}

/// `_same_value(a, b)` (editor/things.py): the same value *and* the same type.
pub fn same_value(a: &StateValue, b: &StateValue) -> bool {
    match (a, b) {
        (StateValue::Null, StateValue::Null) => true,
        (StateValue::Bool(x), StateValue::Bool(y)) => x == y,
        (StateValue::Int(x), StateValue::Int(y)) => x == y,
        (StateValue::Float(x), StateValue::Float(y)) => x == y,
        (StateValue::Str(x), StateValue::Str(y)) => x == y,
        _ => false,
    }
}

//! JSON with Python `json` parity.
//!
//! Fio's maps, packages, saves and LogicState stores are JSON written by
//! Python's `json` module. Keeping existing projects byte-compatible means the
//! Rust side must:
//!
//! * keep object keys in document order (Python dicts are ordered);
//! * keep the int / float distinction (`5` and `5.0` are different values to
//!   LogicState and to `json.dumps`);
//! * accept `NaN`, `Infinity` and `-Infinity` as Python's reader does;
//! * on duplicate keys keep the *first* position and the *last* value, as
//!   `dict` assignment does;
//! * write floats exactly as `float.__repr__` does, and lay documents out as
//!   `json.dumps(indent=..., separators=..., sort_keys=..., ensure_ascii=...)`.
//!
//! Objects are a `Vec` of pairs, not a hash map: Fio's records are small
//! (a brush has ~10-40 keys), linear scans over contiguous memory beat hashing
//! at that size, and order comes for free. Keys are [`Key`]s: one shared
//! copy of each name, so a record's copy allocates nothing for its keys.

mod key;
mod parse;
mod pyfloat;
mod write;

pub use key::Key;
pub use parse::{parse, parse_bytes, ParseError};
pub use pyfloat::py_float_repr;
pub use write::{dumps, dumps_compact, dumps_indent, try_dumps, DumpOptions};

use fio_prof::tally;
use std::fmt;

/// A JSON value as Python's `json` module models it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// An integer that fits in 64 bits.
    Int(i64),
    /// An integer literal too large for `i64`, kept verbatim so it round-trips.
    BigInt(Box<str>),
    Float(f64),
    Str(String),
    Array(Vec<Value>),
    Object(Map),
}

impl Default for Value {
    fn default() -> Self {
        Value::Null
    }
}

/// `key`'s position in `entries`, trying `hint` and its neighbours first.
pub fn find_hinted(entries: &[(Key, Value)], key: &Key, hint: usize) -> Option<usize> {
    for i in [hint, hint.wrapping_add(1), hint.wrapping_sub(1)] {
        if i < entries.len() && entries[i].0 == *key {
            return Some(i);
        }
    }
    entries.iter().position(|(k, _)| k == key)
}

/// An insertion-ordered JSON object. (Each read of one is counted, in debug
/// builds: `fio_prof::tally`.)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    entries: Vec<(Key, Value)>,
}

impl Map {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
    pub fn with_capacity(n: usize) -> Self {
        Self {
            entries: Vec::with_capacity(n),
        }
    }
    /// Room for `n` more keys and no more than that (`insert` alone doubles
    /// a full record).
    pub fn reserve_exact(&mut self, n: usize) {
        self.entries.reserve_exact(n);
    }
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        tally::record();
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        tally::record();
        self.entries
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }
    pub fn contains_key(&self, key: &str) -> bool {
        tally::record();
        self.entries.iter().any(|(k, _)| k == key)
    }
    /// Python `d[key] = value`: replaces in place, else appends.
    pub fn insert(&mut self, key: impl Into<Key>, value: Value) -> Option<Value> {
        tally::record();
        let key = key.into();
        if let Some(slot) = self
            .entries
            .iter_mut()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v)
        {
            return Some(std::mem::replace(slot, value));
        }
        self.entries.push((key, value));
        None
    }
    pub(crate) fn capacity(&self) -> usize {
        self.entries.capacity()
    }
    /// [`Map::insert`] of a key that is known not to be there.
    pub(crate) fn push_new(&mut self, key: Key, value: Value) {
        self.entries.push((key, value));
    }
    /// Python `d.pop(key)`: removes preserving the order of the rest.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        tally::record();
        let i = self.entries.iter().position(|(k, _)| k == key)?;
        Some(self.entries.remove(i).1)
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&Key, &Value)> {
        tally::record();
        self.entries.iter().map(|(k, v)| (k, v))
    }
    pub fn iter_mut(&mut self) -> impl ExactSizeIterator<Item = (&Key, &mut Value)> {
        self.entries.iter_mut().map(|(k, v)| (&*k, v))
    }
    /// The entries in order, for positional comparison of two maps.
    pub fn entries(&self) -> &[(Key, Value)] {
        tally::record();
        &self.entries
    }
    /// The value at position `i` (the key stays).
    pub fn value_at_mut(&mut self, i: usize) -> &mut Value {
        &mut self.entries[i].1
    }
    /// The position of `key`, looking at `hint` and its neighbours first
    /// (two records of one object keep most keys near the same place).
    pub fn find_hinted(&self, key: &Key, hint: usize) -> Option<usize> {
        tally::record();
        find_hinted(&self.entries, key, hint)
    }
    /// A map of `entries` whose keys are already unique (not checked).
    pub fn from_unique_entries(entries: Vec<(Key, Value)>) -> Map {
        debug_assert!(entries
            .iter()
            .enumerate()
            .all(|(i, (k, _))| entries[..i].iter().all(|(o, _)| o != k)));
        Map { entries }
    }
    /// Whether both maps hold the same keys in the same order (shared keys
    /// compare by pointer).
    pub fn same_keys(&self, other: &Map) -> bool {
        self.entries.len() == other.entries.len()
            && self
                .entries
                .iter()
                .zip(&other.entries)
                .all(|((a, _), (b, _))| a == b)
    }
    pub fn keys(&self) -> impl ExactSizeIterator<Item = &Key> {
        tally::record();
        self.entries.iter().map(|(k, _)| k)
    }
    pub fn values(&self) -> impl ExactSizeIterator<Item = &Value> {
        tally::record();
        self.entries.iter().map(|(_, v)| v)
    }
    pub fn entry_or_insert_with(&mut self, key: &str, f: impl FnOnce() -> Value) -> &mut Value {
        match self.entries.iter().position(|(k, _)| k == key) {
            Some(i) => &mut self.entries[i].1,
            None => {
                self.entries.push((Key::new(key), f()));
                &mut self.entries.last_mut().unwrap().1
            }
        }
    }
    pub fn retain(&mut self, mut f: impl FnMut(&str, &Value) -> bool) {
        self.entries.retain(|(k, v)| f(k, v));
    }
    pub fn sort_keys(&mut self) {
        self.entries.sort_by(|a, b| py_str_cmp(&a.0, &b.0));
    }
    pub fn into_entries(self) -> Vec<(Key, Value)> {
        self.entries
    }
}

impl<K: Into<Key>> FromIterator<(K, Value)> for Map {
    fn from_iter<I: IntoIterator<Item = (K, Value)>>(iter: I) -> Self {
        let mut m = Map::new();
        for (k, v) in iter {
            m.insert(k, v);
        }
        m
    }
}

/// The entries by value, in order (moves them out: no clones).
impl IntoIterator for Map {
    type Item = (Key, Value);
    type IntoIter = std::vec::IntoIter<(Key, Value)>;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

impl<'a> IntoIterator for &'a Map {
    type Item = (&'a Key, &'a Value);
    type IntoIter = std::iter::Map<
        std::slice::Iter<'a, (Key, Value)>,
        fn(&'a (Key, Value)) -> (&'a Key, &'a Value),
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter().map(|(k, v)| (k, v))
    }
}

/// Python compares `str` by code point; UTF-8 byte order is the same order.
pub fn py_str_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.as_bytes().cmp(b.as_bytes())
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    /// A real number (int or float, never bool) as `f64` — Python's
    /// `float(x)` on a `numbers.Real`.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            Value::BigInt(s) => s.parse::<f64>().ok(),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Value>> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Value::Object(m) => Some(m),
            _ => None,
        }
    }
    pub fn as_object_mut(&mut self) -> Option<&mut Map> {
        match self {
            Value::Object(m) => Some(m),
            _ => None,
        }
    }
    /// Object member lookup; `None` for non-objects.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_object().and_then(|m| m.get(key))
    }
    /// Python truthiness (`bool(x)`).
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::BigInt(_) => true,
            Value::Float(f) => *f != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::Array(a) => !a.is_empty(),
            Value::Object(m) => !m.is_empty(),
        }
    }
    /// The name Python's `type(x).__name__` would give.
    pub fn py_type_name(&self) -> &'static str {
        match self {
            Value::Null => "NoneType",
            Value::Bool(_) => "bool",
            Value::Int(_) | Value::BigInt(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "str",
            Value::Array(_) => "list",
            Value::Object(_) => "dict",
        }
    }
    /// `[x, y, z]` of real numbers.
    pub fn as_vec3(&self) -> Option<[f64; 3]> {
        let a = self.as_array()?;
        if a.len() != 3 {
            return None;
        }
        Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
    }
    pub fn vec3(v: [f64; 3]) -> Value {
        Value::Array(v.iter().map(|x| Value::Float(*x)).collect())
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::Int(v as i64)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Float(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Str(v.to_string())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Str(v)
    }
}
impl From<Map> for Value {
    fn from(v: Map) -> Self {
        Value::Object(v)
    }
}
impl From<Vec<Value>> for Value {
    fn from(v: Vec<Value>) -> Self {
        Value::Array(v)
    }
}

impl fmt::Display for Value {
    /// `json.dumps(value)` with default options.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&dumps(self, &DumpOptions::default()))
    }
}

/// Build an object literal: `obj! { "a" => 1i64, "b" => "x" }`.
#[macro_export]
macro_rules! obj {
    () => { $crate::Map::new() };
    ($($k:expr => $v:expr),+ $(,)?) => {{
        let mut m = $crate::Map::new();
        $( m.insert($k, $crate::Value::from($v)); )+
        m
    }};
}

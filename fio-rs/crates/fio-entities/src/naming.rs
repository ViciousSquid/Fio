//! Entity identity: the injectable id generator and the per-world naming
//! counters.
//!
//! Python keeps the naming counters in a class-level dict (`Thing._counters`)
//! shared by the whole process, and draws ids from `uuid.uuid4()`. Here both
//! are values the caller owns (normally the world), so two worlds never share
//! a counter and tests can make ids deterministic.

use std::collections::HashMap;

/// Source of fresh entity ids (`str(uuid.uuid4())` in the Python).
pub trait IdGen {
    fn new_id(&mut self) -> String;
}

/// Deterministic ids `00000000-0000-4000-8000-<n:012>` for n = 1, 2, ...
///
/// The differential fixtures (`diff/python/test_emit_entity_fixtures.py`)
/// patch `uuid.uuid4` to yield exactly this sequence.
#[derive(Clone, Debug, Default)]
pub struct SequentialIds {
    pub issued: u64,
}

impl SequentialIds {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn format(n: u64) -> String {
        format!("00000000-0000-4000-8000-{:012}", n)
    }
}

impl IdGen for SequentialIds {
    fn new_id(&mut self) -> String {
        self.issued += 1;
        Self::format(self.issued)
    }
}

/// Random version-4 UUIDs (no external crates: seeded from the std hasher's
/// per-process random keys, the clock and a counter, mixed with SplitMix64).
#[derive(Clone, Debug)]
pub struct RandomIds {
    state: u64,
}

impl Default for RandomIds {
    fn default() -> Self {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        let mut h = RandomState::new().build_hasher();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        h.write_u128(nanos);
        Self { state: h.finish() }
    }
}

impl RandomIds {
    pub fn new() -> Self {
        Self::default()
    }
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

impl IdGen for RandomIds {
    fn new_id(&mut self) -> String {
        let hi = (self.next_u64() & !0xF000) | 0x4000; // version 4
        let lo = (self.next_u64() & !(0xC000u64 << 48)) | (0x8000u64 << 48); // variant 10
        format!(
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            hi >> 32,
            (hi >> 16) & 0xFFFF,
            hi & 0xFFFF,
            lo >> 48,
            lo & 0xFFFF_FFFF_FFFF
        )
    }
}

/// Per-class naming counters: `<ClassName>_<n>`.
///
/// Mirrors `Thing.__init__`: a class with no counter starts at 1, otherwise
/// the counter is incremented, and the name uses the new value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Namer {
    counters: HashMap<String, u64>,
}

impl Namer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next default name for an instance of `class_name`.
    pub fn next_name(&mut self, class_name: &str) -> String {
        let n = self.counters.entry(class_name.to_string()).and_modify(|n| *n += 1).or_insert(1);
        format!("{class_name}_{n}")
    }

    pub fn counter(&self, class_name: &str) -> Option<u64> {
        self.counters.get(class_name).copied()
    }

    pub fn set_counter(&mut self, class_name: &str, value: u64) {
        self.counters.insert(class_name.to_string(), value);
    }

    pub fn clear(&mut self) {
        self.counters.clear();
    }

    /// `update_all_counters_from_entities`: every class in `class_names` gets
    /// the highest `N` among names matching `^([A-Za-z]+)_(\d+)$` with that
    /// prefix, or 0 when none matches (so its next name is `_1` either way).
    /// Counters of other names are left alone.
    ///
    /// `names` are the entities' `name` values; non-strings are skipped, as in
    /// Python. Digits are ASCII only (Python's `\d` also takes other Unicode
    /// decimal digits). Python's `$` also matches before one trailing `\n`,
    /// which is honoured.
    pub fn update_from_names<'a, 'b, N, C>(&mut self, names: N, class_names: C)
    where
        N: IntoIterator<Item = &'a fio_json::Value>,
        C: IntoIterator<Item = &'b str>,
    {
        let mut max: HashMap<String, u64> = HashMap::new();
        for v in names {
            let Some(name) = v.as_str() else { continue };
            if let Some((prefix, n)) = parse_counter_name(name) {
                let slot = max.entry(prefix.to_string()).or_insert(0);
                if n > *slot {
                    *slot = n;
                }
            }
        }
        for class in class_names {
            let v = max.get(class).copied().unwrap_or(0);
            self.counters.insert(class.to_string(), v);
        }
    }
}

/// `re.match(r'^([A-Za-z]+)_(\d+)$', name)` → (prefix, int(digits)).
pub fn parse_counter_name(name: &str) -> Option<(&str, u64)> {
    let name = name.strip_suffix('\n').unwrap_or(name);
    // `[A-Za-z]+` is greedy and cannot contain `_`, so the split is at the
    // first underscore.
    let (prefix, digits) = name.split_once('_')?;
    if prefix.is_empty() || !prefix.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Python ints are unbounded; saturate rather than fail.
    Some((prefix, digits.parse::<u64>().unwrap_or(u64::MAX)))
}

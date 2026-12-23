//! `OutputConnection` and the connection helpers of `editor/io_system.py`.
//!
//! A connection lives on its *source* entity (Python: the `_io_connections`
//! list in a brush dict or a Thing's properties; in a map file each entity
//! record's `io_connections` array of [`OutputConnection::to_dict`] objects).

use std::sync::atomic::{AtomicU64, Ordering};

use fio_json::{Map, Value};

use crate::pystr::{py_float_of, py_str};

/// `VALUE_TOKEN`: replaced in a parameter by the value its output fired with.
pub const VALUE_TOKEN: &str = "{value}";
/// In a LogicCommand's command, and as a LogicSpawner's target: whoever
/// began the chain (Rust only).
pub const ACTIVATOR_TOKEN: &str = "!activator";
/// The player, there and in the console: the first, and `!player2` the
/// second (Rust only).
pub const PLAYER_TOKEN: &str = "!player";

/// The id of the player `word` names: 0, the first, for `!player`, and 2
/// for `!player2`.
pub fn player_word(word: &str) -> Option<u32> {
    match word.strip_prefix(PLAYER_TOKEN)? {
        "" => Some(0),
        n => n.parse::<u32>().ok().filter(|n| *n > 0),
    }
}

/// Why `OutputConnection.from_dict` raised.
#[derive(Clone, Debug, PartialEq)]
pub enum ConnectionError {
    /// The record is not a dict (`data.get` raises).
    NotAnObject(Value),
    /// `float(delay)` raises.
    BadDelay(Value),
}

impl std::fmt::Display for ConnectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConnectionError::NotAnObject(v) => write!(f, "connection record is not an object: {:?}", v),
            ConnectionError::BadDelay(v) => write!(f, "could not convert delay {:?} to float", v),
        }
    }
}

impl std::error::Error for ConnectionError {}

/// The JSON values `from_dict` was given for the text fields when they were
/// not strings.
///
/// Python's `from_dict` copies `output`, `target`, `input`, `parameter` and
/// `target_id` through unconverted, and `to_dict` writes them back as they
/// were (a `null` target stays `null`, a numeric id stays a number). The
/// dispatcher works on the `str()` text in the `String` fields; these keep
/// the original so a load/save round trip is lossless. A raw value only
/// counts while its field still holds the text it was read as: assigning a
/// new string to the field supersedes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuthoredFields {
    pub output: Option<Value>,
    pub target: Option<Value>,
    pub input: Option<Value>,
    pub parameter: Option<Value>,
    pub target_id: Option<Value>,
}

/// The text a dispatcher sees for an authored field value: `str()` of it,
/// with `None` read as `""`.
fn field_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        other => py_str(other),
    }
}

/// The value the Python object holds for a field: the authored non-string
/// value while the text still matches it, else the text.
fn field_value(raw: &Option<Value>, text: &str) -> Value {
    match raw {
        Some(v) if field_text(v) == text => v.clone(),
        _ => Value::Str(text.to_string()),
    }
}

/// One output -> input wire.
#[derive(Clone, Debug)]
pub struct OutputConnection {
    pub output_name: String,
    pub target_name: String,
    pub input_name: String,
    pub parameter: String,
    pub delay: f64,
    pub fire_once: bool,
    /// Stable UUID of the target; `""` for a legacy name-only connection.
    pub target_id: String,
    /// Run-time `fire_once` latch (`_fired`); never serialised, but part of
    /// equality as in the Python dataclass.
    pub fired: bool,
    /// Non-string values the record held (see [`AuthoredFields`]).
    pub authored: AuthoredFields,
}

impl PartialEq for OutputConnection {
    /// The dataclass `__eq__`: every field as the Python object holds it
    /// (so a `null` target differs from `""`), `_fired` included.
    fn eq(&self, other: &Self) -> bool {
        self.output_value() == other.output_value()
            && self.target_name_value() == other.target_name_value()
            && self.input_value() == other.input_value()
            && self.parameter_value() == other.parameter_value()
            && self.delay == other.delay
            && self.fire_once == other.fire_once
            && self.target_id_value() == other.target_id_value()
            && self.fired == other.fired
    }
}

impl OutputConnection {
    pub fn new(output_name: &str, target_name: &str, input_name: &str) -> Self {
        OutputConnection {
            output_name: output_name.into(),
            target_name: target_name.into(),
            input_name: input_name.into(),
            parameter: String::new(),
            delay: 0.0,
            fire_once: false,
            target_id: String::new(),
            fired: false,
            authored: AuthoredFields::default(),
        }
    }

    /// `output_name` as the Python object holds it.
    pub fn output_value(&self) -> Value {
        field_value(&self.authored.output, &self.output_name)
    }
    /// `target_name` as the Python object holds it.
    pub fn target_name_value(&self) -> Value {
        field_value(&self.authored.target, &self.target_name)
    }
    /// `input_name` as the Python object holds it.
    pub fn input_value(&self) -> Value {
        field_value(&self.authored.input, &self.input_name)
    }
    /// `parameter` as the Python object holds it.
    pub fn parameter_value(&self) -> Value {
        field_value(&self.authored.parameter, &self.parameter)
    }
    /// `target_id` as the Python object holds it.
    pub fn target_id_value(&self) -> Value {
        field_value(&self.authored.target_id, &self.target_id)
    }

    /// `conn.input_name = name`.
    pub fn set_input_name(&mut self, name: &str) {
        self.input_name = name.to_string();
        self.authored.input = None;
    }
    pub fn with_parameter(mut self, p: &str) -> Self {
        self.parameter = p.into();
        self
    }
    pub fn with_delay(mut self, d: f64) -> Self {
        self.delay = d;
        self
    }
    pub fn with_fire_once(mut self, f: bool) -> Self {
        self.fire_once = f;
        self
    }
    pub fn with_target_id(mut self, id: &str) -> Self {
        self.target_id = id.into();
        self
    }

    /// `to_dict()`: keys `output, target, input, parameter, delay, fire_once`
    /// and `target_id` only when it is truthy. Field values are written as
    /// the record held them (see [`AuthoredFields`]).
    pub fn to_dict(&self) -> Map {
        let mut d = Map::with_capacity(7);
        d.insert("output", self.output_value());
        d.insert("target", self.target_name_value());
        d.insert("input", self.input_value());
        d.insert("parameter", self.parameter_value());
        d.insert("delay", Value::Float(self.delay));
        d.insert("fire_once", Value::Bool(self.fire_once));
        let target_id = self.target_id_value();
        if target_id.truthy() {
            d.insert("target_id", target_id);
        }
        d
    }

    /// `from_dict(data)`. `Err` where the Python raises (`float(delay)` of
    /// something that is not a number). The `String` fields hold the
    /// `str()` of non-string values (`None` as `""`); the values themselves
    /// are kept in [`OutputConnection::authored`] for `to_dict`.
    pub fn from_dict(data: &Map) -> Result<Self, ConnectionError> {
        let mut authored = AuthoredFields::default();
        let mut text = |k: &str, slot: fn(&mut AuthoredFields) -> &mut Option<Value>| -> String {
            match data.get(k) {
                None => String::new(),
                Some(Value::Str(s)) => s.clone(),
                Some(v) => {
                    *slot(&mut authored) = Some(v.clone());
                    field_text(v)
                }
            }
        };
        let output_name = text("output", |a| &mut a.output);
        let target_name = text("target", |a| &mut a.target);
        let input_name = text("input", |a| &mut a.input);
        let parameter = text("parameter", |a| &mut a.parameter);
        let target_id = text("target_id", |a| &mut a.target_id);
        let delay = match data.get("delay") {
            None => 0.0,
            Some(v) => py_float_of(v).ok_or_else(|| ConnectionError::BadDelay(v.clone()))?,
        };
        Ok(OutputConnection {
            output_name,
            target_name,
            input_name,
            parameter,
            delay,
            fire_once: data.get("fire_once").map(Value::truthy).unwrap_or(false),
            target_id,
            fired: false,
            authored,
        })
    }

    /// `from_dict(data)` on any JSON value: a non-object raises (as `.get`
    /// on it would in Python).
    pub fn from_value(data: &Value) -> Result<Self, ConnectionError> {
        match data {
            Value::Object(m) => Self::from_dict(m),
            other => Err(ConnectionError::NotAnObject(other.clone())),
        }
    }

    /// `reset()`: clear the fired latch (entering play mode).
    pub fn reset(&mut self) {
        self.fired = false;
    }
}

// ---------------------------------------------------------------------------
// The revision counter
// ---------------------------------------------------------------------------

static IO_REVISION: AtomicU64 = AtomicU64::new(0);

/// `io_revision()`: changes whenever any connection is added or removed.
pub fn io_revision() -> u64 {
    IO_REVISION.load(Ordering::Relaxed)
}

/// `bump_io_revision()`.
pub fn bump_io_revision() {
    IO_REVISION.fetch_add(1, Ordering::Relaxed);
}

/// `add_connection(entity, connection)`.
pub fn add_connection(connections: &mut Vec<OutputConnection>, connection: OutputConnection) {
    connections.push(connection);
    bump_io_revision();
}

/// `remove_connection(entity, connection)`: the first equal one; the
/// revision moves only when something was removed.
pub fn remove_connection(connections: &mut Vec<OutputConnection>, connection: &OutputConnection) -> bool {
    match connections.iter().position(|c| c == connection) {
        Some(i) => {
            connections.remove(i);
            bump_io_revision();
            true
        }
        None => false,
    }
}

/// `set_connections(entity, connections)`.
pub fn set_connections(slot: &mut Vec<OutputConnection>, connections: Vec<OutputConnection>) {
    *slot = connections;
    bump_io_revision();
}

/// `clear_connections(entity)`.
pub fn clear_connections(slot: &mut Vec<OutputConnection>) {
    set_connections(slot, Vec::new());
}

/// `serialize_connections(entity)`.
pub fn serialize_connections(connections: &[OutputConnection]) -> Vec<Value> {
    connections.iter().map(|c| Value::Object(c.to_dict())).collect()
}

/// `deserialize_connections(entity, data)`: the list that replaces the
/// entity's connections. A non-object element is an error, as `.get` on it
/// would be in Python.
pub fn deserialize_connections(data: &[Value]) -> Result<Vec<OutputConnection>, ConnectionError> {
    data.iter().map(OutputConnection::from_value).collect()
}

/// `reset_all_connections(entities)` for one entity's list.
pub fn reset_connections(connections: &mut [OutputConnection]) {
    for c in connections {
        c.reset();
    }
}

/// `LEGACY_MODEL_INPUTS`: what the old Model's inputs are on a Prop.
pub const LEGACY_MODEL_INPUTS: [(&str, &str); 2] = [("enable", "Show"), ("disable", "Hide")];

/// `LEGACY_MODEL_INPUTS.get(str(current).lower())`.
pub fn legacy_model_input(input: &str) -> Option<&'static str> {
    let lower = input.to_lowercase();
    LEGACY_MODEL_INPUTS.iter().find(|(from, _)| *from == lower).map(|(_, to)| *to)
}

/// The loop of `retarget_legacy_model_inputs` over one connection list,
/// with the membership tests (`target_id in ids`, `target_name in names`)
/// supplied by the caller: the target is looked up by id when the
/// connection's `target_id` is truthy, else by name, both as the Python
/// object holds them. Returns how many changed.
pub fn retarget_legacy_model_inputs_with(
    connections: &mut [OutputConnection],
    mut is_model_id: impl FnMut(&Value) -> bool,
    mut is_model_name: impl FnMut(&Value) -> bool,
) -> usize {
    let mut changed = 0;
    for conn in connections {
        let target_id = conn.target_id_value();
        let hit = if target_id.truthy() { is_model_id(&target_id) } else { is_model_name(&conn.target_name_value()) };
        if !hit {
            continue;
        }
        // str(current): the text field is already str() of the value.
        if let Some(r) = legacy_model_input(&conn.input_name) {
            conn.set_input_name(r);
            changed += 1;
        }
    }
    changed
}

/// `retarget_legacy_model_inputs` for one connection list, given the
/// loaded legacy models' (string) ids and names. Returns how many changed.
pub fn retarget_legacy_model_inputs(
    connections: &mut [OutputConnection],
    model_ids: &[String],
    model_names: &[String],
) -> usize {
    if model_ids.is_empty() && model_names.is_empty() {
        return 0;
    }
    let member = |set: &[String], v: &Value| matches!(v, Value::Str(s) if set.contains(s));
    retarget_legacy_model_inputs_with(connections, |v| member(model_ids, v), |v| member(model_names, v))
}

//! `LogicState` (editor/things.py): a named store of typed values, viewed
//! through an entity, persisted in a process-wide registry.
//!
//! The Python keeps three things apart and so does this port:
//!
//! * the entity's **properties** (`store_name`, `capacity`, `initial_data`),
//!   which live in the world's property bag (`fio_json::Map`);
//! * the entity's **runtime data** (`_runtime_data`), a [`StateMap`];
//! * the **registry** (`LogicState._persistent_registry`), keyed by store
//!   name, which every entity of that name and every plugin reads and writes.
//!
//! [`LogicStateMut`] borrows all three and implements the entity's methods.
//! A write copies the whole runtime map into the registry only when it
//! changed something (`_sync_to_persistent`), exactly as the Python does, so
//! two entities sharing a store name see each other's values only through
//! the registry (on construction, load, reset or `CopyFrom`).

use fio_json::{Map, Value};

use crate::pystr::{py_int_of, py_str, py_strip, PyInt};
use crate::values::{
    self, arithmetic_num, coerce, format_value, load_state_map, load_store, parse, same_value,
    save_store, toggled, type_of, Num, StateMap, StateValue,
};

/// The most keys a store holds unless its `capacity` says. Rust-only (owner,
/// 23 Dec): `LogicState.MAX_PAIRS` is 25.
pub const MAX_PAIRS: usize = 100;
/// `LogicState.OBJECT_KEY_PREFIX`.
pub const OBJECT_KEY_PREFIX: &str = "@";
/// `LogicState.MISSING`: the sentinel string a missing key reads as.
pub const MISSING: &str = "<missing>";
/// `LogicState.map_type`.
pub const MAP_TYPE: &str = "logicstate";

/// `LogicState._persistent_registry`: store name -> values, insertion
/// ordered like the Python dict.
#[derive(Clone, Debug, Default)]
pub struct StoreRegistry {
    stores: Vec<Named>,
    /// How often any of them was written to.
    writes: u64,
}

#[derive(Clone, Debug)]
struct Named {
    name: String,
    data: StateMap,
    /// [`StoreRegistry::writes`] when it was last written to.
    at: u64,
}

impl StoreRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn get(&self, name: &str) -> Option<&StateMap> {
        self.stores.iter().find(|s| s.name == name).map(|s| &s.data)
    }
    /// It counts as written to.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut StateMap> {
        let slot = self.stores.iter_mut().find(|s| s.name == name)?;
        self.writes += 1;
        slot.at = self.writes;
        Some(&mut slot.data)
    }
    /// Which write to it was the last: another number after every one, and no
    /// two stores have the same.
    pub fn written(&self, name: &str) -> Option<u64> {
        self.stores.iter().find(|s| s.name == name).map(|s| s.at)
    }
    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
    /// `registry[name] = data`.
    pub fn set(&mut self, name: &str, data: StateMap) {
        *self.entry(name) = data;
    }
    /// `registry.setdefault(name, {})`.
    pub fn entry(&mut self, name: &str) -> &mut StateMap {
        if !self.contains(name) {
            self.stores.push(Named { name: name.to_string(), data: StateMap::new(), at: 0 });
        }
        self.get_mut(name).unwrap()
    }
    pub fn remove(&mut self, name: &str) -> Option<StateMap> {
        let i = self.stores.iter().position(|s| s.name == name)?;
        Some(self.stores.remove(i).data)
    }
    /// `registry.clear()` -- in place, because plugins hold a reference.
    pub fn clear(&mut self) {
        self.stores.clear();
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.stores.iter().map(|s| s.name.as_str())
    }
    /// `RuntimeAPI.state_stores()`: every store name, sorted.
    pub fn sorted_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.names().map(str::to_string).collect();
        v.sort_by(|a, b| fio_json::py_str_cmp(a, b));
        v
    }
}

/// The result of one write: `(ok, changed, stored)`.
#[derive(Clone, Debug, PartialEq)]
pub struct WriteResult {
    pub ok: bool,
    pub changed: bool,
    /// The typed value now in the store; `None` for a refused write except
    /// for a refused arithmetic, which reports the value it left alone.
    pub stored: Option<StateValue>,
    /// Set where the Python *raises* instead of returning (a `capacity`
    /// property of `inf`: `int(inf)` is an `OverflowError` the property does
    /// not catch). Nothing was written; an I/O handler fails, firing nothing.
    pub raised: Option<String>,
}

impl WriteResult {
    pub fn refused() -> Self {
        WriteResult { ok: false, changed: false, stored: None, raised: None }
    }
    fn accepted(changed: bool, stored: StateValue) -> Self {
        WriteResult { ok: true, changed, stored: Some(stored), raised: None }
    }
    fn overflow() -> Self {
        WriteResult { raised: Some(CAPACITY_OVERFLOW.into()), ..Self::refused() }
    }
    /// `Err` for a write that raised, for `?` in a handler.
    pub fn checked(self) -> Result<WriteResult, String> {
        match self.raised {
            Some(e) => Err(e),
            None => Ok(self),
        }
    }
}

const CAPACITY_OVERFLOW: &str = "cannot convert float infinity to integer";

/// Set a new LogicState's default properties, as its constructor does
/// (after `Thing.__init__` has given it a `name`): `type`, `store_name`
/// (defaulting to the name) and `initial_data`.
pub fn apply_logic_state_defaults(props: &mut Map) {
    props.insert("type", Value::Str("logic_state".into()));
    if !props.contains_key("store_name") {
        let name = props.get("name").cloned().unwrap_or(Value::Str(String::new()));
        props.insert("store_name", name);
    }
    if !props.contains_key("initial_data") {
        props.insert("initial_data", Value::Object(Map::new()));
    }
}

/// `LogicState.object_key(entity_id, key)`.
pub fn object_key(entity_id: &str, key: &str) -> String {
    format!("{}{}/{}", OBJECT_KEY_PREFIX, entity_id, py_strip(key))
}

/// `LogicState.capacity` from a property bag. `None` where the Python
/// raises past its `except (TypeError, ValueError)` -- `int(inf)` is an
/// `OverflowError` -- which callers treat as a failed handler.
pub fn capacity_of(props: &Map) -> Option<usize> {
    let Some(raw) = props.get("capacity") else { return Some(MAX_PAIRS) };
    match py_int_of(raw) {
        Ok(PyInt::Small(n)) => Some(if n < 1 { 1 } else { n.min(usize::MAX as i128) as usize }),
        Ok(PyInt::Huge(neg)) => Some(if neg { 1 } else { usize::MAX }),
        Err(true) => None,
        Err(false) => Some(MAX_PAIRS),
    }
}

/// `LogicState.store_name` from a property bag.
pub fn store_name_of(props: &Map) -> String {
    match props.get("store_name") {
        None => String::new(),
        Some(v) if !v.truthy() => String::new(),
        Some(v) => py_str(v),
    }
}

/// A LogicState entity: its properties, its runtime data and the registry.
pub struct LogicStateMut<'a> {
    pub props: &'a Map,
    pub data: &'a mut StateMap,
    pub registry: &'a mut StoreRegistry,
}

impl<'a> LogicStateMut<'a> {
    pub fn new(props: &'a Map, data: &'a mut StateMap, registry: &'a mut StoreRegistry) -> Self {
        LogicStateMut { props, data, registry }
    }

    pub fn capacity(&self) -> Option<usize> {
        capacity_of(self.props)
    }
    pub fn store_name(&self) -> String {
        store_name_of(self.props)
    }

    /// `_sync_from_persistent`: the registry's values, else `initial_data`.
    pub fn sync_from_persistent(&mut self) {
        let name = self.store_name();
        if !name.is_empty() {
            if let Some(stored) = self.registry.get(&name) {
                *self.data = load_state_map(stored);
                return;
            }
        }
        let initial = self.props.get("initial_data").cloned().unwrap_or(Value::Object(Map::new()));
        *self.data = load_store(&initial);
    }

    /// `_sync_to_persistent`: copy the runtime values into the registry.
    pub fn sync_to_persistent(&mut self) {
        let name = self.store_name();
        if !name.is_empty() {
            self.registry.set(&name, self.data.clone());
        }
    }

    // -- reading -----------------------------------------------------------

    /// `get_value(key)`: `None` where the Python returns its default.
    pub fn get_value(&self, key: &str) -> Option<&StateValue> {
        self.data.get(py_strip(key))
    }
    /// `get_value(key)` with the default `MISSING` sentinel.
    pub fn get_value_or_missing(&self, key: &str) -> StateValue {
        self.get_value(key).cloned().unwrap_or_else(|| StateValue::Str(MISSING.into()))
    }
    pub fn has_key(&self, key: &str) -> bool {
        self.data.contains_key(py_strip(key))
    }
    pub fn value_type(&self, key: &str) -> &'static str {
        match self.get_value(key) {
            None => "null",
            Some(v) => type_of(v),
        }
    }
    pub fn get_all_pairs(&self) -> StateMap {
        self.data.clone()
    }
    pub fn get_pair_count(&self) -> usize {
        self.data.len()
    }

    // -- writing -----------------------------------------------------------

    /// `apply_value(key, value, value_type)`.
    pub fn apply_value(&mut self, key: &str, value: &StateValue, value_type: Option<&str>) -> WriteResult {
        let key = py_strip(key).to_string();
        if key.is_empty() {
            return WriteResult::refused();
        }
        let typed = match value_type {
            Some(t) if !t.is_empty() => match coerce(value, t) {
                Some(v) => v,
                None => return WriteResult::refused(),
            },
            _ => parse(value),
        };
        let existed = self.data.contains_key(&key);
        if !existed {
            match self.capacity() {
                Some(cap) if self.data.len() >= cap => return WriteResult::refused(),
                Some(_) => {}
                None => return WriteResult::overflow(),
            }
        }
        let changed = match self.data.get(&key) {
            None => true,
            Some(prev) => !same_value(prev, &typed),
        };
        self.data.insert(key, typed.clone());
        if changed {
            self.sync_to_persistent();
        }
        WriteResult::accepted(changed, typed)
    }

    /// `set_value(key, value, value_type)`.
    pub fn set_value(&mut self, key: &str, value: impl Into<StateValue>, value_type: Option<&str>) -> bool {
        self.apply_value(key, &value.into(), value_type).ok
    }

    pub fn clear_key(&mut self, key: &str) -> bool {
        let key = py_strip(key);
        if self.data.remove(key).is_some() {
            self.sync_to_persistent();
            true
        } else {
            false
        }
    }

    pub fn clear_all(&mut self) {
        self.data.clear();
        self.sync_to_persistent();
    }

    /// `copy_from(other_store_name)`: `Ok(false)` when there is no such
    /// store; `Err` where the Python raises (see [`WriteResult::raised`]).
    pub fn copy_from(&mut self, other: &str) -> Result<bool, String> {
        let Some(source) = self.registry.get(other) else { return Ok(false) };
        let source = load_state_map(source);
        let capacity = self.capacity().ok_or_else(|| CAPACITY_OVERFLOW.to_string())?;
        for (k, v) in source.iter() {
            if self.data.len() >= capacity && !self.data.contains_key(k) {
                break;
            }
            self.data.insert(k, v.clone());
        }
        self.sync_to_persistent();
        Ok(true)
    }

    /// `copy_value(source_key, dest_key, source_store)`.
    pub fn copy_value(&mut self, source_key: &str, dest_key: &str, source_store: Option<&str>) -> WriteResult {
        let source_key = py_strip(source_key);
        let value = match source_store {
            Some(store) if !store.is_empty() => {
                let Some(data) = self.registry.get(store) else { return WriteResult::refused() };
                match data.get(source_key) {
                    Some(v) => values::json_safe(v),
                    None => return WriteResult::refused(),
                }
            }
            _ => match self.data.get(source_key) {
                Some(v) => v.clone(),
                None => return WriteResult::refused(),
            },
        };
        self.apply_value(dest_key, &value, None)
    }

    // -- arithmetic --------------------------------------------------------

    /// `arithmetic(key, operation, operand)`; the operand is
    /// `to_number(operand)` (see [`values::to_number`]).
    pub fn arithmetic(&mut self, key: &str, operation: &str, operand: Num) -> WriteResult {
        let key = py_strip(key).to_string();
        if key.is_empty() {
            return WriteResult::refused();
        }
        let current = self.data.get(&key).cloned().unwrap_or(StateValue::Int(0));
        match arithmetic_num(&current, operation, operand) {
            Ok(new_value) => self.apply_value(&key, &new_value, None),
            Err(()) => WriteResult { stored: Some(current), ..WriteResult::refused() },
        }
    }

    /// `clamp(key, low, high)`.
    pub fn clamp(&mut self, key: &str, low: &StateValue, high: &StateValue) -> WriteResult {
        let key = py_strip(key).to_string();
        if key.is_empty() {
            return WriteResult::refused();
        }
        let current = self.data.get(&key).cloned().unwrap_or(StateValue::Int(0));
        let v = values::clamp(&current, low, high);
        self.apply_value(&key, &v, None)
    }

    /// `toggle(key)`.
    pub fn toggle(&mut self, key: &str) -> WriteResult {
        let key = py_strip(key).to_string();
        if key.is_empty() {
            return WriteResult::refused();
        }
        let v = toggled(self.data.get(&key));
        self.apply_value(&key, &StateValue::Bool(v), None)
    }

    /// `increment(key, amount)`: the new value (or the untouched one when
    /// refused; `0` for a blank key).
    pub fn increment(&mut self, key: &str, amount: Num) -> StateValue {
        self.arithmetic(key, "add", amount).stored.unwrap_or(StateValue::Int(0))
    }

    /// `decrement(key, amount)`: `increment(key, -to_number(amount, 1))`.
    pub fn decrement(&mut self, key: &str, amount: &StateValue) -> StateValue {
        let n = values::to_number(amount, Num::Int(1)).negated();
        self.increment(key, n)
    }

    // -- queries -----------------------------------------------------------

    /// `compare(key, operator, expected)`: `(found, result)`.
    pub fn compare(&self, key: &str, operator: &str, expected: &StateValue) -> (bool, bool) {
        let key = py_strip(key);
        match self.data.get(key) {
            None => (false, false),
            Some(actual) => (true, values::compare(actual, &parse(expected), operator)),
        }
    }

    // -- object-local state ------------------------------------------------

    pub fn set_object_value(&mut self, entity_id: &str, key: &str, value: &StateValue, value_type: Option<&str>) -> WriteResult {
        if entity_id.is_empty() {
            return WriteResult::refused();
        }
        self.apply_value(&object_key(entity_id, key), value, value_type)
    }

    pub fn get_object_value(&self, entity_id: &str, key: &str) -> Option<&StateValue> {
        if entity_id.is_empty() {
            return None;
        }
        self.get_value(&object_key(entity_id, key))
    }

    pub fn clear_object_state(&mut self, entity_id: &str) -> usize {
        if entity_id.is_empty() {
            return 0;
        }
        let prefix = format!("{}{}/", OBJECT_KEY_PREFIX, entity_id);
        let before = self.data.len();
        self.data.retain(|k, _| !k.starts_with(&prefix));
        let doomed = before - self.data.len();
        if doomed > 0 {
            self.sync_to_persistent();
        }
        doomed
    }

    // -- serialisation -----------------------------------------------------

    /// The `runtime_data` member `to_dict` adds to the entity record (after
    /// syncing the registry, as `to_dict` does).
    pub fn to_runtime_data(&mut self) -> Map {
        self.sync_to_persistent();
        save_store(self.data)
    }

    /// What `from_dict` does with a record's `runtime_data`.
    pub fn restore_from_record(&mut self, record: &Map) {
        match record.get("runtime_data") {
            Some(Value::Object(_)) => {
                *self.data = load_store(record.get("runtime_data").unwrap());
                self.sync_to_persistent();
            }
            _ => self.sync_from_persistent(),
        }
    }
}

/// `LogicState.reset_stores(things)`: forget every store, then put each of
/// *things* back to its authored `initial_data`.
pub fn reset_stores<'a>(registry: &mut StoreRegistry, things: impl IntoIterator<Item = (&'a Map, &'a mut StateMap)>) {
    registry.clear();
    for (props, data) in things {
        let mut s = LogicStateMut::new(props, data, registry);
        s.sync_from_persistent();
        s.sync_to_persistent();
    }
}

/// `plugins.api.GlobalStore`: the same registry, speaking strings.
pub struct GlobalStore<'a> {
    pub registry: &'a mut StoreRegistry,
}

impl<'a> GlobalStore<'a> {
    fn as_text(v: &StateValue) -> Option<String> {
        match v {
            StateValue::Null => None,
            other => Some(format_value(other)),
        }
    }
    /// `get(key, default, store)`: `Ok(None)` for a stored `None`.
    pub fn get(&self, key: &str, store: &str) -> Option<Option<String>> {
        self.registry.get(store)?.get(key).map(Self::as_text)
    }
    /// `set(key, value, store)` stores `str(value)`; pass the text.
    pub fn set(&mut self, key: &str, text: &str, store: &str) {
        self.registry.entry(store).insert(key, StateValue::Str(text.to_string()));
    }
    pub fn delete(&mut self, key: &str, store: &str) -> bool {
        match self.registry.get_mut(store) {
            Some(d) => d.remove(key).is_some(),
            None => false,
        }
    }
    pub fn all(&self, store: &str) -> Vec<(String, Option<String>)> {
        match self.registry.get(store) {
            Some(d) => d.iter().map(|(k, v)| (k.to_string(), Self::as_text(v))).collect(),
            None => Vec::new(),
        }
    }
    pub fn keys(&self, store: &str) -> Vec<String> {
        match self.registry.get(store) {
            Some(d) => d.keys().map(str::to_string).collect(),
            None => Vec::new(),
        }
    }
}

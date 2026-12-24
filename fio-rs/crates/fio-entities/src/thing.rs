//! A placed entity (`editor.things.Thing` instance): its class, `pos`,
//! ordered `properties`, I/O connections and the per-class extras the
//! Python keeps as attributes.

use crate::class::{heal_legacy_strings, ClassInfo};
use crate::io::OutputConnection;
use crate::naming::IdGen;
use crate::pyval::{py_float, py_str};
use fio_json::{Map, Value};
use fio_logic::values::{save_store, StateMap};
use fio_logic::StoreRegistry;
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Thing {
    pub class: Arc<ClassInfo>,
    /// As the Python holds it: a list, normally of three numbers (ints stay
    /// ints until something assigns floats).
    pub pos: Value,
    /// Every property except `_io_connections`, in Python dict order.
    pub properties: Map,
    pub io_connections: Vec<OutputConnection>,
    /// `_legacy_model`: read from an old `model` record (for
    /// [`crate::io::retarget_legacy_model_inputs`]).
    pub legacy_model: bool,
    /// LogicState `_runtime_data` (`None` for other classes).
    pub runtime_data: Option<StateMap>,
    pub(crate) unresolved_record: Option<Map>,
    /// Properties that are Python tuples in memory: (key, the list they are
    /// held as, their `str()`, which is what `to_dict` writes).
    pub(crate) tuples: Vec<(String, Value, String)>,
}

impl Thing {
    pub fn class_name(&self) -> &str {
        self.class.name()
    }
    /// `isinstance(self, <class named name>)`.
    pub fn is_a(&self, name: &str) -> bool {
        self.class.is_a(name)
    }
    pub fn name(&self) -> Option<&Value> {
        self.properties.get("name")
    }
    pub fn id(&self) -> Option<&Value> {
        self.properties.get("id")
    }
    /// `properties['type']`.
    pub fn type_token(&self) -> Option<&str> {
        self.properties.get("type").and_then(Value::as_str)
    }
    /// The preserved record of an `UnresolvedThing`.
    pub fn unresolved_record(&self) -> Option<&Map> {
        self.unresolved_record.as_ref()
    }
    /// `UnresolvedThing.unresolved_type`.
    pub fn unresolved_type(&self) -> Option<&Value> {
        self.unresolved_record.as_ref().and_then(|r| r.get("type"))
    }
    pub fn set_property(&mut self, key: &str, value: Value) {
        self.tuples.retain(|(k, _, _)| k != key);
        self.properties.insert(key, value);
    }
    /// `pos` as `[f64; 3]` when it is a list of three numbers.
    pub fn pos_vec3(&self) -> Option<fio_math::DVec3> {
        self.pos.as_vec3().map(fio_math::DVec3::from_array)
    }

    /// `Thing.to_dict` (the base implementation; `super().to_dict()`).
    pub fn base_to_dict(&self) -> Value {
        let (mut props, tuples) = heal_legacy_strings(&self.class.defaults, &self.properties);
        // In place (keys and order are the properties'): only a tuple's
        // value is replaced.
        if !tuples.is_empty() || !self.tuples.is_empty() {
            for (k, v) in props.iter_mut() {
                // A string healed into a tuple now, or a tuple held since
                // load (unchanged since), is written as its str().
                if let Some((_, _, repr)) = tuples.iter().find(|(tk, _, _)| tk == k) {
                    *v = Value::Str(repr.clone());
                } else if let Some((_, held, repr)) = self.tuples.iter().find(|(tk, _, _)| tk == k)
                {
                    if self.properties.get(k) == Some(held) {
                        *v = Value::Str(repr.clone());
                    }
                }
            }
        }
        let mut out = Map::new();
        out.insert(
            "type",
            self.properties.get("type").cloned().unwrap_or(Value::Null),
        );
        out.insert("pos", self.pos.clone());
        out.insert("properties", Value::Object(props));
        out.insert(
            "io_connections",
            Value::Array(
                self.io_connections
                    .iter()
                    .map(|c| Value::Object(c.to_dict()))
                    .collect(),
            ),
        );
        Value::Object(out)
    }

    /// `to_dict()`, with the class's override if it has one.
    pub fn to_dict(&self) -> Value {
        match self.class.to_dict_hook() {
            Some(f) => f(self),
            None => self.base_to_dict(),
        }
    }

    /// LogicState `_sync_to_persistent` (Python's `to_dict` does this too).
    pub fn sync_to_registry(&self, stores: &mut StoreRegistry) {
        if let Some(data) = &self.runtime_data {
            let name = crate::core_types::store_name(&self.properties);
            if !name.is_empty() {
                stores.set(&name, data.clone());
            }
        }
    }

    /// `duplicate(existing_names)`: an independent copy with a fresh id and
    /// `<name> (copy)` / `<name> (copy N)` for a name not in
    /// `existing_names`. The position becomes three floats (a `pos` that is
    /// not three numbers is kept as it is; Python raises there).
    pub fn duplicate<S: AsRef<str>>(
        &self,
        existing_names: impl IntoIterator<Item = S>,
        ids: &mut dyn IdGen,
    ) -> Thing {
        let taken: HashSet<String> = existing_names
            .into_iter()
            .map(|s| s.as_ref().to_string())
            .collect();
        self.duplicate_named(|n| taken.contains(n), ids)
    }

    /// [`Thing::duplicate`], `taken` saying which names there are.
    pub fn duplicate_named(&self, taken: impl Fn(&str) -> bool, ids: &mut dyn IdGen) -> Thing {
        let mut clone = self.clone();
        if let Value::Array(p) = &self.pos {
            if p.len() >= 3 {
                if let (Some(x), Some(y), Some(z)) =
                    (py_float(&p[0]), py_float(&p[1]), py_float(&p[2]))
                {
                    clone.pos = Value::Array(vec![x.into(), y.into(), z.into()]);
                }
            }
        }
        clone.set_property("id", Value::Str(ids.new_id()));
        if let Some(base) = self.properties.get("name").filter(|v| v.truthy()) {
            let base = py_str(base);
            let mut name = format!("{base} (copy)");
            let mut counter = 2;
            while taken(&name) {
                name = format!("{base} (copy {counter})");
                counter += 1;
            }
            clone.set_property("name", Value::Str(name));
        }
        if let Some(hook) = clone.class.duplicate_hook() {
            hook(&mut clone);
        }
        clone
    }
}

/// `LogicState.to_dict`: the base result plus `runtime_data` (sorted keys).
pub(crate) fn logic_state_to_dict(t: &Thing) -> Value {
    let mut out = t.base_to_dict();
    let data = t.runtime_data.clone().unwrap_or_default();
    if let Value::Object(m) = &mut out {
        m.insert("runtime_data", Value::Object(save_store(&data)));
    }
    out
}

/// `UnresolvedThing.to_dict`: the preserved record, with `pos` (as floats)
/// and `brush_group` following edits.
pub(crate) fn unresolved_to_dict(t: &Thing) -> Value {
    let mut data = t.unresolved_record.clone().unwrap_or_default();
    let pos = match &t.pos {
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|v| py_float(v).map(Value::Float).unwrap_or_else(|| v.clone()))
                .collect(),
        ),
        other => other.clone(),
    };
    data.insert("pos", pos);
    let group = t
        .properties
        .get("brush_group")
        .filter(|v| v.truthy())
        .cloned();
    let props_is_dict = matches!(data.get("properties"), Some(Value::Object(_)));
    let has_key = props_is_dict
        && data
            .get("properties")
            .and_then(|p| p.get("brush_group"))
            .is_some();
    if group.is_some() || has_key {
        if !props_is_dict {
            data.insert("properties", Value::Object(Map::new()));
        }
        let props = data
            .get_mut("properties")
            .and_then(Value::as_object_mut)
            .unwrap();
        match group {
            Some(g) => {
                props.insert("brush_group", g);
            }
            None => {
                props.remove("brush_group");
            }
        }
    }
    Value::Object(data)
}

/// `UnresolvedThing.duplicate`: the copy's identity goes into its record.
pub(crate) fn unresolved_after_duplicate(t: &mut Thing) {
    let id = t.properties.get("id").cloned().unwrap_or(Value::Null);
    let name = t.properties.get("name").cloned().unwrap_or(Value::Null);
    let record = t.unresolved_record.get_or_insert_with(Map::new);
    let props = record.entry_or_insert_with("properties", || Value::Object(Map::new()));
    if let Value::Object(p) = props {
        p.insert("id", id);
        p.insert("name", name);
    }
}

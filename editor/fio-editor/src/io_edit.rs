//! The property editor's I/O tab, as editor operations
//! (`editor/io_editor_widget.py`'s `IOEditorWidget` and
//! `IOConnectionDialog`).
//!
//! A connection lives on its source: a brush's map record carries it as
//! `io_connections` (Python's `brush['_io_connections']`, written back by
//! `_serialize_brushes` as the record's last key and only when non-empty);
//! an entity's record as its `io_connections` list. Each element is an
//! `OutputConnection.to_dict()`: `output, target, input, parameter, delay,
//! fire_once` and, when it has one, `target_id`, the stable UUID the
//! runtime resolves first, so renaming the target never breaks the wire.

use crate::editor::Editor;
use fio_json::Value;
use fio_world::ObjectRef;

impl Editor {
    /// `object`'s output connections as its record holds them, in order
    /// (`get_connections(entity)`).
    pub fn connections_of(&self, object: ObjectRef) -> Vec<Value> {
        let w = &self.world;
        match object {
            ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.io[r].clone()).unwrap_or_default(),
            ObjectRef::Brush(h) => w
                .brushes
                .row(h)
                .and_then(|r| {
                    let rec = &w.brushes.records[r];
                    rec.get("io_connections").or_else(|| rec.get("_io_connections")).and_then(Value::as_array).cloned()
                })
                .unwrap_or_default(),
        }
    }

    /// The I/O tab's Add / Edit / Remove / Copy (`_add_connection`,
    /// `_edit_selected`, `_remove_selected`, `_copy_selected`, each followed
    /// by `PropertyEditor._on_io_connections_changed`'s `save_state`):
    /// `object`'s connections become `connections`, as one step named
    /// `label`.
    ///
    /// `name_target` is a target picked from the dialog's drop-down
    /// (`IOConnectionDialog._set_target_from_entity`) with the name the
    /// field showed for it: an unnamed target gets that name
    /// (`_ensure_entity_named`), and a target without a UUID gets one
    /// (`_ensure_entity_id`), which every connection naming it without an
    /// id then stores as its `target_id`. Both are part of the same step.
    ///
    /// A brush with no connections left loses the key (Python writes
    /// `io_connections` only when the list is non-empty); otherwise the
    /// list is its record's last key, as Python writes it.
    pub fn edit_connections(
        &mut self,
        object: ObjectRef,
        label: &str,
        connections: Vec<Value>,
        name_target: Option<(ObjectRef, String)>,
    ) -> bool {
        self.begin(label);
        let mut connections = connections;
        let mut changed = false;
        if let Some((target, name)) = name_target {
            changed |= self.ensure_named(target, &name, &mut connections);
        }
        changed |= match object {
            ObjectRef::Brush(h) => self.edit_brush(h, |rec| {
                rec.remove("_io_connections");
                rec.remove("io_connections");
                if !connections.is_empty() {
                    rec.insert("io_connections", Value::Array(connections));
                }
            }),
            ObjectRef::Thing(h) => self.edit_thing(h, |rec| {
                rec.insert("io_connections", Value::Array(connections));
            }),
        };
        self.commit();
        changed
    }

    /// `_ensure_entity_named(entity)` and `_ensure_entity_id(entity)` for
    /// a picked target; a new id is written into the connections that name
    /// it by `name` and carry no id.
    fn ensure_named(&mut self, target: ObjectRef, name: &str, connections: &mut [Value]) -> bool {
        let text = |m: &fio_json::Map, k: &str| match m.get(k) {
            Some(Value::Str(s)) => s.clone(),
            Some(v) if v.truthy() => fio_entities::pyval::py_str(v),
            _ => String::new(),
        };
        let held = match target {
            ObjectRef::Brush(h) => self.world.brushes.record(h).map(|r| (text(r, "name"), text(r, "id"))),
            ObjectRef::Thing(h) => self.world.things.row(h).map(|r| {
                let p = &self.world.things.props[r];
                (text(p, "name"), text(p, "id"))
            }),
        };
        let Some((own_name, own_id)) = held else { return false };
        let set_name = own_name.is_empty() && !name.is_empty();
        let new_id = own_id.is_empty().then(|| self.cx.ids.new_id());
        if !set_name && new_id.is_none() {
            return false;
        }
        let write = |m: &mut fio_json::Map| {
            if set_name {
                m.insert("name", Value::Str(name.to_string()));
            }
            if let Some(id) = &new_id {
                m.insert("id", Value::Str(id.clone()));
            }
        };
        let changed = match target {
            ObjectRef::Brush(h) => self.edit_brush(h, write),
            ObjectRef::Thing(h) => self.edit_thing(h, |rec| {
                if let Some(Value::Object(p)) = rec.get_mut("properties") {
                    write(p);
                }
            }),
        };
        if let Some(id) = new_id {
            let shown = if set_name { name.to_string() } else { own_name };
            for c in connections.iter_mut() {
                let Value::Object(m) = c else { continue };
                let names_it = matches!(m.get("target"), Some(Value::Str(t)) if *t == shown);
                if names_it && !m.get("target_id").is_some_and(Value::truthy) {
                    m.insert("target_id", Value::Str(id.clone()));
                }
            }
        }
        changed
    }
}

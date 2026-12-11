//! `engine/io_groups.py`: groups as I/O targets.
//!
//! A connection may name a *visgroup* (by its UUID, which it stores as its
//! `target_id`, or by name) or a *brush group* (brushes and entities sharing
//! a `brush_group` name). Every member receives the input, brushes first,
//! then entities, each in scene order. Resolution order (in
//! [`crate::IoManager::execute_input`]): entity id, group id, entity name,
//! group name -- a group never shadows an entity.

use fio_json::{Map, Value};

use crate::manager::EntityRef;
use crate::pystr::{py_str, py_strip};

/// `engine.logic_groups.GROUP_KEY`.
pub const GROUP_KEY: &str = "brush_group";

/// One user visgroup (`engine.view_filters`): its UUID, name and member ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Visgroup {
    pub id: String,
    pub name: String,
    pub ids: Vec<String>,
}

/// What group membership reads: the visgroups and the scene, in order.
#[derive(Clone, Copy)]
pub struct GroupScene<'a> {
    pub visgroups: &'a [Visgroup],
    pub brushes: &'a [(EntityRef, &'a Map)],
    pub things: &'a [(EntityRef, &'a Map)],
}

fn stripped(props: &Map, key: &str) -> String {
    match props.get(key) {
        Some(v) if v.truthy() => py_strip(&py_str(v)).to_string(),
        _ => String::new(),
    }
}
fn id_text(props: &Map) -> String {
    match props.get("id") {
        Some(v) if v.truthy() => py_str(v),
        _ => String::new(),
    }
}

impl<'a> GroupScene<'a> {
    /// `group_names(state)`: visgroups first, without repeats.
    pub fn group_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for g in self.visgroups {
            if !g.name.is_empty() && !names.contains(&g.name) {
                names.push(g.name.clone());
            }
        }
        for (_, b) in self.brushes {
            let n = stripped(b, GROUP_KEY);
            if !n.is_empty() && !names.contains(&n) {
                names.push(n);
            }
        }
        names
    }

    /// `groups(state)`: `(id, name)`, brush groups with id `""`.
    pub fn groups(&self) -> Vec<(String, String)> {
        let mut found: Vec<(String, String)> =
            self.visgroups.iter().filter(|g| !g.name.is_empty()).map(|g| (g.id.clone(), g.name.clone())).collect();
        let named: Vec<String> = found.iter().map(|(_, n)| n.clone()).collect();
        for n in self.group_names() {
            if !named.contains(&n) {
                found.push((String::new(), n));
            }
        }
        found
    }

    /// `group_name_of(state, group_id)`.
    pub fn group_name_of(&self, group_id: &str) -> String {
        self.visgroups
            .iter()
            .find(|g| !group_id.is_empty() && g.id == group_id)
            .map(|g| g.name.clone())
            .unwrap_or_default()
    }

    /// `group_id_of(state, name)`.
    pub fn group_id_of(&self, name: &str) -> String {
        self.visgroups.iter().find(|g| g.name == name).map(|g| g.id.clone()).unwrap_or_default()
    }

    /// `group_members_by_id(state, group_id)`.
    pub fn members_by_id(&self, group_id: &str) -> Option<Vec<EntityRef>> {
        if group_id.is_empty() {
            return None;
        }
        let g = self.visgroups.iter().find(|g| g.id == group_id)?;
        Some(self.members(&g.ids, None))
    }

    /// `group_members(state, name)`.
    pub fn members_by_name(&self, name: &str) -> Option<Vec<EntityRef>> {
        let name = py_strip(name);
        if name.is_empty() {
            return None;
        }
        let mut ids: Vec<String> = Vec::new();
        let mut found = false;
        for g in self.visgroups {
            if g.name == name {
                found = true;
                ids.extend(g.ids.iter().cloned());
            }
        }
        if !found {
            found = self.brushes.iter().any(|(_, b)| stripped(b, GROUP_KEY) == name);
        }
        if !found {
            found = self.things.iter().any(|(_, t)| stripped(t, GROUP_KEY) == name);
        }
        if found {
            Some(self.members(&ids, Some(name)))
        } else {
            None
        }
    }

    /// `resolve_group(state, name, group_id)`.
    pub fn resolve(&self, name: &str, group_id: &str) -> Option<Vec<EntityRef>> {
        self.members_by_id(group_id).or_else(|| self.members_by_name(name))
    }

    fn members(&self, ids: &[String], brush_group: Option<&str>) -> Vec<EntityRef> {
        let mut out = Vec::new();
        let in_ids = |p: &Map| !ids.is_empty() && ids.contains(&id_text(p));
        let in_group = |p: &Map| matches!(brush_group, Some(g) if !g.is_empty() && stripped(p, GROUP_KEY) == g);
        for (e, b) in self.brushes {
            if in_group(b) || in_ids(b) {
                out.push(*e);
            }
        }
        if !ids.is_empty() || brush_group.is_some_and(|g| !g.is_empty()) {
            for (e, t) in self.things {
                if in_group(t) || in_ids(t) {
                    out.push(*e);
                }
            }
        }
        out
    }
}

/// Read a map's saved `visgroups` list (`ViewFilters.load_level_data`'s
/// shape: `{"id", "name", "ids"}`).
pub fn visgroups_from_json(v: &Value) -> Vec<Visgroup> {
    let Some(list) = v.as_array() else { return Vec::new() };
    list.iter()
        .filter_map(|g| {
            let m = g.as_object()?;
            Some(Visgroup {
                id: m.get("id").map(py_str).unwrap_or_default(),
                name: m.get("name").map(py_str).unwrap_or_default(),
                ids: m.get("ids").and_then(Value::as_array).map(|a| a.iter().map(py_str).collect()).unwrap_or_default(),
            })
        })
        .collect()
}

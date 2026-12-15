//! Brush groups as the Visgroups window lists them (`editor/brush_groups.py`):
//! every brush or entity carrying the same `brush_group` name, the key on a
//! brush record itself and in an entity's properties.

use fio_editor::Command;
use fio_json::Value;
use fio_world::{ObjectRef, World};

pub const GROUP_KEY: &str = "brush_group";

/// Each group's colour, by order of appearance (`PALETTE`).
pub const PALETTE: [[u8; 3]; 12] = [
    [0x4F, 0xC3, 0xF7],
    [0x81, 0xC7, 0x84],
    [0xBA, 0x68, 0xC8],
    [0xFF, 0xD5, 0x4F],
    [0xF0, 0x62, 0x92],
    [0x4D, 0xB6, 0xAC],
    [0x95, 0x75, 0xCD],
    [0xAE, 0xD5, 0x81],
    [0xFF, 0x8A, 0x65],
    [0x79, 0x86, 0xCB],
    [0xE5, 0x73, 0x73],
    [0x4D, 0xD0, 0xE1],
];

fn name_in(v: Option<&Value>) -> String {
    v.filter(|v| v.truthy()).map(fio_logic::pystr::py_str).unwrap_or_default().trim().to_string()
}

/// `group_of(obj)`: the group `o` is in, or `""`.
pub fn group_of(w: &World, o: ObjectRef) -> String {
    match o {
        ObjectRef::Brush(h) => w.brushes.row(h).map(|r| name_in(w.brushes.records[r].get(GROUP_KEY))),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| name_in(w.things.props[r].get(GROUP_KEY))),
    }
    .unwrap_or_default()
}

/// `groups(scene_objects(state))`: `(name, members)` in the order the groups
/// first appear, brushes before entities.
pub fn groups(w: &World) -> Vec<(String, Vec<ObjectRef>)> {
    let mut out: Vec<(String, Vec<ObjectRef>)> = Vec::new();
    let every = (0..w.brushes.len())
        .map(|r| (ObjectRef::Brush(w.brushes.handle(r)), w.brushes.records[r].get(GROUP_KEY)))
        .chain((0..w.things.len()).map(|r| (ObjectRef::Thing(w.things.handle(r)), w.things.props[r].get(GROUP_KEY))));
    for (o, v) in every {
        let name = name_in(v);
        if name.is_empty() {
            continue;
        }
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, m)) => m.push(o),
            None => out.push((name, vec![o])),
        }
    }
    out
}

/// `set_group(objects, name)` as one undo step: `""` takes them out of any
/// group. `None` when nothing would change.
pub fn set_group(w: &World, objects: &[ObjectRef], name: &str, label: &str) -> Option<Command> {
    let name = name.trim();
    let mut commands = Vec::new();
    for &o in objects {
        let (map, row) = match o {
            ObjectRef::Brush(h) => match w.brushes.row(h) {
                Some(r) => (&w.brushes.records[r], r),
                None => continue,
            },
            ObjectRef::Thing(h) => match w.things.row(h) {
                Some(r) => (&w.things.props[r], r),
                None => continue,
            },
        };
        let mut m = map.clone();
        if name.is_empty() {
            if m.remove(GROUP_KEY).is_none() {
                continue;
            }
        } else {
            if m.get(GROUP_KEY).and_then(Value::as_str) == Some(name) {
                continue;
            }
            m.insert(GROUP_KEY, Value::from(name));
        }
        commands.push(match o {
            ObjectRef::Brush(_) => Command::SetBrushRecord { brush: w.brushes.handle(row), label: label.into(), record: m },
            ObjectRef::Thing(_) => Command::SetThingProps { thing: w.things.handle(row), label: label.into(), props: m },
        });
    }
    (!commands.is_empty()).then(|| Command::Together { label: label.into(), commands })
}

/// `rename(old, new)`: a name already in use merges the two groups; a blank
/// or unchanged name does nothing.
pub fn rename(w: &World, old: &str, new: &str) -> Option<Command> {
    let new = new.trim();
    if new.is_empty() || new == old {
        return None;
    }
    let members = groups(w).into_iter().find(|(n, _)| n == old)?.1;
    set_group(w, &members, new, "Rename Group")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_rename_and_ungroup_as_python() {
        let text = r#"{"brushes":[
            {"id":"b0","pos":[0,0,0],"size":[64,64,64]},
            {"id":"b1","pos":[0,0,0],"size":[64,64,64],"brush_group":"Lift"},
            {"id":"b2","pos":[0,0,0],"size":[64,64,64],"brush_group":" Door "}],
          "things":[{"type":"Light","pos":[0,0,0],"properties":{"id":"t0","brush_group":"Lift"}}]}"#;
        let doc = fio_json::parse(text).unwrap();
        let mut ed = fio_editor::Editor::load_doc(&doc, fio_editor::default_registry(None), fio_entities::EntityContext::deterministic(), || "2026-01-01T00:00:00".into()).unwrap();
        let w = &ed.world;
        let g = groups(w);
        assert_eq!(g.iter().map(|(n, m)| (n.as_str(), m.len())).collect::<Vec<_>>(), [("Lift", 2), ("Door", 1)]);
        assert_eq!(group_of(w, g[0].1[1]), "Lift");

        // Renaming onto a name in use merges.
        let c = rename(w, "Door", "Lift").unwrap();
        assert!(rename(w, "Door", "  ").is_none() && rename(w, "Door", "Door").is_none());
        ed.apply(&c);
        assert_eq!(groups(&ed.world).iter().map(|(n, m)| (n.clone(), m.len())).collect::<Vec<_>>(), [("Lift".to_string(), 3)]);

        // Ungroup: the key goes, in one undo step.
        let members = groups(&ed.world)[0].1.clone();
        let c = set_group(&ed.world, &members, "", "Ungroup").unwrap();
        ed.apply(&c);
        assert!(groups(&ed.world).is_empty());
        assert!(ed.world.brushes.records[1].get(GROUP_KEY).is_none());
        ed.undo();
        assert_eq!(groups(&ed.world)[0].1.len(), 3);
    }
}

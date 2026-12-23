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
    v.filter(|v| v.truthy())
        .map(fio_logic::pystr::py_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// `group_of(obj)`: the group `o` is in, or `""`.
pub fn group_of(w: &World, o: ObjectRef) -> String {
    match o {
        ObjectRef::Brush(h) => w
            .brushes
            .row(h)
            .map(|r| name_in(w.brushes.records[r].get(GROUP_KEY))),
        ObjectRef::Thing(h) => w
            .things
            .row(h)
            .map(|r| name_in(w.things.props[r].get(GROUP_KEY))),
    }
    .unwrap_or_default()
}

/// `groups(scene_objects(state))`: `(name, members)` in the order the groups
/// first appear, brushes before entities.
pub fn groups(w: &World) -> Vec<(String, Vec<ObjectRef>)> {
    let mut out: Vec<(String, Vec<ObjectRef>)> = Vec::new();
    let every = (0..w.brushes.len())
        .map(|r| {
            (
                ObjectRef::Brush(w.brushes.handle(r)),
                w.brushes.records[r].get(GROUP_KEY),
            )
        })
        .chain((0..w.things.len()).map(|r| {
            (
                ObjectRef::Thing(w.things.handle(r)),
                w.things.props[r].get(GROUP_KEY),
            )
        }));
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
            ObjectRef::Brush(_) => Command::SetBrushRecord {
                brush: w.brushes.handle(row),
                label: label.into(),
                record: m,
            },
            ObjectRef::Thing(_) => Command::SetThingProps {
                thing: w.things.handle(row),
                label: label.into(),
                props: m,
            },
        });
    }
    (!commands.is_empty()).then(|| Command::Together {
        label: label.into(),
        commands,
    })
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

/// `MAX_MOVERS_MESSAGE`: a group moves as one body in Play, carried by its
/// one mover or door.
pub const MAX_MOVERS_MESSAGE: &str = "Maximum of 1 mover per group";

/// `members(scene_objects(state), name)`.
pub fn members(w: &World, name: &str) -> Vec<ObjectRef> {
    if name.is_empty() {
        return Vec::new();
    }
    groups(w)
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, m)| m)
        .unwrap_or_default()
}

/// `is_mover(brush)`: a brush that moves by itself in Play (a mover or a
/// door); an entity never is.
pub fn is_mover(w: &World, o: ObjectRef) -> bool {
    match o {
        ObjectRef::Brush(h) => w.brushes.record(h).is_some_and(|r| {
            r.get("is_mover").is_some_and(Value::truthy)
                || r.get("is_door").is_some_and(Value::truthy)
        }),
        ObjectRef::Thing(_) => false,
    }
}

/// `_second_mover_refused`: whether the brush may not become a mover or a
/// door, its group having one already.
pub fn second_mover(w: &World, o: ObjectRef) -> bool {
    let group = group_of(w, o);
    !is_mover(w, o)
        && members(w, &group)
            .iter()
            .any(|&m| m != o && is_mover(w, m))
}

/// `too_many_movers(objects)`: whether they, as one group, would hold more
/// than one mover.
pub fn too_many_movers(w: &World, objects: &[ObjectRef]) -> bool {
    let mut seen: Vec<ObjectRef> = Vec::new();
    for &o in objects {
        if !seen.contains(&o) && is_mover(w, o) {
            seen.push(o);
        }
    }
    seen.len() > 1
}

/// `unique_name(brushes, 'Group')`: `Group <n>`, the first not taken.
pub fn unique_name(w: &World) -> String {
    let taken: Vec<String> = groups(w).into_iter().map(|(n, _)| n).collect();
    let mut number = 1;
    while taken.iter().any(|n| *n == format!("Group {number}")) {
        number += 1;
    }
    format!("Group {number}")
}

/// The group dialog's state and answers (`editor/brush_group_dialog.py`,
/// Qt-free): Scene Hierarchy / Visgroups > Add to Group... / Edit Group...
/// It names the group the chosen objects go in (a new name makes one, an
/// existing name joins it) and lists that group's members, each of which
/// can be unticked to take it out; when the chosen objects are already
/// grouped, a name no group has renames their group.
#[derive(Clone, Debug)]
pub struct GroupDialog {
    /// The objects the dialog was opened on.
    pub chosen: Vec<ObjectRef>,
    /// The group being edited: the one the chosen objects are already in.
    pub editing: String,
    /// The name box's text.
    pub name: String,
    /// The member list, and each row's tick.
    pub listed: Vec<ObjectRef>,
    pub ticked: Vec<bool>,
    /// The name the list was built for (`currentTextChanged`).
    listed_for: Option<String>,
    /// A refused OK: the hint turns red.
    pub refused: bool,
}

impl GroupDialog {
    /// `BrushGroupDialog(parent, all_brushes, chosen, display_name)`.
    pub fn new(w: &World, chosen: Vec<ObjectRef>) -> GroupDialog {
        let editing = chosen
            .iter()
            .map(|&o| group_of(w, o))
            .find(|n| !n.is_empty())
            .unwrap_or_default();
        let name = if editing.is_empty() {
            unique_name(w)
        } else {
            editing.clone()
        };
        let mut d = GroupDialog {
            chosen,
            editing,
            name,
            listed: Vec::new(),
            ticked: Vec::new(),
            listed_for: None,
            refused: false,
        };
        d.refresh(w);
        d
    }

    /// `name()`: the name box, trimmed.
    pub fn name(&self) -> &str {
        self.name.trim()
    }

    /// `renaming()`: the chosen objects' group is being given a name no
    /// group has.
    pub fn renaming(&self, w: &World) -> bool {
        let name = self.name();
        !self.editing.is_empty()
            && !name.is_empty()
            && name != self.editing
            && !groups(w).iter().any(|(n, _)| n == name)
    }

    /// `_candidates()`: the named group's members (the edited group's while
    /// it is being renamed), then the chosen objects not among them.
    fn candidates(&self, w: &World) -> Vec<ObjectRef> {
        let source = if self.renaming(w) {
            self.editing.clone()
        } else {
            self.name().to_string()
        };
        let mut listed = members(w, &source);
        for &o in &self.chosen {
            if !listed.contains(&o) {
                listed.push(o);
            }
        }
        listed
    }

    /// `_refresh()` on a change of the name: the list rebuilt, every row
    /// ticked. Nothing while the name is unchanged.
    pub fn refresh(&mut self, w: &World) {
        if self.listed_for.as_deref() == Some(self.name.as_str()) {
            return;
        }
        self.listed_for = Some(self.name.clone());
        self.refused = false;
        self.listed = self.candidates(w);
        self.ticked = vec![true; self.listed.len()];
    }

    /// The hint under the name box, and whether it is the refusal (red).
    pub fn hint(&self, w: &World) -> (String, bool) {
        if self.refused {
            return (
                format!("{MAX_MOVERS_MESSAGE}: untick one of the movers."),
                true,
            );
        }
        let name = self.name();
        let text = if name.is_empty() {
            "Give the group a name.".to_string()
        } else if self.renaming(w) {
            format!("Renames group '{}' to '{}'.", self.editing, name)
        } else if groups(w).iter().any(|(n, _)| n == name) && name != self.editing {
            format!("Adds the selected objects to group '{name}'.")
        } else if name == self.editing {
            "Grouped objects always move together in the editor; grouped brushes in Play too."
                .to_string()
        } else {
            format!("Makes a new group '{name}'.")
        };
        (text, false)
    }

    /// `kept()` / `dropped()`: the ticked rows, the unticked ones.
    pub fn kept(&self) -> Vec<ObjectRef> {
        self.listed
            .iter()
            .zip(&self.ticked)
            .filter(|(_, t)| **t)
            .map(|(o, _)| *o)
            .collect()
    }
    pub fn dropped(&self) -> Vec<ObjectRef> {
        self.listed
            .iter()
            .zip(&self.ticked)
            .filter(|(_, t)| !**t)
            .map(|(o, _)| *o)
            .collect()
    }

    /// `allowed()`: a group holds at most one mover.
    pub fn allowed(&self, w: &World) -> bool {
        !too_many_movers(w, &self.kept())
    }

    /// `apply()` after OK, as one undo step: the unticked rows leave any
    /// group, the ticked ones join the named one. `None`: nothing to do (no
    /// name, too many movers, or nothing would change).
    pub fn apply(&self, w: &World) -> Option<Command> {
        let name = self.name();
        if name.is_empty() || !self.allowed(w) {
            return None;
        }
        let commands: Vec<Command> = [
            set_group(w, &self.dropped(), "", "Group"),
            set_group(w, &self.kept(), name, "Group"),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!commands.is_empty()).then(|| Command::Together {
            label: "Group".into(),
            commands,
        })
    }

    /// `apply()` after Ungroup: the edited group dissolved (its members
    /// stay, detached).
    pub fn ungroup(&self, w: &World) -> Option<Command> {
        set_group(w, &members(w, &self.editing), "", "Ungroup")
    }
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
        let mut ed = fio_editor::Editor::load_doc(
            &doc,
            fio_editor::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap();
        let w = &ed.world;
        let g = groups(w);
        assert_eq!(
            g.iter()
                .map(|(n, m)| (n.as_str(), m.len()))
                .collect::<Vec<_>>(),
            [("Lift", 2), ("Door", 1)]
        );
        assert_eq!(group_of(w, g[0].1[1]), "Lift");

        // Renaming onto a name in use merges.
        let c = rename(w, "Door", "Lift").unwrap();
        assert!(rename(w, "Door", "  ").is_none() && rename(w, "Door", "Door").is_none());
        ed.apply(&c);
        assert_eq!(
            groups(&ed.world)
                .iter()
                .map(|(n, m)| (n.clone(), m.len()))
                .collect::<Vec<_>>(),
            [("Lift".to_string(), 3)]
        );

        // Ungroup: the key goes, in one undo step.
        let members = groups(&ed.world)[0].1.clone();
        let c = set_group(&ed.world, &members, "", "Ungroup").unwrap();
        ed.apply(&c);
        assert!(groups(&ed.world).is_empty());
        assert!(ed.world.brushes.records[1].get(GROUP_KEY).is_none());
        ed.undo();
        assert_eq!(groups(&ed.world)[0].1.len(), 3);
    }

    #[test]
    fn the_group_dialog_answers_as_python() {
        let text = r#"{"brushes":[
            {"id":"lift","pos":[0,0,0],"size":[64,64,64],"is_mover":true,"brush_group":"Lift"},
            {"id":"rail","pos":[0,0,0],"size":[64,64,64],"brush_group":"Lift"},
            {"id":"door","pos":[0,0,0],"size":[64,64,64],"is_door":true},
            {"id":"step","pos":[0,0,0],"size":[64,64,64]}],
          "things":[]}"#;
        let doc = fio_json::parse(text).unwrap();
        let mut ed = fio_editor::Editor::load_doc(
            &doc,
            fio_editor::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap();
        let b = |ed: &fio_editor::Editor, r: usize| ObjectRef::Brush(ed.world.brushes.handle(r));

        // A new group for an ungrouped object.
        let mut d = GroupDialog::new(&ed.world, vec![b(&ed, 3)]);
        assert_eq!((d.editing.as_str(), d.name()), ("", "Group 1"));
        assert_eq!(d.hint(&ed.world).0, "Makes a new group 'Group 1'.");
        // Joining Lift lists its members first, then the chosen step.
        d.name = "Lift".into();
        d.refresh(&ed.world);
        assert_eq!(d.listed, vec![b(&ed, 0), b(&ed, 1), b(&ed, 3)]);
        assert_eq!(
            d.hint(&ed.world).0,
            "Adds the selected objects to group 'Lift'."
        );
        d.ticked[1] = false; // the rail leaves
        let c = d.apply(&ed.world).unwrap();
        ed.apply(&c);
        assert_eq!(members(&ed.world, "Lift"), vec![b(&ed, 0), b(&ed, 3)]);
        assert_eq!(ed.history.undo_len(), 1);

        // A second mover is refused.
        let mut d = GroupDialog::new(&ed.world, vec![b(&ed, 2)]);
        d.name = "Lift".into();
        d.refresh(&ed.world);
        assert!(!d.allowed(&ed.world) && d.apply(&ed.world).is_none());

        // Editing: a new name renames; Ungroup dissolves.
        let mut d = GroupDialog::new(&ed.world, vec![b(&ed, 3)]);
        assert_eq!(d.editing, "Lift");
        d.name = "Car".into();
        d.refresh(&ed.world);
        assert!(d.renaming(&ed.world));
        assert_eq!(d.hint(&ed.world).0, "Renames group 'Lift' to 'Car'.");
        let c = d.apply(&ed.world).unwrap();
        ed.apply(&c);
        assert_eq!(
            groups(&ed.world)
                .iter()
                .map(|(n, m)| (n.as_str(), m.len()))
                .collect::<Vec<_>>(),
            [("Car", 2)]
        );
        let d = GroupDialog::new(&ed.world, vec![b(&ed, 0)]);
        ed.apply(&d.ungroup(&ed.world).unwrap());
        assert!(groups(&ed.world).is_empty());
    }
}

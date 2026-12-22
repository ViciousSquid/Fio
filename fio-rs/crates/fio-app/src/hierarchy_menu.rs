//! The Scene Hierarchy's right-click menu (`SceneHierarchy.open_menu` in
//! `editor/scene_hierarchy.py`), Qt-free: what it lists for the clicked
//! objects, in Python's order, and the one undo step each world edit makes.
//! The app draws the entries and runs the actions that are not world edits
//! (select a group, the visgroup ones, the group dialog, Properties).
//!
//! Python's terrain rows have their own menu; the Rust outline has no
//! terrain rows. Items whose features the native editor lacks (Focus on,
//! Inspect) are listed disabled.

use crate::brush_groups;
use crate::filters::ViewFilters;
use fio_editor::Command;
use fio_geometry::patch;
use fio_geometry::patch_tools::Along;
use fio_json::{Map, Value};
use fio_world::{ObjectRef, World};

/// The Tag submenu's colours, rainbow order with white last.
pub const TAG_COLOURS: [&str; 7] = ["red", "orange", "yellow", "green", "blue", "pink", "white"];

/// The record key a tag is kept under (on a brush; in an entity's
/// properties).
pub const TAG_KEY: &str = "color";

/// A curve's right-click action, wherever it is clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveAct {
    AddColumn,
    AddRow,
    Space(Along),
    Bend,
    Invert,
    Cap,
}

/// `add_curve_menu_actions`: each action's label, whether `curve` can have
/// it, and its tip.
pub fn curve_actions(curve: &Map) -> [(&'static str, CurveAct, bool, &'static str); 7] {
    let n = |k: &str| {
        let p = curve.get(patch::KEY).and_then(Value::as_object);
        p.and_then(|p| p.get(k)).and_then(Value::as_i64).unwrap_or(0)
    };
    let (w, h) = (n("width"), n("height"));
    [
        (
            "Add Column",
            CurveAct::AddColumn,
            w + 2 <= patch::MAX_POINTS,
            "Two more columns of control points: the last section split in two (Radiant's Add (2) Columns)",
        ),
        (
            "Add Row",
            CurveAct::AddRow,
            h + 2 <= patch::MAX_POINTS,
            "Two more rows of control points: the last section split in two",
        ),
        (
            "Space Columns Evenly",
            CurveAct::Space(Along::Columns),
            w >= 5,
            "Even out the columns along the surface, keeping its shape (after Add Column the split section's points \
             crowd together)",
        ),
        (
            "Space Rows Evenly",
            CurveAct::Space(Along::Rows),
            h >= 5,
            "Even out the rows along the surface, keeping its shape",
        ),
        (
            "Bend",
            CurveAct::Bend,
            true,
            "Turn the rows on one side of an axis row about a point on it (B); the 3D view shows the steps",
        ),
        ("Invert", CurveAct::Invert, true, "Show the curve's other side (Ctrl+I)"),
        ("Cap", CurveAct::Cap, true, "Close the curve's ends (Shift+C)"),
    ]
}

/// What choosing an entry does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// A curve's own action (`add_curve_menu_actions`).
    Curve(CurveAct),
    /// "Focus on": not in the native editor.
    Focus,
    /// "Select Group 'name'": every member of the visgroup `id`, else of
    /// the group `name` (`select_group`).
    SelectGroup { name: String, id: String },
    /// Visgroup > New Visgroup from Selection...
    NewVisgroup,
    /// Visgroup > Add to 'X' (the visgroup's index).
    AddToVisgroup(usize),
    /// Visgroup > Remove from 'X'.
    RemoveFromVisgroup(usize),
    /// Visgroup > Manage Visgroups... on this visgroup.
    ManageVisgroups(Option<usize>),
    /// Add to Group... / Edit Group...: the group dialog.
    GroupDialog,
    /// Ungroup.
    Ungroup,
    /// Show Group (`false`) / Hide Group (`true`).
    GroupHidden(bool),
    /// Lock All / Unlock All (several brushes, or several entities).
    LockAll(bool),
    /// Hide All / Show All.
    HideAll(bool),
    /// Lock / Unlock (one object).
    Lock(bool),
    /// Hide / Show.
    Hide(bool),
    /// Tag > None or a colour.
    Tag(Option<&'static str>),
    /// "Inspect": not in the native editor.
    Inspect,
    /// "Properties": select the object, show the Properties panel.
    Properties,
}

/// One line of the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Act {
        label: String,
        tip: String,
        enabled: bool,
        /// `Some` on a checkable entry (the Tag submenu).
        checked: Option<bool>,
        act: Act,
    },
    Sep,
    Sub {
        label: String,
        entries: Vec<Entry>,
    },
}

fn act(label: impl Into<String>, tip: &str, enabled: bool, a: Act) -> Entry {
    Entry::Act {
        label: label.into(),
        tip: tip.into(),
        enabled,
        checked: None,
        act: a,
    }
}

/// The object's record: a brush's own, an entity's properties.
fn props(w: &World, o: ObjectRef) -> Option<&Map> {
    match o {
        ObjectRef::Brush(h) => w.brushes.row(h).map(|r| &w.brushes.records[r]),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| &w.things.props[r]),
    }
}

fn flag(w: &World, o: ObjectRef, key: &str) -> bool {
    props(w, o)
        .and_then(|p| p.get(key))
        .is_some_and(Value::truthy)
}

fn id_of(w: &World, o: ObjectRef) -> &str {
    match o {
        ObjectRef::Brush(h) => w.brushes.row(h).map(|r| &*w.brushes.ids[r]),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| &*w.things.ids[r]),
    }
    .unwrap_or("")
}

/// The UUIDs of `objects` (those that have one).
pub fn ids(w: &World, objects: &[ObjectRef]) -> Vec<String> {
    objects
        .iter()
        .map(|&o| id_of(w, o).to_string())
        .filter(|i| !i.is_empty())
        .collect()
}

/// `groups_of(objects)`: `(id, name)` of the groups any of them is in:
/// visgroups by their UUID, then brush groups (id `""`).
pub fn groups_of(w: &World, f: &ViewFilters, objects: &[ObjectRef]) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for &o in objects {
        for i in f.visgroups_of(id_of(w, o)) {
            let g = &f.visgroups[i];
            let key = (g.id.clone(), g.name.clone());
            if !found.contains(&key) {
                found.push(key);
            }
        }
    }
    for &o in objects {
        let name = brush_groups::group_of(w, o);
        if !name.is_empty() && !found.iter().any(|(i, n)| i.is_empty() && *n == name) {
            found.push((String::new(), name));
        }
    }
    found
}

/// `with_group_mates(objects)`: the objects plus everything grouped with
/// them, in scene order after the objects.
pub fn with_mates(w: &World, objects: &[ObjectRef]) -> Vec<ObjectRef> {
    let mut out = objects.to_vec();
    for (name, members) in brush_groups::groups(w) {
        if objects
            .iter()
            .any(|&o| brush_groups::group_of(w, o) == name)
        {
            for m in members {
                if !out.contains(&m) {
                    out.push(m);
                }
            }
        }
    }
    out
}

/// `_add_visgroup_menu`.
fn visgroup_menu(w: &World, f: &ViewFilters, objects: &[ObjectRef]) -> Entry {
    let mut sub = vec![act(
        "New Visgroup from Selection...",
        "Make a visgroup of these objects and name it",
        true,
        Act::NewVisgroup,
    )];
    let member_of: Vec<usize> = {
        let mut m: Vec<usize> = objects
            .iter()
            .flat_map(|&o| f.visgroups_of(id_of(w, o)))
            .collect();
        m.sort_unstable();
        m.dedup();
        m
    };
    if !f.visgroups.is_empty() {
        sub.push(Entry::Sep);
        for (i, g) in f.visgroups.iter().enumerate() {
            let all_in = objects
                .iter()
                .all(|&o| f.visgroups_of(id_of(w, o)).contains(&i));
            sub.push(act(
                format!("Add to '{}'", g.name),
                "",
                !all_in,
                Act::AddToVisgroup(i),
            ));
        }
        if !member_of.is_empty() {
            sub.push(Entry::Sep);
            for &i in &member_of {
                sub.push(act(
                    format!("Remove from '{}'", f.visgroups[i].name),
                    "",
                    true,
                    Act::RemoveFromVisgroup(i),
                ));
            }
        }
    }
    sub.push(Entry::Sep);
    sub.push(act(
        "Manage Visgroups...",
        "",
        true,
        Act::ManageVisgroups(member_of.first().copied()),
    ));
    Entry::Sub {
        label: "Visgroup".into(),
        entries: sub,
    }
}

/// `_add_group_action`: Add to Group... / Edit Group..., and Ungroup and
/// Show/Hide Group when one of them is grouped.
fn group_entries(w: &World, objects: &[ObjectRef], out: &mut Vec<Entry>) {
    if objects.is_empty() {
        return;
    }
    let grouped: Vec<ObjectRef> = objects
        .iter()
        .copied()
        .filter(|&o| !brush_groups::group_of(w, o).is_empty())
        .collect();
    out.push(act(
        if grouped.is_empty() {
            "Add to Group..."
        } else {
            "Edit Group..."
        },
        "Grouped objects are attached: they always move together in the editor (and brushes in Play)",
        true,
        Act::GroupDialog,
    ));
    if grouped.is_empty() {
        return;
    }
    out.push(act(
        "Ungroup",
        "Take these objects out of their group",
        true,
        Act::Ungroup,
    ));
    let hidden = with_mates(w, &grouped)
        .iter()
        .all(|&o| flag(w, o, "hidden"));
    out.push(act(
        if hidden { "Show Group" } else { "Hide Group" },
        "Show or hide every object in the group",
        true,
        Act::GroupHidden(!hidden),
    ));
}

/// The menu for `selected` (the clicked rows, in the hierarchy's order).
pub fn build(w: &World, f: &ViewFilters, selected: &[ObjectRef]) -> Vec<Entry> {
    let mut out = Vec::new();
    let targets: Vec<ObjectRef> = selected
        .iter()
        .copied()
        .filter(|&o| props(w, o).is_some())
        .collect();
    if targets.is_empty() {
        return out;
    }
    let brushes = targets
        .iter()
        .filter(|o| matches!(o, ObjectRef::Brush(_)))
        .count();
    let things = targets.len() - brushes;

    // One curve: its curve actions (`add_curve_menu_actions`).
    if targets.len() == 1
        && things == 0
        && props(w, targets[0]).is_some_and(fio_geometry::brush::is_curve)
    {
        for (label, a, enabled, tip) in curve_actions(props(w, targets[0]).unwrap()) {
            out.push(act(label, tip, enabled, Act::Curve(a)));
        }
        out.push(Entry::Sep);
    }

    let label = if targets.len() == 1 {
        "Focus on".to_string()
    } else {
        format!("Focus on {} objects", targets.len())
    };
    out.push(act(
        label,
        "Centre the 2D and 3D views on this object",
        false,
        Act::Focus,
    ));
    for (id, name) in groups_of(w, f, &targets) {
        let mut tip =
            "Select every member of this group. An I/O connection that targets the group \
                       sends its input to all of them; members without that input ignore it."
                .to_string();
        if !id.is_empty() {
            tip.push_str(&format!("\nGroup ID: {id}"));
        }
        out.push(act(
            format!("Select Group '{name}'"),
            &tip,
            true,
            Act::SelectGroup { name, id },
        ));
    }
    out.push(visgroup_menu(w, f, &targets));
    group_entries(w, &targets, &mut out);
    out.push(Entry::Sep);

    // Several brushes, or several entities: the bulk operations.
    if (brushes > 1 && things == 0) || (things > 1 && brushes == 0) {
        out.push(act("Lock All", "", true, Act::LockAll(true)));
        out.push(act("Unlock All", "", true, Act::LockAll(false)));
        out.push(Entry::Sep);
        out.push(act("Hide All", "", true, Act::HideAll(true)));
        out.push(act("Show All", "", true, Act::HideAll(false)));
        return out;
    }

    // One object (or a mix: the first).
    let o = targets[0];
    let locked = flag(w, o, "lock");
    let hidden = flag(w, o, "hidden");
    out.push(act(
        if locked { "Unlock" } else { "Lock" },
        "",
        true,
        Act::Lock(!locked),
    ));
    out.push(act(
        if hidden { "Show" } else { "Hide" },
        "",
        true,
        Act::Hide(!hidden),
    ));
    out.push(Entry::Sep);
    let tag = props(w, o).and_then(|p| p.get(TAG_KEY));
    let mut sub = vec![Entry::Act {
        label: "None".into(),
        tip: String::new(),
        enabled: true,
        checked: Some(tag.is_none()),
        act: Act::Tag(None),
    }];
    sub.push(Entry::Sep);
    for c in TAG_COLOURS {
        let mut label = c.to_string();
        label[..1].make_ascii_uppercase();
        sub.push(Entry::Act {
            label,
            tip: String::new(),
            enabled: true,
            checked: Some(tag.and_then(Value::as_str) == Some(c)),
            act: Act::Tag(Some(c)),
        });
    }
    out.push(Entry::Sub {
        label: "Tag".into(),
        entries: sub,
    });
    out.push(Entry::Sep);
    if matches!(o, ObjectRef::Thing(_)) {
        out.push(act(
            "Inspect",
            "Open a live, read-only view of this entity",
            false,
            Act::Inspect,
        ));
    }
    out.push(act(
        "Properties",
        "Show this object in the Properties panel",
        true,
        Act::Properties,
    ));
    out
}

/// `objects` with `edit` applied to each record, as one undo step called
/// `label`; `None` when nothing changes.
fn edit_each(
    w: &World,
    objects: &[ObjectRef],
    label: &str,
    edit: impl Fn(&mut Map),
) -> Option<Command> {
    let mut commands = Vec::new();
    for &o in objects {
        let Some(old) = props(w, o) else { continue };
        let mut m = old.clone();
        edit(&mut m);
        if m == *old {
            continue;
        }
        commands.push(match o {
            ObjectRef::Brush(brush) => Command::SetBrushRecord {
                brush,
                label: label.into(),
                record: m,
            },
            ObjectRef::Thing(thing) => Command::SetThingProps {
                thing,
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

fn set_bool(key: &'static str, on: bool) -> impl Fn(&mut Map) {
    move |m: &mut Map| {
        m.insert(key, Value::Bool(on));
    }
}

/// `ungroup_brushes(objects)`: the grouped ones leave their group, and a
/// group left with one member goes too.
pub fn ungroup(w: &World, objects: &[ObjectRef]) -> Option<Command> {
    let mut leaving: Vec<ObjectRef> = objects
        .iter()
        .copied()
        .filter(|&o| !brush_groups::group_of(w, o).is_empty())
        .collect();
    if leaving.is_empty() {
        return None;
    }
    for (_, members) in brush_groups::groups(w) {
        let left: Vec<ObjectRef> = members
            .iter()
            .copied()
            .filter(|m| !leaving.contains(m))
            .collect();
        if left.len() == 1 {
            leaving.push(left[0]);
        }
    }
    brush_groups::set_group(w, &leaving, "", "Ungroup")
}

/// The world edit `a` makes on `selected` (the menu's objects), as one undo
/// step. `checked` is a Tag entry's new tick (Qt's `triggered(checked)`).
/// `None` for the acts that are not world edits, or when nothing changes.
pub fn command(w: &World, selected: &[ObjectRef], a: &Act, checked: bool) -> Option<Command> {
    let first = selected.first().copied();
    match a {
        Act::Ungroup => ungroup(w, selected),
        Act::GroupHidden(hide) => {
            let grouped: Vec<ObjectRef> = selected
                .iter()
                .copied()
                .filter(|&o| !brush_groups::group_of(w, o).is_empty())
                .collect();
            let every = with_mates(w, &grouped);
            let label = if *hide { "Hide Group" } else { "Show Group" };
            edit_each(w, &every, label, set_bool("hidden", *hide))
        }
        Act::LockAll(on) => edit_each(
            w,
            selected,
            if *on { "Lock All" } else { "Unlock All" },
            set_bool("lock", *on),
        ),
        Act::HideAll(on) => edit_each(
            w,
            selected,
            if *on { "Hide All" } else { "Show All" },
            set_bool("hidden", *on),
        ),
        Act::Lock(on) => edit_each(
            w,
            &[first?],
            if *on { "Lock" } else { "Unlock" },
            set_bool("lock", *on),
        ),
        Act::Hide(on) => edit_each(
            w,
            &[first?],
            if *on { "Hide" } else { "Show" },
            set_bool("hidden", *on),
        ),
        // `set_brush_colour` / `set_thing_colour`.
        Act::Tag(colour) => {
            let colour = *colour;
            edit_each(w, &[first?], "Tag", move |m| {
                if checked {
                    match colour {
                        None => {
                            m.remove(TAG_KEY);
                        }
                        Some(c) => {
                            m.insert(TAG_KEY, Value::from(c));
                        }
                    }
                } else if colour.is_some() && m.get(TAG_KEY).and_then(Value::as_str) == colour {
                    m.remove(TAG_KEY);
                }
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                Entry::Act {
                    label,
                    enabled,
                    checked,
                    ..
                } => format!(
                    "{label}{}{}",
                    if *enabled { "" } else { " (off)" },
                    match checked {
                        Some(true) => " [x]",
                        Some(false) => " [ ]",
                        None => "",
                    }
                ),
                Entry::Sep => "-".into(),
                Entry::Sub { label, entries } => {
                    format!("{label} > {}", labels(entries).join(" | "))
                }
            })
            .collect()
    }

    #[test]
    fn menus_and_edits_as_python() {
        let text = r#"{"brushes":[
            {"id":"b0","pos":[0,0,0],"size":[64,64,64],"color":"red"},
            {"id":"b1","pos":[0,0,0],"size":[64,64,64],"brush_group":"Lift"},
            {"id":"b2","pos":[0,0,0],"size":[64,64,64],"brush_group":"Lift","hidden":true}],
          "things":[{"type":"Light","pos":[0,0,0],"properties":{"id":"t0"}}]}"#;
        let doc = fio_json::parse(text).unwrap();
        let mut ed = fio_editor::Editor::load_doc(
            &doc,
            fio_editor::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap();
        let mut f = ViewFilters::default();
        f.add_visgroup("Walls", ["b0".to_string()]);
        let w = &ed.world;
        let bs: Vec<ObjectRef> = (0..3)
            .map(|r| ObjectRef::Brush(w.brushes.handle(r)))
            .collect();
        let b = |r: usize| bs[r];
        let t0 = ObjectRef::Thing(w.things.handle(0));

        // One brush, tagged red, in a visgroup.
        assert_eq!(
            labels(&build(w, &f, &[b(0)])),
            [
                "Focus on (off)",
                "Select Group 'Walls'",
                "Visgroup > New Visgroup from Selection... | - | Add to 'Walls' (off) | - | Remove from 'Walls' | - | Manage Visgroups...",
                "Add to Group...",
                "-",
                "Lock",
                "Hide",
                "-",
                "Tag > None [ ] | - | Red [x] | Orange [ ] | Yellow [ ] | Green [ ] | Blue [ ] | Pink [ ] | White [ ]",
                "-",
                "Properties",
            ]
        );
        // Two grouped brushes: the group's entries, then the bulk ones.
        assert_eq!(
            labels(&build(w, &f, &[b(1), b(2)])),
            [
                "Focus on 2 objects (off)",
                "Select Group 'Lift'",
                "Visgroup > New Visgroup from Selection... | - | Add to 'Walls' | - | Manage Visgroups...",
                "Edit Group...",
                "Ungroup",
                "Hide Group",
                "-",
                "Lock All",
                "Unlock All",
                "-",
                "Hide All",
                "Show All",
            ]
        );
        // An entity: Inspect (not ported) before Properties.
        let menu = labels(&build(w, &f, &[t0]));
        assert_eq!(&menu[menu.len() - 2..], ["Inspect (off)", "Properties"]);

        // Tag: ticking a colour sets it, unticking the set one clears it,
        // None clears it; an unchanged record is no step.
        let c = command(w, &[b(0)], &Act::Tag(Some("red")), false).unwrap();
        assert!(command(w, &[b(0)], &Act::Tag(Some("blue")), false).is_none());
        assert!(command(w, &[b(0)], &Act::Tag(None), false).is_none());
        ed.apply(&c);
        assert!(ed.world.brushes.records[0].get(TAG_KEY).is_none());
        ed.undo();
        let w = &ed.world;
        let c = command(w, &[b(0)], &Act::Tag(Some("blue")), true).unwrap();
        ed.apply(&c);
        assert_eq!(
            ed.world.brushes.records[0]
                .get(TAG_KEY)
                .and_then(Value::as_str),
            Some("blue")
        );

        // Ungroup one of two: the other is left alone, so it goes too.
        let w = &ed.world;
        let c = command(w, &[b(1)], &Act::Ungroup, true).unwrap();
        ed.apply(&c);
        assert!(brush_groups::groups(&ed.world).is_empty());
        ed.undo();
        assert_eq!(brush_groups::groups(&ed.world).len(), 1);

        // Lock All on the entity: `lock` true in its properties, one step.
        let w = &ed.world;
        let c = command(w, &[t0], &Act::LockAll(true), true).unwrap();
        ed.apply(&c);
        assert_eq!(
            ed.world.things.props[0].get("lock"),
            Some(&Value::Bool(true))
        );
        ed.undo();
        assert!(ed.world.things.props[0].get("lock").is_none());
    }
}

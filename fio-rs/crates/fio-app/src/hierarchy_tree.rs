//! The Scene Hierarchy as a tree: sections, then the groups, brush kinds and
//! entity types that hold more than one object, then the objects.
//!
//! Rust-only shape (owner's request, 2026-12-22): Python lists every object
//! flat under Terrain, Brushes, Curves and Things. Names, orders and the
//! search are Python's ([`crate::hierarchy`]). An object stands in one place:
//! its group's, else its kind's.

use std::collections::{HashMap, HashSet};

use fio_json::{Map, Value};
use fio_world::{ObjectRef, World};

use crate::hierarchy::{self, Sort};

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A heading: Terrain, Things, Groups, Brushes, Curves.
    Section,
    /// The objects of one kind.
    Kind,
    /// A user's group, in its colour.
    Group([u8; 3]),
    Object(ObjectRef),
    /// The terrain of this index.
    Terrain(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub item: Item,
    pub label: String,
    /// What names it between rebuilds (rows that open; empty for objects).
    pub key: String,
    /// The square before its name.
    pub colour: [f32; 3],
    pub depth: u8,
    /// How many objects it holds.
    pub held: u32,
    /// One past its last descendant.
    pub end: u32,
}

impl Node {
    pub fn opens(&self) -> bool {
        matches!(self.item, Item::Section | Item::Kind | Item::Group(_))
    }
}

const BRUSH: [f32; 3] = [0.62, 0.67, 0.74];
const CURVE: [f32; 3] = [0.55, 0.78, 0.95];
const TERRAIN: [f32; 3] = [0.43, 0.75, 0.43];

/// The kinds of brush with a folder of their own: flag, name, colour.
const BRUSH_KINDS: [(&str, &str, [f32; 3]); 8] = [
    ("is_trigger", "Triggers", [0.0, 0.85, 0.85]),
    ("is_door", "Doors", [0.94, 0.62, 0.35]),
    ("is_mover", "Movers", [0.25, 0.55, 1.0]),
    ("is_water", "Water", [0.2, 0.5, 0.8]),
    ("is_fog", "Fog", [0.6, 0.68, 0.78]),
    ("is_physics", "Physics", [0.24, 0.86, 0.35]),
    ("is_gravity_volume", "Gravity Volumes", [0.67, 0.43, 1.0]),
    ("is_clip", "Clip", [0.9, 0.24, 0.24]),
];

/// `light_volume` as `Light Volume`.
fn type_name(raw: &str) -> String {
    let raw = match raw {
        "playerstart" => "player_start",
        "levelchanger" | "level_changer" => "world_changer",
        "pathnode" => "path_node",
        "bigworldsettings" => "big_world_settings",
        "blackhole" => "black_hole",
        r => r,
    };
    let word = |w: &str| {
        let mut c = w.chars();
        c.next()
            .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
    };
    raw.split('_').map(word).collect::<Vec<_>>().join(" ")
}

fn plural(name: &str) -> String {
    if name == "Prop Physics" {
        "Physics Props".into()
    } else if name.ends_with('s') || name.ends_with('x') {
        name.to_string()
    } else {
        format!("{name}s")
    }
}

fn on(p: &Map, key: &str) -> bool {
    p.get(key).is_some_and(Value::truthy)
}

/// A folder being gathered: key, name, colour, its rows.
struct Folder {
    item: Item,
    key: String,
    label: String,
    colour: [f32; 3],
    rows: Vec<(ObjectRef, String, [f32; 3])>,
}

/// The whole tree in the order drawn, every row after its parent. `found`:
/// only these objects (a search).
pub fn build(
    w: &World,
    sort: Sort,
    terrains: &[String],
    found: Option<&HashSet<ObjectRef>>,
) -> Vec<Node> {
    let rows = hierarchy::build(w, sort);
    let shown = |o: &ObjectRef| found.is_none_or(|f| f.contains(o));
    let mut groups: Vec<Folder> = Vec::new();
    let mut group_at: HashMap<String, usize> = HashMap::new();
    // The row goes to its group if it has one; else it is handed back.
    let mut grouped =
        |o: ObjectRef, label: &str, colour: [f32; 3], group: Option<[u8; 3]>| -> bool {
            let Some(c) = group else { return false };
            let name = crate::brush_groups::group_of(w, o);
            let at = *group_at.entry(name.clone()).or_insert_with(|| {
                groups.push(Folder {
                    item: Item::Group(c),
                    key: format!("group/{name}"),
                    label: name,
                    colour: c.map(|v| f32::from(v) / 255.0),
                    rows: Vec::new(),
                });
                groups.len() - 1
            });
            groups[at].rows.push((o, label.to_string(), colour));
            true
        };

    // Things, by type.
    let mut types: Vec<Folder> = Vec::new();
    let mut type_at: HashMap<&str, usize> = HashMap::new();
    for row in rows.things.iter().filter(|r| shown(&r.object)) {
        let ObjectRef::Thing(h) = row.object else {
            continue;
        };
        let Some(r) = w.things.row(h) else { continue };
        let colour = crate::scene::thing_colour(&w.things.kind[r]);
        if grouped(row.object, &row.label, colour, row.group) {
            continue;
        }
        let raw = w.things.shape[r]
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or(&w.things.kind[r]);
        let at = *type_at.entry(raw).or_insert_with(|| {
            let name = type_name(raw);
            types.push(Folder {
                item: Item::Kind,
                key: format!("type/{raw}"),
                label: name,
                colour,
                rows: Vec::new(),
            });
            types.len() - 1
        });
        types[at].rows.push((row.object, row.label.clone(), colour));
    }
    types.sort_by(|a, b| a.label.cmp(&b.label));

    // Brushes, by what they do; the plain ones after.
    let mut kinds: Vec<Folder> = BRUSH_KINDS
        .iter()
        .map(|(flag, name, c)| Folder {
            item: Item::Kind,
            key: format!("brush/{flag}"),
            label: name.to_string(),
            colour: *c,
            rows: Vec::new(),
        })
        .collect();
    let mut plain = Vec::new();
    let mut curves = Vec::new();
    for (row, curve) in rows
        .brushes
        .iter()
        .map(|r| (r, false))
        .chain(rows.curves.iter().map(|r| (r, true)))
    {
        let ObjectRef::Brush(h) = row.object else {
            continue;
        };
        let Some(r) = w.brushes.row(h).filter(|_| shown(&row.object)) else {
            continue;
        };
        let rec = &w.brushes.records[r];
        let kind = BRUSH_KINDS.iter().position(|(flag, ..)| match *flag {
            "is_clip" => fio_geometry::faces::solid_tool_kind(rec) == Some("clip"),
            flag => on(rec, flag),
        });
        let colour = kind.map_or(if curve { CURVE } else { BRUSH }, |k| BRUSH_KINDS[k].2);
        if grouped(row.object, &row.label, colour, row.group) {
            continue;
        }
        let entry = (row.object, row.label.clone(), colour);
        match kind {
            _ if curve => curves.push(entry),
            Some(k) => kinds[k].rows.push(entry),
            None => plain.push(entry),
        }
    }

    let mut out = Vec::new();
    if !terrains.is_empty() && found.is_none() {
        let at = open(
            &mut out,
            Item::Section,
            "Terrain",
            "section/terrain",
            TERRAIN,
            0,
        );
        for (i, name) in terrains.iter().enumerate() {
            leaf(&mut out, Item::Terrain(i), name.clone(), TERRAIN, 1);
        }
        close(&mut out, at, terrains.len());
    }
    section(&mut out, "Things", types, Vec::new());
    section(&mut out, "Groups", groups, Vec::new());
    section(&mut out, "Brushes", kinds, plain);
    section(&mut out, "Curves", Vec::new(), curves);
    out
}

fn open(
    out: &mut Vec<Node>,
    item: Item,
    label: &str,
    key: &str,
    colour: [f32; 3],
    depth: u8,
) -> usize {
    out.push(Node {
        item,
        label: label.to_string(),
        key: key.to_string(),
        colour,
        depth,
        held: 0,
        end: 0,
    });
    out.len() - 1
}

fn leaf(out: &mut Vec<Node>, item: Item, label: String, colour: [f32; 3], depth: u8) {
    let end = out.len() as u32 + 1;
    out.push(Node {
        item,
        label,
        key: String::new(),
        colour,
        depth,
        held: 1,
        end,
    });
}

fn close(out: &mut [Node], at: usize, held: usize) {
    out[at].held = held as u32;
    out[at].end = out.len() as u32;
}

/// A section: its folders of two and more, then what stands alone.
fn section(
    out: &mut Vec<Node>,
    title: &str,
    folders: Vec<Folder>,
    loose: Vec<(ObjectRef, String, [f32; 3])>,
) {
    let held = folders.iter().map(|f| f.rows.len()).sum::<usize>() + loose.len();
    if held == 0 {
        return;
    }
    let at = open(
        out,
        Item::Section,
        title,
        &format!("section/{title}"),
        BRUSH,
        0,
    );
    let (many, single): (Vec<Folder>, Vec<Folder>) = folders
        .into_iter()
        .filter(|f| !f.rows.is_empty())
        .partition(|f| f.rows.len() > 1 || matches!(f.item, Item::Group(_)));
    for f in many {
        let label = if f.item == Item::Kind && title == "Things" {
            plural(&f.label)
        } else {
            f.label
        };
        let folder = open(out, f.item, &label, &f.key, f.colour, 1);
        let held = f.rows.len();
        for (o, label, colour) in f.rows {
            leaf(out, Item::Object(o), label, colour, 2);
        }
        close(out, folder, held);
    }
    for (o, label, colour) in single.into_iter().flat_map(|f| f.rows).chain(loose) {
        leaf(out, Item::Object(o), label, colour, 1);
    }
    close(out, at, held);
}

/// Which rows are open: sections unless closed, folders only once opened.
#[derive(Clone, Debug, Default)]
pub struct Open {
    changed: HashSet<String>,
}

impl Open {
    pub fn is_open(&self, n: &Node) -> bool {
        (n.item == Item::Section) != self.changed.contains(&n.key)
    }

    pub fn toggle(&mut self, n: &Node) {
        if !self.changed.remove(&n.key) {
            self.changed.insert(n.key.clone());
        }
    }

    /// Open every row above row `at`.
    pub fn reveal(&mut self, nodes: &[Node], at: usize) -> bool {
        let mut moved = false;
        for n in nodes[..at]
            .iter()
            .filter(|n| n.opens() && n.end as usize > at)
        {
            if !self.is_open(n) {
                self.toggle(n);
                moved = true;
            }
        }
        moved
    }
}

/// The rows drawn: those under no closed one (`all`: a search opens every row).
pub fn visible(nodes: &[Node], open: &Open, all: bool) -> Vec<u32> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < nodes.len() {
        out.push(i as u32);
        let n = &nodes[i];
        i = if n.opens() && !all && !open.is_open(n) {
            n.end as usize
        } else {
            i + 1
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        let doc = fio_json::parse(
            r#"{"brushes":[{"pos":[0,0,0],"size":[64,64,64]},{"pos":[0,0,0],"size":[64,64,64],"is_trigger":true},
                {"pos":[0,0,0],"size":[64,64,64],"is_trigger":true,"name":"Exit"},
                {"pos":[0,0,0],"size":[64,64,64],"brush_group":"Table"},{"pos":[0,0,0],"size":[64,64,64],"is_door":true}],
              "things":[{"type":"light","pos":[0,0,0]},{"type":"light","pos":[0,0,0]},{"type":"playerstart","pos":[0,0,0]},
                {"type":"light","pos":[0,0,0],"properties":{"brush_group":"Table"}}]}"#,
        )
        .unwrap();
        let ed = fio_editor::Editor::load_doc(
            &doc,
            fio_editor::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap();
        ed.world
    }

    fn drawn(nodes: &[Node], open: &Open, all: bool) -> Vec<String> {
        visible(nodes, open, all)
            .iter()
            .map(|&i| &nodes[i as usize])
            .map(|n| {
                format!(
                    "{}{}{}",
                    "  ".repeat(n.depth.into()),
                    n.label,
                    if n.opens() {
                        format!(" {}", n.held)
                    } else {
                        String::new()
                    }
                )
            })
            .collect()
    }

    #[test]
    fn objects_stand_under_their_group_or_kind() {
        let w = world();
        let nodes = build(&w, Sort::Default, &["Hills".into()], None);
        let mut open = Open::default();
        let shut = drawn(&nodes, &open, false);
        assert_eq!(
            shut.iter()
                .map(String::as_str)
                .filter(|l| !l.trim_start().starts_with("PlayerStart"))
                .collect::<Vec<_>>(),
            [
                "Terrain 1",
                "  Hills",
                "Things 3",
                "  Lights 2",
                "Groups 2",
                "  Table 2",
                "Brushes 4",
                "  Triggers 2",
                "  Brush 5",
                "  Brush 1"
            ]
        );
        // A closed folder opens to show what is chosen in it.
        let exit = nodes.iter().position(|n| n.label == "Exit").unwrap();
        assert!(open.reveal(&nodes, exit) && !open.reveal(&nodes, exit));
        assert!(drawn(&nodes, &open, false).contains(&"    Exit".to_string()));
    }

    #[test]
    fn a_search_shows_what_it_found_and_where() {
        let w = world();
        let found: HashSet<ObjectRef> = hierarchy::find(&w, "exit", false).into_iter().collect();
        let nodes = build(&w, Sort::Default, &["Hills".into()], Some(&found));
        assert_eq!(
            drawn(&nodes, &Open::default(), true),
            ["Brushes 1", "  Exit"]
        );
    }
}

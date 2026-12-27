//! The Scene Hierarchy as a tree: sections, then the groups, brush kinds and
//! entity types that hold more than one object, then the objects.
//!
//! Rust-only shape (owner's request, 2026-12-22): Python lists every object
//! flat under Terrain, Brushes, Curves and Things. Names, orders and the
//! search are Python's ([`crate::hierarchy`]). An object stands in one place:
//! its group's, else its kind's; a section always under Sections.

use std::collections::{HashMap, HashSet};

use fio_json::{Map, Value};
use fio_world::{ObjectRef, World};

use crate::hierarchy::{Is, Objects, Sort};

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A heading: Terrain, Things, Groups, Sections, Brushes, Curves, NavMesh.
    Section,
    /// The objects of one kind.
    Kind,
    /// A user's group, in its colour.
    Group([u8; 3]),
    Object(ObjectRef),
    /// The terrain of this index.
    Terrain(usize),
    /// The navigation mesh of this UUID.
    Mesh(String),
}

/// A navigation mesh of the map, as the tree shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct NavMesh {
    pub id: String,
    pub name: String,
    pub colour: [u8; 3],
}

/// What a map has that is no object of its world.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Besides {
    pub terrains: Vec<String>,
    /// A search leaves those it finds; of the terrains, none.
    pub meshes: Vec<NavMesh>,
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
    /// The row it is under; a section's is its own.
    pub up: u32,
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
const BRUSH_KINDS: [(&str, &str, [f32; 3]); 9] = [
    ("is_trigger", "Triggers", [0.0, 0.85, 0.85]),
    ("is_door", "Doors", [0.94, 0.62, 0.35]),
    ("is_mover", "Movers", [0.25, 0.55, 1.0]),
    ("is_water", "Water", [0.2, 0.5, 0.8]),
    ("is_fog", "Fog", [0.6, 0.68, 0.78]),
    ("is_physics", "Physics", [0.24, 0.86, 0.35]),
    ("is_gravity_volume", "Gravity Volumes", [0.67, 0.43, 1.0]),
    ("is_clip", "Clip", [0.9, 0.24, 0.24]),
    (
        "is_section",
        "Sections",
        crate::brush_shapes::SECTION_COLOUR,
    ),
];
/// Sections have a heading of their own, not a folder among the brushes.
const SECTIONS: usize = 8;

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

/// Which of [`BRUSH_KINDS`] a brush is.
pub(crate) fn folder_of(rec: &Map) -> Option<usize> {
    BRUSH_KINDS.iter().position(|(flag, ..)| match *flag {
        "is_clip" => fio_geometry::faces::solid_tool_kind(rec) == Some("clip"),
        flag => on(rec, flag),
    })
}

/// The whole tree in the order drawn, every row after its parent. `found`:
/// only these objects (a search). `all` is what is read of `w`'s objects.
pub fn build(
    all: &Objects,
    w: &World,
    sort: Sort,
    besides: &Besides,
    found: Option<&HashSet<ObjectRef>>,
) -> Vec<Node> {
    let rows = all.rows(w, sort);
    let shown = |o: &ObjectRef| found.is_none_or(|f| f.contains(o));
    let mut groups: Vec<Folder> = Vec::new();
    let mut group_at: HashMap<&str, usize> = HashMap::new();
    // Things, by type.
    let mut types: Vec<Folder> = Vec::new();
    let mut type_at: HashMap<&str, usize> = HashMap::new();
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
    let mut sections = Vec::new();
    for row in rows
        .things
        .into_iter()
        .chain(rows.brushes)
        .chain(rows.curves)
        .filter(|r| shown(&r.object))
    {
        let Some(e) = all.get(row.object) else {
            continue;
        };
        let colour = match &e.is {
            Is::Thing { kind, .. } => crate::scene::thing_colour(kind),
            Is::Brush {
                folder: Some(k), ..
            } => BRUSH_KINDS[*k].2,
            Is::Brush { curve, .. } => [BRUSH, CURVE][usize::from(*curve)],
        };
        let entry = (row.object, row.label, colour);
        // A section stands under its heading, in a group or not: the heading
        // is there while the map has any.
        if matches!(
            &e.is,
            Is::Brush {
                folder: Some(SECTIONS),
                ..
            }
        ) {
            sections.push(entry);
            continue;
        }
        // To its group if it has one.
        if let Some(c) = row.group {
            let at = *group_at.entry(&e.group).or_insert_with(|| {
                groups.push(Folder {
                    item: Item::Group(c),
                    key: format!("group/{}", e.group),
                    label: e.group.to_string(),
                    colour: c.map(|v| f32::from(v) / 255.0),
                    rows: Vec::new(),
                });
                groups.len() - 1
            });
            groups[at].rows.push(entry);
            continue;
        }
        match &e.is {
            Is::Thing { raw, .. } => {
                let at = *type_at.entry(raw).or_insert_with(|| {
                    types.push(Folder {
                        item: Item::Kind,
                        key: format!("type/{raw}"),
                        label: type_name(raw),
                        colour,
                        rows: Vec::new(),
                    });
                    types.len() - 1
                });
                types[at].rows.push(entry);
            }
            Is::Brush { curve: true, .. } => curves.push(entry),
            Is::Brush {
                folder: Some(k), ..
            } => kinds[*k].rows.push(entry),
            Is::Brush { .. } => plain.push(entry),
        }
    }
    types.sort_by(|a, b| a.label.cmp(&b.label));

    let mut out = Vec::new();
    let terrains = &besides.terrains;
    if !terrains.is_empty() && found.is_none() {
        let at = open(
            &mut out,
            Item::Section,
            "Terrain",
            "section/terrain",
            TERRAIN,
            0,
            None,
        );
        for (i, name) in terrains.iter().enumerate() {
            leaf(&mut out, Item::Terrain(i), name.clone(), TERRAIN, at);
        }
        close(&mut out, at, terrains.len());
    }
    section(&mut out, "Things", types, Vec::new());
    section(&mut out, "Groups", groups, Vec::new());
    section(&mut out, "Sections", Vec::new(), sections);
    section(&mut out, "Brushes", kinds, plain);
    section(&mut out, "Curves", Vec::new(), curves);
    if !besides.meshes.is_empty() {
        let (title, key) = ("NavMesh", "section/NavMesh");
        let at = open(&mut out, Item::Section, title, key, BRUSH, 0, None);
        for m in &besides.meshes {
            let colour = m.colour.map(|v| f32::from(v) / 255.0);
            leaf(
                &mut out,
                Item::Mesh(m.id.clone()),
                m.name.clone(),
                colour,
                at,
            );
        }
        close(&mut out, at, besides.meshes.len());
    }
    out
}

fn open(
    out: &mut Vec<Node>,
    item: Item,
    label: &str,
    key: &str,
    colour: [f32; 3],
    depth: u8,
    up: Option<usize>,
) -> usize {
    let up = up.unwrap_or(out.len()) as u32;
    out.push(Node {
        item,
        label: label.to_string(),
        key: key.to_string(),
        colour,
        depth,
        held: 0,
        end: 0,
        up,
    });
    out.len() - 1
}

fn leaf(out: &mut Vec<Node>, item: Item, label: String, colour: [f32; 3], up: usize) {
    let depth = out[up].depth + 1;
    let end = out.len() as u32 + 1;
    out.push(Node {
        item,
        label,
        key: String::new(),
        colour,
        depth,
        held: 1,
        end,
        up: up as u32,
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
        None,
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
        let folder = open(out, f.item, &label, &f.key, f.colour, 1, Some(at));
        let held = f.rows.len();
        for (o, label, colour) in f.rows {
            leaf(out, Item::Object(o), label, colour, folder);
        }
        close(out, folder, held);
    }
    for (o, label, colour) in single.into_iter().flat_map(|f| f.rows).chain(loose) {
        leaf(out, Item::Object(o), label, colour, at);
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
        let mut n = &nodes[at];
        while n.depth > 0 {
            n = &nodes[n.up as usize];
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

    fn besides() -> Besides {
        let mesh = |id: &str, name: &str| NavMesh {
            id: id.into(),
            name: name.into(),
            colour: [255, 0, 51],
        };
        Besides {
            terrains: vec!["Hills".into()],
            meshes: vec![mesh("a", "Walkers"), mesh("b", "Flyers")],
        }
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
        let nodes = build(&Objects::read(&w), &w, Sort::Default, &besides(), None);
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
                "  Brush 1",
                "NavMesh 2",
                "  Walkers",
                "  Flyers"
            ]
        );
        // A closed folder opens to show what is chosen in it.
        let exit = nodes.iter().position(|n| n.label == "Exit").unwrap();
        assert!(open.reveal(&nodes, exit) && !open.reveal(&nodes, exit));
        assert!(drawn(&nodes, &open, false).contains(&"    Exit".to_string()));
    }

    #[test]
    fn sections_have_a_heading_while_the_map_has_any() {
        let mut w = world();
        let tree = |w: &World| {
            drawn(
                &build(
                    &Objects::read(w),
                    w,
                    Sort::Default,
                    &Besides::default(),
                    None,
                ),
                &Open::default(),
                false,
            )
        };
        assert!(!tree(&w).iter().any(|l| l.contains("Section")));
        // The one in the group Table, and a trigger with a name.
        let set = |w: &mut World, r: usize, on: bool| {
            let h = w.brushes.handle(r);
            assert!(w.set_brush_field(h, "is_section", Value::Bool(on)));
        };
        set(&mut w, 3, true);
        let one = tree(&w);
        let at = one
            .iter()
            .position(|l| l == "Sections 1")
            .expect("a heading");
        assert_eq!(one[at + 1], "  Section 4");
        assert!(one.contains(&"  Table 1".to_string()), "{one:?}");
        set(&mut w, 0, true);
        assert!(tree(&w).contains(&"Sections 2".to_string()));
        set(&mut w, 0, false);
        set(&mut w, 3, false);
        assert!(!tree(&w).iter().any(|l| l.contains("Section")));
    }

    #[test]
    fn a_search_shows_what_it_found_and_where() {
        let w = world();
        let found: HashSet<ObjectRef> = crate::hierarchy::find(&w, "exit", false)
            .into_iter()
            .collect();
        let nodes = build(
            &Objects::read(&w),
            &w,
            Sort::Default,
            &Besides {
                meshes: besides().meshes.split_off(1),
                ..besides()
            },
            Some(&found),
        );
        // (Of the meshes, those it is given.)
        assert_eq!(
            drawn(&nodes, &Open::default(), true),
            ["Brushes 1", "  Exit", "NavMesh 1", "  Flyers"]
        );
        let mesh = nodes.last().unwrap();
        assert_eq!(mesh.item, Item::Mesh("b".into()));
        assert_eq!(mesh.colour, [1.0, 0.0, 0.2]);
    }
}

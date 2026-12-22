//! Links between objects: Ctrl+K's drag from one entity to another
//! (`editor/entity_linking.py`), and the lines the views draw for the ones
//! there are (`View2D.draw_logic_connections`, `draw_patrol_paths`).

use std::collections::HashMap;

use fio_json::{Map, Value};
use fio_logic::manager::{entity_type_for_io, EntityKind};
use fio_logic::registry::IoRegistry;
use fio_world::{ObjectRef, World};

use crate::Editor;

/// The I/O declarations.
pub fn registry() -> &'static IoRegistry {
    static REG: std::sync::OnceLock<IoRegistry> = std::sync::OnceLock::new();
    REG.get_or_init(IoRegistry::with_defaults)
}

fn text(p: &Map, k: &str) -> String {
    match p.get(k) {
        Some(Value::Str(s)) => s.clone(),
        Some(v) if v.truthy() => fio_entities::pyval::py_str(v),
        _ => String::new(),
    }
}

/// An object's own fields: a brush's record, an entity's properties.
pub fn fields(w: &World, o: ObjectRef) -> Option<&Map> {
    match o {
        ObjectRef::Brush(h) => w.brushes.record(h),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| &w.things.props[r]),
    }
}

/// `get_entity_type_for_io(entity)`.
pub fn io_type_of(w: &World, o: ObjectRef) -> String {
    let p = fields(w, o);
    match o {
        ObjectRef::Brush(_) => entity_type_for_io(p.map(|_| EntityKind::Brush), p, p.and_then(fio_geometry::kinds::solid_tool_kind)),
        ObjectRef::Thing(_) => entity_type_for_io(p.map(|_| EntityKind::Thing), p, None),
    }
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// Which object `target`'s name-based link from `source` is written to.
fn link_field(kind: &str, to: &str, src: &Map) -> Option<&'static str> {
    Some(match (kind, to) {
        ("path_node", "path_node") => "next_node",
        ("deathmatchnode", "deathmatchnode") => "links",
        ("monster", "path_node") => "patrol_target",
        ("logic_camera", "path_node") => "path_target",
        ("logic_spawner", "path_node") => "target_node",
        ("trigger", "path_node") if text(src, "trigger_action") == "teleport" => "target_node",
        ("portal", "portal") => "portal_target",
        _ => return None,
    })
}

const OUTPUTS: [&str; 6] = ["OnTrigger", "OnTimer", "OnPressed", "OnUse", "OnDamaged", "OnDeath"];
const INPUTS: [&str; 8] = ["Trigger", "Toggle", "Enable", "TurnOn", "Open", "Wake", "Start", "Show"];

fn preferred_input(to: &str) -> Option<&'static str> {
    Some(match to {
        "door" | "mover" => "Open",
        "monster" => "Wake",
        "light" => "TurnOn",
        "logic_relay" => "Trigger",
        "logic_timer" => "Enable",
        "audio" => "PlaySound",
        "shake" => "Shake",
        _ => return None,
    })
}

impl Editor {
    /// `connect_entities(owner, source, target)`: the link the two kinds
    /// have for one another -- a node's next, a portal's other side, or an
    /// I/O connection -- as one undo step. What the toast says.
    pub fn connect_entities(&mut self, source: ObjectRef, target: ObjectRef) -> Result<String, String> {
        let w = &self.world;
        if source == target {
            return Err("Choose another entity as the destination.".into());
        }
        let (Some(src), Some(dst)) = (fields(w, source), fields(w, target)) else {
            return Err("Both entities must still be in the level.".into());
        };
        if self.is_locked(source) || self.is_locked(target) {
            return Err("Unlock both entities before linking them.".into());
        }
        let (kind, to) = (io_type_of(w, source), io_type_of(w, target));
        let every = || w.brushes.records.iter().chain(w.things.props.iter());
        let mut name = text(dst, "name").trim().to_string();
        if name.is_empty() {
            let base: String = to.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
            let base = if base.is_empty() { "Entity".into() } else { base };
            let taken: std::collections::HashSet<String> = every().map(|p| text(p, "name")).collect();
            name = (1..).map(|n| format!("{base}_{n}")).find(|n| !taken.contains(n)).unwrap();
        }
        let field = link_field(&kind, &to, src);
        let mut links = Vec::new();
        let mut wire = None;
        let said;
        if let Some(field) = field {
            let holders = every().filter(|p| text(p, "name") == name).count();
            if holders > usize::from(text(dst, "name") == name) {
                return Err("Give the destination a unique name before creating a name-based link.".into());
            }
            links = words(&text(src, "links"));
            let mine = text(src, "name");
            let already = if field == "links" {
                links.contains(&name) || (!mine.is_empty() && words(&text(dst, "links")).contains(&mine))
            } else {
                text(src, field) == name
            };
            if already && (field != "patrol_target" || src.get("patrol").is_some_and(Value::truthy)) {
                return Ok(format!("Already linked to {name}."));
            }
            said = format!("{field} → {name}");
        } else {
            let outputs = registry().get_outputs(&kind);
            let inputs: Vec<_> = registry().get_inputs(&to).iter().filter(|d| d.param_type.is_empty()).collect();
            let rank = |list: &[&str], n: &str| list.iter().position(|x| *x == n).unwrap_or(list.len());
            let Some(output) = outputs.iter().min_by_key(|d| rank(&OUTPUTS, &d.name)).map(|d| d.name.clone()) else {
                return Err(NO_LINK.into());
            };
            let mut choices = vec![preferred_input(&to).unwrap_or("")];
            choices.extend(INPUTS);
            let Some(input) = inputs.iter().min_by_key(|d| rank(&choices, &d.name)).map(|d| d.name.clone()) else {
                return Err(NO_LINK.into());
            };
            let id = text(dst, "id");
            for c in self.connections_of(source) {
                let Value::Object(c) = &c else { continue };
                let held = text(c, "target_id");
                let same = if !held.is_empty() && !id.is_empty() { held == id } else { text(c, "target") == name };
                if same && text(c, "output") == output && text(c, "input") == input {
                    return Ok(format!("Already linked: {output} → {name}.{input}."));
                }
            }
            said = format!("{output} → {name}.{input}");
            wire = Some((output, input));
        }
        let id = Some(text(dst, "id")).filter(|s| !s.is_empty()).unwrap_or_else(|| self.new_id());
        self.begin("Link");
        self.edit_fields(target, |m| {
            m.insert("name", Value::Str(name.clone()));
            if !m.get("id").is_some_and(Value::truthy) {
                m.insert("id", Value::Str(id.clone()));
            }
        });
        if let Some((output, input)) = wire {
            let mut c = Map::new();
            for (k, v) in [("output", output), ("target", name.clone()), ("input", input), ("parameter", String::new())] {
                c.insert(k, Value::Str(v));
            }
            c.insert("delay", Value::Float(0.0));
            c.insert("fire_once", Value::Bool(false));
            c.insert("target_id", Value::Str(id));
            let mut all = self.connections_of(source);
            all.push(Value::Object(c));
            self.edit_connections(source, "Link", all, None);
        } else if let Some(field) = field {
            self.edit_fields(source, |m| {
                if field == "links" {
                    links.push(name.clone());
                    m.insert("links", Value::Str(links.join(",")));
                } else {
                    m.insert(field, Value::Str(name.clone()));
                }
                if field == "patrol_target" {
                    m.insert("patrol", Value::Bool(true));
                }
            });
            if field == "portal_target" {
                self.sync_portals_to(source);
            }
        }
        self.commit();
        Ok(format!("Linked {said}"))
    }

    /// Edit an object's own fields: a brush's record, an entity's properties.
    pub(crate) fn edit_fields(&mut self, o: ObjectRef, f: impl FnOnce(&mut Map)) -> bool {
        match o {
            ObjectRef::Brush(h) => self.edit_brush(h, f),
            ObjectRef::Thing(h) => self.edit_thing(h, |r| {
                if let Some(Value::Object(p)) = r.get_mut("properties") {
                    f(p);
                }
            }),
        }
    }

    /// `sync_group_to(portal, things)`: every portal linked to `o`, either
    /// way and through others, takes its state.
    fn sync_portals_to(&mut self, o: ObjectRef) {
        let ObjectRef::Thing(h) = o else { return };
        let Some(row) = self.world.things.row(h) else { return };
        let active = |p: &Map| p.get("active").is_none_or(Value::truthy);
        let to = active(&self.world.things.props[row]);
        for r in portal_group(&self.world, row) {
            if r == row || active(&self.world.things.props[r]) != to {
                let o = ObjectRef::Thing(self.world.things.handle(r));
                self.edit_fields(o, |p| {
                    p.insert("active", Value::Bool(to));
                });
            }
        }
    }
}

const NO_LINK: &str = "These entity types have no compatible navigation link or parameter-free I/O action.";

/// `portal_group(portal, things)`: the rows of `row` and every portal
/// linked to it, in things order.
pub fn portal_group(w: &World, row: usize) -> Vec<usize> {
    let t = &w.things;
    let portals: Vec<usize> = (0..t.len()).filter(|&r| &*t.kind[r] == "portal").collect();
    let names: Vec<(String, String)> = portals.iter().map(|&r| (text(&t.props[r], "name"), text(&t.props[r], "portal_target"))).collect();
    let mut seen: Vec<bool> = portals.iter().map(|&r| r == row).collect();
    let mut stack: Vec<usize> = seen.iter().position(|s| *s).into_iter().collect();
    while let Some(i) = stack.pop() {
        for j in 0..portals.len() {
            let to = |a: usize, b: usize| !names[a].1.is_empty() && names[a].1 == names[b].0;
            if !seen[j] && (to(i, j) || to(j, i)) {
                seen[j] = true;
                stack.push(j);
            }
        }
    }
    portals.into_iter().zip(seen).filter(|(_, s)| *s).map(|(r, _)| r).collect()
}

/// What a line between two objects means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// An I/O connection: from a trigger, mover, door, gravity volume or
    /// logic gate, or from anything else.
    Wire { logic: bool },
    /// A PathNode's next.
    Next,
    /// Two deathmatch nodes.
    Nav,
    /// A Monster's patrol to its first node.
    Patrol,
    /// A teleport trigger to its node.
    Teleport,
    /// Two portals.
    Portal,
}

/// A line the views draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub from: ObjectRef,
    pub to: ObjectRef,
    pub kind: LinkKind,
}

/// The I/O connections into and out of `me` (the wires of the console's
/// `pick`): the other end, whether it goes out, and "Output → Input".
pub fn wires_of(w: &World, me: ObjectRef) -> Vec<(ObjectRef, bool, String)> {
    let Some(p) = fields(w, me) else { return Vec::new() };
    let (id, name) = (text(p, "id"), text(p, "name"));
    let every = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r))).chain((0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r))));
    let find = |want: &str, key: &str| {
        (!want.is_empty()).then(|| every.clone().find(|o| fields(w, *o).is_some_and(|p| text(p, key) == want))).flatten()
    };
    let mut out = Vec::new();
    for o in every.clone() {
        for c in connections(w, o) {
            let (tid, target) = (text(c, "target_id"), text(c, "target"));
            let mine = if tid.is_empty() { !name.is_empty() && target == name } else { tid == id };
            if o != me && !mine {
                continue;
            }
            let to = if o == me { find(&tid, "id").or_else(|| find(&target, "name")) } else { Some(me) };
            let Some(to) = to.filter(|t| *t != o) else { continue };
            let (output, input) = (text(c, "output"), text(c, "input"));
            let label = if input.is_empty() { output } else { format!("{output} → {input}") };
            out.push(if o == me { (to, true, label) } else { (o, false, label) });
        }
    }
    out
}

/// An object's connection records.
fn connections(w: &World, o: ObjectRef) -> impl Iterator<Item = &Map> {
    let io = match o {
        ObjectRef::Thing(h) => w.things.row(h).map(|r| &w.things.io[r]),
        ObjectRef::Brush(_) => fields(w, o).and_then(|p| p.get("io_connections").or_else(|| p.get("_io_connections"))).and_then(Value::as_array),
    };
    io.into_iter().flatten().filter_map(|c| match c {
        Value::Object(c) => Some(c),
        _ => None,
    })
}

/// Every line of the map: built when the world changes, not each frame.
pub fn links(w: &World) -> Vec<Link> {
    let (nb, nt) = (w.brushes.len(), w.things.len());
    let every = || (0..nb).map(|r| ObjectRef::Brush(w.brushes.handle(r))).chain((0..nt).map(|r| ObjectRef::Thing(w.things.handle(r))));
    let mut by_id: HashMap<String, ObjectRef> = HashMap::new();
    let mut by_name: HashMap<String, ObjectRef> = HashMap::new();
    // Nodes and portals are looked up among themselves; of two nodes of one
    // name the last is meant, of two portals the first.
    let mut nodes: HashMap<String, ObjectRef> = HashMap::new();
    let mut portals: HashMap<String, ObjectRef> = HashMap::new();
    let is = |o: ObjectRef, k: &str| matches!(o, ObjectRef::Thing(h) if w.things.row(h).is_some_and(|r| &*w.things.kind[r] == k));
    for o in every() {
        let p = fields(w, o).unwrap();
        let (id, name) = (text(p, "id"), text(p, "name"));
        if !id.is_empty() {
            by_id.insert(id, o);
        }
        if !name.is_empty() {
            if is(o, "pathnode") || is(o, "deathmatchnode") {
                nodes.insert(name.clone(), o);
            } else if is(o, "portal") {
                portals.entry(name.clone()).or_insert(o);
            }
            by_name.entry(name).or_insert(o);
        }
    }
    let mut out = Vec::new();
    for o in every() {
        let p = fields(w, o).unwrap();
        let on = |k: &str| p.get(k).is_some_and(Value::truthy);
        let logic = match o {
            ObjectRef::Brush(_) => ["is_trigger", "is_mover", "is_door", "is_gravity_volume"].iter().any(|k| on(k)),
            ObjectRef::Thing(_) => is(o, "logicgate"),
        };
        for c in connections(w, o) {
            let to = by_id.get(&text(c, "target_id")).or_else(|| by_name.get(&text(c, "target")));
            if let Some(&to) = to.filter(|t| **t != o) {
                out.push(Link { from: o, to, kind: LinkKind::Wire { logic } });
            }
        }
        let node = |k: &str| nodes.get(&text(p, k)).copied().filter(|t| *t != o);
        let mut add = |to: Option<ObjectRef>, kind: LinkKind| {
            if let Some(to) = to {
                out.push(Link { from: o, to, kind });
            }
        };
        match o {
            ObjectRef::Brush(_) => {
                if on("is_trigger") && text(p, "trigger_action") == "teleport" {
                    add(node("target_node"), LinkKind::Teleport);
                }
            }
            ObjectRef::Thing(_) if is(o, "pathnode") => add(node("next_node"), LinkKind::Next),
            ObjectRef::Thing(_) if is(o, "monster") && on("patrol") => add(node("patrol_target"), LinkKind::Patrol),
            ObjectRef::Thing(_) if is(o, "portal") => {
                add(portals.get(&text(p, "portal_target")).copied().filter(|t| *t != o), LinkKind::Portal);
            },
            ObjectRef::Thing(_) if is(o, "deathmatchnode") => {
                for n in words(&text(p, "links")) {
                    add(nodes.get(&n).copied().filter(|t| *t != o), LinkKind::Nav);
                }
            }
            ObjectRef::Thing(_) => {}
        }
    }
    // A pair of nodes or portals that name each other is one line.
    let mut pairs = std::collections::HashSet::new();
    out.retain(|l| !matches!(l.kind, LinkKind::Nav | LinkKind::Portal) || (!pairs.contains(&(l.to, l.from)) && pairs.insert((l.from, l.to))));
    out
}

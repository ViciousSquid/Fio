//! What is wired to what, for the editor's views: the I/O connections, the
//! patrol and mover paths, the teleports' targets and the portal pairs, each
//! as a line from one object to another (`View2D._draw_io_connections`,
//! `_draw_patrol_paths`, `_draw_portal_links`, and the 3D view's
//! `connection_segments`).
//!
//! A connection's target is found as the runtime finds it
//! (`IoManager::execute_input`): the entity of its id, the visgroup of its
//! id, the entity of its name, the group (visgroup or brush group) of its
//! name; a group is a line to every member. The names, ids and links of an
//! object are read from its record once and read again when the World's
//! journal names it; the links are matched up again only when one of those
//! changed. An object that merely moved keeps its links: only their ends do.

use std::collections::{HashMap, HashSet};

use fio_json::{Map, Value};
use fio_logic::connection::OutputConnection;
use fio_logic::groups::{Visgroup, GROUP_KEY};
use fio_logic::pystr::{py_str, py_strip};
use fio_world::journal::{Cursor, Drained, ALL};
use fio_world::{Handle, ObjectRef, World};

/// What a link stands for; how it looks follows from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// An I/O connection of a trigger, mover, door, gravity volume or gate.
    Logic,
    /// Any other I/O connection.
    Io,
    /// A PathNode and the next one.
    Next,
    /// Two deathmatch navigation nodes (both ways).
    Nav,
    /// A patrolling Monster and the node it starts for.
    Patrol,
    /// A mover or a Light and the first node of its path.
    Path,
    /// A teleport trigger and its target.
    Teleport,
    /// A portal and its partner (drawn whether or not the links are).
    Pair,
}

/// One line between two objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    pub from: ObjectRef,
    pub to: ObjectRef,
    pub kind: Kind,
}

/// A link as its record states it.
#[derive(Clone, Debug, PartialEq)]
enum Want {
    /// `(target id, target name)`.
    Io(Box<str>, Box<str>, Kind),
    Node(Box<str>, Kind),
    Nav(Box<str>),
    Portal(Box<str>),
}

/// What the matching reads of one object.
#[derive(Clone, Debug, PartialEq, Default)]
struct Entry {
    gen: u32,
    name: Box<str>,
    id: Box<str>,
    group: Box<str>,
    node: bool,
    nav: bool,
    portal: bool,
    wants: Vec<Want>,
}

#[derive(Default)]
pub struct Links {
    cursors: Option<(Cursor, Cursor)>,
    brushes: Vec<Option<Entry>>,
    things: Vec<Option<Entry>>,
    /// `ViewFilters::level_version` the visgroups were read at.
    groups_seen: Option<u64>,
    /// Every link, in the World's order of their sources (brushes first).
    pub links: Vec<Link>,
    ends: HashSet<ObjectRef>,
    /// Moves when `links` changes, or an end of one moves.
    pub version: u64,
}

fn flag(p: &Map, k: &str) -> bool {
    p.get(k).is_some_and(Value::truthy)
}

fn text(p: &Map, k: &str) -> Box<str> {
    p.get(k).and_then(Value::as_str).unwrap_or("").into()
}

/// `str(value or '').strip()`.
fn stripped(p: &Map, k: &str) -> Box<str> {
    match p.get(k) {
        Some(v) if v.truthy() => py_strip(&py_str(v)).into(),
        _ => "".into(),
    }
}

/// Every connection of `list` that names something.
fn io_wants(list: &[Value], kind: Kind, out: &mut Vec<Want>) {
    for v in list {
        if let Ok(c) = OutputConnection::from_value(v) {
            if !(c.target_id.is_empty() && c.target_name.is_empty()) {
                out.push(Want::Io(c.target_id.into(), c.target_name.into(), kind));
            }
        }
    }
}

fn brush_entry(rec: &Map, gen: u32, id: &str) -> Entry {
    let mut e = Entry { gen, name: text(rec, "name"), id: id.into(), group: stripped(rec, GROUP_KEY), ..Entry::default() };
    let trigger = flag(rec, "is_trigger");
    if let Some(list) = rec.get("io_connections").and_then(Value::as_array) {
        let logic = trigger || ["is_mover", "is_door", "is_gravity_volume"].iter().any(|k| flag(rec, k));
        io_wants(list, if logic { Kind::Logic } else { Kind::Io }, &mut e.wants);
    }
    if flag(rec, "is_mover") {
        let node = stripped(rec, "path_target");
        if !node.is_empty() {
            e.wants.push(Want::Node(node, Kind::Path));
        }
    }
    if trigger && &*stripped(rec, "trigger_action") == "teleport" {
        let node = stripped(rec, "target_node");
        if !node.is_empty() {
            e.wants.push(Want::Node(node, Kind::Teleport));
        }
    }
    e
}

fn thing_entry(kind: &str, p: &Map, io: &[Value], gen: u32) -> Entry {
    let mut e = Entry { gen, name: text(p, "name"), id: text(p, "id"), group: stripped(p, GROUP_KEY), ..Entry::default() };
    io_wants(io, if kind == "logicgate" { Kind::Logic } else { Kind::Io }, &mut e.wants);
    let mut node = |key: &str, k: Kind| {
        let n = stripped(p, key);
        if !n.is_empty() {
            e.wants.push(Want::Node(n, k));
        }
    };
    match kind {
        "pathnode" => {
            node("next_node", Kind::Next);
            e.node = true;
        }
        "monster" if flag(p, "patrol") => node("patrol_target", Kind::Patrol),
        // A Light parented to a mover ignores its path (`follows_a_path`).
        "light" if !flag(p, "parent_mover") => node("path_target", Kind::Path),
        "logiccamera" if stripped(p, "cutscene_file").is_empty() => node("path_target", Kind::Path),
        "deathmatchnode" => {
            e.nav = true;
            for n in stripped(p, "links").split([',', ' ']).filter(|n| !n.is_empty()) {
                e.wants.push(Want::Nav(n.into()));
            }
        }
        "portal" => {
            e.portal = true;
            let n = text(p, "portal_target");
            if !n.is_empty() {
                e.wants.push(Want::Portal(n));
            }
        }
        _ => {}
    }
    e
}

/// The World's names, ids and groups, as the runtime's caches hold them.
struct Finder<'a> {
    /// Brushes, then things, in the World's order.
    objects: Vec<(ObjectRef, &'a Entry)>,
    names: HashMap<&'a str, ObjectRef>,
    ids: HashMap<&'a str, ObjectRef>,
    visgroups: &'a [Visgroup],
    groups: HashMap<&'a str, Vec<ObjectRef>>,
}

impl<'a> Finder<'a> {
    /// The members with one of `ids`, or in the brush group `name`.
    fn members(&self, ids: &HashSet<&str>, name: &str) -> Vec<ObjectRef> {
        if ids.is_empty() {
            return self.groups.get(name).cloned().unwrap_or_default();
        }
        let has = |e: &Entry| (!name.is_empty() && &*e.group == name) || (!e.id.is_empty() && ids.contains(&*e.id));
        self.objects.iter().filter(|(_, e)| has(e)).map(|(o, _)| *o).collect()
    }

    /// Whom an input reaches (`IoManager::execute_input`).
    fn targets(&self, id: &str, name: &str) -> Vec<ObjectRef> {
        if !id.is_empty() {
            if let Some(o) = self.ids.get(id) {
                return vec![*o];
            }
            if let Some(g) = self.visgroups.iter().find(|g| g.id == id) {
                return self.members(&g.ids.iter().map(String::as_str).collect(), "");
            }
        }
        if name.is_empty() {
            return Vec::new();
        }
        if let Some(o) = self.names.get(name) {
            return vec![*o];
        }
        let name = py_strip(name);
        let named = self.visgroups.iter().filter(|g| g.name == name).flat_map(|g| g.ids.iter().map(String::as_str)).collect();
        self.members(&named, name)
    }
}

impl Links {
    /// Bring the links up to date with `world`. `groups` says when the
    /// visgroups may have changed.
    pub fn sync(&mut self, world: &mut World, groups: u64) -> bool {
        let mut full = false;
        let (mut stale, mut moved) = (self.groups_seen != Some(groups), false);
        self.groups_seen = Some(groups);
        let (b, t) = match self.cursors {
            None => {
                self.cursors = Some((world.subscribe_brushes(ALL), world.subscribe_things(ALL)));
                full = true;
                (Vec::new(), Vec::new())
            }
            Some((b, t)) => match (world.drain_brushes(b), world.drain_things(t)) {
                (Drained::Rows(b), Drained::Rows(t)) => (b, t),
                _ => {
                    full = true;
                    (Vec::new(), Vec::new())
                }
            },
        };
        if full {
            let w = &*world;
            let read = fio_par::map_range(w.brushes.len(), 512, |r| {
                let h = w.brushes.handle(r);
                (h.slot, brush_entry(&w.brushes.records[r], h.gen, &w.brushes.ids[r]))
            });
            file(&mut self.brushes, read);
            let read = fio_par::map_range(w.things.len(), 512, |r| {
                let h = w.things.handle(r);
                (h.slot, thing_entry(&w.things.kind[r], &w.things.props[r], &w.things.io[r], h.gen))
            });
            file(&mut self.things, read);
            stale = true;
        }
        for (slot, _) in b {
            let now = world.brushes.slot_row(slot).map(|r| brush_entry(&world.brushes.records[r], world.brushes.handle(r).gen, &world.brushes.ids[r]));
            stale |= put(&mut self.brushes, slot, now);
            moved |= self.ends.iter().any(|o| matches!(o, ObjectRef::Brush(h) if h.slot == slot));
        }
        for (slot, _) in t {
            let w = &world.things;
            let now = w.slot_row(slot).map(|r| thing_entry(&w.kind[r], &w.props[r], &w.io[r], w.handle(r).gen));
            stale |= put(&mut self.things, slot, now);
            moved |= self.ends.iter().any(|o| matches!(o, ObjectRef::Thing(h) if h.slot == slot));
        }
        if stale {
            self.resolve(world);
        }
        self.version += u64::from(stale || moved);
        stale || moved
    }

    /// Match every link's target up.
    fn resolve(&mut self, world: &World) {
        let groups = world.level_value("visgroups").map(fio_logic::groups::visgroups_from_json).unwrap_or_default();
        let at = |table: &'_ [Option<Entry>], h: Handle| table.get(h.slot as usize).and_then(Option::as_ref).map(|_| h);
        let (brushes, things) = (&self.brushes, &self.things);
        let mut f = Finder {
            objects: Vec::with_capacity(world.brushes.len() + world.things.len()),
            names: HashMap::new(),
            ids: HashMap::new(),
            visgroups: &groups,
            groups: HashMap::new(),
        };
        for h in (0..world.brushes.len()).filter_map(|r| at(brushes, world.brushes.handle(r))) {
            f.objects.push((ObjectRef::Brush(h), brushes[h.slot as usize].as_ref().expect("held")));
        }
        for h in (0..world.things.len()).filter_map(|r| at(things, world.things.handle(r))) {
            f.objects.push((ObjectRef::Thing(h), things[h.slot as usize].as_ref().expect("held")));
        }
        // The last holder of a name or an id wins, things over brushes, as
        // the runtime's caches are filled.
        let (mut nodes, mut navs, mut portals) = (HashMap::new(), HashMap::new(), HashMap::new());
        for &(o, e) in &f.objects {
            if !e.name.is_empty() {
                f.names.insert(&e.name, o);
                for (is, of) in [(e.node, &mut nodes), (e.nav, &mut navs), (e.portal, &mut portals)] {
                    if is {
                        of.insert(&*e.name, o);
                    }
                }
            }
            if !e.id.is_empty() {
                f.ids.insert(&e.id, o);
            }
            if !e.group.is_empty() {
                f.groups.entry(&e.group).or_default().push(o);
            }
        }
        let mut links = Vec::new();
        let mut seen = HashSet::new();
        let mut add = |from: ObjectRef, to: Option<ObjectRef>, kind: Kind| {
            let Some(to) = to.filter(|t| *t != from) else { return };
            // A pair is one line, whichever end names the other.
            let both = matches!(kind, Kind::Nav | Kind::Pair);
            if !(both && seen.contains(&(to, from, kind))) && seen.insert((from, to, kind)) {
                links.push(Link { from, to, kind });
            }
        };
        for &(o, e) in &f.objects {
            for w in &e.wants {
                match w {
                    Want::Io(id, name, kind) => {
                        for t in f.targets(id, name) {
                            add(o, Some(t), *kind);
                        }
                    }
                    Want::Node(n, kind) => add(o, nodes.get(&**n).copied(), *kind),
                    Want::Nav(n) => add(o, navs.get(&**n).copied(), Kind::Nav),
                    Want::Portal(n) => add(o, portals.get(&**n).copied(), Kind::Pair),
                }
            }
        }
        self.ends = links.iter().flat_map(|l| [l.from, l.to]).collect();
        self.links = links;
    }

    /// The slots of the portals.
    pub fn portals(&self) -> impl Iterator<Item = u32> + '_ {
        self.things.iter().enumerate().filter(|(_, e)| e.as_ref().is_some_and(|e| e.portal)).map(|(s, _)| s as u32)
    }

    /// The portal a portal named `target` leads to (`portal_target`).
    pub fn has_portal(&self, target: &str, but: u32) -> bool {
        !target.is_empty()
            && self.things.iter().enumerate().any(|(s, e)| s as u32 != but && e.as_ref().is_some_and(|e| e.portal && &*e.name == target))
    }
}

fn file(table: &mut Vec<Option<Entry>>, read: Vec<(u32, Entry)>) {
    table.clear();
    for (slot, e) in read {
        put(table, slot, Some(e));
    }
}

/// Whether that changed what the matching reads.
fn put(table: &mut Vec<Option<Entry>>, slot: u32, now: Option<Entry>) -> bool {
    let s = slot as usize;
    if table.len() <= s {
        table.resize(s + 1, None);
    }
    let changed = table[s] != now;
    table[s] = now;
    changed
}

/// Where a link's end is: the object's position.
pub fn position(world: &World, o: ObjectRef) -> Option<[f64; 3]> {
    let p = match o {
        ObjectRef::Brush(h) => world.brushes.pos[world.brushes.row(h)?],
        ObjectRef::Thing(h) => world.things.pos[world.things.row(h)?],
    };
    Some([p.x, p.y, p.z])
}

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
//! changed that a link was looked for by. An object that merely moved keeps its links: only their ends do.

use std::collections::{HashMap, HashSet};

use fio_json::{Map, Value};
use fio_logic::connection::OutputConnection;
use fio_logic::groups::{Visgroup, GROUP_KEY};
use fio_logic::pystr::{py_str, py_strip};
use fio_world::journal::{Cursor, Drained, ALL, MOVED, VISIBILITY};
use fio_world::{Handle, ObjectRef, World};

/// What a link stands for; how it looks follows from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// An I/O connection of a trigger, mover, door, gravity volume, section or gate.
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
    /// The slots of the links' ends: whether a brush's, which.
    ends: HashSet<(bool, u32)>,
    /// Every name and id a link was looked for by: nothing else an object is
    /// called makes, moves or ends one.
    sought: HashSet<Box<str>>,
    /// The ends that moved, since [`Links::take_moved`].
    moved: HashSet<(bool, u32)>,
    /// How often the links were matched up.
    pub resolved: usize,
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
    let mut e = Entry {
        gen,
        name: text(rec, "name"),
        id: id.into(),
        group: stripped(rec, GROUP_KEY),
        ..Entry::default()
    };
    let trigger = flag(rec, "is_trigger");
    if let Some(list) = rec.get("io_connections").and_then(Value::as_array) {
        let logic = trigger
            || ["is_mover", "is_door", "is_gravity_volume", "is_section"]
                .iter()
                .any(|k| flag(rec, k));
        io_wants(
            list,
            if logic { Kind::Logic } else { Kind::Io },
            &mut e.wants,
        );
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
    let mut e = Entry {
        gen,
        name: text(p, "name"),
        id: text(p, "id"),
        group: stripped(p, GROUP_KEY),
        ..Entry::default()
    };
    io_wants(
        io,
        if kind == "logicgate" {
            Kind::Logic
        } else {
            Kind::Io
        },
        &mut e.wants,
    );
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
            for n in stripped(p, "links")
                .split([',', ' '])
                .filter(|n| !n.is_empty())
            {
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

/// Whether an object is a brush, and its slot.
pub(crate) fn end_of(o: ObjectRef) -> (bool, u32) {
    match o {
        ObjectRef::Brush(h) => (true, h.slot),
        ObjectRef::Thing(h) => (false, h.slot),
    }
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
        let has = |e: &Entry| {
            (!name.is_empty() && &*e.group == name) || (!e.id.is_empty() && ids.contains(&*e.id))
        };
        self.objects
            .iter()
            .filter(|(_, e)| has(e))
            .map(|(o, _)| *o)
            .collect()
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
        let named = self
            .visgroups
            .iter()
            .filter(|g| g.name == name)
            .flat_map(|g| g.ids.iter().map(String::as_str))
            .collect();
        self.members(&named, name)
    }
}

impl Links {
    /// Bring the links up to date with `world`. `groups` says when the
    /// visgroups may have changed.
    pub fn sync(&mut self, world: &mut World, groups: u64) -> bool {
        let mut full = false;
        let mut stale = self.groups_seen != Some(groups);
        let mut moved = false;
        self.groups_seen = Some(groups);
        let (b, t) = match self.cursors {
            None => {
                self.cursors = Some((
                    world.subscribe_brushes(ALL & !VISIBILITY),
                    world.subscribe_things(ALL & !VISIBILITY),
                ));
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
                (
                    h.slot,
                    brush_entry(&w.brushes.records[r], h.gen, &w.brushes.ids[r]),
                )
            });
            file(&mut self.brushes, read);
            let read = fio_par::map_range(w.things.len(), 512, |r| {
                let h = w.things.handle(r);
                (
                    h.slot,
                    thing_entry(
                        &w.things.kind[r],
                        &w.things.props[r],
                        &w.things.io[r],
                        h.gen,
                    ),
                )
            });
            file(&mut self.things, read);
            stale = true;
        }
        for (slot, what) in b {
            let now = world.brushes.slot_row(slot).map(|r| {
                brush_entry(
                    &world.brushes.records[r],
                    world.brushes.handle(r).gen,
                    &world.brushes.ids[r],
                )
            });
            stale |= put(&mut self.brushes, slot, now, &self.sought);
            if what & MOVED != 0 && self.ends.contains(&(true, slot)) {
                self.moved.insert((true, slot));
                moved = true;
            }
        }
        for (slot, what) in t {
            let w = &world.things;
            let now = w
                .slot_row(slot)
                .map(|r| thing_entry(&w.kind[r], &w.props[r], &w.io[r], w.handle(r).gen));
            stale |= put(&mut self.things, slot, now, &self.sought);
            if what & MOVED != 0 && self.ends.contains(&(false, slot)) {
                self.moved.insert((false, slot));
                moved = true;
            }
        }
        if stale {
            self.resolve(world);
        }
        self.version += u64::from(stale || moved);
        stale || moved
    }

    /// Match every link's target up.
    fn resolve(&mut self, world: &World) {
        let groups = world
            .level_value("visgroups")
            .map(fio_logic::groups::visgroups_from_json)
            .unwrap_or_default();
        let f = self.finder(world, &groups);
        let (mut nodes, mut navs, mut portals) = (HashMap::new(), HashMap::new(), HashMap::new());
        for &(o, e) in f.objects.iter().filter(|(_, e)| !e.name.is_empty()) {
            for (is, of) in [
                (e.node, &mut nodes),
                (e.nav, &mut navs),
                (e.portal, &mut portals),
            ] {
                if is {
                    of.insert(&*e.name, o);
                }
            }
        }
        let mut links = Vec::new();
        let mut seen = HashSet::new();
        let mut add = |from: ObjectRef, to: Option<ObjectRef>, kind: Kind| {
            let Some(to) = to.filter(|t| *t != from) else {
                return;
            };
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
        // What `Finder::targets` and the maps above were asked for: a
        // visgroup that is sought is sought by its members' ids.
        let mut sought: HashSet<Box<str>> = HashSet::new();
        for w in f.objects.iter().flat_map(|(_, e)| &e.wants) {
            match w {
                Want::Io(id, name, _) => {
                    sought.extend([id.clone(), name.clone(), py_strip(name).into()])
                }
                Want::Node(n, _) | Want::Nav(n) | Want::Portal(n) => {
                    sought.insert(n.clone());
                }
            }
        }
        for g in &groups {
            if sought.contains(&*g.id) || sought.contains(&*g.name) {
                sought.extend(g.ids.iter().map(|id| (&**id).into()));
            }
        }
        sought.remove("");
        self.ends = links
            .iter()
            .flat_map(|l| [end_of(l.from), end_of(l.to)])
            .collect();
        self.sought = sought;
        self.links = links;
        self.resolved += 1;
    }

    /// The ends that have moved since this was last asked ([`end_of`]).
    pub(crate) fn take_moved(&mut self) -> HashSet<(bool, u32)> {
        std::mem::take(&mut self.moved)
    }

    fn finder<'a>(&'a self, world: &World, visgroups: &'a [Visgroup]) -> Finder<'a> {
        let at = |table: &'a [Option<Entry>], h: Handle| {
            table.get(h.slot as usize).and_then(Option::as_ref)
        };
        let mut f = Finder {
            objects: Vec::with_capacity(world.brushes.len() + world.things.len()),
            names: HashMap::new(),
            ids: HashMap::new(),
            visgroups,
            groups: HashMap::new(),
        };
        let brushes = (0..world.brushes.len()).map(|r| world.brushes.handle(r));
        f.objects
            .extend(brushes.filter_map(|h| Some((ObjectRef::Brush(h), at(&self.brushes, h)?))));
        let things = (0..world.things.len()).map(|r| world.things.handle(r));
        f.objects
            .extend(things.filter_map(|h| Some((ObjectRef::Thing(h), at(&self.things, h)?))));
        // The last holder of a name or an id wins, things over brushes, as
        // the runtime's caches are filled.
        for &(o, e) in &f.objects {
            if !e.name.is_empty() {
                f.names.insert(&e.name, o);
            }
            if !e.id.is_empty() {
                f.ids.insert(&e.id, o);
            }
            if !e.group.is_empty() {
                f.groups.entry(&e.group).or_default().push(o);
            }
        }
        f
    }

    /// The slots of the portals.
    pub fn portals(&self) -> impl Iterator<Item = u32> + '_ {
        self.things
            .iter()
            .enumerate()
            .filter(|(_, e)| e.as_ref().is_some_and(|e| e.portal))
            .map(|(s, _)| s as u32)
    }

    /// The portal a portal named `target` leads to (`portal_target`).
    pub fn has_portal(&self, target: &str, but: u32) -> bool {
        !target.is_empty()
            && self.things.iter().enumerate().any(|(s, e)| {
                s as u32 != but && e.as_ref().is_some_and(|e| e.portal && &*e.name == target)
            })
    }
}

/// One I/O wire into or out of an object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wire {
    pub from: ObjectRef,
    pub to: ObjectRef,
    /// `OnTrigger → Open`.
    pub text: String,
}

/// The connections `o` carries, as its record has them.
fn connections(world: &World, o: ObjectRef) -> &[Value] {
    match o {
        ObjectRef::Brush(h) => {
            let rec = world.brushes.row(h).map(|r| &world.brushes.records[r]);
            rec.and_then(|r| r.get("io_connections"))
                .and_then(Value::as_array)
                .map_or(&[], |v| v)
        }
        ObjectRef::Thing(h) => world.things.row(h).map_or(&[], |r| &world.things.io[r]),
    }
}

/// `resolve_entity_links`: every I/O wire out of `target` (found as the
/// wire firing now would find it; a group is one to each member), then
/// every one into it, by its UUID and by its name. A wire to itself, or to
/// nothing, is left out.
pub fn wires_of(world: &World, target: ObjectRef) -> Vec<Wire> {
    let mut links = Links::default();
    let w = world;
    let read = fio_par::map_range(w.brushes.len(), 512, |r| {
        let h = w.brushes.handle(r);
        (
            h.slot,
            brush_entry(&w.brushes.records[r], h.gen, &w.brushes.ids[r]),
        )
    });
    file(&mut links.brushes, read);
    let read = fio_par::map_range(w.things.len(), 512, |r| {
        let h = w.things.handle(r);
        (
            h.slot,
            thing_entry(
                &w.things.kind[r],
                &w.things.props[r],
                &w.things.io[r],
                h.gen,
            ),
        )
    });
    file(&mut links.things, read);
    let groups = world
        .level_value("visgroups")
        .map(fio_logic::groups::visgroups_from_json)
        .unwrap_or_default();
    let f = links.finder(world, &groups);
    let Some((_, me)) = f.objects.iter().find(|(o, _)| *o == target) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut add = |from: ObjectRef, to: ObjectRef, c: &OutputConnection| {
        let output = if c.output_name.is_empty() {
            "?"
        } else {
            &c.output_name
        };
        let text = if c.input_name.is_empty() {
            output.to_string()
        } else {
            format!("{output} → {}", c.input_name)
        };
        out.push(Wire { from, to, text });
    };
    let read = |o: ObjectRef| {
        connections(world, o)
            .iter()
            .filter_map(|v| OutputConnection::from_value(v).ok())
    };
    for c in read(target) {
        for to in f.targets(&c.target_id, &c.target_name) {
            if to != target {
                add(target, to, &c);
            }
        }
    }
    for &(o, _) in f
        .objects
        .iter()
        .filter(|(o, e)| *o != target && !e.wants.is_empty())
    {
        for c in read(o) {
            let by_id = !me.id.is_empty() && *c.target_id == *me.id;
            if by_id || (!me.name.is_empty() && *c.target_name == *me.name) {
                add(o, target, &c);
            }
        }
    }
    // The `target` of a map from before connections.
    for (r, rec) in world.brushes.records.iter().enumerate() {
        let from = ObjectRef::Brush(world.brushes.handle(r));
        let old = rec.get("target").and_then(Value::as_str).unwrap_or("");
        let this = !old.is_empty() && (*old == *me.name || *old == *me.id);
        if this && from != target && (flag(rec, "is_trigger") || flag(rec, "is_mover")) {
            out.push(Wire {
                from,
                to: target,
                text: "target".into(),
            });
        }
    }
    out
}

fn file(table: &mut Vec<Option<Entry>>, read: Vec<(u32, Entry)>) {
    table.clear();
    for (slot, e) in read {
        hold(table, slot, Some(e));
    }
}

fn hold(table: &mut Vec<Option<Entry>>, slot: u32, now: Option<Entry>) -> Option<Entry> {
    let s = slot as usize;
    if table.len() <= s {
        table.resize(s + 1, None);
    }
    std::mem::replace(&mut table[s], now)
}

/// Whether that may make, move or end a link: one of its own, or of an
/// object `sought` by the name, id or group it had or has now.
fn put(
    table: &mut Vec<Option<Entry>>,
    slot: u32,
    now: Option<Entry>,
    sought: &HashSet<Box<str>>,
) -> bool {
    let old = hold(table, slot, now);
    match (&old, &table[slot as usize]) {
        (Some(a), Some(b)) if a.gen == b.gen => {
            let is = |e: &Entry| (e.node, e.nav, e.portal);
            let called = |a: &str, b: &str| a != b && (sought.contains(a) || sought.contains(b));
            a.wants != b.wants
                || (is(a) != is(b) && sought.contains(&b.name))
                || called(&a.name, &b.name)
                || called(&a.id, &b.id)
                || called(&a.group, &b.group)
        }
        // One came, or went, or both.
        (a, b) => [a, b].into_iter().flatten().any(|e| {
            !e.wants.is_empty()
                || [&e.name, &e.id, &e.group]
                    .iter()
                    .any(|n| sought.contains(*n))
        }),
    }
}

/// Where a link's end is: the object's position.
pub fn position(world: &World, o: ObjectRef) -> Option<[f64; 3]> {
    let p = match o {
        ObjectRef::Brush(h) => world.brushes.pos[world.brushes.row(h)?],
        ObjectRef::Thing(h) => world.things.pos[world.things.row(h)?],
    };
    Some([p.x, p.y, p.z])
}

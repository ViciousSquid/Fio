//! Patrols and mover paths as the Navigation tab shows and edits them.
//!
//! They are not kept anywhere: a path is PathNodes one after another by
//! `next_node`, from the one a monster (`patrol_target`) or a mover, light
//! or camera (`path_target`) starts for, and is read from the World each
//! time. An edit writes those same properties, as one undo step. Stops are
//! referred to by UUID here; between themselves they go by name, as Python's
//! do.

use std::collections::{HashMap, HashSet};

use fio_json::{Map, Value};
use fio_logic::pystr::{py_str, py_strip};
use fio_world::{Handle, ObjectRef, World};

use crate::editor::Editor;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PathKind {
    /// Walked by monsters.
    Patrol,
    /// Taken by movers, lights and cameras.
    Mover,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub id: String,
    pub name: String,
    pub thing: Handle,
    pub pos: [f64; 3],
}

/// One patrol or mover path.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub kind: PathKind,
    /// In order, from where it starts.
    pub stops: Vec<Stop>,
    /// The stop the last one leads back to.
    pub back_to: Option<usize>,
    /// Who takes it, in the World's order.
    pub users: Vec<ObjectRef>,
}

impl Path {
    /// What it is known by: the UUID of the stop it starts at.
    pub fn id(&self) -> &str {
        self.stops.first().map_or("", |s| &s.id)
    }

    pub fn stop(&self, id: &str) -> Option<usize> {
        self.stops.iter().position(|s| s.id == id)
    }

    /// Its legs: from one stop to the next.
    pub fn legs(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let last = self.stops.len().wrapping_sub(1);
        (1..self.stops.len())
            .map(|i| (i - 1, i))
            .chain(self.back_to.map(|b| (last, b)))
    }
}

/// `str(value or '').strip()`.
fn word(p: &Map, key: &str) -> String {
    match p.get(key) {
        Some(v) if v.truthy() => py_strip(&py_str(v)).to_string(),
        _ => String::new(),
    }
}

fn flag(p: &Map, key: &str) -> bool {
    p.get(key).is_some_and(Value::truthy)
}

fn fields(w: &World, o: ObjectRef) -> Option<&Map> {
    match o {
        ObjectRef::Brush(h) => w.brushes.row(h).map(|r| &w.brushes.records[r]),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| &w.things.props[r]),
    }
}

/// What may start for a stop ([`start_key`]) or lead to one, in the World's
/// order.
fn walkers(w: &World) -> Vec<ObjectRef> {
    let mover = fio_world::store::brush_flags::MOVER;
    let brushes = (w.brushes.flags.iter().enumerate()).filter(|(_, f)| *f & mover != 0);
    let brushes = brushes.map(|(r, _)| ObjectRef::Brush(w.brushes.handle(r)));
    let mut rows: Vec<usize> = ["monster", "light", "logiccamera", "pathnode"]
        .iter()
        .flat_map(|k| w.things.of_kind(k))
        .collect();
    rows.sort_unstable();
    brushes
        .chain(
            rows.into_iter()
                .map(|r| ObjectRef::Thing(w.things.handle(r))),
        )
        .collect()
}

/// The property by which `o` starts for a stop, if it is one to take a path.
pub fn start_key(w: &World, o: ObjectRef) -> Option<(PathKind, &'static str)> {
    match o {
        ObjectRef::Brush(h) => {
            flag(w.brushes.record(h)?, "is_mover").then_some((PathKind::Mover, "path_target"))
        }
        ObjectRef::Thing(h) => match &*w.things.kind[w.things.row(h)?] {
            "monster" => Some((PathKind::Patrol, "patrol_target")),
            "light" | "logiccamera" => Some((PathKind::Mover, "path_target")),
            _ => None,
        },
    }
}

/// The stop `o` starts for now.
fn starts_for(w: &World, o: ObjectRef) -> Option<(PathKind, String)> {
    let (kind, key) = start_key(w, o)?;
    let p = fields(w, o)?;
    // A patrol node left from before Patrol was unticked is not walked; a
    // light on a mover and a camera with a cutscene ignore theirs.
    let idle = match o {
        ObjectRef::Brush(_) => false,
        ObjectRef::Thing(_) if kind == PathKind::Patrol => !flag(p, "patrol"),
        ObjectRef::Thing(_) => flag(p, "parent_mover") || !word(p, "cutscene_file").is_empty(),
    };
    let name = word(p, key);
    (!idle && !name.is_empty()).then_some((kind, name))
}

/// A path being put together, its stops by row.
struct Found {
    kind: PathKind,
    rows: Vec<usize>,
    back_to: Option<usize>,
    users: Vec<ObjectRef>,
}

/// Every patrol and mover path of the map, patrols first. One that starts
/// part-way along another of its kind is that one, with one more user.
/// Stops in a row that nobody takes are a patrol without a walker; a node
/// that leads nowhere and is led to by nothing (a teleport's end) is none.
pub fn paths(w: &World) -> Vec<Path> {
    let t = &w.things;
    let nodes: Vec<usize> = t.of_kind("pathnode");
    if nodes.is_empty() {
        return Vec::new();
    }
    // The last of a name is the one found, as the runtime's caches are filled.
    let by_name: HashMap<String, usize> = nodes
        .iter()
        .map(|&r| (word(&t.props[r], "name"), r))
        .filter(|(n, _)| !n.is_empty())
        .collect();
    let next: HashMap<usize, usize> = (nodes.iter())
        .filter_map(|&r| Some((r, *by_name.get(&word(&t.props[r], "next_node"))?)))
        .filter(|(r, n)| r != n)
        .collect();
    let walk = |from: usize| {
        let (mut rows, mut seen) = (vec![from], HashMap::from([(from, 0)]));
        while let Some(&n) = next.get(&rows[rows.len() - 1]) {
            if let Some(&i) = seen.get(&n) {
                return (rows, Some(i));
            }
            seen.insert(n, rows.len());
            rows.push(n);
        }
        (rows, None)
    };
    let mut starts: Vec<(PathKind, usize, Vec<ObjectRef>)> = Vec::new();
    for o in walkers(w) {
        let Some((kind, name)) = starts_for(w, o) else {
            continue;
        };
        let Some(&r) = by_name.get(&name) else {
            continue;
        };
        match starts.iter_mut().find(|s| s.0 == kind && s.1 == r) {
            Some(s) => s.2.push(o),
            None => starts.push((kind, r, vec![o])),
        }
    }
    // What no user reaches: from the stops nothing leads to, then what is
    // left of loops.
    let mut taken: HashSet<usize> = starts.iter().flat_map(|s| walk(s.1).0).collect();
    let led_to: HashSet<usize> = next.values().copied().collect();
    for heads in [true, false] {
        for &r in &nodes {
            if !taken.contains(&r) && next.contains_key(&r) && (!heads || !led_to.contains(&r)) {
                taken.extend(walk(r).0);
                starts.push((PathKind::Patrol, r, Vec::new()));
            }
        }
    }
    let mut found: Vec<Found> = (starts.into_iter())
        .map(|(kind, r, users)| {
            let (rows, back_to) = walk(r);
            Found {
                kind,
                rows,
                back_to,
                users,
            }
        })
        .collect();
    // Longest first, so that a part finds its whole; the sort is stable.
    found.sort_by_key(|f| std::cmp::Reverse(f.rows.len()));
    let mut whole: Vec<Found> = Vec::new();
    for f in found {
        match whole
            .iter_mut()
            .find(|h| h.kind == f.kind && f.rows.iter().all(|r| h.rows.contains(r)))
        {
            Some(h) => h.users.extend(f.users),
            None => whole.push(f),
        }
    }
    whole.sort_by_key(|f| (f.kind == PathKind::Mover, f.rows[0]));
    let stop = |r: usize| Stop {
        id: t.ids[r].to_string(),
        name: word(&t.props[r], "name"),
        thing: t.handle(r),
        pos: t.pos[r].into(),
    };
    (whole.into_iter())
        .map(|f| Path {
            kind: f.kind,
            stops: f.rows.into_iter().map(stop).collect(),
            back_to: f.back_to,
            users: f.users,
        })
        .collect()
}

/// A change to a path. Stops are named by UUID.
#[derive(Clone, Debug, PartialEq)]
pub enum PathEdit {
    /// Stops at `at` after `after`, the last leading on to what that one led
    /// to.
    Add { after: String, at: Vec<[f64; 3]> },
    /// Stops one after another (a new path, or a recorded walk), taken by
    /// `users` from now on.
    New {
        stops: Vec<[f64; 3]>,
        back: bool,
        users: Vec<ObjectRef>,
    },
    /// `from` leads to `to`; to none, the path ends there.
    Lead { from: String, to: Option<String> },
    /// Take stops out; joined, the one before leads to the one after.
    Remove { stops: Vec<String>, join: bool },
    /// Go through them the other way.
    Reverse { stops: Vec<String> },
    /// These take the path from `start`.
    Give {
        start: String,
        users: Vec<ObjectRef>,
    },
    /// Moves of one `run` (a drag; not 0) are one step.
    Move {
        stops: Vec<(String, [f64; 3])>,
        run: u64,
    },
}

impl PathEdit {
    pub fn label(&self) -> &'static str {
        match self {
            PathEdit::Add { .. } => "Add stop",
            PathEdit::New { .. } => "New path",
            PathEdit::Lead { .. } => "Link stops",
            PathEdit::Remove { .. } => "Delete stop",
            PathEdit::Reverse { .. } => "Reverse path",
            PathEdit::Give { .. } => "Give path",
            PathEdit::Move { .. } => "Move stop",
        }
    }
}

impl Editor {
    fn stop(&self, id: &str) -> Option<Handle> {
        let t = &self.world.things;
        t.of_kind("pathnode")
            .into_iter()
            .find(|&r| &*t.ids[r] == id)
            .map(|r| t.handle(r))
    }

    fn stops(&self, ids: &[String]) -> Option<Vec<Handle>> {
        ids.iter().map(|id| self.stop(id)).collect()
    }

    fn word_of(&self, h: Handle, key: &str) -> String {
        self.world
            .things
            .row(h)
            .map_or(String::new(), |r| word(&self.world.things.props[r], key))
    }

    /// Its name, given one of its own if it has none or shares it: stops are
    /// led to by name.
    fn own_name(&mut self, h: Handle) -> String {
        let name = self.word_of(h, "name");
        let holders = self
            .world
            .things
            .props
            .iter()
            .filter(|p| word(p, "name") == name)
            .count();
        if !name.is_empty() && holders == 1 {
            return name;
        }
        let new = self.copy_name(if name.is_empty() { "PathNode" } else { &name });
        self.put_word(ObjectRef::Thing(h), "name", &new);
        new
    }

    fn put_word(&mut self, o: ObjectRef, key: &str, to: &str) {
        self.edit_fields(o, |p| {
            p.insert(key, Value::Str(to.into()));
        });
    }

    fn lead(&mut self, h: Handle, to: &str) {
        self.put_word(ObjectRef::Thing(h), "next_node", to);
    }

    fn new_stop(&mut self, at: [f64; 3]) -> Option<Handle> {
        self.add_entity("PathNode", at, &Map::new()).ok()
    }

    fn give(&mut self, start: Handle, users: &[ObjectRef]) {
        let name = self.own_name(start);
        for &o in users {
            let Some((kind, key)) = start_key(&self.world, o) else {
                continue;
            };
            self.edit_fields(o, |p| {
                p.insert(key, Value::Str(name.clone()));
                if kind == PathKind::Patrol {
                    p.insert("patrol", Value::Bool(true));
                }
            });
        }
    }

    /// Carry out `e` as one undo step: the stops it made; `None` when a stop
    /// it names is not there.
    pub fn edit_path(&mut self, e: &PathEdit) -> Option<Vec<ObjectRef>> {
        if let PathEdit::Move { stops, run } = e {
            let all = stops
                .iter()
                .map(|(id, at)| Some((self.stop(id)?, *at)))
                .collect::<Option<Vec<_>>>()?;
            self.burst(*run, e.label(), |ed| {
                let mut moved = false;
                for (h, at) in all {
                    moved |= ed.set_thing_pos(h, at);
                }
                moved
            });
            return Some(Vec::new());
        }
        self.begin(e.label());
        let done = self.path_edit(e);
        match done {
            Some(_) => self.commit(),
            None => self.abort(),
        }
        done
    }

    fn path_edit(&mut self, e: &PathEdit) -> Option<Vec<ObjectRef>> {
        let mut made = Vec::new();
        match e {
            PathEdit::Move { .. } => {}
            PathEdit::Add { after, at } => {
                let from = self.stop(after)?;
                let on = self.word_of(from, "next_node");
                // Whom the stop is for goes with the path.
                let r = self.world.things.row(from)?;
                let whom = self.world.things.props[r].get("affects_type").cloned();
                let mut last = from;
                for at in at {
                    let new = self.new_stop(*at)?;
                    if let Some(whom) = whom.clone() {
                        self.edit_fields(ObjectRef::Thing(new), |p| {
                            p.insert("affects_type", whom);
                        });
                    }
                    let name = self.own_name(new);
                    self.lead(last, &name);
                    made.push(ObjectRef::Thing(new));
                    last = new;
                }
                self.lead(last, &on);
            }
            PathEdit::New { stops, back, users } => {
                let new = stops
                    .iter()
                    .map(|at| self.new_stop(*at))
                    .collect::<Option<Vec<_>>>()?;
                let names: Vec<String> = new.iter().map(|h| self.own_name(*h)).collect();
                for (i, h) in new.iter().enumerate() {
                    match names.get(i + 1) {
                        Some(n) => self.lead(*h, n),
                        None if *back && i > 0 => self.lead(*h, &names[0]),
                        None => {}
                    }
                }
                self.give(*new.first()?, users);
                made.extend(new.into_iter().map(ObjectRef::Thing));
            }
            PathEdit::Lead { from, to } => {
                let from = self.stop(from)?;
                let to = match to {
                    Some(id) => {
                        let to = self.stop(id).filter(|t| *t != from)?;
                        self.own_name(to)
                    }
                    None => String::new(),
                };
                self.lead(from, &to);
            }
            PathEdit::Remove { stops, join } => self.remove_stops(&self.stops(stops)?, *join),
            PathEdit::Reverse { stops } => {
                let all = self.stops(stops)?;
                let last = *all.last()?;
                let names: Vec<String> = all.iter().map(|h| self.own_name(*h)).collect();
                let back = self.word_of(last, "next_node") == names[0];
                let users: Vec<ObjectRef> = walkers(&self.world);
                let users: Vec<ObjectRef> = users
                    .into_iter()
                    .filter(|o| starts_for(&self.world, *o).is_some_and(|(_, n)| n == names[0]))
                    .collect();
                for (i, h) in all.iter().enumerate() {
                    let to = match i {
                        0 if back => names[names.len() - 1].as_str(),
                        0 => "",
                        _ => &names[i - 1],
                    };
                    self.lead(*h, to);
                }
                // Who began at one end begins at the other; round a loop,
                // where they did.
                if !back {
                    self.give(last, &users);
                }
            }
            PathEdit::Give { start, users } => {
                let start = self.stop(start)?;
                self.give(start, users);
            }
        }
        Some(made)
    }

    /// What led to one that goes leads past it (`join`), or nowhere; who
    /// started for one starts for the next that is left either way.
    fn remove_stops(&mut self, gone: &[Handle], join: bool) {
        let on: HashMap<String, String> = gone
            .iter()
            .map(|h| (self.word_of(*h, "name"), self.word_of(*h, "next_node")))
            .collect();
        let past = |name: &str| {
            let mut at = name;
            for _ in 0..=on.len() {
                match on.get(at) {
                    Some(n) => at = n,
                    None => return at.to_string(),
                }
            }
            String::new()
        };
        let w = &self.world;
        let mut puts: Vec<(ObjectRef, &'static str, String)> = Vec::new();
        for o in walkers(w) {
            let Some(p) = fields(w, o) else { continue };
            let node = matches!(o, ObjectRef::Thing(h) if w.things.row(h).is_some_and(|r| &*w.things.kind[r] == "pathnode") && !gone.contains(&h));
            let key = if node {
                "next_node"
            } else {
                start_key(w, o).map_or("", |k| k.1)
            };
            let was = word(p, key);
            if key.is_empty() || !on.contains_key(&was) {
                continue;
            }
            let to = if node && !join {
                String::new()
            } else {
                past(&was)
            };
            // (Left alone of a loop, a stop does not lead to itself.)
            let to = if node && to == word(p, "name") {
                String::new()
            } else {
                to
            };
            puts.push((o, key, to));
        }
        for (o, key, to) in puts {
            self.put_word(o, key, &to);
        }
        for h in gone {
            self.remove_object(ObjectRef::Thing(*h));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Command;

    /// A guard walking a loop of three, a second guard from its middle, a
    /// lift between two, two stops nobody takes, a teleport's end.
    fn map() -> Editor {
        let node = |n: &str, x: i32, next: &str| {
            format!(
                r#"{{"type":"path_node","pos":[{x},40,0],"id":"id-{n}","properties":{{"id":"id-{n}","name":"{n}","next_node":"{next}","affects_type":"human"}}}}"#
            )
        };
        let guard = |n: &str, to: &str| {
            format!(
                r#"{{"type":"monster","pos":[0,48,0],"id":"id-{n}","properties":{{"id":"id-{n}","name":"{n}","patrol":true,"patrol_target":"{to}"}}}}"#
            )
        };
        let things = [
            node("a", 0, "b"),
            node("b", 100, "c"),
            node("c", 200, "a"),
            node("low", 0, "high"),
            node("high", 0, ""),
            node("x", 500, "y"),
            node("y", 600, ""),
            node("alone", 900, ""),
            guard("Guard", "a"),
            guard("Second", "b"),
        ];
        let lift = r#"{"id":"id-lift","name":"Lift","pos":[0,0,0],"size":[64,8,64],"is_mover":true,"path_target":"low"}"#;
        let text = format!(r#"{{"brushes":[{lift}],"things":[{}]}}"#, things.join(","));
        let doc = fio_json::parse(&text).unwrap();
        Editor::load_doc(
            &doc,
            crate::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap()
    }

    fn shown(ed: &Editor) -> Vec<(PathKind, String, Option<usize>, usize)> {
        let names = |p: &Path| {
            p.stops
                .iter()
                .map(|s| &*s.name)
                .collect::<Vec<_>>()
                .join(" ")
        };
        paths(&ed.world)
            .iter()
            .map(|p| (p.kind, names(p), p.back_to, p.users.len()))
            .collect()
    }

    fn row(ed: &Editor, name: &str) -> usize {
        let t = &ed.world.things;
        (0..t.len())
            .find(|&r| word(&t.props[r], "name") == name)
            .unwrap()
    }

    fn id(ed: &Editor, name: &str) -> String {
        ed.world.things.ids[row(ed, name)].to_string()
    }

    #[test]
    fn paths_are_read_from_the_map() {
        use PathKind::{Mover, Patrol};
        let ed = map();
        let want = [
            (Patrol, "a b c".into(), Some(0), 2),
            (Patrol, "x y".into(), None, 0),
            (Mover, "low high".into(), None, 1),
        ];
        assert_eq!(shown(&ed), want);
        assert_eq!(
            paths(&ed.world)[0].legs().collect::<Vec<_>>(),
            [(0, 1), (1, 2), (2, 0)]
        );
    }

    #[test]
    fn a_stop_is_added_and_taken_out_as_one_step() {
        let mut ed = map();
        let before = shown(&ed);
        let e = PathEdit::Add {
            after: id(&ed, "a"),
            at: vec![[50.0, 40.0, 9.0]],
        };
        let made = ed.edit_path(&e).unwrap();
        let ObjectRef::Thing(h) = made[0] else {
            panic!("a stop")
        };
        let new = ed.word_of(h, "name");
        assert_eq!(shown(&ed)[0].1, format!("a {new} b c"));
        assert_eq!(ed.word_of(h, "affects_type"), "human");
        let e = PathEdit::Remove {
            stops: vec![id(&ed, "a"), id(&ed, &new)],
            join: true,
        };
        ed.edit_path(&e).unwrap();
        // The guard that began at `a` begins at `b`; the loop still closes.
        assert_eq!(shown(&ed)[0], (PathKind::Patrol, "b c".into(), Some(0), 2));
        ed.undo();
        ed.undo();
        assert_eq!(shown(&ed), before);
        assert_eq!(
            ed.edit_path(&PathEdit::Add {
                after: "none".into(),
                at: vec![[0.0; 3]]
            }),
            None
        );
        assert_eq!(shown(&ed), before);
    }

    #[test]
    fn a_new_path_is_given_to_who_is_to_take_it() {
        let mut ed = map();
        let second = ObjectRef::Thing(ed.world.things.handle(row(&ed, "Second")));
        let stops = vec![[0.0, 40.0, 0.0], [10.0, 40.0, 0.0], [20.0, 40.0, 0.0]];
        ed.apply(&Command::Path(PathEdit::New {
            stops,
            back: true,
            users: vec![second],
        }));
        let last = paths(&ed.world)
            .into_iter()
            .find(|p| p.users == [second])
            .unwrap();
        assert_eq!((last.stops.len(), last.back_to), (3, Some(0)));
        let steps = ed.history.undo_len();
        for x in 0..9 {
            ed.apply(&Command::Path(PathEdit::Move {
                stops: vec![(last.id().into(), [f64::from(x), 40.0, 5.0])],
                run: 3,
            }));
        }
        assert_eq!(ed.history.undo_len(), steps + 1, "a drag is one step");
    }

    #[test]
    fn a_path_is_turned_round_and_cut() {
        let mut ed = map();
        let stops = ["low", "high"].map(|n| id(&ed, n)).to_vec();
        ed.edit_path(&PathEdit::Reverse { stops }).unwrap();
        assert_eq!(shown(&ed)[2], (PathKind::Mover, "high low".into(), None, 1));
        let stops = ["a", "b", "c"].map(|n| id(&ed, n)).to_vec();
        ed.edit_path(&PathEdit::Reverse { stops }).unwrap();
        assert_eq!(
            shown(&ed)[0],
            (PathKind::Patrol, "a c b".into(), Some(0), 2)
        );
        let from = id(&ed, "b");
        ed.edit_path(&PathEdit::Lead { from, to: None }).unwrap();
        assert_eq!(shown(&ed)[0], (PathKind::Patrol, "a c b".into(), None, 2));
    }
}

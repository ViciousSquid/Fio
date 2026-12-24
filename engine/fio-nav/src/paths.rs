//! Patrols and mover paths, read from the map. They are its PathNodes and
//! the monsters' and movers' own properties, and stay there: this is only
//! how they look beside the meshes. Editing one edits those.

use crate::P3;
use fio_json::{Map, Value};
use fio_world::World;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainKind {
    Patrol,
    Mover,
}

/// A PathNode, as a stop.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    /// The PathNode's UUID and name.
    pub id: String,
    pub name: String,
    pub pos: P3,
    pub speed: f64,
    pub wait: f64,
    pub radius: f64,
}

/// A monster that walks a patrol, or a mover that follows a path.
#[derive(Clone, Debug, PartialEq)]
pub struct User {
    /// Its UUID and name.
    pub id: String,
    pub name: String,
    /// A monster's `patrol_mode`: `loop`, `ping_pong` or `once`. A mover's:
    /// empty.
    pub mode: String,
    /// It is told to go (`patrol`, a mover's `start_on`).
    pub going: bool,
    /// A monster's kind, body (wide, tall) and Navigation row
    /// ([`crate::Navigation::mesh_of`]).
    pub flying: bool,
    pub body: (f64, f64),
    pub navigation: String,
}

/// A patrol or a mover's path: the stops from the first, as their
/// `next_node` says.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub kind: ChainKind,
    pub stops: Vec<Stop>,
    /// The stop the last one leads back to, by its place in `stops`.
    pub back_to: Option<usize>,
    /// Who uses it (from any of its stops on); empty: nobody.
    pub users: Vec<User>,
}

impl Chain {
    /// Its UUID: its first stop's.
    pub fn id(&self) -> &str {
        self.stops.first().map_or("", |s| &s.id)
    }

    /// Its legs, by the places of their ends in `stops`, as the monsters or
    /// movers go: a monster that loops goes from the last to the first.
    pub fn legs(&self) -> Vec<(usize, usize)> {
        let last = self.stops.len().saturating_sub(1);
        let mut legs: Vec<(usize, usize)> = (0..last).map(|i| (i, i + 1)).collect();
        let loops = self.kind == ChainKind::Patrol && self.users.iter().any(|u| u.mode != "ping_pong" && u.mode != "once");
        let back = self.back_to.or((loops && last > 0).then_some(0));
        legs.extend(back.filter(|b| *b != last).map(|b| (last, b)));
        legs
    }
}

fn text<'a>(m: &'a Map, key: &str) -> &'a str {
    m.get(key).and_then(Value::as_str).unwrap_or("")
}

fn number(m: &Map, key: &str, or: f64) -> f64 {
    m.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(or)
}

/// The PathNode that answers to each name: the first of it.
fn nodes_by_name(world: &World) -> HashMap<&str, usize> {
    let t = &world.things;
    let mut out = HashMap::new();
    for r in (0..t.len()).filter(|&r| &*t.kind[r] == "pathnode" && !t.names[r].is_empty()) {
        out.entry(&*t.names[r]).or_insert(r);
    }
    out
}

fn follow<'w>(world: &'w World, by_name: &HashMap<&str, usize>, first: usize) -> (Vec<usize>, Option<usize>) {
    let next = |r: usize| -> Option<usize> {
        let name = text(&world.things.props[r], "next_node").trim();
        by_name.get(name).copied()
    };
    let mut rows = vec![first];
    let mut places = HashMap::from([(first, 0)]);
    while let Some(r) = next(rows[rows.len() - 1]) {
        if let Some(&at) = places.get(&r) {
            return (rows, Some(at));
        }
        places.insert(r, rows.len());
        rows.push(r);
    }
    (rows, None)
}

fn stop(world: &World, r: usize) -> Stop {
    let (t, p) = (&world.things, &world.things.props[r]);
    Stop {
        id: t.ids[r].to_string(),
        name: t.names[r].to_string(),
        pos: t.pos[r].to_array(),
        speed: number(p, "speed", 1.0),
        wait: number(p, "wait_time", 0.0).max(0.0),
        radius: number(p, "radius", 256.0),
    }
}

/// The stops from the PathNode called `first`, and which the last leads
/// back to.
pub fn stops_from(world: &World, first: &str) -> (Vec<Stop>, Option<usize>) {
    let by_name = nodes_by_name(world);
    let Some(&r) = by_name.get(first) else { return (Vec::new(), None) };
    let (rows, back) = follow(world, &by_name, r);
    (rows.into_iter().map(|r| stop(world, r)).collect(), back)
}

/// The chains `users` (each with the row of the PathNode it starts at) go
/// along, those that share stops made one. Also the rows used.
fn chains(world: &World, by_name: &HashMap<&str, usize>, kind: ChainKind, users: Vec<(usize, User)>) -> (Vec<Chain>, HashSet<usize>) {
    let mut found: Vec<(Vec<usize>, Option<usize>, Vec<User>)> = Vec::new();
    for (first, user) in users {
        // It may start part of the way along one there is, or that one part
        // of the way along its own.
        if let Some(c) = found.iter_mut().find(|c| c.0.contains(&first)) {
            c.2.push(user);
            continue;
        }
        let (rows, back) = follow(world, by_name, first);
        match found.iter_mut().find(|c| rows.contains(&c.0[0])) {
            Some(c) => {
                (c.0, c.1) = (rows, back);
                c.2.push(user);
            }
            None => found.push((rows, back, vec![user])),
        }
    }
    let used = found.iter().flat_map(|c| c.0.iter().copied()).collect();
    let chain = |(rows, back_to, users): (Vec<usize>, _, _)| Chain { kind, stops: rows.into_iter().map(|r| stop(world, r)).collect(), back_to, users };
    (found.into_iter().map(chain).collect(), used)
}

fn walkers(world: &World, by_name: &HashMap<&str, usize>) -> Vec<(usize, User)> {
    let t = &world.things;
    let of = |r: usize| {
        let p = &t.props[r];
        let first = *by_name.get(text(p, "patrol_target"))?;
        let mode = Some(text(p, "patrol_mode")).filter(|m| !m.is_empty()).unwrap_or("loop");
        Some((first, User { id: t.ids[r].to_string(), name: t.names[r].to_string(), mode: mode.to_lowercase(), going: p.get("patrol").is_some_and(Value::truthy), flying: text(p, "monster_type") == "flying", body: crate::body_of(p), navigation: text(p, crate::MONSTER_KEY).to_string() }))
    };
    (0..t.len()).filter(|&r| &*t.kind[r] == "monster").filter_map(of).collect()
}

fn followers(world: &World, by_name: &HashMap<&str, usize>) -> Vec<(usize, User)> {
    let b = &world.brushes;
    let of = |r: usize| {
        let rec = &b.records[r];
        let first = *by_name.get(text(rec, "path_target"))?;
        let going = rec.get("start_on").is_some_and(Value::truthy);
        Some((first, User { id: b.ids[r].to_string(), name: text(rec, "name").to_string(), mode: String::new(), going, flying: false, body: (0.0, 0.0), navigation: String::new() }))
    };
    (0..b.len()).filter(|&r| b.records[r].get("is_mover").is_some_and(Value::truthy)).filter_map(of).collect()
}

/// The map's patrols: those monsters walk, in the order of the monsters,
/// then the PathNodes nobody uses.
pub fn patrols(world: &World) -> Vec<Chain> {
    let by_name = nodes_by_name(world);
    let (mut out, mut used) = chains(world, &by_name, ChainKind::Patrol, walkers(world, &by_name));
    used.extend(chains(world, &by_name, ChainKind::Mover, followers(world, &by_name)).1);
    // Nobody's: from those nothing leads to first, then what is left (rings).
    let t = &world.things;
    let free: Vec<usize> = (0..t.len()).filter(|&r| &*t.kind[r] == "pathnode" && !used.contains(&r)).collect();
    let led_to: HashSet<usize> = free.iter().filter_map(|&r| by_name.get(text(&t.props[r], "next_node").trim()).copied()).collect();
    let heads = free.iter().filter(|r| !led_to.contains(r)).chain(free.iter().filter(|r| led_to.contains(r)));
    for &r in heads {
        if used.contains(&r) {
            continue;
        }
        let (rows, back) = follow(world, &by_name, r);
        used.extend(&rows);
        out.push(Chain { kind: ChainKind::Patrol, stops: rows.into_iter().map(|r| stop(world, r)).collect(), back_to: back, users: Vec::new() });
    }
    out
}

/// The paths movers follow, in the order of the movers.
pub fn mover_paths(world: &World) -> Vec<Chain> {
    let by_name = nodes_by_name(world);
    chains(world, &by_name, ChainKind::Mover, followers(world, &by_name)).0
}

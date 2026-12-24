//! Lights that travel along PathNode chains during Play.
//!
//! Python reference: `engine/light_paths.py` (`path_speed`,
//! `follows_a_path`, `LightPaths`: `start`, `start_path`, `stop_path`,
//! `toggle_path`, `update`, `_advance`, `_next`, `snapshot`, `restore`),
//! stepped by `engine/logic_thread.py::_tick_play_mode` after the movers and
//! the parented lights and before the Rotate animations.
//!
//! A light glides from where it was placed to the node its `path_target`
//! names, then on along each node's `next_node`, at `path_speed` units a
//! second times the node's Speed, pausing for each node's Wait Time. A light
//! parented to a mover (`parent_mover`) ignores its path. It fires
//! `OnPathNodeReached` (the node's name) and `OnPathEnd`.
//!
//! Every place it is put goes through the session's write log, so Stop puts
//! the light back where it was authored; the journeys are saved with a saved
//! game (`runtime.light_paths`). Only the lights on their way are gone over,
//! and a node or a light's speed is read from its record again when a PathNode
//! or the light has been written (`crate::watch`).

use fio_geometry::py::{py_float, py_str};
use fio_json::{Map, Value};
use fio_logic::manager::IoManager;
use fio_math::DVec3;
use fio_physics::num::py_norm3;
use fio_world::fasthash::FastMap;
use fio_world::{Handle, World};

use crate::index::EntityIndex;
use crate::io_host::Host;
use crate::movers::PathNodeView;

const DEFAULT_PATH_SPEED: f64 = 64.0;
const MAX_PATH_SPEED: f64 = 100000.0;

/// `path_speed(props)`.
pub fn path_speed(props: &Map) -> f64 {
    let speed = match props.get("path_speed") {
        None => DEFAULT_PATH_SPEED,
        Some(v) => py_float(v)
            .filter(|s| s.is_finite())
            .unwrap_or(DEFAULT_PATH_SPEED),
    };
    speed.clamp(0.0, MAX_PATH_SPEED)
}

/// The first node of the path a light follows in Play, if it follows one
/// (`follows_a_path`): it names one and is not parented to a mover.
pub fn first_node(props: &Map) -> Option<String> {
    if props.get("parent_mover").is_some_and(Value::truthy) {
        return None;
    }
    let first = props
        .get("path_target")
        .filter(|v| v.truthy())
        .map(py_str)?;
    let first = first.trim();
    (!first.is_empty()).then(|| first.to_string())
}

/// One light's journey (`LightPaths.journeys[id(light)]`).
#[derive(Clone, Debug)]
pub struct Journey {
    pub light: Handle,
    /// Where this leg set off from.
    pub origin: [f64; 3],
    /// The node being gone to (or waited at).
    pub node: String,
    pub travelled: f64,
    pub waiting: f64,
    pub running: bool,
    pub ended: bool,
    /// The node as it was read, and [`Host::nodes_version`] then.
    seen: Option<(u64, PathNodeView)>,
    /// `path_speed`, until the light is written.
    speed: Option<f64>,
}

/// `LightPaths`: every path-following light's journey, in thing order.
#[derive(Clone, Debug, Default)]
pub struct LightPaths {
    pub journeys: Vec<Journey>,
    of: FastMap<Handle, u32>,
    /// The journeys that run and have not ended, ascending.
    going: Vec<u32>,
    /// Scratch.
    told: Vec<Handle>,
}

impl LightPaths {
    /// `start()`: every path-following light sets off (or waits).
    pub fn start(world: &World, index: &EntityIndex) -> LightPaths {
        let t = &world.things;
        let mut journeys = Vec::new();
        for r in 0..t.len() {
            if &*t.kind[r] != "light" {
                continue;
            }
            let props = &t.props[r];
            let Some(node) = first_node(props) else {
                continue;
            };
            if index.find_path_node(world, &node).is_none() {
                eprintln!(
                    "[Light] Warning: path node '{}' not found for light '{}'",
                    fio_format::user_files::said(&node),
                    fio_format::user_files::said(
                        &props.get("name").map(py_str).unwrap_or_default()
                    )
                );
                continue;
            }
            journeys.push(Journey {
                light: t.handle(r),
                origin: t.pos[r].to_array(),
                node,
                travelled: 0.0,
                waiting: 0.0,
                running: props.get("path_start_on").is_none_or(Value::truthy),
                ended: false,
                seen: None,
                speed: None,
            });
        }
        let of = journeys
            .iter()
            .zip(0..)
            .map(|(j, i)| (j.light, i))
            .collect();
        let mut out = LightPaths {
            journeys,
            of,
            ..LightPaths::default()
        };
        (0..out.journeys.len()).for_each(|i| out.set_out(i));
        out
    }

    /// The lights that follow a path.
    pub fn lights(&self) -> impl Iterator<Item = Handle> + '_ {
        self.journeys.iter().map(|j| j.light)
    }

    fn of(&mut self, light: Handle) -> Option<usize> {
        self.of.get(&light).map(|&i| i as usize)
    }

    /// Journey `i`'s `running` or `ended` was written: it is among those that
    /// go, or not.
    fn set_out(&mut self, i: usize) {
        let j = &self.journeys[i];
        let going = j.running && !j.ended;
        match (self.going.binary_search(&(i as u32)), going) {
            (Err(at), true) => self.going.insert(at, i as u32),
            (Ok(at), false) => {
                self.going.remove(at);
            }
            _ => {}
        }
    }

    fn run(&mut self, i: usize, running: bool) {
        self.journeys[i].running = running;
        self.set_out(i);
    }

    /// `start_path(light)`: a path that has ended stays ended.
    pub fn start_path(&mut self, light: Handle) {
        if let Some(i) = self.of(light).filter(|&i| !self.journeys[i].ended) {
            self.run(i, true);
        }
    }

    /// `stop_path(light)`: pause where it is.
    pub fn stop_path(&mut self, light: Handle) {
        if let Some(i) = self.of(light) {
            self.run(i, false);
        }
    }

    /// `toggle_path(light)`.
    pub fn toggle_path(&mut self, light: Handle) {
        match self.of(light) {
            Some(i) if self.journeys[i].running => self.run(i, false),
            Some(_) => self.start_path(light),
            None => {}
        }
    }

    /// `snapshot()`: every journey's progress by its light's id.
    pub fn snapshot(&self, world: &World) -> Map {
        let mut out = Map::new();
        for j in &self.journeys {
            let id = world
                .things
                .row(j.light)
                .and_then(|r| world.things.props[r].get("id"))
                .filter(|v| v.truthy())
                .map(py_str)
                .unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let mut e = Map::new();
            e.insert(
                "origin",
                Value::Array(j.origin.iter().map(|&v| Value::Float(v)).collect()),
            );
            e.insert("node", Value::Str(j.node.clone()));
            e.insert("travelled", Value::Float(j.travelled));
            e.insert("waiting", Value::Float(j.waiting));
            e.insert("running", Value::Bool(j.running));
            e.insert("ended", Value::Bool(j.ended));
            out.insert(id.as_str(), Value::Object(e));
        }
        out
    }

    /// `restore(saved)`: each journey carried on from its saved place; an
    /// entry that is not one is left alone.
    pub fn restore(&mut self, world: &World, saved: &Map) {
        for j in &mut self.journeys {
            let entry = world
                .things
                .row(j.light)
                .and_then(|r| world.things.props[r].get("id"))
                .and_then(|id| saved.get(py_str(id).as_str()))
                .and_then(Value::as_object);
            if let Some(read) = entry.and_then(|e| read_journey(j.light, e)) {
                *j = read;
            }
        }
        (0..self.journeys.len()).for_each(|i| self.set_out(i));
    }
}

fn read_journey(light: Handle, e: &Map) -> Option<Journey> {
    let origin = e.get("origin")?.as_array()?;
    let origin: Option<Vec<f64>> = origin.iter().map(py_float).collect();
    let number = |key: &str| e.get(key).and_then(py_float).map(|v| v.max(0.0));
    Some(Journey {
        light,
        origin: origin?.get(..3)?.try_into().ok()?,
        node: e.get("node").map(py_str)?,
        travelled: number("travelled")?,
        waiting: number("waiting")?,
        running: e.get("running")?.truthy(),
        ended: e.get("ended")?.truthy(),
        seen: None,
        speed: None,
    })
}

/// `update(delta)`: every running journey a tick further. Its outputs run in
/// their chain at once, so one that stops the light stops it there.
pub fn update(io: &mut IoManager, host: &mut Host<'_>, delta: f64) {
    if host.state.light_paths.journeys.is_empty() {
        return;
    }
    let mut from = 0;
    // (An output may start or stop those after this one.)
    while let Some(&i) = {
        let going = &host.state.light_paths.going;
        going.get(going.partition_point(|&i| i < from))
    } {
        from = i + 1;
        host.state.watch.looked += 1;
        let light = host.state.light_paths.journeys[i as usize].light;
        if host.world.things.row(light).is_some() {
            advance(io, host, i as usize, delta.max(0.0));
        }
    }
}

/// The node journey `i` is going to, and its light's `path_speed`: from the
/// records where they may have been written since they were last read.
fn node_of(host: &mut Host<'_>, i: usize) -> Option<PathNodeView> {
    let version = host.nodes_version();
    let paths = &mut host.state.light_paths;
    if !host
        .state
        .watch
        .take(crate::watch::TRAVELS, &mut paths.told)
    {
        paths.journeys.iter_mut().for_each(|j| j.speed = None);
    }
    for h in std::mem::take(&mut paths.told) {
        if let Some(i) = paths.of(h) {
            paths.journeys[i].speed = None;
        }
    }
    let j = &paths.journeys[i];
    if let (Some(v), Some((was, node))) = (version, &j.seen) {
        if *was == v {
            return Some(node.clone());
        }
    }
    let name = j.node.clone();
    let node = host.path_node_view(&name)?;
    host.state.light_paths.journeys[i].seen = version.map(|v| (v, node.clone()));
    Some(node)
}

fn own_speed(host: &mut Host<'_>, i: usize) -> Option<f64> {
    let known = !host.writes.has_pending();
    let j = &mut host.state.light_paths.journeys[i];
    let row = host.world.things.row(j.light)?;
    if let Some(speed) = j.speed.filter(|_| known) {
        return Some(speed);
    }
    let speed = path_speed(&host.world.things.props[row]);
    j.speed = Some(speed).filter(|_| known);
    Some(speed)
}

fn put(host: &mut Host<'_>, light: Handle, pos: [f64; 3]) {
    host.writes
        .set_thing_pos(host.world, light, DVec3::from_array(pos), false);
}

fn fire(io: &mut IoManager, host: &mut Host<'_>, light: Handle, output: &str, value: Option<&str>) {
    let e = host.thing_ref(light);
    io.fire_output(host, e, output, value, None);
}

/// `_advance(journey, delta)`: a long tick may pass several short legs.
fn advance(io: &mut IoManager, host: &mut Host<'_>, i: usize, mut delta: f64) {
    let light = host.state.light_paths.journeys[i].light;
    for _ in 0..64 {
        let j = &mut host.state.light_paths.journeys[i];
        if delta <= 0.0 || j.ended {
            return;
        }
        if j.waiting > 0.0 {
            let spent = if j.waiting < delta { j.waiting } else { delta };
            j.waiting -= spent;
            delta -= spent;
            if j.waiting > 0.0 || !next(io, host, i) {
                return;
            }
            continue;
        }
        let origin = j.origin;
        let Some(node) = node_of(host, i) else {
            host.state.light_paths.journeys[i].ended = true;
            host.state.light_paths.set_out(i);
            return;
        };
        let target = node.pos;
        let length = py_norm3(std::array::from_fn(|k| origin[k] - target[k]));
        let standing = length < 1e-6;
        if !standing {
            let Some(own) = own_speed(host, i) else {
                return;
            };
            let speed = own * node.speed;
            if speed <= 0.0 {
                return;
            }
            let j = &mut host.state.light_paths.journeys[i];
            let remaining = length - j.travelled;
            let step = speed * delta;
            if step < remaining {
                j.travelled += step;
                let f = j.travelled / length;
                let at = std::array::from_fn(|k| origin[k] + (target[k] - origin[k]) * f);
                put(host, light, at);
                return;
            }
            delta -= remaining / speed;
        }
        put(host, light, target);
        let name = host.state.light_paths.journeys[i].node.clone();
        fire(io, host, light, "OnPathNodeReached", Some(&name));
        // (The node's wait time is read after its output, which may set it.)
        let wait = node_of(host, i).map_or(node.wait_time, |n| n.wait_time);
        if wait > 0.0 {
            host.state.light_paths.journeys[i].waiting = wait;
        } else if !next(io, host, i) {
            return;
        }
        // Stopped by the arrival's output: it stays here. And one arrival a
        // tick where the light already was: a loop of coincident nodes would
        // otherwise fire on every pass.
        if !host.state.light_paths.journeys[i].running || standing {
            return;
        }
    }
}

/// `_next(journey)`: on to the current node's next node; false at the end.
fn next(io: &mut IoManager, host: &mut Host<'_>, i: usize) -> bool {
    let following = node_of(host, i)
        .map(|n| host.path_next(n.thing))
        .unwrap_or_default();
    let light = host.state.light_paths.journeys[i].light;
    if following.is_empty() || host.path_node_view(&following).is_none() {
        let j = &mut host.state.light_paths.journeys[i];
        (j.ended, j.running) = (true, false);
        host.state.light_paths.set_out(i);
        fire(io, host, light, "OnPathEnd", None);
        return false;
    }
    let Some(row) = host.world.things.row(light) else {
        return false;
    };
    let origin = host.world.things.pos[row].to_array();
    let j = &mut host.state.light_paths.journeys[i];
    j.origin = origin;
    j.seen = None;
    j.node = following;
    j.travelled = 0.0;
    true
}

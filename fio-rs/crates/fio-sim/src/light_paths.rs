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
//! game (`runtime.light_paths`). A map without a path-following light costs
//! one empty-list check a tick.

use fio_geometry::py::{py_float, py_str};
use fio_json::{Map, Value};
use fio_logic::manager::IoManager;
use fio_math::DVec3;
use fio_physics::num::py_norm3;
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
#[derive(Clone, Debug, PartialEq)]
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
}

/// `LightPaths`: every path-following light's journey, in thing order.
#[derive(Clone, Debug, Default)]
pub struct LightPaths {
    pub journeys: Vec<Journey>,
    /// The places of those under way, ascending, as of the last [`update`]
    /// unless `changed`.
    going: Vec<u32>,
    changed: bool,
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
            });
        }
        LightPaths {
            journeys,
            going: Vec::new(),
            changed: true,
        }
    }

    fn of(&mut self, light: Handle) -> Option<&mut Journey> {
        self.changed = true;
        self.journeys.iter_mut().find(|j| j.light == light)
    }

    /// `start_path(light)`: a path that has ended stays ended.
    pub fn start_path(&mut self, light: Handle) {
        if let Some(j) = self.of(light).filter(|j| !j.ended) {
            j.running = true;
        }
    }

    /// `stop_path(light)`: pause where it is.
    pub fn stop_path(&mut self, light: Handle) {
        if let Some(j) = self.of(light) {
            j.running = false;
        }
    }

    /// `toggle_path(light)`.
    pub fn toggle_path(&mut self, light: Handle) {
        match self.of(light) {
            Some(j) if j.running => j.running = false,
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
        self.changed = true;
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
    })
}

/// `update(delta)`: every running journey a tick further. Its outputs run in
/// their chain at once, so one that stops the light stops it there.
pub fn update(io: &mut IoManager, host: &mut Host<'_>, delta: f64) {
    let mut from = 0;
    loop {
        let paths = &mut host.state.light_paths;
        if std::mem::take(&mut paths.changed) {
            fio_prof::tally::rows(paths.journeys.len());
            let journeys = paths.journeys.iter().zip(0..);
            let going = journeys.filter(|(j, _)| j.running && !j.ended);
            paths.going.clear();
            paths.going.extend(going.map(|(_, i)| i));
        }
        let at = paths.going.partition_point(|&i| i < from);
        let Some(&i) = paths.going.get(at) else {
            break;
        };
        fio_prof::tally::rows(1);
        from = i + 1;
        let i = i as usize;
        if host.world.things.row(paths.journeys[i].light).is_some() {
            advance(io, host, i, delta.max(0.0));
            let j = &host.state.light_paths.journeys[i];
            host.state.light_paths.changed |= j.ended || !j.running;
        }
    }
}

fn node_of(host: &Host<'_>, i: usize) -> Option<PathNodeView> {
    host.path_node_view(&host.state.light_paths.journeys[i].node)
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
            return;
        };
        let target = node.pos;
        let length = py_norm3(std::array::from_fn(|k| origin[k] - target[k]));
        let standing = length < 1e-6;
        if !standing {
            let own = match host.world.things.row(light) {
                Some(r) => path_speed(&host.world.things.props[r]),
                None => return,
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
        j.ended = true;
        j.running = false;
        fire(io, host, light, "OnPathEnd", None);
        return false;
    }
    let Some(row) = host.world.things.row(light) else {
        return false;
    };
    let origin = host.world.things.pos[row].to_array();
    let j = &mut host.state.light_paths.journeys[i];
    j.origin = origin;
    j.node = following;
    j.travelled = 0.0;
    true
}

//! Runtime movement for sliding movers and doors.
//! This first slice covers sliding motion; path and hinge motion remain separate.
//!
//! Behavioural reference: engine/logic_movers.py and engine/mover_table.py.
//! Authored brush records are never moved. Runtime centres are published
//! through fio_physics::MoverRuntime, so collision and the player read one pose.

use std::collections::HashMap;

use fio_geometry::brush::Solve;
use fio_geometry::placement::{authored_box, Runtime};
use fio_json::{Map, Value};
use fio_physics::RuntimeTable;
use fio_world::{Handle, World};

#[derive(Clone, Debug)]
struct MoverState {
    original: [f64; 3],
    progress: f64,
    forward: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DoorPhase {
    Closed,
    Opening,
    Open,
    Closing,
    Stopped,
}

#[derive(Clone, Debug)]
struct DoorState {
    original: [f64; 3],
    progress: f64,
    phase: DoorPhase,
    open_timer: f64,
}

/// Session-owned mover and sliding-door state. Dropping this value drops
/// every runtime transform and returns brushes to their authored placement.
#[derive(Clone, Debug, Default)]
pub struct MoverSystem {
    pub runtime_table: RuntimeTable,
    pub movers: Vec<Handle>,
    pub doors: Vec<Handle>,
    mover_states: HashMap<Handle, MoverState>,
    door_states: HashMap<Handle, DoorState>,
}

fn truthy(record: &Map, key: &str) -> bool {
    record.get(key).is_some_and(Value::truthy)
}

fn number(record: &Map, key: &str, default: f64) -> f64 {
    record
        .get(key)
        .and_then(fio_geometry::py::py_float)
        .unwrap_or(default)
}

fn centre(record: &Map) -> [f64; 3] {
    let b = authored_box(record, &Solve);
    [b[0], b[1], b[2]]
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length > 0.0 {
        [v[0] / length, v[1] / length, v[2] / length]
    } else {
        v
    }
}

fn mover_direction(record: &Map) -> [f64; 3] {
    let Some(raw) = record.get("direction").and_then(Value::as_array) else {
        return [0.0, 1.0, 0.0];
    };
    if raw.len() < 3 {
        return [0.0, 1.0, 0.0];
    }
    unit([
        fio_geometry::py::py_float(&raw[0]).unwrap_or(0.0),
        fio_geometry::py::py_float(&raw[1]).unwrap_or(0.0),
        fio_geometry::py::py_float(&raw[2]).unwrap_or(0.0),
    ])
}

fn door_direction(record: &Map) -> [f64; 3] {
    match record.get("door_direction").and_then(Value::as_str).unwrap_or("") {
        "down" => [0.0, -1.0, 0.0],
        "north" => [0.0, 0.0, 1.0],
        "south" => [0.0, 0.0, -1.0],
        "east" => [1.0, 0.0, 0.0],
        "west" => [-1.0, 0.0, 0.0],
        _ => [0.0, 1.0, 0.0],
    }
}

fn door_distance(record: &Map) -> f64 {
    let mut distance = number(record, "door_distance", number(record, "distance", 128.0));
    if record.contains_key("door_lip") {
        distance = (distance - number(record, "door_lip", 0.0)).max(1.0);
    }
    distance
}

impl MoverSystem {
    /// Build moving rows in authored brush order, like LogicMovers at Play
    /// start. Move-once movers intentionally have no repeatable state row.
    pub fn new(world: &World) -> Self {
        let mut this = Self::default();
        for row in 0..world.brushes.len() {
            let handle = world.brushes.handle(row);
            let record = &world.brushes.records[row];
            let original = centre(record);
            if truthy(record, "is_mover") {
                this.movers.push(handle);
                if !truthy(record, "move_once") {
                    this.mover_states.insert(
                        handle,
                        MoverState {
                            original,
                            progress: 0.0,
                            forward: true,
                        },
                    );
                }
            }
            if truthy(record, "is_door") {
                this.doors.push(handle);
                this.door_states.insert(
                    handle,
                    DoorState {
                        original,
                        progress: 0.0,
                        phase: DoorPhase::Closed,
                        open_timer: 0.0,
                    },
                );
            }
        }
        this
    }

    /// Advance one repeatable mover using LinearMovers._one semantics.
    pub fn advance_mover(&mut self, handle: Handle, world: &World, dt: f64) -> Option<&'static str> {
        let record = world.brushes.record(handle)?;
        if !truthy(record, "start_on") {
            return None;
        }
        let state = self.mover_states.get_mut(&handle)?;
        let speed = number(record, "speed", 64.0);
        let distance = number(record, "distance", 128.0);
        let direction = mover_direction(record);
        let step = if distance > 0.0 { speed * dt / distance } else { 0.0 };
        let was_end = state.progress >= 1.0;
        let was_start = state.progress <= 0.0;
        let mut output = None;

        if state.forward {
            state.progress += step;
            if state.progress >= 1.0 {
                state.progress = 1.0;
                state.forward = false;
                if !was_end {
                    output = Some("OnFullyOpen");
                }
            }
        } else {
            state.progress -= step;
            if state.progress <= 0.0 {
                state.progress = 0.0;
                state.forward = true;
                if !was_start {
                    output = Some("OnFullyClosed");
                }
            }
        }

        let t = state.progress;
        let eased = if t < 0.5 {
            4.0 * t * t * t
        } else {
            1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
        };
        let original = state.original;
        let position = [
            original[0] + direction[0] * distance * eased,
            original[1] + direction[1] * distance * eased,
            original[2] + direction[2] * distance * eased,
        ];
        self.publish(handle, original, position);
        output
    }

    /// Advance a sliding door using Doors._one semantics. Swing-door hinge
    /// motion and the give-way test are separate behaviours, not approximated
    /// by this linear translation.
    pub fn advance_door(&mut self, handle: Handle, world: &World, dt: f64) -> Option<&'static str> {
        let record = world.brushes.record(handle)?;
        let state = self.door_states.get_mut(&handle)?;
        let speed = number(record, "door_speed", number(record, "speed", 128.0));
        let distance = door_distance(record);
        let direction = door_direction(record);
        let step = if distance > 0.0 { speed * dt / distance } else { 0.0 };
        let open_time = number(record, "open_time", 3.0);
        let mut output = None;

        match state.phase {
            DoorPhase::Opening => {
                state.progress += step;
                if state.progress >= 1.0 {
                    state.progress = 1.0;
                    state.phase = DoorPhase::Open;
                    state.open_timer = open_time;
                    output = Some("OnFullyOpen");
                }
            }
            DoorPhase::Open => {
                state.open_timer -= dt;
                if state.open_timer <= 0.0 {
                    state.phase = DoorPhase::Closing;
                    output = Some("OnClose");
                }
            }
            DoorPhase::Closing => {
                state.progress -= step;
                if state.progress <= 0.0 {
                    state.progress = 0.0;
                    state.phase = DoorPhase::Closed;
                    output = Some("OnFullyClosed");
                }
            }
            DoorPhase::Closed | DoorPhase::Stopped => {}
        }

        let original = state.original;
        let position = [
            original[0] + direction[0] * distance * state.progress,
            original[1] + direction[1] * distance * state.progress,
            original[2] + direction[2] * distance * state.progress,
        ];
        self.publish(handle, original, position);
        output
    }

    /// Apply a door input and return any synchronous output it fires.
    pub fn door_input(&mut self, handle: Handle, input: &str) -> Option<&'static str> {
        let state = self.door_states.get_mut(&handle)?;
        match input {
            "open" => {
                if matches!(state.phase, DoorPhase::Closed | DoorPhase::Closing | DoorPhase::Stopped) {
                    state.phase = DoorPhase::Opening;
                    Some("OnOpen")
                } else {
                    None
                }
            }
            "close" => {
                if matches!(state.phase, DoorPhase::Open | DoorPhase::Opening | DoorPhase::Stopped) {
                    state.phase = DoorPhase::Closing;
                    Some("OnClose")
                } else {
                    None
                }
            }
            "stop" => {
                if matches!(state.phase, DoorPhase::Opening | DoorPhase::Closing) {
                    state.phase = DoorPhase::Stopped;
                }
                None
            }
            "toggle" => match state.phase {
                DoorPhase::Closed => {
                    state.phase = DoorPhase::Opening;
                    Some("OnOpen")
                }
                DoorPhase::Open => {
                    state.phase = DoorPhase::Closing;
                    Some("OnClose")
                }
                _ => None,
            },
            "reverse" => match state.phase {
                DoorPhase::Opening => {
                    state.phase = DoorPhase::Closing;
                    Some("OnClose")
                }
                DoorPhase::Closing => {
                    state.phase = DoorPhase::Opening;
                    Some("OnOpen")
                }
                DoorPhase::Stopped if state.progress >= 0.5 => {
                    state.phase = DoorPhase::Closing;
                    Some("OnClose")
                }
                DoorPhase::Stopped => {
                    state.phase = DoorPhase::Opening;
                    Some("OnOpen")
                }
                DoorPhase::Closed => {
                    state.phase = DoorPhase::Opening;
                    Some("OnOpen")
                }
                DoorPhase::Open => {
                    state.phase = DoorPhase::Closing;
                    Some("OnClose")
                }
            },
            _ => None,
        }
    }

    pub fn set_mover_forward(&mut self, handle: Handle, forward: bool) {
        if let Some(state) = self.mover_states.get_mut(&handle) {
            state.forward = forward;
        }
    }

    pub fn reverse_mover(&mut self, handle: Handle) {
        if let Some(state) = self.mover_states.get_mut(&handle) {
            state.forward = !state.forward;
        }
    }

    pub fn set_mover_progress(&mut self, handle: Handle, progress: f64) {
        if let Some(state) = self.mover_states.get_mut(&handle) {
            state.progress = progress;
        }
    }

    fn publish(&mut self, handle: Handle, original: [f64; 3], position: [f64; 3]) {
        if position == original {
            if self.runtime_table.entries.contains_key(&handle) {
                self.runtime_table.clear(handle);
            }
        } else {
            let transform = Runtime::moved(position);
            if self.runtime_table.entries.get(&handle) != Some(&transform) {
                self.runtime_table.set(handle, transform);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::parse;

    fn world(record: &str) -> World {
        let doc = parse(&format!(
            r#"{{"version":5,"brushes":[{record}],"things":[]}}"#
        ))
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    #[test]
    fn mover_uses_eased_progress_and_preserves_authored_position() {
        let w = world(r#"{"pos":[0,0,0],"size":[64,16,64],"is_mover":true,"start_on":true,"speed":64,"distance":128}"#);
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        for _ in 0..60 {
            assert_eq!(movers.advance_mover(h, &w, 1.0 / 60.0), None);
        }
        let halfway = movers.runtime_table.entries[&h].centre;
        assert!((halfway[1] - 64.0).abs() < 1e-9, "{halfway:?}");

        let mut opened = None;
        for _ in 0..61 {
            opened = movers.advance_mover(h, &w, 1.0 / 60.0).or(opened);
        }
        assert_eq!(opened, Some("OnFullyOpen"));
        assert_eq!(movers.runtime_table.entries[&h].centre, [0.0, 128.0, 0.0]);

        let mut closed = None;
        for _ in 0..121 {
            closed = movers.advance_mover(h, &w, 1.0 / 60.0).or(closed);
        }
        assert_eq!(closed, Some("OnFullyClosed"));
        assert!(!movers.runtime_table.entries.contains_key(&h));
        assert_eq!(
            w.brushes.record(h).unwrap().get("pos").unwrap().as_vec3(),
            Some([0.0, 0.0, 0.0])
        );
    }

    #[test]
    fn door_uses_direction_lip_and_linear_progress() {
        let w = world(r#"{"pos":[10,20,30],"size":[64,128,64],"is_door":true,"door_direction":"east","door_speed":64,"door_distance":128,"door_lip":8}"#);
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        assert_eq!(movers.door_input(h, "open"), Some("OnOpen"));
        let mut output = None;
        for _ in 0..120 {
            output = movers.advance_door(h, &w, 1.0 / 60.0).or(output);
        }
        assert_eq!(output, Some("OnFullyOpen"));
        let position = movers.runtime_table.entries[&h].centre;
        assert!((position[0] - 130.0).abs() < 1e-9, "{position:?}");
        assert_eq!(movers.door_input(h, "close"), Some("OnClose"));
        for _ in 0..120 {
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        assert!(!movers.runtime_table.entries.contains_key(&h));
    }

    #[test]
    fn stopped_door_reverse_chooses_the_nearer_end() {
        let w = world(r#"{"pos":[0,0,0],"size":[64,64,64],"is_door":true}"#);
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        assert_eq!(movers.door_input(h, "open"), Some("OnOpen"));
        for _ in 0..20 {
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        assert_eq!(movers.door_input(h, "stop"), None);
        assert_eq!(movers.door_input(h, "reverse"), Some("OnOpen"));
    }
}

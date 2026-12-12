//! Runtime movement for movers and doors.
//! Sliding-door, swing-door and path motion share one session-owned runtime.
//!
//! Behavioural reference: engine/logic_movers.py and engine/mover_table.py.
//! Authored brush records are never moved. Runtime centres are published
//! through fio_physics::MoverRuntime, so collision and the player read one pose.

use std::collections::HashMap;

use crate::model_proxies::build_model_proxy;
use fio_geometry::brush::Solve;
use fio_geometry::placement::{authored_box, rotation_matrix, turned_half_now, Runtime};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_physics::travel::{swing_settings, CARRIED_TRAVEL_KEY};
use fio_physics::RuntimeTable;
use fio_render::TransformTable;
use fio_world::{Handle, ObjectRef, World};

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
    /// Chosen thin-axis direction; zero until a swing door is aimed.
    swing_side: f64,
    /// True when an opening door is paused by a player in its next-step sweep.
    waiting_for_clear: bool,
}

#[derive(Clone, Debug)]
struct PathState {
    current_node: String,
    lerp_t: f64,
    origin: [f64; 3],
    waiting: bool,
    wait_remaining: f64,
    stop_here: bool,
}

#[derive(Clone, Debug)]
pub struct MoverOutput {
    pub source: ObjectRef,
    pub output: &'static str,
    pub value: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct MoverTick {
    pub outputs: Vec<MoverOutput>,
    pub stop_before_outputs: bool,
    pub stop_after_outputs: bool,
    pub carry_before_outputs: bool,
}

/// One active player hull used by the door give-way pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DoorBlocker {
    pub pos: [f64; 3],
    pub half: [f64; 3],
    pub ground: Option<Handle>,
}

/// A non-moving brush carried by its group's mover or door. Its authored
/// offset from the leader is preserved; the leader's spin is inherited.
#[derive(Clone, Copy, Debug)]
struct GroupFollower {
    handle: Handle,
    leader: Handle,
    original: [f64; 3],
    offset: [f64; 3],
}

/// An entity or light carried by a mover/door group. Only position follows;
/// its authored facing and properties remain unchanged.
#[derive(Clone, Copy, Debug)]
struct GroupEntity {
    handle: Handle,
    leader: Handle,
    original: [f64; 3],
    offset: [f64; 3],
    /// Last leader centre and spin observed, avoiding redundant ThingStore writes.
    last: Option<([f64; 3], f64)>,
}

/// A temporary World brush used by the spatial grid for a carried model's
/// collision. The proxy moves with the Thing, but its own shape does not turn.
#[derive(Clone, Copy, Debug)]
struct GroupModelProxy {
    brush: Handle,
    thing: Handle,
    thing_home: [f64; 3],
    proxy_home: [f64; 3],
    last_thing: [f64; 3],
}

/// Session-owned mover and door state. Dropping this value drops
/// every runtime transform and returns brushes to their authored placement.
#[derive(Clone, Debug, Default)]
pub struct MoverSystem {
    pub runtime_table: RuntimeTable,
    pub movers: Vec<Handle>,
    pub doors: Vec<Handle>,
    mover_states: HashMap<Handle, MoverState>,
    door_states: HashMap<Handle, DoorState>,
    path_states: HashMap<Handle, PathState>,
    group_followers: Vec<GroupFollower>,
    group_entities: Vec<GroupEntity>,
    group_model_proxies: Vec<GroupModelProxy>,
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
    match record
        .get("door_direction")
        .and_then(Value::as_str)
        .unwrap_or("")
    {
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

/// Speed is the free edge's speed, so the door travels its widest arc length.
fn swing_distance(record: &Map) -> Option<f64> {
    let (angle, _, _) = swing_settings(record)?;
    let b = authored_box(record, &Solve);
    Some((2.0 * b[3].max(b[5]) * angle.to_radians()).max(1.0))
}

/// Choose the direction once, when a closed swing door starts opening.
fn aim_swing(record: &Map, state: &mut DoorState, at: Option<[f64; 3]>) {
    if state.progress > 0.0 {
        return;
    }
    let Some((_, _, fixed_side)) = swing_settings(record) else {
        return;
    };
    if fixed_side != 0 {
        state.swing_side = fixed_side as f64;
        return;
    }
    let b = authored_box(record, &Solve);
    let thin_axis = if b[3] >= b[5] { 2 } else { 0 };
    let offset = at.map(|p| b[thin_axis] - p[thin_axis]).unwrap_or(0.0);
    state.swing_side = if offset >= 0.0 { 1.0 } else { -1.0 };
}

/// Python's Doors._swing_pose, expressed as a live centre and Y-axis spin.
fn swing_transform(record: &Map, progress: f64, side: f64) -> Option<Runtime> {
    let (angle, hinge_end, fixed_side) = swing_settings(record)?;
    let side = if fixed_side != 0 {
        fixed_side as f64
    } else if side != 0.0 {
        side
    } else {
        1.0
    };
    let b = authored_box(record, &Solve);
    let original = [b[0], b[1], b[2]];
    let half = [b[3], b[4], b[5]];
    let (long_axis, thin_axis) = if half[0] >= half[2] { (0, 2) } else { (2, 0) };
    let mut hinge = original;
    hinge[long_axis] += hinge_end as f64 * half[long_axis];
    hinge[thin_axis] += side * half[thin_axis];
    let v = [
        original[0] - hinge[0],
        original[1] - hinge[1],
        original[2] - hinge[2],
    ];
    let (tx, tz) = if thin_axis == 0 {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    };
    let push = (v[2] * tx - v[0] * tz) * side;
    let theta = (if push >= 0.0 { 1.0 } else { -1.0 }) * angle * progress;
    let (sin, cos) = theta.to_radians().sin_cos();
    let centre = [
        hinge[0] + v[0] * cos + v[2] * sin,
        original[1],
        hinge[2] - v[0] * sin + v[2] * cos,
    ];
    Some(Runtime::spun(centre, [0.0, 1.0, 0.0], theta))
}

fn render_rotation(runtime: Option<Runtime>) -> [f32; 4] {
    match runtime {
        Some(pose) if pose.angle != 0.0 => [
            pose.axis[0] as f32,
            pose.axis[1] as f32,
            pose.axis[2] as f32,
            pose.angle as f32,
        ],
        _ => [0.0; 4],
    }
}

fn find_path_node(world: &World, name: &str) -> Option<(Handle, [f64; 3], Map)> {
    for row in 0..world.things.len() {
        if &*world.things.kind[row] != "pathnode" {
            continue;
        }
        let props = &world.things.props[row];
        if props.get("name").and_then(Value::as_str).unwrap_or("") == name {
            return Some((
                world.things.handle(row),
                world.things.pos[row].to_array(),
                props.clone(),
            ));
        }
    }
    None
}

fn next_node_name(props: &Map) -> String {
    props
        .get("next_node")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

impl MoverSystem {
    /// Build moving rows in authored brush order, like LogicMovers at Play
    /// start. Move-once movers intentionally have no repeatable state row.
    pub fn new(world: &World) -> Self {
        let mut this = Self::default();

        // Resolve one leader per brush_group. A door takes precedence over a
        // mover, matching engine.logic_groups._leader_of.
        let mut mover_leaders: HashMap<String, Handle> = HashMap::new();
        let mut door_leaders: HashMap<String, Handle> = HashMap::new();
        for row in 0..world.brushes.len() {
            let handle = world.brushes.handle(row);
            let record = &world.brushes.records[row];
            if truthy(record, "group_follower") {
                continue;
            }
            let Some(group) = record
                .get("brush_group")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|group| !group.is_empty())
            else {
                continue;
            };
            if truthy(record, "is_mover") {
                mover_leaders.entry(group.to_string()).or_insert(handle);
            }
            if truthy(record, "is_door") {
                door_leaders.entry(group.to_string()).or_insert(handle);
            }
        }
        let mut leaders_by_group = mover_leaders;
        leaders_by_group.extend(door_leaders);

        // Python LogicGroups.carried_entities: grouped entities follow the
        // matching brush leader, except parent_mover entities (their parent
        // owns them) and path-target lights (their light path owns them).
        for row in 0..world.things.len() {
            let props = &world.things.props[row];
            let Some(group) = props
                .get("brush_group")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|group| !group.is_empty())
            else {
                continue;
            };
            let Some(&leader) = leaders_by_group.get(group) else {
                continue;
            };
            if props.get("parent_mover").is_some_and(Value::truthy) {
                continue;
            }
            let is_light = props
                .get("type")
                .and_then(Value::as_str)
                .map_or(&*world.things.kind[row] == "light", |kind| kind == "light");
            if is_light
                && props
                    .get("path_target")
                    .and_then(Value::as_str)
                    .is_some_and(|target| !target.trim().is_empty())
            {
                continue;
            }
            // Python Thing.__init__ normalises an omitted/None position to
            // [0, 0, 0], so ThingStore's zero default is a real authored home
            // for this purpose, not a missing-position sentinel.
            let original = world.things.pos[row].to_array();
            let Some(leader_record) = world.brushes.record(leader) else {
                continue;
            };
            let leader_home = centre(leader_record);
            this.group_entities.push(GroupEntity {
                handle: world.things.handle(row),
                leader,
                original,
                offset: [
                    original[0] - leader_home[0],
                    original[1] - leader_home[1],
                    original[2] - leader_home[2],
                ],
                last: None,
            });
        }

        for row in 0..world.brushes.len() {
            let handle = world.brushes.handle(row);
            let record = &world.brushes.records[row];
            let original = centre(record);

            if truthy(record, "group_follower") {
                let group = record
                    .get("brush_group")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if let Some(&leader) = leaders_by_group.get(group) {
                    if let Some(leader_record) = world.brushes.record(leader) {
                        let leader_home = centre(leader_record);
                        this.group_followers.push(GroupFollower {
                            handle,
                            leader,
                            original,
                            offset: [
                                original[0] - leader_home[0],
                                original[1] - leader_home[1],
                                original[2] - leader_home[2],
                            ],
                        });
                    }
                }
            }

            if truthy(record, "is_mover") {
                this.movers.push(handle);
                let path_target = record
                    .get("path_target")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if truthy(record, "start_on") && !path_target.is_empty() {
                    this.path_states.insert(
                        handle,
                        PathState {
                            current_node: path_target.to_string(),
                            lerp_t: 0.0,
                            origin: original,
                            waiting: false,
                            wait_remaining: 0.0,
                            stop_here: false,
                        },
                    );
                } else if !truthy(record, "move_once") {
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
                        swing_side: 0.0,
                        waiting_for_clear: false,
                    },
                );
            }
        }
        this
    }

    /// Publish the live mover and door poses into a render-frame table.
    ///
    /// This mirrors Python MoverTable.publish's column contract: movers write
    /// centre and spin, sliding doors write centre only, and swinging doors
    /// write centre plus their Y-axis spin. Doors are deliberately processed
    /// after movers so a brush present in both groups has the door's pose.
    /// Rows at rest are written back to their authored centre; authored World
    /// records are never changed.
    pub fn publish_render_table(&self, world: &World, table: &mut TransformTable) -> usize {
        let mut written = 0;
        for handle in &self.movers {
            let Some(record) = world.brushes.record(*handle) else {
                continue;
            };
            let runtime = self.runtime_table.entries.get(handle).copied();
            let position = runtime
                .map(|pose| pose.centre)
                .unwrap_or_else(|| centre(record));
            let rotation = render_rotation(runtime);
            written += if table.write_transform(*handle, position, Some(rotation)) {
                1
            } else {
                0
            };
        }
        for handle in &self.doors {
            let Some(record) = world.brushes.record(*handle) else {
                continue;
            };
            let runtime = self.runtime_table.entries.get(handle).copied();
            let position = runtime
                .map(|pose| pose.centre)
                .unwrap_or_else(|| centre(record));
            let rotation = swing_settings(record).map(|_| render_rotation(runtime));
            written += if table.write_transform(*handle, position, rotation) {
                1
            } else {
                0
            };
        }
        written
    }

    /// Build temporary collision brushes for eligible grouped model Things.
    /// Must run after the mover/group tables are constructed but before the
    /// session's spatial grid is populated.
    pub fn attach_group_model_proxies(&mut self, world: &mut World) -> usize {
        let entities = self.group_entities.clone();
        let mut created = 0;
        for entity in entities {
            let Some(row) = world.things.row(entity.handle) else {
                continue;
            };
            let props = &world.things.props[row];
            if props.get("type").and_then(Value::as_str) != Some("prop")
                || truthy(props, "physics_enabled")
                || truthy(props, "rotate_enabled")
            {
                // Physics bodies own their collision, and model-local Rotate
                // needs the separate pivot/orbit transform path.
                continue;
            }
            let Some(leader_record) = world.brushes.record(entity.leader) else {
                continue;
            };
            // Path movers have no bounded travel envelope in this milestone;
            // their proxies will be handled with the path-range follow-up.
            if leader_record
                .get("path_target")
                .and_then(Value::as_str)
                .is_some_and(|target| !target.trim().is_empty())
            {
                continue;
            }
            let Some(mut built) = build_model_proxy(props, entity.original) else {
                continue;
            };
            let leader_home = centre(leader_record);
            let travel = fio_physics::travel::travel_range(leader_record, &Solve);
            let mut low = [
                travel.lo[0] - leader_home[0],
                travel.lo[1] - leader_home[1],
                travel.lo[2] - leader_home[2],
            ];
            let mut high = [
                travel.hi[0] - leader_home[0],
                travel.hi[1] - leader_home[1],
                travel.hi[2] - leader_home[2],
            ];
            if travel.turns {
                let radius = (entity.offset[0] * entity.offset[0]
                    + entity.offset[1] * entity.offset[1]
                    + entity.offset[2] * entity.offset[2])
                    .sqrt();
                for axis in 0..3 {
                    low[axis] += -radius - entity.offset[axis];
                    high[axis] += radius - entity.offset[axis];
                }
            }

            built.record.insert("is_mover", Value::Bool(true));
            built.record.insert("start_on", Value::Bool(false));
            built.record.insert("direction", Value::vec3([0.0; 3]));
            built.record.insert("distance", Value::Float(0.0));
            built.record.insert("_model_collision", Value::Bool(true));
            built.record.insert("_group_model_proxy", Value::Bool(true));
            built
                .record
                .insert("_collision_mode", Value::Str(built.mode.to_string()));
            built.record.insert(
                CARRIED_TRAVEL_KEY,
                Value::Array(vec![
                    Value::vec3(low),
                    Value::vec3(high),
                    Value::Bool(false),
                ]),
            );
            let brush = world.add_brush(built.record);
            self.group_model_proxies.push(GroupModelProxy {
                brush,
                thing: entity.handle,
                thing_home: entity.original,
                proxy_home: built.centre,
                last_thing: entity.original,
            });
            created += 1;
        }
        created
    }

    /// Recompute grouped brush poses from their leader after all movers and
    /// doors have advanced for this tick. Authored brush records stay fixed.
    pub fn update_group_followers(&mut self, world: &mut World) {
        for follower in self.group_followers.iter().copied() {
            let Some(leader_record) = world.brushes.record(follower.leader) else {
                continue;
            };
            let leader_home = centre(leader_record);
            let leader_pose = self.runtime_table.entries.get(&follower.leader).copied();
            let (leader_centre, axis, angle) = match leader_pose {
                Some(pose) => (pose.centre, pose.axis, pose.angle),
                None => (leader_home, [0.0, 1.0, 0.0], 0.0),
            };

            let offset = if let Some(matrix) = rotation_matrix(axis, angle) {
                [
                    matrix[0][0] * follower.offset[0]
                        + matrix[0][1] * follower.offset[1]
                        + matrix[0][2] * follower.offset[2],
                    matrix[1][0] * follower.offset[0]
                        + matrix[1][1] * follower.offset[1]
                        + matrix[1][2] * follower.offset[2],
                    matrix[2][0] * follower.offset[0]
                        + matrix[2][1] * follower.offset[1]
                        + matrix[2][2] * follower.offset[2],
                ]
            } else {
                follower.offset
            };
            let position = [
                leader_centre[0] + offset[0],
                leader_centre[1] + offset[1],
                leader_centre[2] + offset[2],
            ];
            let transform = if angle != 0.0 {
                Runtime::spun(position, axis, angle)
            } else {
                Runtime::moved(position)
            };

            if position == follower.original && angle == 0.0 {
                if self.runtime_table.entries.contains_key(&follower.handle) {
                    self.runtime_table.clear(follower.handle);
                }
            } else if self.runtime_table.entries.get(&follower.handle) != Some(&transform) {
                self.runtime_table.set(follower.handle, transform);
            }
        }

        // Python LogicGroups.update carries entity positions from the same
        // leader centre/spin used above. Facing is deliberately not rotated.
        for entity in &mut self.group_entities {
            let Some(leader_record) = world.brushes.record(entity.leader) else {
                continue;
            };
            let leader_home = centre(leader_record);
            let leader_pose = self.runtime_table.entries.get(&entity.leader).copied();
            let (leader_centre, axis, angle) = match leader_pose {
                Some(pose) => (pose.centre, pose.axis, pose.angle),
                None => (leader_home, [0.0, 1.0, 0.0], 0.0),
            };
            let key = (leader_centre, angle);
            if entity.last == Some(key) {
                continue;
            }
            entity.last = Some(key);

            let offset = if let Some(matrix) = rotation_matrix(axis, angle) {
                [
                    matrix[0][0] * entity.offset[0]
                        + matrix[0][1] * entity.offset[1]
                        + matrix[0][2] * entity.offset[2],
                    matrix[1][0] * entity.offset[0]
                        + matrix[1][1] * entity.offset[1]
                        + matrix[1][2] * entity.offset[2],
                    matrix[2][0] * entity.offset[0]
                        + matrix[2][1] * entity.offset[1]
                        + matrix[2][2] * entity.offset[2],
                ]
            } else {
                entity.offset
            };
            let position = [
                leader_centre[0] + offset[0],
                leader_centre[1] + offset[1],
                leader_centre[2] + offset[2],
            ];
            let Some(row) = world.things.row(entity.handle) else {
                continue;
            };
            if world.things.pos[row].to_array() != position {
                world.set_thing_pos(entity.handle, DVec3::from_array(position));
            }
        }

        // Python CarriedModels.follow: translate each collision proxy by the
        // Thing's carried displacement; do not inherit the group's spin.
        for proxy in &mut self.group_model_proxies {
            let Some(row) = world.things.row(proxy.thing) else {
                continue;
            };
            let thing_now = world.things.pos[row].to_array();
            if thing_now == proxy.last_thing {
                continue;
            }
            proxy.last_thing = thing_now;
            let centre = [
                proxy.proxy_home[0] + thing_now[0] - proxy.thing_home[0],
                proxy.proxy_home[1] + thing_now[1] - proxy.thing_home[1],
                proxy.proxy_home[2] + thing_now[2] - proxy.thing_home[2],
            ];
            if centre == proxy.proxy_home {
                if self.runtime_table.entries.contains_key(&proxy.brush) {
                    self.runtime_table.clear(proxy.brush);
                }
            } else {
                let transform = Runtime::moved(centre);
                if self.runtime_table.entries.get(&proxy.brush) != Some(&transform) {
                    self.runtime_table.set(proxy.brush, transform);
                }
            }
        }
    }

    /// Put carried entities back at their authored positions when Play ends.
    /// This is independent of the brush-property StopPolicy: Python's
    /// LogicGroups.detach always restores the entity home.
    pub fn restore_group_entities(&mut self, world: &mut World) {
        // Remove temporary collision brushes before returning the live world
        // to Edit mode. The grid is session-owned and is dropped immediately
        // after this cleanup.
        for proxy in self.group_model_proxies.drain(..) {
            self.runtime_table.clear(proxy.brush);
            let _ = world.remove_brush(proxy.brush);
        }
        for entity in &self.group_entities {
            let Some(row) = world.things.row(entity.handle) else {
                continue;
            };
            if world.things.pos[row].to_array() != entity.original {
                world.set_thing_pos(entity.handle, DVec3::from_array(entity.original));
            }
        }
        self.group_entities.clear();
    }

    /// Advance one mover row. Path state takes precedence over the regular
    /// back-and-forth mover state, just as LinearMovers._one does in Python.
    pub fn advance_mover(&mut self, handle: Handle, world: &World, dt: f64) -> MoverTick {
        let Some(record) = world.brushes.record(handle) else {
            return MoverTick::default();
        };
        if !truthy(record, "start_on") {
            return MoverTick::default();
        }
        if self.path_states.contains_key(&handle) {
            return self.advance_path(handle, record, world, dt);
        }
        let Some(state) = self.mover_states.get_mut(&handle) else {
            return MoverTick::default();
        };
        let speed = number(record, "speed", 64.0);
        let distance = number(record, "distance", 128.0);
        let direction = mover_direction(record);
        let step = if distance > 0.0 {
            speed * dt / distance
        } else {
            0.0
        };
        let was_end = state.progress >= 1.0;
        let was_start = state.progress <= 0.0;
        let mut outputs = Vec::new();

        if state.forward {
            state.progress += step;
            if state.progress >= 1.0 {
                state.progress = 1.0;
                state.forward = false;
                if !was_end {
                    outputs.push(MoverOutput {
                        source: ObjectRef::Brush(handle),
                        output: "OnFullyOpen",
                        value: None,
                    });
                }
            }
        } else {
            state.progress -= step;
            if state.progress <= 0.0 {
                state.progress = 0.0;
                state.forward = true;
                if !was_start {
                    outputs.push(MoverOutput {
                        source: ObjectRef::Brush(handle),
                        output: "OnFullyClosed",
                        value: None,
                    });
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
        MoverTick {
            outputs,
            ..MoverTick::default()
        }
    }

    fn advance_path(&mut self, handle: Handle, record: &Map, world: &World, dt: f64) -> MoverTick {
        let Some(mut state) = self.path_states.get(&handle).cloned() else {
            return MoverTick::default();
        };
        let current = self
            .runtime_table
            .entries
            .get(&handle)
            .map(|runtime| runtime.centre)
            .unwrap_or_else(|| centre(record));

        let Some((node_handle, target, node_props)) = find_path_node(world, &state.current_node)
        else {
            self.path_states.remove(&handle);
            return MoverTick::default();
        };

        if state.waiting {
            state.wait_remaining -= dt;
            if state.wait_remaining <= 0.0 {
                state.waiting = false;
                let next = next_node_name(&node_props);
                if next.is_empty() {
                    self.path_states.remove(&handle);
                    return MoverTick {
                        outputs: vec![MoverOutput {
                            source: ObjectRef::Brush(handle),
                            output: "OnFullyClosed",
                            value: None,
                        }],
                        stop_before_outputs: true,
                        stop_after_outputs: false,
                        carry_before_outputs: false,
                    };
                }
                state.origin = current;
                state.current_node = next;
                state.lerp_t = 0.0;
            }
            self.path_states.insert(handle, state);
            return MoverTick::default();
        }

        let segment = [
            target[0] - state.origin[0],
            target[1] - state.origin[1],
            target[2] - state.origin[2],
        ];
        let segment_len =
            (segment[0] * segment[0] + segment[1] * segment[1] + segment[2] * segment[2]).sqrt();
        if segment_len < 1.0 {
            state.lerp_t = 1.0;
        } else {
            let speed = number(record, "speed", 64.0) * number(&node_props, "speed", 1.0).max(0.01);
            state.lerp_t += (speed * dt) / segment_len;
        }

        if state.lerp_t >= 1.0 {
            self.publish(handle, centre(record), target);
            let node_name = state.current_node.clone();
            let mover_name = record
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut outputs = vec![
                MoverOutput {
                    source: ObjectRef::Brush(handle),
                    output: "OnPathNodeReached",
                    value: Some(node_name),
                },
                MoverOutput {
                    source: ObjectRef::Brush(handle),
                    output: "OnFullyOpen",
                    value: None,
                },
                MoverOutput {
                    source: ObjectRef::Thing(node_handle),
                    output: "OnMoverArrived",
                    value: Some(mover_name),
                },
            ];

            if state.stop_here {
                self.path_states.remove(&handle);
                return MoverTick {
                    outputs,
                    stop_before_outputs: false,
                    stop_after_outputs: true,
                    carry_before_outputs: true,
                };
            }

            let wait_time = number(&node_props, "wait_time", 0.0).max(0.0);
            if wait_time > 0.0 {
                state.waiting = true;
                state.wait_remaining = wait_time;
                self.path_states.insert(handle, state);
            } else {
                let next = next_node_name(&node_props);
                if next.is_empty() {
                    outputs.push(MoverOutput {
                        source: ObjectRef::Brush(handle),
                        output: "OnFullyClosed",
                        value: None,
                    });
                    self.path_states.remove(&handle);
                } else {
                    state.origin = target;
                    state.current_node = next;
                    state.lerp_t = 0.0;
                    self.path_states.insert(handle, state);
                }
            }
            MoverTick {
                outputs,
                carry_before_outputs: true,
                ..MoverTick::default()
            }
        } else {
            let t = state.lerp_t;
            let eased = if t < 0.5 {
                4.0 * t * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
            };
            let position = [
                state.origin[0] + segment[0] * eased,
                state.origin[1] + segment[1] * eased,
                state.origin[2] + segment[2] * eased,
            ];
            self.publish(handle, centre(record), position);
            self.path_states.insert(handle, state);
            MoverTick {
                carry_before_outputs: true,
                ..MoverTick::default()
            }
        }
    }

    pub fn start_follow_path(&mut self, handle: Handle, world: &World, target: &str) -> bool {
        if target.trim().is_empty() {
            return false;
        }
        let Some(record) = world.brushes.record(handle) else {
            return false;
        };
        if !self.path_states.contains_key(&handle) {
            let origin = self.current_position(handle, record);
            self.path_states.insert(
                handle,
                PathState {
                    current_node: target.trim().to_string(),
                    lerp_t: 0.0,
                    origin,
                    waiting: false,
                    wait_remaining: 0.0,
                    stop_here: false,
                },
            );
        }
        self.mover_states.remove(&handle);
        true
    }

    pub fn move_to_path_node(&mut self, handle: Handle, world: &World, target: &str) -> bool {
        if target.trim().is_empty() || find_path_node(world, target.trim()).is_none() {
            return false;
        }
        let Some(record) = world.brushes.record(handle) else {
            return false;
        };
        let origin = self.current_position(handle, record);
        self.path_states.insert(
            handle,
            PathState {
                current_node: target.trim().to_string(),
                lerp_t: 0.0,
                origin,
                waiting: false,
                wait_remaining: 0.0,
                stop_here: true,
            },
        );
        self.mover_states.remove(&handle);
        true
    }

    pub fn stop_path(&mut self, handle: Handle) {
        self.path_states.remove(&handle);
        self.mover_states.remove(&handle);
    }

    pub fn is_following_path(&self, handle: Handle) -> bool {
        self.path_states.contains_key(&handle)
    }

    /// Current mover/door centre, including a runtime transform when moved.
    pub fn position_of(&self, handle: Handle, world: &World) -> Option<[f64; 3]> {
        let record = world.brushes.record(handle)?;
        Some(self.current_position(handle, record))
    }

    fn current_position(&self, handle: Handle, record: &Map) -> [f64; 3] {
        self.runtime_table
            .entries
            .get(&handle)
            .map(|runtime| runtime.centre)
            .unwrap_or_else(|| centre(record))
    }

    /// Predict a door's next world AABB and test it against every active
    /// player hull. This mirrors Doors._in_the_way, including its contact
    /// tolerance and the rule that a player riding this brush is carried.
    fn door_would_block(
        &self,
        handle: Handle,
        record: &Map,
        opening: bool,
        delta: f64,
        players: &[DoorBlocker],
    ) -> bool {
        let Some(state) = self.door_states.get(&handle) else {
            return false;
        };
        let distance = swing_distance(record).unwrap_or_else(|| door_distance(record));
        if distance <= 0.0 {
            return false;
        }
        let step = number(record, "door_speed", number(record, "speed", 128.0)) * delta / distance;
        let after = if opening {
            (state.progress + step).min(1.0)
        } else {
            (state.progress - step).max(0.0)
        };
        if after == state.progress {
            return false;
        }

        let authored = authored_box(record, &Solve);
        let (centre, half) = if swing_settings(record).is_some() {
            let Some(transform) = swing_transform(record, after, state.swing_side) else {
                return false;
            };
            let half = turned_half_now(
                authored[3],
                authored[4],
                authored[5],
                0.0,
                1.0,
                0.0,
                transform.angle,
            );
            (transform.centre, half)
        } else {
            let direction = door_direction(record);
            let centre = [
                state.original[0] + direction[0] * distance * after,
                state.original[1] + direction[1] * distance * after,
                state.original[2] + direction[2] * distance * after,
            ];
            (centre, [authored[3], authored[4], authored[5]])
        };
        let bounds = [
            centre[0] - half[0],
            centre[1] - half[1],
            centre[2] - half[2],
            centre[0] + half[0],
            centre[1] + half[1],
            centre[2] + half[2],
        ];

        const TOUCH: f64 = 0.01;
        for player in players {
            if player.ground == Some(handle) {
                continue;
            }
            if (0..3).all(|axis| {
                bounds[axis] < player.pos[axis] + player.half[axis] - TOUCH
                    && bounds[axis + 3] > player.pos[axis] - player.half[axis] + TOUCH
            }) {
                return true;
            }
        }
        false
    }

    /// Python's Doors.give_way: run once over the authored door order before
    /// any door advances. Opening leaves wait for clearance; closing leaves
    /// reverse and synchronously report OnOpen. Linked closing leaves turn
    /// back together, matching the double-door rule.
    pub(crate) fn give_way(
        &mut self,
        world: &World,
        players: &[DoorBlocker],
        delta: f64,
    ) -> Vec<MoverOutput> {
        let doors = self.doors.clone();
        let mut outputs = Vec::new();

        for handle in doors.iter().copied() {
            let Some(record) = world.brushes.record(handle) else {
                continue;
            };
            let Some((phase, waiting)) = self
                .door_states
                .get(&handle)
                .map(|state| (state.phase, state.waiting_for_clear))
            else {
                continue;
            };
            // A manual Open/Close/Reverse clears the waiting marker on its
            // next pass. Only a still-stopped waiting row is tested as paused.
            let waiting_stopped = waiting && phase == DoorPhase::Stopped;
            if waiting && !waiting_stopped {
                if let Some(state) = self.door_states.get_mut(&handle) {
                    state.waiting_for_clear = false;
                }
            }
            if !matches!(phase, DoorPhase::Opening | DoorPhase::Closing) && !waiting_stopped {
                continue;
            }
            let opening = phase != DoorPhase::Closing;
            let blocked = self.door_would_block(handle, record, opening, delta, players);

            if waiting_stopped {
                if !blocked {
                    if let Some(state) = self.door_states.get_mut(&handle) {
                        state.phase = DoorPhase::Opening;
                        state.waiting_for_clear = false;
                    }
                }
            } else if blocked && opening {
                if let Some(state) = self.door_states.get_mut(&handle) {
                    state.phase = DoorPhase::Stopped;
                    state.waiting_for_clear = true;
                }
            } else if blocked {
                let link = record
                    .get("door_link")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let mut turned = vec![handle];
                if !link.is_empty() {
                    for other in doors.iter().copied() {
                        if other == handle {
                            continue;
                        }
                        let Some(other_state) = self.door_states.get(&other) else {
                            continue;
                        };
                        if other_state.phase != DoorPhase::Closing {
                            continue;
                        }
                        let same_link = world
                            .brushes
                            .record(other)
                            .and_then(|r| r.get("door_link"))
                            .and_then(Value::as_str)
                            .is_some_and(|value| value.trim() == link);
                        if same_link {
                            turned.push(other);
                        }
                    }
                }
                for other in turned {
                    if let Some(state) = self.door_states.get_mut(&other) {
                        state.phase = DoorPhase::Opening;
                        state.waiting_for_clear = false;
                        outputs.push(MoverOutput {
                            source: ObjectRef::Brush(other),
                            output: "OnOpen",
                            value: None,
                        });
                    }
                }
            }
        }
        outputs
    }

    /// Advance a sliding or swinging door using Python Doors._one semantics.
    pub fn advance_door(&mut self, handle: Handle, world: &World, dt: f64) -> Option<&'static str> {
        let record = world.brushes.record(handle)?;
        let (output, original, progress, swing_side, swinging) = {
            let state = self.door_states.get_mut(&handle)?;
            let speed = number(record, "door_speed", number(record, "speed", 128.0));
            let swinging = swing_settings(record).is_some();
            let distance = swing_distance(record).unwrap_or_else(|| door_distance(record));
            let direction = door_direction(record);
            let step = if distance > 0.0 {
                speed * dt / distance
            } else {
                0.0
            };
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

            let progress = state.progress;
            let swing_side = state.swing_side;
            if swinging && progress <= 0.0 {
                state.swing_side = 0.0;
            }
            (output, state.original, progress, swing_side, swinging)
        };

        if swinging {
            if progress <= 0.0 {
                if self.runtime_table.entries.contains_key(&handle) {
                    self.runtime_table.clear(handle);
                }
            } else if let Some(transform) = swing_transform(record, progress, swing_side) {
                if self.runtime_table.entries.get(&handle) != Some(&transform) {
                    self.runtime_table.set(handle, transform);
                }
            }
        } else {
            let distance = door_distance(record);
            let direction = door_direction(record);
            let position = [
                original[0] + direction[0] * distance * progress,
                original[1] + direction[1] * distance * progress,
                original[2] + direction[2] * distance * progress,
            ];
            self.publish(handle, original, position);
        }
        output
    }

    /// Aim an away-mode leaf from the player position before applying the input.
    pub fn door_input_at(
        &mut self,
        handle: Handle,
        input: &str,
        world: &World,
        at: Option<[f64; 3]>,
    ) -> Option<&'static str> {
        let should_open = self
            .door_states
            .get(&handle)
            .is_some_and(|state| match input {
                "open" => matches!(
                    state.phase,
                    DoorPhase::Closed | DoorPhase::Closing | DoorPhase::Stopped
                ),
                "toggle" => state.phase == DoorPhase::Closed,
                "reverse" => {
                    matches!(state.phase, DoorPhase::Closed | DoorPhase::Closing)
                        || (state.phase == DoorPhase::Stopped && state.progress < 0.5)
                }
                _ => false,
            });
        if should_open {
            if let (Some(record), Some(state)) = (
                world.brushes.record(handle),
                self.door_states.get_mut(&handle),
            ) {
                aim_swing(record, state, at);
            }
        }
        self.door_input(handle, input)
    }

    /// Apply a door input and return any synchronous output it fires.
    pub fn door_input(&mut self, handle: Handle, input: &str) -> Option<&'static str> {
        let state = self.door_states.get_mut(&handle)?;
        match input {
            "open" => {
                if matches!(
                    state.phase,
                    DoorPhase::Closed | DoorPhase::Closing | DoorPhase::Stopped
                ) {
                    state.phase = DoorPhase::Opening;
                    Some("OnOpen")
                } else {
                    None
                }
            }
            "close" => {
                if matches!(
                    state.phase,
                    DoorPhase::Open | DoorPhase::Opening | DoorPhase::Stopped
                ) {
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

    #[test]
    fn grouped_light_follows_mover_translation_and_stop_restores_its_home() {
        let doc = parse(
            r#"{"version":5,"brushes":[
                {"id":"lift","pos":[0,100,0],"size":[128,16,128],
                 "is_mover":true,"start_on":true,"speed":400.0,
                 "distance":200.0,"direction":[0,1,0],"brush_group":"lift"}
            ],"things":[
                {"type":"light","pos":[40,150,0],
                 "properties":{"type":"light","name":"lamp","brush_group":"lift"}}
            ]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let lift = world.brushes.handle(0);
        let lamp = world.things.handle(0);
        let mut movers = MoverSystem::new(&world);

        for _ in 0..20 {
            movers.advance_mover(lift, &world, 1.0 / 60.0);
            movers.update_group_followers(&mut world);
        }

        let lift_now = movers.runtime_table.entries[&lift].centre;
        let lamp_row = world.things.row(lamp).unwrap();
        let lamp_now = world.things.pos[lamp_row].to_array();
        assert!(lift_now[1] > 150.0);
        assert_eq!(
            lamp_now,
            [lift_now[0] + 40.0, lift_now[1] + 50.0, lift_now[2]]
        );

        movers.restore_group_entities(&mut world);
        let lamp_row = world.things.row(lamp).unwrap();
        assert_eq!(world.things.pos[lamp_row].to_array(), [40.0, 150.0, 0.0]);
    }

    #[test]
    fn grouped_entity_orbits_with_leader_spin_but_keeps_its_own_facing() {
        let doc = parse(
            r#"{"version":5,"brushes":[
                {"id":"lift","pos":[0,0,0],"size":[128,16,128],
                 "is_mover":true,"brush_group":"lift"}
            ],"things":[
                {"type":"light","pos":[40,30,0],
                 "properties":{"type":"light","name":"lamp","brush_group":"lift",
                               "rotation":[0,25,0]}}
            ]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let lift = world.brushes.handle(0);
        let lamp = world.things.handle(0);
        let mut movers = MoverSystem::new(&world);
        movers.runtime_table.set(
            lift,
            Runtime::spun([10.0, 20.0, 30.0], [0.0, 1.0, 0.0], 90.0),
        );

        movers.update_group_followers(&mut world);

        let row = world.things.row(lamp).unwrap();
        assert!((world.things.pos[row].x - 10.0).abs() < 1.0e-9);
        assert!((world.things.pos[row].y - 50.0).abs() < 1.0e-9);
        assert!((world.things.pos[row].z + 10.0).abs() < 1.0e-9);
        assert_eq!(
            world.things.props[row]
                .get("rotation")
                .and_then(Value::as_array)
                .unwrap()
                .iter()
                .map(Value::as_f64)
                .collect::<Vec<_>>(),
            vec![Some(0.0), Some(25.0), Some(0.0)]
        );
    }

    #[test]
    fn parented_entities_path_lights_and_unmatched_groups_are_not_carried() {
        let doc = parse(
            r#"{"version":5,"brushes":[
                {"id":"lift","pos":[0,0,0],"size":[128,16,128],
                 "is_mover":true,"brush_group":"lift"}
            ],"things":[
                {"type":"light","pos":[10,0,0],
                 "properties":{"type":"light","name":"ordinary","brush_group":"lift"}},
                {"type":"light","pos":[20,0,0],
                 "properties":{"type":"light","name":"parented","brush_group":"lift",
                               "parent_mover":"lift"}},
                {"type":"light","pos":[30,0,0],
                 "properties":{"type":"light","name":"path-light","brush_group":"lift",
                               "path_target":"LightPath"}},
                {"type":"light","pos":[40,0,0],
                 "properties":{"type":"light","name":"other","brush_group":"elsewhere"}},
                {"type":"light","pos":[50,0,0],
                 "properties":{"type":"light","name":"loose"}},
                {"type":"thing","properties":{"type":"thing","name":"default-pos",
                                                "brush_group":"lift"}}
            ]}"#,
        )
        .unwrap();
        let world = World::from_level(&doc).unwrap();
        let movers = MoverSystem::new(&world);

        assert_eq!(movers.group_entities.len(), 2);
        let row = world.things.row(world.things.handle(0)).unwrap();
        assert_eq!(world.things.pos[row].to_array(), [10.0, 0.0, 0.0]);
        let default_pos = world.things.handle(5);
        let row = world.things.row(default_pos).unwrap();
        assert_eq!(world.things.pos[row].to_array(), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn grouped_prop_collision_proxy_tracks_the_thing_in_the_spatial_grid_and_cleans_up() {
        // Python oracle: tests/logic/test_brush_groups_play.py::
        // test_a_grouped_solid_model_s_collision_rides_its_group_s_mover.
        // Rust represents mesh collision with convex brush planes, so the
        // mesh case proves a bounded convex-hull proxy, not arbitrary triangles.
        for mode in ["aabb", "mesh"] {
            let doc = parse(&format!(
                r#"{{"version":5,"brushes":[
                    {{"id":"lift","name":"lift","pos":[0,100,0],"size":[128,16,128],
                     "is_mover":true,"start_on":true,"speed":400.0,"distance":200.0,
                     "direction":[0,1,0],"brush_group":"lift"}}
                ],"things":[
                    {{"type":"prop","pos":[0,108,0],
                     "properties":{{"type":"prop","name":"drum","id":"drum",
                       "model_path":"assets/models/Oil_Drum.obj",
                       "collision_shape":"{mode}","no_collision":false,
                       "render_mode":"model","brush_group":"lift"}}}},
                    {{"type":"prop","pos":[20,108,0],
                     "properties":{{"type":"prop","name":"physics-drum","id":"physics-drum",
                       "model_path":"assets/models/Oil_Drum.obj",
                       "collision_shape":"{mode}","no_collision":false,
                       "physics_enabled":true,"brush_group":"lift"}}}},
                    {{"type":"prop","pos":[40,108,0],
                     "properties":{{"type":"prop","name":"rotating-drum","id":"rotating-drum",
                       "model_path":"assets/models/Oil_Drum.obj",
                       "collision_shape":"{mode}","no_collision":false,
                       "rotate_enabled":true,"brush_group":"lift"}}}}
                ]}}"#,
            ))
            .unwrap();
            let mut world = World::from_level(&doc).unwrap();
            let lift = world.brushes.handle(0);
            let drum = world.things.handle(0);
            let mut movers = MoverSystem::new(&world);
            assert_eq!(movers.attach_group_model_proxies(&mut world), 1);
            assert_eq!(movers.group_model_proxies.len(), 1);
            let proxy = movers.group_model_proxies[0].brush;
            let mut grid = fio_physics::SpatialGrid::new();
            grid.populate(&mut world, &movers.runtime_table, &Solve);

            let row = grid.row_of(proxy).expect("model proxy must be filed");
            let home = *grid.row_bounds(row);
            let (home_bottom, home_top) = grid.column(row, 0.0, 0.0);
            assert!(
                home_bottom.is_finite() && home_top.is_finite(),
                "{mode}: {home_bottom} {home_top}"
            );
            assert!(
                home_top > 160.0,
                "{mode}: model proxy should cover its authored height"
            );

            for _ in 0..15 {
                movers.advance_mover(lift, &world, 1.0 / 60.0);
                movers.update_group_followers(&mut world);
                grid.sync(&mut world, &movers.runtime_table, &Solve);
            }

            let thing_row = world.things.row(drum).unwrap();
            let drum_y = world.things.pos[thing_row].y;
            assert!(
                drum_y > 190.0,
                "{mode}: grouped Prop should have moved, y={drum_y}"
            );

            let moved = *grid.row_bounds(row);
            let dy = moved[1] - home[1];
            assert!(dy > 80.0, "{mode}: proxy bounds did not follow, dy={dy}");
            assert!((moved[4] - home[4] - dy).abs() < 1.0e-6);
            let (bottom, top) = grid.column(row, 0.0, 0.0);
            assert!(
                (bottom - home_bottom - dy).abs() < 1.0e-5,
                "{mode}: bottom {bottom}, dy {dy}"
            );
            assert!(
                (top - home_top - dy).abs() < 1.0e-5,
                "{mode}: top {top}, dy {dy}"
            );

            movers.restore_group_entities(&mut world);
            assert!(
                world.brushes.record(proxy).is_none(),
                "{mode}: temporary proxy survived Stop"
            );
            assert!(!movers.runtime_table.entries.contains_key(&proxy));
            let thing_row = world.things.row(drum).unwrap();
            assert_eq!(world.things.pos[thing_row].to_array(), [0.0, 108.0, 0.0]);
        }
    }

    #[test]
    fn render_publication_matches_runtime_columns_and_returns_rows_home() {
        let doc = parse(
            r#"{"version":5,"brushes":[
                {"pos":[0,0,0],"size":[64,16,64],"is_mover":true,"id":"lift"},
                {"pos":[100,0,0],"size":[64,64,64],"is_door":true,"id":"slide"},
                {"pos":[200,88,0],"size":[128,176,8],"is_door":true,"door_mode":"swing","id":"swing"}
            ],"things":[]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let lift = world.brushes.handle(0);
        let slide = world.brushes.handle(1);
        let swing = world.brushes.handle(2);
        let mut movers = MoverSystem::new(&world);
        let mut table = TransformTable::from_world(&world);

        movers.runtime_table.set(
            lift,
            Runtime::spun([10.0, 20.0, 30.0], [0.0, 1.0, 0.0], 30.0),
        );
        movers
            .runtime_table
            .set(slide, Runtime::moved([110.0, 0.0, 0.0]));
        movers.runtime_table.set(
            swing,
            Runtime::spun([180.0, 88.0, -64.0], [0.0, 1.0, 0.0], 90.0),
        );

        assert_eq!(movers.publish_render_table(&world, &mut table), 3);
        let lift_slot = table.slot_of(lift).unwrap();
        let slide_slot = table.slot_of(slide).unwrap();
        let swing_slot = table.slot_of(swing).unwrap();
        assert_eq!(
            &table.bounds[lift_slot * 6..lift_slot * 6 + 3],
            &[10.0, 20.0, 30.0]
        );
        assert_eq!(
            &table.rot[lift_slot * 4..lift_slot * 4 + 4],
            &[0.0, 1.0, 0.0, 30.0]
        );
        assert_eq!(
            &table.bounds[slide_slot * 6..slide_slot * 6 + 3],
            &[110.0, 0.0, 0.0]
        );
        assert_eq!(&table.rot[slide_slot * 4..slide_slot * 4 + 4], &[0.0; 4]);
        assert_eq!(
            &table.bounds[swing_slot * 6..swing_slot * 6 + 3],
            &[180.0, 88.0, -64.0]
        );
        assert_eq!(
            &table.rot[swing_slot * 4..swing_slot * 4 + 4],
            &[0.0, 1.0, 0.0, 90.0]
        );

        let version = table.transform_version();
        assert_eq!(movers.publish_render_table(&world, &mut table), 0);
        assert_eq!(table.transform_version(), version);

        movers.runtime_table.clear(lift);
        movers.runtime_table.clear(slide);
        movers.runtime_table.clear(swing);
        assert_eq!(movers.publish_render_table(&world, &mut table), 3);
        assert_eq!(
            &table.bounds[lift_slot * 6..lift_slot * 6 + 3],
            &[0.0, 0.0, 0.0]
        );
        assert_eq!(&table.rot[lift_slot * 4..lift_slot * 4 + 4], &[0.0; 4]);
        assert_eq!(
            &table.bounds[slide_slot * 6..slide_slot * 6 + 3],
            &[100.0, 0.0, 0.0]
        );
        assert_eq!(
            &table.bounds[swing_slot * 6..swing_slot * 6 + 3],
            &[200.0, 88.0, 0.0]
        );
        assert_eq!(&table.rot[swing_slot * 4..swing_slot * 4 + 4], &[0.0; 4]);

        // Render publication never changes authored map placement.
        assert_eq!(
            world
                .brushes
                .record(lift)
                .unwrap()
                .get("pos")
                .unwrap()
                .as_vec3(),
            Some([0.0, 0.0, 0.0])
        );
    }

    fn world(record: &str) -> World {
        let doc = parse(&format!(
            r#"{{"version":5,"brushes":[{record}],"things":[]}}"#
        ))
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    #[test]
    fn mover_uses_eased_progress_and_preserves_authored_position() {
        let w = world(
            r#"{"pos":[0,0,0],"size":[64,16,64],"is_mover":true,"start_on":true,"speed":64,"distance":128}"#,
        );
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        for _ in 0..60 {
            assert!(movers.advance_mover(h, &w, 1.0 / 60.0).outputs.is_empty());
        }
        let halfway = movers.runtime_table.entries[&h].centre;
        assert!((halfway[1] - 64.0).abs() < 1e-9, "{halfway:?}");

        let mut opened = None;
        for _ in 0..61 {
            opened = movers
                .advance_mover(h, &w, 1.0 / 60.0)
                .outputs
                .first()
                .map(|event| event.output)
                .or(opened);
        }
        assert_eq!(opened, Some("OnFullyOpen"));
        assert_eq!(movers.runtime_table.entries[&h].centre, [0.0, 128.0, 0.0]);

        let mut closed = None;
        for _ in 0..121 {
            closed = movers
                .advance_mover(h, &w, 1.0 / 60.0)
                .outputs
                .first()
                .map(|event| event.output)
                .or(closed);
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
        let w = world(
            r#"{"pos":[10,20,30],"size":[64,128,64],"is_door":true,"door_direction":"east","door_speed":64,"door_distance":128,"door_lip":8}"#,
        );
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
    fn swing_door_turns_about_hinge_away_from_player_and_publishes_spin() {
        let w = world(
            r#"{"pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_hinge":"min","door_speed":200,"open_time":3.0}"#,
        );
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        // A player north (+Z) makes the leaf swing south (-Z), matching
        // tests/logic/test_swing_doors.py.
        assert_eq!(
            movers.door_input_at(h, "open", &w, Some([-64.0, 100.0, 300.0])),
            Some("OnOpen")
        );
        for _ in 0..120 {
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        let runtime = movers.runtime_table.entries[&h];
        assert!((runtime.centre[0] + 124.0).abs() < 1e-6, "{runtime:?}");
        assert!((runtime.centre[2] - 140.0).abs() < 1e-6, "{runtime:?}");
        assert_eq!(runtime.axis, [0.0, 1.0, 0.0]);
        assert!((runtime.angle - 90.0).abs() < 1e-6);
        let half =
            fio_geometry::placement::turned_half(64.0, 88.0, 4.0, runtime.axis, runtime.angle);
        assert!(
            (half[0] - 4.0).abs() < 1e-6 && (half[2] - 64.0).abs() < 1e-6,
            "{half:?}"
        );
        assert_eq!(
            w.brushes.record(h).unwrap().get("pos").unwrap().as_vec3(),
            Some([-64.0, 88.0, 208.0])
        );
    }

    #[test]
    fn swing_door_uses_the_other_side_or_its_fixed_side() {
        let leaf = r#"{"pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_hinge":"min","door_speed":200}"#;
        let w = world(leaf);
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        movers.door_input_at(h, "open", &w, Some([-64.0, 100.0, 120.0]));
        for _ in 0..120 {
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        assert!((movers.runtime_table.entries[&h].centre[2] - 276.0).abs() < 1e-6);

        let w = world(
            r#"{"pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_swing_side":"positive","door_speed":200}"#,
        );
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        movers.door_input_at(h, "open", &w, Some([-64.0, 100.0, 300.0]));
        for _ in 0..120 {
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        assert!((movers.runtime_table.entries[&h].centre[2] - 276.0).abs() < 1e-6);
    }

    #[test]
    fn swing_door_speed_is_the_free_edges_arc_length() {
        let w = world(
            r#"{"pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_speed":200}"#,
        );
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        movers.door_input_at(h, "open", &w, Some([-64.0, 100.0, 300.0]));
        for _ in 0..10 {
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        let arc = 128.0 * std::f64::consts::FRAC_PI_2;
        let progress = (200.0 * 10.0 / 60.0) / arc;
        let expected_angle = 90.0 * progress;
        let actual = movers.runtime_table.entries[&h].angle;
        assert!(
            (actual - expected_angle).abs() < 1e-9,
            "{actual} != {expected_angle}"
        );
    }

    #[test]
    fn swing_door_returns_exactly_to_its_authored_pose() {
        let w = world(
            r#"{"pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_speed":200,"open_time":0.2}"#,
        );
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        movers.door_input_at(h, "open", &w, Some([-64.0, 100.0, 300.0]));
        for _ in 0..240 {
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        assert_eq!(movers.door_states[&h].phase, DoorPhase::Closed);
        assert_eq!(movers.door_states[&h].progress, 0.0);
        assert!(!movers.runtime_table.entries.contains_key(&h));
        assert_eq!(
            w.brushes.record(h).unwrap().get("pos").unwrap().as_vec3(),
            Some([-64.0, 88.0, 208.0])
        );
    }

    fn player_blocker(z: f64, ground: Option<Handle>) -> DoorBlocker {
        DoorBlocker {
            pos: [-64.0, 100.0, z],
            half: [16.0, 36.0, 16.0],
            ground,
        }
    }

    #[test]
    fn swing_door_waits_when_its_next_pose_enters_the_player_hull() {
        let w = world(
            r#"{"pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_swing_side":"positive","door_speed":200}"#,
        );
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        movers.door_input_at(h, "open", &w, Some([-64.0, 100.0, 300.0]));

        for _ in 0..120 {
            movers.give_way(&w, &[player_blocker(300.0, None)], 1.0 / 60.0);
            movers.advance_door(h, &w, 1.0 / 60.0);
            if movers.door_states[&h].phase == DoorPhase::Stopped {
                break;
            }
        }
        assert_eq!(movers.door_states[&h].phase, DoorPhase::Stopped);
        assert!(movers.door_states[&h].waiting_for_clear);
        assert!(movers.door_states[&h].progress < 1.0);

        for _ in 0..120 {
            movers.give_way(&w, &[player_blocker(420.0, None)], 1.0 / 60.0);
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        assert_eq!(movers.door_states[&h].phase, DoorPhase::Open);
        assert!(!movers.door_states[&h].waiting_for_clear);
    }

    #[test]
    fn closing_swing_door_reopens_instead_of_entering_the_player() {
        let w = world(
            r#"{"pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_swing_side":"positive","door_speed":200,"open_time":10.0}"#,
        );
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        movers.door_input_at(h, "open", &w, Some([-64.0, 100.0, 420.0]));
        for _ in 0..120 {
            movers.give_way(&w, &[player_blocker(420.0, None)], 1.0 / 60.0);
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        // Let the open timer transition to Closing, then place a player in
        // the next pose's sweep.
        movers.door_states.get_mut(&h).unwrap().open_timer = 0.0;
        movers.advance_door(h, &w, 1.0 / 60.0);
        assert_eq!(movers.door_states[&h].phase, DoorPhase::Closing);
        let mut outputs = Vec::new();
        for _ in 0..40 {
            let mut events = movers.give_way(&w, &[player_blocker(300.0, None)], 1.0 / 60.0);
            outputs.append(&mut events);
            if !outputs.is_empty() {
                break;
            }
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        assert_eq!(
            outputs.iter().map(|event| event.output).collect::<Vec<_>>(),
            ["OnOpen"]
        );
        assert_eq!(movers.door_states[&h].phase, DoorPhase::Opening);
    }

    #[test]
    fn sliding_door_waits_when_the_next_translation_enters_the_player() {
        let w = world(
            r#"{"pos":[0,100,0],"size":[64,64,64],"is_door":true,"door_direction":"east","door_speed":128,"door_distance":128}"#,
        );
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        assert_eq!(movers.door_input(h, "open"), Some("OnOpen"));
        let outputs = movers.give_way(
            &w,
            &[DoorBlocker {
                pos: [30.0, 100.0, 0.0],
                half: [16.0, 32.0, 16.0],
                ground: None,
            }],
            1.0 / 60.0,
        );
        assert!(outputs.is_empty());
        assert_eq!(movers.door_states[&h].phase, DoorPhase::Stopped);
        assert!(movers.door_states[&h].waiting_for_clear);
    }

    #[test]
    fn linked_closing_leaves_reverse_together_when_one_is_blocked() {
        let doc = parse(
            r#"{"version":5,"brushes":[
                {"pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_swing_side":"positive","door_speed":200,"door_link":"shaft"},
                {"pos":[200,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_swing_side":"positive","door_speed":200,"door_link":"shaft"}
            ],"things":[]}"#,
        ).unwrap();
        let w = World::from_level(&doc).unwrap();
        let first = w.brushes.handle(0);
        let second = w.brushes.handle(1);
        let mut movers = MoverSystem::new(&w);
        for handle in [first, second] {
            let state = movers.door_states.get_mut(&handle).unwrap();
            state.phase = DoorPhase::Closing;
            state.progress = 0.8;
            state.swing_side = 1.0;
        }
        let events = movers.give_way(
            &w,
            &[DoorBlocker {
                pos: [-95.0, 100.0, 300.0],
                half: [16.0, 36.0, 16.0],
                ground: None,
            }],
            1.0 / 60.0,
        );
        assert_eq!(
            events.iter().map(|event| event.source).collect::<Vec<_>>(),
            [ObjectRef::Brush(first), ObjectRef::Brush(second)]
        );
        assert!(events.iter().all(|event| event.output == "OnOpen"));
        assert_eq!(movers.door_states[&first].phase, DoorPhase::Opening);
        assert_eq!(movers.door_states[&second].phase, DoorPhase::Opening);
    }

    #[test]
    fn riding_player_does_not_block_their_own_door() {
        let w = world(
            r#"{"pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_swing_side":"positive","door_speed":200}"#,
        );
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        movers.door_input_at(h, "open", &w, Some([-64.0, 100.0, 300.0]));
        for _ in 0..120 {
            movers.give_way(&w, &[player_blocker(300.0, Some(h))], 1.0 / 60.0);
            movers.advance_door(h, &w, 1.0 / 60.0);
        }
        assert_eq!(movers.door_states[&h].phase, DoorPhase::Open);
    }

    #[test]
    fn waiting_swing_door_resumes_when_physics_is_disabled() {
        let w = world(
            r#"{"pos":[-64,88,208],"size":[128,176,8],"is_door":true,"door_mode":"swing","door_swing_side":"positive","door_speed":200}"#,
        );
        let h = w.brushes.handle(0);
        let mut movers = MoverSystem::new(&w);
        movers.door_input_at(h, "open", &w, Some([-64.0, 100.0, 300.0]));
        for _ in 0..120 {
            movers.give_way(&w, &[player_blocker(300.0, None)], 1.0 / 60.0);
            movers.advance_door(h, &w, 1.0 / 60.0);
            if movers.door_states[&h].phase == DoorPhase::Stopped {
                break;
            }
        }
        assert_eq!(movers.door_states[&h].phase, DoorPhase::Stopped);
        movers.give_way(&w, &[], 1.0 / 60.0);
        assert_eq!(movers.door_states[&h].phase, DoorPhase::Opening);
        assert!(!movers.door_states[&h].waiting_for_clear);
    }

    fn lift_world() -> World {
        let doc = parse(
            r#"{"version":5,"brushes":[
                {"pos":[0,32,0],"size":[128,16,128],"is_mover":true,"start_on":true,"speed":200,"distance":0,"name":"Lift","id":"lift"}
            ],"things":[
                {"type":"path_node","pos":[0,32,0],"properties":{"name":"Floor1","next_node":"Floor2","speed":1.0,"wait_time":0.0}},
                {"type":"path_node","pos":[0,288,0],"properties":{"name":"Floor2","next_node":"Floor3","speed":1.0,"wait_time":0.5}},
                {"type":"path_node","pos":[0,544,0],"properties":{"name":"Floor3","next_node":"Floor1","speed":1.0,"wait_time":0.0}}
            ]}"#,
        )
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    #[test]
    fn move_to_path_node_ignores_next_node_and_wait_time_then_stops() {
        let world = lift_world();
        let lift = world.brushes.handle(0);
        let mut movers = MoverSystem::new(&world);
        assert!(movers.move_to_path_node(lift, &world, "Floor2"));

        let mut events = Vec::new();
        for _ in 0..240 {
            let tick = movers.advance_mover(lift, &world, 1.0 / 60.0);
            events.extend(tick.outputs.into_iter().map(|event| event.output));
        }

        assert_eq!(
            movers.runtime_table.entries[&lift].centre,
            [0.0, 288.0, 0.0]
        );
        assert!(!movers.is_following_path(lift));
        assert!(events.contains(&"OnPathNodeReached"));
        assert!(events.contains(&"OnFullyOpen"));
        assert!(!events.contains(&"OnFullyClosed"));
    }

    #[test]
    fn follow_path_continues_through_chained_nodes() {
        let world = lift_world();
        let lift = world.brushes.handle(0);
        let mut movers = MoverSystem::new(&world);
        assert!(movers.start_follow_path(lift, &world, "Floor2"));

        let mut reached = Vec::new();
        for _ in 0..190 {
            let tick = movers.advance_mover(lift, &world, 1.0 / 60.0);
            for event in tick.outputs {
                if event.output == "OnPathNodeReached" {
                    reached.push(event.value.unwrap());
                }
            }
        }

        assert_eq!(reached, ["Floor2", "Floor3"]);
        assert!(movers.is_following_path(lift));
    }

    #[test]
    fn move_to_path_node_from_mid_journey_uses_current_runtime_position() {
        let world = lift_world();
        let lift = world.brushes.handle(0);
        let mut movers = MoverSystem::new(&world);
        assert!(movers.start_follow_path(lift, &world, "Floor3"));
        for _ in 0..20 {
            movers.advance_mover(lift, &world, 1.0 / 60.0);
        }
        let before = movers.runtime_table.entries[&lift].centre;
        assert!(before[1] > 32.0 && before[1] < 544.0);

        assert!(movers.move_to_path_node(lift, &world, "Floor1"));
        movers.advance_mover(lift, &world, 1.0 / 60.0);
        let after = movers.runtime_table.entries[&lift].centre;
        assert!(after[1] <= before[1] + 1e-9);
    }

    #[test]
    fn unknown_path_node_does_not_start_a_journey() {
        let world = lift_world();
        let lift = world.brushes.handle(0);
        let mut movers = MoverSystem::new(&world);
        assert!(!movers.move_to_path_node(lift, &world, "Floor9"));
        assert!(!movers.is_following_path(lift));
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

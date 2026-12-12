//! First-person Play on the live world, driven by the existing
//! `fio_physics::Player` and `SpatialGrid` (no second physics system).
//!
//! Python references:
//! * spawn — `engine/qt_game_view.py::toggle_play_mode`:
//!   `Player(x, z, radians(90 - angle) + pi)`, then `pos.y = start.y`;
//! * which start — `engine/player_starts.py::pick_start` (the primary,
//!   else the earliest-created);
//! * input — `engine/logic_player.py::update_primary`: mouse 0.002 rad/px
//!   applied per tick, pitch clamped to ±1.5, W/S → `move_dir.z`, A/D →
//!   `move_dir.x` (+1 is A), Space jump, C crouch, Shift sprint;
//! * void exit — `LogicPlayer.kill_height` / `_place_void_exit`: the lowest
//!   collision brush minus `KILL_MARGIN` (1024), respawn at the start;
//! * fixed tick — the logic thread steps at 60 Hz.

use std::collections::{BTreeMap, VecDeque};
use std::f64::consts::PI;

use crate::host::WorldIoHost;
use crate::index::EntityIndex;
use crate::input::{InputState, Keys, TickInput};
use crate::movers::{DoorBlocker, MoverSystem};
use crate::writes::{StopPolicy, WriteLog};
use fio_geometry::GeoCache;
use fio_json::Value;
use fio_logic::{register_all_input_handlers, IoHost, IoManager};
use fio_math::DVec3;
use fio_physics::{Ground, MoveInput, Player, Scene, SpatialGrid};
use fio_render::TransformTable;
use fio_world::{Handle, Mode, ObjectRef, World};

pub const TICK_HZ: f64 = 60.0;
pub const TICK_DT: f64 = 1.0 / TICK_HZ;
/// At most this many ticks per frame; a longer stall drops time instead of
/// spiralling (the simulation slows rather than freezing the window).
pub const MAX_TICKS_PER_FRAME: u32 = 8;
/// `engine/logic_player.py::update_primary`.
pub const MOUSE_SENSITIVITY: f64 = 0.002;
pub const PITCH_LIMIT: f64 = 1.5;
/// `LogicPlayer.KILL_MARGIN`.
pub const KILL_MARGIN: f64 = 1024.0;

/// Fields installed by Python `logic_groups._follower_values`.
const GROUP_FOLLOWER_FIELDS: [&str; 9] = [
    "is_mover",
    "start_on",
    "move_once",
    "path_target",
    "distance",
    "speed",
    "rotate",
    "rot_axis",
    "group_follower",
];

/// One entity carried by a brush group's mover or door. Position is the only
/// part of the entity transform carried; its authored facing remains its own.
#[derive(Clone, Copy, Debug)]
struct GroupEntityMember {
    handle: Handle,
    offset: [f64; 3],
}

/// Entities are grouped by leader so a stationary leader costs one pose
/// comparison, not one comparison per entity, each tick.
#[derive(Clone, Debug)]
struct GroupEntityGroup {
    leader: Handle,
    leader_home: [f64; 3],
    members: Vec<GroupEntityMember>,
    seen: Option<([f64; 3], f64)>,
}

/// Python oracle: engine.logic_groups::carried_entities. Called after brush
/// followers are attached, so group_follower rows cannot become leaders.
fn collect_group_entities(world: &World) -> Vec<GroupEntityGroup> {
    let mut brushes_by_group: BTreeMap<String, (Option<Handle>, Option<Handle>)> = BTreeMap::new();
    for row in 0..world.brushes.len() {
        let record = &world.brushes.records[row];
        if record.get("group_follower").is_some_and(Value::truthy) {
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
        let entry = brushes_by_group.entry(group.to_string()).or_default();
        let handle = world.brushes.handle(row);
        if record.get("is_mover").is_some_and(Value::truthy) && entry.0.is_none() {
            entry.0 = Some(handle);
        }
        if record.get("is_door").is_some_and(Value::truthy) && entry.1.is_none() {
            entry.1 = Some(handle);
        }
    }

    // Door precedence and first-in-authored-order selection mirror _leader_of.
    let leaders: BTreeMap<String, Handle> = brushes_by_group
        .into_iter()
        .filter_map(|(group, (mover, door))| door.or(mover).map(|leader| (group, leader)))
        .collect();

    let mut carried: Vec<GroupEntityGroup> = Vec::new();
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
        if props.get("parent_mover").is_some_and(Value::truthy) {
            continue;
        }
        if props.get("type").and_then(Value::as_str) == Some("light") {
            if let Some(target) = props.get("path_target") {
                let nonempty = target.truthy()
                    && target
                        .as_str()
                        .map(|value| !value.trim().is_empty())
                        .unwrap_or(true);
                if nonempty {
                    continue;
                }
            }
        }
        let Some(&leader) = leaders.get(group) else {
            continue;
        };
        let Some(leader_record) = world.brushes.record(leader) else {
            continue;
        };
        let bounds =
            fio_geometry::placement::authored_box(leader_record, &fio_geometry::brush::Solve);
        let leader_home = [bounds[0], bounds[1], bounds[2]];
        let pos = world.things.pos[row].to_array();
        let member = GroupEntityMember {
            handle: world.things.handle(row),
            offset: [
                pos[0] - leader_home[0],
                pos[1] - leader_home[1],
                pos[2] - leader_home[2],
            ],
        };
        if let Some(group_state) = carried.iter_mut().find(|state| state.leader == leader) {
            group_state.members.push(member);
        } else {
            carried.push(GroupEntityGroup {
                leader,
                leader_home,
                members: vec![member],
                seen: None,
            });
        }
    }
    carried
}

/// Temporarily mark brushes in a mover/door brush group as dynamic follower
/// rows. Python oracle: engine/logic_groups.py::attach.
fn attach_group_followers(world: &mut World, write_log: &mut WriteLog) {
    let mut groups: BTreeMap<String, Vec<(Handle, bool, bool, bool)>> = BTreeMap::new();
    for row in 0..world.brushes.len() {
        let record = &world.brushes.records[row];
        let Some(group) = record
            .get("brush_group")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|group| !group.is_empty())
        else {
            continue;
        };
        groups.entry(group.to_string()).or_default().push((
            world.brushes.handle(row),
            record.get("is_mover").is_some_and(Value::truthy),
            record.get("is_door").is_some_and(Value::truthy),
            record.get("group_follower").is_some_and(Value::truthy),
        ));
    }

    let mut followers = Vec::new();
    for members in groups.values() {
        // Python gives a door precedence when a group has both a door and a
        // mover; otherwise the first mover in brush order is the leader.
        let leader = members
            .iter()
            .find(|(_, _, door, follower)| *door && !*follower)
            .or_else(|| {
                members
                    .iter()
                    .find(|(_, mover, _, follower)| *mover && !*follower)
            })
            .map(|(handle, _, _, _)| *handle);
        let Some(leader) = leader else {
            continue;
        };
        for (handle, _, _, follower) in members {
            // Python attaches every non-leader member, including an extra
            // mover/door or a follower loaded from a saved game.
            if *handle != leader {
                followers.push((*handle, leader, *follower));
            }
        }
    }

    for (handle, leader, was_saved_follower) in followers {
        let Some(leader_record) = world.brushes.record(leader).cloned() else {
            continue;
        };
        // Match Python _follower_values: a follower is a passive mover row,
        // with the leader's rotation settings but no independent path/travel.
        let rotate = leader_record.get("is_mover").is_some_and(Value::truthy)
            && leader_record.get("rotate").is_some_and(Value::truthy);
        let rot_axis = match leader_record.get("rot_axis") {
            Some(value) if value.truthy() => value.clone(),
            _ => Value::vec3([0.0, 1.0, 0.0]),
        };

        if was_saved_follower {
            // A serialized group_follower is already runtime state. Python
            // stores an empty restore record for it, then removes all these
            // fields when Play stops.
            write_log.begin_without_original_fields(
                world,
                ObjectRef::Brush(handle),
                true,
                &GROUP_FOLLOWER_FIELDS,
            );
        } else {
            write_log.begin(world, ObjectRef::Brush(handle), true);
        }
        if let Some(record) = world.brush_record_mut(handle) {
            record.insert("is_mover".to_string(), Value::Bool(true));
            record.insert("start_on".to_string(), Value::Bool(false));
            record.insert("move_once".to_string(), Value::Bool(false));
            record.insert("path_target".to_string(), Value::Str(String::new()));
            record.insert("distance".to_string(), Value::Float(0.0));
            record.insert("speed".to_string(), Value::Float(0.0));
            record.insert("rotate".to_string(), Value::Bool(rotate));
            record.insert("rot_axis".to_string(), rot_axis);
            record.insert("group_follower".to_string(), Value::Bool(true));
        }
        let _ = write_log.flush_one(world, ObjectRef::Brush(handle));
    }
}

/// A PlayerStart as Play reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub pos: [f64; 3],
    /// Authored editor angle in degrees (0 = east).
    pub angle: f64,
    pub row: usize,
}

fn creation_key(row_pos: usize, props: &fio_json::Map) -> (u8, i64, usize) {
    match props.get("creation_index") {
        Some(Value::Int(i)) => (0, *i, row_pos),
        _ => (1, 0, row_pos),
    }
}

/// `pick_start(starts)` without a name: the earliest-created primary, else
/// the earliest-created start.
pub fn pick_start(world: &World) -> Option<Start> {
    let t = &world.things;
    let starts: Vec<usize> = (0..t.len())
        .filter(|&r| &*t.kind[r] == "playerstart")
        .collect();
    let primaries: Vec<usize> = starts
        .iter()
        .copied()
        .filter(|&r| matches!(t.props[r].get("primary"), Some(Value::Bool(true))))
        .collect();
    let pool = if primaries.is_empty() {
        &starts
    } else {
        &primaries
    };
    let (pos_in_list, row) = pool
        .iter()
        .map(|&r| (starts.iter().position(|&s| s == r).unwrap(), r))
        .min_by_key(|&(i, r)| creation_key(i, &t.props[r]))?;
    let _ = pos_in_list;
    let angle = t.props[row]
        .get("angle")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    Some(Start {
        pos: t.pos[row].to_array(),
        angle,
        row,
    })
}

/// The game angle for an authored PlayerStart angle.
pub fn game_angle(authored_deg: f64) -> f64 {
    (90.0 - authored_deg).to_radians() + PI
}

/// `Player(x, z, angle)` then `pos.y = start.y`.
pub fn spawn(start: &Start) -> Player {
    let mut p = Player::new(start.pos[0], start.pos[2], game_angle(start.angle), true);
    p.pos.y = start.pos[1] as f32;
    p.respawn_point = Some(start.pos);
    p
}

/// Held keys for one tick (`logic_player` key set).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub crouch: bool,
    pub sprint: bool,
}

impl Held {
    fn to_keys(self) -> Keys {
        let mut keys = Keys::NONE;
        for (held, key) in [
            (self.forward, Keys::W),
            (self.back, Keys::S),
            (self.left, Keys::A),
            (self.right, Keys::D),
            (self.jump, Keys::SPACE),
            (self.crouch, Keys::C),
            (self.sprint, Keys::SHIFT),
        ] {
            if held {
                keys = keys | key;
            }
        }
        keys
    }

    fn from_keys(keys: Keys) -> Self {
        Held {
            forward: keys.contains(Keys::W),
            back: keys.contains(Keys::S),
            left: keys.contains(Keys::A),
            right: keys.contains(Keys::D),
            jump: keys.contains(Keys::SPACE),
            crouch: keys.contains(Keys::C),
            sprint: keys.contains(Keys::SHIFT),
        }
    }

    /// `move_dir` and the flags, exactly as `update_primary` builds them.
    pub fn to_move(self) -> MoveInput {
        let mut m = MoveInput::default();
        if self.forward {
            m.z += 1.0;
        }
        if self.back {
            m.z -= 1.0;
        }
        if self.left {
            m.x += 1.0;
        }
        if self.right {
            m.x -= 1.0;
        }
        m.jump = self.jump;
        m.crouch = self.crouch;
        m.sprint = self.sprint;
        m
    }
}

/// A first-person camera: eye position and look direction (Y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub pos: [f64; 3],
    /// Game angle (radians; direction `(sin a, cos a)` on XZ).
    pub angle: f64,
    pub pitch: f64,
}

impl Eye {
    /// `get_view_matrix`'s direction: `(sin a·cos p, sin p, cos a·cos p)`.
    pub fn dir(&self) -> [f64; 3] {
        [
            self.angle.sin() * self.pitch.cos(),
            self.pitch.sin(),
            self.angle.cos() * self.pitch.cos(),
        ]
    }
}

/// One Play session over the authoritative world. The app owns presentation;
/// this type owns simulation state, per-tick input, the entity index and the
/// reversible log of runtime writes. It never clones the authored world.
pub struct PlaySession {
    pub player: Player,
    pub grid: SpatialGrid,
    solver: GeoCache,
    mover_runtime: MoverSystem,
    pub start: Start,
    pub kill_height: f64,
    /// Session-local entity references, I/O connections and LogicState data.
    index: EntityIndex,
    /// The dispatcher, timers and trigger state machine for this Play session.
    io: IoManager,
    /// Things in a brush group, carried by the group's mover/door.
    group_entities: Vec<GroupEntityGroup>,
    accumulator: f64,
    pub ticks: u64,
    input: InputState,
    /// One-shot inputs consumed by a tick and awaiting the gameplay systems.
    pending_actions: VecDeque<TickInput>,
    write_log: WriteLog,
    /// Eye before and after the latest tick, for render interpolation.
    prev_eye_pos: [f64; 3],
}

impl PlaySession {
    /// Enter Play: file the world's brushes into the grid, spawn at the
    /// start. `None` when the map has no PlayerStart.
    pub fn start(world: &mut World) -> Option<PlaySession> {
        // A World may have at most one active session. This also prevents a
        // second session from replacing the first session's runtime state.
        if world.mode != Mode::Edit {
            return None;
        }
        let start = pick_start(world)?;
        let solver = GeoCache::new();
        let mut write_log = WriteLog::default();
        attach_group_followers(world, &mut write_log);
        let group_entities = collect_group_entities(world);
        let mut mover_runtime = MoverSystem::new(world);
        let mut grid = SpatialGrid::new();
        grid.populate(world, &mover_runtime.runtime_table, &solver);
        let kill_height = kill_height(&grid, start.pos[1]);
        let mut player = spawn(&start);
        player.kill_height = kill_height;
        let mut index = EntityIndex::default();
        index.rebuild(world);
        index.init_logic_states(world, false);
        index.reset_connections();

        // The logic runtime is session-owned just like the player and input
        // latch. Its host borrows the one live World; there is no app-owned
        // gameplay manager and no cloned game-world representation.
        let mut io = IoManager::new();
        register_all_input_handlers(&mut io);
        let timer_things = index.timer_things.clone();
        let trigger_brushes = index.brush_list(world);
        io.triggers.rebuild_trigger_index(trigger_brushes);
        {
            let mut host = WorldIoHost::new(
                world,
                &mut index,
                &mut write_log,
                &mut player,
                &mut mover_runtime,
            );
            io.reset_trigger_state(&mut host);
            io.init_logic_timers(&mut host, &timer_things);
            host.finish();
        }

        let mut s = PlaySession {
            player,
            grid,
            solver,
            mover_runtime,
            start,
            kill_height,
            index,
            io,
            group_entities,
            accumulator: 0.0,
            ticks: 0,
            input: InputState::default(),
            pending_actions: VecDeque::new(),
            write_log,
            prev_eye_pos: [0.0; 3],
        };
        s.prev_eye_pos = s.eye_now().pos;
        world.mode = Mode::Play;
        Some(s)
    }

    /// Leave Play and restore runtime-authored fields written through the
    /// session's write log. Editor changes made after a runtime write survive.
    pub fn stop(self, world: &mut World) {
        self.stop_with_policy(world, StopPolicy::RestoreAuthored);
    }

    /// Leave Play using the same choices as Fio's two Python Stop policies.
    pub fn stop_with_policy(mut self, world: &mut World, policy: StopPolicy) {
        self.input.clear();
        self.pending_actions.clear();
        self.io.reset();
        // Commit any in-place mutation whose caller has opened a write-log
        // transaction but has not explicitly flushed it yet.
        self.write_log.flush(world);
        self.write_log.restore(world, policy);
        world.mode = Mode::Edit;
    }

    /// Publish this session's mover and door transforms into the current render frame.
    /// The caller owns the frame table and rebuilds it when the world's brush rows change.
    pub fn publish_render_table(&self, world: &World, table: &mut TransformTable) -> usize {
        self.mover_runtime.publish_render_table(world, table)
    }

    /// The write log used by systems before mutating authored world records.
    pub fn write_log_mut(&mut self) -> &mut WriteLog {
        &mut self.write_log
    }

    /// The session's entity index (name/id lookups, connections, LogicState).
    pub fn entity_index(&self) -> &EntityIndex {
        &self.index
    }

    /// Mutable session index for the gameplay systems that dispatch I/O.
    pub fn entity_index_mut(&mut self) -> &mut EntityIndex {
        &mut self.index
    }

    /// Queue device motion; all deltas are consumed together by the next tick.
    pub fn add_mouse(&mut self, dx: f64, dy: f64) {
        self.input.add_mouse_delta(dx, dy);
    }

    pub fn queue_use_key(&mut self) {
        self.input.queue_use_key();
    }

    pub fn queue_shot(&mut self) {
        self.input.queue_shot();
    }

    pub fn queue_weapon_slot(&mut self, slot: u8) {
        self.input.queue_weapon_slot(slot);
    }

    /// One-shot inputs consumed during the most recent advances. These are
    /// retained for the next simulation systems (I/O, interaction, combat).
    pub fn drain_actions(&mut self) -> Vec<TickInput> {
        self.pending_actions.drain(..).collect()
    }

    /// Advance moving brushes in authored order. Each endpoint output is
    /// dispatched synchronously before the next row, matching Python's
    /// mover-table loop and its sequence points.
    // Preserve row order: outputs from one moving brush can affect later rows.
    fn advance_movers_and_doors(&mut self, world: &mut World) {
        let movers = self.mover_runtime.movers.clone();
        for handle in movers {
            let before = self.mover_runtime.position_of(handle, world);
            let tick = self.mover_runtime.advance_mover(handle, world, TICK_DT);
            let after = self.mover_runtime.position_of(handle, world);
            if tick.carry_before_outputs {
                if let (Some(before), Some(after)) = (before, after) {
                    self.carry_grounded_player(handle, before, after);
                }
            }
            if tick.stop_before_outputs {
                self.set_mover_start_off(world, handle);
            }
            for event in tick.outputs {
                self.dispatch_world_output(
                    world,
                    event.source,
                    event.output,
                    event.value.as_deref(),
                );
            }
            if tick.stop_after_outputs {
                self.set_mover_start_off(world, handle);
            }
            if !tick.carry_before_outputs {
                if let (Some(before), Some(after)) = (before, after) {
                    self.carry_grounded_player(handle, before, after);
                }
            }
        }

        let door_players = if self.player.physics_enabled {
            vec![DoorBlocker {
                pos: [
                    self.player.pos.x as f64,
                    self.player.pos.y as f64,
                    self.player.pos.z as f64,
                ],
                half: [
                    self.player.half.x as f64,
                    self.player.half.y as f64,
                    self.player.half.z as f64,
                ],
                ground: match self.player.ground_object {
                    Some(Ground::Brush(handle)) => Some(handle),
                    _ => None,
                },
            }]
        } else {
            Vec::new()
        };
        let give_way_outputs = self.mover_runtime.give_way(world, &door_players, TICK_DT);
        for event in give_way_outputs {
            self.dispatch_world_output(world, event.source, event.output, event.value.as_deref());
        }

        let doors = self.mover_runtime.doors.clone();
        for handle in doors {
            let before = self.mover_runtime.position_of(handle, world);
            let output = self.mover_runtime.advance_door(handle, world, TICK_DT);
            let after = self.mover_runtime.position_of(handle, world);
            if let Some(output) = output {
                self.dispatch_world_output(world, ObjectRef::Brush(handle), output, None);
            }
            if let (Some(before), Some(after)) = (before, after) {
                self.carry_grounded_player(handle, before, after);
            }
        }

        // Followers are derived from their leader's current centre and spin
        // before the grid sync and player step later in this same tick.
        self.mover_runtime.update_group_followers(world);
        self.update_group_entities(world);
    }

    /// Python LogicGroups.update: carry grouped entity positions after all
    /// mover and door poses have advanced. Facing/properties are untouched.
    fn update_group_entities(&mut self, world: &mut World) {
        for group in &mut self.group_entities {
            let pose = self
                .mover_runtime
                .runtime_table
                .entries
                .get(&group.leader)
                .copied();
            let (centre, axis, angle) = match pose {
                Some(pose) => (pose.centre, pose.axis, pose.angle),
                None => (group.leader_home, [0.0, 1.0, 0.0], 0.0),
            };
            let key = (centre, angle);
            if group.seen == Some(key) {
                continue;
            }
            group.seen = Some(key);

            let turn = fio_geometry::placement::rotation_matrix(axis, angle);
            for member in &group.members {
                let offset = if let Some(matrix) = turn {
                    [
                        matrix[0][0] * member.offset[0]
                            + matrix[0][1] * member.offset[1]
                            + matrix[0][2] * member.offset[2],
                        matrix[1][0] * member.offset[0]
                            + matrix[1][1] * member.offset[1]
                            + matrix[1][2] * member.offset[2],
                        matrix[2][0] * member.offset[0]
                            + matrix[2][1] * member.offset[1]
                            + matrix[2][2] * member.offset[2],
                    ]
                } else {
                    member.offset
                };
                let position = [
                    centre[0] + offset[0],
                    centre[1] + offset[1],
                    centre[2] + offset[2],
                ];
                self.write_log.set_thing_pos(
                    world,
                    member.handle,
                    DVec3::from_array(position),
                    true,
                );
            }
        }
    }

    /// Translation-only platform carrying, matching mover_table._carry.
    fn carry_grounded_player(&mut self, handle: Handle, before: [f64; 3], after: [f64; 3]) {
        if !matches!(self.player.ground_object, Some(Ground::Brush(ground)) if ground == handle) {
            return;
        }
        self.player.pos.x += (after[0] - before[0]) as f32;
        self.player.pos.y += (after[1] - before[1]) as f32;
        self.player.pos.z += (after[2] - before[2]) as f32;
    }

    fn dispatch_world_output(
        &mut self,
        world: &mut World,
        source_object: ObjectRef,
        output: &str,
        value: Option<&str>,
    ) {
        let Some(source) = self.index.lookup(source_object) else {
            return;
        };
        let mut host = WorldIoHost::new(
            world,
            &mut self.index,
            &mut self.write_log,
            &mut self.player,
            &mut self.mover_runtime,
        );
        self.io.fire_output(&mut host, source, output, value, None);
        host.finish();
    }

    fn set_mover_start_off(&mut self, world: &mut World, handle: Handle) {
        self.mover_runtime.stop_path(handle);
        let Some(entity) = self.index.lookup(ObjectRef::Brush(handle)) else {
            return;
        };
        let mut host = WorldIoHost::new(
            world,
            &mut self.index,
            &mut self.write_log,
            &mut self.player,
            &mut self.mover_runtime,
        );
        if let Some(props) = host.props_mut(entity) {
            props.insert("start_on", Value::Bool(false));
        }
        host.finish();
    }

    /// One fixed gameplay tick. The order mirrors the core of Python's
    /// LogicThread: delayed I/O and timers first, player movement/physics,
    /// then trigger occupancy and use-edge delivery.
    fn tick_pending_input(&mut self, world: &mut World) {
        self.advance_movers_and_doors(world);
        let input = self.input.consume_tick();
        if input.use_key || input.shoot || !input.weapon_slots.is_empty() {
            self.pending_actions.push_back(input.clone());
        }
        let held = Held::from_keys(input.keys);
        {
            let p = &mut self.player;
            p.angle -= input.mouse.0 * MOUSE_SENSITIVITY;
            p.pitch =
                (p.pitch - input.mouse.1 * MOUSE_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
            p.kill_height = self.kill_height;
            p.respawn_point = Some(self.start.pos);
            self.prev_eye_pos = self.eye_now().pos;
        }

        // Python's _tick_play_mode: deliver queued/delayed outputs, then
        // advance LogicTimers and light fades before the player step.
        let timer_things = self.index.timer_things.clone();
        let pre_physics_dirty = {
            let mut host = WorldIoHost::new(
                world,
                &mut self.index,
                &mut self.write_log,
                &mut self.player,
                &mut self.mover_runtime,
            );
            self.io.update(&mut host, TICK_DT);
            self.io
                .update_logic_timers(&mut host, &timer_things, TICK_DT);
            self.io.update_light_fades(&mut host, TICK_DT);
            host.finish()
        };
        let _ = pre_physics_dirty;
        // Runtime transform generations are independent of authored-world
        // writes, so sync even when the I/O host did not mark collision dirty.
        self.grid
            .sync(world, &self.mover_runtime.runtime_table, &self.solver);

        let scene = Scene {
            world,
            grid: Some(&self.grid),
            movers: &self.mover_runtime.movers,
            doors: &self.mover_runtime.doors,
            runtime: &self.mover_runtime.runtime_table,
            terrain: None,
            solver: &self.solver,
            gravity: None,
            zero_g: false,
        };
        self.player.update(TICK_DT, held.to_move(), &scene);

        // Trigger polling follows movement so contacts use the post-physics
        // player position. The use edge is consumed exactly once by this tick.
        let trigger_dirty = {
            let mut host = WorldIoHost::new(
                world,
                &mut self.index,
                &mut self.write_log,
                &mut self.player,
                &mut self.mover_runtime,
            );
            self.io.handle_triggers(&mut host, input.use_key, TICK_DT);
            host.finish()
        };
        if trigger_dirty {
            self.grid
                .sync(world, &self.mover_runtime.runtime_table, &self.solver);
        }
        self.ticks += 1;
    }

    /// One fixed tick with an explicit held-key state.
    pub fn tick(&mut self, world: &mut World, held: Held) {
        self.input.set_keys(held.to_keys());
        self.tick_pending_input(world);
    }

    /// Advance by `elapsed` real seconds at a fixed 60 Hz; returns the
    /// number of ticks run. Frame rate never changes the trajectory: the
    /// same total time gives the same ticks. One-shot inputs are consumed by
    /// the first tick that runs, never replayed by catch-up ticks.
    pub fn advance(&mut self, world: &mut World, elapsed: f64, held: Held) -> u32 {
        self.input.set_keys(held.to_keys());
        self.accumulator += elapsed.max(0.0);
        let mut n = 0;
        while self.accumulator >= TICK_DT {
            if n == MAX_TICKS_PER_FRAME {
                self.accumulator = 0.0;
                break;
            }
            self.accumulator -= TICK_DT;
            self.tick_pending_input(world);
            n += 1;
        }
        n
    }

    /// The eye exactly at the latest tick.
    pub fn eye_now(&self) -> Eye {
        let p = &self.player;
        let pos = [
            p.pos.x as f64,
            p.pos.y as f64 + p.view_height(),
            p.pos.z as f64,
        ];
        Eye {
            pos,
            angle: p.angle,
            pitch: p.pitch,
        }
    }

    /// The eye to render: position interpolated between the last two ticks
    /// by the unspent fraction of a tick, look including mouse motion not
    /// yet consumed (the next tick applies exactly this), so looking is
    /// immediate at any frame rate while movement stays on the fixed tick.
    pub fn render_eye(&self) -> Eye {
        let now = self.eye_now();
        let t = (self.accumulator / TICK_DT).clamp(0.0, 1.0);
        let mut pos = [0.0; 3];
        for k in 0..3 {
            pos[k] = self.prev_eye_pos[k] + (now.pos[k] - self.prev_eye_pos[k]) * t;
        }
        let pending_mouse = self.input.pending_mouse_delta();
        let angle = now.angle - pending_mouse.0 * MOUSE_SENSITIVITY;
        let pitch =
            (now.pitch - pending_mouse.1 * MOUSE_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        Eye { pos, angle, pitch }
    }

    /// Feet height (bottom of the hull).
    pub fn feet(&self) -> f64 {
        self.player.pos.y as f64 - self.player.half.y as f64
    }

    /// How deep the hull is inside any box it collides with as a box (0
    /// when clear).
    pub fn penetration(&self) -> f64 {
        let p = &self.player;
        let (lo, hi) = (p.pos - p.half, p.pos + p.half);
        let mut worst = 0.0f64;
        for r in self.grid.get_potential_colliders(lo, hi) {
            let c = self.grid.collider(r);
            if !c.blocks_player || c.shape.is_some() {
                continue;
            }
            let b = c.aabb;
            let d = [
                hi.x as f64 - b[0],
                b[3] - lo.x as f64,
                hi.y as f64 - b[1],
                b[4] - lo.y as f64,
                hi.z as f64 - b[2],
                b[5] - lo.z as f64,
            ];
            worst = worst.max(d.iter().copied().fold(f64::INFINITY, f64::min));
        }
        worst
    }
}

/// `LogicPlayer.kill_height`: the lowest point of the collision brushes and
/// the start, minus `KILL_MARGIN`.
pub fn kill_height(grid: &SpatialGrid, start_y: f64) -> f64 {
    let low = (0..grid.len() as u32)
        .map(|r| grid.row_bounds(r)[1])
        .filter(|v| v.is_finite())
        .fold(start_y, f64::min);
    low - KILL_MARGIN
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_world::ObjectRef;

    #[test]
    fn every_grouped_elevator_brush_follows_the_leader_and_restores_on_stop() {
        // Python oracle: engine.logic_groups::attach/_follower_values and
        // LogicGroups.follow. Exercise every ordinary brush in Elevator_Test's
        // LiftCar group, not just one representative wall.
        let doc = fio_json::parse(include_str!("../../../../maps/Elevator_Test.json")).unwrap();
        let mut world = World::from_level(&doc).unwrap();

        let find_brush = |world: &World, name: &str| {
            (0..world.brushes.len())
                .find(|&row| {
                    world.brushes.records[row]
                        .get("name")
                        .and_then(Value::as_str)
                        == Some(name)
                })
                .map(|row| world.brushes.handle(row))
                .unwrap_or_else(|| panic!("missing brush {name}"))
        };
        let lift = find_brush(&world, "Lift");
        let authored_lift = fio_geometry::placement::authored_box(
            world.brushes.record(lift).unwrap(),
            &fio_geometry::brush::Solve,
        );
        let followers: Vec<_> = (0..world.brushes.len())
            .filter(|&row| {
                let record = &world.brushes.records[row];
                record.get("brush_group").and_then(Value::as_str) == Some("LiftCar")
                    && !record.get("is_mover").is_some_and(Value::truthy)
                    && !record.get("is_door").is_some_and(Value::truthy)
            })
            .map(|row| {
                let handle = world.brushes.handle(row);
                let record = world.brushes.record(handle).unwrap();
                let bounds =
                    fio_geometry::placement::authored_box(record, &fio_geometry::brush::Solve);
                (handle, [bounds[0], bounds[1], bounds[2]], record.clone())
            })
            .collect();
        assert_eq!(
            followers.len(),
            7,
            "the shipped LiftCar group has seven followers"
        );

        let mut session = PlaySession::start(&mut world).expect("elevator map has a PlayerStart");
        for (handle, _, _) in &followers {
            let record = world.brushes.record(*handle).unwrap();
            assert!(record.get("is_mover").is_some_and(Value::truthy));
            assert!(record.get("group_follower").is_some_and(Value::truthy));
            assert_eq!(record.get("start_on"), Some(&Value::Bool(false)));
            assert_eq!(record.get("move_once"), Some(&Value::Bool(false)));
            assert_eq!(record.get("path_target"), Some(&Value::Str(String::new())));
            assert_eq!(record.get("distance"), Some(&Value::Float(0.0)));
            assert_eq!(record.get("speed"), Some(&Value::Float(0.0)));
            assert_eq!(record.get("rotate"), Some(&Value::Bool(false)));
            assert_eq!(
                record.get("rot_axis").and_then(Value::as_vec3),
                Some([0.0, 1.0, 0.0])
            );
        }

        let mut table = TransformTable::from_world(&world);
        let moved_lift = [authored_lift[0], authored_lift[1] + 256.0, authored_lift[2]];

        // Pure translation: all seven pieces retain their authored offsets.
        session
            .mover_runtime
            .runtime_table
            .set(lift, fio_geometry::placement::Runtime::moved(moved_lift));
        session.mover_runtime.update_group_followers(&world);
        session.publish_render_table(&world, &mut table);
        for (handle, home, _) in &followers {
            let slot = table.slot_of(*handle).unwrap();
            let expected = [home[0], home[1] + 256.0, home[2]];
            assert_eq!(
                &table.bounds[slot * 6..slot * 6 + 3],
                &expected,
                "translation mismatch for {:?}",
                world.brushes.record(*handle).unwrap().get("name")
            );
            assert_eq!(&table.rot[slot * 4..slot * 4 + 4], &[0.0; 4]);
        }

        // A 90-degree +Y spin orbits every follower around the leader centre
        // and gives each follower the leader's own spin (Python LogicGroups.follow).
        let axis = [0.0, 1.0, 0.0];
        let angle = 90.0;
        let turn = fio_geometry::placement::rotation_matrix(axis, angle).unwrap();
        session.mover_runtime.runtime_table.set(
            lift,
            fio_geometry::placement::Runtime::spun(moved_lift, axis, angle),
        );
        session.mover_runtime.update_group_followers(&world);
        session.publish_render_table(&world, &mut table);
        for (handle, home, _) in &followers {
            let slot = table.slot_of(*handle).unwrap();
            let offset = [
                home[0] - authored_lift[0],
                home[1] - authored_lift[1],
                home[2] - authored_lift[2],
            ];
            let expected = [
                moved_lift[0]
                    + turn[0][0] * offset[0]
                    + turn[0][1] * offset[1]
                    + turn[0][2] * offset[2],
                moved_lift[1]
                    + turn[1][0] * offset[0]
                    + turn[1][1] * offset[1]
                    + turn[1][2] * offset[2],
                moved_lift[2]
                    + turn[2][0] * offset[0]
                    + turn[2][1] * offset[1]
                    + turn[2][2] * offset[2],
            ];
            for axis in 0..3 {
                assert!(
                    (table.bounds[slot * 6 + axis] - expected[axis]).abs() < 1.0e-9,
                    "axis {axis} for {:?}: expected {:?}, got {:?}",
                    world.brushes.record(*handle).unwrap().get("name"),
                    expected,
                    &table.bounds[slot * 6..slot * 6 + 3]
                );
            }
            assert_eq!(&table.rot[slot * 4..slot * 4 + 4], &[0.0, 1.0, 0.0, 90.0]);
        }

        // Authored records are untouched throughout the runtime placement.
        for (handle, _, original) in &followers {
            assert_eq!(
                world.brushes.record(*handle).unwrap().get("pos"),
                original.get("pos"),
                "Play changed authored pos for {:?}",
                original.get("name")
            );
        }
        session.stop(&mut world);
        for (handle, _, original) in &followers {
            assert_eq!(
                world.brushes.record(*handle),
                Some(original),
                "Stop did not restore the complete authored record for {:?}",
                original.get("name")
            );
        }
        assert_eq!(world.mode, Mode::Edit);
    }

    fn thing_handle(world: &World, name: &str) -> Handle {
        (0..world.things.len())
            .find(|&row| world.things.props[row].get("name").and_then(Value::as_str) == Some(name))
            .map(|row| world.things.handle(row))
            .unwrap_or_else(|| panic!("missing thing {name}"))
    }

    fn thing_position(world: &World, handle: Handle) -> [f64; 3] {
        world.things.pos[world.things.row(handle).unwrap()].to_array()
    }

    fn assert_position(actual: [f64; 3], expected: [f64; 3], context: &str) {
        for axis in 0..3 {
            assert!(
                (actual[axis] - expected[axis]).abs() < 1.0e-6,
                "{context}: axis {axis}: expected {expected:?}, got {actual:?}"
            );
        }
    }

    #[test]
    fn grouped_lights_and_props_follow_a_lift_and_restore_on_stop() {
        // Python oracle: carried_entities + LogicGroups.update + detach.
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[
                {"id":"lift","name":"Lift","pos":[0,100,0],"size":[128,16,128],
                 "is_mover":true,"start_on":true,"direction":[0,1,0],
                 "distance":200,"speed":100,"brush_group":"LiftCar"}
            ],"things":[
                {"type":"playerstart","pos":[0,48,600],
                 "properties":{"type":"player_start","name":"Start","primary":true,"angle":0}},
                {"type":"light","pos":[40,150,0],
                 "properties":{"type":"light","name":"Lamp","brush_group":"LiftCar",
                               "rotation":[0,90,0]}},
                {"type":"prop","pos":[-30,125,20],
                 "properties":{"type":"prop","name":"Scenery","brush_group":"LiftCar",
                               "rotation":[10,20,30]}},
                {"type":"light","pos":[0,150,30],
                 "properties":{"type":"light","name":"Parented","brush_group":"LiftCar",
                               "parent_mover":"Lift"}},
                {"type":"light","pos":[0,150,50],
                 "properties":{"type":"light","name":"PathLamp","brush_group":"LiftCar",
                               "path_target":"Path_A"}},
                {"type":"light","pos":[0,150,70],
                 "properties":{"type":"light","name":"OtherGroup","brush_group":"elsewhere"}}
            ]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let lift = world.brushes.handle(0);
        let lamp = thing_handle(&world, "Lamp");
        let scenery = thing_handle(&world, "Scenery");
        let parented = thing_handle(&world, "Parented");
        let path_lamp = thing_handle(&world, "PathLamp");
        let other = thing_handle(&world, "OtherGroup");
        let lamp_home = thing_position(&world, lamp);
        let scenery_home = thing_position(&world, scenery);
        let parented_home = thing_position(&world, parented);
        let path_home = thing_position(&world, path_lamp);
        let other_home = thing_position(&world, other);
        let lamp_facing = world.things.props[world.things.row(lamp).unwrap()]
            .get("rotation")
            .cloned();
        let scenery_facing = world.things.props[world.things.row(scenery).unwrap()]
            .get("rotation")
            .cloned();

        let mut session = PlaySession::start(&mut world).unwrap();
        assert_eq!(session.group_entities.len(), 1);
        assert_eq!(session.group_entities[0].leader, lift);
        assert_eq!(session.group_entities[0].members.len(), 2);

        for _ in 0..20 {
            session.tick(&mut world, Held::default());
        }
        let leader_now = session.mover_runtime.position_of(lift, &world).unwrap();
        assert!(leader_now[1] > 101.0, "the lift should have risen");
        assert_position(
            thing_position(&world, lamp),
            [leader_now[0] + 40.0, leader_now[1] + 50.0, leader_now[2]],
            "grouped light did not follow its lift",
        );
        assert_position(
            thing_position(&world, scenery),
            [
                leader_now[0] - 30.0,
                leader_now[1] + 25.0,
                leader_now[2] + 20.0,
            ],
            "grouped scenery Prop did not follow its lift",
        );
        assert_eq!(
            world.things.props[world.things.row(lamp).unwrap()].get("rotation"),
            lamp_facing.as_ref(),
            "the grouped light's facing must not be changed"
        );
        assert_eq!(
            world.things.props[world.things.row(scenery).unwrap()].get("rotation"),
            scenery_facing.as_ref(),
            "the grouped Prop's facing must not be changed"
        );

        // Python's carried_entities exclusions: parent_mover owns its child,
        // and a path-driven light owns its own path animation.
        assert_position(
            thing_position(&world, parented),
            parented_home,
            "parented entity moved",
        );
        assert_position(
            thing_position(&world, path_lamp),
            path_home,
            "path light moved",
        );
        assert_position(
            thing_position(&world, other),
            other_home,
            "unrelated group moved",
        );

        session.stop(&mut world);
        assert_position(
            thing_position(&world, lamp),
            lamp_home,
            "light was not restored on Stop",
        );
        assert_position(
            thing_position(&world, scenery),
            scenery_home,
            "Prop was not restored on Stop",
        );
        assert_position(
            thing_position(&world, parented),
            parented_home,
            "parented entity changed",
        );
        assert_position(
            thing_position(&world, path_lamp),
            path_home,
            "path light changed",
        );
        assert_position(
            thing_position(&world, other),
            other_home,
            "unrelated entity changed",
        );
    }

    #[test]
    fn grouped_entity_orbits_a_door_leader_without_changing_its_facing() {
        // The first brush is a mover, but Python _leader_of chooses the door.
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[
                {"id":"mover","name":"Mover","pos":[0,100,0],"size":[64,16,64],
                 "is_mover":true,"start_on":true,"speed":100,"distance":200,
                 "brush_group":"DoorAssembly"},
                {"id":"door","name":"Door","pos":[100,100,0],"size":[128,128,16],
                 "is_door":true,"door_direction":"up","door_distance":120,
                 "door_speed":200,"brush_group":"DoorAssembly"}
            ],"things":[
                {"type":"playerstart","pos":[0,48,600],
                 "properties":{"type":"player_start","name":"Start","primary":true,"angle":0}},
                {"type":"light","pos":[140,130,20],
                 "properties":{"type":"light","name":"DoorLamp","brush_group":"DoorAssembly",
                               "rotation":[12,34,56]}}
            ]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let mover = world.brushes.handle(0);
        let door = world.brushes.handle(1);
        let lamp = thing_handle(&world, "DoorLamp");
        let authored = thing_position(&world, lamp);
        let facing = world.things.props[world.things.row(lamp).unwrap()]
            .get("rotation")
            .cloned();
        let mut session = PlaySession::start(&mut world).unwrap();
        assert_eq!(session.group_entities.len(), 1);
        assert_eq!(session.group_entities[0].leader, door);
        assert!(world
            .brushes
            .record(mover)
            .unwrap()
            .get("group_follower")
            .is_some_and(Value::truthy));

        let centre = [110.0, 140.0, 30.0];
        let axis = [0.0, 1.0, 0.0];
        let angle = 90.0;
        session.mover_runtime.runtime_table.set(
            door,
            fio_geometry::placement::Runtime::spun(centre, axis, angle),
        );
        session.update_group_entities(&mut world);
        let matrix = fio_geometry::placement::rotation_matrix(axis, angle).unwrap();
        let offset = [40.0, 30.0, 20.0];
        let expected = [
            centre[0]
                + matrix[0][0] * offset[0]
                + matrix[0][1] * offset[1]
                + matrix[0][2] * offset[2],
            centre[1]
                + matrix[1][0] * offset[0]
                + matrix[1][1] * offset[1]
                + matrix[1][2] * offset[2],
            centre[2]
                + matrix[2][0] * offset[0]
                + matrix[2][1] * offset[1]
                + matrix[2][2] * offset[2],
        ];
        assert_position(
            thing_position(&world, lamp),
            expected,
            "entity did not orbit the door centre",
        );
        assert_eq!(
            world.things.props[world.things.row(lamp).unwrap()].get("rotation"),
            facing.as_ref(),
            "the entity's authored facing must remain unchanged"
        );
        session.stop(&mut world);
        assert_position(
            thing_position(&world, lamp),
            authored,
            "door entity was not restored",
        );
    }

    #[test]
    fn group_attachment_uses_python_door_precedence_and_rewrites_saved_followers() {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[
                {"id":"mover","name":"mover","pos":[0,100,0],"size":[64,16,64],
                 "is_mover":true,"start_on":true,"speed":120,"distance":256,"brush_group":"g"},
                {"id":"door","name":"door","pos":[100,100,0],"size":[64,128,8],
                 "is_door":true,"door_speed":120,"door_distance":64,"brush_group":"g"},
                {"id":"saved","name":"saved","pos":[200,100,0],"size":[32,32,32],
                 "is_mover":true,"group_follower":true,"start_on":true,
                 "speed":1,"distance":10,"brush_group":"g"},
                {"id":"static","name":"static","pos":[300,100,0],"size":[32,32,32],
                 "brush_group":"g"}
            ],"things":[
                {"type":"player_start","pos":[0,128,200],
                 "properties":{"name":"PlayerStart","primary":true,"angle":0}}
            ]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let handles: Vec<_> = (0..world.brushes.len())
            .map(|row| {
                let handle = world.brushes.handle(row);
                (handle, world.brushes.record(handle).unwrap().clone())
            })
            .collect();
        let mut session = PlaySession::start(&mut world).unwrap();

        // _leader_of picks a door before an earlier mover. That mover and a
        // previously-saved follower are both reattached as passive followers.
        for name in ["mover", "saved", "static"] {
            let handle = handles
                .iter()
                .find(|(handle, _)| {
                    world
                        .brushes
                        .record(*handle)
                        .unwrap()
                        .get("name")
                        .and_then(Value::as_str)
                        == Some(name)
                })
                .map(|(handle, _)| *handle)
                .unwrap();
            let record = world.brushes.record(handle).unwrap();
            assert!(record.get("is_mover").is_some_and(Value::truthy), "{name}");
            assert!(
                record.get("group_follower").is_some_and(Value::truthy),
                "{name}"
            );
            assert_eq!(record.get("start_on"), Some(&Value::Bool(false)), "{name}");
            assert_eq!(record.get("move_once"), Some(&Value::Bool(false)), "{name}");
            assert_eq!(
                record.get("path_target"),
                Some(&Value::Str(String::new())),
                "{name}"
            );
            assert_eq!(record.get("distance"), Some(&Value::Float(0.0)), "{name}");
            assert_eq!(record.get("speed"), Some(&Value::Float(0.0)), "{name}");
            assert_eq!(record.get("rotate"), Some(&Value::Bool(false)), "{name}");
            assert_eq!(
                record.get("rot_axis").and_then(Value::as_vec3),
                Some([0.0, 1.0, 0.0]),
                "{name}"
            );
        }

        let door = handles
            .iter()
            .find(|(handle, _)| {
                world
                    .brushes
                    .record(*handle)
                    .unwrap()
                    .get("name")
                    .and_then(Value::as_str)
                    == Some("door")
            })
            .map(|(handle, _)| *handle)
            .unwrap();
        let leader = world.brushes.record(door).unwrap();
        assert!(leader.get("is_door").is_some_and(Value::truthy));
        assert!(!leader.get("group_follower").is_some_and(Value::truthy));

        session.stop(&mut world);
        for (handle, original) in &handles {
            let name = original.get("name").and_then(Value::as_str).unwrap_or("");
            if name == "saved" {
                let mut expected = original.clone();
                for key in GROUP_FOLLOWER_FIELDS {
                    expected.remove(key);
                }
                assert_eq!(
                    world.brushes.record(*handle),
                    Some(&expected),
                    "Stop did not strip serialized runtime follower fields"
                );
            } else {
                assert_eq!(
                    world.brushes.record(*handle),
                    Some(original),
                    "Stop did not restore {:?}",
                    original.get("name")
                );
            }
        }
    }

    #[test]
    fn game_angle_matches_python() {
        // radians(90 - 0) + pi = 3pi/2 (faces -x).
        assert!((game_angle(0.0) - 1.5 * PI).abs() < 1e-12);
        assert!((game_angle(90.0) - PI).abs() < 1e-12);
    }

    #[test]
    fn held_keys_build_move_dir() {
        let m = Held {
            forward: true,
            left: true,
            ..Default::default()
        }
        .to_move();
        assert_eq!((m.x, m.z), (1.0, 1.0));
        let m = Held {
            back: true,
            right: true,
            sprint: true,
            ..Default::default()
        }
        .to_move();
        assert_eq!((m.x, m.z, m.sprint), (-1.0, -1.0, true));
        let m = Held {
            forward: true,
            back: true,
            ..Default::default()
        }
        .to_move();
        assert_eq!(m.z, 0.0);
    }

    fn test_world() -> World {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[],"things":[{"type":"playerstart","pos":[0,128,0],"properties":{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}},{"type":"prop","pos":[32,0,0],"properties":{"name":"Door","id":"door","door_locked":true}}]}"#,
        )
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    #[test]
    fn session_owns_entity_index_and_restores_runtime_writes_on_stop() {
        let mut world = test_world();
        let authored = world.to_level();
        let mut session = PlaySession::start(&mut world).unwrap();
        assert_eq!(world.mode, Mode::Play);
        assert_eq!(session.entity_index().player_starts.len(), 1);
        assert!(session.entity_index().find_by_name("Door").is_some());

        let door = world.things.handle(1);
        let object = ObjectRef::Thing(door);
        session.write_log_mut().begin(&world, object, false);
        world
            .thing_props_mut(door)
            .unwrap()
            .insert("door_locked", Value::Bool(false));
        assert_eq!(
            world.things.props[1].get("door_locked"),
            Some(&Value::Bool(false))
        );
        // Stop must flush the outstanding in-place write before restoring it.

        session.stop(&mut world);
        assert_eq!(world.mode, Mode::Edit);
        assert_eq!(world.to_level(), authored);
    }

    #[test]
    fn a_world_cannot_enter_two_play_sessions() {
        let mut world = test_world();
        let session = PlaySession::start(&mut world).unwrap();
        assert!(PlaySession::start(&mut world).is_none());
        session.stop(&mut world);
        assert_eq!(world.mode, Mode::Edit);
    }

    #[test]
    fn fixed_tick_trajectory_is_independent_of_frame_partition() {
        let mut world_a = test_world();
        let mut world_b = test_world();
        let mut a = PlaySession::start(&mut world_a).unwrap();
        let mut b = PlaySession::start(&mut world_b).unwrap();
        let held = Held {
            forward: true,
            left: true,
            ..Default::default()
        };

        for _ in 0..180 {
            a.advance(&mut world_a, TICK_DT * 2.0, held);
        }
        for _ in 0..360 {
            b.advance(&mut world_b, TICK_DT, held);
        }

        assert_eq!(a.ticks, 360);
        assert_eq!(b.ticks, 360);
        assert_eq!(a.player.pos, b.player.pos);
        assert_eq!(a.player.velocity, b.player.velocity);
        assert_eq!(a.player.angle, b.player.angle);
        assert_eq!(a.player.pitch, b.player.pitch);
        a.stop(&mut world_a);
        b.stop(&mut world_b);
    }

    #[test]
    fn catch_up_is_bounded_and_drops_excess_backlog() {
        let mut world = test_world();
        let mut session = PlaySession::start(&mut world).unwrap();
        assert_eq!(
            session.advance(
                &mut world,
                TICK_DT * (MAX_TICKS_PER_FRAME as f64 + 2.0),
                Held::default()
            ),
            MAX_TICKS_PER_FRAME
        );
        assert_eq!(session.ticks, MAX_TICKS_PER_FRAME as u64);
        assert_eq!(session.advance(&mut world, TICK_DT, Held::default()), 1);
        assert_eq!(session.ticks, MAX_TICKS_PER_FRAME as u64 + 1);
        session.stop(&mut world);
    }

    #[test]
    fn mouse_motion_and_action_edges_are_consumed_once() {
        let mut world = test_world();
        let mut session = PlaySession::start(&mut world).unwrap();
        let angle = session.player.angle;
        let pitch = session.player.pitch;
        session.add_mouse(10.0, -5.0);
        session.queue_use_key();
        session.queue_shot();
        session.queue_weapon_slot(2);
        session.tick(&mut world, Held::default());
        assert!((session.player.angle - (angle - 0.02)).abs() < 1e-12);
        assert!((session.player.pitch - (pitch + 0.01)).abs() < 1e-12);
        let actions = session.drain_actions();
        assert_eq!(actions.len(), 1);
        assert!(actions[0].use_key && actions[0].shoot);
        assert_eq!(actions[0].weapon_slots, [2]);

        session.tick(&mut world, Held::default());
        assert!((session.player.angle - (angle - 0.02)).abs() < 1e-12);
        assert!((session.player.pitch - (pitch + 0.01)).abs() < 1e-12);
        assert!(session.drain_actions().is_empty());
        session.stop(&mut world);
    }

    #[test]
    fn trigger_output_opens_runtime_door_without_mutating_authored_position() {
        // Python path: trigger poll -> OnStartTouch -> door.Open -> runtime
        // sliding-door motion. The brush's authored position remains intact.
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[
                {"pos":[0,64,0],"size":[128,128,128],"is_trigger":true,"trigger_type":"Multiple","trigger_poll_interval":0.25,"name":"TouchZone","io_connections":[{"output":"OnStartTouch","target":"Door","input":"Open","parameter":"","delay":0,"fire_once":false}]},
                {"pos":[300,64,0],"size":[64,128,64],"is_door":true,"name":"Door","id":"door","door_direction":"east","door_speed":128,"door_distance":128,"io_connections":[]}
            ],"things":[
                {"type":"playerstart","pos":[0,64,0],"properties":{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}}
            ]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let authored = world.to_level();
        let door = world.brushes.handle(1);
        let authored_pos = world.brushes.record(door).unwrap().get("pos").cloned();
        let mut session = PlaySession::start(&mut world).unwrap();

        for _ in 0..120 {
            session.tick(&mut world, Held::default());
        }

        let pose = session
            .mover_runtime
            .runtime_table
            .entries
            .get(&door)
            .unwrap();
        assert!((pose.centre[0] - 428.0).abs() < 1e-9, "{:?}", pose.centre);
        assert_eq!(
            world.brushes.record(door).unwrap().get("pos").cloned(),
            authored_pos
        );

        session.stop(&mut world);
        assert_eq!(world.mode, Mode::Edit);
        assert_eq!(world.to_level(), authored);
    }

    #[test]
    fn player_is_carried_by_the_translation_of_the_brush_they_stand_on() {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[
                {"pos":[0,0,0],"size":[128,16,128],"is_mover":true,"start_on":false,"name":"Lift","id":"lift"}
            ],"things":[
                {"type":"playerstart","pos":[0,128,0],"properties":{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}}
            ]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let mut session = PlaySession::start(&mut world).unwrap();
        let lift = world.brushes.handle(0);
        session.player.ground_object = Some(Ground::Brush(lift));
        let before = session.player.pos;

        session.carry_grounded_player(lift, [0.0, 0.0, 0.0], [10.0, 20.0, -30.0]);

        assert_eq!(session.player.pos.x, before.x + 10.0);
        assert_eq!(session.player.pos.y, before.y + 20.0);
        assert_eq!(session.player.pos.z, before.z - 30.0);
        session.stop(&mut world);
    }

    #[test]
    fn trigger_can_send_a_mover_to_a_path_node_and_stop_there() {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[
                {"pos":[0,64,0],"size":[128,128,128],"is_trigger":true,"trigger_type":"Multiple","trigger_poll_interval":0.25,"name":"CallLift","io_connections":[{"output":"OnStartTouch","target":"Lift","input":"MoveToPathNode","parameter":"Floor2","delay":0,"fire_once":false}]},
                {"pos":[0,32,0],"size":[128,16,128],"is_mover":true,"start_on":false,"speed":200,"distance":0,"name":"Lift","id":"lift","io_connections":[]}
            ],"things":[
                {"type":"playerstart","pos":[0,64,0],"properties":{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}},
                {"type":"path_node","pos":[0,288,0],"properties":{"name":"Floor2","next_node":"Floor3","wait_time":0.5,"speed":1.0}},
                {"type":"path_node","pos":[0,544,0],"properties":{"name":"Floor3","wait_time":0.0,"speed":1.0}}
            ]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let mut session = PlaySession::start(&mut world).unwrap();
        let lift = world.brushes.handle(1);

        for _ in 0..180 {
            session.tick(&mut world, Held::default());
        }

        let pose = session
            .mover_runtime
            .runtime_table
            .entries
            .get(&lift)
            .unwrap();
        assert_eq!(pose.centre, [0.0, 288.0, 0.0]);
        assert!(!session.mover_runtime.is_following_path(lift));
        assert_eq!(
            world.brushes.record(lift).unwrap().get("start_on"),
            Some(&Value::Bool(false))
        );
        session.stop(&mut world);
        assert_eq!(world.mode, Mode::Edit);
    }

    #[test]
    fn eye_dir_is_view_matrix_dir() {
        let e = Eye {
            pos: [0.0; 3],
            angle: 0.0,
            pitch: 0.0,
        };
        let d = e.dir();
        assert!((d[2] - 1.0).abs() < 1e-12 && d[0].abs() < 1e-12);
    }

    #[test]
    fn trigger_dispatches_a_delayed_output_into_logic_state_during_play() {
        // End-to-end: authored trigger bounds and connection -> trigger poll
        // -> delayed I/O queue -> native LogicState handler -> session store.
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[{"pos":[0,64,0],"size":[128,128,128],"is_trigger":true,"trigger_type":"Multiple","trigger_poll_interval":0.25,"name":"TouchZone","io_connections":[{"output":"OnStartTouch","target":"State","input":"SetValue","parameter":"count=1","delay":0.05,"fire_once":false}]}],"things":[{"type":"playerstart","pos":[0,64,0],"properties":{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}},{"type":"logicstate","pos":[0,0,0],"properties":{"type":"logic_state","name":"State","store_name":"play_test","initial_data":{"count":0}},"io_connections":[]}]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let mut session = PlaySession::start(&mut world).unwrap();

        for _ in 0..24 {
            session.tick(&mut world, Held::default());
        }

        assert_eq!(
            session
                .entity_index()
                .registry
                .get("play_test")
                .and_then(|values| values.get("count")),
            Some(&fio_logic::StateValue::Int(1))
        );
        session.stop(&mut world);
        assert_eq!(world.mode, Mode::Edit);
    }
}

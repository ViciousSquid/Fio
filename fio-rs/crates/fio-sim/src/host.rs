//! Concrete bridge between fio-logic and the authoritative fio-world tables.
//! The app presents state; it never owns or dispatches gameplay logic.

use fio_geometry::brush::{get_shape, Solve};
use fio_json::{Map, Value};
use fio_logic::connection::OutputConnection;
use fio_logic::groups::GroupScene;
use fio_logic::store::{LogicStateMut, StoreRegistry};
use fio_logic::{
    Contact, EntityKind, EntityRef, HostEvent, HostInput, IoHost, IoManager, PlayerView,
    TriggerEvent, TriggerHost,
};
use fio_math::Vec3;
use fio_physics::Player;
use fio_world::{ObjectRef, World};

use crate::index::EntityIndex;
use crate::movers::MoverSystem;
use crate::writes::WriteLog;

/// One tick's host view. It borrows the live world and session state; no
/// gameplay copy or second entity representation is constructed.
pub(crate) struct WorldIoHost<'a> {
    world: &'a mut World,
    index: &'a mut EntityIndex,
    write_log: &'a mut WriteLog,
    player: &'a mut Player,
    movers: &'a mut MoverSystem,
    pub collision_dirty: bool,
}

impl<'a> WorldIoHost<'a> {
    pub(crate) fn new(
        world: &'a mut World,
        index: &'a mut EntityIndex,
        write_log: &'a mut WriteLog,
        player: &'a mut Player,
        movers: &'a mut MoverSystem,
    ) -> Self {
        Self {
            world,
            index,
            write_log,
            player,
            movers,
            collision_dirty: false,
        }
    }

    /// Commit writes made by APIs that do not call touch themselves.
    /// Returns whether world records changed during this host scope.
    pub(crate) fn finish(&mut self) -> bool {
        let changed = self.write_log.flush(self.world);
        if !changed.is_empty() {
            self.index.rebuild(self.world);
            self.collision_dirty = true;
        }
        self.collision_dirty
    }

    fn record(&self, e: EntityRef) -> Option<&Map> {
        self.index.props(self.world, e)
    }

    fn object_pos(&self, e: EntityRef) -> Option<[f64; 3]> {
        match self.index.object(e)? {
            ObjectRef::Brush(h) => self.world.brushes.record(h)?.get("pos")?.as_vec3(),
            ObjectRef::Thing(h) => {
                let row = self.world.things.row(h)?;
                Some(self.world.things.pos[row].to_array())
            }
        }
    }

    fn bounds(&self, e: EntityRef) -> [f64; 6] {
        let Some(h) = self.index.brush_handle(e) else {
            return [0.0; 6];
        };
        let Some(record) = self.world.brushes.record(h) else {
            return [0.0; 6];
        };
        if let Some(shape) = get_shape(record, &Solve) {
            return shape.shape_bounds();
        }
        match (
            record.get("pos").and_then(Value::as_vec3),
            record.get("size").and_then(Value::as_vec3),
        ) {
            (Some(p), Some(s)) => [
                p[0] - s[0].abs() * 0.5,
                p[1] - s[1].abs() * 0.5,
                p[2] - s[2].abs() * 0.5,
                p[0] + s[0].abs() * 0.5,
                p[1] + s[1].abs() * 0.5,
                p[2] + s[2].abs() * 0.5,
            ],
            _ => [0.0; 6],
        }
    }

    fn is_physics_prop(props: &Map, kind: &str) -> bool {
        matches!(kind, "prop_physics" | "propphysics")
            || props.get("physics_enabled").is_some_and(Value::truthy)
            || props.get("is_physics_prop").is_some_and(Value::truthy)
    }
}

impl IoHost for WorldIoHost<'_> {
    fn find_by_name(&self, name: &str) -> Option<EntityRef> {
        self.index.find_by_name(name)
    }

    fn find_by_id(&self, id: &str) -> Option<EntityRef> {
        self.index.find_by_id(id)
    }

    fn find_group(&self, name: &str, group_id: &str) -> Option<Vec<EntityRef>> {
        let brushes = self.index.brush_list(self.world);
        let things = self.index.thing_list(self.world);
        GroupScene {
            visgroups: &self.index.visgroups,
            brushes: &brushes,
            things: &things,
        }
        .resolve(name, group_id)
    }

    fn kind(&self, e: EntityRef) -> Option<EntityKind> {
        self.index.kind(self.world, e)
    }

    fn props(&self, e: EntityRef) -> Option<&Map> {
        self.record(e)
    }

    fn props_mut(&mut self, e: EntityRef) -> Option<&mut Map> {
        let object = self.index.object(e)?;
        self.write_log.begin(self.world, object, false);
        match object {
            ObjectRef::Brush(h) => self.world.brush_record_mut(h),
            ObjectRef::Thing(h) => self.world.thing_props_mut(h),
        }
    }

    fn connections(&self, e: EntityRef) -> &[OutputConnection] {
        self.index.connections(e)
    }

    fn connections_mut(&mut self, e: EntityRef) -> Option<&mut Vec<OutputConnection>> {
        self.index.connections_mut(e)
    }

    fn logic_state(&mut self, e: EntityRef) -> Option<LogicStateMut<'_>> {
        self.index.logic_state(self.world, e)
    }

    fn store_registry(&mut self) -> Option<&mut StoreRegistry> {
        Some(&mut self.index.registry)
    }

    fn touch(&mut self, e: EntityRef) {
        if let Some(object) = self.index.object(e) {
            if self.write_log.flush_one(self.world, object) {
                self.index.rebuild(self.world);
                self.collision_dirty = true;
            }
        }
    }

    fn mark_collision_dirty(&mut self) {
        self.collision_dirty = true;
    }

    fn player_inside_trigger(&self, e: EntityRef) -> Option<bool> {
        let b = self.bounds(e);
        let p = self.player.pos;
        let half = self.player.half;
        Some(
            p.x as f64 + half.x as f64 >= b[0]
                && p.x as f64 - half.x as f64 <= b[3]
                && p.y as f64 + half.y as f64 >= b[1]
                && p.y as f64 - half.y as f64 <= b[4]
                && p.z as f64 + half.z as f64 >= b[2]
                && p.z as f64 - half.z as f64 <= b[5],
        )
    }

    fn monster_spawn_health(&self, entity_id: &str) -> Option<i64> {
        let e = self.index.find_by_id(entity_id)?;
        self.record(e)?.get("health").and_then(Value::as_i64)
    }

    fn emit(&mut self, _event: HostEvent) {
        // fio-plugin is a later milestone. The simulation owns event ordering.
    }

    fn queue_console_command(&mut self, _command: &str) {
        // Console command execution belongs to fio-app presentation.
    }

    // The Python door/mover host handlers fire outputs synchronously here.
    fn handle_input(&mut self, io: &mut IoManager, call: &HostInput<'_>) -> Result<(), String> {
        let handle = self
            .index
            .brush_handle(call.target)
            .ok_or_else(|| format!("{} input requires a brush", call.entity_type))?;

        match call.entity_type {
            "door" => {
                let at = self.player.pos.to_array().map(f64::from);
                if let Some(output) = self.movers.door_input_at(
                    handle,
                    call.input,
                    self.world,
                    Some(at),
                ) {
                    io.fire_output(self, call.target, output, None, None);
                }
                Ok(())
            }
            "mover" => match call.input {
                "open" => {
                    self.movers.set_mover_forward(handle, true);
                    self.props_mut(call.target)
                        .ok_or_else(|| "mover has no properties".to_string())?
                        .insert("start_on", Value::Bool(true));
                    Ok(())
                }
                "close" => {
                    self.movers.set_mover_forward(handle, false);
                    self.props_mut(call.target)
                        .ok_or_else(|| "mover has no properties".to_string())?
                        .insert("start_on", Value::Bool(true));
                    Ok(())
                }
                "reverse" => {
                    self.movers.reverse_mover(handle);
                    Ok(())
                }
                "setposition" => {
                    if let Ok(value) = call.parameter.parse::<f64>() {
                        self.movers
                            .set_mover_progress(handle, value.clamp(0.0, 1.0));
                    }
                    Ok(())
                }
                "followpath" => {
                    let target = {
                        let props = self
                            .props(call.target)
                            .ok_or_else(|| "mover has no properties".to_string())?;
                        if call.parameter.is_empty() {
                            props
                                .get("path_target")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string()
                        } else {
                            call.parameter.to_string()
                        }
                    };
                    let target = target.trim().to_string();
                    if target.is_empty() {
                        return Ok(());
                    }
                    self.movers.start_follow_path(handle, self.world, &target);
                    let props = self
                        .props_mut(call.target)
                        .ok_or_else(|| "mover has no properties".to_string())?;
                    props.insert("path_target", Value::Str(target));
                    props.insert("start_on", Value::Bool(true));
                    Ok(())
                }
                "movetopathnode" => {
                    let target = {
                        let props = self
                            .props(call.target)
                            .ok_or_else(|| "mover has no properties".to_string())?;
                        if call.parameter.is_empty() {
                            props
                                .get("path_target")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string()
                        } else {
                            call.parameter.to_string()
                        }
                    };
                    let target = target.trim().to_string();
                    if target.is_empty()
                        || self.index.find_path_node(self.world, &target).is_none()
                    {
                        return Ok(());
                    }
                    if self.movers.move_to_path_node(handle, self.world, &target) {
                        self.props_mut(call.target)
                            .ok_or_else(|| "mover has no properties".to_string())?
                            .insert("start_on", Value::Bool(true));
                    }
                    Ok(())
                }
                "stoppath" => {
                    self.movers.stop_path(handle);
                    Ok(())
                }
                _ => Err(format!("unimplemented mover input: {}", call.input)),
            },
            _ => Err(format!(
                "unimplemented {}.{} host input",
                call.entity_type, call.input
            )),
        }
    }
}

impl TriggerHost for WorldIoHost<'_> {
    fn player(&self) -> Option<PlayerView> {
        Some(PlayerView {
            entity: None,
            pos: self.player.pos.to_array().map(f64::from),
            angle: self.player.angle,
            flat_forward: None,
        })
    }

    fn physics_props(&self) -> Vec<(EntityRef, [f64; 3])> {
        let mut found = Vec::new();
        for &handle in &self.index.thing_order {
            let Some(row) = self.world.things.row(handle) else {
                continue;
            };
            let kind = &*self.world.things.kind[row];
            let props = &self.world.things.props[row];
            if !Self::is_physics_prop(props, kind)
                || props.get("disabled").is_some_and(Value::truthy)
            {
                continue;
            }
            if let Some(e) = self.index.lookup(ObjectRef::Thing(handle)) {
                found.push((e, self.world.things.pos[row].to_array()));
            }
        }
        found
    }

    fn monsters(&self) -> Vec<(EntityRef, [f64; 3])> {
        self.index
            .monsters
            .iter()
            .filter_map(|&e| {
                if self.record(e)?.get("disabled").is_some_and(Value::truthy) {
                    return None;
                }
                Some((e, self.object_pos(e)?))
            })
            .collect()
    }

    fn trigger_bounds(&self, e: EntityRef) -> [f64; 6] {
        self.bounds(e)
    }

    fn use_centre(&self, e: EntityRef) -> [f64; 3] {
        let Some(props) = self.record(e) else {
            return [0.0; 3];
        };
        let moving = ["is_mover", "is_door", "is_physics"]
            .iter()
            .any(|k| props.get(k).is_some_and(Value::truthy));
        if moving {
            let b = self.bounds(e);
            return [
                (b[0] + b[3]) * 0.5,
                (b[1] + b[4]) * 0.5,
                (b[2] + b[5]) * 0.5,
            ];
        }
        props
            .get("pos")
            .and_then(Value::as_vec3)
            .unwrap_or([0.0; 3])
    }

    fn teleport(&mut self, _trigger: EntityRef, node: &str, _activator: Contact) -> bool {
        let Some(handle) = self.index.find_path_node(self.world, node) else {
            return false;
        };
        let Some(row) = self.world.things.row(handle) else {
            return false;
        };
        self.player.pos = self.world.things.pos[row].as_vec3();
        self.player.velocity = Vec3::ZERO;
        self.player.on_ground = false;
        true
    }

    fn trigger_event(&mut self, _event: TriggerEvent) {
        // Plugin event publication is deferred to fio-plugin.
    }

    fn apply_player_damage(&mut self, _damage: i64) {
        // Player health/combat state is a later gameplay subsystem. Trigger
        // contacts and their authored I/O outputs still execute here.
    }

    fn begin_dolly(&mut self, _key: &fio_logic::TriggerKey, _trigger: EntityRef) {}
    fn end_dolly(&mut self, _key: &fio_logic::TriggerKey) {}
    fn reset_dolly(&mut self) {}
    fn dolly_tick(&mut self, _step: f64) {}
    fn show_use_prompt(&mut self, _prompt: &str, _is_default: bool) {}
}

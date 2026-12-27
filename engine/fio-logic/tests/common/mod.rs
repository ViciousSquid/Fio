//! A mock world for the ported Python tests: brush dicts and Things with
//! property bags and connection lists, LogicState runtime data, a store
//! registry, visgroups, and recorders for everything the logic code asks
//! the host to do.
#![allow(dead_code)]

use std::sync::Arc;
use std::sync::Mutex;

use fio_json::{Map, Value};
use fio_logic::groups::{GroupScene, Visgroup};
use fio_logic::index::{SceneEntity, TargetIndex};
use fio_logic::store::{apply_logic_state_defaults, LogicStateMut};
use fio_logic::triggers::{
    ActorCategory, Contact, PlayerView, Reach, TriggerEvent, TriggerHost, TriggerKey,
};
use fio_logic::{
    EntityKind, EntityRef, HostEvent, HostInput, IoHost, IoManager, OutputConnection, StateMap,
    StoreRegistry,
};

pub struct Ent {
    pub kind: EntityKind,
    pub props: Map,
    pub conns: Vec<OutputConnection>,
    pub state: Option<StateMap>,
    pub solid_tool: Option<&'static str>,
    pub pos: [f64; 3],
    pub alive: bool,
}

#[derive(Default)]
pub struct MockHost {
    pub ents: Vec<Ent>,
    /// What the streaming has parked.
    pub parked: Vec<EntityRef>,
    pub registry: StoreRegistry,
    pub visgroups: Vec<Visgroup>,
    pub log: Vec<(String, String)>,
    /// Host-implemented inputs that were called: `(name, type, input, param)`.
    pub host_calls: Vec<(String, String, String, String)>,
    /// Every output fired: `(source name, output, value)`.
    pub fired: Vec<(String, String, Option<String>)>,
    pub events: Vec<HostEvent>,
    pub touched: Vec<EntityRef>,
    pub collision_dirty: usize,
    pub wakes: Vec<EntityRef>,
    pub console: Vec<String>,
    pub no_finder: bool,
    pub no_id_finder: bool,
    // trigger world
    pub player: Option<PlayerView>,
    /// Split screen's Player 2 (while it acts, Player 1).
    /// The players after `player`, and who acts (0: `player`).
    pub others: Vec<PlayerView>,
    pub acting: u32,
    pub trigger_events: Vec<(String, ActorTag)>,
    pub damage: Vec<i64>,
    /// Whom each of `damage` was done to.
    pub hurt: Vec<u32>,
    /// The monsters `hurt` triggers struck, and how hard.
    pub struck: Vec<(EntityRef, i64)>,
    pub prompts: Vec<(String, bool)>,
    pub monster_spawn_health: Vec<(String, i64)>,
    pub player_inside: Option<bool>,
    /// The entities written to since the triggers last asked; `None` while
    /// that is not kept.
    pub written: Option<Vec<EntityRef>>,
}

pub type ActorTag = &'static str;

pub fn obj(pairs: &[(&str, Value)]) -> Map {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(*k, v.clone());
    }
    m
}

pub fn s(x: &str) -> Value {
    Value::Str(x.into())
}

impl MockHost {
    pub fn new() -> Self {
        Self::default()
    }

    fn push(&mut self, kind: EntityKind, props: Map) -> EntityRef {
        self.ents.push(Ent {
            kind,
            props,
            conns: Vec::new(),
            state: None,
            solid_tool: None,
            pos: [0.0; 3],
            alive: true,
        });
        EntityRef(self.ents.len() as u32 - 1)
    }

    /// `box_brush(name, **props)`: id `"id-<name>"`.
    pub fn brush(&mut self, name: &str, extra: &[(&str, Value)]) -> EntityRef {
        let mut p = obj(&[("id", s(&format!("id-{}", name))), ("name", s(name))]);
        for (k, v) in extra {
            p.insert(*k, v.clone());
        }
        self.push(EntityKind::Brush, p)
    }

    /// A Thing of `type` (with Thing's `io_enabled` default).
    pub fn thing(&mut self, type_: &str, name: &str, extra: &[(&str, Value)]) -> EntityRef {
        let mut p = obj(&[
            ("type", s(type_)),
            ("io_enabled", Value::Bool(true)),
            ("name", s(name)),
            ("id", s(&format!("id-{}", name))),
        ]);
        for (k, v) in extra {
            p.insert(*k, v.clone());
        }
        self.push(EntityKind::Thing, p)
    }

    pub fn relay(&mut self, name: &str, extra: &[(&str, Value)]) -> EntityRef {
        // Constructor defaults are setdefault: given values win.
        let e = self.thing("logic_relay", name, extra);
        for k in ["disabled", "fire_once"] {
            if !self.ents[e.0 as usize].props.contains_key(k) {
                self.ents[e.0 as usize].props.insert(k, Value::Bool(false));
            }
        }
        e
    }

    pub fn gate(&mut self, name: &str, logic_type: &str) -> EntityRef {
        self.thing(
            "logic_gate",
            name,
            &[("logic_type", s(logic_type)), ("initial_state", s("off"))],
        )
    }

    pub fn timer(&mut self, name: &str, extra: &[(&str, Value)]) -> EntityRef {
        let e = self.thing(
            "logic_timer",
            name,
            &[
                ("interval", Value::Float(1.0)),
                ("timer_enabled", Value::Bool(false)),
                ("start_on", Value::Bool(false)),
                ("one_shot", Value::Bool(false)),
                ("show_on_screen", Value::Bool(false)),
                ("screen_text", s("")),
            ],
        );
        for (k, v) in extra {
            self.ents[e.0 as usize].props.insert(*k, v.clone());
        }
        e
    }

    /// A LogicState, constructed as the Python one is: defaults, then its
    /// values from the registry (else `initial_data`).
    pub fn logic_state(&mut self, name: &str, extra: &[(&str, Value)]) -> EntityRef {
        let e = self.thing("logic_state", name, extra);
        apply_logic_state_defaults(&mut self.ents[e.0 as usize].props);
        self.ents[e.0 as usize].state = Some(StateMap::new());
        self.store(e).sync_from_persistent();
        e
    }

    pub fn store(&mut self, e: EntityRef) -> LogicStateMut<'_> {
        let ent = &mut self.ents[e.0 as usize];
        LogicStateMut::new(&ent.props, ent.state.as_mut().unwrap(), &mut self.registry)
    }

    pub fn props_of(&self, e: EntityRef) -> &Map {
        &self.ents[e.0 as usize].props
    }
    pub fn set_prop(&mut self, e: EntityRef, k: &str, v: Value) {
        self.ents[e.0 as usize].props.insert(k, v);
        if let Some(written) = self.written.as_mut() {
            written.push(e);
        }
    }
    pub fn get(&self, e: EntityRef, k: &str) -> Option<&Value> {
        self.ents[e.0 as usize].props.get(k)
    }
    pub fn id(&self, e: EntityRef) -> String {
        self.get(e, "id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }
    pub fn name(&self, e: EntityRef) -> String {
        self.get(e, "name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }
    pub fn remove(&mut self, e: EntityRef) {
        self.ents[e.0 as usize].alive = false;
    }

    /// `io.add_connection(source, OutputConnection(...))` addressed by id
    /// (`by_id`) and name.
    pub fn connect(
        &mut self,
        source: EntityRef,
        output: &str,
        target: EntityRef,
        input: &str,
        by_id: bool,
    ) -> usize {
        let tid = if by_id {
            self.id(target)
        } else {
            String::new()
        };
        let c = OutputConnection::new(output, &self.name(target), input).with_target_id(&tid);
        self.add_conn(source, c)
    }
    pub fn add_conn(&mut self, source: EntityRef, c: OutputConnection) -> usize {
        fio_logic::connection::add_connection(&mut self.ents[source.0 as usize].conns, c);
        self.ents[source.0 as usize].conns.len() - 1
    }
    pub fn conn_mut(&mut self, source: EntityRef, i: usize) -> &mut OutputConnection {
        &mut self.ents[source.0 as usize].conns[i]
    }

    pub fn outputs_of(&self, name: &str) -> Vec<String> {
        self.fired
            .iter()
            .filter(|(n, _, _)| n == name)
            .map(|(_, o, _)| o.clone())
            .collect()
    }
    pub fn payload_of(&self, name: &str, output: &str) -> Option<String> {
        self.fired
            .iter()
            .find(|(n, o, _)| n == name && o == output)
            .and_then(|(_, _, v)| v.clone())
    }
    pub fn errors(&self) -> Vec<String> {
        self.log
            .iter()
            .filter(|(c, _)| c == "Error")
            .map(|(_, m)| m.clone())
            .collect()
    }

    fn live(&self) -> impl Iterator<Item = (EntityRef, &Ent)> {
        self.ents
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.alive && !e.props.get("__removed").map(Value::truthy).unwrap_or(false)
            })
            .map(|(i, e)| (EntityRef(i as u32), e))
    }

    fn scene(&self) -> (Vec<SceneEntity<'_>>, Vec<SceneEntity<'_>>) {
        let mut brushes = Vec::new();
        let mut things = Vec::new();
        for (r, e) in self.live() {
            let s = SceneEntity {
                entity: r,
                kind: e.kind,
                props: &e.props,
                connections: &e.conns,
                solid_tool: e.solid_tool,
            };
            match e.kind {
                EntityKind::Brush => brushes.push(s),
                EntityKind::Thing => things.push(s),
            }
        }
        (brushes, things)
    }

    pub fn target_index(&self) -> TargetIndex {
        let (b, t) = self.scene();
        TargetIndex::build(&b, &t)
    }

    pub fn scene_lists(&self) -> (Vec<SceneEntity<'_>>, Vec<SceneEntity<'_>>) {
        self.scene()
    }
}

impl IoHost for MockHost {
    fn find_by_name(&self, name: &str) -> Option<EntityRef> {
        // Brushes first, then things (the tests' finders).
        let mut found = None;
        for kind in [EntityKind::Brush, EntityKind::Thing] {
            for (r, e) in self.live() {
                if e.kind == kind && e.props.get("name").and_then(Value::as_str) == Some(name) {
                    found = Some(r);
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        found
    }
    fn find_by_id(&self, id: &str) -> Option<EntityRef> {
        if self.no_id_finder {
            return None;
        }
        self.live()
            .find(|(_, e)| e.props.get("id").map(fio_logic::pystr::py_str).as_deref() == Some(id))
            .map(|(r, _)| r)
    }
    fn find_group(&self, name: &str, group_id: &str) -> Option<Vec<EntityRef>> {
        let brushes: Vec<(EntityRef, &Map)> = self
            .live()
            .filter(|(_, e)| e.kind == EntityKind::Brush)
            .map(|(r, e)| (r, &e.props))
            .collect();
        let things: Vec<(EntityRef, &Map)> = self
            .live()
            .filter(|(_, e)| e.kind == EntityKind::Thing)
            .map(|(r, e)| (r, &e.props))
            .collect();
        let gs = GroupScene {
            visgroups: &self.visgroups,
            brushes: &brushes,
            things: &things,
        };
        if group_id.is_empty() {
            gs.members_by_name(name)
        } else {
            gs.members_by_id(group_id)
        }
    }
    fn has_entity_finder(&self) -> bool {
        !self.no_finder
    }
    fn kind(&self, e: EntityRef) -> Option<EntityKind> {
        self.ents.get(e.0 as usize).map(|x| x.kind)
    }
    fn props(&self, e: EntityRef) -> Option<&Map> {
        self.ents.get(e.0 as usize).map(|x| &x.props)
    }
    fn entity_extra_outputs(&self, e: EntityRef) -> Vec<String> {
        fio_logic::dice::outputs_of(self.props_of(e))
    }
    fn props_mut(&mut self, e: EntityRef) -> Option<&mut Map> {
        if let Some(written) = self.written.as_mut() {
            written.push(e);
        }
        self.ents.get_mut(e.0 as usize).map(|x| &mut x.props)
    }
    fn parked(&self, e: EntityRef) -> (bool, bool) {
        (self.parked.contains(&e), self.parked.contains(&e))
    }
    fn solid_tool_kind(&self, e: EntityRef) -> Option<&'static str> {
        self.ents.get(e.0 as usize).and_then(|x| x.solid_tool)
    }
    fn connections(&self, e: EntityRef) -> &[OutputConnection] {
        self.ents
            .get(e.0 as usize)
            .map(|x| x.conns.as_slice())
            .unwrap_or(&[])
    }
    fn connections_mut(&mut self, e: EntityRef) -> Option<&mut Vec<OutputConnection>> {
        self.ents.get_mut(e.0 as usize).map(|x| &mut x.conns)
    }
    fn logic_state(&mut self, e: EntityRef) -> Option<LogicStateMut<'_>> {
        let ent = self.ents.get_mut(e.0 as usize)?;
        let data = ent.state.as_mut()?;
        Some(LogicStateMut::new(&ent.props, data, &mut self.registry))
    }
    fn store_registry(&mut self) -> Option<&mut StoreRegistry> {
        Some(&mut self.registry)
    }
    fn on_output(&mut self, source: EntityRef, output_name: &str, value: Option<&str>) {
        let n = self.name(source);
        self.fired
            .push((n, output_name.to_string(), value.map(str::to_string)));
    }
    fn touch(&mut self, e: EntityRef) {
        self.touched.push(e);
    }
    fn mark_collision_dirty(&mut self) {
        self.collision_dirty += 1;
    }
    fn wake_physics_body(&mut self, e: EntityRef) {
        self.wakes.push(e);
    }
    fn log(&mut self, category: &str, message: &str) {
        self.log.push((category.to_string(), message.to_string()));
    }
    fn emit(&mut self, event: HostEvent) {
        self.events.push(event);
    }
    fn queue_console_command(&mut self, command: &str) {
        self.console.push(command.to_string());
    }
    fn count_incoming_connections(
        &self,
        target_name: &str,
        target_id: &str,
        input_name: &str,
    ) -> usize {
        self.target_index()
            .count_incoming_connections(target_name, target_id, input_name)
    }
    fn acting_player(&self) -> u32 {
        self.acting
    }
    fn act_as_player(&mut self, id: u32) -> bool {
        self.acting = id;
        id == 0 || self.player.iter().chain(&self.others).any(|p| p.id == id)
    }
    fn player_inside_trigger(&self, _e: EntityRef) -> Option<bool> {
        self.player_inside
    }
    fn monster_spawn_health(&self, entity_id: &str) -> Option<i64> {
        self.monster_spawn_health
            .iter()
            .find(|(k, _)| k == entity_id)
            .map(|(_, v)| *v)
    }
    fn handle_input(&mut self, _io: &mut IoManager, call: &HostInput<'_>) -> Result<(), String> {
        let n = self.name(call.target);
        self.host_calls.push((
            n,
            call.entity_type.to_string(),
            call.input.to_string(),
            call.parameter.to_string(),
        ));
        Ok(())
    }
}

impl TriggerHost for MockHost {
    fn player(&self) -> Option<PlayerView> {
        if self.acting == 0 {
            return self.player.clone();
        }
        self.player
            .iter()
            .chain(&self.others)
            .find(|p| p.id == self.acting)
            .cloned()
    }
    fn player_ids(&self, ids: &mut Vec<u32>) {
        ids.extend(self.player.iter().chain(&self.others).map(|p| p.id));
    }
    fn actors(&self, who: ActorCategory, reach: &Reach) -> Vec<(EntityRef, [f64; 3])> {
        let kind = match who {
            ActorCategory::Monsters => "monster",
            _ => "prop_physics",
        };
        self.live()
            .filter(|(_, e)| e.kind == EntityKind::Thing)
            .filter(|(_, e)| e.props.get("type").and_then(Value::as_str) == Some(kind))
            .filter(|(_, e)| !e.props.get("disabled").map(Value::truthy).unwrap_or(false))
            .filter(|(_, e)| reach.has(e.pos))
            .map(|(r, e)| (r, e.pos))
            .collect()
    }
    fn changed_brushes(&mut self, changed: &mut Vec<EntityRef>) -> bool {
        match self.written.as_mut() {
            Some(written) => changed.append(written),
            None => return true,
        }
        false
    }
    fn trigger_moves(&self, _e: EntityRef) -> bool {
        self.written.is_none()
    }
    fn trigger_bounds(&self, e: EntityRef) -> [f64; 6] {
        let p = self.props_of(e);
        let pos = p.get("pos").and_then(Value::as_vec3).unwrap_or([0.0; 3]);
        let size = p.get("size").and_then(Value::as_vec3).unwrap_or([64.0; 3]);
        [
            pos[0] - size[0] / 2.0,
            pos[1] - size[1] / 2.0,
            pos[2] - size[2] / 2.0,
            pos[0] + size[0] / 2.0,
            pos[1] + size[1] / 2.0,
            pos[2] + size[2] / 2.0,
        ]
    }
    fn use_centre(&self, e: EntityRef) -> [f64; 3] {
        self.props_of(e)
            .get("pos")
            .and_then(Value::as_vec3)
            .unwrap_or([0.0; 3])
    }
    fn apply_player_damage(&mut self, damage: i64) {
        self.damage.push(damage);
        self.hurt.push(self.player().map_or(0, |p| p.id));
    }
    fn apply_monster_damage(&mut self, monster: EntityRef, damage: i64) {
        self.struck.push((monster, damage));
    }
    fn trigger_event(&mut self, event: TriggerEvent) {
        match event {
            TriggerEvent::Enter { activator, .. } => self
                .trigger_events
                .push(("enter".into(), activator.token())),
            TriggerEvent::Exit { activator, .. } => {
                self.trigger_events.push(("exit".into(), activator.token()))
            }
        }
    }
    fn show_use_prompt(&mut self, prompt: &str, is_default: bool) {
        self.prompts.push((prompt.to_string(), is_default));
    }
    fn teleport(&mut self, _trigger: EntityRef, _node: &str, _activator: Contact) -> bool {
        false
    }
    fn begin_dolly(&mut self, _key: &TriggerKey, _trigger: EntityRef) {}
}

/// A shared log for closure handlers.
pub type Log = Arc<Mutex<Vec<(String, String, String)>>>;

pub fn new_log() -> Log {
    Arc::new(Mutex::new(Vec::new()))
}

/// Register a recording handler: appends `(entity name, input, parameter)`.
pub fn recording_handler(io: &mut IoManager, log: &Log, entity_type: &str, input: &str) {
    let log = log.clone();
    let input_name = input.to_string();
    io.register_custom(entity_type, input, move |_io, host, e, p| {
        let n = host
            .props(e)
            .and_then(|m| m.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        log.lock()
            .unwrap()
            .push((n, input_name.clone(), p.to_string()));
        Ok(())
    });
}

/// A recording handler that then fires `output` from the entity (a relay).
pub fn relaying_handler(
    io: &mut IoManager,
    log: &Log,
    entity_type: &str,
    input: &str,
    output: &'static str,
) {
    let log = log.clone();
    let input_name = input.to_string();
    io.register_custom(entity_type, input, move |io, host, e, p| {
        let n = host
            .props(e)
            .and_then(|m| m.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        log.lock()
            .unwrap()
            .push((n, input_name.clone(), p.to_string()));
        io.fire_output(host, e, output, None, None);
        Ok(())
    });
}

pub fn names(log: &Log) -> Vec<String> {
    log.lock()
        .unwrap()
        .iter()
        .map(|(n, _, _)| n.clone())
        .collect()
}

/// `manager._execute_input(name, input, param, "test", target_id=id)`.
pub fn send(io: &mut IoManager, host: &mut MockHost, e: EntityRef, input: &str, param: &str) {
    let (n, id) = (host.name(e), host.id(e));
    io.execute_input(host, &n, input, param, "test", &id, None, "", "");
}

/// `Bench.send`: an input on the store with the store itself (or `source`)
/// as the source.
pub fn send_from(
    io: &mut IoManager,
    host: &mut MockHost,
    e: EntityRef,
    input: &str,
    param: &str,
    source: EntityRef,
) {
    host.fired.clear();
    let (n, id, sid) = (host.name(e), host.id(e), host.id(source));
    io.execute_input(host, &n, input, param, &n, &id, Some(source), &sid, "");
}

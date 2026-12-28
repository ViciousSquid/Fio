//! The play session's entity indexes (`engine/logic_world.py`'s
//! `LogicWorld.build_entity_caches`): the I/O handle of every brush and
//! Thing, the name and id caches the I/O finders read, the filtered lists
//! the systems walk (timers, path nodes, LevelChangers, monsters), the
//! runtime connection lists (their `fired` flags are session state) and the
//! LogicState stores' runtime data.
//!
//! An [`EntityRef`] is handed out per world object once and stays valid for
//! the session (a removed object's ref simply resolves to nothing).

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use fio_json::{Map, Value};
use fio_logic::connection::deserialize_connections;
use fio_logic::groups::{Visgroup, GROUP_KEY};
use fio_logic::pystr::py_str;
use fio_logic::store::{apply_logic_state_defaults, store_name_of, LogicStateMut};
use fio_logic::{EntityKind, EntityRef, OutputConnection, StateMap, StoreRegistry};
use fio_world::fasthash::{FastMap, FastSet};
use fio_world::{Handle, Kind, ObjectRef, World};

use crate::writes::WriteLog;

/// What a LogicState holds. The values of a store with a name are those of
/// the registry, which every LogicState of that name writes to; `data` is a
/// copy of them, taken anew when somebody else wrote.
#[derive(Debug, Default)]
struct Held {
    data: StateMap,
    store: String,
    /// [`StoreRegistry::written`] when `data` was taken.
    at: Option<u64>,
}

/// Rows from which [`EntityIndex::rebuild`] reads the records on every core.
const REBUILD_PARALLEL_MIN: usize = 512;

/// The LogicState values one Play leaves to the next: every store by name,
/// whichever world it is of, and what each LogicState holds, by its UUID
/// (which counts for one whose store has no name).
#[derive(Clone, Debug, Default)]
pub struct KeptStores {
    pub registry: StoreRegistry,
    pub own: HashMap<String, StateMap>,
}

impl KeptStores {
    /// What goes along to another world: the stores. Its LogicStates are
    /// others, made afresh.
    pub fn to_next_world(mut self) -> KeptStores {
        self.own.clear();
        self
    }
}

/// The refs of one store's objects, by slot: whose (the generation) and
/// which.
#[derive(Clone, Debug, Default)]
struct Slots {
    now: Vec<Option<(u32, EntityRef)>>,
    /// Those of removed objects whose slots others have now.
    before: FastMap<Handle, EntityRef>,
}

impl Slots {
    fn get(&self, h: Handle) -> Option<EntityRef> {
        match self.now.get(h.slot as usize) {
            Some(&Some((gen, e))) if gen == h.gen => Some(e),
            _ => self.before.get(&h).copied(),
        }
    }

    fn insert(&mut self, h: Handle, e: EntityRef) {
        let slot = h.slot as usize;
        if self.now.len() <= slot {
            self.now.resize(slot + 1, None);
        }
        if let Some((gen, was)) = self.now[slot].replace((h.gen, e)) {
            self.before.insert(Handle { slot: h.slot, gen }, was);
        }
    }
}

/// The I/O view of the world's objects for one session.
#[derive(Debug, Default)]
pub struct EntityIndex {
    refs: Vec<ObjectRef>,
    of_brush: Slots,
    of_thing: Slots,
    /// `name_cache`: brushes first, then things, the last holder of a name
    /// winning (a Python dict assigned in that order). What finds an object
    /// by its UUID asks the World ([`EntityIndex::find_by_id`]): there is one
    /// table of them.
    pub name_cache: HashMap<String, EntityRef>,
    /// Names that more than one object has been filed under: when one of
    /// those goes, the name may be another's.
    shared: FastSet<String>,
    conns: Vec<Vec<OutputConnection>>,
    /// The authored connection lists the runtime ones were parsed from, to
    /// tell an editor's change to them from nothing.
    conn_source: Vec<Vec<Value>>,
    /// LogicState runtime data by entity.
    logic_data: HashMap<EntityRef, Held>,
    /// [`EntityIndex::init_logic_states`] has been: one made after it is
    /// given its values as it is indexed.
    states_ready: bool,
    /// `LogicState`'s process-wide `GlobalStore` for this session.
    pub registry: StoreRegistry,
    pub timer_things: Vec<EntityRef>,
    pub path_nodes: Vec<EntityRef>,
    pub levelchangers: Vec<EntityRef>,
    pub monsters: Vec<EntityRef>,
    pub player_starts: Vec<EntityRef>,
    pub visgroups: Vec<Visgroup>,
    /// `World::groups_stamp` they were read at.
    groups_stamp: u64,
    /// `WriteLog::renames` when the names were last known to be right.
    renames: u64,
    /// The world epoch the index was built at.
    pub epoch: u64,
    /// Brush and thing rows the index was built over (`indexed_brushes`).
    pub brush_order: Vec<Handle>,
    pub thing_order: Vec<Handle>,
}

fn kind_token(world: &World, h: Handle) -> &str {
    world
        .things
        .row(h)
        .map(|r| &*world.things.kind[r])
        .unwrap_or("")
}

impl EntityIndex {
    /// The ref for a world object, allocating one the first time.
    pub fn ref_of(&mut self, o: ObjectRef) -> EntityRef {
        if let Some(e) = self.lookup(o) {
            return e;
        }
        let e = EntityRef(self.refs.len() as u32);
        self.refs.push(o);
        match o {
            ObjectRef::Brush(h) => self.of_brush.insert(h, e),
            ObjectRef::Thing(h) => self.of_thing.insert(h, e),
        }
        self.conns.push(Vec::new());
        self.conn_source.push(Vec::new());
        e
    }
    pub fn lookup(&self, o: ObjectRef) -> Option<EntityRef> {
        match o {
            ObjectRef::Brush(h) => self.of_brush.get(h),
            ObjectRef::Thing(h) => self.of_thing.get(h),
        }
    }
    pub fn object(&self, e: EntityRef) -> Option<ObjectRef> {
        self.refs.get(e.0 as usize).copied()
    }
    pub fn brush(&mut self, h: Handle) -> EntityRef {
        self.ref_of(ObjectRef::Brush(h))
    }
    pub fn thing(&mut self, h: Handle) -> EntityRef {
        self.ref_of(ObjectRef::Thing(h))
    }
    pub fn brush_handle(&self, e: EntityRef) -> Option<Handle> {
        match self.object(e)? {
            ObjectRef::Brush(h) => Some(h),
            _ => None,
        }
    }
    pub fn thing_handle(&self, e: EntityRef) -> Option<Handle> {
        match self.object(e)? {
            ObjectRef::Thing(h) => Some(h),
            _ => None,
        }
    }
    pub fn kind(&self, world: &World, e: EntityRef) -> Option<EntityKind> {
        match self.object(e)? {
            ObjectRef::Brush(h) => world.brushes.row(h).map(|_| EntityKind::Brush),
            ObjectRef::Thing(h) => world.things.row(h).map(|_| EntityKind::Thing),
        }
    }
    pub fn props<'w>(&self, world: &'w World, e: EntityRef) -> Option<&'w Map> {
        match self.object(e)? {
            ObjectRef::Brush(h) => world.brushes.record(h),
            ObjectRef::Thing(h) => world.things.row(h).map(|r| &world.things.props[r]),
        }
    }
    pub fn connections(&self, e: EntityRef) -> &[OutputConnection] {
        self.conns
            .get(e.0 as usize)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
    pub fn connections_mut(&mut self, e: EntityRef) -> Option<&mut Vec<OutputConnection>> {
        self.conns.get_mut(e.0 as usize)
    }

    fn authored_connections(world: &World, o: ObjectRef) -> &[Value] {
        match o {
            ObjectRef::Brush(h) => world
                .brushes
                .record(h)
                .and_then(|r| r.get("io_connections"))
                .and_then(Value::as_array)
                .map_or(&[], Vec::as_slice),
            ObjectRef::Thing(h) => world.things.row(h).map_or(&[], |r| &world.things.io[r]),
        }
    }

    /// `e`'s authored connections and what they parse to, when they are not
    /// the ones its runtime list was made from.
    fn changed_connections(
        &self,
        world: &World,
        e: EntityRef,
    ) -> Option<(Vec<Value>, Vec<OutputConnection>)> {
        let authored = Self::authored_connections(world, self.object(e)?);
        let i = e.0 as usize;
        if self.conn_source[i] == authored && !(authored.is_empty() && !self.conns[i].is_empty()) {
            return None;
        }
        let conns = deserialize_connections(authored).unwrap_or_else(|_| {
            authored
                .iter()
                .filter_map(|v| OutputConnection::from_value(v).ok())
                .collect()
        });
        Some((authored.to_vec(), conns))
    }

    /// Re-read one entity's connections if the authored list changed (an
    /// edit in play). Unchanged lists keep their runtime `fired` flags.
    pub fn refresh_connections(&mut self, world: &World, e: EntityRef) {
        if let Some((authored, conns)) = self.changed_connections(world, e) {
            self.conns[e.0 as usize] = conns;
            self.conn_source[e.0 as usize] = authored;
        }
    }

    /// `e`'s wires: each as the map writes it and as this session runs it.
    pub(crate) fn wires(&self, e: EntityRef) -> Vec<(Value, OutputConnection)> {
        let i = e.0 as usize;
        self.conn_source[i]
            .iter()
            .cloned()
            .zip(self.conns[i].iter().cloned())
            .collect()
    }

    /// The wires of `e` that were among `was` have fired if they had.
    pub(crate) fn keep_fired(&mut self, e: EntityRef, mut was: Vec<(Value, OutputConnection)>) {
        let i = e.0 as usize;
        for (source, c) in self.conn_source[i].iter().zip(&mut self.conns[i]) {
            if let Some(at) = was.iter().position(|(s, _)| s == source) {
                c.fired = was.remove(at).1.fired;
            }
        }
    }

    /// `build_entity_caches()`: every index rebuilt from the world as it is.
    /// Runtime connection lists and LogicState data of entities that were
    /// already indexed are kept (a rebuild mid-session is not a new session).
    pub fn rebuild(&mut self, world: &World) {
        self.name_cache.clear();
        self.shared.clear();
        self.timer_things.clear();
        self.path_nodes.clear();
        self.levelchangers.clear();
        self.monsters.clear();
        self.player_starts.clear();
        self.brush_order.clear();
        self.thing_order.clear();
        // Every object's ref, brushes first, in row order.
        let (nb, nt) = (world.brushes.len(), world.things.len());
        self.brush_order
            .extend((0..nb).map(|r| world.brushes.handle(r)));
        self.thing_order
            .extend((0..nt).map(|r| world.things.handle(r)));
        fio_prof::scope!("index rebuilt");
        let mut refs = Vec::with_capacity(nb + nt);
        for r in 0..nb {
            refs.push(self.brush(self.brush_order[r]));
        }
        for r in 0..nt {
            refs.push(self.thing(self.thing_order[r]));
        }
        // Each record read on its own, on every core; filed in that order.
        let this = &*self;
        let read = fio_par::map_range(nb + nt, REBUILD_PARALLEL_MIN, |i| {
            // (One that is away, `crate::paging`, left its name here.)
            let name = match i.checked_sub(nb) {
                Some(r) => &*world.things.names[r],
                None => {
                    let name = world.brushes.records[i].get("name");
                    name.and_then(Value::as_str).unwrap_or("")
                }
            };
            (name, this.changed_connections(world, refs[i]))
        });
        for (&e, (name, conns)) in refs.iter().zip(read) {
            if !name.is_empty() {
                self.file_name(name.to_string(), e);
            }
            if let Some((authored, conns)) = conns {
                self.conns[e.0 as usize] = conns;
                self.conn_source[e.0 as usize] = authored;
            }
        }
        for (r, &e) in refs[nb..].iter().enumerate() {
            self.list(world, r, e);
        }
        self.visgroups = world
            .level_value("visgroups")
            .map(fio_logic::groups::visgroups_from_json)
            .unwrap_or_default();
        self.groups_stamp = world.groups_stamp();
        self.epoch = world.epoch;
    }

    fn file_name(&mut self, name: String, e: EntityRef) {
        match self.name_cache.entry(name) {
            Entry::Vacant(v) => {
                v.insert(e);
            }
            Entry::Occupied(mut o) => {
                if o.insert(e) != e {
                    self.shared.insert(o.key().clone());
                }
            }
        }
    }

    /// The thing of row `r` in the lists of its kind; a LogicState made in
    /// Play has its values from then on, as in Python's constructor.
    fn list(&mut self, world: &World, r: usize, e: EntityRef) {
        match world.things.kinds[r] {
            Kind::LogicTimer => self.timer_things.push(e),
            Kind::PathNode => self.path_nodes.push(e),
            Kind::LevelChanger => self.levelchangers.push(e),
            Kind::Monster => self.monsters.push(e),
            Kind::PlayerStart => self.player_starts.push(e),
            Kind::LogicState if self.states_ready && !self.logic_data.contains_key(&e) => {
                self.open_store(&world.things.props[r], e, None);
            }
            _ => {}
        }
    }

    /// A LogicState's first values: those of the store of its name, else
    /// `own` if it had some, else its `initial_data`. Its store is in the
    /// registry from then on, for `CopyFrom`, `CopyValue` and the GUIs'
    /// `state.`; all entities of one name share its values.
    fn open_store(&mut self, props: &Map, e: EntityRef, own: Option<&StateMap>) {
        let mut props = props.clone();
        apply_logic_state_defaults(&mut props);
        let name = store_name_of(&props);
        let mut data = own.cloned().unwrap_or_default();
        let mut store = LogicStateMut::new(&props, &mut data, &mut self.registry);
        let there = store.registry.contains(&name);
        if own.is_none() || there {
            store.sync_from_persistent();
        }
        if !there {
            store.sync_to_persistent();
        }
        let at = self.registry.written(&name);
        let store = name;
        self.logic_data.insert(e, Held { data, store, at });
    }

    /// The thing `h` has just been added to the world: [`EntityIndex::rebuild`]
    /// for it alone, when it is all that has changed.
    pub fn added(&mut self, world: &World, h: Handle) {
        let r = self.thing_order.len();
        let alone = world.epoch == self.epoch.wrapping_add(1)
            && world.things.len() == r + 1
            && world.brushes.len() == self.brush_order.len()
            && world.things.row(h) == Some(r);
        if !alone {
            return self.rebuild(world);
        }
        self.thing_order.push(h);
        let e = self.thing(h);
        if let Some(n) = world.things.props[r]
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            self.file_name(n.to_string(), e);
        }
        self.refresh_connections(world, e);
        self.list(world, r, e);
        self.epoch = world.epoch;
    }

    /// Take the things `gone` out of the world, and out of the index:
    /// [`EntityIndex::rebuild`] for them alone, when they are all that has
    /// changed. `log`: what says whether a name was written to since.
    pub fn remove_things(&mut self, world: &mut World, log: &WriteLog, gone: &[Handle]) {
        let alone = world.epoch == self.epoch
            && world.groups_stamp() == self.groups_stamp
            && log.renames == self.renames
            && !log.has_pending();
        let mut refs = Vec::new();
        // The names that are another's now, if any has them.
        let mut orphans: Vec<String> = Vec::new();
        for &h in gone {
            let Some(r) = world.things.row(h) else {
                continue;
            };
            if let Some(e) = self.lookup(ObjectRef::Thing(h)).filter(|_| alone) {
                refs.push(e);
                let name = &*world.things.names[r];
                if !name.is_empty() && self.name_cache.get(name) == Some(&e) {
                    self.name_cache.remove(name);
                    if self.shared.contains(name) {
                        orphans.push(name.to_string());
                    }
                }
            }
            world.remove_thing(h);
        }
        if !alone || self.thing_order.len() - refs.len() != world.things.len() {
            self.renames = log.renames;
            return self.rebuild(world);
        }
        self.thing_order.retain(|h| !gone.contains(h));
        for list in [
            &mut self.timer_things,
            &mut self.path_nodes,
            &mut self.levelchangers,
            &mut self.monsters,
            &mut self.player_starts,
        ] {
            list.retain(|e| !refs.contains(e));
        }
        // The last holder of each has it: things before brushes, from the end.
        if !orphans.is_empty() {
            let names = world.things.names.iter().zip(&self.thing_order).rev();
            let things = names.map(|(n, &h)| (Some(&**n), ObjectRef::Thing(h)));
            let recs = world.brushes.records.iter().zip(&self.brush_order).rev();
            let brushes = recs.map(|(rec, &h)| {
                let n = rec.get("name").and_then(Value::as_str);
                (n, ObjectRef::Brush(h))
            });
            for (n, o) in things.chain(brushes) {
                let Some(i) = n.and_then(|n| orphans.iter().position(|o| o == n)) else {
                    continue;
                };
                let name = orphans.swap_remove(i);
                if let Some(e) = self.lookup(o) {
                    self.name_cache.insert(name, e);
                }
                if orphans.is_empty() {
                    break;
                }
            }
        }
        self.epoch = world.epoch;
    }

    /// Whether what is found by name and by kind is what `other` finds (each
    /// has refs of its own).
    #[cfg(test)]
    pub(crate) fn same_as(&self, other: &EntityIndex) {
        let names = |i: &EntityIndex| {
            let names = i.name_cache.iter().map(|(n, &e)| (n.clone(), i.object(e)));
            names.collect::<std::collections::BTreeMap<_, _>>()
        };
        assert_eq!(names(self), names(other));
        assert_eq!(self.thing_order, other.thing_order);
        assert_eq!(self.brush_order, other.brush_order);
        let lists = |i: &EntityIndex| {
            [
                &i.timer_things,
                &i.path_nodes,
                &i.levelchangers,
                &i.monsters,
                &i.player_starts,
            ]
            .map(|l| l.iter().map(|&e| i.object(e)).collect::<Vec<_>>())
        };
        assert_eq!(lists(self), lists(other));
    }

    /// Reset every connection's `fired` flag (`conn.reset()` at Play start).
    pub fn reset_connections(&mut self) {
        for list in &mut self.conns {
            fio_logic::connection::reset_connections(list);
        }
    }

    /// `LogicState`s initialised for a session that starts with the stores
    /// `kept` (none: a new game, every store as authored). One that exists
    /// is used as it is, even empty.
    pub fn init_logic_states(&mut self, world: &World, kept: &KeptStores) {
        self.registry = kept.registry.clone();
        self.logic_data.clear();
        for r in world.things.of_kind(Kind::LogicState) {
            let e = self.thing(world.things.handle(r));
            let props = &world.things.props[r];
            let id = props.get("id").and_then(Value::as_str);
            self.open_store(props, e, id.and_then(|id| kept.own.get(id)));
        }
        self.states_ready = true;
    }

    /// What the LogicStates of this session leave to the next.
    pub fn kept_stores(&self, world: &World) -> KeptStores {
        let own = self.logic_data.keys().filter_map(|&e| {
            let id = self.props(world, e)?.get("id")?.as_str()?;
            Some((id.to_string(), self.logic_data(e)?.clone()))
        });
        KeptStores {
            registry: self.registry.clone(),
            own: own.collect(),
        }
    }

    /// The LogicState view of an entity (its props from the world), with
    /// what the others of its store's name have written.
    pub fn logic_state<'a>(
        &'a mut self,
        world: &'a World,
        e: EntityRef,
    ) -> Option<LogicStateMut<'a>> {
        let props = self.props(world, e)?;
        let held = self.logic_data.get_mut(&e)?;
        let name = store_name_of(props);
        if !name.is_empty() {
            let at = self.registry.written(&name);
            if let Some(now) = self.registry.get(&name).filter(|_| at != held.at) {
                held.data.clone_from(now);
            }
            held.at = at;
        }
        held.store = name;
        Some(LogicStateMut::new(
            props,
            &mut held.data,
            &mut self.registry,
        ))
    }

    /// `_restore_store`: a saved LogicState's values put back on the store
    /// and into the registry the handlers read.
    pub fn restore_logic_data(&mut self, world: &World, e: EntityRef, data: StateMap) {
        let Some(props) = self.props(world, e) else {
            return;
        };
        let held = self.logic_data.entry(e).or_default();
        held.data = data;
        held.store = store_name_of(props);
        LogicStateMut::new(props, &mut held.data, &mut self.registry).sync_to_persistent();
        held.at = self.registry.written(&held.store);
    }

    /// What a LogicState holds now.
    pub fn logic_data(&self, e: EntityRef) -> Option<&StateMap> {
        let held = self.logic_data.get(&e)?;
        let shared = Some(&held.store).filter(|name| !name.is_empty());
        let now = shared.and_then(|name| self.registry.get(name));
        Some(now.unwrap_or(&held.data))
    }

    /// The value of `key` in the LogicState called `store`, else in the
    /// store of that name (`IoManager::query_keyvalue`).
    pub fn stored(&self, store: &str, key: &str) -> Option<fio_logic::StateValue> {
        let named = self.find_by_name(store).and_then(|e| self.logic_data(e));
        let data = named.or_else(|| self.registry.get(store))?;
        data.get(key).cloned()
    }

    /// `find_entity_by_name` in play (the cache).
    pub fn find_by_name(&self, name: &str) -> Option<EntityRef> {
        if name.is_empty() {
            return None;
        }
        self.name_cache.get(name).copied()
    }
    /// The object whose UUID is `id`, from the World's own table of them,
    /// which is never behind.
    pub fn find_by_id(&self, world: &World, id: &str) -> Option<EntityRef> {
        self.lookup(world.lookup_id(id)?)
    }

    /// `resolve_group(state, name, group_id)`: what `GroupScene::resolve`
    /// finds. The members of a visgroup are found by their UUIDs, not by
    /// walking the map; only a brush group's, which is a name, need that.
    pub fn find_group(&self, world: &World, name: &str, group_id: &str) -> Option<Vec<EntityRef>> {
        let by_id = self
            .visgroups
            .iter()
            .find(|g| !group_id.is_empty() && g.id == group_id);
        if let Some(g) = by_id {
            return Some(self.group_of(world, g.ids.iter(), None));
        }
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let groups: Vec<&Visgroup> = self.visgroups.iter().filter(|g| g.name == name).collect();
        let found = self.group_of(world, groups.iter().flat_map(|g| &g.ids), Some(name));
        (!groups.is_empty() || !found.is_empty()).then_some(found)
    }

    /// The objects of `ids` and those in the brush group `name`, brushes
    /// first, in row order, each once.
    fn group_of<'a>(
        &self,
        world: &World,
        ids: impl Iterator<Item = &'a String>,
        name: Option<&str>,
    ) -> Vec<EntityRef> {
        let mut found: Vec<(bool, usize, EntityRef)> = Vec::new();
        let mut add = |o: ObjectRef, r: usize| {
            if let Some(e) = self.lookup(o) {
                found.push((matches!(o, ObjectRef::Thing(_)), r, e));
            }
        };
        for o in ids.filter_map(|id| world.lookup_id(id)) {
            let row = match o {
                ObjectRef::Brush(h) => world.brushes.row(h),
                ObjectRef::Thing(h) => world.things.row(h),
            };
            if let Some(r) = row {
                add(o, r);
            }
        }
        if let Some(name) = name {
            let is_in = |p: &Map| match p.get(GROUP_KEY) {
                Some(Value::Str(s)) => s.trim() == name,
                Some(v) if v.truthy() => py_str(v).trim() == name,
                _ => false,
            };
            for (r, p) in world.brushes.records.iter().enumerate() {
                if is_in(p) {
                    add(ObjectRef::Brush(world.brushes.handle(r)), r);
                }
            }
            for (r, p) in world.things.props.iter().enumerate() {
                if is_in(p) {
                    add(ObjectRef::Thing(world.things.handle(r)), r);
                }
            }
        }
        found.sort_unstable_by_key(|&(thing, r, _)| (thing, r));
        found.dedup();
        found.into_iter().map(|(_, _, e)| e).collect()
    }

    /// `find_path_node_by_name(name)`: the cached entity when it is a
    /// PathNode, else the first PathNode of that name.
    pub fn find_path_node(&self, world: &World, name: &str) -> Option<Handle> {
        if name.is_empty() {
            return None;
        }
        if let Some(e) = self.name_cache.get(name) {
            if let Some(h) = self.thing_handle(*e) {
                if kind_token(world, h) == "pathnode" {
                    return Some(h);
                }
            }
        }
        // (Another object has the name.)
        let named = |r: usize| {
            let name_of = world.things.props[r].get("name").and_then(Value::as_str);
            name_of == Some(name)
        };
        if self.epoch == world.epoch {
            let nodes = self.path_nodes.iter().filter_map(|&e| self.thing_handle(e));
            return nodes
                .filter(|&h| world.things.row(h).is_some_and(named))
                .next();
        }
        (0..world.things.len())
            .find(|&r| world.things.kinds[r] == Kind::PathNode && named(r))
            .map(|r| world.things.handle(r))
    }

    /// `scan_entity` (outside play): the last thing, else the last brush,
    /// whose `key` equals `value`.
    pub fn scan(world: &World, key: &str, value: &str) -> Option<ObjectRef> {
        for r in (0..world.things.len()).rev() {
            if world.things.props[r].get(key).and_then(Value::as_str) == Some(value) {
                return Some(ObjectRef::Thing(world.things.handle(r)));
            }
        }
        for r in (0..world.brushes.len()).rev() {
            if world.brushes.records[r].get(key).and_then(Value::as_str) == Some(value) {
                return Some(ObjectRef::Brush(world.brushes.handle(r)));
            }
        }
        None
    }

    /// Brushes and things as `(ref, props)` lists, in world order (for
    /// groups and the trigger index).
    pub fn brush_list<'w>(&self, world: &'w World) -> Vec<(EntityRef, &'w Map)> {
        (0..world.brushes.len())
            .filter_map(|r| {
                let h = world.brushes.handle(r);
                self.lookup(ObjectRef::Brush(h))
                    .map(|e| (e, &world.brushes.records[r]))
            })
            .collect()
    }
    pub fn thing_list<'w>(&self, world: &'w World) -> Vec<(EntityRef, &'w Map)> {
        (0..world.things.len())
            .filter_map(|r| {
                let h = world.things.handle(r);
                self.lookup(ObjectRef::Thing(h))
                    .map(|e| (e, &world.things.props[r]))
            })
            .collect()
    }
}

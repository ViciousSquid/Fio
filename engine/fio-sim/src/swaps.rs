//! LogicSwap in Play (Rust only; what its list says is `fio_logic::swap`'s).
//! As Play starts each gives its targets a look, before anything is made of
//! the map; an input does it again at any time. What a look changes is worked
//! out from the map as it was made, so looks do not pile up, and two
//! LogicSwaps with targets in common each keep to their own rows. Stop puts
//! all of it back.
//!
//! Which look its targets have is on the LogicSwap's own record, and a saved
//! game has it there: loading one gives the looks again.

use std::collections::{HashMap, HashSet};

use fio_dice::Random;
use fio_json::{Map, Value};
use fio_logic::groups::{visgroups_from_json, Visgroup};
use fio_logic::manager::{set_authored_flag, EntityRef, IoManager};
use fio_logic::pystr::py_str;
use fio_logic::swap::{numbers, output_of, Pick, Swap, LOOK, LOOKS, WAITS};
use fio_world::{Handle, Kind, ObjectRef, World};

use crate::assets::Assets;
use crate::index::{EntityIndex, KeptStores};
use crate::io_host::Host;
use crate::model_cache::Want;
use crate::model_collision::model_world_box;
use crate::obj_bounds::model_file_path;
use crate::session::{parts, PlaySession};
use crate::unseen::Bounds;
use crate::writes::{StopPolicy, WriteLog};

/// What has a look of its own.
enum Slot {
    Object(ObjectRef),
    /// A visgroup that rows show.
    Group(String),
    /// No longer in the world.
    Gone,
}

/// What a swap has changed that others have to hear of.
#[derive(Default)]
struct Done {
    /// The props with another model, and the one they had.
    models: Vec<(Handle, Option<Value>)>,
    /// Those that are there now, and those that are not.
    shown: Vec<(ObjectRef, bool)>,
}

fn props(world: &World, o: ObjectRef) -> Option<&Map> {
    match o {
        ObjectRef::Brush(h) => world.brushes.record(h),
        ObjectRef::Thing(h) => world.things.row(h).map(|r| &world.things.props[r]),
    }
}

/// What `Swap::changes` calls it.
fn kind(world: &World, o: ObjectRef) -> &str {
    let row = match o {
        ObjectRef::Brush(_) => return "brush",
        ObjectRef::Thing(h) => world.things.row(h),
    };
    row.map_or("", |r| &world.things.kind[r])
}

/// The LogicSwaps of `world`, in its order.
fn all(world: &World) -> Vec<Handle> {
    let rows = world.things.of_kind(Kind::LogicSwap);
    rows.map(|r| world.things.handle(r)).collect()
}

fn members<'a>(groups: &'a [Visgroup], id: &str) -> Option<&'a [String]> {
    let group = groups.iter().find(|g| g.id == id)?;
    Some(&group.ids)
}

/// Its targets, each object once (a visgroup's are its members), and then
/// the visgroups that its rows show.
fn slots(world: &World, groups: &[Visgroup], swap: &Swap) -> Vec<Slot> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in &swap.targets {
        let one = std::slice::from_ref(id);
        for id in members(groups, id).unwrap_or(one) {
            if seen.insert(id.as_str()) {
                out.push(world.lookup_id(id).map_or(Slot::Gone, Slot::Object));
            }
        }
    }
    out.extend(swap.groups().into_iter().map(|g| Slot::Group(g.into())));
    out
}

/// Keys of an object's record, and what they become (none: not there).
pub type Change = (ObjectRef, Vec<(&'static str, Option<Value>)>);

/// What is to be written for each of `slots` to have its look of `now` (none:
/// as made). `made`: a value of an object as the map has it. `groups`: none
/// where who is there is known already.
fn plan(
    world: &World,
    made: &dyn Fn(ObjectRef, &str) -> Option<Value>,
    swap: &Swap,
    slots: &[Slot],
    now: &[Option<usize>],
    groups: Option<&[Visgroup]>,
) -> Vec<Change> {
    let mut out = Vec::new();
    let mut there: Vec<(ObjectRef, Option<bool>)> = Vec::new();
    let mut place: HashMap<ObjectRef, usize> = HashMap::new();
    for (slot, look) in slots.iter().zip(now.iter().copied()) {
        match slot {
            Slot::Gone => {}
            Slot::Object(o) => {
                let Some(rec) = props(world, *o) else {
                    continue;
                };
                let to = swap.changes(look, kind(world, *o), |k| made(*o, k), rec);
                if !to.is_empty() {
                    out.push((*o, to));
                }
            }
            Slot::Group(id) => {
                let shows = swap.shows(look, id);
                let ids = groups.and_then(|g| members(g, id)).unwrap_or_default();
                for o in ids.iter().filter_map(|id| world.lookup_id(id)) {
                    let at = *place.entry(o).or_insert_with(|| {
                        there.push((o, None));
                        there.len() - 1
                    });
                    // (In two of them it is there if either is.)
                    let is = &mut there[at].1;
                    *is = match (*is, shows) {
                        (Some(a), Some(b)) => Some(a || b),
                        (a, b) => a.or(b),
                    };
                }
            }
        }
    }
    let hidden = |v: Option<&Value>| v.is_some_and(Value::truthy);
    for (o, is) in there {
        let to = match is {
            Some(is) => Some(Value::Bool(!is)),
            None => made(o, HIDDEN),
        };
        if hidden(props(world, o).and_then(|p| p.get(HIDDEN))) != hidden(to.as_ref()) {
            out.push((o, vec![(HIDDEN, to)]));
        }
    }
    out
}

/// [`plan`], done.
fn apply(
    world: &mut World,
    log: &mut WriteLog,
    swap: &Swap,
    slots: &[Slot],
    now: &[Option<usize>],
    groups: Option<&[Visgroup]>,
) -> Done {
    let made = |o: ObjectRef, k: &str| log.authored_value(world, o, k).cloned();
    let changes = plan(world, &made, swap, slots, now, groups);
    let mut done = Done::default();
    for (o, to) in changes {
        for (key, value) in &to {
            match (o, *key) {
                (ObjectRef::Thing(h), MODEL) => {
                    let was = props(world, o).and_then(|p| p.get(MODEL));
                    done.models.push((h, was.cloned()));
                }
                (_, HIDDEN) => {
                    let is = !value.as_ref().is_some_and(Value::truthy);
                    done.shown.push((o, is));
                }
                _ => {}
            }
        }
        write(world, log, o, to);
    }
    done
}

/// What the editor shows of a LogicSwap without the map being changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    /// This look, for all.
    Look(usize),
    /// One draw, as Play would begin with this seed.
    Roll(u64),
}

/// The map with a look in it, while the 3D view reads it. Nobody else is
/// told, and [`Shown::put_back`] leaves it as it was.
#[must_use]
pub struct Shown {
    log: WriteLog,
    /// Where the journals were: the brushes', the things'.
    marks: (u64, u64),
}

impl Shown {
    pub fn of(world: &mut World, h: Handle, show: Preview) -> Shown {
        let changes = preview(world, h, show);
        let mut log = WriteLog::default();
        let marks = (world.brush_journal.mark(), world.thing_journal.mark());
        for (o, to) in changes {
            write(world, &mut log, o, to);
        }
        Shown { log, marks }
    }

    /// What it changed.
    pub fn objects(&self) -> impl Iterator<Item = ObjectRef> + '_ {
        self.log.written()
    }

    /// The map as it was. Who has read it does not hear of this, and goes on
    /// showing the look until [`read_again`].
    pub fn put_back(mut self, world: &mut World) {
        self.log.restore(world, StopPolicy::RestoreAuthored);
        world.brush_journal.unsay(self.marks.0);
        world.thing_journal.unsay(self.marks.1);
    }
}

/// Whoever follows the journals reads `o` again.
pub fn read_again(world: &mut World, o: ObjectRef) {
    use fio_world::journal::ALL;
    match o {
        ObjectRef::Brush(h) if world.brushes.row(h).is_some() => {
            world.brush_journal.record(h.slot, ALL);
        }
        ObjectRef::Thing(h) if world.things.row(h).is_some() => {
            world.thing_journal.record(h.slot, ALL);
        }
        _ => {}
    }
}

/// What the targets of the LogicSwap `h` would be; the map as it was made.
/// Its conditions go by what the LogicStates begin with in a new game.
pub fn preview(world: &World, h: Handle, show: Preview) -> Vec<Change> {
    let Some(own) = props(world, ObjectRef::Thing(h)) else {
        return Vec::new();
    };
    let swap = Swap::of(own);
    let groups = world.level_value("visgroups").map(visgroups_from_json);
    let groups = groups.unwrap_or_default();
    let slots = slots(world, &groups, &swap);
    let count = slots.len().max(1);
    let now = match show {
        Preview::Look(i) => vec![Some(i); count],
        Preview::Roll(seed) => begins(world, &swap, count, seed, own, &mut None, &|| {
            KeptStores::default()
        }),
    };
    let made = |o: ObjectRef, k: &str| props(world, o)?.get(k).cloned();
    plan(world, &made, &swap, &slots, &now, Some(&groups))
}

/// The looks that the targets of `swap`, whose record is `own`, begin Play
/// with. `states`: the LogicStates as Play begins, once they are asked for.
fn begins(
    world: &World,
    swap: &Swap,
    count: usize,
    seed: u64,
    own: &Map,
    states: &mut Option<EntityIndex>,
    stores: &dyn Fn() -> KeptStores,
) -> Vec<Option<usize>> {
    if states.is_none() && swap.looks.iter().any(|l| !l.when.is_empty()) {
        let mut index = EntityIndex::default();
        index.rebuild(world);
        index.init_logic_states(world, &stores());
        *states = Some(index);
    }
    let chances = swap.chances(|store, key| states.as_ref()?.stored(store, key));
    let id = own.get("id").map(py_str).unwrap_or_default();
    swap.draw(count, &[], &chances, &mut Random::stream(seed, &id))
}

const HIDDEN: &str = "hidden";
const MODEL: &str = "model_path";

fn write(
    world: &mut World,
    log: &mut WriteLog,
    o: ObjectRef,
    to: Vec<(&'static str, Option<Value>)>,
) {
    let keys: Vec<&str> = to.iter().map(|(k, _)| *k).collect();
    // (Internal: Stop puts it back even where it keeps what Play did, for
    // the list is about the map as it was made.)
    log.write_keys(world, o, &keys, true, |rec| {
        for (k, v) in to {
            match v {
                Some(v) => drop(rec.insert(k, v)),
                None => drop(rec.remove(k)),
            }
        }
    });
}

/// The looks its targets have, on its own record.
fn note(world: &mut World, log: &mut WriteLog, h: Handle, swap: &Swap, now: &[Option<usize>]) {
    let (key, value) = swap.written(now);
    let other = if key == LOOK { LOOKS } else { LOOK };
    write(
        world,
        log,
        ObjectRef::Thing(h),
        vec![(key, value), (other, None)],
    );
}

fn truthy(props: &Map, key: &str, default: bool) -> bool {
    props.get(key).map_or(default, Value::truthy)
}

/// Each LogicSwap that is to begins with a look, before anything is made of
/// the map: what is not picked costs nothing. `stores`: what the LogicStates
/// begin with.
pub(crate) fn start(world: &mut World, log: &mut WriteLog, stores: &KeptStores) {
    let swaps = all(world);
    if swaps.is_empty() {
        return;
    }
    let seed = world.play_roll;
    let seed = seed.unwrap_or_else(|| world.seeding.seed(crate::hd_sky::map_seed(world)));
    let groups = world.level_value("visgroups").map(visgroups_from_json);
    let groups = groups.unwrap_or_default();
    let mut states: Option<EntityIndex> = None;
    for h in swaps {
        let Some(props) = props(world, ObjectRef::Thing(h)) else {
            continue;
        };
        if truthy(props, "disabled", false) || !truthy(props, "on_play", true) {
            continue;
        }
        let swap = Swap::of(props);
        let slots = slots(world, &groups, &swap);
        let count = slots.len().max(1);
        let kept = || stores.clone();
        let now = begins(world, &swap, count, seed, props, &mut states, &kept);
        apply(world, log, &swap, &slots, &now, Some(&groups));
        note(world, log, h, &swap, &now);
    }
}

/// `OnSwapped`, and where all have one look that look's own output.
fn say(io: &mut IoManager, host: &mut Host<'_>, h: Handle, swap: &Swap, now: &[Option<usize>]) {
    if now.iter().all(Option::is_none) {
        return;
    }
    let e = host.thing_ref(h);
    match now.first().copied().flatten() {
        Some(look) if swap.pick == Pick::One => {
            let name = swap.looks[look].name.clone();
            io.fire_output(host, e, "OnSwapped", Some(&name), None);
            io.fire_output(host, e, &output_of(look), Some(&name), None);
        }
        _ => io.fire_output(host, e, "OnSwapped", None, None),
    }
}

/// The LogicSwaps say what look Play has begun with.
pub(crate) fn say_what_began(io: &mut IoManager, host: &mut Host<'_>) {
    for h in all(host.world) {
        let Some(props) = props(host.world, ObjectRef::Thing(h)) else {
            continue;
        };
        if !props.contains_key(LOOK) && !props.contains_key(LOOKS) {
            continue;
        }
        let swap = Swap::of(props);
        let many = props
            .get(LOOKS)
            .and_then(Value::as_array)
            .map_or(1, |a| a.len());
        let now = swap.now(props, many);
        say(io, host, h, &swap, &now);
    }
}

impl Host<'_> {
    /// `Swap`, `SwapTo`, `Next`, `Restore`, `Enable`, `Disable`.
    pub(crate) fn swap_input(
        &mut self,
        io: &mut IoManager,
        target: EntityRef,
        input: &str,
        parameter: &str,
    ) -> Result<(), String> {
        let of = self.index.thing_handle(target);
        if matches!(input, "enable" | "disable") {
            set_authored_flag(self, target, "disabled", input == "disable");
            if let Some(h) = of.filter(|_| input == "disable") {
                self.swap_waits(h, None);
            }
            return Ok(());
        }
        let Some(h) = of else {
            return Ok(());
        };
        self.writes.flush(self.world);
        let Some(props) = props(self.world, ObjectRef::Thing(h)) else {
            return Ok(());
        };
        if input != "restore" && truthy(props, "disabled", false) {
            return Ok(());
        }
        let swap = Swap::of(props);
        let slots = slots(self.world, &self.index.visgroups, &swap);
        let count = slots.len().max(1);
        let was = swap.now(props, count);
        let chances = || swap.chances(|store, key| self.index.stored(store, key));
        let now = match input {
            "restore" => vec![None; count],
            "swapto" => match swap.named(parameter) {
                Some(look) => vec![Some(look); count],
                None => {
                    let name = props.get("name").map(py_str).unwrap_or_default();
                    let why = format!("LogicSwap '{name}' SwapTo: no look '{parameter}'");
                    fio_logic::manager::IoHost::log(self, "Error", &why);
                    return Ok(());
                }
            },
            "next" => {
                let chances = chances();
                was.iter().map(|l| swap.after(*l, &chances)).collect()
            }
            _ => {
                let chances = chances();
                swap.draw(count, &was, &chances, &mut io.random)
            }
        };
        // (Nothing can be picked: all stays as it is.)
        let none = |looks: &[Option<usize>]| looks.iter().all(Option::is_none);
        if none(&now) && input != "restore" {
            return Ok(());
        }
        if swap.unseen {
            self.swap_waits(h, Some(&now));
        } else if !none(&now) || !none(&was) {
            self.swap_now(io, h, &swap, &slots, &now);
        }
        Ok(())
    }

    /// The LogicSwap `h` gives its targets these looks once nobody sees it;
    /// none: it waits no more.
    fn swap_waits(&mut self, h: Handle, looks: Option<&[Option<usize>]>) {
        self.state.swaps_waiting.retain(|w| w.0 != h);
        if looks.is_some() {
            self.state.swaps_waiting.push((h, 0));
        }
        let own = props(self.world, ObjectRef::Thing(h));
        if looks.is_some() || own.is_some_and(|p| p.contains_key(WAITS)) {
            let to = vec![(WAITS, looks.map(numbers))];
            write(self.world, self.writes, ObjectRef::Thing(h), to);
        }
    }

    fn swap_now(
        &mut self,
        io: &mut IoManager,
        h: Handle,
        swap: &Swap,
        slots: &[Slot],
        now: &[Option<usize>],
    ) {
        let groups = Some(&self.index.visgroups[..]);
        let done = apply(self.world, self.writes, swap, slots, now, groups);
        note(self.world, self.writes, h, swap, now);
        self.state.things_touched = true;
        self.state.swapped.extend(done.models);
        for (o, is) in done.shown {
            match o {
                ObjectRef::Brush(_) => self.state.collision_dirty = true,
                ObjectRef::Thing(h) if is => self.state.bodies_woken.push(h),
                ObjectRef::Thing(_) => {}
            }
        }
        say(io, self, h, swap, now);
    }
}

/// Whether some LogicSwap of `world` goes by what players see: it wants
/// [`PlaySession::see_through_textures`].
pub fn ask_sight(world: &World) -> bool {
    let of = |h| props(world, ObjectRef::Thing(h));
    (all(world).into_iter().filter_map(of)).any(|p| truthy(p, "unseen", false))
}

/// A LogicSwap that waits looks whether it is seen every so many ticks.
const LOOK_EVERY: u64 = 6;

/// A file that a look may bring, by where it is looked for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum File {
    Model(String),
    /// Another texture for a model.
    Skin(String),
    /// Of a brush's face or a cable.
    Texture(String),
    Decal(String),
}

/// What the looks of each LogicSwap of `world` may bring, whatever is picked.
pub fn files(world: &World) -> Vec<(Handle, Vec<File>)> {
    let swaps = all(world);
    if swaps.is_empty() {
        return Vec::new();
    }
    let groups = world.level_value("visgroups").map(visgroups_from_json);
    let groups = groups.unwrap_or_default();
    let mut out = Vec::new();
    for h in swaps {
        let swap = props(world, ObjectRef::Thing(h)).map(Swap::of);
        let swap = swap.unwrap_or_default();
        let (models, textures) = swap.files();
        let mut kinds: Vec<&str> = Vec::new();
        for slot in slots(world, &groups, &swap) {
            if let Slot::Object(o) = slot {
                let kind = kind(world, o);
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
            }
        }
        let mut files = Vec::new();
        for kind in kinds {
            let (more, of): (_, fn(String) -> File) = match kind {
                "brush" | "pathnode" => (&textures, File::Texture),
                "decal" => (&textures, File::Decal),
                "prop" | "propphysics" => {
                    files.extend(models.iter().map(|m| File::Model(m.to_string())));
                    (&textures, File::Skin)
                }
                _ => continue,
            };
            files.extend(more.iter().map(|t| of(t.to_string())));
        }
        let mut seen = HashSet::new();
        files.retain(|f| seen.insert(f.clone()));
        out.push((h, files));
    }
    out
}

/// What the looks of `world` may give its props to collide as: read ahead,
/// as the props' own models are.
pub(crate) fn models_wanted(world: &World) -> Vec<Want> {
    let mut out = Vec::new();
    for h in all(world) {
        let Some(own) = props(world, ObjectRef::Thing(h)) else {
            continue;
        };
        let swap = Swap::of(own);
        let (models, _) = swap.files();
        if models.is_empty() {
            continue;
        }
        let groups = world.level_value("visgroups").map(visgroups_from_json);
        for slot in slots(world, &groups.unwrap_or_default(), &swap) {
            let Slot::Object(ObjectRef::Thing(h)) = slot else {
                continue;
            };
            let Some(r) = world.things.row(h) else {
                continue;
            };
            let Some(own) = Want::of(world.things.kinds[r], &world.things.props[r]) else {
                continue;
            };
            out.extend(models.iter().map(|m| Want {
                path: model_file_path(m),
                ..own.clone()
            }));
        }
    }
    out
}

type Box3 = ([f64; 3], [f64; 3]);

/// The box of a model with these `bounds` where the prop `rec` is.
fn world_box(rec: &Map, pos: [f64; 3], bounds: Option<&Box3>) -> Box3 {
    let scale = match rec.get("scale") {
        Some(v @ Value::Array(_)) => v.as_vec3(),
        Some(v) => v.as_f64().map(|s| [s; 3]),
        None => None,
    };
    let turn = rec.get("rotation").and_then(Value::as_vec3);
    model_world_box(bounds, pos, turn, scale.unwrap_or([1.0; 3]))
}

/// How deep two boxes (a middle and a size) are in one another, the least of
/// the three ways: none where they are apart.
fn depth(a: &Box3, b: &Box3) -> f64 {
    let way = |k: usize| (a.1[k] + b.1[k]) * 0.5 - (a.0[k] - b.0[k]).abs();
    way(0).min(way(1)).min(way(2)).max(0.0)
}

impl PlaySession {
    /// The LogicSwaps that wait for nobody to look: each changes all it has
    /// to at once, when no player sees any of it.
    pub(crate) fn swap_unseen(&mut self, world: &mut World) {
        let waiting = &self.gameplay.state.swaps_waiting;
        if waiting.is_empty() || !self.ticks.is_multiple_of(LOOK_EVERY) {
            return;
        }
        fio_prof::scope!("unseen swaps");
        let waiting = waiting.clone();
        self.write_log.flush(world);
        let eyes = self.all_eyes();
        for (h, last) in waiting {
            let own = props(world, ObjectRef::Thing(h));
            let swap = own.map(Swap::of).unwrap_or_default();
            let slots = slots(world, &self.index.visgroups, &swap);
            let looks = own.and_then(|p| swap.waits(p, slots.len().max(1)));
            if let Some(looks) = &looks {
                let log = &self.write_log;
                let made = |o: ObjectRef, k: &str| log.authored_value(world, o, k).cloned();
                let groups = Some(&self.index.visgroups[..]);
                let changes = plan(world, &made, &swap, &slots, looks, groups);
                // (What was seen last is looked at first.)
                let n = changes.len();
                let seen = (0..n).map(|i| (i + last) % n).find(|&i| {
                    let boxes = self.boxes_of(world, &changes[i]);
                    boxes.iter().any(|b| self.is_seen(world, &eyes, b))
                });
                if let Some(i) = seen {
                    let waiting = self.gameplay.state.swaps_waiting.iter_mut();
                    waiting.filter(|w| w.0 == h).for_each(|w| w.1 = i);
                    continue;
                }
            }
            let state = &mut self.gameplay.state;
            let mut host = Host::new(parts!(self, world), state);
            host.swap_waits(h, None);
            if let Some(looks) = looks {
                host.swap_now(&mut self.gameplay.io, h, &swap, &slots, &looks);
            }
        }
    }

    /// Where an object is, and will be with what `change` makes of it.
    fn boxes_of(&mut self, world: &World, (o, to): &Change) -> Vec<Bounds> {
        let whole = |c: [f64; 3], half: [f64; 3]| -> Bounds {
            std::array::from_fn(|k| match k {
                0..3 => c[k] - half[k],
                _ => c[k - 3] + half[k - 3],
            })
        };
        let h = match *o {
            ObjectRef::Brush(h) => {
                let movers = &self.gameplay.state.movers;
                return vec![crate::movers::brush_world_bounds(
                    world,
                    &self.solver,
                    movers,
                    h,
                )];
            }
            ObjectRef::Thing(h) => h,
        };
        let Some(r) = world.things.row(h) else {
            return Vec::new();
        };
        let (rec, at) = (&world.things.props[r], world.things.pos[r].to_array());
        let number = |k: &str, or: f64| rec.get(k).and_then(Value::as_f64).unwrap_or(or);
        match world.things.kinds[r] {
            Kind::Prop | Kind::PropPhysics => {
                let other = to.iter().find(|(k, _)| *k == MODEL);
                let models = [rec.get(MODEL), other.and_then(|(_, v)| v.as_ref())];
                let mut assets = Assets::new(&self.root);
                let mut of = |model: &Value| {
                    let file = model_file_path(&py_str(model));
                    let bounds = self.props.bounds.get(&mut assets, &file);
                    let (c, size) = world_box(rec, at, bounds.as_ref());
                    whole(c, size.map(|s| s * 0.5))
                };
                let mut out: Vec<Bounds> = models.into_iter().flatten().map(&mut of).collect();
                if out.is_empty() {
                    out.push(whole(at, [32.0; 3]));
                }
                out
            }
            Kind::Decal => {
                let wide = number("width", 128.0);
                let half = wide.max(number("height", wide)) * 0.5;
                vec![whole(at, [half.abs(); 3])]
            }
            // (A cable, all the way to the next; how far it hangs is not much.)
            Kind::PathNode => {
                let next = rec.get("next_node").map(py_str).unwrap_or_default();
                let next = (0..world.things.len())
                    .find(|&n| {
                        let p = &world.things.props[n];
                        let is = |k: &str| p.get(k).and_then(Value::as_str) == Some(&next);
                        !next.is_empty() && (is("id") || is("name"))
                    })
                    .map_or(at, |n| world.things.pos[n].to_array());
                let parts = 8;
                let along =
                    |i: usize, k: usize| at[k] + (next[k] - at[k]) * i as f64 / f64::from(parts);
                (0..parts as usize)
                    .map(|i| {
                        std::array::from_fn(|k| match k {
                            0..3 => along(i, k).min(along(i + 1, k)) - 8.0,
                            _ => along(i, k - 3).max(along(i + 1, k - 3)) + 8.0,
                        })
                    })
                    .collect()
            }
            _ => vec![whole(at, [32.0; 3])],
        }
    }

    /// What a LogicSwap gave another model collides as that. One that would
    /// have a player in it keeps the model it had.
    pub(crate) fn swap_models(&mut self, world: &mut World) {
        if self.gameplay.state.swapped.is_empty() {
            return;
        }
        fio_prof::scope!("swapped models");
        self.write_log.flush(world);
        let swapped = std::mem::take(&mut self.gameplay.state.swapped);
        let mut seen = HashSet::new();
        // (Of one that was swapped twice, what it had at first.)
        let swapped: Vec<_> = swapped
            .into_iter()
            .filter(|(h, _)| seen.insert(*h))
            .collect();
        let mut assets = Assets::new(&self.root);
        let there: Vec<Handle> = swapped
            .into_iter()
            .filter(|(h, was)| {
                let fits = self.fits(world, &mut assets, *h, was.as_ref());
                if !fits {
                    write(
                        world,
                        &mut self.write_log,
                        ObjectRef::Thing(*h),
                        vec![(MODEL, was.clone())],
                    );
                }
                fits
            })
            .map(|(h, _)| h)
            .collect();
        self.models_are_others(world, &mut assets, &there);
    }

    /// Whether no player who was out of `h` is in it with its model now.
    fn fits(&mut self, world: &World, assets: &mut Assets, h: Handle, was: Option<&Value>) -> bool {
        let Some(r) = world.things.row(h) else {
            return false;
        };
        let rec = &world.things.props[r];
        let solid = !truthy(rec, "no_collision", false) && !truthy(rec, "hidden", false);
        // (Of an authored size, it is as large as it was.)
        if !solid || world.physics_off || Want::of(world.things.kinds[r], rec).is_none() {
            return true;
        }
        let pos = world.things.pos[r].to_array();
        let bounds = &mut self.props.bounds;
        let mut of = |model: Option<&Value>| {
            let bounds = bounds.get(assets, &model_file_path(&model.map(py_str)?))?;
            Some(world_box(rec, pos, Some(&bounds)))
        };
        let (was, now) = (of(was), of(rec.get(MODEL)));
        let Some(now) = now else { return true };
        self.players.iter().all(|p| {
            let b = &p.body;
            let at = (
                b.pos.to_array().map(f64::from),
                [b.width, b.height, b.depth],
            );
            let before = was.as_ref().map_or(0.0, |was| depth(was, &at));
            // (Standing on it, a player is a little in it.)
            depth(&now, &at) <= before.max(1.0)
        })
    }

    /// The bodies and the scenery of `things`, made again of the models they
    /// have now, where they are now.
    fn models_are_others(&mut self, world: &mut World, assets: &mut Assets, things: &[Handle]) {
        if things.is_empty() || world.physics_off {
            return;
        }
        let off = self.models_are_off();
        if off {
            self.toggle_model_collision(world);
        }
        let mut gone = fio_world::fasthash::FastSet::default();
        let (mut boxes, mut meshes) = (Vec::new(), Vec::new());
        for &h in things {
            let Some(r) = world.things.row(h) else {
                continue;
            };
            if Want::of(world.things.kinds[r], &world.things.props[r]).is_none() {
                continue;
            }
            if self.props.is_waiting(h) {
                // Its body is made of what it is then.
                continue;
            }
            let had = self.props.row_of(h).map(|row| {
                let rows = &self.props.soma.rows;
                (rows.velocity[row], rows.spin[row], rows.awake[row])
            });
            if self.props.remove_thing(h) {
                for p in self.players.iter_mut() {
                    if p.hands.held == Some(ObjectRef::Thing(h)) {
                        self.pickups.forget_held(&mut p.hands);
                    }
                }
                let log = &mut self.write_log;
                let row = self.props.add_thing(world, &self.grid, log, assets, h);
                if let (Some(row), Some((velocity, spin, true))) = (row, had) {
                    let rows = &mut self.props.soma.rows;
                    rows.velocity[row] = velocity;
                    rows.spin[row] = spin;
                }
                continue;
            }
            let Some(index) = self.scenery.iter().position(|s| *s == h) else {
                continue;
            };
            // What turns or is carried goes on colliding as it did.
            let carried = &self.gameplay.state.groups.models.items;
            if carried.iter().any(|m| m.thing == h) {
                continue;
            }
            if let Some(a) = self.approach.as_mut() {
                a.forget(|i| i == index);
            }
            let (bounds, models) = (&mut self.props.bounds, &mut self.props.collision);
            let size = self.meshes.cell_size;
            let (b, m) = crate::model_collision::again(
                world,
                r,
                index,
                assets,
                bounds,
                models,
                &self.solver,
                size,
            );
            gone.insert(fio_physics::grid::scenery_handle(index));
            boxes.extend(b);
            meshes.extend(m);
        }
        if !gone.is_empty() {
            self.meshes.proxies.retain(|p| !gone.contains(&p.source));
            let shapes = meshes.iter().map(|m| (m.source, m.shape.clone()));
            let shapes = shapes.collect();
            self.meshes.extend(meshes);
            let carried = &mut self.gameplay.state.groups.models;
            carried.forget(|_| false, &self.meshes.proxies, 0);
            self.grid.replace_scenery(&gone, boxes, shapes);
            self.grid
                .populate(world, &self.gameplay.state.movers, &self.solver);
        }
        if off {
            self.toggle_model_collision(world);
        }
        let field = Some(&self.gameplay.state.gravity);
        self.props.soma.wake_floating(&self.grid, field, None);
    }

    /// Before a saved game is put back: this session's looks are not its.
    /// The models that all targets have.
    pub(crate) fn forget_swaps(&mut self, world: &mut World) -> Vec<(Handle, Option<Value>)> {
        let mut models = Vec::new();
        for h in all(world) {
            let o = ObjectRef::Thing(h);
            let Some(own) = props(world, o) else { continue };
            for slot in slots(world, &self.index.visgroups, &Swap::of(own)) {
                if let Slot::Object(o @ ObjectRef::Thing(h)) = slot {
                    let model = props(world, o).and_then(|p| p.get(MODEL));
                    models.push((h, model.cloned()));
                }
            }
            write(
                world,
                &mut self.write_log,
                o,
                vec![(LOOK, None), (LOOKS, None), (WAITS, None)],
            );
        }
        models
    }

    /// The saved game is back, and each LogicSwap with the looks it says.
    pub(crate) fn swap_as_saved(&mut self, world: &mut World, had: Vec<(Handle, Option<Value>)>) {
        let swaps = all(world);
        if swaps.is_empty() {
            return;
        }
        self.write_log.flush(world);
        let waits = |h: &Handle| props(world, ObjectRef::Thing(*h))?.get(WAITS);
        let waiting = swaps.iter().filter(|h| waits(h).is_some());
        self.gameplay.state.swaps_waiting = waiting.map(|h| (*h, 0)).collect();
        for h in swaps {
            let Some(own) = props(world, ObjectRef::Thing(h)) else {
                continue;
            };
            let swap = Swap::of(own);
            let slots = slots(world, &self.index.visgroups, &swap);
            let now = swap.now(own, slots.len().max(1));
            // (Who is there, the save has said.)
            apply(world, &mut self.write_log, &swap, &slots, &now, None);
        }
        let others: Vec<Handle> = had
            .into_iter()
            .filter(|(h, was)| {
                let now = props(world, ObjectRef::Thing(*h)).and_then(|p| p.get(MODEL));
                now != was.as_ref()
            })
            .map(|(h, _)| h)
            .collect();
        self.gameplay.state.swapped.clear();
        let mut assets = Assets::new(&self.root);
        self.models_are_others(world, &mut assets, &others);
    }
}

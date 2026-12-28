//! Sections: the parts of a map that are parked and brought back as one.
//!
//! A section is a box brush round a part of the map
//! (`fio_geometry::kinds::is_section`). What touches the box is of the
//! section: a brush whose own box overlaps it (a mover's by all of its
//! travel), a thing that stands in it. Where sections overlap, an object is
//! there while any one it is of is on; one of no section is always there.
//!
//! A section that is off parks what is of it beside the streaming
//! (`World::section_brushes`), so everything that reads whether an object is
//! there reads the two as one, and no record is written. Sections only take
//! away: what the streaming has away stays away in a section that is on.
//!
//! What stays whatever its section says: logic, what is only a place (nodes,
//! PlayerStarts), settings, the sections, and a trigger whose wires lead to a
//! section, or nobody could switch it on again.
//!
//! The objects of a section are found once, and again only for what the
//! World's journals say was written ([`Sections::sync`]). A map with no
//! section is one compare.

use std::collections::BTreeSet;

use fio_geometry::brush::{Solve, Solver};
use fio_geometry::kinds;
use fio_json::{Map, Value};
use fio_physics::travel::travel_range;
use fio_world::fasthash::FastMap;
use fio_world::journal::{Cursor, Drained, MOVED, SHAPE, STATE};
use fio_world::store::{brush_flags, Parked};
use fio_world::{Handle, Kind, ObjectRef, World};

mod play;

/// `[x0, y0, z0, x1, y1, z1]`.
pub type Bounds = [f64; 6];

/// Two brushes that only lie against each other do not overlap.
const AGAINST: f64 = 0.01;

/// The settings of a map, and what is told of nothing by its place (beside
/// the logic): never parked.
const STAYS: [&str; 7] = [
    crate::streaming::LEGACY_SWITCH_TYPE,
    "worldmanager",
    "gamestate",
    "globalscript",
    "questcontroller",
    "logickeyvaluestore",
    "shake",
];

/// One section, as the World has it now.
#[derive(Clone, Debug)]
pub struct Section {
    pub brush: Handle,
    pub bounds: Bounds,
    /// Its objects are there.
    pub on: bool,
    /// On only while a player is inside.
    pub auto: bool,
    members: BTreeSet<ObjectRef>,
    /// Whether a player was inside, or last had been, when the players were
    /// last looked at.
    wanted: Option<bool>,
}

impl Section {
    /// What is of it, brushes first.
    pub fn members(&self) -> impl ExactSizeIterator<Item = ObjectRef> + '_ {
        self.members.iter().copied()
    }
}

/// The sections an object is of, by their places in the list.
#[derive(Clone, Debug)]
struct Member {
    who: Handle,
    of: Vec<u32>,
}

/// Where a player (or a cutscene's camera) was when last looked at, and the
/// automatic sections it is inside, or last was.
#[derive(Clone, Debug)]
struct Viewer {
    id: u32,
    at: Bounds,
    inside: Vec<u32>,
}

/// The sections of one World. See the module docs.
#[derive(Clone, Debug, Default)]
pub struct Sections {
    /// (The numbers below are places in it. It is made anew when a section
    /// comes, goes or is reshaped.)
    list: Vec<Section>,
    /// By slot: brushes, things.
    of: [FastMap<u32, Member>; 2],
    /// The boxes of brushes that are worked out, by slot, with the revision
    /// of the record.
    boxes: FastMap<u32, (Handle, u32, Bounds)>,
    /// The triggers in a section, wired to one or not.
    triggers: BTreeSet<ObjectRef>,
    viewers: Vec<Viewer>,
    /// Where the portals near them lead.
    seen: Vec<[f64; 3]>,
    cursors: Option<(Cursor, Cursor)>,
    /// Play's: each begins as its brush says, and the wires are those there
    /// were at the start.
    play: bool,
    /// Something was parked or brought back since [`Sections::take_switched`].
    switched: bool,
    /// What was, in Play, until the session has seen to it.
    passed: Vec<ObjectRef>,
    /// In Play: each solid model's thing and the place of its proxy among the
    /// session's scenery, by thing, and how many of these there were.
    models: Vec<(Handle, u32)>,
    models_of: usize,
}

impl Sections {
    /// The map's sections as they are when Play starts, each on or off as its
    /// brush says. Nothing is parked before [`Sections::apply`].
    pub fn new(world: &World) -> Sections {
        Sections::new_with(world, &Solve)
    }

    /// [`Sections::new`], the brushes' shapes asked of `solver`: one that has
    /// solved them already (Play's, at its start) is not made to again.
    fn new_with(world: &World, solver: &dyn Solver) -> Sections {
        let mut s = Sections {
            play: true,
            ..Sections::default()
        };
        s.read(world, solver);
        s
    }

    /// Play's, following `world` from now on; `None`: the map has none.
    pub fn start(world: &mut World, solver: &dyn Solver) -> Option<Sections> {
        if world.brushes.sections() == 0 {
            return None;
        }
        let mut s = Sections::new_with(world, solver);
        s.subscribe(world);
        Some(s)
    }

    /// The editor's: every section is shown until it is hidden there
    /// ([`Sections::set`]), whatever it is when Play starts.
    pub fn for_editor(world: &World) -> Sections {
        let mut s = Sections::default();
        s.read(world, &Solve);
        s
    }

    /// The map has none.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The sections, in the order they were found.
    pub fn iter(&self) -> impl Iterator<Item = &Section> {
        self.list.iter()
    }

    /// The section whose brush is `h`.
    pub fn get(&self, h: Handle) -> Option<&Section> {
        self.iter().find(|s| s.brush == h)
    }

    /// Whether the section is on (`None`: there is none).
    pub fn is_on(&self, h: Handle) -> Option<bool> {
        self.get(h).map(|s| s.on)
    }

    /// The brushes of the sections `o` is of.
    pub fn sections_of(&self, o: ObjectRef) -> impl Iterator<Item = Handle> + '_ {
        let (kind, h) = split(o);
        let member = self.of[kind].get(&h.slot).filter(|m| m.who == h);
        let places = member.map_or(&[][..], |m| &m.of);
        places.iter().map(|&i| self.list[i as usize].brush)
    }

    /// Switch a section on or off: its objects are parked or brought back,
    /// but for those another section that is on has too. Costs what is of it.
    /// Returns whether that was a change.
    pub fn set(&mut self, world: &mut World, section: Handle, on: bool) -> bool {
        let found = (self.list.iter()).position(|s| s.brush == section && s.on != on);
        let Some(i) = found else {
            return false;
        };
        self.list[i].on = on;
        self.put_all_of(world, i);
        true
    }

    /// Park and bring back everything as the sections are now.
    pub fn apply(&mut self, world: &mut World) {
        for i in 0..self.list.len() {
            self.put_all_of(world, i);
        }
    }

    fn put_all_of(&mut self, world: &mut World, i: usize) {
        let members = std::mem::take(&mut self.list[i].members);
        self.put(world, members.iter().copied());
        self.list[i].members = members;
    }

    /// Everything is as if there were no sections.
    pub fn release(&mut self, world: &mut World) {
        world.unpark_sections();
        self.unsubscribe(world);
        *self = Sections {
            play: self.play,
            ..Sections::default()
        };
    }

    /// Whether anything was parked or brought back since this was last asked.
    pub fn take_switched(&mut self) -> bool {
        std::mem::take(&mut self.switched)
    }

    /// Follow what was written to the World since the last call: an object
    /// that came, moved or changed is filed again, and parked or brought back
    /// by where it is now; a section that was drawn, reshaped or taken away
    /// has its objects found again. Returns whether anything was parked or
    /// brought back.
    pub fn sync(&mut self, world: &mut World) -> bool {
        if world.brushes.sections() == 0 && self.is_empty() {
            self.unsubscribe(world);
            return false;
        }
        if self.cursors.is_none_or(|c| !world.owns_brush_cursor(c.0)) {
            self.subscribe(world);
            return self.read_again(world);
        }
        let Some((brushes, things)) = self.cursors else {
            return false;
        };
        let (brushes, things) = (world.drain_brushes(brushes), world.drain_things(things));
        let (Drained::Rows(brushes), Drained::Rows(things)) = (brushes, things) else {
            return self.read_again(world);
        };
        let mut rewired = false;
        for &(slot, _) in &brushes {
            match self.section_written(world, slot) {
                Written::Redrawn => return self.read_again(world),
                Written::Section => rewired = true,
                Written::Other => {}
            }
        }
        let mut changed = false;
        for (kind, rows) in [(0, &brushes), (1, &things)] {
            fio_prof::tally::rows(rows.len());
            for &(slot, flags) in rows {
                let o = now_in(world, kind, slot);
                rewired |= !self.play && flags & STATE != 0 && is_wiring(world, o);
                self.file(world, &Solve, kind, slot, o);
                changed |= self.put(world, o);
            }
        }
        if rewired && !self.play {
            for o in self.triggers.clone() {
                let (kind, h) = split(o);
                let o = now_in(world, kind, h.slot);
                self.file(world, &Solve, kind, h.slot, o);
                changed |= self.put(world, o);
            }
        }
        changed
    }

    /// Everything read from the World again, and what is of no section any
    /// more brought back.
    fn read_again(&mut self, world: &mut World) -> bool {
        let off = self.list.iter().filter(|s| !s.on);
        let before: BTreeSet<ObjectRef> = off.flat_map(Section::members).collect();
        self.read(world, &Solve);
        let was = std::mem::take(&mut self.switched);
        self.put(world, before);
        self.apply(world);
        let changed = self.switched;
        self.switched |= was;
        changed
    }

    /// The players (each a number of its own, and its box) and where they
    /// are: an automatic section one of them is inside is to be on, and one
    /// nobody is in is not. Who is in none leaves those they were last in.
    /// Those of the places `seen` through a portal are on as well.
    /// The sections to be switched, those to come on first; looks at the
    /// automatic sections alone, and only when a player has moved.
    pub fn wanted(&mut self, players: &[(u32, Bounds)], seen: &[[f64; 3]]) -> Vec<(Handle, bool)> {
        let same = |(v, p): (&Viewer, &(u32, Bounds))| (v.id, v.at) == *p;
        let settled = !self.list.iter().any(|s| s.auto && s.wanted.is_none());
        if settled
            && self.seen == seen
            && self.viewers.len() == players.len()
            && self.viewers.iter().zip(players).all(same)
        {
            return Vec::new();
        }
        let autos = || (0u32..).zip(&self.list).filter(|(_, s)| s.auto);
        if players.is_empty() || autos().next().is_none() {
            return Vec::new();
        }
        let viewers: Vec<Viewer> = players
            .iter()
            .map(|&(id, at)| {
                fio_prof::tally::rows(autos().count());
                let mut inside: Vec<u32> = autos()
                    .filter(|(_, s)| meets(&s.bounds, &at, 0.0))
                    .map(|(i, _)| i)
                    .collect();
                if inside.is_empty() {
                    inside = match self.viewers.iter().find(|v| v.id == id) {
                        Some(v) => v.inside.clone(),
                        None => autos().filter(|(_, s)| s.on).map(|(i, _)| i).collect(),
                    };
                }
                Viewer { id, at, inside }
            })
            .collect();
        let through = |s: &Section| {
            let at = |p: &[f64; 3]| [p[0], p[1], p[2], p[0], p[1], p[2]];
            seen.iter().any(|p| meets(&s.bounds, &at(p), 0.0))
        };
        let mut out = Vec::new();
        for (i, s) in (0u32..).zip(&mut self.list).filter(|(_, s)| s.auto) {
            let wanted = viewers.iter().any(|v| v.inside.contains(&i)) || through(s);
            if s.wanted.replace(wanted) != Some(wanted) && s.on != wanted {
                out.push((s.brush, wanted));
            }
        }
        self.viewers = viewers;
        self.seen.clear();
        self.seen.extend_from_slice(seen);
        out.sort_by_key(|&(_, on)| !on);
        out
    }

    /// Whether a portal so far away (squared) that leads to `there` shows it
    /// to who sees `reach` far: one that did goes on until it is a little
    /// farther.
    pub(crate) fn shows(&self, there: [f64; 3], away: f64, reach: f64) -> bool {
        away <= reach * reach
            || (away <= fio_math::det::powi(reach * 1.125, 2) && self.seen.contains(&there))
    }

    /// The players are somewhere else than they walked to (a saved game):
    /// where each was last is forgotten.
    pub fn forget_players(&mut self) {
        self.viewers.clear();
        self.seen.clear();
        for s in &mut self.list {
            s.wanted = None;
        }
    }

    fn subscribe(&mut self, world: &mut World) {
        self.cursors = Some((
            world.subscribe_brushes(MOVED | STATE | SHAPE),
            world.subscribe_things(MOVED | STATE),
        ));
    }

    fn unsubscribe(&mut self, world: &mut World) {
        if let Some((brushes, things)) = self.cursors.take() {
            world.unsubscribe_brushes(brushes);
            world.unsubscribe_things(things);
        }
    }

    /// Everything read from the World; a section that was there is on or off
    /// as it was.
    fn read(&mut self, world: &World, solver: &dyn Solver) {
        let b = &world.brushes;
        let was = std::mem::take(&mut self.list);
        // (By their brush; their places here may be other ones now.)
        let viewers = std::mem::take(&mut self.viewers);
        let known = |h: Handle| was.iter().find(|s| s.brush == h);
        for r in (0..b.len()).filter(|&r| b.flags[r] & brush_flags::SECTION != 0) {
            let (h, rec) = (b.handle(r), &b.records[r]);
            let bounds = self.bounds_of(world, r, solver);
            let old = known(h);
            self.list.push(Section {
                brush: h,
                bounds,
                on: old.map_or(!self.play || kinds::section_on(rec), |s| s.on),
                auto: kinds::section_auto(rec),
                members: BTreeSet::new(),
                wanted: old.and_then(|s| s.wanted),
            });
        }
        let place = |i: &u32| {
            let h = was[*i as usize].brush;
            let now = self.list.iter().position(|s| s.brush == h)?;
            Some(now as u32)
        };
        let viewers = viewers.into_iter().map(|v| Viewer {
            inside: v.inside.iter().filter_map(place).collect(),
            ..v
        });
        self.viewers = viewers.collect();
        self.of = Default::default();
        self.triggers.clear();
        if self.list.is_empty() {
            self.boxes = FastMap::default();
            return;
        }
        fio_prof::tally::rows(b.len() + world.things.len());
        for r in 0..b.len() {
            let h = b.handle(r);
            self.file(world, solver, 0, h.slot, Some(ObjectRef::Brush(h)));
        }
        for r in 0..world.things.len() {
            let h = world.things.handle(r);
            self.file(world, solver, 1, h.slot, Some(ObjectRef::Thing(h)));
        }
    }

    /// The brush in `slot` was written: what that is to the sections.
    fn section_written(&mut self, world: &World, slot: u32) -> Written {
        let b = &world.brushes;
        let row = b.slot_row(slot);
        let is = row.filter(|&r| b.flags[r] & brush_flags::SECTION != 0);
        let here = self.list.iter().position(|s| s.brush.slot == slot);
        let (r, i) = match (is, here) {
            (Some(r), Some(i)) => (r, i),
            (None, None) => return Written::Other,
            _ => return Written::Redrawn,
        };
        let bounds = self.bounds_of(world, r, &Solve);
        let s = &mut self.list[i];
        if s.brush != b.handle(r) || s.bounds != bounds {
            return Written::Redrawn;
        }
        let auto = kinds::section_auto(&b.records[r]);
        if std::mem::replace(&mut s.auto, auto) != auto {
            s.wanted = None;
        }
        Written::Section
    }

    /// What was in `slot` is `o` now: the sections it is of.
    fn file(
        &mut self,
        world: &World,
        solver: &dyn Solver,
        kind: usize,
        slot: u32,
        o: Option<ObjectRef>,
    ) {
        let of = o.map_or(Vec::new(), |o| self.touched(world, solver, o));
        let was = self.of[kind].remove(&slot);
        if let Some(was) = was {
            let gone = object(kind, was.who);
            let stays = o == Some(gone);
            for &i in was.of.iter().filter(|i| !stays || !of.contains(i)) {
                self.list[i as usize].members.remove(&gone);
            }
            if !stays {
                self.triggers.remove(&gone);
            }
        }
        let Some(o) = o.filter(|_| !of.is_empty()) else {
            return;
        };
        for &i in &of {
            self.list[i as usize].members.insert(o);
        }
        self.of[kind].insert(
            slot,
            Member {
                who: split(o).1,
                of,
            },
        );
    }

    /// The places of the sections `o` is of.
    fn touched(&mut self, world: &World, solver: &dyn Solver, o: ObjectRef) -> Vec<u32> {
        let (bounds, against, trigger) = match o {
            ObjectRef::Brush(h) => {
                let Some(r) = world.brushes.row(h) else {
                    return Vec::new();
                };
                let flags = world.brushes.flags[r];
                if flags & brush_flags::SECTION != 0 {
                    return Vec::new();
                }
                let trigger = flags & brush_flags::TRIGGER != 0;
                (self.bounds_of(world, r, solver), AGAINST, trigger)
            }
            ObjectRef::Thing(h) => {
                let Some(r) = world.things.row(h).filter(|&r| !stays(world, r)) else {
                    return Vec::new();
                };
                let [x, y, z] = world.things.pos[r].to_array();
                let trigger = &*world.things.kind[r] == "trigger";
                ([x, y, z, x, y, z], 0.0, trigger)
            }
        };
        let of: Vec<u32> = (0u32..)
            .zip(&self.list)
            .filter(|(_, s)| meets(&s.bounds, &bounds, against))
            .map(|(i, _)| i)
            .collect();
        if !trigger || of.is_empty() {
            self.triggers.remove(&o);
            return of;
        }
        self.triggers.insert(o);
        match leads_to_a_section(world, o) {
            true => Vec::new(),
            false => of,
        }
    }

    /// Where a brush is: a mover or a door, anywhere its travel takes it.
    fn bounds_of(&mut self, world: &World, r: usize, solver: &dyn Solver) -> Bounds {
        use brush_flags::{ANGLED, DOOR, MOVER};
        let b = &world.brushes;
        if b.flags[r] & (ANGLED | DOOR | MOVER) == 0 {
            let (at, half) = (b.pos[r].to_array(), b.size[r].to_array());
            let half = half.map(|v| v.abs() * 0.5);
            return around(at, at, half);
        }
        let (h, revision) = (b.handle(r), b.revision[r]);
        // (A record that is on the disk is as it was when it was read.)
        let known = self.boxes.get(&h.slot).filter(|k| k.0 == h);
        if let Some(k) = known.filter(|k| k.1 == revision || b.is_away(r)) {
            return k.2;
        }
        let rec = &b.records[r];
        let bounds = match b.flags[r] & (DOOR | MOVER) == 0 {
            true => fio_geometry::placement::authored_bounds(rec, solver),
            false => {
                let t = travel_range(rec, solver);
                around(t.lo, t.hi, t.reach)
            }
        };
        self.boxes.insert(h.slot, (h, revision, bounds));
        bounds
    }

    /// Each of `of` parked or there, as its sections are. Returns whether
    /// that changed any.
    fn put(&mut self, world: &mut World, of: impl IntoIterator<Item = ObjectRef>) -> bool {
        let (mut looked, before) = (0, self.switched);
        self.switched = false;
        for o in of {
            looked += 1;
            let (kind, h) = split(o);
            let member = self.of[kind].get(&h.slot).filter(|m| m.who == h);
            let on = |i: &u32| self.list[*i as usize].on;
            let off = member.is_some_and(|m| !m.of.iter().any(on));
            match o {
                ObjectRef::Brush(h) => {
                    let row = world.brushes.row(h);
                    if let Some(r) = row.filter(|&r| world.brushes.is_section_off(r) != off) {
                        world.section_brushes([r], off);
                        self.switched = true;
                        self.passed.extend(self.play.then_some(o));
                    }
                }
                ObjectRef::Thing(h) => {
                    let row = world.things.row(h);
                    let Some(r) = row.filter(|&r| world.things.is_section_off(r) != off) else {
                        continue;
                    };
                    let how = match (off, world.things.kinds[r]) {
                        (false, _) => Parked::No,
                        (true, Kind::Light) => Parked::Light,
                        (true, _) => Parked::Thing,
                    };
                    world.section_things([r], how);
                    self.switched = true;
                    self.passed.extend(self.play.then_some(o));
                }
            }
        }
        fio_prof::tally::rows(looked);
        let changed = self.switched;
        self.switched |= before;
        changed
    }
}

/// What a brush that was written is to the sections.
enum Written {
    Other,
    /// One of them, where it was and as large.
    Section,
    /// One came, went or is another size.
    Redrawn,
}

fn split(o: ObjectRef) -> (usize, Handle) {
    match o {
        ObjectRef::Brush(h) => (0, h),
        ObjectRef::Thing(h) => (1, h),
    }
}

fn object(kind: usize, h: Handle) -> ObjectRef {
    match kind {
        0 => ObjectRef::Brush(h),
        _ => ObjectRef::Thing(h),
    }
}

fn now_in(world: &World, kind: usize, slot: u32) -> Option<ObjectRef> {
    let (b, t) = (&world.brushes, &world.things);
    let h = match kind {
        0 => b.slot_row(slot).map(|r| b.handle(r)),
        _ => t.slot_row(slot).map(|r| t.handle(r)),
    };
    h.map(|h| object(kind, h))
}

fn around(lo: [f64; 3], hi: [f64; 3], half: [f64; 3]) -> Bounds {
    std::array::from_fn(|k| match k < 3 {
        true => lo[k] - half[k],
        false => hi[k - 3] + half[k - 3],
    })
}

fn meets(a: &Bounds, b: &Bounds, against: f64) -> bool {
    (0..3).all(|k| a[k] + against <= b[k + 3] && b[k] + against <= a[k + 3])
}

/// Whether the thing in row `r` is there whatever its section says.
fn stays(world: &World, r: usize) -> bool {
    use Kind::*;
    let t = &world.things;
    match t.kinds[r] {
        PathNode | PlayerStart | BigWorld | Goal | LogicState | LogicRelay | LogicGate
        | LogicTimer | LogicSpawner | LogicCommand | LogicCamera | LogicDice | LogicSwap => true,
        Other => t.kind[r].starts_with("logic") || STAYS.contains(&&*t.kind[r]),
        // A cutscene's own actors are its to show.
        _ => t.props[r]
            .get("_cutscene_temporary")
            .is_some_and(Value::truthy),
    }
}

/// Whether a write to `o` can lead a trigger's wires elsewhere.
fn is_wiring(world: &World, o: Option<ObjectRef>) -> bool {
    match o {
        Some(ObjectRef::Thing(h)) => world.things.row(h).is_some_and(|r| stays(world, r)),
        Some(ObjectRef::Brush(_)) => false,
        None => true,
    }
}

/// Whether the wires of `from` lead to a section, by any logic between.
fn leads_to_a_section(world: &World, from: ObjectRef) -> bool {
    let (b, t) = (&world.brushes, &world.things);
    let mut seen = vec![from];
    let mut next = 0;
    while let Some(&o) = seen.get(next) {
        next += 1;
        let wires = match o {
            ObjectRef::Brush(h) => {
                let rec = b.record(h);
                rec.and_then(|r| r.get("io_connections")?.as_array())
            }
            ObjectRef::Thing(h) => t.row(h).map(|r| &t.io[r]),
        };
        for wire in wires.into_iter().flatten().filter_map(Value::as_object) {
            for aim in aims(world, wire) {
                match aim {
                    ObjectRef::Brush(h) => {
                        let row = b.row(h);
                        if row.is_some_and(|r| b.flags[r] & brush_flags::SECTION != 0) {
                            return true;
                        }
                    }
                    ObjectRef::Thing(h) => {
                        let logic = t.row(h).is_some_and(|r| stays(world, r));
                        if logic && !seen.contains(&aim) {
                            seen.push(aim);
                        }
                    }
                }
            }
        }
    }
    false
}

/// What a connection goes to: the object with its UUID, or those of its
/// target's name, or in the group of that name.
fn aims(world: &World, wire: &Map) -> Vec<ObjectRef> {
    let text = |k: &str| wire.get(k).and_then(Value::as_str).unwrap_or("").trim();
    if let Some(o) = world.lookup_id(text("target_id")) {
        return vec![o];
    }
    let name = text("target");
    if name.is_empty() {
        return Vec::new();
    }
    let (b, t) = (&world.brushes, &world.things);
    let brushes = b.named(name).into_iter().chain(b.grouped(name));
    let things = t.named(name).into_iter().chain(t.grouped(name));
    brushes
        .map(|r| ObjectRef::Brush(b.handle(r)))
        .chain(things.map(|r| ObjectRef::Thing(t.handle(r))))
        .collect()
}

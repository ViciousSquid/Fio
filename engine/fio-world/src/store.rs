//! Brush and entity stores: authored records plus packed hot columns.
//!
//! The authored record (`fio_json::Map`) is the source of truth for anything a
//! map file carries — that is what makes load/save lossless for keys this
//! build does not understand. The hot columns are a *derived* projection of
//! the fields the engine reads every tick (position, size, flags), kept in
//! step by [`BrushStore::set`] / [`ThingStore::set`], the only write paths.

use crate::fasthash::FastMap;
use crate::filed::Filed;
use crate::journal::{Journal, MOVED, STATE, VISIBILITY};
use crate::kind::Kind;
use crate::reach::{hold, in_world, into_world};
use crate::slots::{place_last, take_rows, Handle, Slots};
use crate::spatial::{NO_TIER, TIER_DORMANT};
use fio_json::{Key, Map, Value};
use fio_math::DVec3;

/// What a switch the streaming has thrown reads as.
static TRUE: Value = Value::Bool(true);

/// Brush flags mirrored from the record for per-tick filtering.
pub mod brush_flags {
    pub const HIDDEN: u16 = 1 << 0;
    pub const DISABLED: u16 = 1 << 1;
    pub const TRIGGER: u16 = 1 << 2;
    pub const WATER: u16 = 1 << 3;
    pub const ANGLED: u16 = 1 << 4; // has `geometry`
    pub const MOVER: u16 = 1 << 5;
    pub const DOOR: u16 = 1 << 6;
    pub const PATCH: u16 = 1 << 7;
    /// The streaming has parked it: [`HIDDEN`], whatever its record says.
    pub const PARKED: u16 = 1 << 8;
    /// Its record says `hidden`.
    pub const HIDDEN_ITSELF: u16 = 1 << 9;
    /// Its record says `lock`.
    pub const LOCKED: u16 = 1 << 10;
    /// A piece of a model's collision being edited (`collision_of`).
    pub const PIECE: u16 = 1 << 11;
    /// It is a section: a box round a part of the map (`is_section`).
    pub const SECTION: u16 = 1 << 12;
    /// Its sections are all off: [`HIDDEN`] too, whatever its record and the
    /// streaming say.
    pub const SECTION_OFF: u16 = 1 << 13;
}

/// The word `rec` has under `key`, as it is filed: a text's, with no space
/// round a group's. A value that is no text is filed under [`ODD`].
fn word<'a>(rec: &'a Map, key: &str) -> &'a str {
    match rec.get(key) {
        Some(Value::Str(s)) if key == GROUP => s.trim(),
        Some(Value::Str(s)) => s,
        Some(v) if v.truthy() => ODD,
        _ => "",
    }
}

/// A look at one row's kind is this many times quicker than one entry of a
/// list of slots, sorted into rows (`editor_cost_loops`: 0.5 and 8 ns).
const LIST_PAYS: usize = 16;

/// The word a kind is filed under.
fn kind_word(kind: Kind) -> &'static str {
    kind.token().unwrap_or(ODD)
}

/// The key of an object's group (`brush_groups.GROUP_KEY`).
const GROUP: &str = "brush_group";
/// Where names and groups that are no text are filed, and kinds the engine
/// has no name for.
const ODD: &str = "\0";

fn flag(rec: &Map, key: &str) -> bool {
    rec.get(key).map(Value::truthy).unwrap_or(false)
}

/// [`BrushStore::flags`] of a record, not parked.
pub fn brush_flags_of(rec: &Map) -> u16 {
    use brush_flags::*;
    let mut f = 0;
    if flag(rec, "hidden") {
        f |= HIDDEN | HIDDEN_ITSELF;
    }
    if flag(rec, "lock") {
        f |= LOCKED;
    }
    if flag(rec, "collision_of") {
        f |= PIECE;
    }
    if flag(rec, "disabled") {
        f |= DISABLED;
    }
    if flag(rec, "is_trigger") {
        f |= TRIGGER;
    }
    if flag(rec, "is_water") {
        f |= WATER;
    }
    if rec.get("geometry").is_some_and(|g| g.as_object().is_some()) {
        f |= ANGLED;
    }
    if flag(rec, "is_mover") {
        f |= MOVER;
    }
    if flag(rec, "is_door") {
        f |= DOOR;
    }
    if rec.contains_key("patch") {
        f |= PATCH;
    }
    if flag(rec, "is_section") {
        f |= SECTION;
    }
    f
}

/// The keys [`brush_flags_of`] reads.
const FLAGGED: [&str; 11] = [
    "hidden",
    "lock",
    "collision_of",
    "disabled",
    "is_trigger",
    "is_water",
    "geometry",
    "is_mover",
    "is_door",
    "patch",
    "is_section",
];

/// Why a brush is parked: the streaming, its sections. Each writes its own.
const BRUSH_PARKED: u16 = brush_flags::PARKED | brush_flags::SECTION_OFF;

/// `flags`, parked by those of `parked` ([`BRUSH_PARKED`]).
fn brush_parked(flags: u16, parked: u16) -> u16 {
    use brush_flags::*;
    let f = flags & !(BRUSH_PARKED | HIDDEN) | parked;
    match f & (BRUSH_PARKED | HIDDEN_ITSELF) != 0 {
        true => f | HIDDEN,
        false => f,
    }
}

/// `flags` with the bits of `mark` set or not.
fn marked(flags: u16, mark: u16, on: bool) -> u16 {
    match on {
        true => flags | mark,
        false => flags & !mark,
    }
}

/// Which journal flags a write to `key` implies.
fn change_kind(key: &str) -> u8 {
    match key {
        "pos" => MOVED,
        "hidden" => STATE | VISIBILITY,
        "angle" => crate::journal::FACING,
        "rotation" => crate::journal::TURNED,
        // Still STATE too, so consumers watching only STATE keep seeing it.
        "size" | "geometry" | "patch" => STATE | crate::journal::SHAPE,
        _ => STATE,
    }
}

/// All brushes, packed. Row order is the authored order (save order).
#[derive(Debug, Default)]
pub struct BrushStore {
    pub(crate) slots: Slots,
    pub records: Vec<Map>,
    pub ids: Vec<Box<str>>,
    pub pos: Vec<DVec3>,
    /// The record's `size` (zero when absent, e.g. an angled brush whose size
    /// is derived from its planes; the geometry layer fills `size` then).
    pub size: Vec<DVec3>,
    /// `brush_flags`. `HIDDEN` is whether it is out of the running world:
    /// by its record, or parked. The record says only what the map (or the
    /// session) made of it, so whoever asks whether a brush is there asks
    /// here ([`BrushStore::hidden`]).
    pub flags: Vec<u16>,
    /// Bumped on every write of the record; caches key on
    /// `(handle, revision)`. Parking writes none.
    pub revision: Vec<u32>,
    /// The record is away (`World::page_out_brush`): `records[row]` is a
    /// stand-in, and the columns still say what the whole record says.
    pub(crate) away: Vec<bool>,
    names: Filed,
    groups: Filed,
    /// How many of them are sections, and how many are parked by theirs.
    sections: usize,
    section_off: usize,
}

impl BrushStore {
    /// How many of the brushes are sections (`is_section`).
    pub fn sections(&self) -> usize {
        self.sections
    }
    /// How many are parked by their sections.
    pub fn section_off(&self) -> usize {
        self.section_off
    }
    /// The one way a row's flags are written: the counts kept with them.
    fn reflag(&mut self, row: usize, now: u16) {
        use brush_flags::{SECTION, SECTION_OFF};
        let was = std::mem::replace(&mut self.flags[row], now);
        self.count(was, now, SECTION, SECTION_OFF);
    }
    fn count(&mut self, was: u16, now: u16, section: u16, off: u16) {
        let one = |f: u16, bit: u16| usize::from(f & bit != 0);
        self.sections = self.sections + one(now, section) - one(was, section);
        self.section_off = self.section_off + one(now, off) - one(was, off);
    }
    /// Its record says `hidden` ([`BrushStore::hidden`]: or it is parked).
    pub fn hidden_itself(&self, row: usize) -> bool {
        self.flags[row] & brush_flags::HIDDEN_ITSELF != 0
    }
    /// Its record says `lock`.
    pub fn locked(&self, row: usize) -> bool {
        self.flags[row] & brush_flags::LOCKED != 0
    }
    /// The rows named `name`, ascending.
    pub fn named(&self, name: &str) -> Vec<usize> {
        self.under(&self.names, "name", name)
    }
    /// The rows in the group `group`, ascending, and any whose group is no
    /// text: for the caller to look at.
    pub fn grouped(&self, group: &str) -> Vec<usize> {
        let mut rows = self.under(&self.groups, GROUP, group);
        rows.extend(self.under(&self.groups, GROUP, ODD));
        rows.sort_unstable();
        rows
    }
    /// The rows in any group, ascending.
    pub fn in_groups(&self) -> Vec<usize> {
        let all = self.records.iter().enumerate();
        let all = all.map(|(r, rec)| (self.slots.handle(r).slot, word(rec, GROUP)));
        self.rows_of(self.groups.any(all))
    }
    fn under(&self, filed: &Filed, key: &str, name: &str) -> Vec<usize> {
        let all = self.records.iter().enumerate();
        let all = all.map(|(r, rec)| (self.slots.handle(r).slot, word(rec, key)));
        self.rows_of(filed.under(name, all))
    }
    fn rows_of(&self, slots: impl Iterator<Item = u32>) -> Vec<usize> {
        let mut rows: Vec<usize> = slots.filter_map(|s| self.slot_row(s)).collect();
        rows.sort_unstable();
        rows
    }
    /// Row `r`'s words after a write.
    pub(crate) fn file(&mut self, r: usize) {
        let (slot, rec) = (self.slots.handle(r).slot, &self.records[r]);
        self.names.note(slot, || word(rec, "name"));
        self.groups.note(slot, || word(rec, GROUP));
    }
    /// Out of the running world: hidden by its record, or parked.
    pub fn hidden(&self, row: usize) -> bool {
        self.flags[row] & brush_flags::HIDDEN != 0
    }
    /// Switched off by the streaming, or by its sections.
    pub fn is_parked(&self, row: usize) -> bool {
        self.flags[row] & BRUSH_PARKED != 0
    }
    /// Switched off by the streaming, whatever its sections say.
    pub fn is_streamed_away(&self, row: usize) -> bool {
        self.flags[row] & brush_flags::PARKED != 0
    }
    /// Switched off by its sections, whatever the streaming says.
    pub fn is_section_off(&self, row: usize) -> bool {
        self.flags[row] & brush_flags::SECTION_OFF != 0
    }
    /// `key` of the brush in `row`, `hidden` as it is in the running world
    /// (see [`ThingStore::live_value`]).
    pub fn live_value(&self, row: usize, key: &str) -> Option<&Value> {
        if key == "hidden" && self.is_parked(row) {
            return Some(&TRUE);
        }
        self.records[row].get(key)
    }
    /// Park the brush in `row` for the reason `why` (a bit of
    /// [`BRUSH_PARKED`]), or take that reason away: a flag of its column. The
    /// journal is told when that hides or shows it.
    fn park_for(&mut self, row: usize, why: u16, parked: bool, journal: &mut Journal) {
        let was = self.flags[row];
        let now = brush_parked(was, marked(was & BRUSH_PARKED, why, parked));
        self.reflag(row, now);
        if (was ^ now) & brush_flags::HIDDEN != 0 {
            journal.record(self.slots.handle(row).slot, crate::journal::VISIBILITY);
        }
    }
    /// The streaming's word on it.
    pub(crate) fn park(&mut self, row: usize, parked: bool, journal: &mut Journal) {
        self.park_for(row, brush_flags::PARKED, parked, journal);
    }
    /// Its sections' word on it.
    pub(crate) fn section(&mut self, row: usize, off: bool, journal: &mut Journal) {
        self.park_for(row, brush_flags::SECTION_OFF, off, journal);
    }
    /// Whether the row's record is away, a stand-in in its place.
    pub fn is_away(&self, row: usize) -> bool {
        self.away[row]
    }
    pub fn len(&self) -> usize {
        self.records.len()
    }
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
    pub fn row(&self, h: Handle) -> Option<usize> {
        self.slots.row(h)
    }
    pub fn handle(&self, row: usize) -> Handle {
        self.slots.handle(row)
    }
    pub fn record(&self, h: Handle) -> Option<&Map> {
        self.row(h).map(|r| &self.records[r])
    }
    /// The live row of a journal slot (`None` once freed).
    pub fn slot_row(&self, slot: u32) -> Option<usize> {
        self.slots.row_of_slot(slot)
    }

    pub(crate) fn push(&mut self, mut record: Map, journal: &mut Journal) -> Handle {
        let h = self.slots.alloc();
        self.ids.push(
            record
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
        );
        self.pos.push(hold(&mut record, "pos", None));
        self.size.push(hold(&mut record, "size", None));
        self.flags.push(0);
        self.reflag(self.flags.len() - 1, brush_flags_of(&record));
        self.revision.push(0);
        self.away.push(false);
        self.records.push(record);
        self.file(self.records.len() - 1);
        journal.record(h.slot, STATE | MOVED);
        h
    }

    /// Take the brushes `hs` out, at `rows` ascending, the others' order
    /// kept: one pass over the columns, however many go. Their records, in
    /// the order of `rows`.
    pub(crate) fn remove_rows(
        &mut self,
        hs: &[Handle],
        rows: &[usize],
        journal: &mut Journal,
    ) -> Vec<Map> {
        for h in hs {
            self.names.note(h.slot, || "");
            self.groups.note(h.slot, || "");
        }
        rows.iter().for_each(|&r| self.reflag(r, 0));
        self.slots.free_rows(hs, rows);
        take_rows(&mut self.ids, rows);
        take_rows(&mut self.pos, rows);
        take_rows(&mut self.size, rows);
        take_rows(&mut self.flags, rows);
        take_rows(&mut self.revision, rows);
        take_rows(&mut self.away, rows);
        journal.record_many(hs.iter().map(|h| h.slot), STATE);
        take_rows(&mut self.records, rows)
    }

    /// The last rows, pushed in the order of `to`, each to its row there,
    /// the others' order kept (the inverse of [`BrushStore::remove_rows`]).
    pub(crate) fn place_last(&mut self, to: &[usize]) {
        self.slots.place_last(to);
        place_last(&mut self.records, to);
        place_last(&mut self.ids, to);
        place_last(&mut self.pos, to);
        place_last(&mut self.size, to);
        place_last(&mut self.flags, to);
        place_last(&mut self.revision, to);
        place_last(&mut self.away, to);
    }

    /// Write one authored field and keep the hot columns in step.
    pub(crate) fn set(
        &mut self,
        h: Handle,
        key: &str,
        value: Value,
        journal: &mut Journal,
    ) -> bool {
        let Some(r) = self.slots.row(h) else {
            return false;
        };
        debug_assert!(!self.away[r], "a write to a brush whose record is away");
        let rec = &mut self.records[r];
        rec.insert(key, value);
        self.refresh_key(r, key);
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, change_kind(key));
        true
    }

    pub(crate) fn remove_field(
        &mut self,
        h: Handle,
        key: &str,
        journal: &mut Journal,
    ) -> Option<Value> {
        let r = self.slots.row(h)?;
        debug_assert!(!self.away[r], "a write to a brush whose record is away");
        let old = self.records[r].remove(key);
        self.refresh_key(r, key);
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, change_kind(key));
        old
    }

    /// After the record at `h` was mutated in place (a caller holding
    /// `&mut records[row]`): re-derive the hot columns, bump the revision and
    /// journal `flags`.
    pub(crate) fn commit(&mut self, h: Handle, flags: u8, journal: &mut Journal) -> bool {
        let Some(r) = self.slots.row(h) else {
            return false;
        };
        self.refresh_row(r);
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, flags);
        true
    }

    /// [`BrushStore::commit`] where only `keys` were written.
    pub(crate) fn commit_keys(
        &mut self,
        h: Handle,
        keys: &[&str],
        flags: u8,
        journal: &mut Journal,
    ) -> bool {
        let Some(r) = self.slots.row(h) else {
            return false;
        };
        debug_assert!(!self.away[r], "a write to a brush whose record is away");
        keys.iter().for_each(|key| self.refresh_key(r, key));
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, flags);
        true
    }

    fn refresh_row(&mut self, r: usize) {
        debug_assert!(!self.away[r], "a write to a brush whose record is away");
        hold_id(&mut self.ids[r], &mut self.records[r]);
        self.hold_place(r);
        self.reflag(r, self.flags_now(r));
        self.file(r);
    }

    /// The flags after a write of the record in `r`, parked as it is.
    fn flags_now(&self, r: usize) -> u16 {
        brush_parked(
            brush_flags_of(&self.records[r]),
            self.flags[r] & BRUSH_PARKED,
        )
    }

    /// [`BrushStore::refresh_row`] after a write of `key` alone: no look at
    /// the record for what another key says.
    fn refresh_key(&mut self, r: usize, key: &str) {
        match key {
            "id" => hold_id(&mut self.ids[r], &mut self.records[r]),
            "pos" | "size" => self.hold_place(r),
            _ if FLAGGED.contains(&key) => {
                self.reflag(r, self.flags_now(r));
            }
            _ if key == "name" || key == GROUP => self.file(r),
            _ => {}
        }
    }

    /// Where the record puts row `r`; put out of the world, it stays where
    /// it was ([`crate::reach`]).
    pub(crate) fn hold_place(&mut self, r: usize) {
        let rec = &mut self.records[r];
        self.pos[r] = hold(rec, "pos", Some(self.pos[r]));
        self.size[r] = hold(rec, "size", Some(self.size[r]));
    }
}

/// An object's id is held here from when it first has one, and never changes
/// (`crate::ids`): connections, saves and streaming go by it. A write that
/// changed it in `rec`, or took it out, has it put back; every write to an
/// object, the editor's, a session's or an input's, ends here.
fn hold_id(held: &mut Box<str>, rec: &mut Map) {
    if held.is_empty() {
        mirror_str(held, rec.get("id"));
        return;
    }
    if rec.get("id").and_then(Value::as_str) != Some(held) {
        rec.insert("id", Value::Str(held.to_string()));
    }
}

/// Mirror a string property into its column, allocating only when it
/// changed (most commits change neither the id nor the name). Whether it did.
fn mirror_str(col: &mut Box<str>, v: Option<&Value>) -> bool {
    let now = v.and_then(Value::as_str).unwrap_or("");
    let changed = &**col != now;
    if changed {
        *col = now.into();
    }
    changed
}

/// Entity flags mirrored from properties.
pub mod thing_flags {
    pub const HIDDEN: u16 = 1 << 0;
    pub const DISABLED: u16 = 1 << 1;
    pub const IO_ENABLED: u16 = 1 << 2;
    /// The streaming has parked it: [`HIDDEN`], whatever its record says.
    pub const PARKED: u16 = 1 << 3;
    /// Parked as anything but a light is: [`DISABLED`] too.
    pub const PARKED_OFF: u16 = 1 << 4;
    /// Its record says `hidden`, `disabled`.
    pub const HIDDEN_ITSELF: u16 = 1 << 5;
    pub const DISABLED_ITSELF: u16 = 1 << 6;
    /// Its record says `lock`.
    pub const LOCKED: u16 = 1 << 7;
    /// Its sections are all off: [`HIDDEN`], whatever its record and the
    /// streaming say; and, of anything but a light, [`DISABLED`] too.
    pub const SECTION_OFF: u16 = 1 << 8;
    pub const SECTION_DISABLED: u16 = 1 << 9;
}

/// How the streaming, or its sections, have switched a thing off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parked {
    /// Not: it is live.
    No,
    /// A light: hidden.
    Light,
    /// Anything else: hidden and disabled.
    Thing,
}

/// [`ThingStore::flags`] of a thing's properties, not parked.
pub fn thing_flags_of(props: &Map) -> u16 {
    use thing_flags::*;
    let mut f = 0;
    if flag(props, "hidden") {
        f |= HIDDEN | HIDDEN_ITSELF;
    }
    if flag(props, "disabled") {
        f |= DISABLED | DISABLED_ITSELF;
    }
    if flag(props, "lock") {
        f |= LOCKED;
    }
    if props.get("io_enabled").map(Value::truthy).unwrap_or(true) {
        f |= IO_ENABLED;
    }
    f
}

/// Why a thing is parked: the streaming, its sections. Each writes its own.
const BY_STREAMING: [u16; 2] = [thing_flags::PARKED, thing_flags::PARKED_OFF];
const BY_SECTION: [u16; 2] = [thing_flags::SECTION_OFF, thing_flags::SECTION_DISABLED];
/// What parks it hides it, and what switches it off besides.
const PARK_HIDES: u16 = BY_STREAMING[0] | BY_SECTION[0];
const PARK_DISABLES: u16 = BY_STREAMING[1] | BY_SECTION[1];

/// `flags` with `HIDDEN` and `DISABLED` as the others have them.
fn thing_settled(flags: u16) -> u16 {
    use thing_flags::*;
    let mut f = flags & !(HIDDEN | DISABLED);
    if f & (PARK_HIDES | HIDDEN_ITSELF) != 0 {
        f |= HIDDEN;
    }
    if f & (PARK_DISABLES | DISABLED_ITSELF) != 0 {
        f |= DISABLED;
    }
    f
}

/// `flags`, parked by `why` as `parked` says.
fn thing_parked(flags: u16, [hides, disables]: [u16; 2], parked: Parked) -> u16 {
    let f = marked(flags, hides, parked != Parked::No);
    thing_settled(marked(f, disables, parked == Parked::Thing))
}

/// All entities ("things"), packed. A thing is `{type, pos, properties,
/// io_connections}` on disk; here `pos` is a column, `properties` is the
/// record, and the full original map record is kept for unresolved types.
#[derive(Debug, Default)]
pub struct ThingStore {
    pub(crate) slots: Slots,
    /// Normalised type token (`replace('_','').lower()`).
    pub kind: Vec<Box<str>>,
    /// The same as a number, for whoever goes over many of them.
    pub kinds: Vec<Kind>,
    /// The things of each, by the kind's token ([`ThingStore::of_kind`]).
    of_kinds: Filed,
    /// Counts the things that have been made another kind where they stand
    /// (the editor's Convert): with `World::thing_epoch`, whether a list of
    /// the things of one kind is still right.
    pub rekinded: u64,
    /// Counts the things given another name where they stand: with
    /// `World::thing_epoch`, whether what was found by name is still right.
    pub renamed: u64,
    pub pos: Vec<DVec3>,
    pub props: Vec<Map>,
    /// `io_connections` as authored (the logic crate parses them).
    pub io: Vec<Vec<Value>>,
    pub ids: Vec<Box<str>>,
    pub names: Vec<Box<str>>,
    /// `thing_flags`. `HIDDEN` and `DISABLED` are whether it is out of the
    /// running world, or off: by its record, or parked. The record says only
    /// what the map (or the session) made of it, so whoever asks whether a
    /// thing is there asks here ([`ThingStore::hidden`]).
    pub flags: Vec<u16>,
    /// The simulation tier the streaming has given it (`crate::spatial`):
    /// [`NO_TIER`] when none has; and DORMANT while its sections are off.
    pub tier: Vec<u8>,
    /// Of those parked by their sections, by slot: the tier they have from
    /// the streaming meanwhile. (A light has the one of its column.)
    tier_under: FastMap<u32, u8>,
    /// How many are parked by their sections.
    section_off: usize,
    /// Bumped on every write of the record; parking and tiers write none.
    pub revision: Vec<u32>,
    named: Filed,
    groups: Filed,
    /// The record's own layout: its keys in file order with `properties` /
    /// `io_connections` as placeholders, the authored `type` and `pos`
    /// spellings, and any extra keys. Used only to write the record back.
    pub shape: Vec<Map>,
    /// The properties and layout are away (`World::page_out_thing`):
    /// `props[row]` is a stand-in.
    pub(crate) away: Vec<bool>,
    /// What the writes since [`ThingStore::note`] replaced; `None`: nobody
    /// asked.
    notes: Option<Vec<Note>>,
}

/// What one write of a thing replaced ([`ThingStore::note`]).
#[derive(Clone, Debug)]
pub struct Note {
    pub thing: Handle,
    pub was: Was,
}

#[derive(Clone, Debug)]
pub enum Was {
    /// A property: its value (`None`: it had none), and, where the write added
    /// or removed it, the record's keys before that.
    Value(Key, Option<Value>, Option<Vec<Key>>),
    Pos(DVec3),
}

pub fn type_token(t: &str) -> String {
    t.replace('_', "").to_lowercase()
}

impl ThingStore {
    /// Its record says `hidden` ([`ThingStore::hidden`]: or it is parked).
    pub fn hidden_itself(&self, row: usize) -> bool {
        self.flags[row] & thing_flags::HIDDEN_ITSELF != 0
    }
    /// Its record says `lock`.
    pub fn locked(&self, row: usize) -> bool {
        self.flags[row] & thing_flags::LOCKED != 0
    }
    /// The rows named `name`, ascending.
    pub fn named(&self, name: &str) -> Vec<usize> {
        self.under(&self.named, "name", name)
    }
    /// The rows in the group `group`, ascending, and any whose group is no
    /// text: for the caller to look at.
    pub fn grouped(&self, group: &str) -> Vec<usize> {
        let mut rows = self.under(&self.groups, GROUP, group);
        rows.extend(self.under(&self.groups, GROUP, ODD));
        rows.sort_unstable();
        rows
    }
    /// The rows in any group, ascending.
    pub fn in_groups(&self) -> Vec<usize> {
        let all = self.props.iter().enumerate();
        let all = all.map(|(r, rec)| (self.slots.handle(r).slot, word(rec, GROUP)));
        self.rows_of(self.groups.any(all))
    }
    fn under(&self, filed: &Filed, key: &str, name: &str) -> Vec<usize> {
        let all = self.props.iter().enumerate();
        let all = all.map(|(r, rec)| (self.slots.handle(r).slot, word(rec, key)));
        self.rows_of(filed.under(name, all))
    }
    fn rows_of(&self, slots: impl Iterator<Item = u32>) -> Vec<usize> {
        let mut rows: Vec<usize> = slots.filter_map(|s| self.slot_row(s)).collect();
        rows.sort_unstable();
        rows
    }
    /// Row `r`'s words after a write.
    pub(crate) fn file(&mut self, r: usize) {
        let (slot, rec) = (self.slots.handle(r).slot, &self.props[r]);
        self.named.note(slot, || word(rec, "name"));
        self.groups.note(slot, || word(rec, GROUP));
    }
    /// From here to [`ThingStore::noted`], every write of one property and
    /// every move notes what it replaced, in the order they are made: how who
    /// lets the monsters' AI write to the World learns what to undo, without a
    /// copy of what it might write to.
    pub fn note(&mut self, mut room: Vec<Note>) {
        room.clear();
        self.notes = Some(room);
    }
    pub fn noted(&mut self) -> Vec<Note> {
        self.notes.take().unwrap_or_default()
    }

    /// Out of the running world: hidden by its record, or parked.
    pub fn hidden(&self, row: usize) -> bool {
        self.flags[row] & thing_flags::HIDDEN != 0
    }
    /// Switched off: disabled by its record, or parked.
    pub fn disabled(&self, row: usize) -> bool {
        self.flags[row] & thing_flags::DISABLED != 0
    }
    /// Hidden or disabled: nothing it does is done.
    pub fn is_off(&self, row: usize) -> bool {
        self.flags[row] & (thing_flags::HIDDEN | thing_flags::DISABLED) != 0
    }
    /// Switched off by the streaming, or by its sections.
    pub fn is_parked(&self, row: usize) -> bool {
        self.flags[row] & PARK_HIDES != 0
    }
    /// Switched off by the streaming, whatever its sections say.
    pub fn is_streamed_away(&self, row: usize) -> bool {
        self.flags[row] & thing_flags::PARKED != 0
    }
    /// Switched off by its sections, whatever the streaming says.
    pub fn is_section_off(&self, row: usize) -> bool {
        self.flags[row] & thing_flags::SECTION_OFF != 0
    }
    /// How many are parked by their sections.
    pub fn section_off(&self) -> usize {
        self.section_off
    }
    /// What parking makes of it whatever its record says: hidden, disabled.
    pub fn parked(&self, row: usize) -> (bool, bool) {
        let on = |flags| self.flags[row] & flags != 0;
        (on(PARK_HIDES), on(PARK_DISABLES))
    }
    /// The tier it is simulated at: `NEAR` when it was given none.
    pub fn tier_of(&self, row: usize) -> u8 {
        match self.tier[row] {
            NO_TIER => crate::spatial::TIER_NEAR,
            tier => tier,
        }
    }
    /// `key` of the thing in `row`, `hidden` and `disabled` as they are in
    /// the running world: what a rule, a script or a GUI that names a
    /// property reads.
    pub fn live_value(&self, row: usize, key: &str) -> Option<&Value> {
        let parked = match key {
            "hidden" => PARK_HIDES,
            "disabled" => PARK_DISABLES,
            _ => 0,
        };
        if self.flags[row] & parked != 0 {
            return Some(&TRUE);
        }
        self.props[row].get(key)
    }
    /// Park the thing in `row` for the reason `why`, or take that reason
    /// away: flags of its column. The journal is told when that changes
    /// whether it is hidden or disabled.
    fn park_for(&mut self, row: usize, why: [u16; 2], parked: Parked, journal: &mut Journal) {
        let was = self.flags[row];
        self.flags[row] = thing_parked(was, why, parked);
        if (was ^ self.flags[row]) & (thing_flags::HIDDEN | thing_flags::DISABLED) != 0 {
            journal.record(self.slots.handle(row).slot, crate::journal::VISIBILITY);
        }
    }
    /// The streaming's word on it.
    pub(crate) fn park(&mut self, row: usize, parked: Parked, journal: &mut Journal) {
        self.park_for(row, BY_STREAMING, parked, journal);
    }
    /// Its sections' word on it. While they have it off, but for a light, its
    /// tier is DORMANT, and what the streaming gives it is kept for later.
    pub(crate) fn section(&mut self, row: usize, off: Parked, journal: &mut Journal) {
        let was = self.is_section_off(row);
        self.park_for(row, BY_SECTION, off, journal);
        let now = self.is_section_off(row);
        self.section_off = self.section_off + usize::from(now) - usize::from(was);
        let slot = self.slots.handle(row).slot;
        match (off == Parked::Thing, self.tier_under.get(&slot)) {
            (true, None) => {
                self.tier_under.insert(slot, self.tier[row]);
                self.stamp(row, TIER_DORMANT, journal);
            }
            (false, Some(&tier)) => {
                self.tier_under.remove(&slot);
                self.stamp(row, tier, journal);
            }
            _ => {}
        }
    }
    pub(crate) fn set_tier(&mut self, row: usize, tier: u8, journal: &mut Journal) {
        if self.section_off > 0 {
            if let Some(under) = self.tier_under.get_mut(&self.slots.handle(row).slot) {
                *under = tier;
                return;
            }
        }
        self.stamp(row, tier, journal);
    }
    fn stamp(&mut self, row: usize, tier: u8, journal: &mut Journal) {
        if std::mem::replace(&mut self.tier[row], tier) != tier {
            journal.record(self.slots.handle(row).slot, crate::journal::TIER);
        }
    }
    /// The flags after a write of the record in `row`, parked as it is.
    fn flags_now(&self, row: usize) -> u16 {
        let parked = self.flags[row] & (PARK_HIDES | PARK_DISABLES);
        thing_settled(thing_flags_of(&self.props[row]) | parked)
    }
    /// The rows of the things of a kind the engine knows, ascending: from
    /// the list of them, or, when they are many of the things there are, by
    /// a look at every row's kind ([`LIST_PAYS`]).
    pub fn of_kind(&self, kind: Kind) -> impl DoubleEndedIterator<Item = usize> {
        let all = || {
            let all = self.kinds.iter().enumerate();
            all.map(|(r, k)| (self.slots.handle(r).slot, kind_word(*k)))
        };
        let word = kind_word(kind);
        let rows = match self.of_kinds.count(word, all()) * LIST_PAYS > self.len() {
            true => (0..self.len()).filter(|&r| self.kinds[r] == kind).collect(),
            false => self.rows_of(self.of_kinds.under(word, all())),
        };
        rows.into_iter()
    }
    /// How many things are of that kind, as the list of them says.
    pub fn count_of(&self, kind: Kind) -> usize {
        let all = self.kinds.iter().enumerate();
        let all = all.map(|(r, k)| (self.slots.handle(r).slot, kind_word(*k)));
        self.of_kinds.count(kind_word(kind), all)
    }
    /// Whether `h` is there, and of that kind.
    pub fn is_a(&self, h: Handle, kind: Kind) -> bool {
        self.row(h).is_some_and(|r| self.kinds[r] == kind)
    }
    pub(crate) fn set_kind(&mut self, row: usize, kind: &str) {
        let token = type_token(kind);
        if *self.kind[row] != *token {
            let kind = Kind::of(&token);
            let slot = self.slots.handle(row).slot;
            self.of_kinds.note(slot, || kind_word(kind));
            self.kinds[row] = kind;
            self.kind[row] = token.into();
            self.rekinded += 1;
        }
    }
    /// Whether the row's properties are away, a stand-in in their place.
    pub fn is_away(&self, row: usize) -> bool {
        self.away[row]
    }
    pub fn len(&self) -> usize {
        self.props.len()
    }
    pub fn is_empty(&self) -> bool {
        self.props.is_empty()
    }
    pub fn row(&self, h: Handle) -> Option<usize> {
        self.slots.row(h)
    }
    pub fn handle(&self, row: usize) -> Handle {
        self.slots.handle(row)
    }
    /// The live row of a journal slot (`None` once freed).
    pub fn slot_row(&self, slot: u32) -> Option<usize> {
        self.slots.row_of_slot(slot)
    }

    pub(crate) fn push(
        &mut self,
        kind: &str,
        pos: DVec3,
        props: Map,
        io: Vec<Value>,
        shape: Map,
        journal: &mut Journal,
    ) -> Handle {
        let h = self.slots.alloc();
        self.shape.push(shape);
        self.away.push(false);
        let kind = type_token(kind);
        let of = Kind::of(&kind);
        self.of_kinds.note(h.slot, || kind_word(of));
        self.kinds.push(of);
        self.kind.push(kind.into());
        self.pos.push(DVec3::from_array(into_world(pos.to_array())));
        self.ids
            .push(props.get("id").and_then(Value::as_str).unwrap_or("").into());
        self.names.push(
            props
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
        );
        self.flags.push(thing_flags_of(&props));
        self.tier.push(NO_TIER);
        self.revision.push(0);
        self.props.push(props);
        self.io.push(io);
        self.file(self.props.len() - 1);
        journal.record(h.slot, STATE | MOVED);
        h
    }

    /// [`BrushStore::place_last`].
    pub(crate) fn place_last(&mut self, to: &[usize]) {
        self.slots.place_last(to);
        place_last(&mut self.shape, to);
        place_last(&mut self.away, to);
        place_last(&mut self.kind, to);
        place_last(&mut self.kinds, to);
        place_last(&mut self.pos, to);
        place_last(&mut self.props, to);
        place_last(&mut self.io, to);
        place_last(&mut self.ids, to);
        place_last(&mut self.names, to);
        place_last(&mut self.flags, to);
        place_last(&mut self.tier, to);
        place_last(&mut self.revision, to);
    }

    /// [`BrushStore::remove_rows`]; the caller has already read the records
    /// it needs.
    pub(crate) fn remove_rows(&mut self, hs: &[Handle], rows: &[usize], journal: &mut Journal) {
        for h in hs {
            self.of_kinds.note(h.slot, || "");
            self.named.note(h.slot, || "");
            self.groups.note(h.slot, || "");
        }
        if self.section_off > 0 {
            let off = rows.iter().filter(|&&r| self.is_section_off(r)).count();
            self.section_off -= off;
            hs.iter().for_each(|h| _ = self.tier_under.remove(&h.slot));
        }
        self.slots.free_rows(hs, rows);
        take_rows(&mut self.shape, rows);
        take_rows(&mut self.away, rows);
        take_rows(&mut self.kind, rows);
        take_rows(&mut self.kinds, rows);
        take_rows(&mut self.pos, rows);
        take_rows(&mut self.props, rows);
        take_rows(&mut self.io, rows);
        take_rows(&mut self.ids, rows);
        take_rows(&mut self.names, rows);
        take_rows(&mut self.flags, rows);
        take_rows(&mut self.tier, rows);
        take_rows(&mut self.revision, rows);
        journal.record_many(hs.iter().map(|h| h.slot), STATE);
    }

    /// Replace the `io_connections` list.
    pub(crate) fn set_io(&mut self, h: Handle, io: Vec<Value>, journal: &mut Journal) -> bool {
        let Some(r) = self.slots.row(h) else {
            return false;
        };
        self.io[r] = io;
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, STATE);
        true
    }

    /// [`ThingStore::commit`] where only `keys` were written.
    pub(crate) fn commit_keys(
        &mut self,
        h: Handle,
        keys: &[&str],
        flags: u8,
        journal: &mut Journal,
    ) -> bool {
        let Some(r) = self.slots.row(h) else {
            return false;
        };
        debug_assert!(!self.away[r], "a write to a thing whose record is away");
        keys.iter().for_each(|key| self.mirror(r, key));
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, self.written(r, flags));
        true
    }

    /// After `key` of row `r` was written: the columns that mirror it, and
    /// no look at the record for any other key.
    fn mirror(&mut self, r: usize, key: &str) {
        match key {
            "id" => hold_id(&mut self.ids[r], &mut self.props[r]),
            "name" => {
                let now = self.props[r].get(key);
                self.renamed += u64::from(mirror_str(&mut self.names[r], now));
            }
            "hidden" | "disabled" | "lock" | "io_enabled" => self.flags[r] = self.flags_now(r),
            _ => {}
        }
        if key == "name" || key == GROUP {
            self.file(r);
        }
    }

    /// `flags`, and that the row is parked if it is.
    fn written(&self, row: usize, flags: u8) -> u8 {
        match self.is_parked(row) {
            true => flags | crate::journal::WHILE_PARKED,
            false => flags,
        }
    }

    /// False, and it stays where it is: gone, or `pos` is out of the world.
    pub(crate) fn set_pos(&mut self, h: Handle, pos: DVec3, journal: &mut Journal) -> bool {
        let Some(r) = self.slots.row(h).filter(|_| in_world(pos.to_array())) else {
            return false;
        };
        let was = std::mem::replace(&mut self.pos[r], pos);
        if let Some(notes) = self.notes.as_mut().filter(|_| was != pos) {
            notes.push(Note {
                thing: h,
                was: Was::Pos(was),
            });
        }
        journal.record(h.slot, self.written(r, MOVED));
        true
    }

    /// After `props[row]` was mutated in place: re-derive the mirrored
    /// columns, bump the revision and journal `flags`.
    pub(crate) fn commit(&mut self, h: Handle, flags: u8, journal: &mut Journal) -> bool {
        let Some(r) = self.slots.row(h) else {
            return false;
        };
        debug_assert!(!self.away[r], "a write to a thing whose record is away");
        hold_id(&mut self.ids[r], &mut self.props[r]);
        let p = &self.props[r];
        self.renamed += u64::from(mirror_str(&mut self.names[r], p.get("name")));
        self.flags[r] = self.flags_now(r);
        self.file(r);
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, self.written(r, flags));
        true
    }

    pub(crate) fn set(
        &mut self,
        h: Handle,
        key: &str,
        value: Value,
        journal: &mut Journal,
    ) -> bool {
        let Some(r) = self.slots.row(h) else {
            return false;
        };
        debug_assert!(!self.away[r], "a write to a thing whose record is away");
        if let Some(notes) = &mut self.notes {
            let p = &self.props[r];
            let was = p.get(key);
            if was != Some(&value) {
                let keys = was.is_none().then(|| p.keys().cloned().collect());
                let was = Was::Value(key.into(), was.cloned(), keys);
                notes.push(Note { thing: h, was });
            }
        }
        self.props[r].insert(key, value);
        self.mirror(r, key);
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, self.written(r, change_kind(key)));
        true
    }

    /// Remove one property (`props.pop(key, None)`); journalled only when it
    /// was present. Returns the old value.
    pub(crate) fn remove(&mut self, h: Handle, key: &str, journal: &mut Journal) -> Option<Value> {
        let r = self.slots.row(h)?;
        debug_assert!(!self.away[r], "a write to a thing whose record is away");
        let p = &self.props[r];
        let noting = self.notes.is_some() && p.contains_key(key);
        let keys: Option<Vec<Key>> = noting.then(|| p.keys().cloned().collect());
        let old = self.props[r].remove(key)?;
        if let Some(notes) = &mut self.notes {
            let was = Was::Value(key.into(), Some(old.clone()), keys);
            notes.push(Note { thing: h, was });
        }
        self.mirror(r, key);
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, self.written(r, change_kind(key)));
        Some(old)
    }
}

//! Brush and entity stores: authored records plus packed hot columns.
//!
//! The authored record (`fio_json::Map`) is the source of truth for anything a
//! map file carries — that is what makes load/save lossless for keys this
//! build does not understand. The hot columns are a *derived* projection of
//! the fields the engine reads every tick (position, size, flags), kept in
//! step by [`BrushStore::set`] / [`ThingStore::set`], the only write paths.

use crate::journal::{Journal, MOVED, STATE, VISIBILITY};
use crate::reach::{hold, in_world, into_world};
use crate::slots::{Handle, Slots};
use fio_json::{Map, Value};
use fio_math::DVec3;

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
}

fn flag(rec: &Map, key: &str) -> bool {
    rec.get(key).map(Value::truthy).unwrap_or(false)
}

/// Whether `key` only says if an object is live: hidden, disabled, or
/// parked by the streaming. A brush's geometry and look do not depend on it.
pub fn is_live_key(key: &str) -> bool {
    use crate::spatial::{PARKED_DISABLED_KEY, PARKED_HIDDEN_KEY, SIM_TIER_KEY};
    matches!(
        key,
        "hidden"
            | "disabled"
            | "bw_active"
            | PARKED_HIDDEN_KEY
            | PARKED_DISABLED_KEY
            | SIM_TIER_KEY
    )
}

/// [`BrushStore::flags`] of a record.
pub fn brush_flags_of(rec: &Map) -> u16 {
    use brush_flags::*;
    let mut f = 0;
    if flag(rec, "hidden") {
        f |= HIDDEN;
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
    f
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
    pub flags: Vec<u16>,
    /// Bumped on every write; caches key on `(handle, revision)`.
    pub revision: Vec<u32>,
    /// How many of those writes were of live flags alone
    /// ([`is_live_key`]): see [`BrushStore::content`].
    pub(crate) live_writes: Vec<u32>,
    /// The record is away (`World::page_out_brush`): `records[row]` is a
    /// stand-in, and the columns still say what the whole record says.
    pub(crate) away: Vec<bool>,
}

impl BrushStore {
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
        self.flags.push(brush_flags_of(&record));
        self.revision.push(0);
        self.live_writes.push(0);
        self.away.push(false);
        self.records.push(record);
        journal.record(h.slot, STATE | MOVED);
        h
    }

    /// Remove preserving authored order (O(n), editor-rate operation).
    pub(crate) fn remove_ordered(&mut self, h: Handle, journal: &mut Journal) -> Option<Map> {
        let row = self.slots.row(h)?;
        // Bubble the row to the end so swap-remove keeps everyone else's order.
        for r in row..self.len() - 1 {
            self.swap_rows(r, r + 1);
        }
        let (removed, _) = self.slots.free(h)?;
        debug_assert_eq!(removed, self.len() - 1);
        self.ids.pop();
        self.pos.pop();
        self.size.pop();
        self.flags.pop();
        self.revision.pop();
        self.live_writes.pop();
        self.away.pop();
        journal.record(h.slot, STATE);
        self.records.pop()
    }

    /// Move the last row to `row`, shifting later rows down one (the
    /// inverse of [`BrushStore::remove_ordered`]; O(n), editor rate).
    pub(crate) fn move_last_to(&mut self, row: usize) {
        let mut r = self.len() - 1;
        while r > row {
            self.swap_rows(r - 1, r);
            r -= 1;
        }
    }

    fn swap_rows(&mut self, a: usize, b: usize) {
        self.slots.swap_rows(a, b);
        self.records.swap(a, b);
        self.ids.swap(a, b);
        self.pos.swap(a, b);
        self.size.swap(a, b);
        self.flags.swap(a, b);
        self.revision.swap(a, b);
        self.live_writes.swap(a, b);
        self.away.swap(a, b);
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
        self.refresh_row(r);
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
        self.refresh_row(r);
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, change_kind(key));
        old
    }

    /// Moves with every write of row `r`'s record but the streaming's, of its
    /// live flags alone (`commit_brush_live`): what is made from the rest of the record (its geometry,
    /// its colours) is still right while this and the [`flags`](Self::flags)
    /// it was made with are the same.
    pub fn content(&self, r: usize) -> u32 {
        self.revision[r].wrapping_sub(self.live_writes[r])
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

    fn refresh_row(&mut self, r: usize) {
        debug_assert!(!self.away[r], "a write to a brush whose record is away");
        hold_id(&mut self.ids[r], &mut self.records[r]);
        self.hold_place(r);
        self.flags[r] = brush_flags_of(&self.records[r]);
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
        return mirror_str(held, rec.get("id"));
    }
    if rec.get("id").and_then(Value::as_str) != Some(held) {
        rec.insert("id", Value::Str(held.to_string()));
    }
}

/// Mirror a string property into its column, allocating only when it
/// changed (most commits change neither the id nor the name).
fn mirror_str(col: &mut Box<str>, v: Option<&Value>) {
    let now = v.and_then(Value::as_str).unwrap_or("");
    if &**col != now {
        *col = now.into();
    }
}

/// Entity flags mirrored from properties.
pub mod thing_flags {
    pub const HIDDEN: u16 = 1 << 0;
    pub const DISABLED: u16 = 1 << 1;
    pub const IO_ENABLED: u16 = 1 << 2;
}

/// [`ThingStore::flags`] of a thing's properties.
pub fn thing_flags_of(props: &Map) -> u16 {
    use thing_flags::*;
    let mut f = 0;
    if flag(props, "hidden") {
        f |= HIDDEN;
    }
    if flag(props, "disabled") {
        f |= DISABLED;
    }
    if props.get("io_enabled").map(Value::truthy).unwrap_or(true) {
        f |= IO_ENABLED;
    }
    f
}

/// All entities ("things"), packed. A thing is `{type, pos, properties,
/// io_connections}` on disk; here `pos` is a column, `properties` is the
/// record, and the full original map record is kept for unresolved types.
#[derive(Debug, Default)]
pub struct ThingStore {
    pub(crate) slots: Slots,
    /// Normalised type token (`replace('_','').lower()`).
    pub kind: Vec<Box<str>>,
    pub pos: Vec<DVec3>,
    pub props: Vec<Map>,
    /// `io_connections` as authored (the logic crate parses them).
    pub io: Vec<Vec<Value>>,
    pub ids: Vec<Box<str>>,
    pub names: Vec<Box<str>>,
    pub flags: Vec<u16>,
    pub revision: Vec<u32>,
    /// The record's own layout: its keys in file order with `properties` /
    /// `io_connections` as placeholders, the authored `type` and `pos`
    /// spellings, and any extra keys. Used only to write the record back.
    pub shape: Vec<Map>,
    /// The properties and layout are away (`World::page_out_thing`):
    /// `props[row]` is a stand-in.
    pub(crate) away: Vec<bool>,
}

pub fn type_token(t: &str) -> String {
    t.replace('_', "").to_lowercase()
}

impl ThingStore {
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
        self.kind.push(type_token(kind).into());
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
        self.revision.push(0);
        self.props.push(props);
        self.io.push(io);
        journal.record(h.slot, STATE | MOVED);
        h
    }

    fn swap_rows(&mut self, a: usize, b: usize) {
        self.slots.swap_rows(a, b);
        self.shape.swap(a, b);
        self.away.swap(a, b);
        self.kind.swap(a, b);
        self.pos.swap(a, b);
        self.props.swap(a, b);
        self.io.swap(a, b);
        self.ids.swap(a, b);
        self.names.swap(a, b);
        self.flags.swap(a, b);
        self.revision.swap(a, b);
    }

    /// Move the last row to `row`, shifting later rows down one.
    pub(crate) fn move_last_to(&mut self, row: usize) {
        let mut r = self.len() - 1;
        while r > row {
            self.swap_rows(r - 1, r);
            r -= 1;
        }
    }

    /// Remove preserving authored order (O(n), editor-rate operation).
    /// The caller has already read the record it needs.
    pub(crate) fn remove_ordered(&mut self, h: Handle, journal: &mut Journal) -> bool {
        let Some(row) = self.slots.row(h) else {
            return false;
        };
        for r in row..self.len() - 1 {
            self.swap_rows(r, r + 1);
        }
        if self.slots.free(h).is_none() {
            return false;
        }
        self.shape.pop();
        self.away.pop();
        self.kind.pop();
        self.pos.pop();
        self.props.pop();
        self.io.pop();
        self.ids.pop();
        self.names.pop();
        self.flags.pop();
        self.revision.pop();
        journal.record(h.slot, STATE);
        true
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

    /// False, and it stays where it is: gone, or `pos` is out of the world.
    pub(crate) fn set_pos(&mut self, h: Handle, pos: DVec3, journal: &mut Journal) -> bool {
        let Some(r) = self.slots.row(h).filter(|_| in_world(pos.to_array())) else {
            return false;
        };
        self.pos[r] = pos;
        journal.record(h.slot, MOVED);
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
        mirror_str(&mut self.names[r], p.get("name"));
        self.flags[r] = thing_flags_of(p);
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, flags);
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
        self.props[r].insert(key, value);
        hold_id(&mut self.ids[r], &mut self.props[r]);
        let p = &self.props[r];
        mirror_str(&mut self.names[r], p.get("name"));
        self.flags[r] = thing_flags_of(p);
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, change_kind(key));
        true
    }

    /// Remove one property (`props.pop(key, None)`); journalled only when it
    /// was present. Returns the old value.
    pub(crate) fn remove(&mut self, h: Handle, key: &str, journal: &mut Journal) -> Option<Value> {
        let r = self.slots.row(h)?;
        debug_assert!(!self.away[r], "a write to a thing whose record is away");
        let old = self.props[r].remove(key)?;
        hold_id(&mut self.ids[r], &mut self.props[r]);
        let p = &self.props[r];
        mirror_str(&mut self.names[r], p.get("name"));
        self.flags[r] = thing_flags_of(p);
        self.revision[r] = self.revision[r].wrapping_add(1);
        journal.record(h.slot, change_kind(key));
        Some(old)
    }
}

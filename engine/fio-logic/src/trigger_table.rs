//! The triggers as rows: what a poll asks of each, read once from its record
//! and read again when the host says that the record has changed
//! ([`TriggerHost::changed_brushes`]). A poll compares numbers; the record is
//! read again only for a trigger that somebody has set off.
//!
//! Nor is the list walked: every trigger lies in the lane of the scheduler's
//! steps it is due in (every one, each second or each fourth, for 0.25, 0.5
//! and 1.0 s), and a step takes the lanes whose turn it is. What the journal
//! names changes lanes; nothing else does.
//!
//! What a trigger remembers (how far its poll has got, whose use key it has
//! seen) is kept by key, not by row: a key outlives a rebuilt list, and two
//! brushes of one key share it.

use std::collections::HashMap;

use fio_json::{Map, Value};

use crate::manager::EntityRef;
use crate::pystr::py_str;
use crate::triggers::{
    parse_actor_filters, trigger_activation, trigger_damage, trigger_is_once,
    trigger_poll_interval, truthy, use_radius, TriggerHost, TriggerKey, DEFAULT_USE_LABEL,
    TRIGGER_POLL_EPSILON, TRIGGER_POLL_TICK,
};

/// What a trigger's record says, and where it is.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Rule {
    /// It has a record, is not disabled, and somebody may set it off.
    pub on: bool,
    /// It waits for the use key.
    pub uses: bool,
    pub once: bool,
    /// It goes where its mover does: its place is asked each time.
    pub moves: bool,
    /// Who sets it off ([`parse_actor_filters`]).
    pub mask: u8,
    /// It hurts who stays in it, by [`Rule::damage`].
    pub hurts: bool,
    pub damage: i64,
    /// Seconds from one poll to the next.
    pub interval: f64,
    pub radius: f64,
    pub centre: [f64; 3],
    pub bounds: [f32; 6],
}

impl Rule {
    /// Of a trigger that has no record.
    const NONE: Rule = Rule {
        on: false,
        uses: false,
        once: true,
        moves: false,
        mask: 0,
        hurts: false,
        damage: 0,
        interval: 1.0,
        radius: 0.0,
        centre: [0.0; 3],
        bounds: [0.0; 6],
    };

    pub fn read<H: TriggerHost>(host: &H, brush: EntityRef) -> Rule {
        let Some(props) = host.props(brush) else {
            return Rule::NONE;
        };
        let mut rule = Rule::NONE;
        rule.uses = trigger_activation(props) == "use";
        rule.once = trigger_is_once(props);
        rule.moves = host.trigger_moves(brush);
        rule.mask = parse_actor_filters(props.get("trigger_filters"));
        rule.on = !truthy(props, "disabled") && rule.mask != 0;
        let action = props.get("trigger_action");
        rule.hurts = !rule.uses && matches!(action, Some(Value::Str(s)) if s == "hurt");
        rule.damage = trigger_damage(props);
        rule.interval = trigger_poll_interval(props);
        rule.radius = use_radius(props);
        rule.find(host, brush);
        rule
    }

    /// Where it is now.
    fn find<H: TriggerHost>(&mut self, host: &H, brush: EntityRef) {
        let bounds = if self.uses {
            let (c, r) = (host.use_centre(brush), self.radius);
            self.centre = c;
            [c[0] - r, c[1] - r, c[2] - r, c[0] + r, c[1] + r, c[2] + r]
        } else {
            host.trigger_bounds(brush)
        };
        self.bounds = bounds.map(|x| x as f32);
    }

    /// The rule with its place as it is now.
    pub fn placed<H: TriggerHost>(mut self, host: &H, brush: EntityRef) -> Rule {
        if self.moves {
            self.find(host, brush);
        }
        self
    }

    /// To the last bit, a place that is no number included.
    #[cfg(debug_assertions)]
    fn bits(&self) -> ([bool; 5], (u8, i64), [u64; 5], [u32; 6]) {
        let [x, y, z] = self.centre;
        (
            [self.on, self.uses, self.once, self.moves, self.hurts],
            (self.mask, self.damage),
            [self.interval, self.radius, x, y, z].map(f64::to_bits),
            self.bounds.map(f32::to_bits),
        )
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Row {
    /// Its key's place in `Table::slots`.
    pub slot: u32,
    pub brush: EntityRef,
    pub rule: Rule,
    /// The sides of one that is not a box ([`TriggerHost::trigger_planes`]);
    /// of one that moves, where they were.
    pub planes: Vec<[f32; 4]>,
    /// The "[RMB] ..." line of one that waits to be used.
    pub prompt: String,
}

impl Row {
    fn read<H: TriggerHost>(&mut self, host: &H) {
        self.rule = Rule::read(host, self.brush);
        self.prompt.clear();
        self.planes.clear();
        if self.rule.uses {
            self.prompt = use_prompt(host.props(self.brush));
        } else {
            host.trigger_planes(self.brush, &mut self.planes);
        }
    }
}

fn use_prompt(props: Option<&Map>) -> String {
    match props.and_then(|p| p.get("use_label")) {
        Some(v) if v.truthy() => format!("[RMB] {}", py_str(v)),
        _ => format!("[RMB] {DEFAULT_USE_LABEL}"),
    }
}

/// What is remembered of a key.
#[derive(Clone, Debug)]
pub(crate) struct Slot {
    pub key: TriggerKey,
    /// The first trigger of that key; `None` for one that is not in the list.
    pub brush: Option<EntityRef>,
    /// The first row of that key.
    pub first: u32,
    /// Several triggers have it, and move its poll on together.
    pub shared: bool,
    lane: Option<Lane>,
    /// To be polled now (of a shared one).
    pub due: bool,
    /// How far its poll has got, in seconds, after the number of its turn to
    /// be written in a save.
    poll: Option<(u64, f64)>,
    /// The use-key generation it last saw of each player, likewise.
    seen: Vec<Seen>,
}

#[derive(Copy, Clone, Debug)]
struct Seen {
    turn: u64,
    player: u32,
    generation: u64,
}

/// The steps a trigger is due in: each `every`-th, counted from `zero`, where
/// its time was nothing. It has been laid there at step `at`.
#[derive(Copy, Clone, Debug)]
struct Lane {
    at: i64,
    zero: i64,
    every: i64,
}

impl Lane {
    /// Which of [`Table::lanes`] it is.
    fn index(&self) -> usize {
        (self.every - 1 + self.zero.rem_euclid(self.every)) as usize
    }

    /// How many steps it has waited at step `now`.
    fn waited(&self, now: i64) -> i64 {
        let all = now - self.zero;
        if now == self.at {
            all
        } else {
            all % self.every
        }
    }
}

/// How many steps of the scheduler an interval is: 1, 2 or 4.
fn steps_of(interval: f64) -> i64 {
    ((interval / TRIGGER_POLL_TICK).round_ties_even() as i64).max(1)
}

/// `row` in the sorted `list`, or not.
fn put(list: &mut Vec<u32>, row: u32, there: bool) {
    match (list.binary_search(&row), there) {
        (Err(at), true) => list.insert(at, row),
        (Ok(at), false) => _ = list.remove(at),
        _ => {}
    }
}

/// Use triggers a player may come to be in reach of before it is `MARGIN`
/// from `at`.
#[derive(Clone, Debug)]
struct Near {
    player: u32,
    at: [f64; 3],
    rows: Vec<u32>,
}
const MARGIN: f64 = 256.0;

/// The longest interval, in steps.
pub(crate) const LONGEST: i64 = 4;

impl Slot {
    /// How long its poll has waited at `step`.
    fn waited(&self, step: i64) -> Option<f64> {
        let (_, waited) = self.poll?;
        Some(match self.lane {
            Some(lane) => lane.waited(step) as f64 * TRIGGER_POLL_TICK,
            None => waited,
        })
    }

    fn leave(&mut self, step: i64) {
        if let (Some(waited), Some((_, was))) = (self.waited(step), &mut self.poll) {
            *was = waited;
        }
        self.lane = None;
    }

    /// `generation` of `player` is seen; the last one seen before, if any.
    pub fn sees(&mut self, turns: &mut u64, player: u32, generation: u64) -> Option<u64> {
        if let Some(s) = self.seen.iter_mut().find(|s| s.player == player) {
            return Some(std::mem::replace(&mut s.generation, generation));
        }
        *turns += 1;
        self.seen.push(Seen {
            turn: *turns,
            player,
            generation,
        });
        None
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Table {
    /// The triggers, in level order.
    pub rows: Vec<Row>,
    /// Those a player may use now, by row.
    pub uses: Vec<u32>,
    pub slots: Vec<Slot>,
    /// How many steps the scheduler has made.
    step: i64,
    /// The rows by when they are due: at every step; at the even and at the
    /// odd ones; at each fourth, four times. Each in level order.
    lanes: [Vec<u32>; 7],
    /// Due at the next step, out of their lanes' turn.
    late: Vec<u32>,
    /// The rows of the keys that several have: moved on one by one.
    shared: Vec<u32>,
    /// Every row has its place in one of these.
    laid: bool,
    /// Those to be polled now, in level order (given and taken).
    pub due: Vec<u32>,
    /// The steps in which a trigger may still see a press of the use key, or
    /// a player, that it has not: the longest interval after the last one.
    pub unseen: i64,
    near: Vec<Near>,
    /// The last number given out for the order of a save.
    pub turns: u64,
    by_key: HashMap<TriggerKey, u32>,
    by_brush: HashMap<EntityRef, u32>,
    /// Rows to be read again, or all of them.
    unread: Vec<u32>,
    all_unread: bool,
    /// A brush has become a trigger or stopped being one, or may have.
    stale: bool,
    /// Kept for its room.
    changed: Vec<EntityRef>,
}

impl Table {
    /// The triggers are these from now on.
    pub fn list(&mut self, triggers: impl IntoIterator<Item = (TriggerKey, EntityRef)>) {
        self.clear();
        for (key, brush) in triggers {
            let slot = self.slot(&key);
            let row = self.rows.len() as u32;
            let s = &mut self.slots[slot as usize];
            match s.brush {
                Some(_) => s.shared = true,
                None => (s.brush, s.first) = (Some(brush), row),
            }
            self.by_brush.entry(brush).or_insert(self.rows.len() as u32);
            self.rows.push(Row {
                slot,
                brush,
                rule: Rule::NONE,
                planes: Vec::new(),
                prompt: String::new(),
            });
        }
        self.all_unread = true;
    }

    pub fn clear(&mut self) {
        self.unlay();
        self.near.clear();
        self.rows.clear();
        self.uses.clear();
        self.by_brush.clear();
        self.unread.clear();
        self.stale = false;
        for s in &mut self.slots {
            (s.brush, s.shared) = (None, false);
        }
    }

    /// The place of `key`, made if there is none.
    pub fn slot(&mut self, key: &TriggerKey) -> u32 {
        if let Some(&slot) = self.by_key.get(key) {
            return slot;
        }
        let slot = self.slots.len() as u32;
        self.by_key.insert(key.clone(), slot);
        self.slots.push(Slot {
            key: key.clone(),
            brush: None,
            first: 0,
            shared: false,
            lane: None,
            due: false,
            poll: None,
            seen: Vec::new(),
        });
        slot
    }

    pub fn slot_of(&self, key: &TriggerKey) -> Option<u32> {
        self.by_key.get(key).copied()
    }

    /// The first trigger of that key.
    pub fn brush_of(&self, key: &TriggerKey) -> Option<EntityRef> {
        self.slots[self.slot_of(key)? as usize].brush
    }

    /// What the row of a brush says, as it was last read.
    pub fn rule_of(&self, brush: EntityRef) -> Option<&Rule> {
        let row = self.by_brush.get(&brush)?;
        Some(&self.rows[*row as usize].rule)
    }

    pub fn key_of(&self, brush: EntityRef) -> Option<&TriggerKey> {
        let row = &self.rows[*self.by_brush.get(&brush)? as usize];
        Some(&self.slots[row.slot as usize].key)
    }

    /// Whether the list may be out of date (the rows of those in it never
    /// are).
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    pub fn mark_stale(&mut self) {
        self.stale = true;
    }

    /// Note what has changed since the last time.
    pub fn note<H: TriggerHost>(&mut self, host: &mut H) {
        let mut changed = std::mem::take(&mut self.changed);
        if host.changed_brushes(&mut changed) {
            (self.all_unread, self.stale) = (true, true);
        }
        for brush in changed.drain(..) {
            let row = self.by_brush.get(&brush).copied();
            let is = host.props(brush).is_some_and(|p| truthy(p, "is_trigger"));
            self.stale |= is != row.is_some();
            self.unread.extend(row);
        }
        self.changed = changed;
    }

    /// The rows as their records are now.
    pub fn refresh<H: TriggerHost>(&mut self, host: &mut H) {
        self.note(host);
        let used = |row: &Row| row.rule.on && row.rule.uses && row.rule.mask & 1 != 0;
        if self.all_unread || !self.unread.is_empty() {
            self.unseen = LONGEST;
            self.near.clear();
        }
        if self.all_unread {
            self.unlay();
            self.uses.clear();
            for (r, row) in self.rows.iter_mut().enumerate() {
                row.read(host);
                if used(row) {
                    self.uses.push(r as u32);
                }
            }
            self.all_unread = false;
            self.unread.clear();
        }
        let mut unread = std::mem::take(&mut self.unread);
        for r in unread.drain(..) {
            let row = &mut self.rows[r as usize];
            let was = steps_of(row.rule.interval);
            row.read(host);
            put(&mut self.uses, r, used(row));
            if self.laid && steps_of(row.rule.interval) != was {
                self.change_lanes(r);
            }
        }
        self.unread = unread;
        #[cfg(debug_assertions)]
        fio_prof::tally::aside(|| {
            for row in &self.rows {
                let now = Rule::read(host, row.brush);
                let kept = row.rule.placed(host, row.brush);
                debug_assert_eq!(kept.bits(), now.bits(), "{:?} changed untold", row.brush);
                let mut planes = Vec::new();
                if !now.uses && !now.moves {
                    host.trigger_planes(row.brush, &mut planes);
                    debug_assert_eq!(row.planes, planes);
                }
                if now.uses {
                    debug_assert_eq!(row.prompt, use_prompt(host.props(row.brush)));
                }
            }
        });
    }

    // -- the polls ---------------------------------------------------------

    /// Every row out of its lane; the keys remember how long they have waited.
    fn unlay(&mut self) {
        for s in &mut self.slots {
            s.leave(self.step);
        }
        self.lanes.iter_mut().for_each(Vec::clear);
        self.late.clear();
        self.shared.clear();
        self.laid = false;
    }

    /// Every row into its lane.
    fn lay(&mut self) {
        self.unlay();
        self.unseen = LONGEST;
        for r in 0..self.rows.len() as u32 {
            let row = &self.rows[r as usize];
            let slot = &mut self.slots[row.slot as usize];
            if slot.poll.is_none() {
                // Spread over the interval.
                self.turns += 1;
                let steps = steps_of(row.rule.interval);
                slot.poll = Some((self.turns, (r as i64 % steps) as f64 * TRIGGER_POLL_TICK));
            }
            if slot.shared {
                self.shared.push(r);
            } else {
                self.enter_lane(r);
            }
        }
        self.laid = true;
    }

    /// Into the lane of its interval, with the time it has waited.
    fn enter_lane(&mut self, r: u32) {
        let row = &self.rows[r as usize];
        let slot = &mut self.slots[row.slot as usize];
        let waited = slot.poll.map_or(0.0, |p| p.1);
        let waited = ((waited + TRIGGER_POLL_EPSILON) / TRIGGER_POLL_TICK).floor();
        let lane = Lane {
            at: self.step,
            zero: self.step - (waited as i64).max(0),
            every: steps_of(row.rule.interval),
        };
        slot.lane = Some(lane);
        put(&mut self.lanes[lane.index()], r, true);
        // It has waited as long as it is to wait now, and longer.
        let next = self.step + 1 - lane.zero;
        if next > lane.every && next % lane.every != 0 {
            put(&mut self.late, r, true);
        }
    }

    /// Its interval is another now.
    fn change_lanes(&mut self, r: u32) {
        let slot = &mut self.slots[self.rows[r as usize].slot as usize];
        if let Some(lane) = slot.lane {
            slot.leave(self.step);
            put(&mut self.lanes[lane.index()], r, false);
            put(&mut self.late, r, false);
            self.enter_lane(r);
        }
    }

    /// One step of the scheduler: the triggers whose turn has come are `due`.
    /// `told` is given the key of each. Whether there are any.
    pub fn advance(&mut self, mut told: Option<&mut Vec<TriggerKey>>) -> bool {
        if !self.laid {
            self.lay();
        }
        self.step += 1;
        self.unseen -= 1;
        self.due.clear();
        let (half, one) = (self.step.rem_euclid(2), self.step.rem_euclid(4));
        for lane in [0, 1 + half as usize, 3 + one as usize] {
            self.due.extend_from_slice(&self.lanes[lane]);
        }
        self.due.append(&mut self.late);
        let mut once_more = Vec::new();
        for &r in &self.shared {
            let row = &self.rows[r as usize];
            let slot = &mut self.slots[row.slot as usize];
            let Some((_, waited)) = &mut slot.poll else {
                continue;
            };
            *waited += TRIGGER_POLL_TICK;
            if *waited + TRIGGER_POLL_EPSILON >= row.rule.interval {
                *waited %= row.rule.interval;
                slot.due = true;
                once_more.push(r);
            }
        }
        if !once_more.is_empty() {
            let slot_of = |r: u32| self.rows[r as usize].slot as usize;
            let theirs = self.shared.iter().filter(|&&r| self.slots[slot_of(r)].due);
            self.due.extend(theirs);
            for &r in &once_more {
                self.slots[slot_of(r)].due = false;
            }
        }
        self.due.sort_unstable();
        fio_prof::tally::rows(self.due.len() + self.shared.len());
        if let Some(told) = &mut told {
            for r in &self.due {
                let slot = &self.slots[self.rows[*r as usize].slot as usize];
                if !slot.shared || once_more.contains(r) {
                    told.push(slot.key.clone());
                }
            }
        }
        !self.due.is_empty()
    }

    /// Every poll and key press forgotten.
    pub fn forget(&mut self) {
        self.unlay();
        for s in &mut self.slots {
            s.poll = None;
            s.seen.clear();
        }
    }

    /// The use triggers that player may be in reach of at `at`, in level
    /// order: looked for again when it has gone some way or a trigger has
    /// changed.
    pub fn find_near(&mut self, player: u32, at: [f64; 3]) {
        let far = |from: [f64; 3]| (0..3).any(|i| !((at[i] - from[i]).abs() <= MARGIN));
        let found = self.near.iter().position(|n| n.player == player);
        if found.is_some_and(|place| !far(self.near[place].at)) {
            return;
        }
        fio_prof::tally::rows(self.uses.len());
        let reach = |&r: &u32| {
            let rule = &self.rows[r as usize].rule;
            let room = rule.radius + MARGIN + 1.0;
            rule.moves || (0..3).all(|i| !((at[i] - rule.centre[i]).abs() > room))
        };
        let rows = self.uses.iter().copied().filter(reach).collect();
        let near = Near { player, at, rows };
        match found {
            Some(place) => self.near[place] = near,
            None => self.near.push(near),
        }
    }

    /// What [`Table::find_near`] found.
    pub fn near_rows(&self, player: u32) -> &[u32] {
        let theirs = self.near.iter().find(|n| n.player == player);
        theirs.map_or(&[], |n| &n.rows)
    }

    /// The first row of that key, if it is one of the rows `due`.
    pub fn is_among(&self, slot: u32, due: &[u32]) -> Option<u32> {
        let slot = &self.slots[slot as usize];
        slot.brush?;
        due.binary_search(&slot.first).ok()?;
        Some(slot.first)
    }

    // -- a save ------------------------------------------------------------

    /// How far each poll has got, in the order they began.
    pub fn polls(&self) -> Vec<(TriggerKey, f64)> {
        let mut polls: Vec<_> = self.slots.iter().filter(|s| s.poll.is_some()).collect();
        polls.sort_by_key(|s| s.poll.map(|p| p.0));
        let of = |s: &Slot| Some((s.key.clone(), s.waited(self.step)?));
        polls.into_iter().filter_map(of).collect()
    }

    pub fn restore_polls(&mut self, polls: Vec<(TriggerKey, f64)>) {
        self.unlay();
        for s in &mut self.slots {
            s.poll = None;
        }
        for (key, elapsed) in polls {
            self.turns += 1;
            let slot = self.slot(&key) as usize;
            self.slots[slot].poll.get_or_insert((self.turns, elapsed));
        }
    }

    /// What was seen of each player's use key, in the order it first was.
    pub fn seen(&self) -> Vec<((TriggerKey, u32), u64)> {
        let each = |s: &Slot| {
            let key = s.key.clone();
            s.seen.clone().into_iter().map(move |n| (key.clone(), n))
        };
        let mut seen: Vec<_> = self.slots.iter().flat_map(each).collect();
        seen.sort_by_key(|(_, n)| n.turn);
        let of = |(key, n): (TriggerKey, Seen)| ((key, n.player), n.generation);
        seen.into_iter().map(of).collect()
    }

    pub fn restore_seen(&mut self, seen: impl IntoIterator<Item = ((TriggerKey, u32), u64)>) {
        self.unseen = LONGEST;
        for s in &mut self.slots {
            s.seen.clear();
        }
        for ((key, player), generation) in seen {
            let slot = self.slot(&key) as usize;
            if self.slots[slot].seen.iter().all(|s| s.player != player) {
                self.slots[slot].sees(&mut self.turns, player, generation);
            }
        }
    }
}

//! The triggers as rows: what a poll asks of each, read once from its record
//! and read again when the host says that the record has changed
//! ([`TriggerHost::changed_brushes`]). A poll compares numbers; the record is
//! read again only for a trigger that somebody has set off.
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
    /// The "[E] ..." line of one that waits for the use key.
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
        Some(v) if v.truthy() => format!("[E] {}", py_str(v)),
        _ => format!("[E] {DEFAULT_USE_LABEL}"),
    }
}

/// What is remembered of a key.
#[derive(Clone, Debug)]
pub(crate) struct Slot {
    pub key: TriggerKey,
    /// The first trigger of that key; `None` for one that is not in the list.
    pub brush: Option<EntityRef>,
    /// To be polled now.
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

impl Slot {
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
            self.slots[slot as usize].brush.get_or_insert(brush);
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
        self.rows.clear();
        self.uses.clear();
        self.by_brush.clear();
        self.unread.clear();
        self.stale = false;
        for s in &mut self.slots {
            s.brush = None;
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
        if self.all_unread {
            for row in &mut self.rows {
                row.read(host);
            }
        }
        for &r in &self.unread {
            self.rows[r as usize].read(host);
        }
        if self.all_unread || !self.unread.is_empty() {
            self.uses.clear();
            let used = |row: &Row| row.rule.on && row.rule.uses && row.rule.mask & 1 != 0;
            let rows = self.rows.iter().enumerate();
            self.uses
                .extend(rows.filter(|(_, row)| used(row)).map(|(r, _)| r as u32));
        }
        self.all_unread = false;
        self.unread.clear();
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

    /// One step of the scheduler: the triggers whose turn has come are due.
    /// `told` is given the key of each. Whether there are any.
    pub fn advance(&mut self, tick: f64, epsilon: f64, mut told: impl FnMut(&TriggerKey)) -> bool {
        let mut any = false;
        fio_prof::tally::rows(self.rows.len());
        for (r, row) in self.rows.iter().enumerate() {
            let slot = &mut self.slots[row.slot as usize];
            let interval = row.rule.interval;
            let (turn, mut elapsed) = slot.poll.unwrap_or_else(|| {
                // Spread over the interval.
                let steps = ((interval / tick).round_ties_even() as i64).max(1);
                self.turns += 1;
                (self.turns, (r as i64 % steps) as f64 * tick)
            });
            elapsed += tick;
            if elapsed + epsilon >= interval {
                (slot.due, any) = (true, true);
                told(&slot.key);
                elapsed %= interval;
            }
            slot.poll = Some((turn, elapsed));
        }
        any
    }

    pub fn none_due(&mut self) {
        for s in &mut self.slots {
            s.due = false;
        }
    }

    /// Every poll and key press forgotten.
    pub fn forget(&mut self) {
        for s in &mut self.slots {
            s.poll = None;
            s.seen.clear();
        }
    }

    // -- a save ------------------------------------------------------------

    /// How far each poll has got, in the order they began.
    pub fn polls(&self) -> Vec<(TriggerKey, f64)> {
        let mut polls: Vec<_> = self.slots.iter().filter(|s| s.poll.is_some()).collect();
        polls.sort_by_key(|s| s.poll.map(|p| p.0));
        let of = |s: &Slot| Some((s.key.clone(), s.poll?.1));
        polls.into_iter().filter_map(of).collect()
    }

    pub fn restore_polls(&mut self, polls: Vec<(TriggerKey, f64)>) {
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

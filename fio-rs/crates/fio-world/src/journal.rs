//! Change tracking (`engine/change_journal.py`).
//!
//! In Python, objects announce their own changes to a global journal and each
//! table drains its own pending set. In Rust the same contract falls out of
//! ownership: every mutation goes through the `World`, which records it here.
//! A consumer (render table, physics, a plugin) holds a [`Cursor`] and drains
//! what changed since it last looked; unchanged rows cost nothing.
//!
//! The log is a single append-only `Vec` of `(row, flags)` shared by every
//! consumer (no per-subscriber copies). It is trimmed up to the slowest live
//! cursor. A consumer that falls more than [`PENDING_LIMIT`] entries behind is
//! told to refresh everything ([`Drained::Overflow`]), exactly as the Python
//! journal caps a subscriber that stops draining.

use std::collections::HashMap;

/// The object's transform changed.
pub const MOVED: u8 = 1;
/// Something other than the transform that a row is resolved from changed.
pub const STATE: u8 = 2;
/// Only the live `hidden` flag changed (streaming park/unpark).
pub const VISIBILITY: u8 = 4;
/// Only the heading (`properties['angle']`) changed.
pub const FACING: u8 = 8;
/// Only a model's turn (`properties['rotation']`) changed.
pub const TURNED: u8 = 16;
/// A brush's extent or shape changed (`size`, `geometry`, `patch`): spatial
/// structures must refile it. Rust-only: Python lumps this into STATE, which
/// forced consumers to recompute bounds to tell a shape edit from a flag flip.
pub const SHAPE: u8 = 32;
pub const ALL: u8 = MOVED | STATE | VISIBILITY | FACING | TURNED | SHAPE;

/// A lagging consumer is capped at this many pending entries, then refreshed.
pub const PENDING_LIMIT: usize = 1 << 17;

/// A row identity the journal can record. Rows are `u32` slot indices in a
/// store; the store's generation check happens at the consumer.
pub type Row = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cursor(u32);

/// What a consumer gets from [`Journal::drain`].
#[derive(Debug, PartialEq)]
pub enum Drained {
    /// The rows that changed, each with the union of its flags (filtered by
    /// what the consumer watches), in first-change order.
    Rows(Vec<(Row, u8)>),
    /// The consumer fell too far behind: rebuild everything.
    Overflow,
}

#[derive(Debug, Default)]
pub struct Journal {
    log: Vec<(Row, u8)>,
    /// Absolute sequence number of `log[0]`.
    base: u64,
    consumers: HashMap<u32, (u64, u8)>, // id -> (next sequence, watched flags)
    next_id: u32,
}

impl Journal {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a consumer that sees changes recorded from now on.
    pub fn subscribe(&mut self, watch: u8) -> Cursor {
        let id = self.next_id;
        self.next_id += 1;
        self.consumers.insert(id, (self.base + self.log.len() as u64, watch));
        Cursor(id)
    }

    pub fn unsubscribe(&mut self, c: Cursor) {
        self.consumers.remove(&c.0);
        self.trim();
    }

    #[inline]
    pub fn record(&mut self, row: Row, flags: u8) {
        if !self.consumers.is_empty() {
            self.log.push((row, flags));
        }
    }

    pub fn record_many(&mut self, rows: impl IntoIterator<Item = Row>, flags: u8) {
        if !self.consumers.is_empty() {
            self.log.extend(rows.into_iter().map(|r| (r, flags)));
        }
    }

    pub fn drain(&mut self, c: Cursor) -> Drained {
        let head = self.base + self.log.len() as u64;
        let Some(&(next, watch)) = self.consumers.get(&c.0) else { return Drained::Overflow };
        self.consumers.insert(c.0, (head, watch));
        let result = if (head - next) as usize > PENDING_LIMIT {
            Drained::Overflow
        } else {
            let start = (next - self.base) as usize;
            let mut seen: HashMap<Row, usize> = HashMap::new();
            let mut out: Vec<(Row, u8)> = Vec::new();
            for &(row, flags) in &self.log[start..] {
                let f = flags & watch;
                if f == 0 {
                    continue;
                }
                match seen.get(&row) {
                    Some(&i) => out[i].1 |= f,
                    None => {
                        seen.insert(row, out.len());
                        out.push((row, f));
                    }
                }
            }
            Drained::Rows(out)
        };
        self.trim();
        result
    }

    /// Drop the prefix every consumer has seen; cap runaway growth.
    fn trim(&mut self) {
        let head = self.base + self.log.len() as u64;
        let min = self.consumers.values().map(|(n, _)| *n).min().unwrap_or(head);
        // A consumer more than PENDING_LIMIT behind will overflow anyway; let
        // the log forget what only it would have needed.
        let floor = head.saturating_sub(PENDING_LIMIT as u64 + 1);
        let keep_from = min.max(floor).max(self.base);
        let cut = (keep_from - self.base) as usize;
        if cut > 0 {
            self.log.drain(..cut);
            self.base = keep_from;
        }
    }

    pub fn pending_len(&self) -> usize {
        self.log.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_consumer_sees_every_change_once() {
        let mut j = Journal::new();
        j.record(1, MOVED); // before anyone listens: dropped
        let a = j.subscribe(ALL);
        let b = j.subscribe(STATE);
        j.record(3, MOVED);
        j.record(4, STATE);
        j.record(3, FACING);
        assert_eq!(j.drain(a), Drained::Rows(vec![(3, MOVED | FACING), (4, STATE)]));
        assert_eq!(j.drain(a), Drained::Rows(vec![]));
        j.record(5, STATE);
        assert_eq!(j.drain(b), Drained::Rows(vec![(4, STATE), (5, STATE)]));
        assert_eq!(j.drain(a), Drained::Rows(vec![(5, STATE)]));
        assert_eq!(j.pending_len(), 0, "fully drained log is trimmed");
    }

    #[test]
    fn lagging_consumer_overflows_and_log_stays_bounded() {
        let mut j = Journal::new();
        let lazy = j.subscribe(ALL);
        let busy = j.subscribe(ALL);
        for i in 0..(PENDING_LIMIT as u32 + 10) {
            j.record(i, STATE);
            if i % 1000 == 0 {
                let _ = j.drain(busy);
            }
        }
        let _ = j.drain(busy);
        assert!(j.pending_len() <= PENDING_LIMIT + 1);
        assert_eq!(j.drain(lazy), Drained::Overflow);
        j.record(1, MOVED);
        assert_eq!(j.drain(lazy), Drained::Rows(vec![(1, MOVED)]));
    }

    #[test]
    fn no_consumers_no_memory() {
        let mut j = Journal::new();
        for i in 0..1000 {
            j.record(i, STATE);
        }
        assert_eq!(j.pending_len(), 0);
    }
}

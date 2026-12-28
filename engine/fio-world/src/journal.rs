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
//! cursor, when that is at least half of it. A consumer that falls more than
//! [`PENDING_LIMIT`] entries behind is told to refresh everything
//! ([`Drained::Overflow`]), exactly as the Python journal caps a subscriber
//! that stops draining.

use std::collections::HashMap;

use crate::fasthash::FastMap;

/// The object's transform changed.
pub const MOVED: u8 = 1;
/// Something other than the transform that a row is resolved from changed.
pub const STATE: u8 = 2;
/// Whether the object is live changed: its `hidden` (with [`STATE`]), or,
/// alone, the streaming has parked it or brought it back (its record is what
/// it was).
pub const VISIBILITY: u8 = 4;
/// Only the heading (`properties['angle']`) changed.
pub const FACING: u8 = 8;
/// Only a model's turn (`properties['rotation']`) changed.
pub const TURNED: u8 = 16;
/// A brush's extent or shape changed (`size`, `geometry`, `patch`): spatial
/// structures must refile it. Rust-only: Python lumps this into STATE, which
/// forced consumers to recompute bounds to tell a shape edit from a flag flip.
pub const SHAPE: u8 = 32;
/// A thing's simulation tier changed: nothing it is drawn or told by, so not
/// in [`ALL`].
pub const TIER: u8 = 64;
/// The thing was parked when it was written (beside [`MOVED`], [`STATE`],
/// ...): the streaming looks where it belongs now. Not in [`ALL`].
pub const WHILE_PARKED: u8 = 128;
pub const ALL: u8 = MOVED | STATE | VISIBILITY | FACING | TURNED | SHAPE;

/// A lagging consumer is capped at this many pending entries, then refreshed.
pub const PENDING_LIMIT: usize = 1 << 17;

/// A row identity the journal can record. Rows are `u32` slot indices in a
/// store; the store's generation check happens at the consumer.
pub type Row = u32;

/// A consumer's place in one journal. It names its journal too: a cursor
/// shown to another journal (another `World`'s) never reads that journal's
/// consumers -- [`Journal::drain`] answers [`Drained::Overflow`] -- so a
/// cache kept across worlds cannot mistake one world's changes for
/// another's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cursor {
    id: u32,
    journal: u64,
}

/// What a consumer gets from [`Journal::drain`].
#[derive(Debug, PartialEq)]
pub enum Drained {
    /// The rows that changed, each with the union of its flags (filtered by
    /// what the consumer watches), in first-change order.
    Rows(Vec<(Row, u8)>),
    /// The consumer fell too far behind: rebuild everything.
    Overflow,
}

#[derive(Debug)]
pub struct Journal {
    /// This journal's identity, unique in the process ([`Cursor`]).
    uid: u64,
    log: Vec<(Row, u8)>,
    /// Absolute sequence number of `log[0]`.
    base: u64,
    consumers: HashMap<u32, (u64, u8)>, // id -> (next sequence, watched flags)
    next_id: u32,
}

impl Default for Journal {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Journal {
            uid: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            log: Vec::new(),
            base: 0,
            consumers: HashMap::new(),
            next_id: 0,
        }
    }
}

impl Journal {
    pub fn new() -> Self {
        Self::default()
    }

    /// This journal among all there have been in the process.
    pub fn uid(&self) -> u64 {
        self.uid
    }

    /// Whether `c` is a live consumer of this journal.
    pub fn owns(&self, c: Cursor) -> bool {
        c.journal == self.uid && self.consumers.contains_key(&c.id)
    }

    /// Register a consumer that sees changes recorded from now on.
    pub fn subscribe(&mut self, watch: u8) -> Cursor {
        let id = self.next_id;
        self.next_id += 1;
        self.consumers
            .insert(id, (self.base + self.log.len() as u64, watch));
        Cursor {
            id,
            journal: self.uid,
        }
    }

    /// Whether `c` has drained everything recorded (a cursor of another
    /// journal never has).
    pub fn caught_up(&self, c: Cursor) -> bool {
        c.journal == self.uid
            && self
                .consumers
                .get(&c.id)
                .is_some_and(|&(next, _)| next == self.base + self.log.len() as u64)
    }

    /// What has been recorded since `c` last drained, as it was recorded and
    /// left there for it. `None`: another journal's cursor, or one too far
    /// behind.
    pub fn pending(&self, c: Cursor) -> Option<&[(Row, u8)]> {
        let &(next, _) = self.consumers.get(&c.id).filter(|_| self.owns(c))?;
        let behind = (self.base + self.log.len() as u64 - next) as usize;
        (behind <= PENDING_LIMIT).then(|| &self.log[self.log.len() - behind..])
    }

    pub fn unsubscribe(&mut self, c: Cursor) {
        if c.journal != self.uid {
            return;
        }
        self.consumers.remove(&c.id);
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
        self.drain_of(c, |_| true)
    }

    /// [`Journal::drain`] of the rows `of` says are the consumer's; the
    /// others are drained too, and not told. For one to whom most of what is
    /// written is nothing.
    pub fn drain_of(&mut self, c: Cursor, of: impl Fn(Row) -> bool) -> Drained {
        let head = self.base + self.log.len() as u64;
        if c.journal != self.uid {
            return Drained::Overflow;
        }
        let Some(&(next, watch)) = self.consumers.get(&c.id) else {
            return Drained::Overflow;
        };
        self.consumers.insert(c.id, (head, watch));
        let result = if (head - next) as usize > PENDING_LIMIT {
            Drained::Overflow
        } else {
            let start = (next - self.base) as usize;
            fio_prof::tally::rows(self.log.len() - start);
            let mut seen: FastMap<Row, usize> = FastMap::default();
            let mut out: Vec<(Row, u8)> = Vec::new();
            for &(row, flags) in &self.log[start..] {
                let f = flags & watch;
                if f == 0 || !of(row) {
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

    /// [`Journal::drain`] for a consumer with a mark for each row of its own:
    /// `see` is given every record it watches, in order, a row as often as it
    /// was recorded. No list is made. False: it fell too far behind.
    pub fn visit(&mut self, c: Cursor, see: impl FnMut(Row, u8)) -> bool {
        let told = self.peek(c, see);
        if let Some(at) = self
            .consumers
            .get_mut(&c.id)
            .filter(|_| c.journal == self.uid)
        {
            at.0 = self.base + self.log.len() as u64;
            self.trim();
        }
        told
    }

    /// [`Journal::visit`], the consumer left where it is.
    pub fn peek(&self, c: Cursor, mut see: impl FnMut(Row, u8)) -> bool {
        let head = self.base + self.log.len() as u64;
        let at = self.consumers.get(&c.id).filter(|_| c.journal == self.uid);
        let Some(&(next, watch)) = at.filter(|at| head - at.0 <= PENDING_LIMIT as u64) else {
            return false;
        };
        let new = &self.log[(next - self.base) as usize..];
        fio_prof::tally::rows(new.len());
        for &(row, flags) in new {
            if flags & watch != 0 {
                see(row, flags & watch);
            }
        }
        true
    }

    /// Where the log is now, for [`Journal::unsay`].
    pub fn mark(&self) -> u64 {
        self.base + self.log.len() as u64
    }

    /// Nobody is told what was recorded since `mark`: it has been put back.
    /// Who drained some of it is as if they had drained all up to `mark`.
    pub fn unsay(&mut self, mark: u64) {
        self.log.truncate(mark.saturating_sub(self.base) as usize);
        self.base = self.base.min(mark);
        for (next, _) in self.consumers.values_mut() {
            *next = (*next).min(mark);
        }
    }

    /// Drop the prefix every consumer has seen; cap runaway growth.
    fn trim(&mut self) {
        let head = self.base + self.log.len() as u64;
        let min = self
            .consumers
            .values()
            .map(|(n, _)| *n)
            .min()
            .unwrap_or(head);
        // A consumer more than PENDING_LIMIT behind will overflow anyway; let
        // the log forget what only it would have needed.
        let floor = head.saturating_sub(PENDING_LIMIT as u64 + 1);
        let keep_from = min.max(floor).max(self.base);
        let cut = (keep_from - self.base) as usize;
        // What is left is moved down: only once it is less than what goes.
        // Behind a consumer that never drains, every other's drain would
        // move the whole log a few rows.
        if cut > 0 && cut >= self.log.len() / 2 {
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
    fn what_is_unsaid_is_told_to_nobody() {
        let mut j = Journal::new();
        let (reads, late) = (j.subscribe(ALL), j.subscribe(ALL));
        j.record(1, STATE);
        let mark = j.mark();
        j.record(2, STATE);
        assert_eq!(j.drain(reads), Drained::Rows(vec![(1, STATE), (2, STATE)]));
        j.record(2, STATE);
        j.unsay(mark);
        assert_eq!(j.drain(reads), Drained::Rows(vec![]));
        assert_eq!(j.drain(late), Drained::Rows(vec![(1, STATE)]));
        // All had drained past the mark, and the log was trimmed there.
        let mark = j.mark();
        j.record(3, STATE);
        (j.drain(reads), j.drain(late));
        j.unsay(mark);
        j.record(4, STATE);
        assert_eq!(j.drain(reads), Drained::Rows(vec![(4, STATE)]));
        assert_eq!(j.drain(late), Drained::Rows(vec![(4, STATE)]));
    }

    #[test]
    fn a_consumer_is_told_of_its_own_rows_and_has_drained_the_rest() {
        let mut j = Journal::new();
        let a = j.subscribe(MOVED | STATE);
        for (row, flags) in [(4, MOVED), (3, MOVED), (2, MOVED), (4, STATE), (2, FACING)] {
            j.record(row, flags);
        }
        let own = vec![(4, MOVED | STATE), (2, MOVED)];
        assert_eq!(j.drain_of(a, |row| row % 2 == 0), Drained::Rows(own));
        assert!(j.caught_up(a));
    }

    #[test]
    fn each_consumer_sees_every_change_once() {
        let mut j = Journal::new();
        j.record(1, MOVED); // before anyone listens: dropped
        let a = j.subscribe(ALL);
        let b = j.subscribe(STATE);
        j.record(3, MOVED);
        j.record(4, STATE);
        j.record(3, FACING);
        assert_eq!(
            j.drain(a),
            Drained::Rows(vec![(3, MOVED | FACING), (4, STATE)])
        );
        assert_eq!(j.drain(a), Drained::Rows(vec![]));
        j.record(5, STATE);
        assert_eq!(j.drain(b), Drained::Rows(vec![(4, STATE), (5, STATE)]));
        assert_eq!(j.drain(a), Drained::Rows(vec![(5, STATE)]));
        assert_eq!(j.pending_len(), 0, "fully drained log is trimmed");
        assert_eq!(j.pending(a), Some(&[][..]));
        j.record(6, MOVED);
        assert_eq!(j.pending(a), Some(&[(6, MOVED)][..]));
        assert_eq!(j.drain(a), Drained::Rows(vec![(6, MOVED)]), "still there");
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
        assert!(j.pending_len() <= 2 * (PENDING_LIMIT + 1));
        assert_eq!(j.pending(lazy), None);
        assert_eq!(j.drain(lazy), Drained::Overflow);
        j.record(1, MOVED);
        assert_eq!(j.drain(lazy), Drained::Rows(vec![(1, MOVED)]));
    }

    #[test]
    fn read_gives_each_write_as_it_was_made() {
        fn read(j: &mut Journal, a: Cursor, out: &mut Vec<(Row, u8)>) -> bool {
            out.clear();
            j.visit(a, |row, flags| out.push((row, flags)))
        }
        let mut j = Journal::new();
        let a = j.subscribe(MOVED | STATE);
        let mut out = vec![(9, 9)];
        assert!(read(&mut j, a, &mut out) && out.is_empty());
        j.record(3, MOVED | FACING);
        j.record(4, FACING);
        j.record(3, STATE);
        assert!(read(&mut j, a, &mut out));
        assert_eq!(out, [(3, MOVED), (3, STATE)]);
        assert!(read(&mut j, a, &mut out) && out.is_empty());
        for i in 0..PENDING_LIMIT as u32 + 1 {
            j.record(i, STATE);
        }
        assert!(
            !read(&mut j, a, &mut out) && out.is_empty(),
            "too far behind"
        );
        assert!(read(&mut j, a, &mut out), "and from there on as ever");
    }

    #[test]
    fn a_cursor_reads_only_its_own_journal() {
        let mut a = Journal::new();
        let mut b = Journal::new();
        let ca = a.subscribe(ALL);
        let cb = b.subscribe(ALL);
        a.record(1, MOVED);
        b.record(2, STATE);
        assert!(a.owns(ca) && !a.owns(cb) && b.owns(cb) && !b.owns(ca));
        assert_eq!(b.pending(ca), None);
        assert_eq!(b.drain(ca), Drained::Overflow);
        b.unsubscribe(ca);
        assert_eq!(b.drain(cb), Drained::Rows(vec![(2, STATE)]));
        assert_eq!(a.drain(ca), Drained::Rows(vec![(1, MOVED)]));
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

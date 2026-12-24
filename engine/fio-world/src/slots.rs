//! Stable handles over densely packed rows.
//!
//! Tables keep their columns packed (`Vec` per column, no holes) so bulk
//! passes stream contiguous memory. Removing a row swap-removes it, which
//! moves the last row into the hole; a [`Handle`] stays valid across that
//! because it names a *slot*, and the slot maps to the row's current dense
//! index. Generations make a handle to a removed object fail cleanly instead
//! of silently naming whatever reused its slot.

/// A stable reference to an object in a store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Handle {
    pub slot: u32,
    pub gen: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Slots {
    /// slot -> dense row (u32::MAX when free)
    slot_to_row: Vec<u32>,
    gens: Vec<u32>,
    /// dense row -> slot
    row_to_slot: Vec<u32>,
    free: Vec<u32>,
}

const FREE: u32 = u32::MAX;

impl Slots {
    pub fn new() -> Self {
        Self::default()
    }
    #[inline]
    pub fn len(&self) -> usize {
        self.row_to_slot.len()
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.row_to_slot.is_empty()
    }

    /// Allocate a handle for a row about to be pushed at index `len()`.
    pub fn alloc(&mut self) -> Handle {
        let row = self.row_to_slot.len() as u32;
        let slot = match self.free.pop() {
            Some(s) => {
                self.slot_to_row[s as usize] = row;
                s
            }
            None => {
                self.slot_to_row.push(row);
                self.gens.push(0);
                (self.slot_to_row.len() - 1) as u32
            }
        };
        self.row_to_slot.push(slot);
        Handle {
            slot,
            gen: self.gens[slot as usize],
        }
    }

    /// Dense row of a live handle.
    #[inline]
    pub fn row(&self, h: Handle) -> Option<usize> {
        fio_prof::tally::lookup();
        let s = h.slot as usize;
        if s < self.gens.len() && self.gens[s] == h.gen && self.slot_to_row[s] != FREE {
            Some(self.slot_to_row[s] as usize)
        } else {
            None
        }
    }

    /// Handle of a dense row.
    #[inline]
    pub fn handle(&self, row: usize) -> Handle {
        let slot = self.row_to_slot[row];
        Handle {
            slot,
            gen: self.gens[slot as usize],
        }
    }

    /// Row of a raw slot index (as recorded by the journal), if live.
    #[inline]
    pub fn row_of_slot(&self, slot: u32) -> Option<usize> {
        fio_prof::tally::lookup();
        let r = *self.slot_to_row.get(slot as usize)?;
        (r != FREE).then_some(r as usize)
    }

    /// Free `h`. Returns `(removed_row, moved_from)`: the caller must
    /// `swap_remove(removed_row)` on every column; if `moved_from` is `Some`,
    /// the row formerly at that index now lives at `removed_row`.
    pub fn free(&mut self, h: Handle) -> Option<(usize, Option<usize>)> {
        let row = self.row(h)?;
        let last = self.row_to_slot.len() - 1;
        let slot = h.slot as usize;
        self.slot_to_row[slot] = FREE;
        self.gens[slot] = self.gens[slot].wrapping_add(1);
        self.free.push(h.slot);
        self.row_to_slot.swap_remove(row);
        if row != last {
            let moved_slot = self.row_to_slot[row];
            self.slot_to_row[moved_slot as usize] = row as u32;
            Some((row, Some(last)))
        } else {
            Some((row, None))
        }
    }

    /// Free `hs`, whose rows are `rows` ascending, the rows after them
    /// moving up in their order. Their slots are used again as if they had
    /// been freed one after another.
    pub fn free_rows(&mut self, hs: &[Handle], rows: &[usize]) {
        for h in hs {
            let slot = h.slot as usize;
            self.slot_to_row[slot] = FREE;
            self.gens[slot] = self.gens[slot].wrapping_add(1);
            self.free.push(h.slot);
        }
        take_rows(&mut self.row_to_slot, rows);
        self.renumber(rows.first());
    }

    /// The last rows, in the order of `to`, each to its row there.
    pub fn place_last(&mut self, to: &[usize]) {
        place_last(&mut self.row_to_slot, to);
        self.renumber(to.iter().min());
    }

    fn renumber(&mut self, from: Option<&usize>) {
        let Some(&from) = from else { return };
        for (row, &slot) in self.row_to_slot.iter().enumerate().skip(from) {
            self.slot_to_row[slot as usize] = row as u32;
        }
    }

    pub fn clear(&mut self) {
        for (s, r) in self.slot_to_row.iter_mut().enumerate() {
            if *r != FREE {
                *r = FREE;
                self.gens[s] = self.gens[s].wrapping_add(1);
                self.free.push(s as u32);
            }
        }
        self.row_to_slot.clear();
    }
}

/// Take the values at `rows` (ascending) out of a column, the others kept in
/// their order: one pass, however many go.
pub(crate) fn take_rows<T>(column: &mut Vec<T>, rows: &[usize]) -> Vec<T> {
    let first = match rows {
        [] => return Vec::new(),
        [row] => return vec![column.remove(*row)],
        [first, ..] => *first,
    };
    let mut out = Vec::with_capacity(rows.len());
    let mut going = rows.iter().copied().peekable();
    for (row, v) in (first..).zip(column.split_off(first)) {
        if going.next_if_eq(&row).is_some() {
            out.push(v);
        } else {
            column.push(v);
        }
    }
    out
}

/// The last values of a column, in the order of `to`, each to its row there,
/// the others kept in their order: the inverse of [`take_rows`].
pub(crate) fn place_last<T>(column: &mut Vec<T>, to: &[usize]) {
    let added = column.split_off(column.len() - to.len());
    let mut added: Vec<(usize, T)> = to.iter().copied().zip(added).collect();
    added.sort_unstable_by_key(|a| a.0);
    let Some(&(first, _)) = added.first() else {
        return;
    };
    if added.len() == 1 {
        column.extend(added.into_iter().map(|a| a.1));
        return column[first..].rotate_right(1);
    }
    let mut rest = column.split_off(first).into_iter();
    for (row, v) in added {
        let between = row - column.len();
        column.extend(rest.by_ref().take(between));
        column.push(v);
    }
    column.extend(rest);
}

/// Rows named one after another, each as they stand once those before it are
/// gone (a run of an undo step's removals), against the rows as they stood
/// before any went. A count over the rows still there, halved (Fenwick's
/// tree): N of them cost N looks, not N passes.
pub(crate) struct Turns(Vec<u32>);

impl Turns {
    pub fn new(rows: usize) -> Turns {
        // Every node counts the rows of its own span, all of them there.
        Turns((0..=rows).map(|i| (i & i.wrapping_neg()) as u32).collect())
    }

    /// Take the `nth` of the rows still there: the row it was at first.
    pub fn take_nth(&mut self, nth: usize) -> usize {
        let (mut at, mut left) = (0, nth as u32);
        let mut step = (self.0.len() - 1)
            .checked_ilog2()
            .map_or(0, |b| 1usize << b);
        while step > 0 {
            if at + step < self.0.len() && self.0[at + step] <= left {
                at += step;
                left -= self.0[at];
            }
            step /= 2;
        }
        self.take(at);
        at
    }

    /// Take the row that was at `row` at first: how many still there are
    /// before it.
    pub fn take_row(&mut self, row: usize) -> usize {
        let (mut i, mut before) = (row, 0);
        while i > 0 {
            before += self.0[i];
            i &= i - 1;
        }
        self.take(row);
        before as usize
    }

    fn take(&mut self, row: usize) {
        let mut i = row + 1;
        while i < self.0.len() {
            self.0[i] -= 1;
            i += i & i.wrapping_neg();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_survive_swap_remove() {
        let mut s = Slots::new();
        let a = s.alloc();
        let b = s.alloc();
        let c = s.alloc();
        assert_eq!(s.free(a), Some((0, Some(2))));
        assert_eq!(s.row(a), None);
        assert_eq!(s.row(c), Some(0));
        assert_eq!(s.row(b), Some(1));
        let d = s.alloc();
        assert_eq!(d.slot, a.slot, "slot reused");
        assert_ne!(d.gen, a.gen, "generation bumped");
        assert_eq!(s.row(d), Some(2));
        assert_eq!(s.handle(2), d);
        assert_eq!(s.free(d), Some((2, None)));
    }

    #[test]
    fn moved_rows_keep_handles() {
        let mut s = Slots::new();
        let h: Vec<Handle> = (0..5).map(|_| s.alloc()).collect();
        let rows = |s: &Slots| h.iter().map(|&h| s.row(h)).collect::<Vec<_>>();
        s.place_last(&[3, 0]);
        assert_eq!(rows(&s), [Some(1), Some(2), Some(4), Some(3), Some(0)]);
        s.free_rows(&[h[2], h[0]], &[1, 4]);
        assert_eq!(rows(&s), [None, Some(1), None, Some(2), Some(0)]);
        assert_eq!(s.handle(2), h[3]);
        assert_eq!(s.alloc().slot, h[0].slot, "the last freed first");
    }

    #[test]
    fn turns_are_removals_one_after_another() {
        for n in [1, 2, 7, 64, 100] {
            for step in [1, 3, 5, 11] {
                let (mut nth, mut row) = (Turns::new(n), Turns::new(n));
                let mut left: Vec<usize> = (0..n).collect();
                for i in 0..n {
                    let k = (i * step + 7) % left.len();
                    let was = left.remove(k);
                    assert_eq!((nth.take_nth(k), row.take_row(was)), (was, k), "{n} {i}");
                }
            }
        }
    }

    #[test]
    fn clear_invalidates_everything() {
        let mut s = Slots::new();
        let a = s.alloc();
        s.clear();
        assert_eq!(s.row(a), None);
        assert!(s.is_empty());
    }
}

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

    /// Free `h`, the rows after its closing up in their order. Returns the
    /// removed row: the caller must `remove` it from every column.
    pub fn free_ordered(&mut self, h: Handle) -> Option<usize> {
        let row = self.row(h)?;
        let slot = h.slot as usize;
        self.slot_to_row[slot] = FREE;
        self.gens[slot] = self.gens[slot].wrapping_add(1);
        self.free.push(h.slot);
        self.row_to_slot.remove(row);
        self.renumber(row);
        Some(row)
    }

    /// Put the last row at `row`, those from there on after it (callers move
    /// their columns too).
    pub fn move_last_to(&mut self, row: usize) {
        if let Some(slot) = self.row_to_slot.pop() {
            self.row_to_slot.insert(row, slot);
            self.renumber(row);
        }
    }

    /// The rows from `from` on have moved.
    fn renumber(&mut self, from: usize) {
        for (&slot, row) in self.row_to_slot[from..].iter().zip(from as u32..) {
            self.slot_to_row[slot as usize] = row;
        }
    }

    /// Exchange two dense rows (callers swap their columns too). Used to keep
    /// authored order stable for save/load parity.
    pub fn swap_rows(&mut self, a: usize, b: usize) {
        self.row_to_slot.swap(a, b);
        self.slot_to_row[self.row_to_slot[a] as usize] = a as u32;
        self.slot_to_row[self.row_to_slot[b] as usize] = b as u32;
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
    fn rows_close_up_in_order_and_are_put_between() {
        let mut s = Slots::new();
        let [a, b, c, d] = [(); 4].map(|_| s.alloc());
        assert_eq!(s.free_ordered(b), Some(1));
        assert_eq!(s.free_ordered(b), None);
        assert_eq!(
            [a, b, c, d].map(|h| s.row(h)),
            [Some(0), None, Some(1), Some(2)]
        );
        let e = s.alloc();
        assert_eq!((e.slot, e.gen), (b.slot, b.gen + 1));
        s.move_last_to(1);
        assert_eq!([a, e, c, d].map(|h| s.row(h)), [0, 1, 2, 3].map(Some));
        assert_eq!([0, 1, 2, 3].map(|r| s.handle(r)), [a, e, c, d]);
    }

    #[test]
    fn swap_rows_keeps_handles() {
        let mut s = Slots::new();
        let a = s.alloc();
        let b = s.alloc();
        s.swap_rows(0, 1);
        assert_eq!(s.row(a), Some(1));
        assert_eq!(s.row(b), Some(0));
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

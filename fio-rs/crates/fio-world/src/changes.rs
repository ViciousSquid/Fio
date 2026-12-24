//! What changed, as a list: a reader goes through the rows that did, and
//! never through those that did not to find that out. Each reader keeps how
//! far it has read ([`Seen`]), so any number of them can read one list.

use std::sync::atomic::{AtomicU64, Ordering};

/// Changes held for readers. One further behind than this looks at
/// everything, once.
const MOST: usize = 4096;

/// The rows that changed, in order (one that changed twice is there twice).
#[derive(Debug)]
pub struct Changes<T> {
    id: u64,
    /// How many came before `rows`.
    first: u64,
    rows: Vec<T>,
}

/// How far a reader has read (at first, and of another list: not at all).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    id: u64,
    at: u64,
}

fn new_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl<T> Default for Changes<T> {
    fn default() -> Self {
        Changes {
            id: new_id(),
            first: 0,
            rows: Vec::new(),
        }
    }
}

/// A copy is a list of its own: what is written to one is not in the other.
impl<T> Clone for Changes<T> {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl<T> Changes<T> {
    pub fn push(&mut self, row: T) {
        if self.rows.len() == MOST {
            self.first += MOST as u64;
            self.rows.clear();
        }
        self.rows.push(row);
    }

    /// Everything may have changed: each reader looks at all of it.
    pub fn everything(&mut self) {
        *self = Self::default();
    }

    /// What changed since `seen`, which is brought up to now. `None`: the
    /// list does not go back so far, and anything may have.
    pub fn since(&self, seen: &mut Seen) -> Option<&[T]> {
        let was = *seen;
        *seen = Seen {
            id: self.id,
            at: self.first + self.rows.len() as u64,
        };
        let at = was
            .at
            .checked_sub(self.first)
            .filter(|_| was.id == self.id)?;
        self.rows.get(at as usize..)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reader_is_given_what_it_has_not_read() {
        let mut c = Changes::default();
        let (mut a, mut b) = (Seen::default(), Seen::default());
        c.push(1);
        assert_eq!(c.since(&mut a), None, "a new reader looks at everything");
        assert_eq!(c.since(&mut a), Some(&[][..]));
        c.push(2);
        c.push(3);
        assert_eq!(c.since(&mut a), Some(&[2, 3][..]));
        assert_eq!(c.since(&mut b), None);
        // Further behind than is kept.
        (0..MOST).for_each(|_| c.push(4));
        assert_eq!(c.since(&mut a), None);
        c.push(5);
        assert_eq!(c.since(&mut a), Some(&[5][..]));
        // Another list, or this one begun again.
        assert_eq!(c.clone().since(&mut b), None);
        c.everything();
        assert_eq!(c.since(&mut a), None);
    }
}

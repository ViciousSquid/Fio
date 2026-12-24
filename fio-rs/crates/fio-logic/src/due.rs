//! What is due, and when: whoever waits is looked at when their time comes,
//! and not before. A tick with nothing due costs one comparison, however many
//! wait.

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;

#[derive(Clone, Copy, Debug)]
struct At(f64);

impl PartialEq for At {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for At {}
impl PartialOrd for At {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for At {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// Times, each with the number of whoever waits for it. One that no longer
/// does stays until its time comes: the owner checks.
#[derive(Clone, Debug, Default)]
pub struct Due(BinaryHeap<Reverse<(At, u64)>>);

impl Due {
    /// `who` is due at `at` (never, if that is no number).
    pub fn push(&mut self, at: f64, who: u64) {
        if !at.is_nan() {
            self.0.push(Reverse((At(at), who)));
        }
    }

    /// Everyone due by `now` that has not been given yet, into `out`, the
    /// lowest number first and each once. Whether there is any.
    pub fn take(&mut self, now: f64, out: &mut Vec<u64>) -> bool {
        out.clear();
        while self.0.peek().is_some_and(|Reverse((at, _))| at.0 <= now) {
            out.extend(self.0.pop().map(|Reverse((_, who))| who));
        }
        out.sort_unstable();
        out.dedup();
        !out.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_given_once_when_its_time_comes_in_order_of_number() {
        let mut due = Due::default();
        for (at, who) in [
            (2.0, 1),
            (1.0, 7),
            (1.0, 3),
            (f64::NAN, 9),
            (0.5, 7),
            (f64::INFINITY, 4),
        ] {
            due.push(at, who);
        }
        let mut out = vec![99];
        assert!(!due.take(0.4, &mut out));
        assert!(out.is_empty());
        assert!(due.take(1.0, &mut out));
        assert_eq!(out, [3, 7]);
        assert!(!due.take(1.5, &mut out));
        assert!(due.take(1e300, &mut out));
        assert_eq!(out, [1]);
        assert_eq!(due.len(), 1);
    }
}

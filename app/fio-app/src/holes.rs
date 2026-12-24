//! The parts of a pool that nothing uses, to be used again. Those that touch
//! are one, and what is put in follows what was put in before it while there
//! is room: a cell's brushes come in together, lie side by side, and are one
//! range to write, then and when they go.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub struct Holes {
    /// Length by start, no two touching.
    at: BTreeMap<u32, u32>,
    /// The same as (length, start).
    by_len: BTreeSet<(u32, u32)>,
    /// Where the last one taken ends.
    next: u32,
}

impl Holes {
    pub fn clear(&mut self) {
        *self = Holes::default();
    }

    fn put(&mut self, start: u32, len: u32) {
        if len > 0 {
            self.at.insert(start, len);
            self.by_len.insert((len, start));
        }
    }

    fn remove(&mut self, start: u32) -> Option<u32> {
        let len = self.at.remove(&start)?;
        self.by_len.remove(&(len, start));
        Some(len)
    }

    /// Nothing uses `start..start + len` any more.
    pub fn give(&mut self, mut start: u32, mut len: u32) {
        if let Some(after) = self.remove(start + len) {
            len += after;
        }
        let before = self.at.range(..start).next_back();
        if let Some((&s, _)) = before.filter(|(s, l)| **s + **l == start) {
            len += self.remove(s).unwrap_or(0);
            start = s;
        }
        self.put(start, len);
    }

    /// `len` in a row: on from the last taken, else the start of the longest
    /// hole. `None`: there is none so long.
    pub fn take(&mut self, len: u32) -> Option<u32> {
        let on = self.at.get(&self.next).filter(|l| **l >= len);
        let start = match on {
            Some(_) => self.next,
            None => self.by_len.last().filter(|(l, _)| *l >= len)?.1,
        };
        let whole = self.remove(start)?;
        self.next = start + len;
        self.put(self.next, whole - len);
        Some(start)
    }

    /// Just `start..start + len`, if all of it is free.
    pub fn take_at(&mut self, start: u32, len: u32) -> bool {
        let hole = self.at.range(..=start).next_back().map(|(&s, &l)| (s, l));
        let Some((s, l)) = hole.filter(|(s, l)| start + len <= s + l) else {
            return false;
        };
        self.remove(s);
        self.put(s, start - s);
        self.put(start + len, s + l - start - len);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holes_that_touch_are_one_and_are_filled_in_a_row() {
        let mut h = Holes::default();
        assert_eq!(h.take(1), None);
        h.give(10, 5);
        h.give(20, 5);
        h.give(15, 5);
        assert_eq!(h.at, BTreeMap::from([(10, 15)]));
        h.give(100, 6);
        assert_eq!((h.take(4), h.take(4)), (Some(10), Some(14)));
        // No room there: the longest there is.
        h.give(200, 9);
        assert_eq!((h.take(8), h.take(8)), (Some(200), None));
        assert!(!h.take_at(24, 2) && !h.take_at(17, 2));
        assert!(h.take_at(102, 2));
        assert_eq!(
            h.at,
            BTreeMap::from([(18, 7), (100, 2), (104, 2), (208, 1)])
        );
        assert_eq!(h.by_len.len(), h.at.len());
    }

    /// Against a map of what is used, over many turns.
    #[test]
    fn nothing_is_handed_out_twice() {
        let (mut h, mut used) = (Holes::default(), vec![false; 512]);
        h.give(0, 512);
        let mut out: Vec<(u32, u32)> = Vec::new();
        let mut seed = 7u32;
        for _ in 0..4000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = (seed >> 16) % 24 + 1;
            let took = match seed >> 29 {
                0..=3 => h.take(n).map(|s| (s, n)),
                4 => {
                    let s = (seed >> 8) % 488;
                    h.take_at(s, n).then_some((s, n))
                }
                _ if out.is_empty() => None,
                _ => {
                    let (s, n) = out.swap_remove(seed as usize / 64 % out.len());
                    h.give(s, n);
                    used[s as usize..(s + n) as usize].fill(false);
                    None
                }
            };
            if let Some((s, n)) = took {
                let of = &mut used[s as usize..(s + n) as usize];
                assert!(of.iter().all(|u| !u));
                of.fill(true);
                out.push((s, n));
            }
            let free: u32 = h.at.values().sum();
            assert_eq!(free as usize, used.iter().filter(|u| !**u).count());
        }
    }
}

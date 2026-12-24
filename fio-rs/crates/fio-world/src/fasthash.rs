//! A fast hasher for maps keyed by handles and object refs (small
//! integers): the multiply-rotate hash rustc uses (FxHash), instead of the
//! standard library's SipHash, which is built to resist hash flooding from
//! untrusted keys and costs several times more per lookup. Keys here come
//! from the World's own slot tables, never from outside.
//!
//! Only for maps whose iteration order is never observed (or is kept in a
//! separate order list): the hash is fixed, so it is deterministic anyway.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

#[derive(Default, Clone, Copy)]
pub struct FxHasher {
    hash: u64,
}

impl FxHasher {
    #[inline]
    fn add(&mut self, w: u64) {
        self.hash = (self.hash.rotate_left(5) ^ w).wrapping_mul(SEED);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.add(u64::from_le_bytes(c.try_into().expect("8 bytes")));
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut b = [0u8; 8];
            b[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(b));
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }
    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.add(u64::from(i));
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
    #[inline]
    fn write_isize(&mut self, i: isize) {
        self.add(i as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        // (A map asked for a key asks for its hash once.)
        fio_prof::tally::lookup();
        self.hash
    }
}

pub type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;
pub type FastSet<K> = HashSet<K, BuildHasherDefault<FxHasher>>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Handle, ObjectRef};

    #[test]
    fn handles_spread_and_look_up() {
        let mut m: FastMap<ObjectRef, usize> = FastMap::default();
        for slot in 0..10_000u32 {
            let h = Handle {
                slot,
                gen: slot % 3,
            };
            m.insert(ObjectRef::Brush(h), slot as usize);
            m.insert(ObjectRef::Thing(h), slot as usize + 1);
        }
        assert_eq!(m.len(), 20_000);
        let h = Handle { slot: 77, gen: 2 };
        assert_eq!(m.get(&ObjectRef::Thing(h)), Some(&78));
        assert_eq!(m.get(&ObjectRef::Brush(Handle { slot: 77, gen: 0 })), None);
    }
}

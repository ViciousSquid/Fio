//! Objects filed under a word of theirs (a name, a group, a type): who has
//! it, found without a look at the others. Made of the whole store when first
//! asked, and kept from then on by the store's own writes, the only ones.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

#[derive(Debug, Default)]
pub(crate) struct Filed(OnceLock<Table>);

#[derive(Debug, Default)]
struct Table {
    /// The slots under each word.
    slots: HashMap<Box<str>, BTreeSet<u32>>,
    /// The word of each slot; empty: none, and it is filed nowhere.
    words: Vec<Box<str>>,
}

impl Table {
    fn file(&mut self, slot: u32, word: &str) {
        let s = slot as usize;
        if self.words.len() <= s {
            if word.is_empty() {
                return;
            }
            self.words.resize(s + 1, "".into());
        }
        if *self.words[s] == *word {
            return;
        }
        let was = std::mem::replace(&mut self.words[s], word.into());
        if let Some(set) = self.slots.get_mut(&was) {
            set.remove(&slot);
            if set.is_empty() {
                self.slots.remove(&was);
            }
        }
        if !word.is_empty() {
            self.slots.entry(word.into()).or_default().insert(slot);
        }
    }
}

impl Filed {
    /// `slot` has this word now (empty: none, or it is gone). Not asked for
    /// while nobody has looked anything up.
    pub fn note<'a>(&mut self, slot: u32, word: impl FnOnce() -> &'a str) {
        if let Some(t) = self.0.get_mut() {
            t.file(slot, word());
        }
    }

    /// Every slot that has a word; `all` as for [`Filed::under`].
    pub fn any<'a>(
        &self,
        all: impl Iterator<Item = (u32, &'a str)>,
    ) -> impl Iterator<Item = u32> + '_ {
        self.table(all).slots.values().flatten().copied()
    }

    fn table<'a>(&self, all: impl Iterator<Item = (u32, &'a str)>) -> &Table {
        self.0.get_or_init(|| {
            let mut t = Table::default();
            all.for_each(|(slot, word)| t.file(slot, word));
            t
        })
    }

    /// How many slots are under `word`; `all` as for [`Filed::under`].
    pub fn count<'a>(&self, word: &str, all: impl Iterator<Item = (u32, &'a str)>) -> usize {
        self.table(all).slots.get(word).map_or(0, BTreeSet::len)
    }

    /// The slots under `word`; `all`: every slot and its word, read the
    /// first time.
    pub fn under<'a>(
        &self,
        word: &str,
        all: impl Iterator<Item = (u32, &'a str)>,
    ) -> impl Iterator<Item = u32> + '_ {
        let table = self.table(all);
        table.slots.get(word).into_iter().flatten().copied()
    }
}

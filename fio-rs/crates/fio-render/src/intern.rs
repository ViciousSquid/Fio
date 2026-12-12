//! Dense ids for names and recipes, assigned in first-sight order.
//!
//! The Python tables intern with a `dict` and a `list`: the id of a key is
//! `len(list)` the first time it is seen. Because ids are hashed
//! (`sprite_key_id`, `model_recipe_id`) and compared across checkouts, the
//! *order in which rows are resolved* is part of the contract; the tables
//! resolve rows in slot order exactly as Python does, and this type only has
//! to count the same way.

use std::collections::HashMap;
use std::hash::Hash;

#[derive(Clone, Debug)]
pub struct Interner<K: Clone + Eq + Hash> {
    ids: HashMap<K, i32>,
    keys: Vec<K>,
    /// The id the first key gets (0 for textures, sprites and models; 1 for
    /// CUSTOM effect paths and light cookies, whose 0 means "none").
    base: i32,
}

impl<K: Clone + Eq + Hash> Default for Interner<K> {
    fn default() -> Self {
        Self::new(0)
    }
}

impl<K: Clone + Eq + Hash> Interner<K> {
    pub fn new(base: i32) -> Self {
        Interner { ids: HashMap::new(), keys: Vec::new(), base }
    }
    /// The id of `key`, assigning the next one on first sight.
    pub fn intern(&mut self, key: K) -> i32 {
        if let Some(&id) = self.ids.get(&key) {
            return id;
        }
        let id = self.base + self.keys.len() as i32;
        self.ids.insert(key.clone(), id);
        self.keys.push(key);
        id
    }
    pub fn get(&self, key: &K) -> Option<i32> {
        self.ids.get(key).copied()
    }
    pub fn contains(&self, key: &K) -> bool {
        self.ids.contains_key(key)
    }
    /// The interned keys, indexed by `id - base`.
    pub fn keys(&self) -> &[K] {
        &self.keys
    }
    pub fn key(&self, id: i32) -> Option<&K> {
        usize::try_from(id - self.base).ok().and_then(|i| self.keys.get(i))
    }
    pub fn len(&self) -> usize {
        self.keys.len()
    }
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_sight_order() {
        let mut i: Interner<String> = Interner::new(0);
        assert_eq!(i.intern("b".into()), 0);
        assert_eq!(i.intern("a".into()), 1);
        assert_eq!(i.intern("b".into()), 0);
        assert_eq!(i.keys(), ["b".to_string(), "a".to_string()]);
        let mut j: Interner<String> = Interner::new(1);
        assert_eq!(j.intern("x".into()), 1);
        assert_eq!(j.key(1).map(String::as_str), Some("x"));
        assert_eq!(j.key(0), None);
    }
}

//! Object keys, shared.
//!
//! A big map holds hundreds of thousands of object keys but only a few
//! hundred distinct ones (`pos`, `size`, `textures`, a face's `top` ...).
//! Holding each as its own `String` costs an allocation on every parse and
//! on every copy of a record (undo snapshots, Play's authored state, saves).
//! A [`Key`] names one interned copy of its text instead: copying it copies
//! a pointer, and equal keys share their bytes.
//!
//! The interner keeps what it is given for the life of the process, so it
//! is bounded: only keys up to [`MAX_SHARED_LEN`] bytes are shared, at most
//! [`MAX_SHARED`] distinct ones. Past either limit a key holds its own copy,
//! as a `String` did; the two kinds are equal, hash and order alike.

use std::borrow::Borrow;
use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::ops::Deref;
use std::sync::{OnceLock, RwLock};

/// Longest key the interner shares.
pub const MAX_SHARED_LEN: usize = 48;
/// Most distinct keys the interner keeps (a few MB at worst).
pub const MAX_SHARED: usize = 1 << 16;

/// A JSON object key: text, shared when it can be.
#[derive(Clone)]
pub struct Key(Repr);

#[derive(Clone)]
enum Repr {
    Shared(&'static str),
    Own(Box<str>),
}

impl Key {
    /// The key for `s`: the shared copy if the interner holds or takes it.
    pub fn new(s: &str) -> Key {
        match shared(s) {
            Some(k) => Key(Repr::Shared(k)),
            None => Key(Repr::Own(s.into())),
        }
    }
    #[inline]
    pub fn as_str(&self) -> &str {
        match &self.0 {
            Repr::Shared(s) => s,
            Repr::Own(s) => s,
        }
    }
    /// Whether this key shares the interner's copy.
    pub fn is_shared(&self) -> bool {
        matches!(self.0, Repr::Shared(_))
    }
}

impl Deref for Key {
    type Target = str;
    #[inline]
    fn deref(&self) -> &str {
        self.as_str()
    }
}
impl AsRef<str> for Key {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}
impl Borrow<str> for Key {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}
impl PartialEq for Key {
    #[inline]
    fn eq(&self, other: &Key) -> bool {
        match (&self.0, &other.0) {
            // One interned copy per text: different copies, different text.
            (Repr::Shared(a), Repr::Shared(b)) => std::ptr::eq(*a, *b),
            _ => self.as_str() == other.as_str(),
        }
    }
}
impl Eq for Key {}
impl PartialEq<str> for Key {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}
impl PartialEq<&str> for Key {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}
impl PartialEq<String> for Key {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}
impl PartialEq<Key> for str {
    fn eq(&self, other: &Key) -> bool {
        self == other.as_str()
    }
}
impl PartialEq<Key> for &str {
    fn eq(&self, other: &Key) -> bool {
        *self == other.as_str()
    }
}
impl PartialEq<Key> for String {
    fn eq(&self, other: &Key) -> bool {
        self.as_str() == other.as_str()
    }
}
impl Hash for Key {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.as_str().hash(h)
    }
}
impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Key) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Key {
    fn cmp(&self, other: &Key) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}
impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
impl From<&str> for Key {
    fn from(s: &str) -> Key {
        Key::new(s)
    }
}
impl From<&String> for Key {
    fn from(s: &String) -> Key {
        Key::new(s)
    }
}
impl From<String> for Key {
    fn from(s: String) -> Key {
        match shared(&s) {
            Some(k) => Key(Repr::Shared(k)),
            None => Key(Repr::Own(s.into_boxed_str())),
        }
    }
}
impl From<Box<str>> for Key {
    fn from(s: Box<str>) -> Key {
        match shared(&s) {
            Some(k) => Key(Repr::Shared(k)),
            None => Key(Repr::Own(s)),
        }
    }
}
impl From<&Key> for Key {
    fn from(k: &Key) -> Key {
        k.clone()
    }
}
impl From<Key> for String {
    fn from(k: Key) -> String {
        match k.0 {
            Repr::Shared(s) => s.to_string(),
            Repr::Own(s) => s.into_string(),
        }
    }
}

/// FxHash (rustc's): keys are short and trusted not to be adversarial
/// beyond the interner's cap.
#[derive(Default)]
struct Fx(u64);
impl Hasher for Fx {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}
type Set = HashSet<&'static str, BuildHasherDefault<Fx>>;

fn global() -> &'static RwLock<Set> {
    static G: OnceLock<RwLock<Set>> = OnceLock::new();
    G.get_or_init(|| RwLock::new(Set::default()))
}

thread_local! {
    /// This thread's view of the interner: most lookups end here, unlocked.
    static LOCAL: RefCell<Set> = RefCell::new(Set::default());
}

/// The interner's copy of `s`, taking one if there is room.
fn shared(s: &str) -> Option<&'static str> {
    if s.len() > MAX_SHARED_LEN {
        return None;
    }
    if let Some(k) = LOCAL.with(|l| l.borrow().get(s).copied()) {
        return Some(k);
    }
    let found = global().read().ok()?.get(s).copied();
    let k = match found {
        Some(k) => k,
        None => {
            let mut g = global().write().ok()?;
            match g.get(s).copied() {
                Some(k) => k,
                None if g.len() < MAX_SHARED => {
                    let k: &'static str = Box::leak(s.into());
                    g.insert(k);
                    k
                }
                None => return None,
            }
        }
    };
    LOCAL.with(|l| l.borrow_mut().insert(k));
    Some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_keys_share_one_copy() {
        let a = Key::new("textures");
        let b = Key::from(String::from("textures"));
        assert!(a.is_shared() && b.is_shared());
        assert_eq!(a.as_ptr(), b.as_ptr());
        assert_eq!(a, b);
        assert_eq!(a, "textures");
        assert_ne!(a, Key::new("texture"));
    }

    #[test]
    fn long_keys_hold_their_own_copy_and_still_compare() {
        let long = "k".repeat(MAX_SHARED_LEN + 1);
        let a = Key::new(&long);
        assert!(!a.is_shared());
        assert_eq!(a, Key::from(long.clone()));
        assert_eq!(String::from(a), long);
    }

    #[test]
    fn keys_from_other_threads_are_the_same_copy() {
        let here = Key::new("io_connections");
        let there = std::thread::spawn(|| Key::new("io_connections")).join().unwrap();
        assert_eq!(here.as_ptr(), there.as_ptr());
    }
}

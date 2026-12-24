//! What a stage of the tick looks at, counted: the rows it goes over, the
//! records it opens, the handles and keys it looks up. Time says what a stage
//! costs on the map at hand; this says whether it grows with the map
//! (ARCHITECTURE, "No reaching back").
//!
//! In a release build there is nothing of it: every function is empty. In a
//! debug build it counts what the thread that called [`begin`] does, so a
//! test that counts runs with one worker.
//!
//! `FIO_TALLY=<stage>` in the environment has [`take`] print who looked in
//! that stage, and how often (slow).
//!
//! ```
//! use fio_prof::tally;
//! tally::begin();
//! tally::stage("doors");
//! tally::rows(3);
//! tally::record();
//! let seen = tally::take();
//! if cfg!(debug_assertions) {
//!     assert_eq!((seen[0].0, seen[0].1.rows, seen[0].1.records), ("doors", 3, 1));
//! }
//! ```

/// What was looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Looked {
    /// Rows of a table or a list gone over.
    pub rows: u64,
    /// Times a record (`fio_json::Map`) was read by key, or gone through.
    pub records: u64,
    /// Handles and keys resolved to a row.
    pub lookups: u64,
}

impl Looked {
    pub fn total(&self) -> u64 {
        self.rows + self.records + self.lookups
    }
}

#[cfg(debug_assertions)]
mod on {
    use super::Looked;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    thread_local! {
        pub static ON: Cell<bool> = const { Cell::new(false) };
        static NOW: Cell<usize> = const { Cell::new(0) };
        /// The stage whose callers are noted, by its number.
        static TRACED: Cell<Option<usize>> = const { Cell::new(None) };
        static CALLERS: RefCell<BTreeMap<String, u64>> = const { RefCell::new(BTreeMap::new()) };
        static SEEN: RefCell<Vec<(&'static str, Looked)>> = const { RefCell::new(Vec::new()) };
    }

    pub fn add(f: impl FnOnce(&mut Looked)) {
        if ON.get() {
            SEEN.with_borrow_mut(|s| f(&mut s[NOW.get()].1));
            if TRACED.get() == Some(NOW.get()) {
                trace();
            }
        }
    }

    /// Who is looking: the innermost of Fio's own functions, five deep.
    fn trace() {
        let all = std::backtrace::Backtrace::force_capture().to_string();
        let names = all
            .lines()
            .filter_map(|l| l.trim().split_once(": ").map(|(_, name)| name));
        let own =
            names.filter(|n| n.contains("fio_") && !n.contains("tally") && !n.contains("hash"));
        let who: Vec<&str> = own.take(5).collect();
        CALLERS.with_borrow_mut(|c| *c.entry(who.join(" < ")).or_default() += 1);
    }

    pub fn stage(name: &'static str) {
        if !ON.get() {
            return;
        }
        SEEN.with_borrow_mut(|s| {
            let at = s.iter().position(|(n, _)| *n == name).unwrap_or(s.len());
            if at == s.len() {
                s.push((name, Looked::default()));
            }
            NOW.set(at);
            if std::env::var("FIO_TALLY").is_ok_and(|v| v == name) {
                TRACED.set(Some(at));
            }
        });
    }

    /// The stage before, when anything is counted.
    pub fn within(name: &'static str) -> Option<&'static str> {
        if !ON.get() {
            return None;
        }
        let was = SEEN.with_borrow(|s| s[NOW.get()].0);
        stage(name);
        Some(was)
    }

    pub fn begin() {
        SEEN.with_borrow_mut(|s| *s = vec![("", Looked::default())]);
        NOW.set(0);
        ON.set(true);
    }

    pub fn take() -> Vec<(&'static str, Looked)> {
        ON.set(false);
        TRACED.set(None);
        let mut callers: Vec<_> = CALLERS.take().into_iter().collect();
        callers.sort_by_key(|c| std::cmp::Reverse(c.1));
        for (who, n) in callers {
            println!("{n:>9} {who}");
        }
        let mut seen = SEEN.with_borrow_mut(std::mem::take);
        // What came before the first stage, if anything did.
        seen.retain(|(n, l)| !n.is_empty() || l.total() > 0);
        seen
    }
}

/// From here to the next call, what is looked at is `name`'s.
#[inline(always)]
pub fn stage(_name: &'static str) {
    #[cfg(debug_assertions)]
    on::stage(_name);
}

/// What is looked at while this is held is its stage's; then it is again that
/// of the stage before.
#[must_use]
pub struct Within {
    #[cfg(debug_assertions)]
    was: Option<&'static str>,
}

/// [`stage`] until the guard goes: for stages within one another (a frame's).
#[inline(always)]
pub fn within(_name: &'static str) -> Within {
    Within {
        #[cfg(debug_assertions)]
        was: on::within(_name),
    }
}

#[cfg(debug_assertions)]
impl Drop for Within {
    fn drop(&mut self) {
        if let Some(was) = self.was {
            on::stage(was);
        }
    }
}

/// `n` rows are gone over.
#[inline(always)]
pub fn rows(_n: usize) {
    #[cfg(debug_assertions)]
    on::add(|l| l.rows += _n as u64);
}

/// A record is opened.
#[inline(always)]
pub fn record() {
    #[cfg(debug_assertions)]
    on::add(|l| l.records += 1);
}

/// A handle or a key is resolved.
#[inline(always)]
pub fn lookup() {
    #[cfg(debug_assertions)]
    on::add(|l| l.lookups += 1);
}

/// `f`, not counted: a check that only debug builds make.
#[inline(always)]
pub fn aside<R>(f: impl FnOnce() -> R) -> R {
    #[cfg(debug_assertions)]
    {
        let was = on::ON.replace(false);
        let out = f();
        on::ON.set(was);
        out
    }
    #[cfg(not(debug_assertions))]
    f()
}

/// Count from here, on this thread.
pub fn begin() {
    #[cfg(debug_assertions)]
    on::begin();
}

/// What was counted since [`begin`], by stage in the order they first came;
/// counting ends. (Nothing in a release build.)
pub fn take() -> Vec<(&'static str, Looked)> {
    #[cfg(debug_assertions)]
    return on::take();
    #[cfg(not(debug_assertions))]
    Vec::new()
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;

    #[test]
    fn a_stage_within_another_gives_it_back() {
        begin();
        stage("a");
        {
            let _b = within("b");
            rows(2);
            let _c = within("c");
            rows(3);
        }
        rows(1);
        let seen: Vec<_> = take().into_iter().map(|(n, l)| (n, l.rows)).collect();
        assert_eq!(seen, [("a", 1), ("b", 2), ("c", 3)]);
        // Not counting: nothing is kept, and nothing is given back.
        drop(within("d"));
        assert!(take().is_empty());
    }
}

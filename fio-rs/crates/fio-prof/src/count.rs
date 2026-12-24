//! What a stage looks at, counted rather than timed (ARCHITECTURE.md, "No
//! reaching back"): the rows it goes over, the keys it looks up in records
//! and the handles it looks up, by stage. Records and stores count their own
//! lookups, so no stage can leave them out; a loop over a table says how many
//! rows it goes over ([`rows`]).
//!
//! Debug builds only: in a release build every function here is empty. Each
//! thread counts for itself, so tests side by side do not mix (and what a
//! stage hands to other threads is not in its count: say its rows where it
//! is handed out).

/// What one stage looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Looked {
    pub rows: u64,
    /// Keys looked up in records (`fio_json::Map`).
    pub keys: u64,
    /// Handles and slots looked up in the World's stores.
    pub handles: u64,
}

impl Looked {
    pub fn total(&self) -> u64 {
        self.rows + self.keys + self.handles
    }
}

#[cfg(debug_assertions)]
mod on {
    use super::Looked;
    use std::cell::{Cell, RefCell};

    thread_local! {
        /// Not yet given to a stage.
        pub static NOW: Cell<Looked> = const { Cell::new(Looked { rows: 0, keys: 0, handles: 0 }) };
        pub static STAGE: Cell<&'static str> = const { Cell::new("") };
        pub static STAGES: RefCell<Vec<(&'static str, Looked)>> = const { RefCell::new(Vec::new()) };
    }

    #[inline]
    pub fn add(f: impl FnOnce(&mut Looked)) {
        // (`try_with`: a record may be read while its thread ends.)
        let _ = NOW.try_with(|c| {
            let mut n = c.get();
            f(&mut n);
            c.set(n);
        });
    }

    /// What was counted since the last switch is the current stage's.
    pub fn switch(to: &'static str) -> &'static str {
        let (n, was) = (NOW.take(), STAGE.replace(to));
        STAGES.with_borrow_mut(|s| match s.iter_mut().find(|(name, _)| *name == was) {
            Some((_, l)) => {
                l.rows += n.rows;
                l.keys += n.keys;
                l.handles += n.handles;
            }
            None => s.push((was, n)),
        });
        was
    }
}

/// `n` rows of a table gone over.
#[inline(always)]
pub fn rows(_n: usize) {
    #[cfg(debug_assertions)]
    on::add(|l| l.rows += _n as u64);
}

/// A key looked up in a record.
#[inline(always)]
pub fn key() {
    #[cfg(debug_assertions)]
    on::add(|l| l.keys += 1);
}

/// A handle or a slot looked up.
#[inline(always)]
pub fn handle() {
    #[cfg(debug_assertions)]
    on::add(|l| l.handles += 1);
}

/// Until it is dropped, what this thread looks at is the stage's. Stages may
/// be inside each other: each has its own alone.
#[must_use = "a stage counts until it is dropped"]
pub struct Stage {
    #[cfg(debug_assertions)]
    was: &'static str,
}

#[inline(always)]
pub fn stage(_name: &'static str) -> Stage {
    Stage {
        #[cfg(debug_assertions)]
        was: on::switch(_name),
    }
}

#[cfg(debug_assertions)]
impl Drop for Stage {
    fn drop(&mut self) {
        on::switch(self.was);
    }
}

/// What each stage of this thread looked at since the last call, in the order
/// they first ran (`""`: outside any stage). Empty in a release build.
pub fn take() -> Vec<(&'static str, Looked)> {
    #[cfg(debug_assertions)]
    {
        let stage = on::STAGE.get();
        on::switch(stage);
        on::STAGES.take()
    }
    #[cfg(not(debug_assertions))]
    Vec::new()
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;

    #[test]
    fn a_stage_has_what_was_looked_at_in_it_alone() {
        take();
        rows(1);
        {
            let _a = stage("a");
            rows(10);
            {
                let _b = stage("b");
                key();
                handle();
            }
            rows(5);
        }
        let looked = |rows, keys, handles| Looked {
            rows,
            keys,
            handles,
        };
        let all = take();
        let of = |name: &str| all.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(of(""), looked(1, 0, 0));
        assert_eq!(of("a"), looked(15, 0, 0));
        assert_eq!(of("b"), looked(0, 1, 1));
        assert!(take().iter().all(|(_, l)| l.total() == 0));
    }
}

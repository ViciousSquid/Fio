//! What a derived table changed, for the readers that patch what they built
//! from it: the keys written, in order, each with the version it was written
//! at. A reader keeps the version it last read at and asks for what came
//! after ([`ChangeLog::since`]); it looks at nothing else.
//!
//! The [`journal`](crate::journal) says what changed in the World and keeps
//! a cursor for each consumer. This is the same for the tables made from the
//! World, whose readers come and go (a pass that is off reads nothing) and
//! are not known to the table: a reader the log no longer reaches back to is
//! told to read everything.

/// The least keys a log keeps.
const KEEP: usize = 4096;

#[derive(Clone, Debug)]
pub struct ChangeLog<K> {
    keys: Vec<K>,
    /// The version each key was last written at (rising).
    at: Vec<u64>,
    /// The log reaches back to this version.
    base: u64,
    version: u64,
}

impl<K> Default for ChangeLog<K> {
    fn default() -> Self {
        ChangeLog {
            keys: Vec::new(),
            at: Vec::new(),
            base: 0,
            version: 0,
        }
    }
}

impl<K: Copy + PartialEq> ChangeLog<K> {
    /// Moves with every change.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Start again at `version`, where no log a reader followed has been.
    pub fn count_from(&mut self, version: u64) {
        self.keys.clear();
        self.at.clear();
        (self.base, self.version) = (version, version);
    }

    /// `key` was written.
    #[inline]
    pub fn note(&mut self, key: K) {
        self.version += 1;
        // (A row is written field by field: once in the log.)
        if self.keys.last() == Some(&key) {
            *self.at.last_mut().expect("as many as keys") = self.version;
            return;
        }
        self.keys.push(key);
        self.at.push(self.version);
    }

    /// More than single keys changed: every reader reads everything.
    pub fn all(&mut self) {
        self.keys.clear();
        self.at.clear();
        self.version += 1;
        self.base = self.version;
    }

    /// Let go of the older half once the log holds twice `rows` (what
    /// reading everything looks at), so that it does not grow for ever.
    pub fn trim(&mut self, rows: usize) {
        if self.keys.len() > 2 * rows.max(KEEP) {
            let n = self.keys.len() / 2;
            self.base = self.at[n - 1];
            self.keys.drain(..n);
            self.at.drain(..n);
        }
    }

    /// The keys written after `version`: none missing, some perhaps more
    /// than once. `None`: the log does not reach back that far.
    pub fn since(&self, version: u64) -> Option<&[K]> {
        if version < self.base || version > self.version {
            return None;
        }
        // (Most ask for the end of it, or for nothing.)
        let from = if version == self.version {
            self.keys.len()
        } else {
            self.at.partition_point(|&at| at <= version)
        };
        Some(&self.keys[from..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_is_told_what_came_after_it_and_no_more() {
        let mut log = ChangeLog::default();
        assert_eq!(log.since(0), Some(&[][..]));
        for k in [3, 3, 5] {
            log.note(k);
        }
        let seen = log.version();
        assert_eq!(log.since(0), Some(&[3, 5][..]));
        assert_eq!(log.since(seen), Some(&[][..]));
        // The same key again: a reader between the two writes is told.
        log.note(5);
        assert_eq!(log.since(seen), Some(&[5][..]));
        log.all();
        assert_eq!(log.since(seen), None);
        assert_eq!(log.since(log.version()), Some(&[][..]));
        // Another table's version is no place in this log.
        assert_eq!(log.since(log.version() + 1), None);
    }

    #[test]
    fn a_long_log_forgets_its_beginning() {
        let mut log = ChangeLog::default();
        for k in 0..3 * KEEP {
            log.note(k);
        }
        log.trim(0);
        assert_eq!(log.since(0), None);
        let last = log.version() - 1;
        assert_eq!(log.since(last), Some(&[3 * KEEP - 1][..]));
        let from = (3 * KEEP / 2) as u64;
        assert_eq!(log.since(from).map(<[_]>::len), Some(3 * KEEP / 2));
    }
}

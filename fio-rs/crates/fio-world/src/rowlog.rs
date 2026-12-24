//! Which rows of a derived table were written, for the readers that patch
//! what they made of it rather than go over the table again (ARCHITECTURE.md,
//! "No reaching back").
//!
//! The log is the table's version too: it moves by one with every row noted,
//! so what came after a version is what lies behind it in the log. Any number
//! of readers, each with the version it last saw and no place of its own
//! here.

/// Entries kept at least, however small the table.
const KEEP_MIN: usize = 1 << 12;

#[derive(Clone, Debug, Default)]
pub struct RowLog {
    rows: Vec<u32>,
    /// The version before `rows[0]` was noted.
    base: u64,
    /// The entries from here on were noted since the last [`RowLog::begin`].
    fresh: usize,
}

impl RowLog {
    /// Moves whenever a row is noted.
    pub fn version(&self) -> u64 {
        self.base + self.rows.len() as u64
    }

    /// Start at version `at`, where no log a reader followed before has been.
    pub fn count_from(&mut self, at: u64) {
        *self = RowLog {
            base: at,
            ..Default::default()
        };
    }

    /// A new round of writes to a table of `len` rows: readers have been by.
    /// What is far behind is forgotten (a reader that far behind had better
    /// look at everything).
    pub fn begin(&mut self, len: usize) {
        let keep = KEEP_MIN.max(len);
        if self.rows.len() > 2 * keep {
            let cut = self.rows.len() - keep;
            self.rows.drain(..cut);
            self.base += cut as u64;
        }
        self.fresh = self.rows.len();
    }

    /// `row` was written. (Several writes of one row on end are one entry.)
    #[inline]
    pub fn note(&mut self, row: u32) {
        if self.rows.len() == self.fresh || self.rows.last() != Some(&row) {
            self.rows.push(row);
        }
    }

    /// More changed than rows: every reader is to look at everything.
    pub fn all(&mut self) {
        self.base = self.version() + 1;
        self.rows.clear();
        self.fresh = 0;
    }

    /// The rows written since `version` (one may come more than once, none
    /// is missing). `None`: look at every row.
    pub fn since(&self, version: u64) -> Option<&[u32]> {
        let from = version.checked_sub(self.base)?;
        self.rows.get(usize::try_from(from).ok()?..)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_any_way_behind_are_told_what_they_missed() {
        let mut log = RowLog::default();
        log.count_from(1 << 40);
        let start = log.version();
        assert_eq!(log.since(start), Some(&[][..]));
        log.begin(10);
        (0..3).for_each(|_| log.note(7));
        log.note(2);
        let one = log.version();
        assert_eq!(log.since(start), Some(&[7, 2][..]));
        // Another round: the same row again, for who has seen it.
        log.begin(10);
        log.note(2);
        assert_eq!(log.since(one), Some(&[2][..]));
        assert_eq!(log.since(start), Some(&[7, 2, 2][..]));
        // Not of this log, or not yet.
        assert_eq!(log.since(3), None);
        assert_eq!(log.since(log.version() + 1), None);
        let before = log.version();
        log.all();
        assert_eq!(log.since(before), None);
        assert_eq!(log.since(log.version()), Some(&[][..]));
    }

    #[test]
    fn what_is_far_behind_is_forgotten() {
        let mut log = RowLog::default();
        let (mut late, mut near) = (log.version(), 0);
        for round in 0..40_000u32 {
            log.begin(8);
            near = log.version();
            log.note(round % 8);
        }
        assert_eq!(log.since(late), None);
        assert_eq!(log.since(near), Some(&[39_999 % 8][..]));
        late = near;
        assert!(log.rows.len() <= 2 * KEEP_MIN + 1);
        assert!(log.since(late).is_some());
    }
}

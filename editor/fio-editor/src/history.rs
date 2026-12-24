//! Undo / redo (`EditorState.save_state`, `undo`, `redo`).
//!
//! Python checkpoints the *whole scene* as JSON before every operation (5.5
//! MB a step on a 20k-brush map). Here a step is the list of row-level
//! changes the operation made, each with the record before and after, so a
//! step costs what it touched. The observable rules are Python's:
//!
//! * one step per operation (a gesture such as a drag or a nudge burst is one
//!   operation); an operation that changed nothing leaves no step
//!   (`discard_last_checkpoint`), and does not clear the redo branch;
//! * a new step clears the redo branch;
//! * undo restores the scene and the selection as they were before the
//!   operation; redo restores the scene after it and the selection as it was
//!   when the step was undone;
//! * the selection is restored by stable id first, then by row
//!   (`_restore_selection`);
//! * the stack holds at most [`UNDO_STEPS`] steps (Python's `deque(maxlen=50)`
//!   includes the entry under the oldest step, so 49 are undoable). The byte
//!   budget (`UNDO_BYTE_BUDGET`) is not modelled: a row-level step is far
//!   smaller than a scene snapshot, and an edit keeps only the fields it
//!   changed (`delta.rs`).

use crate::delta::Patch;
use crate::level_delta::LevelDelta;
use fio_json::Map;
use std::collections::VecDeque;

/// Undoable steps kept (Python: 50 checkpoints = 49 undoable steps).
pub const UNDO_STEPS: usize = 49;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Brush,
    Thing,
}

/// One row-level change. Rows are authored-order positions: undo replays
/// changes in reverse, so every row names the same object it did when the
/// change was made.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Insert {
        kind: Kind,
        row: usize,
        rec: Map,
    },
    Remove {
        kind: Kind,
        row: usize,
        rec: Map,
    },
    /// While its operation is open the patch is `Whole` (a drag rewrites
    /// the row every frame); the step keeps the compact field delta
    /// (`delta.rs`, verified exact).
    Edit {
        kind: Kind,
        row: usize,
        patch: Patch,
    },
    /// A top-level map value that is part of undo (the terrains).
    Level {
        key: String,
        delta: LevelDelta,
    },
    /// The map's navigation, whole (`navigation.rs`).
    Navigation {
        before: crate::navigation::Held,
        after: crate::navigation::Held,
    },
}

impl Change {
    /// Compress an `Edit` to its field delta (what the history keeps).
    pub fn compact(self) -> Change {
        match self {
            Change::Edit {
                kind,
                row,
                patch: Patch::Whole { before, after },
            } => Change::Edit {
                kind,
                row,
                patch: Patch::diff(before, after),
            },
            other => other,
        }
    }

    /// Approximate bytes the change keeps (JSON text of what it stores).
    pub fn weight(&self) -> usize {
        match self {
            Change::Insert { rec, .. } | Change::Remove { rec, .. } => {
                fio_json::dumps_compact(&fio_json::Value::Object(rec.clone())).len()
            }
            Change::Edit { patch, .. } => patch.weight(),
            Change::Level { delta, .. } => delta.weight(),
            // (Shared with the steps beside it.)
            Change::Navigation { .. } => 0,
        }
    }
}

/// `[kind, index, id]`, as `_selection_identifiers` records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelEntry {
    pub kind: Kind,
    pub row: usize,
    pub id: String,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub label: String,
    pub changes: Vec<Change>,
    pub sel_before: Vec<SelEntry>,
    pub sel_after: Vec<SelEntry>,
    /// Unique per step, for "modified since save".
    pub serial: u64,
    /// The gesture it is (a slider's drag), when its next edit joins it;
    /// 0: a step by itself.
    pub run: u64,
}

#[derive(Debug, Default)]
pub struct History {
    pub(crate) undo: VecDeque<Step>,
    pub(crate) redo: Vec<Step>,
    next_serial: u64,
    /// The serial of the last step dropped at the [`UNDO_STEPS`] limit: what
    /// the map is at with everything left undone.
    dropped: u64,
}

impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// The undoable steps, oldest first.
    pub fn undo_steps(&self) -> impl DoubleEndedIterator<Item = &Step> {
        self.undo.iter()
    }
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }
    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.back().map(|s| s.label.as_str())
    }
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }
    /// Serial of the newest step still done, dropped ones included (0: none
    /// was made): the "saved here" marker.
    pub fn top_serial(&self) -> u64 {
        self.undo.back().map_or(self.dropped, |s| s.serial)
    }

    /// Goes up with every step made.
    pub(crate) fn next_serial(&self) -> u64 {
        self.next_serial
    }

    /// The newest step changed: it is no longer the one that was saved.
    pub(crate) fn renumber_top(&mut self) {
        self.next_serial += 1;
        if let Some(top) = self.undo.back_mut() {
            top.serial = self.next_serial;
        }
    }

    pub(crate) fn push(&mut self, mut step: Step) {
        self.next_serial += 1;
        step.serial = self.next_serial;
        self.undo.push_back(step);
        self.redo.clear();
        while self.undo.len() > UNDO_STEPS {
            self.dropped = self.undo.pop_front().map_or(self.dropped, |s| s.serial);
        }
    }
}

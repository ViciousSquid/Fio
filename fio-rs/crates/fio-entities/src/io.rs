//! An entity's I/O connections at load and save
//! (`editor/io_system.py` `OutputConnection.from_dict` / `to_dict`,
//! `retarget_legacy_model_inputs`).
//!
//! The connection record itself is `fio_logic`'s [`OutputConnection`] (it
//! keeps non-string field values for a lossless round trip); this module only
//! adds the part of the legacy-model retarget that needs [`crate::Thing`].

use crate::pyval::py_eq;
use fio_json::Value;

pub use fio_logic::connection::{
    legacy_model_input, retarget_legacy_model_inputs_with, ConnectionError, OutputConnection, LEGACY_MODEL_INPUTS,
};

/// The ids and names of things loaded from legacy `model` records
/// (`retarget_legacy_model_inputs`' first step).
#[derive(Clone, Debug, Default)]
pub struct LegacyModelTargets {
    pub ids: Vec<Value>,
    pub names: Vec<Value>,
}

impl LegacyModelTargets {
    pub fn from_things<'a>(things: impl IntoIterator<Item = &'a crate::Thing>) -> Self {
        let mut out = Self::default();
        for t in things.into_iter().filter(|t| t.legacy_model) {
            if let Some(id) = t.properties.get("id").filter(|v| v.truthy()) {
                out.ids.push(id.clone());
            }
            if let Some(n) = t.properties.get("name").filter(|v| v.truthy()) {
                out.names.push(n.clone());
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty() && self.names.is_empty()
    }

    /// Re-aim `connections` (one entity's, brush or thing) written against
    /// the old Model inputs. Returns how many changed.
    pub fn retarget(&self, connections: &mut [OutputConnection]) -> usize {
        if self.is_empty() {
            return 0;
        }
        retarget_legacy_model_inputs_with(
            connections,
            |id| self.ids.iter().any(|i| py_eq(i, id)),
            |name| self.names.iter().any(|n| py_eq(n, name)),
        )
    }
}

/// `retarget_legacy_model_inputs` over a set of things (brushes carry their
/// own connection lists; pass those to [`LegacyModelTargets::retarget`]).
pub fn retarget_legacy_model_inputs(things: &mut [crate::Thing]) -> usize {
    let targets = LegacyModelTargets::from_things(things.iter());
    things.iter_mut().map(|t| targets.retarget(&mut t.io_connections)).sum()
}

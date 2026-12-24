//! The geometry part of loading a brush record
//! (`EditorState._deserialize_brushes` in `editor/editor_state.py`), in the
//! same order: play state dropped, faces migrated (legacy) or stray per-tag
//! copies dropped, world planes localised (map version < 5) or the `size`
//! copy re-derived, tool textures renamed, a curve's block sanitised, and
//! conflicting kinds mended.
//!
//! The I/O-connection conversion and id de-duplication stay with the map
//! loader (`fio-format`).

use fio_json::{Map, Value};

use crate::{faces, kinds, patch, placement, tool_textures};

/// How a level stores its brushes, from its `version`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Below `CANONICAL_MAP_VERSION`: per-tag material copies to migrate.
    pub legacy_faces: bool,
    /// Below `MAP_VERSION`: world-space planes to localise.
    pub world_planes: bool,
}

impl Layout {
    /// `is_legacy_face_layout` / `is_world_plane_layout` of a level.
    pub fn of_level(level: &Map) -> Layout {
        let v = faces::level_version(level);
        Layout { legacy_faces: v < faces::CANONICAL_MAP_VERSION, world_planes: v < placement::MAP_VERSION }
    }
}

/// Bring one loaded brush record to the current in-memory layout, in place.
/// Returns the warnings Python prints (`[Map] Warning: ...` bodies).
pub fn migrate_loaded_brush(brush: &mut Map, layout: Layout, new_id: &mut dyn FnMut() -> String) -> Vec<String> {
    let mut warnings = Vec::new();
    if !brush.contains_key("id") {
        brush.insert("id", Value::Str(new_id()));
    }
    placement::drop_play_state(brush);
    if brush.contains_key("geometry") {
        if layout.legacy_faces {
            faces::migrate_legacy(brush);
        } else {
            faces::drop_tag_copies(brush);
        }
        if layout.world_planes && !brush.contains_key("patch") {
            placement::localise_legacy(brush);
        } else {
            placement::normalise_loaded(brush);
        }
    }
    tool_textures::migrate_brush(brush);
    if brush.contains_key("patch") {
        for problem in patch::sanitise(brush, new_id) {
            warnings.push(format!("brush '{}': {}", label(brush), problem));
        }
    }
    let dropped = kinds::sanitise(brush);
    if !dropped.is_empty() {
        warnings.push(format!("brush '{}' cannot also be {}: dropped", label(brush), dropped.join(", ")));
    }
    warnings
}

fn label(brush: &Map) -> String {
    match brush.get("name") {
        Some(v) if v.truthy() => crate::py::py_str(v),
        _ => crate::py::py_str(brush.get("id").unwrap_or(&Value::Null)),
    }
}

//! The editor's map load, end to end (`EditorState.load_from_data`).
//!
//! Python loads by building live objects and canonicalises on the next save.
//! Here loading *is* canonicalisation: the document is validated and migrated
//! (`fio-format`), each brush goes through the geometric load steps
//! (`fio-geometry`), each entity through its class (`fio-entities`), and the
//! world is built from the resulting canonical save document. Saving is then
//! `World::to_level`, and an unedited world saves exactly what Python's first
//! save of the same map would (modulo the `created` timestamp, injected).

use crate::World;
use fio_entities::{EntityContext, Registry};
use fio_format::level::{load_level_data_owned, BrushMigrator, LayoutFlags, LoadError as FormatError};
use fio_format::UuidSource;
use fio_geometry::load::{migrate_loaded_brush, Layout};
use fio_json::{Map, Value};
use std::cell::RefCell;

/// One id source shared by the document layer and the geometry hook, which
/// `load_level_data` calls in turn (never re-entrantly).
struct SharedIds<'s, 'a>(&'s RefCell<&'a mut dyn UuidSource>);

impl UuidSource for SharedIds<'_, '_> {
    fn uuid4(&mut self) -> String {
        self.0.borrow_mut().uuid4()
    }
}

/// Adapts `fio-geometry`'s per-brush load steps to `fio-format`'s hook.
struct Geometry<'s, 'a> {
    uuids: SharedIds<'s, 'a>,
}

impl BrushMigrator for Geometry<'_, '_> {
    fn migrate(&mut self, brush: &mut Map, flags: &LayoutFlags) -> Vec<String> {
        let layout = Layout { legacy_faces: flags.legacy_faces, world_planes: flags.world_planes };
        let uuids = &mut self.uuids;
        migrate_loaded_brush(brush, layout, &mut || uuids.uuid4())
    }
}

#[derive(Debug)]
pub enum MapLoadError {
    Format(FormatError),
    Entity(usize, String),
    World(crate::world::LoadError),
}

/// What a load produced besides the world.
#[derive(Debug, Default)]
pub struct LoadReport {
    pub warnings: Vec<String>,
    /// Records dropped because they had no `type` (Python skips them too).
    pub skipped_things: usize,
}

/// Load a map document into a live world.
///
/// `now` supplies the `created` timestamp for a map that has none (Python
/// stamps it at first save with `datetime.now().isoformat(timespec='seconds')`).
pub fn load_map(
    doc: &Value,
    registry: &Registry,
    cx: &mut EntityContext,
    brush_uuids: &mut dyn UuidSource,
    now: impl FnOnce() -> String,
) -> Result<(World, LoadReport), MapLoadError> {
    load_map_owned(doc.clone(), registry, cx, brush_uuids, now)
}

/// [`load_map`] taking the document: records move from it into the World
/// instead of being copied (opening a map file).
pub fn load_map_owned(
    doc: Value,
    registry: &Registry,
    cx: &mut EntityContext,
    brush_uuids: &mut dyn UuidSource,
    now: impl FnOnce() -> String,
) -> Result<(World, LoadReport), MapLoadError> {
    // Document-level id backfill/dedupe and geometric migration share the
    // caller's id source so tests stay deterministic.
    let shared = RefCell::new(brush_uuids);
    let mut loaded = {
        let mut geo = Geometry { uuids: SharedIds(&shared) };
        let mut doc_ids = SharedIds(&shared);
        load_level_data_owned(doc, false, &mut doc_ids, &mut geo).map_err(MapLoadError::Format)?
    };
    let mut report = LoadReport { warnings: std::mem::take(&mut loaded.warnings), ..Default::default() };

    // Entities through their classes: defaults, healing, legacy retargeting.
    let mut things = Vec::with_capacity(loaded.things.len());
    for (i, rec) in std::mem::take(&mut loaded.things).into_iter().enumerate() {
        match registry.from_dict(&Value::Object(rec), cx) {
            Ok(Some(thing)) => match thing.to_dict() {
                Value::Object(m) => things.push(m),
                _ => return Err(MapLoadError::Entity(i, "to_dict did not return an object".into())),
            },
            Ok(None) => report.skipped_things += 1,
            Err(e) => return Err(MapLoadError::Entity(i, format!("{e:?}"))),
        }
    }
    loaded.things = things;

    let canonical = loaded.to_level_data(now);
    let world = World::from_level_owned(Value::Object(canonical)).map_err(MapLoadError::World)?;
    Ok((world, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_entities::EntityEnv;
    use fio_format::ids::SeqUuids;

    fn registry() -> Registry {
        let mut r = Registry::core(EntityEnv::default());
        fio_entities::plugins::register_shipped_plugins(&mut r).unwrap();
        r
    }

    fn load(doc: &Value) -> (World, LoadReport) {
        let mut cx = EntityContext::deterministic();
        let mut ids = SeqUuids { next: 0 };
        load_map(doc, &registry(), &mut cx, &mut ids, || "2026-01-01T00:00:00".into()).unwrap()
    }

    /// Every shipped map loads through the full pipeline; the canonical
    /// document is a fixed point (load → save → load → save is identical);
    /// and no brush or typed entity is lost.
    #[test]
    fn shipped_maps_canonical_fixed_point() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps");
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        let mut n = 0;
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let doc = fio_json::parse_bytes(&std::fs::read(&p).unwrap()).unwrap();
            let src_brushes = doc.get("brushes").and_then(Value::as_array).map_or(0, Vec::len);
            let src_things = doc.get("things").and_then(Value::as_array).map_or(0, Vec::len);
            let (w1, rep) = load(&doc);
            assert_eq!(w1.brushes.len(), src_brushes, "{}", p.display());
            assert_eq!(w1.things.len() + rep.skipped_things, src_things, "{}", p.display());
            let saved1 = w1.to_level();
            assert_eq!(saved1.get("version"), Some(&Value::Int(5)));
            let (w2, _) = load(&saved1);
            let saved2 = w2.to_level();
            assert_eq!(saved1, saved2, "not a fixed point: {}", p.display());
            n += 1;
        }
        assert_eq!(n, 37);
    }

    #[test]
    fn newer_map_version_is_refused() {
        let doc = fio_json::parse(r#"{"version": 99, "brushes": [], "things": []}"#).unwrap();
        let mut cx = EntityContext::deterministic();
        let mut ids = SeqUuids { next: 0 };
        assert!(matches!(load_map(&doc, &registry(), &mut cx, &mut ids, String::new), Err(MapLoadError::Format(_))));
    }
}

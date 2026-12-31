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
use fio_entities::io::{legacy_model_input, LegacyModelTargets};
use fio_entities::pyval::py_eq;
use fio_entities::{EntityContext, OutputConnection, Registry};
use fio_format::level::{
    load_level_data_owned, BrushMigrator, LayoutFlags, LoadError as FormatError,
};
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
        let layout = Layout {
            legacy_faces: flags.legacy_faces,
            world_planes: flags.world_planes,
        };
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
    /// Connections re-aimed from an old Model's inputs at a Prop's.
    pub retargeted_connections: usize,
    /// The physics models (Soma bodies) whose record had no usable `mass`,
    /// by name, in record order: their class gave them the standard mass
    /// (Rust-only report; Python defaults silently).
    pub massless: Vec<String>,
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

/// The entity records of `doc` with no type, which [`load_map`] skips (as
/// Python): for an editor to put back when it saves.
pub fn untyped_things(doc: &Value) -> Vec<Value> {
    let things = doc.get("things").and_then(Value::as_array);
    let untyped = |t: &&Value| {
        t.as_object()
            .is_some_and(|m| !m.get("type").is_some_and(Value::truthy))
    };
    things
        .into_iter()
        .flatten()
        .filter(untyped)
        .cloned()
        .collect()
}

/// Whether a thing record's properties carry a finite number as `mass`.
fn has_mass(rec: &Map) -> bool {
    let mass = rec
        .get("properties")
        .and_then(Value::as_object)
        .and_then(|p| p.get("mass"));
    match mass {
        Some(Value::Bool(_)) | None => false,
        Some(v) => fio_format::pycompat::py_float(v).is_ok_and(f64::is_finite),
    }
}

/// Whether built properties make a Soma body: a `prop_physics` drawn as a
/// model.
fn is_physics_model(p: &Map) -> bool {
    p.get("type").and_then(Value::as_str) == Some("prop_physics")
        && p.get("model_path").is_some_and(Value::truthy)
        && p.get("render_mode").and_then(Value::as_str) != Some("billboard")
}

/// A thing's name for a message: its `name`, else its `id`, else its type.
fn thing_label(p: &Map) -> String {
    ["name", "id", "type"]
        .iter()
        .find_map(|k| match p.get(k) {
            Some(Value::Str(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        })
        .unwrap_or_else(|| "?".into())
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
        let mut geo = Geometry {
            uuids: SharedIds(&shared),
        };
        let mut doc_ids = SharedIds(&shared);
        load_level_data_owned(doc, false, &mut doc_ids, &mut geo).map_err(MapLoadError::Format)?
    };
    let mut report = LoadReport {
        warnings: std::mem::take(&mut loaded.warnings),
        ..Default::default()
    };

    // Entities through their classes: defaults, healing, legacy retargeting.
    let mut built = Vec::with_capacity(loaded.things.len());
    for (i, rec) in std::mem::take(&mut loaded.things).into_iter().enumerate() {
        let no_mass = !has_mass(&rec);
        match registry.from_dict(&Value::Object(rec), cx) {
            Ok(Some(thing)) => {
                if no_mass && is_physics_model(&thing.properties) {
                    report.massless.push(thing_label(&thing.properties));
                }
                built.push((i, thing))
            }
            Ok(None) => report.skipped_things += 1,
            Err(e) => return Err(MapLoadError::Entity(i, format!("{e:?}"))),
        }
    }
    // `retarget_legacy_model_inputs(new_brushes + new_things, legacy_models)`
    // (EditorState.load_from_data): connections aimed at an old `model`
    // record, matched by its UUID (else its name), are re-aimed at the
    // Prop inputs. Brushes carry outputs too.
    let models = LegacyModelTargets::from_things(built.iter().map(|(_, t)| t));
    if !models.is_empty() {
        for (_, t) in built.iter_mut() {
            report.retargeted_connections += models.retarget(&mut t.io_connections);
        }
        for b in loaded.brushes.iter_mut() {
            report.retargeted_connections +=
                retarget_brush_connections(&models, &mut b.io_connections);
        }
    }
    // A brush's connections as Python writes them back (`from_dict` then
    // `to_dict`; an entity's go through its class). One it could not read
    // (a delay that is no number) stays as it is: Python refuses the map.
    for b in loaded.brushes.iter_mut() {
        for c in b.io_connections.iter_mut() {
            if let Ok(read) = OutputConnection::from_value(c) {
                *c = Value::Object(read.to_dict());
            }
        }
    }
    let mut things = Vec::with_capacity(built.len());
    for (i, thing) in built {
        match thing.to_dict() {
            Value::Object(m) => things.push(m),
            _ => {
                return Err(MapLoadError::Entity(
                    i,
                    "to_dict did not return an object".into(),
                ))
            }
        }
    }
    loaded.things = things;

    let canonical = loaded.into_level_data(now);
    let world = World::from_level_owned(Value::Object(canonical)).map_err(MapLoadError::World)?;
    Ok((world, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_entities::EntityEnv;
    use fio_format::ids::SeqUuids;

    fn registry() -> Registry {
        Registry::core(EntityEnv::default())
    }

    fn load(doc: &Value) -> (World, LoadReport) {
        let mut cx = EntityContext::deterministic();
        let mut ids = SeqUuids { next: 0 };
        load_map(doc, &registry(), &mut cx, &mut ids, || {
            "2026-01-01T00:00:00".into()
        })
        .unwrap()
    }

    /// A brush's connections are read and written back as Python does; one
    /// that cannot be read stays as it is.
    #[test]
    fn brush_connections_are_normalised() {
        let doc = fio_json::parse(
            r#"{"brushes": [{"id": "b", "pos": [0,0,0], "size": [64,64,64], "io_connections": [
                {"output": "OnTrigger", "target": "x", "input": "Open", "delay": 1, "odd": 2},
                {"output": "OnTrigger", "target": "x", "input": "Open", "delay": "soon"}]}],
              "things": []}"#,
        )
        .unwrap();
        let (w, _) = load(&doc);
        let conns = w.brushes.records[0].get("io_connections").unwrap();
        assert_eq!(
            fio_json::dumps_compact(conns),
            r#"[{"output":"OnTrigger","target":"x","input":"Open","parameter":"","delay":1.0,"fire_once":false},{"output":"OnTrigger","target":"x","input":"Open","delay":"soon"}]"#
        );
    }

    /// Every shipped map loads through the full pipeline; the canonical
    /// document is a fixed point (load → save → load → save is identical);
    /// and no brush or typed entity is lost.
    #[test]
    fn shipped_maps_canonical_fixed_point() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps");
        let mut n = 0;
        for p in fio_format::pack_maps::files(&dir) {
            let doc = fio_json::parse_bytes(&fio_format::pack_maps::read(&p).unwrap()).unwrap();
            let src_brushes = doc
                .get("brushes")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let src_things = doc
                .get("things")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let (w1, rep) = load(&doc);
            assert_eq!(w1.brushes.len(), src_brushes, "{}", p.display());
            assert_eq!(
                w1.things.len() + rep.skipped_things,
                src_things,
                "{}",
                p.display()
            );
            let saved1 = w1.to_level();
            assert_eq!(saved1.get("version"), Some(&Value::Int(5)));
            let (w2, _) = load(&saved1);
            let saved2 = w2.to_level();
            assert_eq!(saved1, saved2, "not a fixed point: {}", p.display());
            n += 1;
        }
        assert!(n >= 30, "{n}");
    }

    /// Opening a shipped map and saving it loses no key of any brush or
    /// entity, moves no brush, and changes the size of none but those whose
    /// stored size was not their shape's. (An empty list of connections is
    /// not written, nor are copies of the materials a brush's planes have.)
    #[test]
    fn shipped_maps_lose_no_keys() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps");
        let private = fio_format::level::RENDERER_PRIVATE_KEYS;
        let mut lost = std::collections::BTreeMap::<String, usize>::new();
        let mut nodraw = 0;
        for p in fio_format::pack_maps::files(&dir) {
            let doc = fio_json::parse_bytes(&fio_format::pack_maps::read(&p).unwrap()).unwrap();
            if doc.get("version") != Some(&Value::Int(5)) {
                continue;
            }
            let saved = load(&doc).0.to_level();
            for list in ["brushes", "things"] {
                let of = |d: &Value| d.get(list).and_then(Value::as_array).cloned();
                let (was, now) = (of(&doc).unwrap_or_default(), of(&saved).unwrap_or_default());
                assert_eq!(was.len(), now.len(), "{}", p.display());
                for (a, b) in was.iter().zip(&now) {
                    let props = |v: &Value| v.get("properties").unwrap_or(v).as_object().cloned();
                    let (a, b) = (props(a).unwrap(), props(b).unwrap());
                    let spare = |k: &str| match k {
                        "io_connections" => !a.get(k).is_some_and(Value::truthy),
                        "textures" => fio_geometry::brush::brush_has_geometry(&a),
                        _ => private.contains(&k),
                    };
                    for k in a.keys().filter(|k| !spare(k)) {
                        if !b.contains_key(k) {
                            let what = format!("{} {list} {k}", p.display());
                            *lost.entry(what).or_default() += 1;
                        }
                    }
                    if list == "things" {
                        continue;
                    }
                    assert_eq!(a.get("pos"), b.get("pos"), "{}", p.display());
                    nodraw +=
                        usize::from(a.contains_key("colour") && fio_geometry::kinds::is_clip(&a));
                    let size = |m: &Map| m.get("size").and_then(Value::as_vec3);
                    let (Some(s), Some(t)) = (size(&a), size(&b)) else {
                        continue;
                    };
                    let off = (0..3).map(|i| (s[i] - t[i]).abs()).fold(0.0, f64::max);
                    assert!(off == 0.0 || off > 1e-9, "{}: {s:?} {t:?}", p.display());
                }
            }
        }
        assert!(lost.is_empty(), "{lost:#?}");
        assert!(nodraw > 0, "no brush to try it on");
    }

    #[test]
    fn newer_map_version_is_refused() {
        let doc = fio_json::parse(r#"{"version": 99, "brushes": [], "things": []}"#).unwrap();
        let mut cx = EntityContext::deterministic();
        let mut ids = SeqUuids { next: 0 };
        assert!(matches!(
            load_map(&doc, &registry(), &mut cx, &mut ids, String::new),
            Err(MapLoadError::Format(_))
        ));
    }

    /// A physics model without a usable `mass` is given the standard mass by
    /// its class and named in the report; one with a mass, a billboard and
    /// a plain Prop are not.
    #[test]
    fn physics_models_without_mass_are_reported() {
        let doc = fio_json::parse(
            r#"{"version":5,"mass_unit":"kg","brushes":[],"things":[
              {"type":"prop_physics","pos":[0,0,0],"properties":{"name":"A","model_path":"m.obj"}},
              {"type":"prop_physics","pos":[0,0,0],"properties":{"name":"B","model_path":"m.obj","mass":5}},
              {"type":"prop_physics","pos":[0,0,0],"properties":{"name":"C","model_path":"m.obj","mass":null}},
              {"type":"prop_physics","pos":[0,0,0],"properties":{"name":"D","render_mode":"billboard","sprite_path":"s.png"}},
              {"type":"prop","pos":[0,0,0],"properties":{"name":"E","model_path":"m.obj"}}]}"#,
        )
        .unwrap();
        let (world, report) = load(&doc);
        assert_eq!(report.massless, ["A", "C"]);
        assert_eq!(world.things.props[0].get("mass"), Some(&Value::Float(20.0)));
    }
}

/// The dict branch of `retarget_legacy_model_inputs` over one brush's
/// `_io_connections` (kept as authored records): `target_id in ids` when
/// the connection names an id, else `target in names`; the `input` is
/// replaced in place so every other field round-trips untouched.
fn retarget_brush_connections(models: &LegacyModelTargets, conns: &mut [Value]) -> usize {
    let mut changed = 0;
    for c in conns.iter_mut() {
        let Value::Object(m) = c else { continue };
        let hit = match m.get("target_id").filter(|v| v.truthy()) {
            Some(id) => models.ids.iter().any(|i| py_eq(i, id)),
            None => m
                .get("target")
                .is_some_and(|n| models.names.iter().any(|x| py_eq(x, n))),
        };
        if !hit {
            continue;
        }
        let current = match m.get("input") {
            Some(Value::Str(s)) => s.to_string(),
            _ => continue,
        };
        if let Some(r) = legacy_model_input(&current) {
            m.insert("input", Value::Str(r.into()));
            changed += 1;
        }
    }
    changed
}

//! Procedural generators: an entity whose properties are the parameters of
//! a deterministic rule, and which owns its output. The output is ordinary
//! brushes and entities in the one World, each tagged with the generator's
//! id (`generated_by`), so a map saves and loads with its output as authored
//! content: there is no bake or export step, and the Python editor (which has
//! no generator) opens the map and plays it unchanged. Regenerating (after
//! a parameter change, or to re-roll the seed) removes everything the
//! generator owns and adds the new output as one undo step; editing a
//! generated object by hand is allowed but is replaced on regeneration.
//!
//! As in the rules-based world building of large open-world games, a
//! generator reads its surroundings: the solid brushes it does not own (to
//! stand on the ground) and exclusion zones — brushes marked
//! `proc_exclude: true`, hand-made areas generators must leave alone.

use crate::PluginManager;
use fio_editor::Editor;
use fio_geometry::brush::Solve;
use fio_geometry::placement::{world_box, CentreHalf};
use fio_json::{Map, Value};
use fio_world::{Handle, ObjectRef, World};

/// The ownership tag on generated brushes (record key) and entities
/// (property).
pub const GENERATED_BY: &str = "generated_by";
/// Marks a brush as a zone generators keep out of.
pub const EXCLUDE: &str = "proc_exclude";

/// What a generator sees.
pub struct GenInput<'a> {
    /// The generator entity's position.
    pub origin: [f64; 3],
    /// Its properties (the parameters).
    pub params: &'a Map,
    /// Its id: the ownership tag for the output.
    pub id: &'a str,
    /// Its name: a prefix for the output's names.
    pub name: &'a str,
    /// Solid world boxes it does not own (centre, half extents).
    pub solids: &'a [CentreHalf],
    /// Exclusion zones (centre, half extents).
    pub exclusions: &'a [CentreHalf],
}

impl GenInput<'_> {
    pub fn f64(&self, key: &str, default: f64) -> f64 {
        self.params.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(default)
    }
    pub fn int(&self, key: &str, default: i64) -> i64 {
        self.f64(key, default as f64).round() as i64
    }
    pub fn bool(&self, key: &str, default: bool) -> bool {
        self.params.get(key).map(Value::truthy).unwrap_or(default)
    }
    pub fn str(&self, key: &str, default: &str) -> String {
        match self.params.get(key).and_then(Value::as_str) {
            Some(s) if !s.trim().is_empty() => s.trim().to_string(),
            _ => default.to_string(),
        }
    }
    /// The highest solid top under (x, z) at or below `y`.
    pub fn ground(&self, x: f64, z: f64, y: f64) -> Option<f64> {
        fio_editor::placement::floor_below(x, z, y, self.solids)
    }
    /// Whether the column (x, z) +- r is in an exclusion zone.
    pub fn excluded(&self, x: f64, z: f64, r: f64) -> bool {
        self.exclusions.iter().any(|b| (x - b[0]).abs() <= b[3] + r && (z - b[2]).abs() <= b[5] + r)
    }
}

/// An entity to add.
#[derive(Clone, Debug, PartialEq)]
pub struct GenEntity {
    pub class: String,
    pub pos: [f64; 3],
    pub props: Map,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GenOutput {
    /// Brush records (`pos`, `size`, `textures`, ...).
    pub brushes: Vec<Map>,
    pub entities: Vec<GenEntity>,
}

/// A deterministic rule: the same input gives the same output.
pub trait Generator: Send + Sync {
    fn generate(&self, input: &GenInput) -> Result<GenOutput, String>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Regenerated {
    pub removed: usize,
    pub brushes: usize,
    pub entities: usize,
}

/// The objects `id` owns, brushes then entities.
pub fn owned_by(world: &World, id: &str) -> Vec<ObjectRef> {
    let tagged = |v: Option<&Value>| v.and_then(Value::as_str) == Some(id);
    let mut out: Vec<ObjectRef> = (0..world.brushes.len())
        .filter(|&r| tagged(world.brushes.records[r].get(GENERATED_BY)))
        .map(|r| ObjectRef::Brush(world.brushes.handle(r)))
        .collect();
    out.extend(
        (0..world.things.len())
            .filter(|&r| tagged(world.things.props[r].get(GENERATED_BY)))
            .map(|r| ObjectRef::Thing(world.things.handle(r))),
    );
    out
}

/// Whether thing `h` is a generator some enabled plugin can run.
pub fn is_generator(ed: &Editor, plugins: &PluginManager, h: Handle) -> bool {
    ed.world.things.row(h).is_some_and(|r| plugins.generator_for(&ed.world.things.kind[r]).is_some())
}

/// Run generator `h` and replace its output, as one undo step.
pub fn regenerate(ed: &mut Editor, plugins: &PluginManager, h: Handle) -> Result<Regenerated, String> {
    let row = ed.world.things.row(h).ok_or("the generator is gone")?;
    let kind = ed.world.things.kind[row].to_string();
    let g = plugins.generator_for(&kind).ok_or_else(|| format!("no enabled plugin generates '{kind}'"))?;
    let id = ed.world.things.ids[row].to_string();
    if id.is_empty() {
        return Err("the generator has no id".into());
    }
    let name = ed.world.things.names[row].to_string();
    let p = ed.world.things.pos[row];
    let params = ed.world.things.props[row].clone();
    // The surroundings, read once per regeneration (a user action).
    let mut solids = Vec::new();
    let mut exclusions = Vec::new();
    for rec in &ed.world.brushes.records {
        if rec.get(GENERATED_BY).and_then(Value::as_str) == Some(id.as_str()) {
            continue;
        }
        if rec.get(EXCLUDE).is_some_and(Value::truthy) {
            exclusions.push(world_box(rec, &Solve, None));
        } else if fio_physics_solid(rec) {
            solids.push(world_box(rec, &Solve, None));
        }
    }
    let input = GenInput { origin: [p.x, p.y, p.z], params: &params, id: &id, name: &name, solids: &solids, exclusions: &exclusions };
    let out = g.generate(&input)?;
    // Checked before anything changes: a regeneration applies whole or not at all.
    if let Some(e) = out.entities.iter().find(|e| ed.registry.get(&e.class).is_none()) {
        return Err(format!("unknown entity class '{}'", e.class));
    }
    let owned = owned_by(&ed.world, &id);
    ed.begin(&format!("Regenerate {name}"));
    let mut done = Regenerated::default();
    for o in owned {
        done.removed += ed.remove_object(o) as usize;
    }
    for mut rec in out.brushes {
        rec.insert(GENERATED_BY, Value::Str(id.clone()));
        ed.add_brush(rec);
        done.brushes += 1;
    }
    let mut failed = None;
    for e in out.entities {
        let mut props = e.props;
        props.insert(GENERATED_BY, Value::Str(id.clone()));
        match ed.add_entity(&e.class, e.pos, &props) {
            Ok(_) => done.entities += 1,
            Err(err) => failed = Some(format!("{}: {err:?}", e.class)),
        }
    }
    ed.commit();
    if let Some(e) = failed {
        return Err(e);
    }
    Ok(done)
}

/// Every generator in the map whose plugin is enabled, each its own step.
pub fn regenerate_all(ed: &mut Editor, plugins: &PluginManager) -> Result<Regenerated, String> {
    let gens: Vec<Handle> = (0..ed.world.things.len())
        .filter(|&r| plugins.generator_for(&ed.world.things.kind[r]).is_some())
        .map(|r| ed.world.things.handle(r))
        .collect();
    let mut total = Regenerated::default();
    for h in gens {
        let r = regenerate(ed, plugins, h)?;
        total.removed += r.removed;
        total.brushes += r.brushes;
        total.entities += r.entities;
    }
    Ok(total)
}

/// A brush generators stand on and avoid: solid world geometry (not
/// triggers, volumes, tool brushes).
fn fio_physics_solid(rec: &Map) -> bool {
    fio_editor::placement::solid_boxes(std::slice::from_ref(rec)).len() == 1
}

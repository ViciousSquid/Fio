//! What a brush *is* to collision, from its authored record: the single
//! source-of-truth predicates `engine/constants.py` and `engine/player.py`
//! share (`is_solid_world_brush`, `_blocks_player`), and how the spatial
//! grid files it (`SpatialGrid.populate`).
//!
//! These read the record, so they run when a row is filed or when the
//! world's journal says the row changed -- never per query.

use fio_geometry::kinds::{self, PASS_PLAYER};
use fio_json::{Map, Value};
use fio_world::spatial::PARKED_HIDDEN_KEY;

#[inline]
fn t(rec: &Map, key: &str) -> bool {
    rec.get(key).is_some_and(Value::truthy)
}

/// `engine.spatial.authored_hidden(brush)`: the map's own `hidden`,
/// ignoring a streaming layer's park.
pub fn authored_hidden(rec: &Map) -> bool {
    match rec.get(PARKED_HIDDEN_KEY) {
        Some(v) => v.truthy(),
        None => t(rec, "hidden"),
    }
}

/// `is_curve_brush`.
pub fn is_curve(rec: &Map) -> bool {
    matches!(rec.get("patch"), Some(Value::Object(_)))
}

pub fn is_mover_or_door(rec: &Map) -> bool {
    t(rec, "is_mover") || t(rec, "is_door")
}

/// `'is_mover' in b or 'is_door' in b` (key presence, Python's gather test).
pub fn has_mover_key(rec: &Map) -> bool {
    rec.contains_key("is_mover") || rec.contains_key("is_door")
}

/// `is_solid_world_brush(brush)`.
pub fn is_solid_world_brush(rec: &Map) -> bool {
    if t(rec, "hidden") || t(rec, "is_fog") || t(rec, "_passes_through") {
        return false;
    }
    if is_curve(rec) {
        return false;
    }
    if t(rec, "is_gravity_volume") {
        return false;
    }
    if t(rec, "is_trigger") && !is_mover_or_door(rec) {
        return false;
    }
    !kinds::is_water_brush(rec)
}

/// `_blocks_player(brush)` given the brush's pass mask (what
/// `mark_passes` wrote into the dict in Python; the grid keeps it per row).
pub fn blocks_player(rec: &Map, passes: u32) -> bool {
    if t(rec, "_physics_body") {
        return false;
    }
    if t(rec, "disabled") {
        return false;
    }
    if passes & PASS_PLAYER != 0 {
        return false;
    }
    is_solid_world_brush(rec)
}

/// The pass mask a record carries without a grid having marked it
/// (`brush.get('_passes', 0)`).
pub fn record_passes(rec: &Map) -> u32 {
    rec.get("_passes").and_then(Value::as_i64).map(|v| v as u32).unwrap_or(0)
}

/// How `SpatialGrid.populate` files a brush.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filing {
    /// Not part of the grid (authored-hidden, fog, a physics body, a plain
    /// trigger, a curve's own brush, an unplayable gravity volume).
    Skip,
    /// Not solid: a gravity volume, filed in its own index.
    Gravity,
    /// Not solid: water, kept apart for swim queries.
    Water,
    /// A solid that never moves.
    Static,
    /// A mover or door: filed for its whole travel, read where it is now.
    Moving,
}

/// `populate`'s classification of one record. `physics_bodies`: whether
/// `is_physics` brushes are simulated this session (then `_physics_body`
/// would be set on them in Python and the grid leaves them out).
pub fn filing(rec: &Map, physics_bodies: bool) -> Filing {
    if authored_hidden(rec) || t(rec, "is_fog") {
        return Filing::Skip;
    }
    if t(rec, "_physics_body") || (physics_bodies && t(rec, kinds::PHYSICS_FLAG)) {
        return Filing::Skip;
    }
    if t(rec, "is_gravity_volume") {
        return if kinds::playable(rec) { Filing::Gravity } else { Filing::Skip };
    }
    if kinds::is_water_brush(rec) {
        return Filing::Water;
    }
    let dynamic = is_mover_or_door(rec);
    if t(rec, "is_trigger") && !dynamic {
        return Filing::Skip;
    }
    if is_curve(rec) {
        return Filing::Skip;
    }
    if dynamic {
        Filing::Moving
    } else {
        Filing::Static
    }
}

/// `add_static` refuses these kinds (only `populate` files them).
pub fn add_static_refuses(rec: &Map) -> bool {
    t(rec, "is_gravity_volume") || kinds::is_water_brush(rec) || is_mover_or_door(rec) || t(rec, "is_trigger") || is_curve(rec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::parse;

    fn rec(s: &str) -> Map {
        parse(s).unwrap().as_object().unwrap().clone()
    }

    // tests/physics/test_player_collision.py::test_what_counts_as_solid_for_the_player
    #[test]
    fn what_counts_as_solid_for_the_player() {
        let base = r#""pos": [0,0,0], "size": [64,64,64], "textures": {"top": "Dev/512.jpg"}"#;
        for (props, blocks) in [
            ("", true),
            (r#", "hidden": true"#, false),
            (r#", "disabled": true"#, false),
            (r#", "is_fog": true"#, false),
            (r#", "is_water": true"#, false),
            (r#", "shader": "Water""#, false),
            (r#", "is_trigger": true"#, false),
            (r#", "is_trigger": true, "is_mover": true"#, true),
            (r#", "is_trigger": true, "is_door": true"#, true),
            (r#", "_physics_body": true"#, false),
        ] {
            let r = rec(&format!("{{{base}{props}}}"));
            assert_eq!(blocks_player(&r, record_passes(&r)), blocks, "{props}");
        }
    }

    // test_a_water_textured_brush_is_not_solid
    #[test]
    fn water_texture_is_not_solid() {
        let r = rec(r#"{"pos": [0,0,0], "size": [64,64,64], "textures": {"top": "assets/textures/Water_Blue.png"}}"#);
        assert!(!blocks_player(&r, 0));
    }

    // tests/spatial/test_spatial_grid.py membership rules (hidden/fog, triggers,
    // water, parked brushes).
    #[test]
    fn filing_rules() {
        assert_eq!(filing(&rec(r#"{"hidden": true}"#), false), Filing::Skip);
        assert_eq!(filing(&rec(r#"{"is_fog": true}"#), false), Filing::Skip);
        assert_eq!(filing(&rec(r#"{"is_trigger": true}"#), false), Filing::Skip);
        assert_eq!(filing(&rec(r#"{"is_trigger": true, "is_mover": true}"#), false), Filing::Moving);
        assert_eq!(filing(&rec(r#"{"is_trigger": true, "is_door": true}"#), false), Filing::Moving);
        assert_eq!(filing(&rec(r#"{"is_water": true}"#), false), Filing::Water);
        assert_eq!(filing(&rec(r#"{"hidden": true, "_bw_parked_hidden": false}"#), false), Filing::Static);
        assert_eq!(filing(&rec(r#"{"hidden": true, "_bw_parked_hidden": true}"#), false), Filing::Skip);
        assert_eq!(filing(&rec(r#"{"is_physics": true}"#), true), Filing::Skip);
        assert_eq!(filing(&rec(r#"{"is_physics": true}"#), false), Filing::Static);
        assert_eq!(filing(&rec(r#"{"patch": {}}"#), false), Filing::Skip);
    }
}

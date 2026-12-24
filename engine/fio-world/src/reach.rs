//! How far an object may be from the origin while a map is edited or
//! played: what a map's file may say (`fio_format::validation`), held to
//! whatever moves it. The stores ask here, so a place that is no number, or
//! past the edge of any world, is in no column: it would be in no cell of
//! the grid, and a ray towards it would have no end.

use fio_format::validation::WORLD_COORDINATE_LIMIT;
use fio_json::{Map, Value};
use fio_math::DVec3;

use crate::spatial::{CELL_SIZE, FURTHEST_CELL};

/// Whether every number is one, and within the world.
#[inline]
pub fn in_world(at: [f64; 3]) -> bool {
    // (A NaN is not `<=` anything.)
    at.iter().all(|v| v.abs() <= WORLD_COORDINATE_LIMIT)
}

/// `at`, or where the world ends on its way there; what is no number is 0.
pub fn into_world(at: [f64; 3]) -> [f64; 3] {
    within(at, WORLD_COORDINATE_LIMIT)
}

fn within(at: [f64; 3], limit: f64) -> [f64; 3] {
    at.map(|v| if v.is_nan() { 0.0 } else { v.clamp(-limit, limit) })
}

/// `rec[key]` as the store's columns have it, a place or a size. One out of
/// the world is made `was` in the record too, for what reads that. A new
/// record (`was` is `None`) is taken as its map has it, which validation has
/// seen, so long as there is a cell where it is.
pub(crate) fn hold(rec: &mut Map, key: &str, was: Option<DVec3>) -> DVec3 {
    let Some(at) = rec.get(key).and_then(Value::as_vec3) else {
        return DVec3::ZERO;
    };
    let good = was.map_or_else(|| within(at, FURTHEST_CELL * CELL_SIZE), |was| if in_world(at) { at } else { was.to_array() });
    if good == at {
        return DVec3::from_array(at);
    }
    let was = DVec3::from_array(good);
    rec.insert(key, Value::vec3(was.to_array()));
    was
}

#[cfg(test)]
mod tests {
    use crate::World;

    const FAR: [f64; 4] = [f64::NAN, f64::INFINITY, -1e300, 1.1e7];

    fn world() -> World {
        let doc = r#"{"brushes":[{"id":"b","pos":[1,2,3],"size":[64,64,64]}],
            "things":[{"type":"light","pos":[4,5,6],"properties":{"id":"t"}}]}"#;
        World::from_level(&fio_json::parse(doc).unwrap()).unwrap()
    }

    #[test]
    fn nothing_moves_a_thing_out_of_the_world() {
        let mut w = world();
        let h = w.things.handle(0);
        for v in FAR {
            assert!(!w.set_thing_pos(h, [0.0, v, 0.0].into()), "{v}");
            assert_eq!(w.things.pos[0].to_array(), [4.0, 5.0, 6.0]);
        }
        assert!(w.set_thing_pos(h, [1e7, 0.0, -1e7].into()));
        let mut rec = fio_json::Map::new();
        rec.insert("type", "light".into());
        rec.insert("pos", fio_json::Value::vec3([f64::NAN, 1e300, 7.0]));
        w.replace_thing_record(h, &rec);
        assert_eq!(w.things.pos[0].to_array(), [0.0, 1e7, 7.0]);
        let new = w.add_thing_record(&rec);
        assert_eq!(w.things.pos[w.things.row(new).unwrap()].to_array(), [0.0, 1e7, 7.0]);
    }

    #[test]
    fn a_new_brush_is_where_a_cell_can_be() {
        let mut w = world();
        let mut rec = w.brushes.records[0].clone();
        rec.insert("pos", fio_json::Value::vec3([f64::NAN, 1e300, 1e9]));
        w.add_brush(rec);
        assert_eq!(w.brushes.pos[1].to_array(), [0.0, 512.0 * (1u64 << 40) as f64, 1e9]);
    }

    #[test]
    fn a_brush_put_out_of_the_world_stays_where_it_was_in_its_record_too() {
        let mut w = world();
        let h = w.brushes.handle(0);
        for v in FAR {
            for key in ["pos", "size"] {
                w.brush_record_mut(h).unwrap().insert(key, fio_json::Value::vec3([v, 0.0, 0.0]));
                w.commit_brush(h, crate::journal::MOVED);
            }
            assert_eq!((w.brushes.pos[0].to_array(), w.brushes.size[0].to_array()), ([1.0, 2.0, 3.0], [64.0; 3]));
            assert_eq!(w.brushes.records[0].get("pos").unwrap().as_vec3(), Some([1.0, 2.0, 3.0]));
            assert_eq!(w.brushes.records[0].get("size").unwrap().as_vec3(), Some([64.0; 3]));
        }
    }
}

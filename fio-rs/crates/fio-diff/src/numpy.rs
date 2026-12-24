//! The published tables as Python's arrays: the one place where the
//! engine's typed rows become the bytes `tools/trace_play.py::_digest`
//! hashes (`ndarray.tobytes()` of the first `count` rows: C order, little
//! endian).
//!
//! The engine neither keeps nor knows this layout. It is made here when a
//! column is asked for, so what the comparison costs, only the comparison
//! pays.
//!
//! | name | Python | dtype, row shape |
//! |---|---|---|
//! | `brush_bounds` | `RenderTable.bounds[:count]` | f64 x6 |
//! | `brush_rot` | `RenderTable.rot[:count]` | f32 x4 |
//! | `brush_hidden` | `RenderTable.hidden[:count]` | bool |
//! | `pos` … `model_recipe_id` | `EntityTable.<name>[:count]` | see `entity_table.py::_COLUMNS` |
//! | `visible` | `state.visible_thing_slots` as `<i8` | i64 |

use fio_sim::entity_table::EntityTable;
use fio_sim::publish::Frame;

/// Brush-table columns `trace_play` digests, in digest order.
pub const BRUSH_COLUMNS: [&str; 3] = ["brush_bounds", "brush_rot", "brush_hidden"];

/// Entity-table columns `trace_play` digests (`tools/trace_play.py::COLUMNS`),
/// in digest order, followed by the visible thing slots.
pub const ENTITY_COLUMNS: [&str; 11] = [
    "pos",
    "hidden",
    "class_bits",
    "sprite_key_id",
    "sprite_size",
    "monster_angle",
    "model_base_matrix",
    "render_alpha",
    "sprite_fixed_yaw",
    "model_recipe_id",
    "visible",
];

/// Every column, in digest order.
pub fn names() -> impl Iterator<Item = &'static str> {
    BRUSH_COLUMNS.into_iter().chain(ENTITY_COLUMNS)
}

fn bytes<const N: usize>(rows: impl Iterator<Item = [u8; N]>) -> Vec<u8> {
    rows.flatten().collect()
}

/// A column of `frame` as Python's `tobytes()` gives it; `None`: there is
/// none of that name.
pub fn column(frame: &Frame, name: &str) -> Option<Vec<u8>> {
    let t = &frame.entities;
    let brushes = frame.brushes.rows().iter();
    fn each<'t, T>(
        t: &'t EntityTable,
        of: impl Fn(&EntityTable, usize) -> T + 't,
    ) -> impl Iterator<Item = T> + 't {
        (0..t.count()).map(move |row| of(t, row))
    }
    Some(match name {
        "brush_bounds" => bytes(brushes.flat_map(|r| r.bounds).map(f64::to_le_bytes)),
        "brush_rot" => bytes(brushes.flat_map(|r| r.rot).map(f32::to_le_bytes)),
        "brush_hidden" => brushes.map(|r| u8::from(r.hidden)).collect(),
        "pos" => bytes(each(t, EntityTable::pos).flatten().map(f64::to_le_bytes)),
        "hidden" => each(t, EntityTable::hidden).map(u8::from).collect(),
        "class_bits" => bytes(each(t, EntityTable::class_bits).map(u16::to_le_bytes)),
        "sprite_key_id" => bytes(each(t, EntityTable::sprite_key).map(i32::to_le_bytes)),
        "sprite_size" => bytes(
            each(t, EntityTable::sprite_size)
                .flatten()
                .map(f32::to_le_bytes),
        ),
        "monster_angle" => bytes(each(t, EntityTable::monster_angle).map(f64::to_le_bytes)),
        "model_base_matrix" => bytes(
            each(t, EntityTable::model_base_matrix)
                .flatten()
                .map(f32::to_le_bytes),
        ),
        "render_alpha" => bytes(each(t, EntityTable::render_alpha).map(f32::to_le_bytes)),
        "sprite_fixed_yaw" => bytes(each(t, EntityTable::sprite_fixed_yaw).map(f32::to_le_bytes)),
        "model_recipe_id" => bytes(each(t, EntityTable::model_recipe_id).map(i32::to_le_bytes)),
        "visible" => bytes(t.visible_slots().map(|slot| (slot as i64).to_le_bytes())),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_sim::PlaySession;

    /// Each column is as long as its dtype and shape make it, and holds the
    /// rows' values little endian, a row after a row.
    #[test]
    fn columns_are_numpys_tobytes() {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[{"id":"a","pos":[1,2,3],"size":[2,4,6],"hidden":true}],
                "things":[{"type":"playerstart","pos":[0,128,0],"properties":{"id":"s","angle":270.0}},
                          {"type":"light","pos":[1,2,3],"properties":{"id":"l"}}]}"#,
        )
        .unwrap();
        let world = fio_world::World::from_level(&doc).unwrap();
        let mut frame = Frame::default();
        PlaySession::publish(&world, None, &mut frame);
        let of = |name| column(&frame, name).unwrap();
        let bounds: Vec<u8> = [1.0f64, 2.0, 3.0, 1.0, 2.0, 3.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(of("brush_bounds"), bounds);
        assert_eq!(of("brush_rot"), [0u8; 16]);
        assert_eq!(of("brush_hidden"), [1]);
        let widths = [48, 16, 1, 24, 1, 2, 4, 8, 8, 64, 4, 4, 4, 8];
        for (name, width) in names().zip(widths) {
            let rows = if name.starts_with("brush") { 1 } else { 2 };
            assert_eq!(of(name).len(), rows * width, "{name}");
        }
        assert_eq!(of("monster_angle")[..8], 270.0f64.to_le_bytes());
        assert_eq!(of("pos")[8..16], 128.0f64.to_le_bytes());
        assert_eq!(
            of("visible"),
            [0i64.to_le_bytes(), 1i64.to_le_bytes()].concat()
        );
        assert!(column(&frame, "nothing").is_none());
    }
}

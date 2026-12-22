//! What a property page reads from beyond its own object (a key door's key,
//! a water's reflection probe) and the edits that make another object.

use fio_editor::{Command, NewEntity};
use fio_json::{Map, Value};
use fio_logic::pystr::py_str;
use fio_world::{Handle, ObjectRef, World};

fn s(m: &Map, key: &str) -> String {
    match m.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_str(v),
    }
}

/// The smallest side of a LightVolume's box (`LightVolume.MIN_SIZE`).
const LIGHT_VOLUME_MIN: f64 = 8.0;

/// `LightVolume.from_bounds`: a LightVolume that fills `brush`'s world box,
/// its source at the centre.
pub fn light_volume_filling(brush: &Map) -> NewEntity {
    let [x, y, z, hx, hy, hz] = fio_geometry::placement::world_box(brush, &fio_geometry::brush::Solve, None);
    let list = |v: [f64; 3]| Value::Array(v.map(Value::Float).to_vec());
    let mut props = Map::new();
    props.insert("volume_size", list([hx, hy, hz].map(|h| (h * 2.0).max(LIGHT_VOLUME_MIN))));
    props.insert("source_offset", list([0.0; 3]));
    NewEntity { class: "LightVolume".into(), pos: list([x, y, z]), ctor: None, props }
}

// ---------------------------------------------------------------------------
// Key doors
// ---------------------------------------------------------------------------

/// A door's key: the first Prop collected as the key named `key`, with what
/// the panel says of it.
pub fn door_key(w: &World, key: &str) -> Option<(Handle, String)> {
    let r = (0..w.things.len()).find(|&r| {
        let p = &w.things.props[r];
        matches!(crate::props::class_of(&w.things.kind[r]), crate::props::Class::Prop | crate::props::Class::PropPhysics)
            && s(p, "collect_type") == "key"
            && s(p, "collect_key_name") == key
    })?;
    let at = w.things.pos[r];
    let name = s(&w.things.props[r], "name");
    let name = if name.is_empty() { "unnamed".into() } else { name };
    Some((w.things.handle(r), format!("Linked to: {name} ({:.0}, {:.0}, {:.0})", at.x, at.y, at.z)))
}

// ---------------------------------------------------------------------------
// Water
// ---------------------------------------------------------------------------

/// `WATER_PROBE_HEIGHT`: a standing player's.
const PROBE_HEIGHT: f64 = 100.0;

/// `water_probe_of`: the ReflectionProbe this water's High quality box made.
pub fn water_probe_of(w: &World, brush_id: &str) -> Option<Handle> {
    if brush_id.is_empty() {
        return None;
    }
    (0..w.things.len())
        .find(|&r| crate::props::token(&w.things.kind[r]) == "reflectionprobe" && s(&w.things.props[r], "water_brush") == brush_id)
        .map(|r| w.things.handle(r))
}

/// `make_water_probe`: over the middle of the water, a player's height
/// above its surface, reaching its centre and at least its half width.
fn water_probe(b: &Map, id: &str) -> NewEntity {
    let v3 = |key: &str, d: f64| crate::forms::vec3(b, key, [d; 3]);
    let pos = v3("pos", 0.0);
    let size = v3("size", 64.0).map(f64::abs);
    let radius = 512f64.max(0.5 * size[0].hypot(size[2])).max(size[1] / 2.0 + PROBE_HEIGHT + 16.0);
    let mut ctor = Map::new();
    ctor.insert("radius", Value::Float((radius * 10.0).round() / 10.0));
    ctor.insert("water_brush", Value::Str(id.into()));
    NewEntity {
        class: "ReflectionProbe".into(),
        pos: crate::forms::floats([pos[0], pos[1] + size[1] / 2.0 + PROBE_HEIGHT, pos[2]]),
        ctor: Some(ctor),
        props: Map::new(),
    }
}

/// What goes with a water brush's High quality box, on or off
/// (`_set_water_high_quality`): the probe made over it, or that probe gone
/// (never one the author placed). `None`: nothing more to do.
pub fn water_quality_command(w: &World, brush: Handle, record: &Map, on: bool) -> Option<Command> {
    let row = w.brushes.row(brush)?;
    let id = w.brushes.ids[row].to_string();
    let label = "High quality water";
    match (on, water_probe_of(w, &id)) {
        (true, None) if !id.is_empty() => {
            Some(Command::AddEntities { label: label.into(), entities: vec![water_probe(record, &id)], select: false })
        }
        (false, Some(h)) => Some(Command::RemoveObjects { label: label.into(), objects: vec![ObjectRef::Thing(h)] }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waters_probe_stands_over_it() {
        let b = fio_json::parse(r#"{"id": "w1", "pos": [10, 20, 30], "size": [2000, 40, 1000]}"#).unwrap();
        let p = water_probe(b.as_object().unwrap(), "w1");
        assert_eq!(p.pos, crate::forms::floats([10.0, 140.0, 30.0]));
        assert_eq!(p.ctor.unwrap().get("radius"), Some(&Value::Float(1118.0)));
    }
}

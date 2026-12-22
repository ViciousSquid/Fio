//! What a property page reads from beyond its own object: the fires an
//! explosion leaves (`_linked_fire_spawner`), a key door's key, a water's
//! reflection probe, the starts of a LevelChanger's target map; and the
//! edits that touch more than one object, each one undo step.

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
// "Leaves flames behind"
// ---------------------------------------------------------------------------

/// The fires a fire spawner makes: how many, how far out.
pub const FIRE_COUNT: i64 = 4;
pub const FIRE_RADIUS: f64 = 96.0;
const FIRE_HEIGHT: f64 = 32.0;

/// Whether a connection record is an OnExplode -> Spawn.
fn spawns_on_explode(c: &Map) -> bool {
    s(c, "output") == "OnExplode" && s(c, "input").to_lowercase() == "spawn"
}

/// Whether that connection goes to the entity of these properties: by its
/// id, or its name where the connection has none.
fn goes_to(c: &Map, props: &Map) -> bool {
    let id = s(c, "target_id");
    if id.is_empty() {
        s(props, "name") == s(c, "target")
    } else {
        s(props, "id") == id
    }
}

/// The LogicSpawner `thing`'s OnExplode spawns from.
pub fn linked_fire_spawner(w: &World, thing: Handle) -> Option<Handle> {
    let row = w.things.row(thing)?;
    for c in w.things.io[row].iter().filter_map(Value::as_object).filter(|c| spawns_on_explode(c)) {
        let found = (0..w.things.len())
            .find(|&r| crate::props::token(&w.things.kind[r]) == "logicspawner" && goes_to(c, &w.things.props[r]));
        if let Some(r) = found {
            return Some(w.things.handle(r));
        }
    }
    None
}

/// `_add_fire_spawner`: a LogicSpawner that scatters fires around `thing`
/// when it explodes: placed at it, wired to its OnExplode, spawning one
/// batch partway into the explosion. The command, and what to say.
pub fn add_fire_spawner(w: &World, thing: Handle, id: String, fire: &str) -> Option<(Command, String)> {
    let row = w.things.row(thing)?;
    let p = &w.things.props[row];
    let taken: std::collections::HashSet<String> =
        w.things.props.iter().map(|p| s(p, "name")).chain(w.brushes.records.iter().map(|b| s(b, "name"))).collect();
    let own = s(p, "name");
    let base = format!("{}_fires", if own.is_empty() { "explosion" } else { &own });
    let name = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}_{n}"))).find(|n| !taken.contains(n))?;
    // The fires stand on what the explosion stands on: an EXPLOSION's
    // position, and a Prop's, is its base; another Effect's its middle. A
    // spawned fire is placed by its middle.
    let at = w.things.pos[row];
    let mut y = at.y;
    if s(p, "type") == "effect" && s(p, "effect_type").to_uppercase() != "EXPLOSION" {
        y -= crate::forms::number(p, "height", 46.0) * 0.5;
    }
    y += FIRE_HEIGHT * 0.5;
    let mut fires = Map::new();
    for (k, v) in [
        ("effect_type", Value::Str("FIRE".into())),
        ("width", Value::Float(22.0)),
        ("height", Value::Float(FIRE_HEIGHT)),
        ("light_enabled", Value::Bool(true)),
        ("light_radius", Value::Float(160.0)),
        ("light_intensity", Value::Float(1.2)),
        ("emitter", Value::Str("SMOKE".into())),
        ("emitter_rate", Value::Float(0.5)),
        ("fire_texture", Value::Str(fire.into())),
    ] {
        fires.insert(k, v);
    }
    let mut ctor = Map::new();
    for (k, v) in [
        ("name", Value::Str(name.clone())),
        ("id", Value::Str(id.clone())),
        ("spawn_type", Value::Str("Effect".into())),
        ("spawn_count", Value::Int(FIRE_COUNT)),
        ("spawn_radius", Value::Float(FIRE_RADIUS)),
        ("max_spawn", Value::Int(FIRE_COUNT)),
        ("spawn_properties", Value::Object(fires)),
    ] {
        ctor.insert(k, v);
    }
    let mut c = Map::new();
    let delay = (crate::forms::number(p, "lifetime", 0.5) * 0.4 * 100.0).round() / 100.0;
    for (k, v) in [
        ("output", Value::Str("OnExplode".into())),
        ("target", Value::Str(name.clone())),
        ("input", Value::Str("Spawn".into())),
        ("parameter", Value::Str(String::new())),
        ("delay", Value::Float(delay)),
        ("fire_once", Value::Bool(false)),
        ("target_id", Value::Str(id)),
    ] {
        c.insert(k, v);
    }
    let mut io = w.things.io[row].clone();
    io.push(Value::Object(c));
    let entity = NewEntity {
        class: "LogicSpawner".into(),
        pos: crate::forms::floats([at.x, y, at.z]),
        ctor: Some(ctor),
        props: Map::new(),
    };
    let label = "Leave flames behind";
    let command = Command::Together {
        label: label.into(),
        commands: vec![
            Command::AddEntities { label: label.into(), entities: vec![entity], select: false },
            Command::EditConnections { object: ObjectRef::Thing(thing), label: label.into(), connections: io, name_target: None },
        ],
    };
    let said = format!(
        "Added fire spawner '{name}': {FIRE_COUNT} fires within {} u when this explodes",
        FIRE_RADIUS as i64
    );
    Some((command, said))
}

/// `_remove_fire_spawner`: that spawner and the connections to it gone.
pub fn remove_fire_spawner(w: &World, thing: Handle) -> Option<Command> {
    let spawner = linked_fire_spawner(w, thing)?;
    let row = w.things.row(thing)?;
    let props = &w.things.props[w.things.row(spawner)?];
    let kept: Vec<Value> = w.things.io[row]
        .iter()
        .filter(|c| !c.as_object().is_some_and(|c| spawns_on_explode(c) && goes_to(c, props)))
        .cloned()
        .collect();
    let label = "Leave no flames";
    Some(Command::Together {
        label: label.into(),
        commands: vec![
            Command::EditConnections { object: ObjectRef::Thing(thing), label: label.into(), connections: kept, name_target: None },
            Command::RemoveObjects { label: label.into(), objects: vec![ObjectRef::Thing(spawner)] },
        ],
    })
}

/// The fires' picture changed on their spawner.
pub fn set_fires(w: &World, spawner: Handle, fire: &str) -> Option<Command> {
    let mut p = w.things.props[w.things.row(spawner)?].clone();
    crate::forms::set_spawned(&mut p, |sp| {
        sp.insert("fire_texture", Value::Str(fire.into()));
    });
    Some(Command::SetThingProperty { thing: spawner, key: crate::forms::SPAWNED.into(), value: p.get(crate::forms::SPAWNED)?.clone() })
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

// ---------------------------------------------------------------------------
// Destination Spawn
// ---------------------------------------------------------------------------

/// `start_rules.start_names`: a map's PlayerStarts by name, the primary
/// first, then as they were made.
pub fn start_names(level: &Value) -> Vec<String> {
    let empty = Map::new();
    let starts: Vec<&Map> = level
        .get("things")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter(|t| s(t, "type").to_lowercase() == "playerstart")
        .map(|t| t.get("properties").and_then(Value::as_object).unwrap_or(&empty))
        .collect();
    let key = |i: usize| match starts[i].get("creation_index") {
        Some(Value::Int(n)) => (0, *n, i),
        _ => (1, 0, i),
    };
    let primary = (0..starts.len()).filter(|&i| starts[i].get("primary") == Some(&Value::Bool(true))).min_by_key(|&i| key(i));
    let primary = primary.or_else(|| (0..starts.len()).min_by_key(|&i| key(i)));
    let mut order: Vec<usize> = (0..starts.len()).collect();
    order.sort_by_key(|&i| (Some(i) != primary, key(i)));
    let mut names: Vec<String> = Vec::new();
    for i in order {
        if let Some(Value::Str(n)) = starts[i].get("name") {
            if !n.is_empty() && !names.contains(n) {
                names.push(n.clone());
            }
        }
    }
    names
}

/// The named starts of the map `target` names, read from its file.
pub fn target_starts(root: &std::path::Path, target: &str) -> Vec<String> {
    let Some(path) = fio_sim::io_host::map_path(target) else { return Vec::new() };
    std::fs::read(root.join(path))
        .ok()
        .and_then(|b| fio_json::parse_bytes(&b).ok())
        .map(|v| start_names(&v))
        .unwrap_or_default()
}

/// `destination_spawn_choices`: what the list shows, with what each stores.
/// A stored name the map has not got stays, marked.
pub fn destination_choices(names: &[String], current: &str) -> Vec<(String, String)> {
    let mut out = vec![("<Primary>".to_string(), String::new())];
    out.extend(names.iter().map(|n| (n.clone(), n.clone())));
    if !current.is_empty() && !names.iter().any(|n| n == current) {
        out.push((format!("{current} (missing)"), current.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_maps_starts_primary_first_then_as_made() {
        let level = fio_json::parse(
            r#"{"things": [
                {"type": "PlayerStart", "properties": {"name": "late", "creation_index": 5}},
                {"type": "playerstart", "properties": {"name": "early", "creation_index": 1}},
                {"type": "playerstart", "properties": {"name": "main", "creation_index": 3, "primary": true}},
                {"type": "playerstart", "properties": {"name": "early"}},
                {"type": "light", "properties": {"name": "lamp"}}
            ]}"#,
        )
        .unwrap();
        assert_eq!(start_names(&level), ["main", "early", "late"]);
        let shown = destination_choices(&start_names(&level), "gone");
        assert_eq!(shown[0], ("<Primary>".into(), String::new()));
        assert_eq!(shown.last().unwrap(), &("gone (missing)".into(), "gone".into()));
        assert_eq!(destination_choices(&[], "").len(), 1);
    }

    #[test]
    fn a_waters_probe_stands_over_it() {
        let b = fio_json::parse(r#"{"id": "w1", "pos": [10, 20, 30], "size": [2000, 40, 1000]}"#).unwrap();
        let p = water_probe(b.as_object().unwrap(), "w1");
        assert_eq!(p.pos, crate::forms::floats([10.0, 140.0, 30.0]));
        assert_eq!(p.ctor.unwrap().get("radius"), Some(&Value::Float(1118.0)));
    }
}

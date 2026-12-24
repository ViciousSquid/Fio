//! "Leaves flames behind" (`PropertyEditor._add_fire_spawner`,
//! `_remove_fire_spawner`, `_linked_fire_spawner`): a LogicSpawner wired to
//! an explosion's OnExplode, which scatters fires around it.

use fio_json::{Map, Value};
use fio_world::{Handle, ObjectRef};

use crate::editor::{Editor, EditorError};
use crate::pynum::float;

/// `FIRE_SPAWNER_COUNT`, `FIRE_SPAWNER_RADIUS`, `FIRE_SPAWNER_FIRE`'s height.
const COUNT: i64 = 4;
const RADIUS: f64 = 96.0;
const FIRE_HEIGHT: f64 = 32.0;
const FIRE: &str = "assets/textures/effects/fire01.gif";

fn text<'a>(p: &'a Map, key: &str) -> &'a str {
    p.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Whether the connection `c` is `OnExplode` -> `Spawn` on the thing with `p`.
fn leads_to(c: &Value, p: &Map) -> bool {
    let Some(c) = c.as_object() else { return false };
    text(c, "output") == "OnExplode"
        && text(c, "input").eq_ignore_ascii_case("spawn")
        && match text(c, "target_id") {
            "" => text(p, "name") == text(c, "target"),
            id => text(p, "id") == id,
        }
}

impl Editor {
    /// The LogicSpawner `thing`'s OnExplode spawns from.
    pub fn fire_spawner(&self, thing: Handle) -> Option<Handle> {
        let t = &self.world.things;
        self.connections_of(ObjectRef::Thing(thing))
            .iter()
            .find_map(|c| {
                (0..t.len())
                    .find(|&r| &*t.kind[r] == "logicspawner" && leads_to(c, &t.props[r]))
                    .map(|r| t.handle(r))
            })
    }

    /// Make the spawner, wired and placed at `thing`; what to tell the author.
    pub fn leave_flames(&mut self, thing: Handle) -> Result<String, EditorError> {
        let Some(row) = self.world.things.row(thing) else {
            return Ok(String::new());
        };
        if self.fire_spawner(thing).is_some() {
            return Ok(String::new());
        }
        let p = &self.world.things.props[row];
        let number = |key: &str, default: f64| p.get(key).map_or(Some(default), float);
        let base = match text(p, "name") {
            n if n.is_empty() => "explosion_fires".to_string(),
            n => format!("{n}_fires"),
        };
        let taken = self.all_names();
        let name = std::iter::once(base.clone())
            .chain((2..).map(|n| format!("{base}_{n}")))
            .find(|n| !taken.contains(n))
            .unwrap_or(base);
        // The fires stand on what the explosion stands on: an EXPLOSION, and
        // a Prop, is placed by its base, any other Effect by its middle.
        let at = self.world.things.pos[row];
        let mut y = at.y;
        if &*self.world.things.kind[row] == "effect"
            && !text(p, "effect_type").eq_ignore_ascii_case("EXPLOSION")
        {
            y -= number("height", 46.0).unwrap_or(0.0) * 0.5;
        }
        y += FIRE_HEIGHT * 0.5;
        // `round(x, 2)`: both round the exact value, half to even.
        let delay = number("lifetime", 0.5).unwrap_or(0.5) * 0.4;
        let delay = format!("{delay:.2}").parse().unwrap_or(delay);

        let mut rec = self.new_thing_record("LogicSpawner", &Value::vec3([at.x, y, at.z]))?;
        let mut fire = Map::new();
        for (k, v) in [
            ("effect_type", Value::Str("FIRE".into())),
            ("width", Value::Float(22.0)),
            ("height", Value::Float(FIRE_HEIGHT)),
            ("light_enabled", Value::Bool(true)),
            ("light_radius", Value::Float(160.0)),
            ("light_intensity", Value::Float(1.2)),
            ("emitter", Value::Str("SMOKE".into())),
            ("emitter_rate", Value::Float(0.5)),
            ("fire_texture", Value::Str(FIRE.into())),
        ] {
            fire.insert(k, v);
        }
        let mut id = String::new();
        if let Some(Value::Object(sp)) = rec.get_mut("properties") {
            for (k, v) in [
                ("name", Value::Str(name.clone())),
                ("spawn_type", Value::Str("Effect".into())),
                ("spawn_count", Value::Int(COUNT)),
                ("spawn_radius", Value::Float(RADIUS)),
                ("max_spawn", Value::Int(COUNT)),
                ("spawn_properties", Value::Object(fire)),
            ] {
                sp.insert(k, v);
            }
            id = text(sp, "id").to_string();
        }
        let mut wire = Map::new();
        for (k, v) in [
            ("output", Value::Str("OnExplode".into())),
            ("target", Value::Str(name.clone())),
            ("input", Value::Str("Spawn".into())),
            ("parameter", Value::Str(String::new())),
            ("delay", Value::Float(delay)),
            ("fire_once", Value::Bool(false)),
            ("target_id", Value::Str(id)),
        ] {
            wire.insert(k, v);
        }
        let mut wires = self.connections_of(ObjectRef::Thing(thing));
        wires.push(Value::Object(wire));
        let selected = self.selection.clone();
        self.begin("Add fire spawner");
        self.add_records("Add fire spawner", &[], &[rec]);
        self.edit_connections(ObjectRef::Thing(thing), "Add fire spawner", wires, None);
        self.set_selection(selected);
        self.commit();
        Ok(format!(
            "Added fire spawner '{name}': {COUNT} fires within {} u when this explodes",
            RADIUS as i64
        ))
    }

    /// Remove that spawner and the connections to it.
    pub fn clear_flames(&mut self, thing: Handle) -> bool {
        let Some(spawner) = self.fire_spawner(thing) else {
            return false;
        };
        let Some(row) = self.world.things.row(spawner) else {
            return false;
        };
        let p = &self.world.things.props[row];
        let kept = self
            .connections_of(ObjectRef::Thing(thing))
            .into_iter()
            .filter(|v| !leads_to(v, p))
            .collect();
        self.begin("Remove fire spawner");
        self.edit_connections(ObjectRef::Thing(thing), "Remove fire spawner", kept, None);
        self.remove_obj(ObjectRef::Thing(spawner));
        self.commit();
        true
    }

    /// Which fire the spawner scatters ("Fires:").
    pub fn set_flames(&mut self, thing: Handle, texture: &str) -> bool {
        let Some(spawner) = self.fire_spawner(thing) else {
            return false;
        };
        let Some(row) = self.world.things.row(spawner) else {
            return false;
        };
        let mut spawn = match self.world.things.props[row].get("spawn_properties") {
            Some(Value::Object(m)) => m.clone(),
            _ => Map::new(),
        };
        spawn.insert("fire_texture", Value::Str(texture.into()));
        self.set_thing_property(spawner, "spawn_properties", Value::Object(spawn))
    }
}

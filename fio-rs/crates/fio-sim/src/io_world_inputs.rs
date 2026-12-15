//! The I/O host's portal, gravity volume and LogicSpawner inputs
//! (`editor/io_handlers.py` portal_* and spawner_spawn / spawner_set_type,
//! `engine/gravity_volumes.py` `GravityVolumes.handle_input`).
//!
//! Every write goes through the session's write log, so Stop puts the
//! authored values back; a spawned thing is a session thing, taken out of
//! the world again at Stop (`logic_session.add_session_thing`).
//!
//! Gravity volumes have no runtime in Play yet (nothing is pulled by them),
//! so a gravity input acts as the runtime's would once its blend settles:
//! the volume's settings are read from the brush, changed, fired on
//! (OnEnabled / OnDisabled / OnGravityChanged) and written back.

use std::fmt;

use fio_ai::rng::PyRandom;
use fio_entities::{EntityContext, EntityEnv, RandomIds, Registry};
use fio_geometry::gravity::{self, MAX_BLEND_TIME, MAX_STRENGTH};
use fio_geometry::py::{py_float, py_str};
use fio_json::{Map, Value};
use fio_logic::manager::{IoHost, IoManager};
use fio_logic::EntityRef;
use fio_world::{Handle, ObjectRef};

use crate::io_host::Host;
use crate::portals;

/// What a LogicSpawner builds its things with: the entity classes (their
/// defaults, names and ids) and the scatter's random numbers. Made the
/// first time a spawner spawns in a session.
pub struct SpawnFactory {
    registry: Registry,
    cx: EntityContext,
    rng: PyRandom,
}

impl fmt::Debug for SpawnFactory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpawnFactory").finish_non_exhaustive()
    }
}

impl SpawnFactory {
    fn new(root: &std::path::Path) -> Self {
        let mut registry = Registry::core(EntityEnv::from_project_root(root));
        // A plugin's class can be spawned too; one that fails to register
        // is left out, as the editor's registry would report it.
        let _ = fio_entities::plugins::register_shipped_plugins(&mut registry);
        SpawnFactory {
            registry,
            cx: EntityContext::new(Box::new(RandomIds::new())),
            rng: PyRandom::new(0),
        }
    }

    /// `_spawn_class_name` / the ENTITY_TYPES lookup: the class `text`
    /// names, exactly or ignoring case (and, with `squash`, spaces).
    fn class_named(&self, text: &str, squash: bool) -> Option<String> {
        let types = self.registry.entity_types();
        let wanted = if squash { text.trim().to_lowercase().replace(' ', "") } else { text.to_lowercase() };
        if !squash {
            if let Some(t) = types.iter().find(|t| t.as_str() == text) {
                return Some(t.clone());
            }
        }
        types.iter().find(|t| t.to_lowercase() == wanted).cloned()
    }
}

/// Python's `int(value)` for a property: numbers truncate, text must be
/// a whole number; None when it would raise.
fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(*b as i64),
        Value::Int(i) => Some(*i),
        Value::Float(f) if f.is_finite() => Some(f.trunc() as i64),
        Value::Str(s) => s.trim().replace('_', "").parse().ok(),
        _ => None,
    }
}

/// `_finite(param)` of `editor/io_handlers.py`: a finite float or nothing.
fn finite_param(p: &str) -> Option<f64> {
    fio_geometry::py::py_float_str(p).filter(|f| f.is_finite())
}

impl Host<'_> {
    /// Change one record through the write log (begin, edit, flush), as an
    /// input handler's write followed by the executor's touch.
    fn edit_object(&mut self, o: ObjectRef, f: impl FnOnce(&mut Map)) {
        self.writes.begin(self.world, o, false);
        let rec = match o {
            ObjectRef::Brush(h) => self.world.brush_record_mut(h),
            ObjectRef::Thing(h) => self.world.thing_props_mut(h),
        };
        if let Some(r) = rec {
            f(r);
        }
        if matches!(o, ObjectRef::Thing(_)) {
            self.state.things_touched = true;
        }
        self.writes.flush_one(self.world, o);
    }

    fn name_of(&self, rec: &Map) -> String {
        rec.get("name").map(py_str).unwrap_or_else(|| "unnamed".into())
    }

    /// `set_group_active(portal, things, active)` through the write log:
    /// the portal itself always, each linked portal whose state differs.
    fn set_portal_group_active(&mut self, row: usize, active: bool) {
        let group = portals::portal_group(self.world, row);
        let mut rows = vec![row];
        rows.extend(group.into_iter().filter(|&r| r != row && portals::is_active(&self.world.things.props[r]) != active));
        for r in rows {
            let h = self.world.things.handle(r);
            self.edit_object(ObjectRef::Thing(h), |p| {
                p.insert("active", Value::Bool(active));
            });
        }
    }

    /// A portal's inputs (`portal_enable` ... `portal_set_height`).
    pub(crate) fn portal_input(&mut self, io: &mut IoManager, target: EntityRef, input: &str, param: &str) {
        let Some(h) = self.index.thing_handle(target) else { return };
        let Some(row) = self.world.things.row(h) else { return };
        let o = ObjectRef::Thing(h);
        let name = self.name_of(&self.world.things.props[row]);
        match input {
            "enable" | "disable" | "toggle" => {
                let active = match input {
                    "enable" => true,
                    "disable" => false,
                    _ => !portals::is_active(&self.world.things.props[row]),
                };
                self.set_portal_group_active(row, active);
                let (output, line) = match input {
                    "enable" => ("OnEnabled", format!("Portal '{name}' enabled")),
                    "disable" => ("OnDisabled", format!("Portal '{name}' disabled")),
                    _ => (
                        "OnToggled",
                        format!("Portal '{name}' toggled → {}", if active { "enabled" } else { "disabled" }),
                    ),
                };
                IoHost::log(self, "IO", &line);
                io.fire_output(self, target, output, None, None);
            }
            "setcolor" => {
                let parts: Vec<&str> = param.split_whitespace().collect();
                if parts.len() < 3 {
                    return;
                }
                let rgb: Option<Vec<i64>> = parts[..3].iter().map(|p| p.replace('_', "").parse::<i64>().ok()).collect();
                match rgb {
                    Some(c) => {
                        let c: Vec<i64> = c.into_iter().map(|v| v.clamp(0, 255)).collect();
                        self.edit_object(o, |p| {
                            p.insert("color", Value::Array(c.iter().map(|&v| Value::Int(v)).collect()));
                        });
                        IoHost::log(self, "IO", &format!("Portal '{name}' color set to ({}, {}, {})", c[0], c[1], c[2]));
                    }
                    None => IoHost::log(
                        self,
                        "Error",
                        &format!("SetColor: bad parameter '{param}' — expected 'R G B'"),
                    ),
                }
            }
            "settarget" => {
                if param.is_empty() {
                    return;
                }
                let to = param.trim().to_string();
                self.edit_object(o, |p| {
                    p.insert("portal_target", Value::Str(to.as_str().into()));
                });
                let active = portals::is_active(&self.world.things.props[row]);
                self.set_portal_group_active(row, active);
                self.state.portal_relink = true;
                IoHost::log(self, "IO", &format!("Portal '{name}' target set to '{to}'"));
            }
            "showrim" | "hiderim" => {
                let show = input == "showrim";
                self.edit_object(o, |p| {
                    p.insert("show_rim", Value::Bool(show));
                });
            }
            "setwidth" | "setheight" => {
                if let Some(v) = finite_param(param) {
                    let key = if input == "setwidth" { "width" } else { "height" };
                    self.edit_object(o, |p| {
                        p.insert(key, Value::Float(v.max(16.0)));
                    });
                }
            }
            _ => self.state.unported_inputs += 1,
        }
    }

    /// `GravityVolumes.handle_input(brush, name, param)`.
    pub(crate) fn gravity_input(&mut self, io: &mut IoManager, target: EntityRef, input: &str, param: &str) {
        let Some(h) = self.index.brush_handle(target) else { return };
        let Some(rec) = self.world.brushes.record(h) else { return };
        let key = input.trim().to_lowercase();
        let o = ObjectRef::Brush(h);
        if !rec.get("is_gravity_volume").is_some_and(Value::truthy) {
            // `_edit_brush`: not a volume, the setting is kept on the brush.
            let rec = rec.clone();
            let write: Option<(&str, Value)> = match key.as_str() {
                "enable" => Some(("gravity_enabled", Value::Bool(true))),
                "disable" => Some(("gravity_enabled", Value::Bool(false))),
                "toggle" => Some(("gravity_enabled", Value::Bool(!gravity::flag(rec.get("gravity_enabled"), true)))),
                "setgravity" => gravity::parse_direction(Some(&Value::Str(param.into())))
                    .map(|d| ("gravity_direction", Value::Str(gravity::direction_name(d).into()))),
                "flipgravity" => {
                    let d = gravity::parse_direction(Some(rec.get("gravity_direction").unwrap_or(&Value::Str("down".into()))))
                        .unwrap_or([0.0, -1.0, 0.0]);
                    Some(("gravity_direction", Value::Str(gravity::direction_name([-d[0], -d[1], -d[2]]).into())))
                }
                "setstrength" => Some((
                    "gravity_strength",
                    Value::Float(gravity::finite(Some(&Value::Str(param.into())), 1.0, 0.0, MAX_STRENGTH)),
                )),
                "setblendtime" => Some((
                    "gravity_blend_time",
                    Value::Float(gravity::finite(Some(&Value::Str(param.into())), 0.5, 0.0, MAX_BLEND_TIME)),
                )),
                _ => {
                    self.state.unported_inputs += 1;
                    None
                }
            };
            if let Some((k, v)) = write {
                self.edit_object(o, |p| {
                    p.insert(k, v);
                });
            }
            return;
        }
        // The volume as `Volume.__init__` reads it, settled.
        let mut enabled = gravity::flag(rec.get("gravity_enabled"), true);
        let mut down = gravity::parse_direction(Some(rec.get("gravity_direction").unwrap_or(&Value::Str("down".into()))))
            .unwrap_or([0.0, -1.0, 0.0]);
        let mut strength = gravity::finite(rec.get("gravity_strength"), 1.0, 0.0, MAX_STRENGTH);
        let mut blend = gravity::finite(rec.get("gravity_blend_time"), 0.5, 0.0, MAX_BLEND_TIME);
        let mut fire: Option<(&str, Option<&'static str>)> = None;
        let key = if key == "toggle" { if enabled { "disable".into() } else { "enable".into() } } else { key };
        match key.as_str() {
            "enable" => {
                if !enabled {
                    enabled = true;
                    fire = Some(("OnEnabled", None));
                }
            }
            "disable" => {
                if enabled {
                    enabled = false;
                    fire = Some(("OnDisabled", None));
                }
            }
            "setgravity" => {
                let Some(d) = gravity::parse_direction(Some(&Value::Str(param.into()))) else { return };
                if d != down {
                    down = d;
                    fire = Some(("OnGravityChanged", Some(gravity::direction_name(d))));
                }
            }
            "flipgravity" => {
                down = [-down[0], -down[1], -down[2]];
                fire = Some(("OnGravityChanged", Some(gravity::direction_name(down))));
            }
            "setstrength" => {
                let s = if param.trim().is_empty() { Value::Float(1.0) } else { Value::Str(param.into()) };
                let s = gravity::finite(Some(&s), strength, 0.0, MAX_STRENGTH);
                if s != strength {
                    strength = s;
                    fire = Some(("OnGravityChanged", Some(gravity::direction_name(down))));
                }
            }
            "setblendtime" => blend = gravity::finite(Some(&Value::Str(param.into())), blend, 0.0, MAX_BLEND_TIME),
            _ => {
                self.state.unported_inputs += 1;
                return;
            }
        }
        // `Volume.write_back()`.
        self.edit_object(o, |p| {
            p.insert("gravity_enabled", Value::Bool(enabled));
            p.insert("gravity_direction", Value::Str(gravity::direction_name(down).into()));
            p.insert("gravity_strength", Value::Float(strength));
            p.insert("gravity_blend_time", Value::Float(blend));
        });
        if let Some((output, value)) = fire {
            io.fire_output(self, target, output, value, None);
        }
    }

    /// A LogicSpawner's host inputs: `spawn` and `setspawntype`.
    pub(crate) fn spawner_input(&mut self, io: &mut IoManager, target: EntityRef, input: &str, param: &str) {
        let Some(h) = self.index.thing_handle(target) else { return };
        let Some(row) = self.world.things.row(h) else { return };
        let props = self.world.things.props[row].clone();
        let name = self.name_of(&props);
        match input {
            "setspawntype" => match self.factory().class_named(param, true) {
                Some(class) => self.edit_object(ObjectRef::Thing(h), |p| {
                    p.insert("spawn_type", Value::Str(class.as_str().into()));
                }),
                None => IoHost::log(
                    self,
                    "IO",
                    &format!("LogicSpawner '{name}': SetSpawnType '{param}' is not an entity class: ignored"),
                ),
            },
            "spawn" => self.spawner_spawn(io, target, h, row, &props, &name),
            _ => self.state.unported_inputs += 1,
        }
    }

    fn factory(&mut self) -> &mut SpawnFactory {
        let root = self.root;
        self.state.spawn_factory.get_or_insert_with(|| Box::new(SpawnFactory::new(root)))
    }

    /// `spawner_spawn`: spawn_count things (scattered within spawn_radius)
    /// at the target PathNode or the spawner, up to max_spawn.
    fn spawner_spawn(&mut self, io: &mut IoManager, target: EntityRef, h: Handle, row: usize, props: &Map, name: &str) {
        if props.get("disabled").is_some_and(Value::truthy) {
            return;
        }
        let node_name = props.get("target_node").map(py_str).unwrap_or_default();
        let node = if node_name.is_empty() {
            IoHost::log(self, "IO", &format!("LogicSpawner '{name}': no target_node set. Using spawner position."));
            None
        } else {
            let n = self.index.find_path_node(self.world, &node_name);
            if n.is_none() {
                let line = format!(
                    "LogicSpawner '{name}': target_node '{node_name}' not found. Falling back to spawner position."
                );
                IoHost::log(self, "IO", &line);
            }
            n
        };
        let spawn_pos = match node.and_then(|n| self.world.things.row(n)) {
            Some(r) => self.world.things.pos[r],
            None => self.world.things.pos[row],
        };
        let max_spawn = props.get("max_spawn").map_or(Some(0), py_int).unwrap_or(0);
        let mut spawn_count = props.get("_spawn_count").and_then(py_int).unwrap_or(0);
        if max_spawn > 0 && spawn_count >= max_spawn {
            io.fire_output(self, target, "OnMaxReached", None, None);
            IoHost::log(self, "IO", &format!("LogicSpawner '{name}': max_spawn reached ({max_spawn})"));
            return;
        }
        let spawn_type = props.get("spawn_type").map(py_str).unwrap_or_else(|| "Monster".into());
        let Some(class) = self.factory().class_named(&spawn_type, false) else {
            IoHost::log(self, "Error", &format!("LogicSpawner: unknown spawn_type '{spawn_type}'"));
            return;
        };
        let mut extra = props.get("spawn_properties").and_then(Value::as_object).cloned().unwrap_or_default();
        if spawn_type == "Monster" && extra.get("random").is_some_and(Value::truthy) {
            let rng = &mut self.factory().rng;
            let kinds = ["human", "flying"];
            let kind = kinds[(rng.random() * kinds.len() as f64) as usize];
            let mut variants = vec!["<None>"];
            variants.extend(fio_entities::core_types::MONSTER_VARIANTS);
            let variant = variants[(rng.random() * variants.len() as f64) as usize];
            extra.insert("monster_type", Value::Str(kind.into()));
            extra.insert("variant", Value::Str(variant.into()));
        }
        let mut per_spawn = props.get("spawn_count").map_or(Some(1), py_int).unwrap_or(1).max(1);
        let scatter = props.get("spawn_radius").map_or(Some(0.0), py_float).unwrap_or(0.0).max(0.0);
        if max_spawn > 0 {
            per_spawn = per_spawn.min(max_spawn - spawn_count);
        }
        for k in 0..per_spawn {
            let built = {
                let f = self.factory();
                let mut pos = spawn_pos;
                if scatter > 0.0 {
                    // Evenly round the circle, each at a random distance,
                    // so a batch spreads out rather than piling up.
                    let angle = (k as f64 + f.rng.random() * 0.8) / per_spawn as f64 * std::f64::consts::TAU;
                    let reach = scatter * (0.15 + 0.85 * f.rng.random()).sqrt();
                    pos.x += angle.cos() * reach;
                    pos.z += angle.sin() * reach;
                }
                let at = Value::Array(vec![Value::Float(pos.x), Value::Float(pos.y), Value::Float(pos.z)]);
                f.registry.construct(&class, Some(&at), Some(extra.clone()), &mut f.cx).map(|t| (t.to_dict(), pos))
            };
            let (rec, pos) = match built {
                Ok((Value::Object(rec), pos)) => (rec, pos),
                Ok(_) => return,
                Err(e) => {
                    IoHost::log(self, "Error", &format!("LogicSpawner '{name}': {class}: {e}"));
                    return;
                }
            };
            // A session thing: Stop takes it out of the world again.
            let added = self.world.add_thing_record(&rec);
            self.state.session_things.push(added);
            self.state.things_touched = true;
            // Indexed before the outputs run: one may look it up by name.
            self.index.rebuild(self.world);
            spawn_count += 1;
            self.edit_object(ObjectRef::Thing(h), |p| {
                p.insert("_spawn_count", Value::Int(spawn_count));
            });
            io.fire_output(self, target, "OnSpawn", None, None);
            let line = format!("LogicSpawner '{name}' spawned '{spawn_type}' at [{}, {}, {}]", pos.x, pos.y, pos.z);
            IoHost::log(self, "IO", &line);
        }
    }
}

#[cfg(test)]
mod tests {
    //! The portal, gravity and spawner inputs through a Play session:
    //! what they write, what they fire, and that Stop undoes it all.
    use crate::input::TickInput;
    use crate::movers::CLOSED;
    use crate::session::PlaySession;
    use fio_json::Value;
    use fio_world::World;

    const FLOOR: &str = r#"{"name":"floor","pos":[0,-8,0],"size":[2048,16,2048]}"#;
    const START: &str = r#"{"type":"playerstart","pos":[0,2,-40],"properties":{"name":"PlayerStart","primary":true,"angle":0}}"#;
    const GATE: &str = r#"{"name":"gate","pos":[600,88,0],"size":[128,176,8],"is_door":true}"#;

    fn world(brushes: &[&str], things: &[&str]) -> World {
        let mut b = vec![FLOOR, GATE];
        b.extend_from_slice(brushes);
        let mut t = vec![START];
        t.extend_from_slice(things);
        let text = format!(r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#, b.join(","), t.join(","));
        World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
    }

    fn opens_gate(output: &str) -> String {
        format!(
            r#""io_connections":[{{"output":"{output}","target":"gate","input":"Open","parameter":"","delay":0.0,"fire_once":false}}]"#
        )
    }

    fn step(s: &mut PlaySession, w: &mut World) {
        s.step(w, &TickInput::default());
    }

    fn gate_moved(s: &PlaySession) -> bool {
        s.gameplay.state.movers.doors[0].code != CLOSED
    }

    fn brush<'w>(w: &'w World, name: &str) -> &'w fio_json::Map {
        w.brushes.records.iter().find(|r| r.get("name").and_then(Value::as_str) == Some(name)).unwrap()
    }

    fn thing<'w>(w: &'w World, name: &str) -> &'w fio_json::Map {
        (0..w.things.len()).map(|r| &w.things.props[r]).find(|p| p.get("name").and_then(Value::as_str) == Some(name)).unwrap()
    }

    #[test]
    fn a_gravity_volume_turns_fires_and_clamps_and_stop_restores_it() {
        let zone = format!(
            r#"{{"name":"zone","pos":[0,64,300],"size":[128,128,128],"is_gravity_volume":true,"gravity_direction":"down",{}}}"#,
            opens_gate("OnGravityChanged")
        );
        let mut w = world(&[&zone], &[]);
        let authored = w.to_level();
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w);
        // The same way again changes nothing and fires nothing.
        s.fire_input(&mut w, "zone", "SetGravity", "floor");
        step(&mut s, &mut w);
        assert!(!gate_moved(&s), "no change, no OnGravityChanged");
        s.fire_input(&mut w, "zone", "SetGravity", "ceiling");
        step(&mut s, &mut w);
        assert_eq!(brush(&w, "zone").get("gravity_direction"), Some(&Value::Str("up".into())));
        assert!(gate_moved(&s), "OnGravityChanged fired");
        s.fire_input(&mut w, "zone", "FlipGravity", "");
        s.fire_input(&mut w, "zone", "SetStrength", "99");
        s.fire_input(&mut w, "zone", "SetBlendTime", "nan");
        s.fire_input(&mut w, "zone", "Toggle", "");
        let z = brush(&w, "zone");
        assert_eq!(z.get("gravity_direction"), Some(&Value::Str("down".into())));
        assert_eq!(z.get("gravity_strength"), Some(&Value::Float(8.0)));
        assert_eq!(z.get("gravity_blend_time"), Some(&Value::Float(0.5)));
        assert_eq!(z.get("gravity_enabled"), Some(&Value::Bool(false)));
        s.stop(&mut w);
        assert_eq!(w.to_level(), authored);
    }

    #[test]
    fn a_portal_input_drives_its_linked_group_and_stop_restores_it() {
        let a = r#"{"type":"portal","pos":[0,64,200],"properties":{"type":"portal","name":"A","portal_target":"B","active":true}}"#;
        let b = r#"{"type":"portal","pos":[0,64,-200],"properties":{"type":"portal","name":"B","active":true}}"#;
        let mut w = world(&[], &[a, b]);
        let authored = w.to_level();
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w);
        s.fire_input(&mut w, "A", "Disable", "");
        assert_eq!(thing(&w, "A").get("active"), Some(&Value::Bool(false)));
        assert_eq!(thing(&w, "B").get("active"), Some(&Value::Bool(false)), "the linked portal follows");
        s.fire_input(&mut w, "B", "Toggle", "");
        assert_eq!(thing(&w, "A").get("active"), Some(&Value::Bool(true)));
        s.fire_input(&mut w, "A", "SetColor", "300 -4 7");
        s.fire_input(&mut w, "A", "SetWidth", "4");
        s.fire_input(&mut w, "A", "SetHeight", "inf");
        s.fire_input(&mut w, "A", "HideRim", "");
        let p = thing(&w, "A");
        assert_eq!(p.get("color"), Some(&Value::Array(vec![Value::Int(255), Value::Int(0), Value::Int(7)])));
        assert_eq!(p.get("width"), Some(&Value::Float(16.0)));
        assert_eq!(p.get("height"), None, "a non-finite height is ignored");
        assert_eq!(p.get("show_rim"), Some(&Value::Bool(false)));
        s.fire_input(&mut w, "B", "SetTarget", " A ");
        assert_eq!(thing(&w, "B").get("portal_target"), Some(&Value::Str("A".into())));
        step(&mut s, &mut w);
        s.stop(&mut w);
        assert_eq!(w.to_level(), authored);
    }

    #[test]
    fn a_spawner_spawns_scattered_session_things_up_to_its_max() {
        let spawner = format!(
            r#"{{"type":"logic_spawner","pos":[100,0,100],"properties":{{"type":"logic_spawner","name":"Sp","spawn_type":"prop","spawn_count":2,"max_spawn":3,"spawn_radius":32.0}},{}}}"#,
            opens_gate("OnMaxReached")
        );
        let mut w = world(&[], &[&spawner]);
        let authored = w.to_level();
        let before = w.things.len();
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w);
        s.fire_input(&mut w, "Sp", "Spawn", "");
        assert_eq!(w.things.len(), before + 2, "spawn_count things a spawn");
        for r in before..w.things.len() {
            assert_eq!(&*w.things.kind[r], "prop", "the class is found whatever its case");
            let p = w.things.pos[r];
            let reach = ((p.x - 100.0).powi(2) + (p.z - 100.0).powi(2)).sqrt();
            assert!(reach <= 32.0 + 1e-9 && reach > 0.0, "scattered within spawn_radius: {reach}");
            assert_eq!(p.y, 0.0, "at the spawner's height");
        }
        s.fire_input(&mut w, "Sp", "Spawn", "");
        assert_eq!(w.things.len(), before + 3, "capped at max_spawn");
        assert_eq!(thing(&w, "Sp").get("_spawn_count"), Some(&Value::Int(3)));
        assert!(!gate_moved(&s));
        s.fire_input(&mut w, "Sp", "Spawn", "");
        step(&mut s, &mut w);
        assert_eq!(w.things.len(), before + 3);
        assert!(gate_moved(&s), "OnMaxReached fired");
        s.fire_input(&mut w, "Sp", "SetSpawnType", "Path Node");
        assert_eq!(thing(&w, "Sp").get("spawn_type"), Some(&Value::Str("PathNode".into())));
        s.fire_input(&mut w, "Sp", "SetSpawnType", "Nonsense");
        assert_eq!(thing(&w, "Sp").get("spawn_type"), Some(&Value::Str("PathNode".into())));
        s.stop(&mut w);
        assert_eq!(w.to_level(), authored, "Stop removes the spawned things and the count");
    }
}

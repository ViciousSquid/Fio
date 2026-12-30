//! The I/O host's portal, gravity volume, LogicSpawner, Effect, Prop, Shake
//! and decal inputs (`editor/io_handlers.py` portal_*, spawner_spawn /
//! spawner_set_type, effect_*, prop_*, shake_*, decal_*;
//! `engine/gravity_volumes.py` `GravityVolumes.handle_input`).
//!
//! Every write goes through the session's write log, so Stop puts the
//! authored values back; a spawned thing is a session thing, taken out of
//! the world again at Stop (`logic_session.add_session_thing`).
//!
//! A gravity input goes to the session's live volumes
//! (`fio_physics::gravity_volumes`): they blend, answer what to fire, and
//! their state is written back onto the brush through the write log.

use fio_math::{det, DVec3};
use std::fmt;

use fio_ai::rng::PyRandom;
use fio_entities::{EntityContext, EntityEnv, RandomIds, Registry};
use fio_geometry::py::{py_float, py_str};
use fio_json::{Map, Value};
use fio_logic::manager::{IoHost, IoManager};
use fio_logic::EntityRef;
use fio_physics::gravity_volumes::InputOutcome;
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

/// UUIDs for a match on several machines: each the next that follows from the
/// match's own key, which is another for every match. So all machines make the
/// same ones, and no two things anywhere have one between them. `maker`: who
/// makes them, another for each that counts for itself.
struct MatchIds {
    key: [u8; 16],
    maker: &'static str,
    made: u64,
}

/// Where the ids of a match that begins with `key` come from, for `maker`.
pub(crate) fn match_ids(
    key: [u8; 16],
    maker: &'static str,
) -> Box<dyn fio_entities::naming::IdGen> {
    Box::new(MatchIds {
        key,
        maker,
        made: 0,
    })
}

impl fio_entities::naming::IdGen for MatchIds {
    fn new_id(&mut self) -> String {
        self.made += 1;
        let mut sum = fio_format::sha256::Sha256::new();
        sum.update(&self.key);
        sum.update(&self.made.to_le_bytes());
        sum.update(self.maker.as_bytes());
        let mut b = [0; 16];
        b.copy_from_slice(&sum.digest()[..16]);
        fio_format::ids::format_uuid4(b)
    }
}

impl fmt::Debug for SpawnFactory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpawnFactory").finish_non_exhaustive()
    }
}

impl SpawnFactory {
    pub(crate) fn new(root: &std::path::Path) -> Self {
        let registry = Registry::core(EntityEnv::from_project_root(root));
        SpawnFactory {
            registry,
            cx: EntityContext::new(Box::new(RandomIds::new())),
            rng: PyRandom::new(0),
        }
    }

    /// From now on ids are the match's (`crate::together`), and the numbers
    /// begin anew.
    pub(crate) fn ids_from(&mut self, key: [u8; 16]) {
        self.cx.ids = match_ids(key, "spawner");
        self.rng = PyRandom::new(0);
    }

    /// The map record of a new thing of the class `type_name` names
    /// (`Ok(None)`: none does), as its constructor leaves it.
    pub(crate) fn build(
        &mut self,
        type_name: &str,
        pos: [f64; 3],
        props: Map,
    ) -> Result<Option<Map>, String> {
        let Some(class) = self.class_named(type_name, false) else {
            return Ok(None);
        };
        let at = Value::Array(pos.iter().map(|v| Value::Float(*v)).collect());
        let thing = self
            .registry
            .construct(&class, Some(&at), Some(props), &mut self.cx)
            .map_err(|e| e.to_string())?;
        match thing.to_dict() {
            Value::Object(rec) => Ok(Some(rec)),
            _ => Err(format!("{class} has no map record")),
        }
    }

    /// A new thing's `id`.
    pub(crate) fn new_id(&mut self) -> String {
        self.cx.ids.new_id()
    }

    /// `_spawn_class_name` / the ENTITY_TYPES lookup: the class `text`
    /// names, exactly or ignoring case (and, with `squash`, spaces).
    fn class_named(&self, text: &str, squash: bool) -> Option<String> {
        let types = self.registry.entity_types();
        let wanted = if squash {
            text.trim().to_lowercase().replace(' ', "")
        } else {
            text.to_lowercase()
        };
        if !squash {
            if let Some(t) = types.iter().find(|t| t.as_str() == text) {
                return Some(t.clone());
            }
        }
        // What the editor calls a LevelChanger; it was once saved as one.
        let wanted = if wanted == "worldchanger" {
            "levelchanger"
        } else {
            &wanted
        };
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
        rec.get("name")
            .map(py_str)
            .unwrap_or_else(|| "unnamed".into())
    }

    /// `set_group_active(portal, things, active)` through the write log:
    /// the portal itself always, each linked portal whose state differs.
    fn set_portal_group_active(&mut self, row: usize, active: bool) {
        let group = portals::portal_group(self.world, row);
        let mut rows = vec![row];
        rows.extend(
            group
                .into_iter()
                .filter(|&r| r != row && portals::is_active(&self.world.things.props[r]) != active),
        );
        for r in rows {
            let h = self.world.things.handle(r);
            self.edit_object(ObjectRef::Thing(h), |p| {
                p.insert("active", Value::Bool(active));
            });
        }
    }

    /// A portal's inputs (`portal_enable` ... `portal_set_height`).
    pub(crate) fn portal_input(
        &mut self,
        io: &mut IoManager,
        target: EntityRef,
        input: &str,
        param: &str,
    ) {
        let Some(h) = self.index.thing_handle(target) else {
            return;
        };
        let Some(row) = self.world.things.row(h) else {
            return;
        };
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
                        format!(
                            "Portal '{name}' toggled → {}",
                            if active { "enabled" } else { "disabled" }
                        ),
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
                let rgb: Option<Vec<i64>> = parts[..3]
                    .iter()
                    .map(|p| p.replace('_', "").parse::<i64>().ok())
                    .collect();
                match rgb {
                    Some(c) => {
                        let c: Vec<i64> = c.into_iter().map(|v| v.clamp(0, 255)).collect();
                        self.edit_object(o, |p| {
                            p.insert(
                                "color",
                                Value::Array(c.iter().map(|&v| Value::Int(v)).collect()),
                            );
                        });
                        IoHost::log(
                            self,
                            "IO",
                            &format!(
                                "Portal '{name}' color set to ({}, {}, {})",
                                c[0], c[1], c[2]
                            ),
                        );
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
            "rimlighton" | "rimlightoff" | "lightthroughon" | "lightthroughoff"
            | "dooroflighton" | "dooroflightoff" => {
                let key = match &input[..3] {
                    "rim" => "rim_light",
                    "lig" => "light_through",
                    _ => "glare",
                };
                self.edit_object(o, |p| {
                    p.insert(key, Value::Bool(input.ends_with("on")));
                });
            }
            "setwidth" | "setheight" => {
                if let Some(v) = finite_param(param) {
                    let key = if input == "setwidth" {
                        "width"
                    } else {
                        "height"
                    };
                    self.edit_object(o, |p| {
                        p.insert(key, Value::Float(v.max(16.0)));
                    });
                }
            }
            _ => self.state.unported_inputs += 1,
        }
    }

    /// The gravity input handler (`editor/io_handlers.py` `_gravity_input`):
    /// the live volume takes it (`GravityVolumes.handle_input`: it blends,
    /// fires and keeps the setting on the brush); a brush with no live
    /// volume keeps the setting alone (`_edit_brush`).
    pub(crate) fn gravity_input(
        &mut self,
        io: &mut IoManager,
        target: EntityRef,
        input: &str,
        param: &str,
    ) {
        let Some(h) = self.index.brush_handle(target) else {
            return;
        };
        let rec = self.world.brushes.record(h);
        match self.state.gravity.handle_input(h, input, param, rec) {
            InputOutcome::EditBrush(Some((k, v))) => self.edit_object(ObjectRef::Brush(h), |p| {
                p.insert(k, v);
            }),
            InputOutcome::EditBrush(None) | InputOutcome::Unknown => {
                self.state.unported_inputs += 1
            }
            InputOutcome::Ignored => {}
            InputOutcome::Taken { fire } => {
                // Python fires inside the input, then `write_back()`.
                if let Some((output, value)) = fire {
                    io.fire_output(self, target, output, value, None);
                }
                if let Some(keys) = self.state.gravity.write_back(h) {
                    self.edit_object(ObjectRef::Brush(h), |p| {
                        for (k, v) in keys {
                            p.insert(k, v);
                        }
                    });
                }
            }
        }
    }

    /// A section's inputs: it is switched at once, and says so when that was
    /// a change. (What that brings back or parks reaches the grid and the
    /// bodies when the phase is over: `PlaySession::run_requests`.)
    pub(crate) fn section_input(&mut self, io: &mut IoManager, target: EntityRef, input: &str) {
        let Some(h) = self.index.brush_handle(target) else {
            return;
        };
        let was = self.state.sections.as_ref().and_then(|s| s.is_on(h));
        let on = match input {
            "turnon" => true,
            "turnoff" => false,
            "toggle" => was == Some(false),
            _ => {
                self.state.unported_inputs += 1;
                return;
            }
        };
        self.set_section(io, h, on);
    }

    /// Switch the section `h`, and fire what that sets off.
    pub(crate) fn set_section(&mut self, io: &mut IoManager, h: Handle, on: bool) {
        let sections = self.state.sections.as_mut();
        if !sections.is_some_and(|s| s.set(self.world, h, on)) {
            return;
        }
        let output = match on {
            true => "OnTurnedOn",
            false => "OnTurnedOff",
        };
        let e = self.brush_ref(h);
        io.fire_output(self, e, output, None, None);
    }

    /// The primary player went out of `left` and into `entered` this tick
    /// (`player_gravity`'s OnPlayerLeave, then OnPlayerEnter).
    pub(crate) fn gravity_player_outputs(
        &mut self,
        io: &mut IoManager,
        left: Option<Handle>,
        entered: Option<Handle>,
    ) {
        for (h, output) in [(left, "OnPlayerLeave"), (entered, "OnPlayerEnter")] {
            if let Some(h) = h {
                let e = self.brush_ref(h);
                io.fire_output(self, e, output, None, None);
            }
        }
    }

    /// A LogicSpawner's host inputs: `spawn` and `setspawntype`.
    pub(crate) fn spawner_input(
        &mut self,
        io: &mut IoManager,
        target: EntityRef,
        input: &str,
        param: &str,
    ) {
        let Some(h) = self.index.thing_handle(target) else {
            return;
        };
        let Some(row) = self.world.things.row(h) else {
            return;
        };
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

    /// An Effect's inputs (`effect_set_type` ... `effect_set_emitter`): the
    /// setting is written on the Effect and `OnChanged` fires with it.
    ///
    /// Deviation: `SetCustomGif` with nothing to set is ignored; Python means
    /// to (`if not path`), but `normpath('')` is `'.'`, which it stores.
    pub(crate) fn effect_input(
        &mut self,
        io: &mut IoManager,
        target: EntityRef,
        input: &str,
        param: &str,
    ) {
        let Some(h) = self.index.thing_handle(target) else {
            return;
        };
        let Some(row) = self.world.things.row(h) else {
            return;
        };
        let word = param.trim().to_uppercase();
        let had = |key: &str| {
            let held = self.world.things.props[row].get(key);
            held.and_then(Value::as_str) == Some(word.as_str())
        };
        let text = |s: &str| Value::Str(s.to_string());
        let mut to: Vec<(&str, Value)> = Vec::new();
        let changed = match input {
            "settype" => {
                const TYPES: [&str; 5] = ["FIRE", "ORB", "EXPLOSION", "CUSTOM", "PARTICLES"];
                if !TYPES.contains(&word.as_str()) || had("effect_type") {
                    return;
                }
                to.push(("effect_type", text(&word)));
                to.push(("preview", Value::Bool(false)));
                if word == "ORB" {
                    to.push(("width", Value::Float(32.0)));
                    to.push(("height", Value::Float(32.0)));
                } else if word == "PARTICLES" {
                    let emitter = self.world.things.props[row].get("emitter");
                    if emitter.is_none() || emitter.and_then(Value::as_str) == Some("NONE") {
                        // PARTICLES is the emitter alone: something to emit.
                        to.push(("emitter", text("SMOKE")));
                    }
                }
                word
            }
            "setfiretexture" | "setorbtexture" => {
                use crate::effect_render::{FIRE_TEXTURES, ORB_TEXTURES};
                let (key, textures) = if input == "setfiretexture" {
                    ("fire_texture", FIRE_TEXTURES)
                } else {
                    ("orb_texture", ORB_TEXTURES)
                };
                let one = ["1", "2", "3", "4", "5"]
                    .iter()
                    .position(|n| *n == word.as_str());
                let Some(i) = one else { return };
                to.push((key, text(textures[i])));
                textures[i].to_string()
            }
            "setcustomgif" => {
                let path = param.trim().replace('\\', "/");
                if path.is_empty() {
                    return;
                }
                let path = fio_format::pycompat::normpath(&path);
                to.push(("custom_gif", text(&path)));
                path
            }
            "setloop" => {
                let on = !matches!(word.as_str(), "0" | "FALSE" | "NO" | "OFF");
                to.push(("custom_loop", Value::Bool(on)));
                on.to_string()
            }
            "setemitter" => {
                const EMITTERS: [&str; 7] =
                    ["NONE", "SMOKE", "STEAM", "SPARKS", "SPLASH", "MIST", "DUST"];
                if !EMITTERS.contains(&word.as_str()) || had("emitter") {
                    return;
                }
                to.push(("emitter", text(&word)));
                word
            }
            _ => {
                self.state.unported_inputs += 1;
                return;
            }
        };
        self.edit_object(ObjectRef::Thing(h), |p| {
            for (key, value) in to {
                p.insert(key, value);
            }
        });
        if input == "settype" {
            self.ask_explosions(io, crate::explosions::Asked::EffectType(h));
        }
        io.fire_output(self, target, "OnChanged", Some(&changed), None);
    }

    /// A Prop's inputs (`prop_enable` ... `prop_set_rotate_speed`; `Explode`
    /// and `Damage` are the explosions').
    ///
    /// Deviations: `Wake` wakes the Prop's body, as the input says (Python
    /// writes a `_physics_awake` nothing reads), and `Drop` is for the Prop
    /// in the hands now (Python keeps it on one that is not held, and drops
    /// that the moment it is next picked up).
    pub(crate) fn prop_input(
        &mut self,
        io: &mut IoManager,
        target: EntityRef,
        input: &str,
        param: &str,
    ) {
        use crate::explosions::Asked;
        let Some(h) = self.index.thing_handle(target) else {
            return;
        };
        match input {
            "enable" | "disable" => {
                fio_logic::manager::set_authored_flag(self, target, "disabled", input == "disable");
            }
            "collect" => self.ask_explosions(io, Asked::CollectProp(h)),
            "respawn" => self.ask_explosions(io, Asked::RespawnProp(h)),
            "setvalue" => {
                if let Some(v) = fio_logic::handlers::int_value_from_text(param) {
                    self.edit_object(ObjectRef::Thing(h), |p| {
                        p.insert("collect_value", v);
                    });
                }
            }
            "reset" => self.ask_explosions(io, Asked::ResetProp(h)),
            "wake" => self.state.bodies_woken.push(h),
            "drop" => self.state.drop_requested.push(h),
            "startrotate" | "stoprotate" | "togglerotate" | "reverserotate" | "setrotatespeed" => {
                crate::model_rotate::input(io, self, h, input, param)
            }
            _ => self.state.unported_inputs += 1,
        }
    }

    /// `shake_shake`, `shake_stop`: a disabled Shake does nothing; the
    /// parameter is the intensity, when it is a number.
    pub(crate) fn shake_input(
        &mut self,
        io: &mut IoManager,
        target: EntityRef,
        input: &str,
        param: &str,
    ) {
        use crate::explosions::Asked;
        match input {
            "stop" => self.ask_explosions(io, Asked::StopShake),
            "shake" => {
                let Some(p) = self.props(target) else { return };
                if p.get("disabled").is_some_and(Value::truthy) || self.parked(target).1 {
                    return;
                }
                // `shake_settings(props)`.
                let number = |key: &str, default: f64, lo: f64, hi: f64| {
                    let v = p.get(key).and_then(py_float).filter(|v| !v.is_nan());
                    v.map_or(default, |v| v.clamp(lo, hi))
                };
                let duration = number("duration", 1.0, 0.05, 10.0);
                let asked = fio_logic::pystr::py_float_parse(param).filter(|v| !v.is_nan());
                let intensity = match asked {
                    Some(v) => v.clamp(0.0, 1.0),
                    None => number("intensity", 0.5, 0.0, 1.0),
                };
                self.ask_explosions(io, Asked::Shake(intensity, duration));
                io.fire_output(self, target, "OnShake", None, None);
            }
            _ => self.state.unported_inputs += 1,
        }
    }

    /// `decal_set_font`, `decal_set_text_colour`, `decal_set_tint` (the words
    /// themselves are fio-logic's).
    pub(crate) fn decal_input(&mut self, target: EntityRef, input: &str, param: &str) {
        use crate::decal_text::{font_name, font_names_cached, text_colour, tint_of};
        let Some(h) = self.index.thing_handle(target) else {
            return;
        };
        let given = Value::Str(param.to_string());
        let (key, value) = match input {
            "setfont" => {
                let names = font_names_cached(self.root);
                ("font", Value::Str(font_name(Some(&given), &names)))
            }
            "settextcolor" => ("text_colour", Value::Str(text_colour(param).to_string())),
            "settint" => {
                let tint = tint_of(Some(&given));
                ("tint", Value::Array(tint.map(Value::Float).to_vec()))
            }
            _ => {
                self.state.unported_inputs += 1;
                return;
            }
        };
        self.edit_object(ObjectRef::Thing(h), |p| {
            p.insert(key, value);
        });
    }

    fn factory(&mut self) -> &mut SpawnFactory {
        let root = self.root;
        self.state
            .spawn_factory
            .get_or_insert_with(|| Box::new(SpawnFactory::new(root)))
    }

    /// Where a spawner's target is: the PathNode of that name, else (Rust
    /// only) any object by name or UUID, `!activator` or the player.
    fn spawn_place(&self, io: &IoManager, target: &str) -> Option<DVec3> {
        if let Some(n) = self.index.find_path_node(self.world, target) {
            return Some(self.world.things.pos[self.world.things.row(n)?]);
        }
        let target = target.trim();
        let who = (target == fio_logic::ACTIVATOR_TOKEN).then(|| io.activator_word(self));
        let word = who.as_deref().unwrap_or(target);
        self.whereabouts(word)
    }

    /// `spawner_spawn`: spawn_count things (scattered within spawn_radius)
    /// at the target PathNode or the spawner, up to max_spawn.
    fn spawner_spawn(
        &mut self,
        io: &mut IoManager,
        target: EntityRef,
        h: Handle,
        row: usize,
        props: &Map,
        name: &str,
    ) {
        if self.world.things.disabled(row) {
            return;
        }
        let node_name = props.get("target_node").map(py_str).unwrap_or_default();
        let node = if node_name.is_empty() {
            IoHost::log(
                self,
                "IO",
                &format!("LogicSpawner '{name}': no target_node set. Using spawner position."),
            );
            None
        } else {
            let n = self.spawn_place(io, &node_name);
            if n.is_none() {
                let line = format!(
                    "LogicSpawner '{name}': target_node '{node_name}' not found. Falling back to spawner position."
                );
                IoHost::log(self, "IO", &line);
            }
            n
        };
        let spawn_pos = node.unwrap_or(self.world.things.pos[row]);
        let max_spawn = props.get("max_spawn").map_or(Some(0), py_int).unwrap_or(0);
        let mut spawn_count = props.get("_spawn_count").and_then(py_int).unwrap_or(0);
        if max_spawn > 0 && spawn_count >= max_spawn {
            io.fire_output(self, target, "OnMaxReached", None, None);
            IoHost::log(
                self,
                "IO",
                &format!("LogicSpawner '{name}': max_spawn reached ({max_spawn})"),
            );
            return;
        }
        let spawn_type = props
            .get("spawn_type")
            .map(py_str)
            .unwrap_or_else(|| "Monster".into());
        let Some(class) = self.factory().class_named(&spawn_type, false) else {
            IoHost::log(
                self,
                "Error",
                &format!("LogicSpawner: unknown spawn_type '{spawn_type}'"),
            );
            return;
        };
        let mut extra = props
            .get("spawn_properties")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        // (Each it makes has a UUID of its own.)
        extra.remove("id");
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
        let mut per_spawn = props
            .get("spawn_count")
            .map_or(Some(1), py_int)
            .unwrap_or(1)
            .max(1);
        let scatter = props
            .get("spawn_radius")
            .map_or(Some(0.0), py_float)
            .unwrap_or(0.0)
            .max(0.0);
        if max_spawn > 0 {
            per_spawn = per_spawn.min(max_spawn - spawn_count);
        }
        for k in 0..per_spawn {
            if !self.state.room_for_another() {
                IoHost::log(
                    self,
                    "Error",
                    &format!(
                        "LogicSpawner '{name}': nothing spawned: {}",
                        crate::io_host::NO_ROOM
                    ),
                );
                return;
            }
            let built = {
                let f = self.factory();
                let mut pos = spawn_pos;
                if scatter > 0.0 {
                    // Evenly round the circle, each at a random distance,
                    // so a batch spreads out rather than piling up.
                    let angle = (k as f64 + f.rng.random() * 0.8) / per_spawn as f64
                        * std::f64::consts::TAU;
                    let reach = scatter * (0.15 + 0.85 * f.rng.random()).sqrt();
                    pos.x += det::cos(angle) * reach;
                    pos.z += det::sin(angle) * reach;
                }
                let at = Value::Array(vec![
                    Value::Float(pos.x),
                    Value::Float(pos.y),
                    Value::Float(pos.z),
                ]);
                f.registry
                    .construct(&class, Some(&at), Some(extra.clone()), &mut f.cx)
                    .map(|t| (t.to_dict(), pos))
            };
            let (rec, pos) = match built {
                Ok((Value::Object(rec), pos)) => (rec, pos),
                Ok(_) => return,
                Err(e) => {
                    IoHost::log(
                        self,
                        "Error",
                        &format!("LogicSpawner '{name}': {class}: {e}"),
                    );
                    return;
                }
            };
            // A session thing: Stop takes it out of the world again.
            let added = self.world.add_thing_record(&rec);
            self.state.session_things.push(added);
            self.state.things_touched = true;
            // Indexed before the outputs run: one may look it up by name.
            self.index.added(self.world, added);
            let heard = crate::sounds::spawned([pos.x, pos.y, pos.z]);
            self.state.sounds.push(heard);
            spawn_count += 1;
            self.edit_object(ObjectRef::Thing(h), |p| {
                p.insert("_spawn_count", Value::Int(spawn_count));
            });
            let id = self
                .world
                .things
                .row(added)
                .map(|r| self.world.things.ids[r].to_string());
            io.fire_output(self, target, "OnSpawn", id.as_deref(), None);
            let line = format!(
                "LogicSpawner '{name}' spawned '{spawn_type}' at [{}, {}, {}]",
                pos.x, pos.y, pos.z
            );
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
    use fio_math::det;
    use fio_world::World;

    const FLOOR: &str = r#"{"name":"floor","pos":[0,-8,0],"size":[2048,16,2048]}"#;
    const START: &str = r#"{"type":"playerstart","pos":[0,2,-40],"properties":{"name":"PlayerStart","primary":true,"angle":0}}"#;
    const GATE: &str = r#"{"name":"gate","pos":[600,88,0],"size":[128,176,8],"is_door":true}"#;

    fn world(brushes: &[&str], things: &[&str]) -> World {
        let mut b = vec![FLOOR, GATE];
        b.extend_from_slice(brushes);
        let mut t = vec![START];
        t.extend_from_slice(things);
        let text = format!(
            r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
            b.join(","),
            t.join(",")
        );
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
        w.brushes
            .records
            .iter()
            .find(|r| r.get("name").and_then(Value::as_str) == Some(name))
            .unwrap()
    }

    fn thing<'w>(w: &'w World, name: &str) -> &'w fio_json::Map {
        (0..w.things.len())
            .map(|r| &w.things.props[r])
            .find(|p| p.get("name").and_then(Value::as_str) == Some(name))
            .unwrap()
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
        assert_eq!(
            brush(&w, "zone").get("gravity_direction"),
            Some(&Value::Str("up".into()))
        );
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

    /// The player start's `OnPlayerSpawn` wired to the zone's `input`.
    fn spawn_wired(input: &str, parameter: &str) -> String {
        format!(
            r#"{{"type":"playerstart","pos":[0,2,-40],"properties":{{"name":"PlayerStart","primary":true,"angle":0}},"io_connections":[{{"output":"OnPlayerSpawn","target":"zone","input":"{input}","parameter":"{parameter}","delay":0.0,"fire_once":false}}]}}"#
        )
    }

    fn world_spawn(brushes: &[&str], start: &str) -> World {
        let mut b = vec![FLOOR, GATE];
        b.extend_from_slice(brushes);
        let text = format!(
            r#"{{"version":5,"brushes":[{}],"things":[{start}]}}"#,
            b.join(",")
        );
        World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
    }

    #[test]
    fn a_spawn_disable_runs_the_live_input_and_fires_on_disabled() {
        // test_gravity_session.py: spawn I/O finds the volumes playing.
        let zone = format!(
            r#"{{"name":"zone","pos":[0,250,0],"size":[1000,500,1000],"is_gravity_volume":true,"gravity_direction":"down","gravity_blend_time":0.0,{}}}"#,
            opens_gate("OnDisabled")
        );
        let mut w = world_spawn(&[&zone], &spawn_wired("Disable", ""));
        let authored = w.to_level();
        let mut s = PlaySession::start(&mut w).unwrap();
        assert!(gate_moved(&s), "OnDisabled fired at spawn");
        assert!(!s.gameplay.state.gravity.volumes[0].enabled);
        step(&mut s, &mut w);
        assert!(
            s.players.body.gravity_frame.is_none(),
            "a disabled volume does not pull"
        );
        // And Stop puts back what the designer authored.
        s.stop(&mut w);
        assert_eq!(w.to_level(), authored);
    }

    #[test]
    fn a_spawn_set_gravity_blends_and_fires_on_gravity_changed() {
        let zone = format!(
            r#"{{"name":"zone","pos":[0,250,0],"size":[1000,500,1000],"is_gravity_volume":true,"gravity_direction":"down","gravity_blend_time":0.5,{}}}"#,
            opens_gate("OnGravityChanged")
        );
        let mut w = world_spawn(&[&zone], &spawn_wired("SetGravity", "up"));
        let mut s = PlaySession::start(&mut w).unwrap();
        assert!(gate_moved(&s), "OnGravityChanged fired at spawn");
        let v = &s.gameplay.state.gravity.volumes[0];
        assert!(v.blending() && v.down == [0.0, -1.0, 0.0]);
        for _ in 0..40 {
            step(&mut s, &mut w);
        }
        let v = &s.gameplay.state.gravity.volumes[0];
        assert!(v.down == [0.0, 1.0, 0.0] && !v.blending());
        // The player, standing in it, now stands on the ceiling.
        assert_eq!(
            s.players.body.gravity_frame.map(|f| f.down),
            Some([0.0, 1.0, 0.0])
        );
        // Its eye hangs below its feet and the view is drawn by its basis.
        let eye = s.eye_now();
        assert!(eye.basis.is_some() && eye.pos[1] < s.players.body.pos.y as f64);
        assert_eq!(s.render_eye().basis.is_some(), true);
    }

    #[test]
    fn the_start_reports_the_players_death_once_and_the_player_freezes() {
        // MonsterAI.update's death check: OnPlayerDeath from the spawn
        // start, once; then `_tick_play_mode` freezes the player's input.
        let start = format!(
            r#"{{"type":"playerstart","pos":[0,2,-40],"properties":{{"name":"PlayerStart","primary":true,"angle":0}},{}}}"#,
            opens_gate("OnPlayerDeath")
        );
        let mut w = world_spawn(&[], &start);
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..4 {
            step(&mut s, &mut w);
        }
        assert!(!gate_moved(&s) && !s.players.vitals.dead);
        s.step_monster_ai(&mut w);
        assert!(!s.players.vitals.dead);
        s.players.vitals.health = 0.0;
        for _ in 0..2 {
            step(&mut s, &mut w);
            s.step_monster_ai(&mut w);
        }
        assert!(s.players.vitals.dead, "noticed after the monster step");
        assert!(gate_moved(&s), "OnPlayerDeath fired");
        let at = s.players.body.pos;
        let walk = TickInput {
            keys: crate::input::Keys::W,
            ..Default::default()
        };
        for _ in 0..10 {
            s.step(&mut w, &walk);
        }
        assert_eq!(s.players.body.pos, at, "a dead player does not move");
    }

    #[test]
    fn a_map_without_volumes_keeps_the_worlds_path() {
        let mut w = world(&[], &[]);
        let mut s = PlaySession::start(&mut w).unwrap();
        let version = s.gameplay.state.gravity.version;
        for _ in 0..30 {
            step(&mut s, &mut w);
        }
        let g = &s.gameplay.state.gravity;
        assert!(g.volumes.is_empty() && !g.active, "nothing to ask");
        assert_eq!(g.version, version, "and nothing re-read per tick");
        assert!(s.players.body.gravity_frame.is_none() && s.players.body.view_up.is_none());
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
        assert_eq!(
            thing(&w, "B").get("active"),
            Some(&Value::Bool(false)),
            "the linked portal follows"
        );
        s.fire_input(&mut w, "B", "Toggle", "");
        assert_eq!(thing(&w, "A").get("active"), Some(&Value::Bool(true)));
        s.fire_input(&mut w, "A", "SetColor", "300 -4 7");
        s.fire_input(&mut w, "A", "SetWidth", "4");
        s.fire_input(&mut w, "A", "SetHeight", "inf");
        s.fire_input(&mut w, "A", "HideRim", "");
        s.fire_input(&mut w, "A", "RimLightOn", "");
        s.fire_input(&mut w, "A", "LightThroughOn", "");
        s.fire_input(&mut w, "A", "LightThroughOff", "");
        s.fire_input(&mut w, "A", "DoorOfLightOn", "");
        let p = thing(&w, "A");
        assert_eq!(
            p.get("color"),
            Some(&Value::Array(vec![
                Value::Int(255),
                Value::Int(0),
                Value::Int(7)
            ]))
        );
        assert_eq!(p.get("width"), Some(&Value::Float(16.0)));
        assert_eq!(p.get("height"), None, "a non-finite height is ignored");
        assert_eq!(p.get("show_rim"), Some(&Value::Bool(false)));
        assert_eq!(p.get("rim_light"), Some(&Value::Bool(true)));
        assert_eq!(p.get("light_through"), Some(&Value::Bool(false)));
        assert_eq!(p.get("glare"), Some(&Value::Bool(true)));
        s.fire_input(&mut w, "B", "SetTarget", " A ");
        assert_eq!(
            thing(&w, "B").get("portal_target"),
            Some(&Value::Str("A".into()))
        );
        step(&mut s, &mut w);
        s.stop(&mut w);
        assert_eq!(w.to_level(), authored);
    }

    /// What Python's handlers say when what they are sent to is not there.
    #[test]
    fn an_input_sent_to_nothing_says_so() {
        let lift = r#"{"name":"lift","pos":[400,40,0],"size":[64,16,64],"is_mover":true}"#;
        let camera = |name: &str, more: &str| {
            format!(
                r#"{{"type":"logic_camera","pos":[0,200,0],"properties":{{"type":"logic_camera","name":"{name}"{more}}}}}"#
            )
        };
        let node = r#"{"type":"pathnode","pos":[0,200,0],"properties":{"type":"pathnode","name":"A","next_node":"A"}}"#;
        let (lost, film, cam) = (
            camera("lost", r#","path_target":"gone""#),
            camera("film", r#","cutscene_file":"cutscenes/no such.json""#),
            camera("cam", r#","path_target":"A","lookat_return_time":2.5"#),
        );
        let mut w = world(&[lift], &[&lost, &film, &cam, node]);
        let mut s = PlaySession::start(&mut w).unwrap();
        let mut says = |to: &str, input: &str, parameter: &str| {
            s.gameplay.state.log = Some(Vec::new());
            s.fire_input(&mut w, to, input, parameter);
            let log = s.gameplay.state.log.take().unwrap();
            log.last()
                .map_or_else(String::new, |(c, m)| format!("{c}: {m}"))
        };
        for (to, input, parameter, line) in [
            (
                "lift",
                "MoveToPathNode",
                "nowhere",
                "IO: Mover 'lift': no PathNode 'nowhere'",
            ),
            (
                "lost",
                "Start",
                "",
                "IO: LogicCamera 'lost': path_target 'gone' not found — aborting start.",
            ),
            (
                "film",
                "Start",
                "",
                "Cutscene: FAILED: 'cutscenes/no such.json' not found or outside cutscenes/",
            ),
            (
                "cam",
                "LookAt",
                "gate",
                "IO: LogicCamera 'cam': LookAt ignored because the camera is not active.",
            ),
        ] {
            assert_eq!(says(to, input, parameter), line);
        }
        says("cam", "Start", "");
        for (parameter, line) in [
            (" ", "LookAt requires a target name or UUID."),
            (
                "nobody",
                "LookAt target 'nobody' not found or has no position.",
            ),
            ("gate", "focusing on 'gate' for 2.5s"),
        ] {
            assert_eq!(
                says("cam", "LookAt", parameter),
                format!("IO: LogicCamera 'cam': {line}")
            );
        }
    }

    /// A map may ask for any number, over and over.
    #[test]
    fn a_play_makes_so_many_things_and_no_more() {
        let spawner = r#"{"type":"logic_spawner","pos":[100,0,100],"properties":{"type":"logic_spawner","name":"Sp","spawn_type":"light","spawn_count":1000000000}}"#;
        let mut w = world(&[], &[spawner]);
        let authored = w.to_level();
        let before = w.things.len();
        let mut s = PlaySession::start(&mut w).unwrap();
        s.gameplay.state.log = Some(Vec::new());
        let t = std::time::Instant::now();
        s.fire_input(&mut w, "Sp", "Spawn", "");
        eprintln!("SPAWNED {:?}", t.elapsed());
        assert_eq!(w.things.len(), before + crate::io_host::MOST_MADE);
        assert!(s.gameplay.state.log.as_ref().unwrap().len() <= 10_001);
        let e = s
            .spawn_thing(&mut w, "Light", [0.0; 3], Default::default())
            .unwrap_err();
        assert_eq!(e, crate::io_host::NO_ROOM);
        let t = std::time::Instant::now();
        step(&mut s, &mut w);
        eprintln!("STEP {:?}", t.elapsed());
        let t = std::time::Instant::now();
        s.stop(&mut w);
        eprintln!("STOP {:?}", t.elapsed());
        assert_eq!(w.to_level(), authored);
    }

    #[test]
    fn a_spawner_saved_with_the_editors_name_for_a_level_changer_makes_one() {
        let s = r#"{"type":"logic_spawner","pos":[0,40,0],"properties":{"type":"logic_spawner","name":"s","spawn_type":"WorldChanger","spawn_count":1}}"#;
        let mut w = world(&[], &[s]);
        let mut p = PlaySession::start(&mut w).unwrap();
        let before = w.things.len();
        p.fire_input(&mut w, "s", "Spawn", "");
        assert_eq!(w.things.len(), before + 1);
        assert_eq!(&*w.things.kind[before], "levelchanger");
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
            assert_eq!(
                &*w.things.kind[r], "prop",
                "the class is found whatever its case"
            );
            let p = w.things.pos[r];
            let reach = (det::powi(p.x - 100.0, 2) + det::powi(p.z - 100.0, 2)).sqrt();
            assert!(
                reach <= 32.0 + 1e-9 && reach > 0.0,
                "scattered within spawn_radius: {reach}"
            );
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
        assert_eq!(
            thing(&w, "Sp").get("spawn_type"),
            Some(&Value::Str("PathNode".into()))
        );
        s.fire_input(&mut w, "Sp", "SetSpawnType", "Nonsense");
        assert_eq!(
            thing(&w, "Sp").get("spawn_type"),
            Some(&Value::Str("PathNode".into()))
        );
        s.stop(&mut w);
        assert_eq!(
            w.to_level(),
            authored,
            "Stop removes the spawned things and the count"
        );
    }
}

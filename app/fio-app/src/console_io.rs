//! The console's entity, I/O and portal commands
//! (`editor/console_commands.py`): `outputs`, `inputs`, `connect`,
//! `disconnect`, `connections`, `spawn`, `delete`/`kill`, `tint` and the
//! `portal_*` commands. Messages are Python's.
//!
//! Every change while editing is one of the editor's commands, so it is
//! undoable. Objects are found by name, then held by their handle (and an
//! I/O link names its target's UUID), so a later rename breaks nothing.

use crate::App;
use fio_app::console::find_object;
use fio_editor::{Command, NewEntity, Outcome};
use fio_json::{py_float_repr, Map, Value};
use fio_logic::pystr::{py_float_parse, py_int_parse, py_str, PyInt};
use fio_world::ObjectRef;

/// `ConsoleCommandHandler._confirm_bulk_delete`'s display names.
const DELETE_DISPLAY_NAMES: [(&str, &str); 6] = [
    ("trigger", "Trigger"),
    ("mover", "Mover"),
    ("door", "Door"),
    ("pathnode", "PathNode"),
    ("logiccamera", "LogicCamera"),
    ("logiccommand", "LogicCommand"),
];

/// `Prop.KEY_SPRITES` (`engine/prop_entity.py`).
const KEY_SPRITES: [(&str, &str); 3] = [
    ("blue_key", "assets/sprites/bluekey.png"),
    ("red_key", "assets/sprites/redkey.png"),
    ("yellow_key", "assets/sprites/yellowkey.png"),
];

/// `_normalise_delete_type(value)`: lower case, letters and digits only.
pub(crate) fn normalise_type(value: &str) -> String {
    value.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// `Portal.is_active()`: a bool as it is; anything else unless its text is
/// false, 0 or no.
pub(crate) fn portal_is_active(p: &Map) -> bool {
    match p.get("active") {
        None => true,
        Some(Value::Bool(b)) => *b,
        Some(v) => !matches!(py_str(v).to_lowercase().as_str(), "false" | "0" | "no"),
    }
}

/// `int(text)` clamped to a colour byte (`max(0, min(255, int(x)))`).
fn byte(text: &str) -> Option<i64> {
    let n = match py_int_parse(text)? {
        PyInt::Small(n) => n,
        PyInt::Huge(negative) => if negative { i128::MIN } else { i128::MAX },
    };
    Some(n.clamp(0, 255) as i64)
}

/// `{x:.0f}` of a coordinate.
fn f0(x: f64) -> String {
    format!("{x:.0}")
}

impl App {
    /// `set_connections(o, io)`: a step of the editor's, or in Play a change
    /// of the session's, which Stop takes back (in Python it stays).
    fn set_connections(&mut self, o: ObjectRef, label: &str, io: Vec<Value>) {
        if self.playing() {
            self.whole_world();
            if let Some(s) = self.session.as_mut() {
                s.rewire(&mut self.ed.world, o, io);
            }
            return;
        }
        self.edit_object(Command::SetConnections { object: o, label: label.into(), io });
    }

    /// `get_connections(entity)`: the connection records `o` carries.
    pub(crate) fn connection_records(&self, o: ObjectRef) -> Vec<Value> {
        let w = &self.ed.world;
        match o {
            ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.io[r].clone()).unwrap_or_default(),
            ObjectRef::Brush(h) => w
                .brushes
                .row(h)
                .and_then(|r| {
                    let rec = &w.brushes.records[r];
                    rec.get("_io_connections").or_else(|| rec.get("io_connections")).and_then(Value::as_array).cloned()
                })
                .unwrap_or_default(),
        }
    }

    /// `get_entity_type_for_io(entity)`.
    fn io_type_of(&self, o: ObjectRef) -> String {
        use fio_logic::manager::{entity_type_for_io, EntityKind};
        let w = &self.ed.world;
        match o {
            ObjectRef::Brush(h) => match w.brushes.record(h) {
                Some(rec) => entity_type_for_io(
                    Some(EntityKind::Brush),
                    Some(rec),
                    fio_geometry::kinds::solid_tool_kind(rec),
                ),
                None => "unknown".into(),
            },
            ObjectRef::Thing(h) => match w.things.row(h) {
                Some(r) => entity_type_for_io(Some(EntityKind::Thing), Some(&w.things.props[r]), None),
                None => "unknown".into(),
            },
        }
    }

    /// `cmd_list_outputs` / `cmd_list_inputs`.
    pub(crate) fn cmd_io_names(&mut self, a: &str, outputs: bool) {
        let word = if outputs { "outputs" } else { "inputs" };
        if a.is_empty() {
            return self.log("Error", format!("Usage: {word} <entity>"));
        }
        let Some(o) = find_object(&self.ed.world, a) else {
            return self.log("Error", format!("Entity '{a}' not found"));
        };
        let typ = self.io_type_of(o);
        let reg = crate::props_ui::io_registry();
        let names = if outputs { reg.get_output_names(&typ) } else { reg.get_input_names(&typ) };
        let title = if outputs { "Outputs" } else { "Inputs" };
        self.log("Info", format!("{title} for {a}: {}", names.join(", ")));
    }

    /// `cmd_list_connections`: every I/O link in the level (the arguments
    /// are not read).
    pub(crate) fn cmd_all_connections(&mut self) {
        let mut lines = vec!["=== ALL I/O CONNECTIONS ===".to_string()];
        let w = &self.ed.world;
        let mut count = 0;
        let field = |c: &Value, k: &str| c.get(k).map(py_str).unwrap_or_default();
        let mut add = |name: &str, conns: &[Value], lines: &mut Vec<String>| {
            for c in conns {
                lines.push(format!("{name}.{} → {}.{}", field(c, "output"), field(c, "target"), field(c, "input")));
                count += 1;
            }
        };
        for r in 0..w.brushes.len() {
            let name = w.brushes.records[r].get("name").map(py_str).unwrap_or_else(|| "unnamed_brush".into());
            add(&name, &self.connection_records(ObjectRef::Brush(w.brushes.handle(r))), &mut lines);
        }
        for r in 0..w.things.len() {
            let name = w.things.props[r].get("name").map(py_str).unwrap_or_else(|| "unnamed_thing".into());
            add(&name, &w.things.io[r], &mut lines);
        }
        lines.push(format!("Total connections: {count}"));
        for l in lines {
            self.log("Info", l);
        }
    }

    /// `cmd_connect_io`: `connect <source> <output> <target> <input> [delay]
    /// [param]`. The link names its target's UUID when the target exists.
    pub(crate) fn cmd_connect(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        if parts.len() < 4 {
            return self.log("Error", "Usage: connect <source> <o> <target> <input> [delay] [param]");
        }
        let (src, outp, tgt, inp) = (parts[0], parts[1], parts[2], parts[3]);
        let mut delay = 0.0;
        if parts.len() > 4 {
            match py_float_parse(parts[4]) {
                Some(d) => delay = d,
                None => return self.log("Error", format!("Invalid delay '{}' (must be a number)", parts[4])),
            }
        }
        let param = if parts.len() > 5 { parts[5..].join(" ") } else { String::new() };
        let Some(source) = find_object(&self.ed.world, src) else {
            return self.log("Error", format!("Source '{src}' not found"));
        };
        let target = find_object(&self.ed.world, tgt);
        if target.is_none() {
            self.log("Warning", format!("Target '{tgt}' not found (connection will still be created)"));
        }
        let target_id = target.map(|t| self.uuid_of(t)).unwrap_or_default();
        // `OutputConnection(...).to_dict()`.
        let mut c = Map::new();
        c.insert("output", Value::Str(outp.into()));
        c.insert("target", Value::Str(tgt.into()));
        c.insert("input", Value::Str(inp.into()));
        c.insert("parameter", Value::Str(param.clone()));
        c.insert("delay", Value::Float(delay));
        c.insert("fire_once", Value::Bool(false));
        if !target_id.is_empty() {
            c.insert("target_id", Value::Str(target_id));
        }
        let mut io = self.connection_records(source);
        io.push(Value::Object(c));
        self.set_connections(source, "Connect", io);
        let mut msg = format!("Connected {src}.{outp} → {tgt}.{inp}");
        // `if delay`: NaN is truthy.
        if delay != 0.0 {
            msg.push_str(&format!(" (delay={})", py_float_repr(delay)));
        }
        if !param.is_empty() {
            msg.push_str(&format!(" param='{param}'"));
        }
        self.log("Info", msg);
    }

    /// `cmd_disconnect_io`: `disconnect <source> [output] [target] [input]`,
    /// each filter case-insensitive; none removes every link.
    pub(crate) fn cmd_disconnect(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        if parts.is_empty() {
            return self.log("Error", "Usage: disconnect <source> [output] [target] [input]");
        }
        let src = parts[0];
        let filter = |i: usize| parts.get(i).map(|s| s.to_lowercase());
        let (f_out, f_tgt, f_inp) = (filter(1), filter(2), filter(3));
        let Some(source) = find_object(&self.ed.world, src) else {
            return self.log("Error", format!("Source '{src}' not found"));
        };
        let conns = self.connection_records(source);
        if conns.is_empty() {
            return self.log("Info", format!("'{src}' has no I/O connections"));
        }
        let field = |c: &Value, k: &str| c.get(k).map(py_str).unwrap_or_default().to_lowercase();
        let matches = |c: &Value| {
            f_out.as_ref().is_none_or(|f| field(c, "output") == *f)
                && f_tgt.as_ref().is_none_or(|f| field(c, "target") == *f)
                && f_inp.as_ref().is_none_or(|f| field(c, "input") == *f)
        };
        let remaining: Vec<Value> = conns.iter().filter(|c| !matches(c)).cloned().collect();
        let removed = conns.len() - remaining.len();
        if removed == 0 {
            return self.log("Warning", format!("No matching connections on '{src}'"));
        }
        self.set_connections(source, "Disconnect", remaining);
        self.log("Info", format!("Removed {removed} connection(s) from '{src}'"));
    }

    /// The `world_sprite` of item `id` (`item_definitions.definition(id)`):
    /// the map's own definition of the slot, else the shipped one.
    fn item_world_sprite(&self, id: &str) -> String {
        let custom = self.ed.world.level_value("items").and_then(|v| v.get(id)).and_then(|d| d.get("world_sprite"));
        match custom {
            Some(v) => py_str(v),
            None => format!("assets/sprites/{id}.png"),
        }
    }

    /// `cmd_spawn`: `spawn prop <item> [value]`, `spawn light`,
    /// `spawn worldchanger`, `spawn playerstart [name]`.
    pub(crate) fn cmd_spawn(&mut self, a: &str) {
        if a.is_empty() {
            return self.log("Error", "Usage: spawn prop health 25   or   spawn light   or   spawn playerstart [name]");
        }
        let parts: Vec<&str> = a.split_whitespace().collect();
        let kind = parts[0].to_lowercase();
        // `_spawn_counter`: unique names across spawns.
        self.ui.console.spawn_counter += 1;
        let n = self.ui.console.spawn_counter;
        let str_ = |s: &str| Value::Str(s.into());
        let ints = |v: [i64; 3]| Value::Array(v.iter().map(|&i| Value::Int(i)).collect());
        match kind.as_str() {
            "prop" => {
                if parts.len() < 2 {
                    return self.log("Error", "Usage: spawn prop <health|sml_health|ammo|rockets|gun1|gun2|gun3|custom1|custom2|key> [value]");
                }
                let item = parts[1];
                let value = parts.get(2).copied().unwrap_or(match item {
                    "rockets" => "3",
                    "sml_health" => "5",
                    _ => "25",
                });
                let collect_type = if fio_sim::items::ITEM_IDS.contains(&item) { "item" } else { item };
                let mut ctor = Map::new();
                ctor.insert("carry_enabled", Value::Bool(false));
                ctor.insert("collect_enabled", Value::Bool(true));
                ctor.insert("no_collision", Value::Bool(true));
                let name = format!("Prop_{item}_{n}");
                let mut props = Map::new();
                props.insert("collect_type", str_(collect_type));
                props.insert("collect_value", str_(value));
                props.insert("name", str_(&name));
                match collect_type {
                    "item" => {
                        props.insert("collect_item", str_(item));
                        props.insert("sprite_path", Value::Str(self.item_world_sprite(item)));
                    }
                    "health" => {
                        props.insert("sprite_path", str_("assets/sprites/health.png"));
                    }
                    "sml_health" => {
                        props.insert("sprite_path", str_(fio_entities::prop::SML_HEALTH_SPRITE));
                    }
                    "ammo" => {
                        props.insert("sprite_path", str_(fio_entities::prop::AMMO_SPRITE));
                    }
                    "rockets" => {
                        props.insert("sprite_path", str_(fio_entities::prop::ROCKETS_SPRITE));
                    }
                    "key" => {
                        // The default key: the new prop names none of its own.
                        let key = KEY_SPRITES.iter().find(|(k, _)| *k == fio_app::forms::DEFAULT_KEY_NAME).map(|(_, p)| *p);
                        props.insert("sprite_path", str_(key.unwrap_or("assets/sprites/pickup.png")));
                    }
                    _ => {}
                }
                let e = NewEntity { class: "Prop".into(), pos: ints([0, 0, 0]), ctor: Some(ctor), props };
                if self.spawn("Spawn", vec![e], false) {
                    self.log("Info", format!("Spawned Prop collection: {item} (value={value}) named '{name}'"));
                }
            }
            "light" => {
                let name = format!("Light_{n}");
                let mut props = Map::new();
                props.insert("name", str_(&name));
                let e = NewEntity { class: "Light".into(), pos: ints([0, 100, 0]), ctor: None, props };
                if self.spawn("Spawn", vec![e], false) {
                    self.log("Info", format!("Spawned light at [0, 100, 0] named '{name}'"));
                }
            }
            "worldchanger" | "levelchanger" => {
                let name = format!("WorldChanger_{n}");
                let mut props = Map::new();
                props.insert("name", str_(&name));
                props.insert("target_map", str_("Simple_Map_Test.json"));
                let e = NewEntity { class: "LevelChanger".into(), pos: ints([0, 40, 0]), ctor: None, props };
                if self.spawn("Spawn", vec![e], false) {
                    self.log("Info", format!("Spawned WorldChanger at [0, 40, 0] named '{name}'"));
                }
            }
            "playerstart" | "player_start" | "start" => self.spawn_player_start(parts.get(1).copied()),
            _ => self.log("Error", format!("Unknown spawn type '{kind}'. Try: prop, light, worldchanger or playerstart")),
        }
    }

    /// Add `entities` as one step; false (and why, logged) when the
    /// registry could not make one. In Play they are the session's: Stop
    /// takes them out again (in Python they stay in the map).
    fn spawn(&mut self, label: &str, entities: Vec<NewEntity>, select: bool) -> bool {
        if self.playing() {
            self.whole_world();
            let Some(s) = self.session.as_mut() else { return false };
            for e in entities {
                let at = |i: usize| e.pos.as_array().and_then(|a| a.get(i)?.as_f64()).unwrap_or(0.0);
                let pos = [at(0), at(1), at(2)];
                let mut props = e.ctor.unwrap_or_default();
                for (k, v) in e.props.iter() {
                    props.insert(k, v.clone());
                }
                if let Err(why) = s.spawn_thing(&mut self.ed.world, &e.class, pos, props) {
                    self.log("Error", format!("spawn failed: {why}"));
                    return false;
                }
            }
            return true;
        }
        match self.edit_now(Command::AddEntities { label: label.into(), entities, select }) {
            Outcome::Made(_) => true,
            Outcome::Placed(Err(e)) => {
                self.log("Error", format!("spawn failed: {e}"));
                false
            }
            _ => false,
        }
    }

    /// `_spawn_player_start(name)`: on the floor just ahead of the editor
    /// camera (`placement_position`), standing clear of the ground.
    fn spawn_player_start(&mut self, name: Option<&str>) {
        if self.playing() {
            return self.log("Error", "A PlayerStart is placed in the editor: stop Play first");
        }
        let brushes = &self.ed.world.brushes.records;
        let grid = if self.ed.grid.snap { self.ed.grid.size as f64 } else { 0.0 };
        let cam = [self.cam.pos[0] as f64, self.cam.pos[1] as f64, self.cam.pos[2] as f64];
        let [x, floor_y, z] = fio_editor::placement::placement_ahead(cam, (self.cam.yaw as f64).to_degrees(), brushes, grid);
        let height = fio_editor::editor::PLAYER_HULL_SIZE[1];
        let feet = fio_editor::placement::standing_feet(x, z, floor_y, height, brushes);
        let pos = [x, feet + height / 2.0, z];
        let mut props = Map::new();
        if let Some(n) = name {
            props.insert("name", Value::Str(n.into()));
        }
        let e = NewEntity { class: "PlayerStart".into(), pos: Value::vec3(pos), ctor: None, props };
        let Outcome::Made(made) = self.edit_now(Command::AddEntities { label: "Spawn".into(), entities: vec![e], select: true })
        else {
            return;
        };
        let shown_name = made
            .first()
            .and_then(|o| self.record_of(*o))
            .and_then(|p| p.get("name"))
            .map(py_str)
            .unwrap_or_default();
        // `[round(v, 1) for v in start.pos]`, `round(feet, 1)`.
        let r1 = |v: f64| py_float_repr(fio_geometry::py::py_round(v, 1));
        let shown = pos.map(r1).join(", ");
        self.log("Info", format!("Spawned PlayerStart '{shown_name}' at [{shown}] (feet at {})", r1(feet)));
    }

    /// `_entities_of_type(type_name)`: every brush and entity whose kind,
    /// class or type matches, compared as [`normalise_type`].
    pub(crate) fn entities_of_type(&self, type_name: &str) -> Vec<ObjectRef> {
        let wanted = normalise_type(type_name);
        if wanted.is_empty() {
            return Vec::new();
        }
        let w = &self.ed.world;
        let mut out = Vec::new();
        for r in 0..w.brushes.len() {
            let b = &w.brushes.records[r];
            let flag = |k: &str| b.get(k).is_some_and(Value::truthy);
            let text = |k: &str| b.get(k).map(py_str).unwrap_or_default();
            let effective = if flag("is_gravity_volume") {
                "gravityvolume".to_string()
            } else if flag("is_section") {
                "section".into()
            } else if flag("is_trigger") {
                "trigger".into()
            } else if flag("is_mover") {
                "mover".into()
            } else if flag("is_door") {
                "door".into()
            } else {
                text("type")
            };
            if normalise_type(&effective) == wanted
                || (wanted == "gravity" && flag("is_gravity_volume"))
                || normalise_type(&text("type")) == wanted
                || normalise_type(&text("classname")) == wanted
            {
                out.push(ObjectRef::Brush(w.brushes.handle(r)));
            }
        }
        for r in 0..w.things.len() {
            // `type(thing).__name__`: the class the registry made it as.
            let class = self.ed.registry.resolve_token(&w.things.kind[r]).map(|c| c.name().to_string()).unwrap_or_default();
            let typ = w.things.props[r].get("type").map(py_str).unwrap_or_default();
            if normalise_type(&class) == wanted || normalise_type(&typ) == wanted {
                out.push(ObjectRef::Thing(w.things.handle(r)));
            }
        }
        out
    }

    /// `cmd_delete`: `delete <name>`, or `delete all <type>` after asking.
    pub(crate) fn cmd_delete(&mut self, a: &str) {
        if a.is_empty() {
            return self.log("Error", "Usage: delete <entity_name>  or  delete all <type>");
        }
        let parts: Vec<&str> = a.split_whitespace().collect();
        if parts.len() >= 2 && parts[0].to_lowercase() == "all" {
            let type_name = parts[1].trim();
            let objects = self.entities_of_type(type_name);
            if objects.is_empty() {
                return self.log("Info", format!("No entities of type '{type_name}' found"));
            }
            // `_confirm_bulk_delete`: asked in a dialog; the answer runs
            // `delete_all_answered`.
            let norm = normalise_type(type_name);
            let display = DELETE_DISPLAY_NAMES.iter().find(|(k, _)| *k == norm).map_or(type_name, |(_, d)| *d);
            let count = objects.len();
            let noun = if count == 1 { "entity" } else { "entities" };
            let question = format!("{count} {display} {noun} will be deleted.\n\nAre you sure?");
            self.ui.ask_delete_all(objects, type_name.to_string(), question);
            return;
        }
        let name = a.trim();
        let Some(o) = find_object(&self.ed.world, name) else {
            return self.log("Error", format!("Entity '{name}' not found"));
        };
        if self.remove_objects(vec![o]) > 0 {
            self.log("Info", format!("Deleted entity: {name}"));
        }
    }

    /// The "Delete all" question's answer.
    pub(crate) fn delete_all_answered(&mut self, objects: Vec<ObjectRef>, type_name: &str, yes: bool) {
        if !yes {
            return self.log("Info", "Delete cancelled");
        }
        self.sim_home();
        let count = self.remove_objects(objects);
        self.log("Info", format!("Deleted {count} {type_name} entity(s)"));
    }

    /// `_remove_entities`: those that still exist, as one step. In Play they
    /// are gone until Stop, which puts them back (in Python they stay gone).
    fn remove_objects(&mut self, objects: Vec<ObjectRef>) -> usize {
        if self.playing() {
            self.whole_world();
            let Some(s) = self.session.as_mut() else { return 0 };
            return s.remove_objects(&mut self.ed.world, &objects);
        }
        match self.edit_now(Command::RemoveObjects { label: "Delete".into(), objects }) {
            Outcome::Count(n) => n,
            _ => 0,
        }
    }

    /// Write `key` on `o` (`None` removes it), as `write_prop` does.
    fn write_or_remove(&mut self, o: ObjectRef, key: &str, value: Option<Value>, label: &str) {
        match value {
            Some(v) => self.write_prop(o, key, v),
            None => {
                let Some(mut rec) = self.record_of(o).cloned() else { return };
                if rec.remove(key).is_none() {
                    return;
                }
                if let Some(s) = self.session.as_mut() {
                    s.write_log_mut().write_keys(&mut self.ed.world, o, &[key], false, |r| {
                        r.remove(key);
                    });
                    return;
                }
                let label = label.to_string();
                match o {
                    ObjectRef::Brush(brush) => self.edit_object(Command::SetBrushRecord { brush, label, record: rec }),
                    ObjectRef::Thing(thing) => self.edit_object(Command::SetThingProps { thing, label, props: rec }),
                };
            }
        }
    }

    /// `cmd_tint`: `tint <name> <R> <G> <B>` (0-255) or `tint <name> clear`.
    pub(crate) fn cmd_tint(&mut self, a: &str) {
        let usage = "Usage: tint <name> <R> <G> <B>  or  tint <name> clear";
        let parts: Vec<&str> = a.split_whitespace().collect();
        if a.is_empty() || parts.len() < 2 {
            return self.log("Error", usage);
        }
        let name = parts[0];
        let Some(o) = find_object(&self.ed.world, name) else {
            return self.log("Error", format!("Entity '{name}' not found"));
        };
        if parts[1].to_lowercase() == "clear" {
            self.write_or_remove(o, "tint", None, "Clear tint");
            return self.log("Info", format!("Cleared tint on '{name}'"));
        }
        if parts.len() < 4 {
            return self.log("Error", "Usage: tint <name> <R> <G> <B>  (values 0-255)");
        }
        let (Some(r), Some(g), Some(b)) = (byte(parts[1]), byte(parts[2]), byte(parts[3])) else {
            return self.log("Error", "R, G, B must be integers 0-255");
        };
        self.write_prop(o, "tint", Value::Array(vec![Value::Int(r), Value::Int(g), Value::Int(b)]));
        self.log("Info", format!("Set tint on '{name}' to ({r}, {g}, {b})"));
    }

    /// The portals, in things order (`isinstance(t, Portal)`).
    fn portal_rows(&self) -> Vec<usize> {
        let t = &self.ed.world.things;
        (0..t.len()).filter(|&r| fio_app::props::class_of(&t.kind[r]) == fio_app::props::Class::Portal).collect()
    }

    /// The first portal named `name`.
    fn portal_named(&self, name: &str) -> Option<usize> {
        let t = &self.ed.world.things;
        self.portal_rows().into_iter().find(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name))
    }

    /// `set_group_active(portal, things, active)`: the portal and every
    /// portal linked to it that differs, as one step.
    fn set_portal_group_active(&mut self, row: usize, active: bool, label: &str) {
        let w = &self.ed.world;
        let target = fio_app::forms::text_of(&w.things.props[row], "portal_target", "");
        let mut writes = vec![row];
        for r in fio_app::forms::portal_group_with(w, row, &target) {
            if r != row && portal_is_active(&w.things.props[r]) != active {
                writes.push(r);
            }
        }
        let handles: Vec<_> = writes.iter().map(|&r| w.things.handle(r)).collect();
        if self.session.is_some() {
            for h in handles {
                self.write_prop(ObjectRef::Thing(h), "active", Value::Bool(active));
            }
            return;
        }
        let commands = handles
            .into_iter()
            .map(|thing| Command::SetThingProperty { thing, key: "active".into(), value: Value::Bool(active) })
            .collect();
        self.edit_now(Command::Together { label: label.into(), commands });
    }

    /// `cmd_portal_list`.
    pub(crate) fn cmd_portal_list(&mut self) {
        let rows = self.portal_rows();
        if rows.is_empty() {
            return self.log("Info", "No portals found in the world");
        }
        let t = &self.ed.world.things;
        let mut lines = vec![format!("=== PORTALS ({}) ===", rows.len())];
        for r in rows {
            let p = &t.props[r];
            let name = p.get("name").map(py_str).unwrap_or_else(|| "unnamed".into());
            let target = p.get("portal_target").map(py_str).unwrap_or_else(|| "<none>".into());
            let active = if portal_is_active(p) { "ACTIVE" } else { "inactive" };
            let c = |i: usize| match p.get("color") {
                Some(Value::Array(a)) => a.get(i).map(py_str).unwrap_or_default(),
                Some(_) => String::new(),
                None => "255".into(),
            };
            let pos = t.pos[r];
            lines.push(format!(
                "  '{name}' → '{target}' [{active}] at ({}, {}, {}) colour=({}, {}, {})",
                f0(pos.x),
                f0(pos.y),
                f0(pos.z),
                c(0),
                c(1),
                c(2)
            ));
        }
        for l in lines {
            self.log("Info", l);
        }
    }

    /// `cmd_portal_create`: `portal_create <name1> <name2> [x y z]`, two
    /// active portals 128 apart, each targeting the other.
    pub(crate) fn cmd_portal_create(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        if parts.len() < 2 {
            self.log("Error", "Usage: portal_create <name1> <name2> [x y z]");
            return self.log("Info", "  Creates two linked portals. Optional position defaults to camera/PlayerStart");
        }
        let (n1, n2) = (parts[0], parts[1]);
        let pos = if parts.len() >= 5 {
            match (py_float_parse(parts[2]), py_float_parse(parts[3]), py_float_parse(parts[4])) {
                (Some(x), Some(y), Some(z)) => [x, y, z],
                _ => return self.log("Error", "Invalid position coordinates"),
            }
        } else {
            self.cam.pos.map(f64::from)
        };
        let portal = |name: &str, target: &str, x: f64| {
            let mut props = Map::new();
            props.insert("name", Value::Str(name.into()));
            props.insert("portal_target", Value::Str(target.into()));
            props.insert("active", Value::Bool(true));
            NewEntity { class: "Portal".into(), pos: Value::vec3([x, pos[1], pos[2]]), ctor: None, props }
        };
        let entities = vec![portal(n1, n2, pos[0] - 64.0), portal(n2, n1, pos[0] + 64.0)];
        if self.spawn("Create portals", entities, false) {
            self.log("Info", format!("Created portal pair: '{n1}' ↔ '{n2}' at ({}, {}, {})", f0(pos[0]), f0(pos[1]), f0(pos[2])));
        }
    }

    /// `cmd_portal_link`: `portal_link <portal> <target>`; the portals now
    /// linked take this one's active state (`sync_group_to`).
    pub(crate) fn cmd_portal_link(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        if parts.len() < 2 {
            return self.log("Error", "Usage: portal_link <portal_name> <target_name>");
        }
        let (name, target) = (parts[0], parts[1]);
        let Some(row) = self.portal_named(name) else {
            return self.log("Error", format!("Portal '{name}' not found"));
        };
        let exists = self.portal_named(target).is_some();
        let w = &self.ed.world;
        let h = w.things.handle(row);
        let active = portal_is_active(&w.things.props[row]);
        let mut rows = vec![];
        for r in fio_app::forms::portal_group_with(w, row, target) {
            if r != row && portal_is_active(&w.things.props[r]) != active {
                rows.push(w.things.handle(r));
            }
        }
        let thing = ObjectRef::Thing(h);
        if self.session.is_some() {
            self.write_prop(thing, "portal_target", Value::Str(target.into()));
            for o in rows {
                self.write_prop(ObjectRef::Thing(o), "active", Value::Bool(active));
            }
        } else {
            let mut commands =
                vec![Command::SetThingProperty { thing: h, key: "portal_target".into(), value: Value::Str(target.into()) }];
            commands.extend(rows.into_iter().map(|thing| Command::SetThingProperty {
                thing,
                key: "active".into(),
                value: Value::Bool(active),
            }));
            self.edit_now(Command::Together { label: "Link portal".into(), commands });
        }
        let mut status = format!("linked to '{target}'");
        if !exists {
            status.push_str(" (target does not exist yet)");
        }
        self.log("Info", format!("Portal '{name}' {status}"));
    }

    /// `cmd_portal_color`: `portal_color <name> <R> <G> <B>`, every portal
    /// of that name.
    pub(crate) fn cmd_portal_color(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        if parts.len() < 4 {
            return self.log("Error", "Usage: portal_color <name> <R> <G> <B>  (values 0-255)");
        }
        let name = parts[0];
        let (Some(r), Some(g), Some(b)) = (byte(parts[1]), byte(parts[2]), byte(parts[3])) else {
            return self.log("Error", "R, G, B must be integers 0-255");
        };
        let t = &self.ed.world.things;
        let portals: Vec<_> = self
            .portal_rows()
            .into_iter()
            .filter(|&row| t.props[row].get("name").and_then(Value::as_str) == Some(name))
            .map(|row| t.handle(row))
            .collect();
        if portals.is_empty() {
            return self.log("Error", format!("Portal '{name}' not found"));
        }
        let color = Value::Array(vec![Value::Int(r), Value::Int(g), Value::Int(b)]);
        if self.session.is_some() {
            for &h in &portals {
                self.write_prop(ObjectRef::Thing(h), "color", color.clone());
            }
        } else {
            let commands = portals
                .iter()
                .map(|&thing| Command::SetThingProperty { thing, key: "color".into(), value: color.clone() })
                .collect();
            self.edit_now(Command::Together { label: "Portal colour".into(), commands });
        }
        for _ in &portals {
            self.log("Info", format!("Portal '{name}' colour set to ({r}, {g}, {b})"));
        }
    }

    /// `cmd_portal_enable` / `cmd_portal_disable`: the first portal of that
    /// name and its linked portals.
    pub(crate) fn cmd_portal_active(&mut self, a: &str, active: bool) {
        let word = if active { "enable" } else { "disable" };
        if a.is_empty() {
            return self.log("Error", format!("Usage: portal_{word} <name>"));
        }
        let name = a.trim();
        let Some(row) = self.portal_named(name) else {
            return self.log("Error", format!("Portal '{name}' not found"));
        };
        let label = if active { "Enable portal" } else { "Disable portal" };
        self.set_portal_group_active(row, active, label);
        self.log("Info", format!("Portal '{name}' {word}d"));
    }

    /// `cmd_portal_delete`: `portal_delete <name> [and_pair]`.
    pub(crate) fn cmd_portal_delete(&mut self, a: &str) {
        if a.is_empty() {
            return self.log("Error", "Usage: portal_delete <name> [and_pair]");
        }
        let parts: Vec<&str> = a.split_whitespace().collect();
        let name = parts[0];
        let pair = parts.len() > 1 && parts[1].to_lowercase() == "and_pair";
        let Some(row) = self.portal_named(name) else {
            return self.log("Error", format!("Portal '{name}' not found"));
        };
        let t = &self.ed.world.things;
        let target = t.props[row].get("portal_target").filter(|v| v.truthy()).map(py_str);
        let mut objects = vec![ObjectRef::Thing(t.handle(row))];
        let mut deleted = vec![name.to_string()];
        if let (true, Some(target)) = (pair, target) {
            let other = self
                .portal_rows()
                .into_iter()
                .find(|&r| r != row && t.props[r].get("name").and_then(Value::as_str) == Some(target.as_str()));
            if let Some(r) = other {
                objects.push(ObjectRef::Thing(t.handle(r)));
                deleted.push(target);
            }
        }
        self.remove_objects(objects);
        self.log("Info", format!("Deleted portal(s): {}", deleted.join(", ")));
    }
}

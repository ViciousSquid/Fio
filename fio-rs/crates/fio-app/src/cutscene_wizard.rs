//! The Cutscene Wizard's model (`editor/cutscene_wizard.py`): a cutscene
//! being made (its actors, their keyframes, the camera's, the events and
//! the settings), read from and written to `cutscenes/<name>.json` as Python
//! writes it, and where everything is at a moment of the preview. Window-
//! free; `cutscene_wizard_ui.rs` draws it.
//!
//! An actor made here is a temporary entity of the map while the wizard is
//! open (`fio_editor::temporary`), so it is moved like any other; the file
//! holds its definition.

use crate::asset_index::AssetIndex;
use fio_editor::temporary::TEMPORARY;
use fio_json::{Map, Value};
use fio_logic::pystr::{py_float_of, py_repr, py_str};
use fio_world::{ObjectRef, World};

/// The triggers, as shown and as saved.
pub const TRIGGERS: [(&str, &str); 3] = [
    ("Player enters trigger radius", "proximity"),
    ("Start when Play Mode begins", "play_start"),
    ("I/O only (Start input)", "manual"),
];
pub const LINES: [&str; 3] = ["message", "message2", "message3"];
/// `cutscene_images.IMAGE_SUFFIXES`, `PLACEMENTS`.
pub const IMAGE_SUFFIXES: [&str; 5] = [".png", ".jpg", ".jpeg", ".bmp", ".tga"];
pub const PLACEMENTS: [&str; 10] = [
    "fullscreen",
    "center",
    "top",
    "bottom",
    "left",
    "right",
    "top_left",
    "top_right",
    "bottom_left",
    "bottom_right",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    pub id: String,
    pub name: String,
    /// Made by the cutscene, not one of the map's.
    pub spawn: bool,
}

/// Where something is, and which way it looks (degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub pos: [f64; 3],
    pub yaw: f64,
}

/// The camera, in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub pos: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub fov: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cutscene {
    pub name: String,
    pub filename: String,
    pub trigger: usize,
    pub radius: f64,
    pub once: bool,
    pub restore: bool,
    pub stop_escape: bool,
    pub actors: Vec<Actor>,
    /// Each actor's keyframes, by its id.
    pub tracks: Vec<(String, Vec<Map>)>,
    pub camera: Vec<Map>,
    pub events: Vec<Map>,
    /// The records of the actors made here as last seen in the map, for
    /// when one is not (deleted, or another map is open).
    seen: Vec<(String, Map)>,
}

impl Default for Cutscene {
    fn default() -> Self {
        Cutscene {
            name: "cutscene".into(),
            filename: "cutscene.json".into(),
            trigger: 0,
            radius: 180.0,
            once: true,
            restore: true,
            stop_escape: true,
            actors: Vec::new(),
            tracks: Vec::new(),
            camera: Vec::new(),
            events: Vec::new(),
            seen: Vec::new(),
        }
    }
}

/// `float(row.get(key, default))`.
pub fn num(row: &Map, key: &str, default: f64) -> f64 {
    row.get(key).and_then(py_float_of).unwrap_or(default)
}

/// `str(row.get(key, ""))`.
pub fn text(row: &Map, key: &str) -> String {
    row.get(key).map(py_str).unwrap_or_default()
}

fn time(row: &Map) -> f64 {
    num(row, "time", 0.0)
}

fn map(fields: Vec<(&str, Value)>) -> Map {
    let mut m = Map::new();
    for (k, v) in fields {
        m.insert(k, v);
    }
    m
}

fn string(s: &str) -> Value {
    Value::Str(s.into())
}

fn sort(rows: &mut [Map]) {
    rows.sort_by(|a, b| time(a).total_cmp(&time(b)));
}

fn look_at(row: &Map) -> String {
    row.get("look_at").and_then(Value::as_object).map(|l| text(l, "actor")).unwrap_or_default()
}

fn names(row: &Map, key: &str) -> Vec<String> {
    row.get(key).and_then(Value::as_array).map(|a| a.iter().map(py_str).collect()).unwrap_or_default()
}

/// `Path(filename).name`, with either slash.
fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or("")
}

fn thing_props<'a>(w: &'a World, id: &str) -> Option<(usize, &'a Map)> {
    let ObjectRef::Thing(h) = w.lookup_id(id)? else { return None };
    let r = w.things.row(h)?;
    Some((r, &w.things.props[r]))
}

/// Where an entity stands, and its yaw.
pub fn pose_of(w: &World, id: &str) -> Option<Pose> {
    let (r, p) = thing_props(w, id)?;
    Some(Pose { pos: w.things.pos[r].to_array(), yaw: num(p, "angle", 0.0) })
}

impl Cutscene {
    /// The name an actor is shown by.
    pub fn actor_name(&self, id: &str) -> Option<&str> {
        self.actors.iter().find(|a| a.id == id).map(|a| a.name.as_str())
    }

    /// Take an actor in, or its name and kind anew.
    pub fn set_actor(&mut self, actor: Actor) {
        match self.actors.iter_mut().find(|a| a.id == actor.id) {
            Some(a) => *a = actor,
            None => self.actors.push(actor),
        }
    }

    /// An entity of the map as an actor (`_capture_selected_actors`).
    pub fn capture_actor(&mut self, w: &World, id: &str) -> bool {
        let Some((_, p)) = thing_props(w, id) else { return false };
        let shown = |k: &str| p.get(k).filter(|v| v.truthy()).map(py_str);
        let name = shown("display_name").or_else(|| shown("name")).unwrap_or_else(|| id.to_string());
        self.set_actor(Actor { id: id.into(), name, spawn: p.get(TEMPORARY).is_some_and(Value::truthy) });
        true
    }

    pub fn track(&self, id: &str) -> &[Map] {
        self.tracks.iter().find(|t| t.0 == id).map_or(&[], |t| &t.1)
    }

    fn track_mut(&mut self, id: &str) -> &mut Vec<Map> {
        let i = self.tracks.iter().position(|t| t.0 == id).unwrap_or_else(|| {
            self.tracks.push((id.into(), Vec::new()));
            self.tracks.len() - 1
        });
        &mut self.tracks[i].1
    }

    /// Keep the made actors' records as the map has them now.
    pub fn see(&mut self, w: &World) {
        for a in self.actors.iter().filter(|a| a.spawn) {
            let Some((r, _)) = thing_props(w, &a.id) else { continue };
            let rec = w.thing_record(r);
            match self.seen.iter_mut().find(|s| s.0 == a.id) {
                Some(s) => s.1 = rec,
                None => self.seen.push((a.id.clone(), rec)),
            }
        }
    }

    /// The record of a made actor, as last seen.
    pub fn seen(&self, id: &str) -> Option<&Map> {
        self.seen.iter().find(|s| s.0 == id).map(|s| &s.1)
    }

    /// Where an actor is, or was when last seen.
    pub fn pose(&self, w: &World, id: &str) -> Option<Pose> {
        pose_of(w, id).or_else(|| {
            let rec = self.seen(id)?;
            Some(Pose { pos: floats(rec.get("pos")), yaw: num(rec.get("properties")?.as_object()?, "angle", 0.0) })
        })
    }

    // -- waypoints -----------------------------------------------------------

    /// Capture (`_add_waypoint`): the actor's place, or its target's, at a
    /// time; `attack`, the seconds it attacks the target for. The time of
    /// the next, or what is wrong.
    pub fn add_waypoint(&mut self, w: &World, id: &str, at: f64, target: &str, attack: Option<f64>) -> Result<f64, &'static str> {
        let Some(own) = self.pose(w, id).filter(|_| self.actor_name(id).is_some()) else {
            return Err("Select an actor first.");
        };
        let target = if target == id || self.actor_name(target).is_none() { "" } else { target };
        if attack.is_some() && target.is_empty() {
            return Err("Attack waypoints need a target.");
        }
        let pos = self.pose(w, target).filter(|_| !target.is_empty()).unwrap_or(own).pos;
        let mut row = map(vec![
            ("time", Value::Float(at)),
            ("pos", Value::vec3(pos)),
            ("yaw", Value::Float(own.yaw)),
            ("action", string(if attack.is_some() { "attack" } else { "move" })),
        ]);
        if !target.is_empty() {
            row.insert("target_id", string(target));
        }
        if let Some(duration) = attack {
            row.insert("duration", Value::Float(duration));
            self.events.push(map(vec![
                ("time", Value::Float(at)),
                ("type", string("fight")),
                ("duration", Value::Float(duration)),
                ("attackers", Value::Array(vec![string(id)])),
                ("defenders", Value::Array(vec![string(target)])),
                ("style", string("normal")),
                ("_simple_waypoint", Value::Bool(true)),
            ]));
        }
        let track = self.track_mut(id);
        track.push(row);
        sort(track);
        Ok(at + attack.unwrap_or(1.0))
    }

    /// `_remove_selected_waypoint`: with it goes the fight it made.
    pub fn remove_waypoint(&mut self, id: &str, row: usize) {
        if row >= self.track(id).len() {
            return;
        }
        let frame = self.track_mut(id).remove(row);
        let target = text(&frame, "target_id");
        if text(&frame, "action") == "attack" && !target.is_empty() {
            let (t, d) = (time(&frame), num(&frame, "duration", 0.0));
            self.events.retain(|e| {
                !(e.get("_simple_waypoint").is_some_and(Value::truthy)
                    && text(e, "type") == "fight"
                    && num(e, "time", -1.0) == t
                    && names(e, "attackers") == [id]
                    && names(e, "defenders") == [target.as_str()]
                    && num(e, "duration", -1.0) == d)
            });
        }
        self.tracks.retain(|t| t.0 != id || !t.1.is_empty());
    }

    /// An exact keyframe of an actor where it is now
    /// (`_capture_actor_keyframe`).
    pub fn add_exact(&mut self, w: &World, id: &str, at: f64) {
        if self.actor_name(id).is_none() {
            self.capture_actor(w, id);
        }
        let Some(p) = pose_of(w, id) else { return };
        let track = self.track_mut(id);
        track.push(map(vec![("time", Value::Float(at)), ("pos", Value::vec3(p.pos)), ("yaw", Value::Float(p.yaw))]));
        sort(track);
    }

    /// `_remove_selected_actors`: the actor, and every mention of it.
    pub fn remove_actor(&mut self, id: &str) {
        self.actors.retain(|a| a.id != id);
        self.tracks.retain(|t| t.0 != id);
        self.seen.retain(|s| s.0 != id);
        self.camera.retain(|c| look_at(c) != id);
        for (_, rows) in &mut self.tracks {
            for row in rows {
                if text(row, "target_id") == id {
                    row.remove("target_id");
                }
            }
        }
        self.events.retain_mut(|e| {
            let of = |e: &Map, k: &str| text(e, k) == id;
            match text(e, "type").as_str() {
                "fight" => {
                    for side in ["attackers", "defenders"] {
                        let left: Vec<Value> = names(e, side).iter().filter(|n| *n != id).map(|n| string(n)).collect();
                        if left.is_empty() {
                            return false;
                        }
                        e.insert(side, Value::Array(left));
                    }
                }
                "io" if of(e, "source_id") => return false,
                // Older cutscenes have speakers.
                "dialogue" if of(e, "speaker_id") => {
                    e.insert("speaker_id", string(""));
                }
                _ => {}
            }
            true
        });
    }

    // -- the camera ----------------------------------------------------------

    pub fn add_shot(&mut self, shot: Shot, at: f64, look_at: &str, teleport: bool) {
        let mut row = map(vec![
            ("time", Value::Float(at)),
            ("pos", Value::vec3(shot.pos)),
            ("yaw", Value::Float(shot.yaw)),
            ("pitch", Value::Float(shot.pitch)),
            ("fov", Value::Float(shot.fov)),
        ]);
        if teleport {
            row.insert("teleport", Value::Bool(true));
        }
        if !look_at.is_empty() {
            row.insert("look_at", Value::Object(map(vec![("actor", string(look_at))])));
        }
        self.camera.push(row);
        sort(&mut self.camera);
    }

    /// Another time for a camera keyframe; its row then.
    pub fn set_shot_time(&mut self, row: usize, at: f64) -> usize {
        self.camera[row].insert("time", Value::Float(at));
        let moved = self.camera[row].clone();
        sort(&mut self.camera);
        self.camera.iter().position(|c| *c == moved).unwrap_or(row)
    }

    // -- events --------------------------------------------------------------

    pub fn add_message(&mut self, at: f64, line: &str, words: &str) {
        self.events.push(map(vec![("time", Value::Float(at)), ("type", string("message")), ("line", string(line)), ("text", string(words))]));
    }

    pub fn add_event(&mut self, e: Map) {
        self.events.push(e);
        sort(&mut self.events);
    }

    /// The events in the order they are listed: their places.
    pub fn event_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.events.len()).collect();
        order.sort_by(|a, b| time(&self.events[*a]).total_cmp(&time(&self.events[*b])));
        order
    }

    // -- what the lists say --------------------------------------------------

    pub fn actor_label(&self, a: &Actor) -> String {
        if a.spawn { format!("\u{2605} {}", a.name) } else { a.name.clone() }
    }

    pub fn waypoint_labels(&self, id: &str) -> Vec<String> {
        let of = |(i, row): (usize, &Map)| {
            let at = format!("{}. At {:.2}s \u{2014}", i + 1, time(row));
            if text(row, "action").to_lowercase() == "attack" {
                let name = self.actor_name(&text(row, "target_id")).filter(|n| !n.is_empty()).unwrap_or("target");
                format!("{at} ATTACK {name}")
            } else {
                format!("{at} MOVE to captured location")
            }
        };
        self.track(id).iter().enumerate().map(of).collect()
    }

    pub fn camera_labels(&self) -> Vec<String> {
        let of = |row: &Map| {
            let mut t = format!("{:.2}s \u{2014} camera {}", time(row), row.get("pos").map(py_repr).unwrap_or_default());
            if let Some(name) = self.actor_name(&look_at(row)).filter(|n| !n.is_empty()) {
                t += &format!(" \u{2014} look at {name}");
            }
            if row.get("teleport").is_some_and(Value::truthy) {
                t += " \u{2014} TELEPORT";
            }
            t
        };
        self.camera.iter().map(of).collect()
    }

    pub fn exact_labels(&self) -> Vec<String> {
        let mut tracks: Vec<&(String, Vec<Map>)> = self.tracks.iter().collect();
        tracks.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out = Vec::new();
        for (id, rows) in tracks {
            let name = self.actor_name(id).unwrap_or(id);
            for row in rows {
                out.push(format!("{:.2}s \u{2014} {name} \u{2192} {}", time(row), row.get("pos").map_or("None".into(), py_repr)));
            }
        }
        out
    }

    /// The events, in [`Cutscene::event_order`].
    pub fn event_labels(&self) -> Vec<String> {
        self.event_order().into_iter().map(|i| event_label(&self.events[i])).collect()
    }

    pub fn summary(&self) -> String {
        format!(
            "Actors {}  |  Waypoints {}  |  Camera {}  |  Events {}",
            self.actors.len(),
            self.tracks.iter().map(|t| t.1.len()).sum::<usize>(),
            self.camera.len(),
            self.events.len()
        )
    }

    // -- the preview ---------------------------------------------------------

    pub fn end_time(&self) -> f64 {
        let image = |e: &Map| if text(e, "type") == "image" { num(e, "duration", 0.0) } else { 0.0 };
        let rows = self.tracks.iter().flat_map(|t| &t.1).chain(&self.camera).map(time);
        rows.chain(self.events.iter().map(|e| time(e) + image(e))).fold(0.0, f64::max)
    }

    /// Where each actor with keyframes is at a moment.
    pub fn poses(&self, at: f64) -> Vec<(&str, Pose)> {
        self.tracks.iter().filter_map(|(id, rows)| Some((id.as_str(), sample(rows, at)?))).map(|(id, s)| (id, Pose { pos: s.pos, yaw: s.yaw })).collect()
    }

    pub fn shot(&self, at: f64) -> Option<Shot> {
        sample(&self.camera, at)
    }

    // -- the file ------------------------------------------------------------

    /// `_filename()`.
    pub fn file_name(&self) -> String {
        let first = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        let mut name = first(&self.filename).or_else(|| first(&self.name)).unwrap_or_else(|| "cutscene".into());
        if !name.to_lowercase().ends_with(".json") {
            name += ".json";
        }
        base_name(&name).to_string()
    }

    /// Why it may not be saved: a title and a message.
    pub fn refusal(&self) -> Option<(&'static str, &'static str)> {
        if self.camera.is_empty() {
            return Some(("No keyframes", "Capture at least one camera position."));
        }
        (self.actors.is_empty() && self.events.is_empty())
            .then_some(("Empty cutscene", "Create/capture at least one actor or add a timed event."))
    }

    /// `_actor_definition(aid)`.
    fn definition(&self, id: &str) -> Option<Map> {
        let rec = self.seen(id)?;
        let mut props = rec.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
        props.retain(|k, _| k != "_io_connections" && !k.starts_with("_cutscene_"));
        props.insert("id", string(id));
        Some(map(vec![
            ("type", string(&Some(text(&props, "type")).filter(|t| !t.is_empty()).unwrap_or_else(|| "monster".into()))),
            ("pos", Value::vec3(floats(rec.get("pos")))),
            ("yaw", Value::Float(num(&props, "angle", 0.0))),
            ("properties", Value::Object(props)),
        ]))
    }

    /// `_build_cutscene_data()`, `see` having been called. Image events the
    /// rule refuses are left out, each told to `warn`.
    pub fn data(&self, assets: &AssetIndex, id: &str, map_file: &str, warn: &mut dyn FnMut(String)) -> Map {
        let actors = self.actors.iter().map(|a| {
            let mut row = map(vec![("id", string(&a.id)), ("name", string(&a.name))]);
            if let Some(d) = a.spawn.then(|| self.definition(&a.id)).flatten() {
                row.insert("spawn", Value::Bool(true));
                row.insert("definition", Value::Object(d));
            }
            Value::Object(row)
        });
        let objects = |rows: &[Map]| Value::Array(rows.iter().cloned().map(Value::Object).collect());
        let mut events = filter_image_events(&self.events, assets, "", warn);
        sort(&mut events);
        map(vec![
            ("version", Value::Int(2)),
            ("id", string(id)),
            ("name", string(self.shown_name("Cutscene"))),
            ("actors", Value::Array(actors.collect())),
            ("camera", objects(&self.camera)),
            ("actor_tracks", Value::Object(map(self.tracks.iter().map(|(id, rows)| (id.as_str(), objects(rows))).collect()))),
            ("events", objects(&events)),
            ("map", Value::Object(map(vec![("file", string(map_file))]))),
            (
                "settings",
                Value::Object(map(vec![
                    ("restore_actors", Value::Bool(self.restore)),
                    ("stop_on_escape", Value::Bool(self.stop_escape)),
                    ("trigger_mode", string(TRIGGERS[self.trigger].1)),
                    ("trigger_radius", Value::Float(self.radius)),
                    ("trigger_once", Value::Bool(self.once)),
                ])),
            ),
        ])
    }

    fn shown_name(&self, default: &'static str) -> &str {
        let n = self.name.trim();
        if n.is_empty() { default } else { n }
    }

    /// The LogicCamera's properties that Apply writes.
    pub fn camera_props(&self, id: &str) -> Map {
        let io = self.events.iter().filter(|e| text(e, "type") == "io").cloned().map(Value::Object).collect();
        map(vec![
            ("type", string("logic_camera")),
            ("id", string(id)),
            ("name", string(self.shown_name("Cutscene Camera"))),
            ("cutscene_file", string(&format!("cutscenes/{}", self.file_name()))),
            ("cutscene_trigger_mode", string(TRIGGERS[self.trigger].1)),
            ("cutscene_trigger_radius", Value::Float(self.radius)),
            ("cutscene_once", Value::Bool(self.once)),
            ("cutscene_restore_actors", Value::Bool(self.restore)),
            ("cutscene_stop_on_escape", Value::Bool(self.stop_escape)),
            ("cutscene_io_events", Value::Array(io)),
        ])
    }

    /// `_load_cutscene(filename)`, once its map is agreed to: the cutscene,
    /// and the records of the actors it makes, for those the map has not.
    pub fn load(data: &Map, file: &str, assets: &AssetIndex, warn: &mut dyn FnMut(String)) -> Cutscene {
        let rows = |v: Option<&Value>| -> Vec<Map> {
            v.and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_object).cloned().collect()).unwrap_or_default()
        };
        let file = base_name(file);
        let none = Map::new();
        let settings = data.get("settings").and_then(Value::as_object).unwrap_or(&none);
        let on = |k: &str| settings.get(k).is_none_or(Value::truthy);
        let trigger = settings.get("trigger_mode").map_or("manual".into(), py_str);
        let mut c = Cutscene {
            name: data.get("name").filter(|v| v.truthy()).map_or("Cutscene".into(), py_str),
            filename: file.into(),
            trigger: TRIGGERS.iter().position(|t| t.1 == trigger).unwrap_or(0),
            radius: num(settings, "trigger_radius", 180.0).clamp(1.0, 100_000.0),
            once: on("trigger_once"),
            restore: on("restore_actors"),
            stop_escape: on("stop_on_escape"),
            tracks: data
                .get("actor_tracks")
                .and_then(Value::as_object)
                .map(|t| t.iter().filter(|(_, r)| r.as_array().is_some()).map(|(k, r)| (k.to_string(), rows(Some(r)))).collect())
                .unwrap_or_default(),
            camera: rows(data.get("camera")),
            events: filter_image_events(&rows(data.get("events")), assets, file, warn),
            ..Default::default()
        };
        for row in rows(data.get("actors")) {
            let id = row.get("id").filter(|v| v.truthy()).map(py_str).unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let name = row.get("name").filter(|v| v.truthy()).map_or(id.clone(), py_str);
            let spawn = row.get("spawn").is_some_and(Value::truthy);
            if let (true, Some(d)) = (spawn, row.get("definition").and_then(Value::as_object)) {
                let mut props = d.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
                props.insert("id", string(&id));
                props.insert("angle", Value::Float(num(d, "yaw", 0.0)));
                let rec = map(vec![
                    ("type", string("monster")),
                    ("pos", Value::vec3(floats(d.get("pos")))),
                    ("properties", Value::Object(props)),
                ]);
                c.seen.push((id.clone(), rec));
            }
            c.set_actor(Actor { id, name, spawn });
        }
        c
    }
}

/// Three numbers, zeros for what is not.
fn floats(v: Option<&Value>) -> [f64; 3] {
    let a = v.and_then(Value::as_array).map_or(&[][..], |a| a);
    std::array::from_fn(|i| a.get(i).and_then(py_float_of).unwrap_or(0.0))
}

/// `_preview_pose`, with the camera's pitch and field of view: eased between
/// two keyframes, or held until a teleport's.
fn sample(rows: &[Map], at: f64) -> Option<Shot> {
    let shot = |r: &Map| Shot { pos: floats(r.get("pos")), yaw: num(r, "yaw", 0.0), pitch: num(r, "pitch", 0.0), fov: num(r, "fov", 90.0) };
    let mut sorted: Vec<&Map> = rows.iter().collect();
    sorted.sort_by(|a, b| time(a).total_cmp(&time(b)));
    let (first, last) = (sorted.first()?, sorted.last()?);
    if at <= time(first) {
        return Some(shot(first));
    }
    if at >= time(last) {
        return Some(shot(last));
    }
    let pair = sorted.windows(2).find(|p| time(p[0]) <= at && at <= time(p[1]))?;
    let (l, r) = (shot(pair[0]), shot(pair[1]));
    let (lt, rt) = (time(pair[0]), time(pair[1]));
    if pair[1].get("teleport").is_some_and(Value::truthy) {
        return Some(if at < rt { l } else { r });
    }
    let t = ((at - lt) / (rt - lt).max(1e-6)).clamp(0.0, 1.0);
    let t = t * t * (3.0 - 2.0 * t);
    let mix = |a: f64, b: f64| a + (b - a) * t;
    Some(Shot {
        pos: std::array::from_fn(|i| mix(l.pos[i], r.pos[i])),
        yaw: mix(l.yaw, r.yaw),
        pitch: mix(l.pitch, r.pitch),
        fov: mix(l.fov, r.fov),
    })
}

fn event_label(e: &Map) -> String {
    let kind = text(e, "type");
    let mut t = format!("{:.2}s \u{2014} {kind}", time(e));
    let or = |k: &str, other: String| if e.contains_key(k) { text(e, k) } else { other };
    match kind.as_str() {
        "fight" => t += &format!(" ({} vs {})", names(e, "attackers").len(), names(e, "defenders").len()),
        "message" => {
            let words: String = text(e, "text").chars().take(45).collect();
            t += &format!(" \u{2014} {}: {words}", or("line", "message".into()));
        }
        "io" => t += &format!(" \u{2014} {}.{}", or("target_name", text(e, "target_id")), or("input", text(e, "output"))),
        "image" => {
            t += &format!(" \u{2014} {} ({:.2}s, {})", text(e, "image"), num(e, "duration", 0.0), or("placement", "center".into()))
        }
        _ => {}
    }
    t
}

/// An I/O input event (`_add_io_event`).
pub fn io_event(at: f64, target_id: &str, target: &str, input: &str, parameter: &str) -> Map {
    let mut e = map(vec![
        ("time", Value::Float(at)),
        ("type", string("io")),
        ("target_id", string(target_id)),
        ("target_name", string(target)),
        ("input", string(input)),
    ]);
    if !parameter.is_empty() {
        e.insert("parameter", string(parameter));
    }
    e
}

// ---------------------------------------------------------------------------
// Images (`engine/cutscene_images.py`)
// ---------------------------------------------------------------------------

/// `_structural(path)`: the `assets/...` form of a path, by its text alone.
fn structural(path: &Value) -> Result<String, String> {
    let Value::Str(path) = path else { return Err("the image path must be text".into()) };
    let raw = path.trim();
    if raw.is_empty() {
        return Err("no image chosen".into());
    }
    if raw.chars().any(|c| (c as u32) < 32) {
        return Err("the image path holds control characters".into());
    }
    if raw.starts_with("//") || raw.starts_with("\\\\") {
        return Err("a network path is not an asset".into());
    }
    if let Some((scheme, _)) = raw.split_once(':') {
        let mut c = scheme.chars();
        let word = c.next().is_some_and(|c| c.is_ascii_alphabetic()) && c.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
        if word && scheme.len() == 1 {
            return Err("an absolute path (another drive) is not an asset".into());
        }
        if word {
            return Err("a URL is not an asset".into());
        }
    }
    let text = raw.replace('\\', "/");
    if text.starts_with('/') {
        return Err("an absolute path is not an asset; use assets/...".into());
    }
    let parts: Vec<&str> = text.split('/').collect();
    if parts.contains(&"..") {
        return Err("'..' may not climb out of assets/".into());
    }
    let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty() && *p != ".").collect();
    if parts.len() < 2 || parts[0] != "assets" {
        return Err("the image must be inside the assets/ folder".into());
    }
    let norm = parts.join("/");
    if !is_image(&norm) {
        return Err(format!("not a supported image ({})", IMAGE_SUFFIXES.join(", ")));
    }
    Ok(norm)
}

pub fn is_image(path: &str) -> bool {
    let lower = path.to_lowercase();
    IMAGE_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

/// `validate_cutscene_image`, for the project's own assets.
fn validate(path: &Value, assets: &AssetIndex) -> Result<String, String> {
    let norm = structural(path)?;
    let folder = assets.root().join("assets");
    let real = assets.root().join(&norm).canonicalize();
    if let (Ok(real), Ok(folder)) = (&real, folder.canonicalize()) {
        if !real.starts_with(folder) {
            return Err("the image resolves outside the assets/ folder".into());
        }
    }
    if assets.exists(&norm) { Ok(norm) } else { Err(format!("'{norm}' is not in the assets/ folder")) }
}

/// `normalise_image_event(event)`, or why it is refused.
pub fn image_event(event: &Map, assets: &AssetIndex) -> Result<Map, String> {
    let image = validate(event.get("image").unwrap_or(&Value::Null), assets)?;
    let number = |k: &str, d: f64| Some(num(event, k, d)).filter(|v| v.is_finite()).unwrap_or(d);
    let duration = number("duration", 3.0).max(0.05);
    let (mut fade_in, mut fade_out) = (number("fade_in", 0.0).max(0.0), number("fade_out", 0.0).max(0.0));
    if fade_in + fade_out > duration {
        let scale = duration / (fade_in + fade_out);
        (fade_in, fade_out) = (fade_in * scale, fade_out * scale);
    }
    let placement = event.get("placement").filter(|v| v.truthy()).map_or("center".into(), py_str).trim().to_lowercase();
    let placement = if PLACEMENTS.contains(&placement.as_str()) { placement } else { "center".into() };
    let r4 = |v: f64| Value::Float(fio_geometry::py::py_round(v, 4));
    Ok(map(vec![
        ("time", Value::Float(number("time", 0.0).max(0.0))),
        ("type", string("image")),
        ("image", string(&image)),
        ("duration", r4(duration)),
        ("fade_in", r4(fade_in)),
        ("fade_out", r4(fade_out)),
        ("placement", string(&placement)),
        ("size", r4(number("size", 0.5).clamp(0.05, 1.0))),
    ]))
}

/// `filter_image_events`: image events made canonical, those refused left
/// out with a word to `warn`.
fn filter_image_events(events: &[Map], assets: &AssetIndex, source: &str, warn: &mut dyn FnMut(String)) -> Vec<Map> {
    let mut kept = Vec::new();
    for e in events {
        if text(e, "type") != "image" {
            kept.push(e.clone());
            continue;
        }
        match image_event(e, assets) {
            Ok(e) => kept.push(e),
            Err(why) => {
                let place = if source.is_empty() { String::new() } else { format!(" in '{source}'") };
                warn(format!("dropped image event{place} ({}): {why}", py_repr(e.get("image").unwrap_or(&Value::Null))));
            }
        }
    }
    kept
}

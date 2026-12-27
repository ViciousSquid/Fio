//! What the open map holds and what is wrong with it, as data: Debug >
//! Project Overview (`editor/project_overview.py`), Debug > Validate All
//! Connections (`MainWindow.validate_io_connections` over
//! `io_system.validate_all_scene_connections`) and Tools > HD Readiness
//! Report (`editor/hd_readiness.py`). The windows are `map_reports_ui.rs`;
//! `tests/map_reports.rs` holds these to Python's own answers.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use fio_entities::class::Registry;
use fio_json::{Map, Value};
use fio_logic::connection::OutputConnection;
use fio_logic::groups::{self, GROUP_KEY};
use fio_logic::index::{validate_connection, ResolvedTarget, PROBLEM_MISSING_TARGET};
use fio_logic::pystr::py_str;
use fio_logic::registry::IoDef;
use fio_sim::entity_rows::{class_of, isa};
use fio_world::{ObjectRef, World};

use crate::hd_material;
use crate::logic_graph::{connections_of, gui_io, io_type_of, name_of, registry, text_of};
use crate::local_time::{local, LocalTime};

// ---------------------------------------------------------------------------
// Project Overview
// ---------------------------------------------------------------------------

/// `collect_project_stats`: the map, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Overview {
    pub brushes: usize,
    pub things: usize,
    pub movers: usize,
    pub triggers: usize,
    pub portals: usize,
    pub lights: usize,
    pub dynamic_lights: usize,
    pub models: usize,
    pub monsters: usize,
    pub connections: usize,
}

fn on(p: &Map, key: &str) -> bool {
    p.get(key).is_some_and(Value::truthy)
}

impl Overview {
    pub fn of(w: &World, classes: &Registry) -> Overview {
        let mut o = Overview { brushes: w.brushes.len(), things: w.things.len(), ..Default::default() };
        for (r, b) in w.brushes.records.iter().enumerate() {
            // A door is a mover: the same animation and inputs, with a lock.
            o.movers += usize::from(on(b, "is_mover") || on(b, "is_door"));
            o.triggers += usize::from(on(b, "is_trigger"));
            o.connections += connections_of(w, ObjectRef::Brush(w.brushes.handle(r))).len();
        }
        for (r, p) in w.things.props.iter().enumerate() {
            // By class: a decal that glows is lit as a light, but is not one.
            let class = class_of(classes, &w.things.kind[r], p);
            if class.is(isa::LIGHT) {
                o.lights += 1;
                // The ones that cost: a depth cube map each.
                o.dynamic_lights += usize::from(match p.get("casts_shadows") {
                    Some(Value::Str(s)) => ["1", "true", "yes", "on"].contains(&s.trim().to_lowercase().as_str()),
                    v => v.is_some_and(Value::truthy),
                });
            }
            o.models += usize::from(class.is(isa::PROP) && p.get("render_mode").is_some_and(|v| py_str(v).to_lowercase() == "model"));
            o.monsters += usize::from(class.is(isa::MONSTER));
            o.portals += usize::from(class.is(isa::PORTAL));
            o.connections += w.things.io[r].len();
        }
        o
    }

    /// `OVERVIEW_ROWS`: the lines in order, each block apart from the last.
    pub fn blocks(&self) -> [Vec<(&'static str, usize)>; 4] {
        [
            vec![("Brushes", self.brushes), ("Things", self.things)],
            vec![("Movers", self.movers), ("Triggers", self.triggers), ("Portals", self.portals)],
            vec![("Lights", self.lights), ("Dynamic lights", self.dynamic_lights), ("Models", self.models), ("Monsters", self.monsters)],
            vec![("I/O connections", self.connections)],
        ]
    }
}

/// `%d %b %Y, %H:%M`.
fn pretty(t: &LocalTime) -> String {
    // `slot()` is the same with two spaces for the comma.
    t.slot().replacen("  ", ", ", 1)
}

/// `_pretty(iso_text)`: an ISO date and time readable, anything else as it
/// is written.
pub fn pretty_iso(text: &str) -> String {
    let b = text.as_bytes();
    let num = |a: usize, z: usize| text.get(a..z).filter(|s| s.bytes().all(|c| c.is_ascii_digit())).and_then(|s| s.parse::<u32>().ok());
    let parse = || {
        let date = (b.get(4) == Some(&b'-') && b.get(7) == Some(&b'-')).then_some(())?;
        let _ = date;
        let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
        let (hour, minute) = if b.len() == 10 {
            (0, 0)
        } else {
            let rest = text.get(16..)?;
            let ok = rest.is_empty() || rest.starts_with([':', '+', '-', 'Z']);
            (ok && b.get(13) == Some(&b':')).then_some((num(11, 13)?, num(14, 16)?))?
        };
        let known = (1..=12).contains(&month) && (1..=31).contains(&day) && hour < 24 && minute < 60;
        known.then_some(LocalTime { year: year as i32, month, day, hour, minute, second: 0 })
    };
    parse().map_or_else(|| text.to_string(), |t| pretty(&t))
}

/// `_collect_timestamps`: `(created, modified)` as shown.
pub fn timestamps(w: &World, file: Option<&Path>) -> (String, String) {
    let unsaved = || "not saved yet".to_string();
    let written = w.level_value("created").filter(|v| v.truthy()).map(|v| pretty_iso(&py_str(v)));
    let meta = file.and_then(|f| std::fs::metadata(f).ok());
    let modified = meta.as_ref().and_then(|m| m.modified().ok()).map(|t| pretty(&local(t)));
    let born = meta.map(|m| m.created().map_or_else(|_| "unknown".into(), |t| pretty(&local(t))));
    (written.or(born).unwrap_or_else(unsaved), modified.unwrap_or_else(unsaved))
}

// ---------------------------------------------------------------------------
// Validate All Connections
// ---------------------------------------------------------------------------

/// One problem: the entity it is on, the output or link it is about.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub object: ObjectRef,
    /// The object's name ("?" for none).
    pub name: String,
    /// The connection's output; a PathNode's `next_node`.
    pub what: String,
    pub code: &'static str,
    pub message: String,
}

pub const MISSING_PATH_NODE: &str = "missing_pathnode_target";
/// A name in a Player Start's Game keys that gives the game nothing.
pub const INVALID_GAME_KEY: &str = "invalid_game_key";
pub const INVALID_PATH_NODE: &str = "invalid_pathnode_target";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Validation {
    /// I/O connections and PathNode links looked at.
    pub total: usize,
    /// Broken references first (`ordered`), each kind in scene order.
    pub problems: Vec<Problem>,
}

/// The scene by id, by name and by group, read once: each connection then
/// costs a look-up (Python and the I/O tab search the scene per target).
struct Names<'a> {
    w: &'a World,
    by_name: HashMap<&'a str, ObjectRef>,
    path_nodes: HashMap<&'a str, ObjectRef>,
    visgroups: Vec<groups::Visgroup>,
    brush_groups: HashMap<String, Vec<ObjectRef>>,
}

fn is_path_node(p: &Map) -> bool {
    p.get("type").is_some_and(|v| py_str(v).replace('_', "").to_lowercase() == "pathnode")
}

fn objects(w: &World) -> impl Iterator<Item = (ObjectRef, &Map)> {
    let brushes = w.brushes.records.iter().enumerate().map(|(r, m)| (ObjectRef::Brush(w.brushes.handle(r)), m));
    brushes.chain(w.things.props.iter().enumerate().map(|(r, m)| (ObjectRef::Thing(w.things.handle(r)), m)))
}

impl<'a> Names<'a> {
    fn of(w: &'a World) -> Names<'a> {
        let mut n = Names {
            w,
            by_name: HashMap::new(),
            path_nodes: HashMap::new(),
            visgroups: w.level_value("visgroups").map(groups::visgroups_from_json).unwrap_or_default(),
            brush_groups: HashMap::new(),
        };
        for (o, p) in objects(w) {
            if let Some(Value::Str(name)) = p.get("name").filter(|v| v.truthy()) {
                // Of two of one name the first is meant, as when it fires.
                n.by_name.entry(name).or_insert(o);
                if matches!(o, ObjectRef::Thing(_)) && is_path_node(p) {
                    n.path_nodes.entry(name).or_insert(o);
                }
            }
            if let Some(v) = p.get(GROUP_KEY).filter(|v| v.truthy()) {
                let group = py_str(v).trim().to_string();
                if !group.is_empty() {
                    n.brush_groups.entry(group).or_default().push(o);
                }
            }
        }
        n
    }

    fn group(&self, name: String, ids: impl Iterator<Item = ObjectRef>) -> ResolvedTarget {
        ResolvedTarget::Group { name, member_types: ids.map(|o| io_type_of(self.w, o)).collect() }
    }

    fn members<'b>(&'b self, g: &'b groups::Visgroup) -> impl Iterator<Item = ObjectRef> + 'b {
        g.ids.iter().filter_map(|i| self.w.lookup_id(i))
    }

    /// As a connection finds its target when it fires: entity id, group id,
    /// entity name, group name.
    fn target(&self, c: &OutputConnection) -> ResolvedTarget {
        let entity = |o: ObjectRef| ResolvedTarget::Entity {
            io_type: io_type_of(self.w, o),
            own_inputs: gui_io(self.w, o).0.iter().map(|n| IoDef::new(n, "", "")).collect(),
        };
        if !c.target_id.is_empty() {
            if let Some(o) = self.w.lookup_id(&c.target_id) {
                return entity(o);
            }
            if let Some(g) = self.visgroups.iter().find(|g| g.id == c.target_id) {
                return self.group(g.name.clone(), self.members(g));
            }
        }
        if let Some(&o) = self.by_name.get(c.target_name.as_str()) {
            return entity(o);
        }
        let name = c.target_name.trim();
        let grouped = self.brush_groups.get(name);
        let mut named = self.visgroups.iter().filter(|g| !name.is_empty() && g.name == name).peekable();
        if grouped.is_none() && named.peek().is_none() {
            return ResolvedTarget::Missing;
        }
        let of_visgroups: Vec<ObjectRef> = named.flat_map(|g| self.members(g)).collect();
        self.group(c.target_name.clone(), of_visgroups.into_iter().chain(grouped.into_iter().flatten().copied()))
    }
}

/// `validate_all_scene_connections`: every I/O connection, then every
/// PathNode's `next_node`.
pub fn validate(w: &World) -> Validation {
    let names = Names::of(w);
    let mut out = Validation::default();
    let shown = |o| Some(name_of(w, o)).filter(|n| !n.is_empty()).unwrap_or_else(|| "?".into());
    for (o, _) in objects(w) {
        let connections = connections_of(w, o);
        if connections.is_empty() {
            continue;
        }
        out.total += connections.len();
        let source_type = io_type_of(w, o);
        let own: Vec<IoDef> = gui_io(w, o).1.iter().map(|n| IoDef::new(n, "", "")).collect();
        for conn in &connections {
            let Ok(c) = OutputConnection::from_value(conn) else { continue };
            for (code, message) in validate_connection(registry(), &c, Some(&source_type), &own, &names.target(&c)) {
                out.problems.push(Problem { object: o, name: shown(o), what: c.output_name.clone(), code, message });
            }
        }
    }
    for (r, p) in w.things.props.iter().enumerate().filter(|(_, p)| is_path_node(p)) {
        let next = text_of(p, "next_node");
        if next.is_empty() {
            continue; // a dead end is legitimate
        }
        out.total += 1;
        let problem = if names.path_nodes.contains_key(next.as_str()) {
            continue;
        } else if names.by_name.contains_key(next.as_str()) {
            (INVALID_PATH_NODE, format!("points to '{next}', which is not a PathNode."))
        } else {
            (MISSING_PATH_NODE, format!("points to missing PathNode '{next}'."))
        };
        let object = ObjectRef::Thing(w.things.handle(r));
        out.problems.push(Problem { object, name: shown(object), what: next, code: problem.0, message: problem.1 });
    }
    // The keys the map gives its game: a name that is no key, or stays Fio's.
    let giver = fio_sim::session::pick_start(w).map(|s| s.row);
    for (r, p) in w.things.props.iter().enumerate().filter(|(r, _)| &*w.things.kind[*r] == "playerstart") {
        let text = fio_sim::game_keys::text_of(p);
        let mut wrong = fio_sim::game_keys::GameKeys::read(text).wrong;
        if giver != Some(r) && !text.trim().is_empty() {
            wrong.push("does nothing: only the primary Player Start's Game keys are used.".into());
        }
        let is = |place| p.get(&fio_sim::character::key(place)).and_then(Value::as_str);
        for text in [0, 1].into_iter().filter_map(is) {
            if let Err(word) = fio_sim::character::Character::read(text) {
                wrong.push(format!("'{word}' is no character: Marine, Brute, Hazmat, Red flyer, Blue flyer or Flyer."));
            }
        }
        let object = ObjectRef::Thing(w.things.handle(r));
        for message in wrong {
            out.total += 1;
            out.problems.push(Problem { object, name: shown(object), what: "Player Start".into(), code: INVALID_GAME_KEY, message });
        }
    }
    // A reference to nothing is a broken map; an unknown input is mostly a
    // typo in a sound one.
    out.problems.sort_by_key(|p| p.code != PROBLEM_MISSING_TARGET);
    out
}

// ---------------------------------------------------------------------------
// HD Readiness Report
// ---------------------------------------------------------------------------

/// How a texture gets its material maps (`material_maps.status`, and
/// `missing`), in the report's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// Nothing beside it: maps are made from its picture at the load
    /// (`hd_material::Found::Made`).
    Runtime,
    Missing,
    Generated,
    HandMade,
    Tool,
    NotSurface,
}

impl Status {
    pub const ALL: [Status; 6] =
        [Status::Runtime, Status::Missing, Status::Generated, Status::HandMade, Status::Tool, Status::NotSurface];

    pub fn label(self) -> &'static str {
        match self {
            Status::Runtime => "No maps (drawn flat)",
            Status::Missing => "Texture not found",
            Status::Generated => "Generated maps (committed)",
            Status::HandMade => "Hand-made maps",
            Status::Tool => "Tool texture (flat)",
            Status::NotSurface => "Not a surface (no maps)",
        }
    }

    /// Python's word for it, as the fixtures have it.
    pub fn key(self) -> &'static str {
        match self {
            Status::Runtime => "runtime",
            Status::Missing => "missing",
            Status::Generated => "generated",
            Status::HandMade => "hand-made",
            Status::Tool => "tool",
            Status::NotSurface => "none",
        }
    }
}

/// `(texture under assets/textures, status, what uses it)`.
pub type TextureRow = (String, Status, Vec<&'static str>);

/// `map_textures`: every texture the map uses, with what uses it.
pub fn map_textures(w: &World) -> BTreeMap<String, Vec<&'static str>> {
    let mut used: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    let mut add = |name: String, by| {
        let uses = used.entry(name).or_default();
        if !uses.contains(&by) {
            uses.push(by);
        }
    };
    for b in &w.brushes.records {
        let faces = b.get("textures").and_then(Value::as_object);
        for name in faces.into_iter().flat_map(|t| t.iter()).filter_map(|(_, v)| v.as_str()) {
            if !name.is_empty() {
                add(name.replace('\\', "/"), "brush");
            }
        }
    }
    for p in w.things.props.iter().filter(|p| p.get("type").and_then(Value::as_str) == Some("decal")) {
        if let Some(name) = p.get("texture").and_then(Value::as_str).filter(|n| !n.is_empty()) {
            add(format!("decals/{}", name.replace('\\', "/")), "decal");
        }
    }
    let terrains = fio_sim::terrain::records(w);
    if terrains.iter().any(|t| t.get("enabled").is_none_or(Value::truthy)) {
        for name in crate::terrain::LAYERS {
            add(name.to_string(), "terrain");
        }
    }
    used
}

/// `material_maps.status` of `name`, or [`Status::Missing`].
fn status(assets: &mut fio_sim::assets::Assets, name: &str) -> Status {
    if hd_material::is_tool_texture(name) {
        return Status::Tool;
    }
    let path = format!("assets/textures/{name}");
    if !assets.exists(&path) {
        return Status::Missing;
    }
    let base = hd_material::splitext(&path).0;
    let sidecar = format!("{base}{}", hd_material::SIDECAR_SUFFIX);
    if !hd_material::is_surface_texture(name, || assets.exists(&sidecar)) {
        return Status::NotSurface;
    }
    let mut beside = |suffix: &str| hd_material::COMPANION_EXTENSIONS.iter().any(|e| assets.exists(&format!("{base}{suffix}{e}")));
    if !(beside("_n") || beside("_m")) {
        return Status::Runtime;
    }
    let values = assets.bytes(&sidecar).and_then(|b| fio_json::parse_bytes(&b).ok());
    match values.as_ref().and_then(|v| v.get("generated")) {
        Some(Value::Object(_)) => Status::Generated,
        _ => Status::HandMade,
    }
}

/// `texture_report`: what most wants attention first.
pub fn readiness(w: &World, root: &Path) -> Vec<TextureRow> {
    let mut assets = fio_sim::assets::Assets::new(root);
    let mut rows: Vec<TextureRow> =
        map_textures(w).into_iter().map(|(name, uses)| (status(&mut assets, &name), name, uses)).map(|(s, n, u)| (n, s, u)).collect();
    rows.sort_by_cached_key(|(name, s, _)| (*s, name.to_lowercase()));
    rows
}

/// The report's opening line: how many of each.
pub fn readiness_summary(rows: &[TextureRow]) -> String {
    let parts: Vec<String> = Status::ALL
        .iter()
        .filter_map(|s| {
            let n = rows.iter().filter(|r| r.1 == *s).count();
            (n > 0).then(|| format!("{n} {}", s.label().to_lowercase()))
        })
        .collect();
    if parts.is_empty() {
        "the map uses no textures".into()
    } else {
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_as_the_overview_writes_them() {
        assert_eq!(pretty_iso("2026-01-09T14:02:03"), "09 Jan 2026, 14:02");
        assert_eq!(pretty_iso("2026-01-09"), "09 Jan 2026, 00:00");
        assert_eq!(pretty_iso("yesterday"), "yesterday");
        assert_eq!(pretty_iso("2026-13-09T14:02:03"), "2026-13-09T14:02:03");
    }
}

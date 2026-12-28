//! Editor view filters, GtkRadiant style (`engine/view_filters.py`): which
//! kinds of object the editor shows.
//!
//! Every brush and entity belongs to exactly one filter group, derived from
//! the same classification the dense tables make (`_brush_class_bits`,
//! `_entity_class_bits`). Turning a group off hides its members in the 3D
//! view, the 2D views and picking, without touching the map. Filters apply
//! while editing only; Play shows the world as it is.
//!
//! Three filters are the native editor's own, not Python's:
//!
//! * **Tool brushes** ([`group::TOOLS`]): would-be world brushes with clip,
//!   trigger or GUI on any face, or nodraw on every face. A trigger, mover,
//!   water, glass or fog brush stays in its own group.
//! * **Nodraw** ([`group::NODRAW`]): a face filter. Off, the 3D view drops
//!   every nodraw face, whatever brush it is on; the renderer does it from
//!   the face's bit (`mapview::FACE_NODRAW`), as Python's renderer drops
//!   nodraw faces in Play, so the mesh is not rebuilt. A brush with nothing
//!   but nodraw faces then has nothing left to show and is hidden in every
//!   view and from picking.
//!
//! * **Sections** ([`group::SECTIONS`]): the section boxes themselves. What
//!   is in one is hidden by its switch ([`crate::sections`]).
//!
//! A group is derived once per object per edit (when its scene item is
//! re-derived); a filter change only re-tests the cached groups against the
//! mask, so nothing is re-solved.

use fio_geometry::kinds::is_water_brush;
use fio_json::{Map, Value};
use fio_sim::entity_rows::{ClassFacts, ENT_EDITOR_MODEL, ENT_EFFECT, ENT_HAS_MODEL, ENT_LIGHT, ENT_MONSTER, ENT_PATH_NODE, ENT_PORTAL, ENT_PROP};

/// `(key, menu label)` in menu order (`view_filters.FILTERS`, plus
/// [`group::TOOLS`] and [`group::NODRAW`] after World brushes, and
/// [`group::SECTIONS`] after Gravity volumes).
pub const FILTERS: [(&str, &str); 21] = [
    ("world", "World brushes"),
    ("tools", "Tool brushes"),
    ("nodraw", "Nodraw"),
    ("movers", "Movers & doors"),
    ("triggers", "Triggers"),
    ("gravity", "Gravity volumes"),
    ("sections", "Sections"),
    ("water", "Water"),
    ("glass", "Glass"),
    ("fog", "Fog"),
    ("terrain", "Terrain"),
    ("lights", "Lights"),
    ("pathnodes", "Path nodes"),
    ("monsters", "Monsters"),
    ("props", "Props & models"),
    ("effects", "Effects"),
    ("portals", "Portals"),
    ("logic", "Logic entities"),
    ("sounds", "Speakers"),
    ("player", "Player starts"),
    ("entities", "Other entities"),
];

/// Group indices into [`FILTERS`].
pub mod group {
    pub const WORLD: u8 = 0;
    /// The native editor's own: world brushes with a tool texture.
    pub const TOOLS: u8 = 1;
    /// The native editor's own, and a face filter: no object is in it.
    /// Off, the 3D view drops every nodraw face (the renderer's
    /// `FACE_NODRAW`), and a brush with nothing but nodraw faces is hidden
    /// everywhere.
    pub const NODRAW: u8 = 2;
    pub const MOVERS: u8 = 3;
    pub const TRIGGERS: u8 = 4;
    pub const GRAVITY: u8 = 5;
    /// The native editor's own: the section boxes themselves, not what is in
    /// them (the Sections tab hides that).
    pub const SECTIONS: u8 = 6;
    pub const WATER: u8 = 7;
    pub const GLASS: u8 = 8;
    pub const FOG: u8 = 9;
    pub const TERRAIN: u8 = 10;
    pub const LIGHTS: u8 = 11;
    pub const PATHNODES: u8 = 12;
    pub const MONSTERS: u8 = 13;
    pub const PROPS: u8 = 14;
    pub const EFFECTS: u8 = 15;
    pub const PORTALS: u8 = 16;
    pub const LOGIC: u8 = 17;
    pub const SOUNDS: u8 = 18;
    pub const PLAYER: u8 = 19;
    pub const ENTITIES: u8 = 20;
}

/// The index of filter `key`.
pub fn key_index(key: &str) -> Option<u8> {
    FILTERS.iter().position(|(k, _)| *k == key).map(|i| i as u8)
}

const LOGIC_CLASSES: [&str; 10] = [
    "LogicRelay",
    "LogicGate",
    "LogicTimer",
    "LogicCommand",
    "LogicCamera",
    "LogicSpawner",
    "LogicState",
    "LogicDice",
    "LogicSwap",
    "LevelChanger",
];

fn truthy(rec: &Map, key: &str) -> bool {
    rec.get(key).is_some_and(Value::truthy)
}

/// `brush_group(_brush_class_bits(brush))`.
pub fn brush_group(rec: &Map) -> u8 {
    use group::*;
    if fio_geometry::kinds::is_section(rec) {
        return SECTIONS;
    }
    let shader = rec.get("shader").and_then(Value::as_str);
    // The class-bits elif chain: one of these at most.
    let (mut gravity, mut trigger, mut water, mut fog, mut glass) = (false, false, false, false, false);
    if truthy(rec, "is_gravity_volume") {
        gravity = true;
        trigger = true;
    } else if is_water_brush(rec) {
        water = true;
    } else if truthy(rec, "is_fog") || shader == Some("Fog") {
        fog = true;
    } else if shader == Some("Glass") {
        glass = true;
    } else if shader == Some("Glow") && !truthy(rec, "glow_off") {
        // Glowing: no filter group of its own.
    } else if truthy(rec, "is_trigger") {
        trigger = true;
    }
    let dynamic = truthy(rec, "is_mover") || truthy(rec, "is_door") || truthy(rec, "is_physics");
    if gravity {
        GRAVITY
    } else if trigger {
        TRIGGERS
    } else if dynamic {
        MOVERS
    } else if water {
        WATER
    } else if glass {
        GLASS
    } else if fog {
        FOG
    } else if has_tool_texture(rec) {
        TOOLS
    } else {
        WORLD
    }
}

/// The tool textures that make a brush a tool brush on any face (by file
/// stem). Nodraw counts only on every face: a wall with a few nodraw faces
/// is a wall, and Filter > Nodraw hides those faces.
const TOOL_STEMS: [&str; 3] = ["clip", "trigger", "gui"];

/// Whether `rec` is a tool brush: clip, trigger or GUI on any face, or
/// nodraw on every face.
pub fn has_tool_texture(rec: &Map) -> bool {
    let faces = fio_geometry::faces::face_textures(rec);
    let stems: Vec<String> = faces.iter().map(|t| fio_geometry::faces::texture_stem(t)).collect();
    stems.iter().any(|s| TOOL_STEMS.contains(&s.as_str()))
        || fio_geometry::faces::solid_tool_kind(rec) == Some("nodraw")
}

/// `entity_group(thing)`, from its class and `_entity_class_bits`.
pub fn entity_group(class: &ClassFacts, bits: u16) -> u8 {
    use group::*;
    if bits & ENT_EFFECT != 0 {
        return EFFECTS;
    }
    if bits & ENT_PORTAL != 0 {
        return PORTALS;
    }
    if bits & ENT_PATH_NODE != 0 {
        return PATHNODES;
    }
    if bits & ENT_MONSTER != 0 {
        return MONSTERS;
    }
    let name = &*class.name;
    // An emissive decal is in the light list; it is still a decal.
    if bits & ENT_LIGHT != 0 && name != "Decal" {
        return LIGHTS;
    }
    // A private editor model (the spawn sign) is presentation, not a prop.
    if bits & (ENT_PROP | ENT_HAS_MODEL) != 0 && bits & ENT_EDITOR_MODEL == 0 {
        return PROPS;
    }
    match name {
        "Trigger" => TRIGGERS,
        "Speaker" => SOUNDS,
        "PlayerStart" => PLAYER,
        n if LOGIC_CLASSES.contains(&n) => LOGIC,
        _ => ENTITIES,
    }
}

/// `Visgroup`: a user visgroup -- a stable id (the UUID an I/O connection
/// targeting the group stores), a name, whether it shows, and its members'
/// ids.
#[derive(Clone, Debug, PartialEq)]
pub struct Visgroup {
    pub id: String,
    pub name: String,
    pub visible: bool,
    pub ids: std::collections::BTreeSet<String>,
}

impl Visgroup {
    /// `Visgroup(name, ids, visible, group_id)`: a new UUID when it has none.
    pub fn new(name: &str, ids: impl IntoIterator<Item = String>, visible: bool, group_id: Option<String>) -> Visgroup {
        use fio_format::UuidSource;
        Visgroup {
            id: group_id.filter(|g| !g.is_empty()).unwrap_or_else(|| fio_format::OsUuids.uuid4()),
            name: name.to_string(),
            visible,
            ids: ids.into_iter().filter(|i| !i.is_empty()).collect(),
        }
    }

    /// `to_data()`, the ids sorted; `live`: only those still in the map.
    pub fn to_data(&self, live: Option<&std::collections::HashSet<&str>>) -> Value {
        let mut m = Map::new();
        m.insert("id", Value::Str(self.id.clone()));
        m.insert("name", Value::Str(self.name.clone()));
        m.insert("visible", Value::Bool(self.visible));
        let ids = self.ids.iter().filter(|i| live.is_none_or(|l| l.contains(i.as_str())));
        m.insert("ids", Value::Array(ids.map(|i| Value::Str(i.clone())).collect()));
        Value::Object(m)
    }
}

/// `Cordon`: a box; while enabled, only what reaches into it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Cordon {
    pub enabled: bool,
    pub lo: [f64; 3],
    pub hi: [f64; 3],
}

impl Default for Cordon {
    fn default() -> Cordon {
        Cordon { enabled: false, lo: [-512.0; 3], hi: [512.0; 3] }
    }
}

impl Cordon {
    /// `Cordon._ordered(lo, hi)`.
    pub fn ordered(lo: [f64; 3], hi: [f64; 3]) -> ([f64; 3], [f64; 3]) {
        (std::array::from_fn(|i| lo[i].min(hi[i])), std::array::from_fn(|i| lo[i].max(hi[i])))
    }

    pub fn contains_point(&self, p: [f64; 3]) -> bool {
        (0..3).all(|i| self.lo[i] <= p[i] && p[i] <= self.hi[i])
    }

    pub fn touches_box(&self, lo: [f64; 3], hi: [f64; 3]) -> bool {
        (0..3).all(|i| hi[i] >= self.lo[i] && lo[i] <= self.hi[i])
    }

    pub fn to_data(&self) -> Value {
        let mut m = Map::new();
        m.insert("enabled", Value::Bool(self.enabled));
        m.insert("min", Value::Array(self.lo.iter().map(|v| Value::Float(*v)).collect()));
        m.insert("max", Value::Array(self.hi.iter().map(|v| Value::Float(*v)).collect()));
        Value::Object(m)
    }

    /// `Cordon(cordon.get('enabled'), cordon.get('min'), cordon.get('max'))`,
    /// the default when they do not read.
    pub fn from_data(v: Option<&Value>) -> Cordon {
        let Some(m) = v.and_then(Value::as_object) else { return Cordon::default() };
        let corner = |k: &str, d: f64| -> Option<[f64; 3]> {
            match m.get(k) {
                None => Some([d; 3]),
                Some(Value::Array(a)) if a.len() == 3 => {
                    let mut out = [0.0; 3];
                    for (o, v) in out.iter_mut().zip(a) {
                        *o = match v {
                            Value::Int(i) => *i as f64,
                            Value::Float(f) => *f,
                            Value::Bool(b) => *b as i64 as f64,
                            Value::Str(t) => t.trim().parse().ok()?,
                            _ => return None,
                        };
                    }
                    Some(out)
                }
                _ => None,
            }
        };
        match (corner("min", -512.0), corner("max", 512.0)) {
            (Some(lo), Some(hi)) => {
                let (lo, hi) = Cordon::ordered(lo, hi);
                Cordon { enabled: m.get("enabled").is_some_and(Value::truthy), lo, hi }
            }
            _ => Cordon::default(),
        }
    }
}

/// What the editor's views leave out: filter groups, user visgroups and the
/// cordon (`engine.view_filters.ViewFilters`). Everything shows by default;
/// `version` changes on every change, so caches can tell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewFilters {
    hidden: u32,
    pub version: u64,
    /// Changes on every change the map saves (visgroups, the cordon), so the
    /// app knows to write them back.
    pub level_version: u64,
    /// User visgroups, in the order they are listed.
    pub visgroups: Vec<Visgroup>,
    pub cordon: Cordon,
    /// Ids of every member of a hidden visgroup.
    hidden_ids: std::collections::HashSet<String>,
    /// Isolate: what was in the map and not selected as it was turned on.
    /// Never saved.
    apart: Option<std::collections::HashSet<String>>,
}

impl ViewFilters {
    /// The hidden groups as a bit mask (bit `i` = group `i`).
    pub fn mask(&self) -> u32 {
        // (A terrain is not in the selection.)
        self.hidden | if self.apart.is_some() { 1 << group::TERRAIN } else { 0 }
    }

    /// Whether anything is filtered out.
    pub fn active(&self) -> bool {
        self.mask() != 0 || !self.hidden_ids.is_empty() || self.cordon.enabled
    }

    // -- user visgroups ---------------------------------------------------

    fn changed(&mut self) {
        self.gather();
        self.level_version += 1;
    }

    fn gather(&mut self) {
        let groups = self.visgroups.iter().filter(|g| !g.visible).flat_map(|g| &g.ids);
        self.hidden_ids = groups.chain(self.apart.iter().flatten()).cloned().collect();
        self.version += 1;
    }

    // -- Isolate ------------------------------------------------------------

    /// Leave `ids` out of the editor's views as well, or (`None`) no longer.
    /// The map does not change.
    pub fn isolate(&mut self, ids: Option<std::collections::HashSet<String>>) {
        if ids != self.apart {
            self.apart = ids;
            self.gather();
        }
    }

    pub fn isolating(&self) -> bool {
        self.apart.is_some()
    }

    /// The ids of every member of a hidden visgroup.
    pub fn hidden_ids(&self) -> &std::collections::HashSet<String> {
        &self.hidden_ids
    }

    /// `add_visgroup(name, objects)`: a new, shown group of these ids;
    /// its index.
    pub fn add_visgroup(&mut self, name: &str, ids: impl IntoIterator<Item = String>) -> usize {
        self.push_visgroup(Visgroup::new(name, ids, true, None));
        self.visgroups.len() - 1
    }

    pub fn push_visgroup(&mut self, group: Visgroup) {
        self.visgroups.push(group);
        self.changed();
    }

    pub fn remove_visgroup(&mut self, i: usize) {
        if i < self.visgroups.len() {
            self.visgroups.remove(i);
            self.changed();
        }
    }

    /// `rename_visgroup`: a blank name keeps the old one.
    pub fn rename_visgroup(&mut self, i: usize, name: &str) {
        if let Some(g) = self.visgroups.get_mut(i) {
            let name = name.trim();
            if !name.is_empty() {
                g.name = name.to_string();
            }
            self.version += 1;
            self.level_version += 1;
        }
    }

    pub fn set_visgroup_visible(&mut self, i: usize, visible: bool) {
        if let Some(g) = self.visgroups.get_mut(i) {
            if g.visible != visible {
                g.visible = visible;
                self.changed();
            }
        }
    }

    pub fn add_to_visgroup(&mut self, i: usize, ids: impl IntoIterator<Item = String>) {
        if let Some(g) = self.visgroups.get_mut(i) {
            g.ids.extend(ids.into_iter().filter(|i| !i.is_empty()));
            self.changed();
        }
    }

    pub fn remove_from_visgroup(&mut self, i: usize, ids: impl IntoIterator<Item = String>) {
        if let Some(g) = self.visgroups.get_mut(i) {
            for id in ids {
                g.ids.remove(&id);
            }
            self.changed();
        }
    }

    /// `visgroup_by_id(group_id)`.
    pub fn visgroup_by_id(&self, group_id: &str) -> Option<usize> {
        self.visgroups.iter().position(|g| !group_id.is_empty() && g.id == group_id)
    }

    /// `visgroups_of(obj)`: the groups holding this id.
    pub fn visgroups_of(&self, id: &str) -> Vec<usize> {
        (0..self.visgroups.len()).filter(|&i| !id.is_empty() && self.visgroups[i].ids.contains(id)).collect()
    }

    // -- the cordon -------------------------------------------------------

    /// `set_cordon(enabled, lo, hi)`.
    pub fn set_cordon(&mut self, enabled: Option<bool>, lo: Option<[f64; 3]>, hi: Option<[f64; 3]>) {
        if let Some(e) = enabled {
            self.cordon.enabled = e;
        }
        if lo.is_some() || hi.is_some() {
            let (l, h) = Cordon::ordered(lo.unwrap_or(self.cordon.lo), hi.unwrap_or(self.cordon.hi));
            self.cordon.lo = l;
            self.cordon.hi = h;
        }
        self.version += 1;
        self.level_version += 1;
    }

    /// The cordon's box while it is on.
    pub fn cordon_box(&self) -> Option<([f64; 3], [f64; 3])> {
        self.cordon.enabled.then_some((self.cordon.lo, self.cordon.hi))
    }

    // -- saved with the map -----------------------------------------------

    /// Whether the map saves them (`if filters.visgroups or
    /// filters.cordon.enabled`).
    pub fn used(&self) -> bool {
        !self.visgroups.is_empty() || self.cordon.enabled
    }

    /// `to_level_data(live_ids)`: `(visgroups, cordon)`; ids of deleted
    /// objects are dropped when `live` is given.
    pub fn to_level_data(&self, live: Option<&std::collections::HashSet<&str>>) -> (Value, Value) {
        (Value::Array(self.visgroups.iter().map(|g| g.to_data(live)).collect()), self.cordon.to_data())
    }

    /// `load_level_data(level)`: a map's visgroups (those with a name; one
    /// with no id gets one now) and cordon. The filter groups are kept.
    pub fn load_level_data(&mut self, visgroups: Option<&Value>, cordon: Option<&Value>) {
        use fio_logic::pystr::py_str;
        self.visgroups = visgroups
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_object)
                    .filter(|m| m.get("name").is_some_and(Value::truthy))
                    .map(|m| {
                        let ids = m.get("ids").and_then(Value::as_array).map(|a| a.iter().map(py_str).collect::<Vec<_>>()).unwrap_or_default();
                        let visible = m.get("visible").is_none_or(Value::truthy);
                        let id = m.get("id").filter(|v| v.truthy()).map(py_str);
                        Visgroup::new(&m.get("name").map(py_str).unwrap_or_default(), ids, visible, id)
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.cordon = Cordon::from_data(cordon);
        self.changed();
    }

    pub fn shows(&self, g: u8) -> bool {
        self.hidden & (1 << g) == 0
    }

    /// Show or hide group `g`; whether that changed anything.
    pub fn set_shown(&mut self, g: u8, shown: bool) -> bool {
        if usize::from(g) >= FILTERS.len() || shown == self.shows(g) {
            return false;
        }
        self.hidden ^= 1 << g;
        self.version += 1;
        true
    }

    pub fn show_all(&mut self) -> bool {
        if self.hidden == 0 {
            return false;
        }
        self.hidden = 0;
        self.version += 1;
        true
    }
}

/// Whether `mask` hides group `g`.
#[inline]
pub fn hides(mask: u32, g: u8) -> bool {
    mask & (1 << g) != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rec(text: &str) -> Map {
        match fio_json::parse(text).unwrap() {
            Value::Object(m) => m,
            _ => unreachable!(),
        }
    }

    #[test]
    fn brush_groups_follow_the_class_bits_precedence() {
        use group::*;
        let g = |v: &str| brush_group(&rec(v));
        assert_eq!(g(r#"{}"#), WORLD);
        assert_eq!(g(r#"{"is_gravity_volume": true, "is_mover": true}"#), GRAVITY);
        assert_eq!(g(r#"{"is_section": true, "textures": {"top": "tools/trigger.jpg"}}"#), SECTIONS);
        assert_eq!(g(r#"{"is_trigger": true, "is_mover": true}"#), TRIGGERS);
        // Water wins the elif chain, so a watery trigger is water...
        assert_eq!(g(r#"{"is_water": true, "is_trigger": true}"#), WATER);
        // ...unless it moves.
        assert_eq!(g(r#"{"is_water": true, "is_door": true}"#), MOVERS);
        assert_eq!(g(r#"{"shader": "Glass"}"#), GLASS);
        assert_eq!(g(r#"{"shader": "Fog"}"#), FOG);
        assert_eq!(g(r#"{"is_fog": true, "is_trigger": true}"#), FOG);
        // A glowing trigger is no trigger (the chain stops at Glow).
        assert_eq!(g(r#"{"shader": "Glow", "is_trigger": true}"#), WORLD);
        assert_eq!(g(r#"{"shader": "Glow", "glow_off": true, "is_trigger": true}"#), TRIGGERS);
        // Tool brushes: clip, trigger or GUI on any face of a would-be
        // world brush; nodraw only on every face (Filter > Nodraw hides the
        // faces of the rest).
        assert_eq!(g(r#"{"textures": {"north": "tools/nodraw.jpg", "south": "Dev/256.jpg"}}"#), WORLD);
        let all_nodraw = ["north", "south", "east", "west", "top", "down"]
            .map(|f| format!(r#""{f}": "tools/nodraw.jpg""#))
            .join(", ");
        assert_eq!(g(&format!(r#"{{"textures": {{{all_nodraw}}}}}"#)), TOOLS);
        assert_eq!(g(r#"{"textures": {"top": "tools/clip.jpg"}}"#), TOOLS);
        assert_eq!(g(r#"{"textures": {"east": "tools/gui.png"}}"#), TOOLS);
        assert_eq!(g(r#"{"textures": {"east": "tools/trigger.jpg"}}"#), TOOLS);
        assert_eq!(g(r#"{"textures": {"east": "Dev/256.jpg"}}"#), WORLD);
        // Its own group wins: a trigger stays a trigger, a mover a mover.
        assert_eq!(g(r#"{"is_trigger": true, "textures": {"east": "tools/trigger.jpg"}}"#), TRIGGERS);
        assert_eq!(g(r#"{"is_mover": true, "textures": {"east": "tools/nodraw.jpg"}}"#), MOVERS);
    }

    #[test]
    fn entity_groups() {
        use fio_sim::entity_rows::{class_bits, class_of};
        let reg = fio_entities::Registry::core(fio_entities::EntityEnv::default());
        let g = |kind: &str, props: &str| {
            let p = rec(props);
            let c = class_of(&reg, kind, &p);
            entity_group(&c, class_bits(&c, &p))
        };
        assert_eq!(g("playerstart", r#"{}"#), group::PLAYER);
        assert_eq!(g("light", r#"{}"#), group::LIGHTS);
        assert_eq!(g("speaker", r#"{}"#), group::SOUNDS);
        assert_eq!(g("trigger", r#"{}"#), group::TRIGGERS);
        assert_eq!(g("logicrelay", r#"{}"#), group::LOGIC);
        assert_eq!(g("pathnode", r#"{}"#), group::PATHNODES);
        assert_eq!(g("prop", r#"{"model_path": "a.obj"}"#), group::PROPS);
        assert_eq!(g("NoSuchThing", r#"{}"#), group::ENTITIES);
    }

    #[test]
    fn set_shown_and_show_all() {
        let mut f = ViewFilters::default();
        assert!(!f.active());
        assert!(f.set_shown(group::WATER, false));
        assert!(!f.set_shown(group::WATER, false));
        assert!(f.active() && !f.shows(group::WATER) && hides(f.mask(), group::WATER));
        assert_eq!(f.version, 1);
        assert!(f.show_all());
        assert!(!f.show_all());
        assert_eq!((f.mask(), f.version), (0, 2));
        assert_eq!(key_index("entities"), Some(group::ENTITIES));
    }

    #[test]
    fn isolate_hides_beside_the_visgroups_and_saves_nothing() {
        let mut f = ViewFilters::default();
        let g = f.add_visgroup("V", ["a".to_string()]);
        f.set_visgroup_visible(g, false);
        let (saved, was) = (f.level_version, f.version);
        f.isolate(Some(["b".to_string()].into()));
        assert!(f.isolating() && f.version > was && hides(f.mask(), group::TERRAIN) && f.shows(group::TERRAIN));
        assert!(f.hidden_ids().contains("a") && f.hidden_ids().contains("b"));
        assert_eq!(f.level_version, saved);
        // What a visgroup hid is hidden still.
        f.isolate(None);
        assert!(!f.isolating() && f.hidden_ids().contains("a") && !f.hidden_ids().contains("b"));
        assert_eq!((f.mask(), f.level_version), (0, saved));
    }

    #[test]
    fn visgroups_and_the_cordon_round_trip_as_python_saves_them() {
        let mut f = ViewFilters::default();
        let g = f.add_visgroup("Visgroup 1", ["a".to_string(), "b".to_string(), String::new()]);
        assert_eq!(f.visgroups[g].ids.len(), 2);
        assert_eq!(f.visgroups[g].id.len(), 36);
        assert!(!f.active());
        f.set_visgroup_visible(g, false);
        assert!(f.active() && f.hidden_ids().contains("a"));
        f.rename_visgroup(g, "  ");
        assert_eq!(f.visgroups[g].name, "Visgroup 1");
        f.rename_visgroup(g, " Walls ");
        assert_eq!(f.visgroups[g].name, "Walls");
        assert_eq!(f.visgroups_of("b"), vec![g]);
        f.remove_from_visgroup(g, ["b".to_string()]);
        assert!(f.visgroups_of("b").is_empty());
        f.set_cordon(Some(true), Some([10.0, 0.0, 5.0]), Some([-10.0, 4.0, 6.0]));
        assert_eq!((f.cordon.lo, f.cordon.hi), ([-10.0, 0.0, 5.0], [10.0, 4.0, 6.0]));
        assert!(f.cordon.contains_point([0.0, 2.0, 5.5]) && !f.cordon.contains_point([0.0, 5.0, 5.5]));
        assert!(f.cordon.touches_box([9.0, 3.0, 0.0], [20.0, 9.0, 5.0]));
        // Saved: dead ids dropped; loaded back the same, the id kept.
        let live: std::collections::HashSet<&str> = ["x"].into_iter().collect();
        let (groups, cordon) = f.to_level_data(Some(&live));
        assert!(fio_json::dumps_compact(&groups).contains("\"ids\":[]"), "{}", fio_json::dumps_compact(&groups));
        let (groups, _) = f.to_level_data(None);
        let mut back = ViewFilters::default();
        back.load_level_data(Some(&groups), Some(&cordon));
        assert_eq!((back.visgroups.clone(), back.cordon.clone()), (f.visgroups.clone(), f.cordon.clone()));
        assert!(back.hidden_ids().contains("a"));
        // A group with no name is dropped; one with no id gets one; a bad cordon is the default.
        let old = fio_json::parse(r#"[{"name": "", "ids": ["q"]}, {"name": "Old", "ids": ["q"]}]"#).unwrap();
        let bad = fio_json::parse(r#"{"enabled": true, "min": [1, 2]}"#).unwrap();
        back.load_level_data(Some(&old), Some(&bad));
        assert_eq!(back.visgroups.len(), 1);
        assert!(back.visgroups[0].visible && back.visgroups[0].id.len() == 36);
        assert_eq!(back.cordon, Cordon::default());
    }
}

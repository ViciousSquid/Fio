//! Editor view filters, GtkRadiant style (`engine/view_filters.py`): which
//! kinds of object the editor shows.
//!
//! Every brush and entity belongs to exactly one filter group, derived from
//! the same classification the dense tables make (`_brush_class_bits`,
//! `_entity_class_bits`). Turning a group off hides its members in the 3D
//! view, the 2D views and picking, without touching the map. Filters apply
//! while editing only; Play shows the world as it is.
//!
//! Two filters are the native editor's own, not Python's:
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
//! A group is derived once per object per edit (when its scene item is
//! re-derived); a filter change only re-tests the cached groups against the
//! mask, so nothing is re-solved.

use fio_geometry::kinds::is_water_brush;
use fio_json::{Map, Value};
use fio_sim::entity_rows::{ClassFacts, ENT_EDITOR_MODEL, ENT_EFFECT, ENT_HAS_MODEL, ENT_LIGHT, ENT_MONSTER, ENT_PATH_NODE, ENT_PORTAL, ENT_PROP};

/// `(key, menu label)` in menu order (`view_filters.FILTERS`, plus
/// [`group::TOOLS`] and [`group::NODRAW`] after World brushes).
pub const FILTERS: [(&str, &str); 20] = [
    ("world", "World brushes"),
    ("tools", "Tool brushes"),
    ("nodraw", "Nodraw"),
    ("movers", "Movers & doors"),
    ("triggers", "Triggers"),
    ("gravity", "Gravity volumes"),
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
    pub const WATER: u8 = 6;
    pub const GLASS: u8 = 7;
    pub const FOG: u8 = 8;
    pub const TERRAIN: u8 = 9;
    pub const LIGHTS: u8 = 10;
    pub const PATHNODES: u8 = 11;
    pub const MONSTERS: u8 = 12;
    pub const PROPS: u8 = 13;
    pub const EFFECTS: u8 = 14;
    pub const PORTALS: u8 = 15;
    pub const LOGIC: u8 = 16;
    pub const SOUNDS: u8 = 17;
    pub const PLAYER: u8 = 18;
    pub const ENTITIES: u8 = 19;
}

/// The index of filter `key`.
pub fn key_index(key: &str) -> Option<u8> {
    FILTERS.iter().position(|(k, _)| *k == key).map(|i| i as u8)
}

const LOGIC_CLASSES: [&str; 8] = [
    "LogicRelay",
    "LogicGate",
    "LogicTimer",
    "LogicCommand",
    "LogicCamera",
    "LogicSpawner",
    "LogicState",
    "LevelChanger",
];

fn truthy(rec: &Map, key: &str) -> bool {
    rec.get(key).is_some_and(Value::truthy)
}

/// `brush_group(_brush_class_bits(brush))`.
pub fn brush_group(rec: &Map) -> u8 {
    use group::*;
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

/// Which filter groups are hidden. Everything shows by default; `version`
/// changes on every change, so caches can tell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewFilters {
    hidden: u32,
    pub version: u64,
}

impl ViewFilters {
    /// The hidden groups as a bit mask (bit `i` = group `i`).
    pub fn mask(&self) -> u32 {
        self.hidden
    }

    /// Whether anything is filtered out.
    pub fn active(&self) -> bool {
        self.hidden != 0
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
}

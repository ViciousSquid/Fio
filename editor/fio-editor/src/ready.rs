//! The 2D views' "Pickup" menu: a prop_physics that is already what it is to
//! be (what it gives, its picture, how it is taken). And what the menu of a
//! game's own holds, which its package says (`own_maps.txt`, `place`).

use crate::editor::EditorError;
use crate::{Editor, ViewKind};
use fio_entities::prop::{
    AMMO_SPRITE, HEALTH_SPRITE, ROCKETS_SPRITE, SML_HEALTH, SML_HEALTH_GIVES, SML_HEALTH_SPRITE,
};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::{Handle, ObjectRef};

/// What a package may have placed: nothing that does anything by itself.
const CLASSES: [&str; 3] = ["prop_physics", "Prop", "PlayerStart"];
/// How high over the floor the middle of a pickup is.
const FLOATS: f64 = 50.0;

/// A thing that is ready to use when it is placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    /// Its row in the menu.
    pub label: String,
    pub class: String,
    /// What one is named; the next has a number after it.
    name: String,
    /// A map has one of these names once: where it is there, that one is
    /// selected and none is placed.
    only: Vec<String>,
    /// Over what its class is anyway.
    properties: Map,
}

/// The "Pickup" menu. `again`: they come back after they were taken.
pub fn pickups(again: bool) -> Vec<Ready> {
    let text = |s: &str| Value::Str(s.into());
    // What it is taken as, how much of it, in how many seconds it is back, and
    // its picture. (As in the arenas of Multiplayer.)
    let weapon = |label, item| {
        (
            label,
            "item",
            25,
            8.0,
            format!("assets/sprites/{item}.png"),
            item,
        )
    };
    let other =
        |label, kind, gives, picture: &str| (label, kind, gives, 20.0, picture.to_string(), "gun1");
    let all = [
        weapon("Pistol", "gun1"),
        weapon("Shotgun", "gun2"),
        weapon("Rocket launcher", "gun3"),
        other("Shot ammo", "ammo", 8, AMMO_SPRITE),
        other("Rocket ammo", "rockets", 3, ROCKETS_SPRITE),
        other(
            "Sml Health",
            SML_HEALTH,
            SML_HEALTH_GIVES,
            SML_HEALTH_SPRITE,
        ),
        other("Lrg Health", "health", 50, HEALTH_SPRITE),
    ];
    all.map(|(label, kind, gives, back, picture, item)| {
        let size = if kind == SML_HEALTH { 32.0 } else { 40.0 };
        let mut properties = Map::new();
        for (key, value) in [
            ("render_mode", text("billboard")),
            ("model_path", text("")),
            ("sprite_path", text(&picture)),
            ("sprite_size", Value::Array(vec![Value::Float(size); 2])),
            ("physics_enabled", Value::Bool(true)),
            ("no_collision", Value::Bool(true)),
            ("gravity", Value::Bool(false)),
            ("topples", Value::Bool(false)),
            ("carry_enabled", Value::Bool(false)),
            ("collect_enabled", Value::Bool(true)),
            ("collect_activation", text("walk_over")),
            ("collect_type", text(kind)),
            ("collect_item", text(item)),
            ("collect_value", Value::Int(gives)),
            ("collect_respawns", Value::Bool(again)),
            ("collect_respawn_time", Value::Float(back)),
        ] {
            properties.insert(key, value);
        }
        Ready {
            label: label.into(),
            class: "prop_physics".into(),
            name: label.into(),
            only: Vec::new(),
            properties,
        }
    })
    .into()
}

impl Ready {
    /// One that a package describes: `{"label": .., "type": .., "name": ..,
    /// "only": [..], "properties": {..}}`. It is a stranger's.
    pub fn read(text: &str) -> Option<Ready> {
        let doc = fio_json::parse(text).ok()?;
        let doc = doc.as_object()?;
        let words = |v: &Value| {
            let s = v.as_str()?.trim();
            let fits = !s.is_empty() && s.chars().count() <= 40 && !s.chars().any(char::is_control);
            fits.then(|| s.to_string())
        };
        let label = words(doc.get("label")?)?;
        let class = doc.get("type")?.as_str()?;
        let only = match doc.get("only") {
            Some(v) => v.as_array()?.iter().map(words).collect::<Option<_>>()?,
            None => Vec::new(),
        };
        let mut properties = match doc.get("properties") {
            Some(v) => v.as_object()?.clone(),
            None => Map::new(),
        };
        for own in ["id", "type", "name"] {
            properties.remove(own);
        }
        Some(Ready {
            name: doc.get("name").map_or(Some(label.clone()), words)?,
            class: CLASSES.into_iter().find(|c| *c == class)?.into(),
            label,
            only,
            properties,
        })
    }
}

impl Editor {
    /// Place one: in the Top view over the floor below the height `under`,
    /// where the pointer was in the others.
    pub fn place_ready(
        &mut self,
        what: &Ready,
        view: ViewKind,
        at: [f64; 2],
        under: f64,
    ) -> Result<Handle, EditorError> {
        let had = what
            .only
            .iter()
            .find_map(|n| self.world.things.named(n).first().copied());
        if let Some(h) = had.map(|r| self.world.things.handle(r)) {
            self.set_selection([ObjectRef::Thing(h)]);
            return Err(EditorError::OnlyOne);
        }
        let mut props = what.properties.clone();
        let name = std::iter::once(what.name.clone())
            .chain((2..).map(|n| format!("{} {n}", what.name)))
            .find(|n| !self.name_taken(n))
            .unwrap();
        props.insert("name", Value::Str(name));
        let floats = (what.class != "PlayerStart").then_some(FLOATS);
        let floor = self.floor_under([at[0], under, at[1]]).unwrap_or(0.0);
        self.place_with(&what.class, view, at, &what.label, &props, floor, floats)
    }

    /// The height of what one would land on, falling from there.
    fn floor_under(&self, from: [f64; 3]) -> Option<f64> {
        let from = DVec3::from(from);
        let (records, down) = (&self.world.brushes.records, DVec3::new(0.0, -1.0, 0.0));
        let solid = records
            .iter()
            .filter(|b| fio_physics::classify::is_solid_world_brush(b));
        let hits = solid.filter_map(|b| crate::pick::brush_ray_entry(b, from, down));
        let first = hits.filter(|t| *t > 0.0).min_by(f64::total_cmp)?;
        Some(from.y - first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Outcome};

    /// Two floors: their tops are at 100 and -300.
    const FLOORS: &str = r#"{"version":5,"things":[],"brushes":[{"id":"f","pos":[0,90,0],"size":[2000,20,2000]},{"id":"g","pos":[0,-310,0],"size":[2000,20,2000]}]}"#;

    fn editor() -> Editor {
        Editor::load_doc(
            &fio_json::parse(FLOORS).unwrap(),
            crate::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap()
    }

    /// Placed from the height `under`: its row.
    fn place(ed: &mut Editor, what: &Ready, under: f64) -> Result<usize, String> {
        let (what, view, at) = (Box::new(what.clone()), ViewKind::Top, [64.0, 32.0]);
        match ed.apply(&Command::PlaceReady {
            what,
            view,
            at,
            under,
        }) {
            Outcome::Placed(r) => r.map(|h| ed.world.things.row(h).unwrap()),
            _ => panic!("not placed"),
        }
    }

    #[test]
    fn a_pickup_is_ready_when_it_is_placed() {
        let mut ed = editor();
        for what in pickups(true) {
            let r = place(&mut ed, &what, 500.0).unwrap();
            let p = &ed.world.things.props[r];
            let says = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or_default();
            assert_eq!([says("name"), says("type")], [&what.label, "prop_physics"]);
            let on = ["collect_enabled", "no_collision", "collect_respawns"];
            assert!(
                on.iter().all(|k| p.get(k) == Some(&Value::Bool(true))),
                "{p:?}"
            );
            let off = ["gravity", "carry_enabled"];
            assert!(
                off.iter().all(|k| p.get(k) == Some(&Value::Bool(false))),
                "{p:?}"
            );
            let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../"));
            assert!(root.join(says("sprite_path")).is_file(), "{p:?}");
            let at = ed.world.things.pos[r];
            assert_eq!([at.x, at.y, at.z], [64.0, 150.0, 32.0], "over the floor");
        }
        // Each is one step, and has its own name.
        let shotgun = &pickups(false)[1];
        let r = place(&mut ed, shotgun, 500.0).unwrap();
        assert_eq!(ed.world.things.named("Shotgun 2"), [r]);
        let p = &ed.world.things.props[r];
        assert_eq!(p.get("collect_respawns"), Some(&Value::Bool(false)));
        ed.apply(&Command::Undo);
        assert_eq!(ed.world.things.len(), 7);
        // Seen from between the floors it is over the lower one.
        let r = place(&mut ed, shotgun, 20.0).unwrap();
        assert_eq!(ed.world.things.pos[r].y, -250.0);
    }

    #[test]
    fn a_package_says_what_its_menu_places() {
        let mut ed = editor();
        let flag = r#"{"label": "Green Flag", "type": "prop_physics", "name": "Green flag", "only": ["Blue flag", "Green flag"], "properties": {"id": "x", "hidden": true}}"#;
        let flag = Ready::read(flag).unwrap();
        let r = place(&mut ed, &flag, 500.0).unwrap();
        assert_eq!(ed.world.things.named("Green flag"), [r]);
        assert_ne!(
            ed.world.things.props[r].get("id"),
            Some(&Value::Str("x".into()))
        );
        // It is there once.
        let h = ed.world.things.handle(r);
        ed.apply(&Command::Select(vec![]));
        assert!(place(&mut ed, &flag, 500.0).is_err());
        assert_eq!(ed.selection, [ObjectRef::Thing(h)]);
        let spawn =
            r#"{"label": "Orange spawn", "type": "PlayerStart", "properties": {"team": "red"}}"#;
        let spawn = Ready::read(spawn).unwrap();
        for _ in 0..2 {
            let r = place(&mut ed, &spawn, 500.0).unwrap();
            let team = ed.world.things.props[r].get("team");
            assert_eq!(team, Some(&Value::Str("red".into())));
            assert!(ed.world.things.pos[r].y > 140.0, "on the floor");
        }
        // Nothing that would do something by itself.
        for no in [
            "",
            "{}",
            r#"{"label": "a", "type": "LogicCommand"}"#,
            r#"{"label": "", "type": "Prop"}"#,
        ] {
            assert_eq!(Ready::read(no), None, "{no}");
        }
    }
}

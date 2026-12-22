//! The property page's GUI rows: a brush's GUI faces and a Prop's GUI
//! Screen (`editor/property_editor.py::_add_gui_screen_widget`), each with
//! this port's **Zoom** box.
//!
//! Zoom is stored in the layout itself, `"zoom": true` (`fio_sim::gui::
//! ZOOM_KEY`); a layout without the key is off, so every map stays as it
//! was until a box is ticked, and unticking removes the key again. An edit
//! is an editor command (`SetBrushField` / `SetThingProperty` of
//! `gui_faces`, wrapped as one named step), so it undoes like any other.

use fio_editor::Command;
use fio_json::{Map, Value};
use fio_sim::gui;
use fio_world::{ObjectRef, World};

/// The Edit GUI... button's tooltip on a Prop.
pub const EDIT_GUI_TIP: &str = "Lay out the GUI shown on the model's screen (its tools/gui material). A \
    screen with no GUI is dark in Play.";
/// On a brush's face (this port's own: Python's is in the Surface Inspector).
pub const EDIT_FACE_TIP: &str = "Lay out the GUI on this face in the GUI Editor";
/// The Zoom box's tooltip.
pub const ZOOM_TIP: &str = "Zoom: in Play the screen asks to be used (E) before it can be \
    pressed; used, the camera moves square onto it so it fills the view and the mouse moves \
    its cursor. Tab leaves it. Off: aiming at it and pressing E works the screen directly.";

/// The Requires key box's tooltip.
pub const KEY_TIP: &str = "In Play the screen shows the key it needs, and nothing on it works, \
    until the player uses it with that key.";

/// The faces of a brush painted with tools/gui, whether they hold a GUI yet
/// or not, in its textures' order.
pub fn painted_faces(rec: &Map) -> Vec<String> {
    let painted = |k: &str| gui::is_gui_texture(&gui::brush_face_texture(rec, k));
    let textures = rec.get("textures").and_then(Value::as_object);
    let keys = textures.into_iter().flat_map(Map::iter).map(|(k, _)| k.to_string());
    let held = gui::layouts(rec).into_iter().flat_map(Map::iter).map(|(k, _)| k.to_string());
    let mut out: Vec<String> = Vec::new();
    for k in keys.chain(held) {
        if painted(&k) && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// A brush's GUI faces and whether each zooms (`gui_faces(brush)` order).
pub fn brush_faces(rec: &Map) -> Vec<(String, bool)> {
    gui::brush_gui_faces(rec)
        .into_iter()
        .map(|f| {
            let on = gui::layout_for(rec, &f).is_some_and(gui::zoom_of);
            (f, on)
        })
        .collect()
}

/// A Prop's model screens (`screen_names`) and, for each, whether it holds
/// a GUI and whether that zooms (`None`: no GUI, dark in Play).
pub fn prop_screens(props: &Map, names: &[String]) -> Vec<(String, Option<bool>)> {
    names
        .iter()
        .map(|n| (n.clone(), gui::layout_for(props, n).map(gui::zoom_of)))
        .collect()
}

/// `gui_faces` with `face`'s layout's Zoom set to `on` (the key removed
/// when off); `None` when the face has no layout or nothing would change.
pub fn with_zoom(record: &Map, face: &str, on: bool) -> Option<Value> {
    with_setting(record, face, gui::ZOOM_KEY, on.then_some(Value::Bool(true)))
}

/// `gui_faces` with `key` of `face`'s layout set to `value` (removed when
/// `None`); `None` when the face has no layout or nothing would change.
fn with_setting(record: &Map, face: &str, key: &str, value: Option<Value>) -> Option<Value> {
    let held = gui::layouts(record)?;
    let layout = held.get(face)?.as_object()?;
    if layout.get(key) == value.as_ref() {
        return None;
    }
    let mut layout = layout.clone();
    match value {
        Some(v) => {
            layout.insert(key, v);
        }
        None => {
            layout.remove(key);
        }
    }
    let mut held = held.clone();
    held.insert(face, Value::Object(layout));
    Some(Value::Object(held))
}

/// The command that sets `face`'s Zoom on `o` to `on`, as one undo step;
/// `None` when there is nothing to change.
pub fn zoom_command(world: &World, o: ObjectRef, face: &str, on: bool) -> Option<Command> {
    let label = if on { "GUI Zoom On" } else { "GUI Zoom Off" };
    command(world, o, label, |record| with_zoom(record, face, on))
}

/// The command that locks `face` of `o` until the player uses it with the
/// key `needs` (`None`: no lock), as one undo step.
pub fn key_command(world: &World, o: ObjectRef, face: &str, needs: Option<&str>) -> Option<Command> {
    let label = if needs.is_some() { "GUI Requires Key" } else { "GUI Requires No Key" };
    command(world, o, label, |record| {
        let named = with_setting(record, face, gui::KEY_NAME, needs.map(|k| Value::Str(k.into())));
        let mut with = record.clone();
        if let Some(v) = named.clone() {
            with.insert(gui::LAYOUTS_KEY, v);
        }
        with_setting(&with, face, gui::NEEDS_KEY, needs.map(|_| Value::Bool(true))).or(named)
    })
}

/// The key each GUI face of `record` named `face` needs.
pub fn key_of(record: &Map, face: &str) -> Option<String> {
    gui::layout_for(record, face).and_then(gui::key_needed)
}

/// `edit` of `o`'s `gui_faces` as one named step.
fn command(world: &World, o: ObjectRef, label: &str, edit: impl Fn(&Map) -> Option<Value>) -> Option<Command> {
    let key = gui::LAYOUTS_KEY.to_string();
    let set = match o {
        ObjectRef::Brush(brush) => {
            let value = edit(world.brushes.record(brush)?)?;
            Command::SetBrushField { brush, key, value }
        }
        ObjectRef::Thing(thing) => {
            let r = world.things.row(thing)?;
            let value = edit(&world.things.props[r])?;
            Command::SetThingProperty { thing, key, value }
        }
    };
    Some(Command::Together { label: label.into(), commands: vec![set] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_editor::{default_registry, Editor};
    use fio_editor::command::Outcome;
    use fio_entities::EntityContext;

    const MAP: &str = r#"{"brushes": [
        {"id": "panel", "name": "Panel", "pos": [0, 100, 0], "size": [160, 120, 4],
         "textures": {"north": "tools/gui.png", "south": "tools/gui.png"},
         "gui_faces": {"north": {"size": [512, 384], "elements": []},
                       "south": {"size": [512, 384], "zoom": true, "elements": []}}}],
        "things": [{"type": "prop", "pos": [0, 0, 0], "properties": {"name": "Monitor",
            "model_path": "models/Flat_Panel_Monitor.obj",
            "gui_faces": {"Screen": {"size": [640, 360], "elements": []}}}}]}"#;

    fn editor() -> Editor {
        let doc = fio_json::parse(MAP).unwrap();
        Editor::load_doc(&doc, default_registry(None), EntityContext::deterministic(), || "2026-01-01T00:00:00".into())
            .unwrap()
    }

    fn brush(ed: &Editor) -> ObjectRef {
        ObjectRef::Brush(ed.world.brushes.handle(0))
    }

    #[test]
    fn a_brush_lists_its_gui_faces_with_their_zoom() {
        let ed = editor();
        let rec = &ed.world.brushes.records[0];
        let mut faces = brush_faces(rec);
        faces.sort();
        assert_eq!(faces, [("north".to_string(), false), ("south".to_string(), true)]);
    }

    #[test]
    fn a_painted_face_is_listed_before_it_has_a_gui() {
        let rec = r#"{"textures": {"top": "a.png", "east": "tools/gui.png", "north": "tools/gui.png"},
            "gui_faces": {"north": {"size": [512, 384], "elements": []}, "top": {"size": [1, 1]}}}"#;
        let rec = fio_json::parse(rec).unwrap().as_object().unwrap().clone();
        assert_eq!(painted_faces(&rec), ["east", "north"]);
        assert_eq!(brush_faces(&rec), [("north".to_string(), false)]);
    }

    #[test]
    fn ticking_zoom_is_one_step_that_undoes_to_the_map_as_it_was() {
        let mut ed = editor();
        let before = fio_json::dumps_compact(&ed.level_data());
        let o = brush(&ed);
        let c = zoom_command(&ed.world, o, "north", true).expect("a change");
        assert!(matches!(ed.apply(&c), Outcome::Changed(Some(ref l)) if l == "GUI Zoom On"));
        let rec = &ed.world.brushes.records[0];
        assert!(gui::layout_for(rec, "north").is_some_and(gui::zoom_of));
        assert!(gui::layout_for(rec, "south").is_some_and(gui::zoom_of), "the other face as it was");
        // Ticked again: nothing to do.
        assert!(zoom_command(&ed.world, o, "north", true).is_none());
        assert!(matches!(ed.apply(&Command::Undo), Outcome::Stepped(Some(ref l)) if l == "GUI Zoom On"));
        assert_eq!(fio_json::dumps_compact(&ed.level_data()), before);
        // Unticked: the key goes, so the layout reads as Python's.
        let c = zoom_command(&ed.world, o, "south", false).expect("a change");
        ed.apply(&c);
        let south = gui::layout_for(&ed.world.brushes.records[0], "south").unwrap();
        assert!(!south.contains_key(gui::ZOOM_KEY));
        ed.apply(&Command::Undo);
        assert_eq!(fio_json::dumps_compact(&ed.level_data()), before);
    }

    #[test]
    fn a_face_can_need_a_key() {
        let mut ed = editor();
        let o = brush(&ed);
        let ObjectRef::Brush(h) = o else { unreachable!() };
        let before = ed.world.brushes.record(h).unwrap().clone();
        let c = key_command(&ed.world, o, "north", Some("red_key")).expect("a change");
        assert!(matches!(ed.apply(&c), Outcome::Changed(Some(ref l)) if l == "GUI Requires Key"));
        let rec = ed.world.brushes.record(h).unwrap();
        assert_eq!((key_of(rec, "north").as_deref(), key_of(rec, "south")), (Some("red_key"), None));
        assert!(key_command(&ed.world, o, "north", Some("red_key")).is_none());
        let c = key_command(&ed.world, o, "north", None).expect("a change");
        ed.apply(&c);
        assert_eq!(ed.world.brushes.record(h).unwrap(), &before);
    }

    #[test]
    fn a_props_screen_zooms_through_its_properties() {
        let mut ed = editor();
        let o = ObjectRef::Thing(ed.world.things.handle(0));
        let names = vec!["Screen".to_string(), "Other".to_string()];
        assert_eq!(
            prop_screens(&ed.world.things.props[0], &names),
            [("Screen".to_string(), Some(false)), ("Other".to_string(), None)]
        );
        // A screen without a GUI has nothing to zoom.
        assert!(zoom_command(&ed.world, o, "Other", true).is_none());
        let c = zoom_command(&ed.world, o, "Screen", true).unwrap();
        ed.apply(&c);
        assert_eq!(prop_screens(&ed.world.things.props[0], &names)[0], ("Screen".to_string(), Some(true)));
        ed.apply(&Command::Undo);
        assert_eq!(prop_screens(&ed.world.things.props[0], &names)[0], ("Screen".to_string(), Some(false)));
    }
}

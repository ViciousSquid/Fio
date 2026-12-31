//! Editor operations as `perform -> undo -> verify -> redo -> verify`
//! (the shape of tests/undo_redo/test_operations.py), plus the history rules
//! of editor/editor_state.py (checkpoint discipline, redo branch, cap).

use fio_editor::history::UNDO_STEPS;
use fio_editor::{default_registry, Arrow, Command, Editor, Mods, Tool, ViewKind};
use fio_entities::EntityContext;
use fio_json::Value;
use fio_world::ObjectRef;

fn editor(doc: &str) -> Editor {
    let doc = fio_json::parse(doc).unwrap();
    Editor::load_doc(
        &doc,
        default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap()
}

fn base() -> Editor {
    editor(
        r#"{"brushes": [{"id": "wall", "name": "wall", "pos": [0.0, 0.0, 0.0], "size": [64.0, 64.0, 64.0], "textures": {"north": "Dev/512.jpg", "south": "Dev/512.jpg", "east": "Dev/512.jpg", "west": "Dev/512.jpg", "top": "Dev/512.jpg", "down": "Dev/512.jpg"}}],
            "things": [{"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "intensity": 1.0}}]}"#,
    )
}

fn level(ed: &Editor) -> String {
    fio_json::dumps_compact(&ed.level_data())
}

#[test]
fn draw_undo_redo() {
    let mut ed = base();
    let before = level(&ed);
    let h = ed
        .draw_box(ViewKind::Top, [0.0, 0.0], [128.0, 64.0])
        .unwrap();
    assert_eq!(ed.world.brushes.len(), 2);
    assert_eq!(ed.selection, vec![ObjectRef::Brush(h)]);
    let rec = ed.world.brushes.record(h).unwrap();
    assert_eq!(
        fio_json::dumps_compact(rec.get("pos").unwrap()),
        "[64.0,0,32.0]"
    );
    assert_eq!(
        fio_json::dumps_compact(rec.get("size").unwrap()),
        "[128.0,128,64.0]"
    );
    let after = level(&ed);
    assert!(ed.undo());
    assert_eq!(level(&ed), before);
    assert!(
        ed.selection.is_empty(),
        "undo restores the selection before the draw"
    );
    assert!(ed.redo());
    assert_eq!(level(&ed), after);
    assert_eq!(
        ed.selection.len(),
        1,
        "redo restores the selection as it was when undone"
    );
}

#[test]
fn too_small_draw_takes_no_step() {
    let mut ed = base();
    assert!(ed
        .draw_box(ViewKind::Front, [0.0, 0.0], [8.0, 64.0])
        .is_none());
    assert!(!ed.history.can_undo());
}

#[test]
fn drag_is_one_step_and_a_click_is_none() {
    let mut ed = base();
    let wall = ObjectRef::Brush(ed.world.brushes.handle(0));
    ed.set_selection([wall]);
    // Click without moving: no step.
    ed.drag_begin(ViewKind::Top, wall, [3.0, 2.0]);
    ed.drag_to([3.0, 2.0]);
    ed.drag_end();
    assert!(!ed.history.can_undo());
    // A real drag over several moves is one step.
    ed.drag_begin(ViewKind::Top, wall, [3.0, 2.0]);
    for x in [10.0, 20.0, 40.0, 70.0] {
        ed.drag_to([x, 2.0]);
    }
    ed.drag_end();
    assert_eq!(ed.history.undo_len(), 1);
    let pos = fio_json::dumps_compact(ed.world.brushes.records[0].get("pos").unwrap());
    assert_eq!(pos, "[64.0,0.0,0.0]");
    ed.undo();
    assert_eq!(
        fio_json::dumps_compact(ed.world.brushes.records[0].get("pos").unwrap()),
        "[0.0,0.0,0.0]"
    );
}

#[test]
fn delete_and_entity_undo() {
    let mut ed = base();
    let before = level(&ed);
    let lamp = ObjectRef::Thing(ed.world.things.handle(0));
    let wall = ObjectRef::Brush(ed.world.brushes.handle(0));
    ed.set_selection([lamp, wall]);
    assert_eq!(ed.delete_selection(), 2);
    assert_eq!(ed.world.brushes.len() + ed.world.things.len(), 0);
    ed.undo();
    assert_eq!(level(&ed), before);
    assert_eq!(ed.selection.len(), 2, "both deleted objects selected again");
    assert_eq!(ed.world.lookup_id("wall").map(|_| ()), Some(()));
    ed.redo();
    assert_eq!(ed.world.brushes.len() + ed.world.things.len(), 0);
}

#[test]
fn clone_names_ids_and_offset() {
    let mut ed = base();
    let lamp = ObjectRef::Thing(ed.world.things.handle(0));
    let wall = ObjectRef::Brush(ed.world.brushes.handle(0));
    ed.set_selection([wall, lamp]);
    let clones = ed.clone_selection(Some(ViewKind::Front));
    assert_eq!(clones.len(), 2);
    let b = ed.world.brushes.records[1].clone();
    assert_eq!(b.get("name"), Some(&Value::Str("wall (copy)".into())));
    assert_ne!(b.get("id"), ed.world.brushes.records[0].get("id"));
    assert_eq!(
        fio_json::dumps_compact(b.get("pos").unwrap()),
        "[16.0,16.0,0.0]"
    );
    assert_eq!(ed.world.things.names[1].as_ref(), "lamp (copy)");
    assert_eq!(ed.world.things.pos[1].to_array(), [16.0, 116.0, 0.0]);
    // A second clone of the originals numbers the copy.
    ed.set_selection([wall]);
    ed.clone_selection(None);
    assert_eq!(
        ed.world.brushes.records[2].get("name"),
        Some(&Value::Str("wall (copy 2)".into()))
    );
    ed.undo();
    ed.undo();
    assert_eq!(ed.world.brushes.len(), 1);
    assert_eq!(ed.world.things.len(), 1);
}

#[test]
fn copy_paste_offsets_x_and_z() {
    let mut ed = base();
    let wall = ObjectRef::Brush(ed.world.brushes.handle(0));
    ed.set_selection([wall]);
    ed.copy_selection();
    let pasted = ed.paste();
    assert_eq!(pasted.len(), 1);
    let b = &ed.world.brushes.records[1];
    assert_eq!(
        fio_json::dumps_compact(b.get("pos").unwrap()),
        "[16.0,0.0,16.0]"
    );
}

#[test]
fn nudge_snaps_the_primary_and_keeps_ints() {
    let mut ed = editor(
        r#"{"brushes": [{"id": "a", "pos": [3, 0, 0], "size": [16, 16, 16]}, {"id": "b", "pos": [32, 0, 0], "size": [16, 16, 16]}], "things": []}"#,
    );
    let a = ObjectRef::Brush(ed.world.brushes.handle(0));
    let b = ObjectRef::Brush(ed.world.brushes.handle(1));
    ed.set_selection([a, b]);
    ed.nudge(ViewKind::Top, Arrow::Right, false);
    // round((3 + 16) / 16) * 16 - 3 = 13 for both: layout kept, ints stay ints.
    assert_eq!(
        fio_json::dumps_compact(ed.world.brushes.records[0].get("pos").unwrap()),
        "[16,0,0]"
    );
    assert_eq!(
        fio_json::dumps_compact(ed.world.brushes.records[1].get("pos").unwrap()),
        "[45,0,0]"
    );
    ed.nudge(ViewKind::Front, Arrow::Up, true);
    assert_eq!(
        fio_json::dumps_compact(ed.world.brushes.records[0].get("pos").unwrap()),
        "[16,80,0]"
    );
    assert_eq!(ed.history.undo_len(), 2);
}

#[test]
fn new_step_clears_redo_and_no_change_keeps_it() {
    let mut ed = base();
    let wall = ed.world.brushes.handle(0);
    ed.set_brush_field(wall, "name", Value::Str("w2".into()));
    ed.undo();
    assert!(ed.history.can_redo());
    // Setting the same value changes nothing: no step, redo kept.
    ed.set_brush_field(wall, "name", Value::Str("wall".into()));
    assert!(ed.history.can_redo());
    ed.set_brush_field(wall, "name", Value::Str("w3".into()));
    assert!(!ed.history.can_redo());
}

#[test]
fn history_is_capped() {
    let mut ed = base();
    let wall = ed.world.brushes.handle(0);
    for i in 0..(UNDO_STEPS + 10) {
        ed.set_brush_field(wall, "name", Value::Str(format!("n{i}")));
    }
    let mut n = 0;
    while ed.undo() {
        n += 1;
    }
    assert_eq!(n, UNDO_STEPS);
    assert_eq!(
        ed.world.brushes.records[0].get("name"),
        Some(&Value::Str("n9".into()))
    );
}

#[test]
fn player_starts_are_settled_in_the_operation() {
    let mut ed = base();
    let a = ed
        .place_entity("PlayerStart", ViewKind::Top, [0.0, 128.0])
        .unwrap();
    let b = ed
        .place_entity("PlayerStart", ViewKind::Top, [64.0, 128.0])
        .unwrap();
    let pa = &ed.world.things.props[ed.world.things.row(a).unwrap()];
    assert_eq!(pa.get("primary"), Some(&Value::Bool(true)));
    assert_eq!(pa.get("creation_index"), Some(&Value::Int(0)));
    let pb = &ed.world.things.props[ed.world.things.row(b).unwrap()];
    assert_eq!(pb.get("primary"), Some(&Value::Bool(false)));
    assert_eq!(pb.get("creation_index"), Some(&Value::Int(1)));
    // Deleting the primary promotes the other, in the same step.
    ed.set_selection([ObjectRef::Thing(a)]);
    ed.delete_selection();
    let pb = &ed.world.things.props[ed.world.things.row(b).unwrap()];
    assert_eq!(pb.get("primary"), Some(&Value::Bool(true)));
    ed.undo();
    let pb = &ed.world.things.props[ed.world.things.row(b).unwrap()];
    assert_eq!(pb.get("primary"), Some(&Value::Bool(false)));
}

#[test]
fn placed_entity_is_pushed_out_of_a_floor() {
    let mut ed = editor(
        r#"{"brushes": [{"id": "floor", "pos": [0.0, 32.0, 0.0], "size": [512.0, 32.0, 512.0]}], "things": []}"#,
    );
    let h = ed.place_entity("Light", ViewKind::Top, [0.0, 0.0]).unwrap();
    let r = ed.world.things.row(h).unwrap();
    // Light (point marker, half 8) at y=40 inside the slab top 48: pushed up.
    assert_eq!(ed.world.things.pos[r].to_array(), [0.0, 56.0, 0.0]);
    assert_eq!(ed.world.things.names[r].as_ref(), "Light_1");
}

#[test]
fn save_round_trips_through_the_loader() {
    let mut ed = base();
    ed.draw_box(ViewKind::Side, [0.0, 0.0], [32.0, 48.0]);
    ed.place_entity("LogicRelay", ViewKind::Front, [16.0, 16.0])
        .unwrap();
    let dir = std::env::temp_dir().join(format!("fio-editor-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.json");
    ed.save_as(&path).unwrap();
    assert!(!ed.is_modified());
    let re = Editor::open(
        &path,
        default_registry(None),
        EntityContext::deterministic(),
    )
    .unwrap();
    assert_eq!(level(&re), level(&ed), "a saved map is a load fixed point");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.starts_with("{\n    \"version\": 5"),
        "indent-4 map text"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// A map is opened, one brush's top is dragged up, a light is moved, and it
/// is saved: every other brush is in the file as it was, whatever its faces
/// have, and so is all of the raised one but its shape.
#[test]
fn saving_leaves_the_brushes_nobody_touched() {
    let brush = |id: &str, x: f64, texture: &str| {
        let text = format!(
            r#"{{"id": "{id}", "name": "{id}", "pos": [{x}, 0.0, 0.0], "size": [64.0, 128.0, 64.0],
                "operation": "add", "brush_group": "g", "casts_shadows": false,
                "colour": [0.9, 0.8, 0.7], "glow_color": [205, 72, 14], "glow_intensity": 0.9,
                "textures": {{"north": "{texture}", "south": "{texture}", "east": "{texture}",
                              "west": "{texture}", "top": "{texture}", "down": "{texture}"}}}}"#
        );
        let mut rec = fio_json::parse(&text).unwrap().as_object().unwrap().clone();
        fio_geometry::box_to_geometry(&mut rec);
        rec.retain(|k, _| !k.starts_with('_'));
        rec
    };
    let mut brushes = vec![
        brush("raised", 0.0, "Dev/512.jpg"),
        brush("textured", 200.0, "Dev/512.jpg"),
        brush("nodraw", 400.0, "tools/nodraw.jpg"),
        brush("clip", 600.0, "tools/clip.jpg"),
    ];
    // As a file has it: the size to more digits than the planes give.
    let size = Value::vec3([64.00000000001, 128.0, 63.99999999999]);
    brushes[1].insert("size", size.clone());
    brushes[2].insert("size", size);
    let light = r#"[{"type": "light", "pos": [0, 300, 0], "properties": {"name": "lamp"}}]"#;
    let mut doc = fio_json::Map::new();
    doc.insert("version", Value::Int(5));
    doc.insert("mass_unit", "kg".into());
    let list = brushes.iter().cloned().map(Value::Object).collect();
    doc.insert("brushes", Value::Array(list));
    doc.insert("things", fio_json::parse(light).unwrap());
    let mut ed = editor(&fio_json::dumps_compact(&Value::Object(doc)));

    let before = ed.level_data();
    let raised = ObjectRef::Brush(ed.world.brushes.handle(0));
    let lamp = ObjectRef::Thing(ed.world.things.handle(0));
    let mut drag = |on: ObjectRef, from: [f64; 2], to: [f64; 2]| {
        let (view, tool, zoom) = (ViewKind::Front, Tool::Select, 1.0);
        let mods = Mods::default();
        ed.apply(&Command::Select(vec![on]));
        ed.apply(&Command::Press2d {
            view,
            tool,
            at: from,
            mods,
            zoom,
        });
        ed.apply(&Command::Move2d { at: to });
        ed.apply(&Command::Release2d { mods, zoom });
    };
    drag(raised, [0.0, 64.0], [0.0, 192.0]);
    drag(lamp, [0.0, 300.0], [128.0, 300.0]);

    let dir = std::env::temp_dir().join(format!("fio-editor-kept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.json");
    ed.save_as(&path).unwrap();
    let saved = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let now = saved.get("brushes").and_then(Value::as_array).unwrap();
    assert_eq!(now.len(), brushes.len());
    for (was, now) in brushes.iter().zip(now).skip(1) {
        assert_eq!(Some(was), now.as_object());
    }
    for (k, v) in brushes[0].iter() {
        match k.as_str() {
            "pos" => assert_eq!(now[0].get(k).unwrap().as_vec3(), Some([0.0, 64.0, 0.0])),
            "size" => assert_eq!(now[0].get(k).unwrap().as_vec3(), Some([64.0, 256.0, 64.0])),
            "geometry" => assert_ne!(now[0].get(k), Some(v)),
            _ => assert_eq!(now[0].get(k), Some(v), "{k}"),
        }
    }
    assert_ne!(before.get("things"), saved.get("things"), "the light moved");
}

/// Edit > Hide Selected (H) and Unhide All (Shift+H): one step each, the
/// brush's `hidden` key and the entity's `properties.hidden`, the selection
/// cleared, the world's hidden flags following.
#[test]
fn hide_and_unhide_all() {
    use fio_world::store::{brush_flags, thing_flags};
    let mut ed = base();
    let b = ObjectRef::Brush(ed.world.brushes.handle(0));
    let t = ObjectRef::Thing(ed.world.things.handle(0));
    let before = level(&ed);
    ed.set_selection([b, t]);
    assert_eq!(ed.hide_selection(), 2);
    assert!(ed.selection.is_empty());
    assert_eq!(ed.history.undo_len(), 1);
    let hidden = level(&ed);
    assert!(hidden.contains(r#""hidden":true"#), "{hidden}");
    assert!(ed.world.brushes.flags[0] & brush_flags::HIDDEN != 0);
    assert!(ed.world.things.flags[0] & thing_flags::HIDDEN != 0);
    assert!(ed.undo());
    assert_eq!(level(&ed), before);
    assert_eq!(ed.selection.len(), 2, "undo restores the selection");
    assert!(ed.redo());
    assert_eq!(level(&ed), hidden);
    assert_eq!(ed.unhide_all(), 2);
    assert_eq!(ed.world.brushes.flags[0] & brush_flags::HIDDEN, 0);
    assert_eq!(ed.world.things.flags[0] & thing_flags::HIDDEN, 0);
    let shown = level(&ed);
    assert!(
        shown.contains(r#""hidden":false"#),
        "Python writes False, not a removal: {shown}"
    );
    assert_eq!(ed.unhide_all(), 0, "nothing hidden: no step");
    assert_eq!(ed.history.undo_len(), 2);
}

#[test]
fn commands_together_are_one_step() {
    use fio_editor::{Command, Outcome};
    let mut ed = base();
    let before = level(&ed);
    let lamp = ed.world.things.handle(0);
    let wall = ed.world.brushes.handle(0);
    let out = ed.apply(&Command::Together {
        label: "Set intensity".into(),
        commands: vec![
            Command::SetThingProperty {
                thing: lamp,
                key: "intensity".into(),
                value: Value::Float(2.0),
            },
            Command::SetBrushField {
                brush: wall,
                key: "locked".into(),
                value: Value::Bool(true),
            },
        ],
    });
    assert_eq!(out, Outcome::Changed(Some("Set intensity".into())));
    assert_eq!(ed.history.undo_label(), Some("Set intensity"));
    ed.undo();
    assert_eq!(level(&ed), before, "one undo puts both back");
    // Nothing changed: no step.
    let out = ed.apply(&Command::Together {
        label: "None".into(),
        commands: vec![],
    });
    assert_eq!(out, Outcome::Changed(None));
}

#[test]
fn making_a_start_primary_moves_the_sky_with_it_in_one_step() {
    use fio_editor::{Command, Outcome};
    let mut ed = editor(
        r#"{"brushes": [], "things": [
            {"type": "playerstart", "pos": [0, 0, 0], "properties": {"name": "A", "primary": true, "creation_index": 0,
              "sky_image": "assets/backgrounds/void-panorama-q80.webp", "hd_exposure": 0.5,
              "sky_cycle": {"keyframes": [{"name": "Day"}, {"name": "Night"}]}}},
            {"type": "playerstart", "pos": [64, 0, 0], "properties": {"name": "B", "primary": false, "creation_index": 1, "hd_bloom": 0.2}}]}"#,
    );
    let before = level(&ed);
    let (a, b) = (ed.world.things.handle(0), ed.world.things.handle(1));
    let out = ed.apply(&Command::MakePrimaryStart(b));
    assert_eq!(out, Outcome::Changed(Some("Make Primary Start".into())));
    assert_eq!(ed.primary_start(), Some(b));
    let (pa, pb) = (&ed.world.things.props[0], &ed.world.things.props[1]);
    assert_eq!(pa.get("primary"), Some(&Value::Bool(false)));
    for key in ["sky_image", "hd_exposure", "hd_bloom", "sky_cycle"] {
        assert!(!pa.contains_key(key), "{key} left on the old primary");
        assert!(pb.contains_key(key), "{key} not on the new primary");
    }
    ed.undo();
    assert_eq!(level(&ed), before, "one undo");
    // Already primary: nothing.
    assert_eq!(
        ed.apply(&Command::MakePrimaryStart(a)),
        Outcome::Changed(None)
    );
}

// The console's commands (editor/console_commands.py): connect/disconnect,
// delete and spawn are one undoable step each.

#[test]
fn console_connections_are_one_step_on_a_brush_or_an_entity() {
    use fio_editor::Command;
    let mut ed = base();
    let before = level(&ed);
    let wall = ObjectRef::Brush(ed.world.brushes.handle(0));
    let lamp = ObjectRef::Thing(ed.world.things.handle(0));
    let conn = fio_json::parse(r#"{"output": "OnTrigger", "target": "lamp", "input": "TurnOff", "parameter": "", "delay": 0.0, "fire_once": false}"#).unwrap();
    let out = ed.apply(&Command::SetConnections {
        object: wall,
        label: "Connect".into(),
        io: vec![conn.clone()],
    });
    assert_eq!(out, fio_editor::Outcome::Changed(Some("Connect".into())));
    assert_eq!(
        ed.world.brushes.records[0].get("io_connections"),
        Some(&Value::Array(vec![conn.clone()]))
    );
    ed.apply(&Command::SetConnections {
        object: lamp,
        label: "Connect".into(),
        io: vec![conn.clone()],
    });
    assert_eq!(ed.world.things.io[0], vec![conn]);
    assert!(level(&ed).contains("TurnOff"));
    ed.undo();
    ed.undo();
    assert_eq!(level(&ed), before);
}

#[test]
fn console_remove_and_add_are_one_step_each() {
    use fio_editor::{Command, NewEntity, Outcome};
    let mut ed = base();
    let before = level(&ed);
    let wall = ObjectRef::Brush(ed.world.brushes.handle(0));
    let lamp = ObjectRef::Thing(ed.world.things.handle(0));
    assert_eq!(
        ed.apply(&Command::RemoveObjects {
            label: "Delete".into(),
            objects: vec![wall, lamp]
        }),
        Outcome::Count(2)
    );
    assert_eq!((ed.world.brushes.len(), ed.world.things.len()), (0, 0));
    ed.undo();
    assert_eq!(level(&ed), before);
    let mut props = fio_json::Map::new();
    props.insert("name", Value::Str("Light_1".into()));
    let light = NewEntity {
        class: "Light".into(),
        pos: fio_json::parse("[0, 100, 0]").unwrap(),
        ctor: None,
        props,
    };
    let Outcome::Made(made) = ed.apply(&Command::AddEntities {
        label: "Spawn".into(),
        entities: vec![light.clone(), light],
        select: true,
    }) else {
        panic!("spawn failed")
    };
    assert_eq!(made.len(), 2);
    assert_eq!(ed.selection, made);
    assert_eq!(ed.world.things.len(), 3);
    assert_eq!(
        ed.world.things.props[1].get("name"),
        Some(&Value::Str("Light_1".into()))
    );
    assert!(
        level(&ed).contains(r#""pos":[0,100,0]"#),
        "Python's int position is kept: {}",
        level(&ed)
    );
    assert_ne!(
        ed.world.things.ids[1], ed.world.things.ids[2],
        "each gets its own UUID"
    );
    ed.undo();
    assert_eq!(level(&ed), before);
}

/// `movable_with_mates`: a drag or a nudge carries the brushes and entities
/// grouped with what is moved (`brush_group`), not the locked ones, in one
/// undo step.
#[test]
fn a_move_carries_the_group_mates() {
    let mut ed = editor(
        r#"{"brushes": [
            {"id": "a", "pos": [0.0, 0.0, 0.0], "size": [64.0, 64.0, 64.0], "brush_group": "Lift"},
            {"id": "b", "pos": [100.0, 0.0, 0.0], "size": [64.0, 64.0, 64.0], "brush_group": " Lift "},
            {"id": "c", "pos": [200.0, 0.0, 0.0], "size": [64.0, 64.0, 64.0], "brush_group": "Lift", "lock": true},
            {"id": "d", "pos": [300.0, 0.0, 0.0], "size": [64.0, 64.0, 64.0]}],
            "things": [{"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "brush_group": "Lift"}}]}"#,
    );
    let a = ObjectRef::Brush(ed.world.brushes.handle(0));
    let lamp = ObjectRef::Thing(ed.world.things.handle(0));
    assert_eq!(ed.with_mates(&[a]).len(), 4, "a, b, c and the lamp");
    ed.set_selection([a]);
    let before = level(&ed);
    ed.drag_begin(ViewKind::Top, a, [0.0, 0.0]);
    ed.drag_to([64.0, 0.0]);
    ed.drag_end();
    let x = |ed: &Editor, r: usize| {
        ed.world.brushes.records[r]
            .get("pos")
            .unwrap()
            .as_array()
            .unwrap()[0]
            .as_f64()
            .unwrap()
    };
    assert_eq!(
        [x(&ed, 0), x(&ed, 1), x(&ed, 2), x(&ed, 3)],
        [64.0, 164.0, 200.0, 300.0]
    );
    assert_eq!(ed.pos_value(lamp).unwrap()[0].as_f64(), Some(64.0));
    assert_eq!(ed.history.undo_len(), 1);
    ed.undo();
    assert_eq!(level(&ed), before);
    // A nudge carries them too.
    ed.set_selection([lamp]);
    assert!(ed.nudge(ViewKind::Top, Arrow::Right, false));
    assert!(x(&ed, 0) > 0.0 && x(&ed, 1) > 100.0 && x(&ed, 2) == 200.0 && x(&ed, 3) == 300.0);
}

/// A box brush made a section and plain again, each one undo step; a floor's
/// size of box does not take the clicks meant for what is in it.
#[test]
fn a_section_is_made_unmade_and_undone() {
    use fio_editor::Command;
    let mut ed = base();
    let wall = ed.world.brushes.handle(0);
    let h = ed
        .draw_box(ViewKind::Top, [-256.0, -256.0], [256.0, 256.0])
        .unwrap();
    let plain = level(&ed);
    ed.apply(&Command::ToggleSections(vec![h]));
    let made = level(&ed);
    let rec = ed.world.brushes.record(h).unwrap();
    assert!(fio_geometry::kinds::is_section(rec));
    assert_eq!(rec.get("name").and_then(Value::as_str), Some("Section 1"));
    assert_eq!(ed.world.brushes.sections(), 1);
    assert!(ed.undo());
    assert_eq!(
        (level(&ed), ed.world.brushes.sections()),
        (plain.clone(), 0)
    );
    assert!(ed.redo());
    assert_eq!((level(&ed), ed.world.brushes.sections()), (made, 1));

    let (o, d) = (
        fio_math::DVec3::new(0.0, 1000.0, 0.0),
        fio_math::DVec3::new(0.0, -1.0, 0.0),
    );
    // (Beside the lamp, which stands over the wall.)
    let o = o + fio_math::DVec3::new(30.0, 0.0, 30.0);
    assert_eq!(ed.along(o, d).map(|x| x.0), Some(ObjectRef::Brush(wall)));
    let beside = o + fio_math::DVec3::new(100.0, 0.0, 0.0);
    assert_eq!(ed.along(beside, d).map(|x| x.0), Some(ObjectRef::Brush(h)));

    ed.apply(&Command::ToggleSections(vec![h]));
    let rec = ed.world.brushes.record(h).unwrap();
    assert!(!fio_geometry::kinds::is_section(rec));
    assert_eq!(ed.world.brushes.sections(), 0);
    assert!(ed.undo());
    assert_eq!(ed.world.brushes.sections(), 1);
}

/// A LogicCamera put down by hand is a view in all three moments; one made
/// for a cutscene, or by code, in none.
#[test]
fn a_camera_placed_by_hand_is_a_view_and_one_made_is_not() {
    let mut ed = base();
    let before = level(&ed);
    let h = ed
        .place_entity("LogicCamera", ViewKind::Top, [64.0, 0.0])
        .unwrap();
    let ticks = ["view_at_start", "view_for_spectators", "view_at_end"];
    let own = &ed.world.things.props[ed.world.things.row(h).unwrap()];
    for tick in ticks {
        assert_eq!(own.get(tick), Some(&Value::Bool(true)), "{tick}");
    }
    assert!(ed.undo());
    assert_eq!(level(&ed), before);
    let at = fio_json::parse("[0, 0, 0]").unwrap();
    let made = Value::Object(ed.new_thing_record("LogicCamera", &at).unwrap());
    let text = fio_json::dumps_compact(&made);
    assert!(ticks.iter().all(|t| !text.contains(t)), "{text}");
}

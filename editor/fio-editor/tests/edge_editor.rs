//! Edge cases that break the editor: gestures interrupted by another
//! command, the undo limit, maps too large to open again, Subtract.

use fio_editor::{default_registry, Command, Editor, Mods, Outcome, Tool, ViewKind};
use fio_entities::EntityContext;
use fio_json::Value;
use fio_world::{Handle, ObjectRef};
use std::path::PathBuf;

const MAP: &str = r#"{
  "brushes": [
    {"id": "b-wall", "name": "wall", "pos": [0.0, 0.0, 0.0], "size": [256.0, 256.0, 256.0]},
    {"id": "b-cut", "name": "cutter", "pos": [128.0, 0.0, 0.0], "size": [64.0, 64.0, 64.0]}
  ],
  "things": [
    {"type": "logic_relay", "pos": [0, 300, 0], "properties": {"name": "relay", "id": "t-relay"},
     "io_connections": [{"output": "OnTrigger", "target": "wall", "input": "Kill", "parameter": "", "delay": 0.0, "fire_once": false, "target_id": "b-wall"}]},
    {"type": "light", "pos": [0, 300, 200], "properties": {"name": "lamp", "id": "t-lamp"}}
  ]
}"#;

fn editor(doc: &Value) -> Result<Editor, String> {
    let now = || "2026-01-01T00:00:00".into();
    Editor::load_doc(
        doc,
        default_registry(None),
        EntityContext::deterministic(),
        now,
    )
    .map_err(|e| e.to_string())
}

fn base() -> Editor {
    editor(&fio_json::parse(MAP).unwrap()).unwrap()
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("fio-edge-{name}-{}.json", std::process::id()))
}

fn brush(ed: &Editor, name: &str) -> Handle {
    let named = |r: usize| {
        ed.world.brushes.records[r]
            .get("name")
            .and_then(Value::as_str)
            == Some(name)
    };
    ed.world
        .brushes
        .handle((0..ed.world.brushes.len()).find(|r| named(*r)).expect(name))
}

fn pick(ed: &mut Editor, name: &str) {
    let h = brush(ed, name);
    ed.apply(&Command::Select(vec![ObjectRef::Brush(h)]));
}

fn press(at: [f64; 2]) -> Command {
    Command::Press2d {
        view: ViewKind::Top,
        tool: Tool::Select,
        at,
        mods: Mods::default(),
        zoom: 1.0,
    }
}

const SAVED: &str = "it saved";

fn save(ed: &mut Editor, name: &str) -> PathBuf {
    let path = temp(name);
    let Outcome::Saved(r) = ed.apply(&Command::SaveAs(path.clone())) else {
        panic!("a save")
    };
    r.expect(SAVED);
    path
}

/// The cutter selected and dragged part way.
fn mid_drag(ed: &mut Editor) {
    pick(ed, "cutter");
    ed.apply(&press([128.0, 0.0]));
    ed.apply(&Command::Move2d { at: [192.0, 0.0] });
}

/// The cutter selected and turned part way.
fn mid_turn(ed: &mut Editor) {
    pick(ed, "cutter");
    ed.apply(&Command::SetRotateMode(true));
    ed.apply(&press([328.0, 0.0]));
    ed.apply(&Command::Move2d { at: [328.0, 150.0] });
}

#[test]
fn saving_during_a_drag_does_not_crash() {
    let mut ed = base();
    mid_drag(&mut ed);
    save(&mut ed, "drag");
    ed.apply(&Command::Move2d { at: [256.0, 0.0] });
    ed.apply(&Command::Release2d {
        mods: Mods::default(),
        zoom: 1.0,
    });
}

#[test]
fn saving_during_a_turn_does_not_crash() {
    let mut ed = base();
    mid_turn(&mut ed);
    save(&mut ed, "turn");
    ed.apply(&Command::Move2d { at: [128.0, 300.0] });
}

#[test]
fn undo_during_a_turn_does_not_crash() {
    let mut ed = base();
    mid_turn(&mut ed);
    ed.apply(&Command::Undo);
    ed.apply(&Command::Move2d { at: [128.0, 300.0] });
}

#[test]
fn undoing_every_kept_step_does_not_make_a_changed_map_look_saved() {
    let mut ed = base();
    let opened = fio_json::dumps_compact(&ed.level_data());
    let h = brush(&ed, "cutter");
    for i in 0..60 {
        let pos = Value::vec3([200.0 + f64::from(i), 0.0, 0.0]);
        ed.apply(&Command::SetBrushField {
            brush: h,
            key: "pos".into(),
            value: pos,
        });
    }
    while let Outcome::Stepped(Some(_)) = ed.apply(&Command::Undo) {}
    assert_ne!(
        fio_json::dumps_compact(&ed.level_data()),
        opened,
        "the oldest edits are still there"
    );
    assert!(ed.is_modified(), "so there is something to save");
}

/// `size` in place, the edit's outcome, and what its map says when saved.
fn sized(size: [f64; 3]) -> (Editor, Outcome) {
    let mut ed = base();
    let h = brush(&ed, "wall");
    let edit = Command::SetBrushField {
        brush: h,
        key: "size".into(),
        value: Value::vec3(size),
    };
    let done = ed.apply(&edit);
    (ed, done)
}

#[test]
fn a_brush_its_map_could_not_be_opened_with_is_not_made() {
    for size in [[1.0e6, 16.0, 1.0e6], [2.0e7, 16.0, 16.0]] {
        let (mut ed, done) = sized(size);
        assert!(matches!(done, Outcome::Toast(Err(_))), "{done:?}");
        assert!(!ed.is_modified());
        let path = save(&mut ed, "wide");
        let doc = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        editor(&doc).unwrap();
    }
    let (ed, done) = sized([200_000.0, 16.0, 200_000.0]);
    assert_eq!(
        (done, ed.is_modified()),
        (Outcome::Changed(Some(String::new())), true),
        "a large one is"
    );
    let mut ed = base();
    let n = ed.world.brushes.len();
    assert!(ed
        .draw_box(ViewKind::Top, [0.0, 0.0], [1.0e6, 1.0e6])
        .is_none());
    assert_eq!(ed.world.brushes.len(), n);
    assert!(ed.take_refusal().is_some());
}

#[test]
fn a_save_that_could_not_be_opened_names_the_brush_and_leaves_the_file() {
    let mut ed = base();
    let path = save(&mut ed, "names");
    let good = std::fs::read(&path).unwrap();
    let h = brush(&ed, "wall");
    ed.apply(&Command::SetBrushField {
        brush: h,
        key: "speed".into(),
        value: Value::Str("fast".into()),
    });
    let Outcome::Saved(Err(why)) = ed.apply(&Command::Save) else {
        panic!("it was saved")
    };
    assert!(why.contains("'wall'") && why.contains("speed"), "{why}");
    assert_eq!(std::fs::read(&path).unwrap(), good);
    let _ = std::fs::remove_file(&path);
    assert!(ed.is_modified());
}

#[test]
fn subtract_leaves_a_locked_brush_alone() {
    let mut ed = base();
    let wall = brush(&ed, "wall");
    ed.apply(&Command::SetBrushField {
        brush: wall,
        key: "lock".into(),
        value: Value::Bool(true),
    });
    let cutter = brush(&ed, "cutter");
    ed.apply(&Command::Subtract(cutter));
    assert!(
        ed.world.lookup_id("b-wall").is_some(),
        "Clip, Hollow and Delete leave it"
    );
}

#[test]
fn subtract_does_not_unhide_what_it_cuts() {
    let mut ed = base();
    pick(&mut ed, "wall");
    ed.apply(&Command::Hide);
    let cutter = brush(&ed, "cutter");
    ed.apply(&Command::Subtract(cutter));
    for r in &ed.world.brushes.records {
        let name = r.get("name").and_then(Value::as_str).unwrap();
        assert!(
            !name.starts_with("wall") || r.get("hidden").is_some_and(Value::truthy),
            "{name} is shown"
        );
    }
}

#[test]
fn a_wire_to_a_brush_that_is_cut_still_has_a_target() {
    let mut ed = base();
    let cutter = brush(&ed, "cutter");
    ed.apply(&Command::Subtract(cutter));
    let relay = ObjectRef::Thing(ed.world.things.handle(0));
    let wire = &ed.connections_of(relay)[0];
    let id = wire.get("target_id").and_then(Value::as_str).unwrap();
    assert!(
        ed.world.lookup_id(id).is_some(),
        "nothing has the UUID {id} now"
    );
}

#[test]
fn a_clip_brush_is_no_cutter_as_its_map_would_lose_that() {
    let mut ed = base();
    let h = brush(&ed, "cutter");
    let tags = ["south", "north", "west", "east", "down", "top"];
    let mut textures = fio_json::Map::new();
    for t in tags {
        textures.insert(t, Value::Str("tools/clip.jpg".into()));
    }
    ed.set_brush_field(h, "textures", Value::Object(textures));
    let before = ed.level_data();
    assert!(ed.subtract_refusal(h).is_some());
    assert_eq!(ed.apply(&Command::Subtract(h)), Outcome::Changed(None));
    assert_eq!(ed.level_data(), before);
}

/// The app's owner thread catches the crash ("An edit failed") and goes on
/// with the editor as it was left.
#[test]
fn what_a_drag_moves_after_a_save_is_an_unsaved_change_that_can_be_undone() {
    let mut ed = base();
    mid_drag(&mut ed);
    save(&mut ed, "after");
    let saved = fio_json::dumps_compact(&ed.level_data());
    for c in [
        Command::Move2d { at: [512.0, 0.0] },
        Command::Release2d {
            mods: Mods::default(),
            zoom: 1.0,
        },
    ] {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ed.apply(&c)));
    }
    let moved = fio_json::dumps_compact(&ed.level_data()) != saved;
    assert!(!moved || ed.is_modified(), "it moved, but counts as saved");
    ed.apply(&Command::Undo);
    let undone = fio_json::dumps_compact(&ed.level_data());
    assert!(
        !moved || undone == saved,
        "one undo takes back what was moved after the save"
    );
}

#[test]
fn a_cut_brush_keeps_its_wires_and_its_groups() {
    for hollow in [false, true] {
        let mut ed = base();
        let (wall, cutter) = (brush(&ed, "wall"), brush(&ed, "cutter"));
        let wire = fio_json::parse(r#"[{"output": "OnBreak", "target": "lamp", "input": "Toggle", "parameter": "", "delay": 0.0, "fire_once": false, "target_id": "t-lamp"}]"#).unwrap();
        ed.set_brush_field(wall, "io_connections", wire);
        ed.set_brush_field(wall, "brush_group", Value::Str("house".into()));
        let groups = r#"[{"id": "v", "name": "V", "visible": true, "ids": ["b-wall", "t-lamp"]}]"#;
        ed.set_level_value("visgroups", Some(fio_json::parse(groups).unwrap()));
        let before = fio_json::dumps_compact(&ed.level_data());
        ed.apply(&match hollow {
            false => Command::Subtract(cutter),
            true => Command::Hollow {
                brush: wall,
                thickness: 8.0,
                room: false,
            },
        });
        let Some(ObjectRef::Brush(first)) = ed.world.lookup_id("b-wall") else {
            panic!("its UUID is there")
        };
        let rec = ed.world.brushes.record(first).unwrap();
        assert_eq!(rec.get("name").and_then(Value::as_str), Some("wall"));
        assert_eq!(ed.connections_of(ObjectRef::Brush(first)).len(), 1);
        let level = ed.level_data();
        let ids = level.get("visgroups").unwrap().as_array().unwrap()[0]
            .get("ids")
            .unwrap()
            .as_array()
            .unwrap();
        let pieces = ed.world.brushes.records.iter().filter(|r| {
            r.get("name")
                .and_then(Value::as_str)
                .unwrap()
                .starts_with("wall")
        });
        let mut n = 0;
        for r in pieces {
            n += 1;
            assert_eq!(r.get("brush_group").and_then(Value::as_str), Some("house"));
            assert!(ids.contains(r.get("id").unwrap()));
        }
        assert!(n > 1);
        ed.apply(&Command::Undo);
        assert_eq!(fio_json::dumps_compact(&ed.level_data()), before);
    }
}

#[test]
fn the_largest_room_has_a_bounded_number_of_lights() {
    let (mut ed, _) = sized([200_000.0, 512.0, 200_000.0]);
    let h = brush(&ed, "wall");
    assert_eq!(ed.make_room(h, 16.0).unwrap(), 32 * 32);
}

#[test]
fn an_entity_without_a_type_survives_a_save() {
    let doc = fio_json::parse(&MAP.replace(
        r#""things": ["#,
        r#""things": [{"pos": [1, 2, 3], "properties": {"name": "w", "id": "w1"}},"#,
    ))
    .unwrap();
    let ed = editor(&doc).unwrap();
    assert_eq!(ed.world.things.len(), 2, "it is no part of the scene");
    let saved = ed.level_data();
    let things = saved.get("things").and_then(Value::as_array).unwrap();
    assert_eq!(
        things.last(),
        doc.get("things").and_then(|t| t.as_array()?.first())
    );
    assert_eq!(editor(&saved).unwrap().level_data(), saved);
}

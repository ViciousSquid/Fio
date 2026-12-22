//! Edge cases that break the editor: gestures interrupted by another
//! command, the undo limit, maps too large to open again, Subtract. Each
//! fails (or crashes) until its fault is mended, so all are ignored.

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
#[ignore = "edge case: Ctrl+S while an object is dragged, then the drag goes on: crash"]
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
#[ignore = "edge case: Ctrl+S while an object is turned, then the drag goes on: crash"]
fn saving_during_a_turn_does_not_crash() {
    let mut ed = base();
    mid_turn(&mut ed);
    save(&mut ed, "turn");
    ed.apply(&Command::Move2d { at: [128.0, 300.0] });
}

#[test]
#[ignore = "edge case: Ctrl+Z while an object is turned, then the drag goes on: crash"]
fn undo_during_a_turn_does_not_crash() {
    let mut ed = base();
    mid_turn(&mut ed);
    ed.apply(&Command::Undo);
    ed.apply(&Command::Move2d { at: [128.0, 300.0] });
}

#[test]
#[ignore = "edge case: a map undone past the 49 steps kept counts as saved: closing loses the older edits"]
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

#[test]
#[ignore = "edge case: a very wide brush is saved, and the map is then refused when opened"]
fn a_map_that_was_saved_opens_again() {
    let mut ed = base();
    let side = Value::vec3([1_000_000.0, 16.0, 1_000_000.0]);
    let h = brush(&ed, "wall");
    ed.apply(&Command::SetBrushField {
        brush: h,
        key: "size".into(),
        value: side,
    });
    let path = save(&mut ed, "wide");
    let doc = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    if let Err(e) = editor(&doc) {
        panic!("{e}");
    }
}

#[test]
#[ignore = "edge case: Subtract cuts a locked brush"]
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
#[ignore = "edge case: Subtract cuts a hidden brush, and its pieces are shown"]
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
#[ignore = "edge case: Subtract gives every piece a new UUID and name: a wire to the brush is dead"]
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
#[ignore = "edge case: Subtract with a gravity volume as the cutter: the map loses it on the next load"]
fn a_cutter_with_another_role_stays_as_it_was_after_a_reload() {
    let mut ed = base();
    let h = brush(&ed, "cutter");
    ed.apply(&Command::SetBrushField {
        brush: h,
        key: "is_gravity_volume".into(),
        value: Value::Bool(true),
    });
    ed.apply(&Command::Subtract(h));
    let saved = ed.level_data();
    let again = editor(&saved).unwrap().level_data();
    assert_eq!(
        fio_json::dumps_compact(&again),
        fio_json::dumps_compact(&saved)
    );
}

/// The app's owner thread catches the crash ("An edit failed") and goes on
/// with the editor as it was left.
#[test]
#[ignore = "edge case: a drag that goes on after Ctrl+S moves the object with no undo step, and the map counts as saved"]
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

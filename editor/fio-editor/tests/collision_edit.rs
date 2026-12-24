//! A model's collision edited as brushes (`editor/collision_edit.py`):
//! Edit puts the pieces into the scene as clip brushes, Save writes the
//! model's collision file and takes them out, Discard takes them out; each
//! is one undo step.

use fio_editor::collision_edit::{edited_props, owner_of, Note};
use fio_editor::{default_registry, Command, Editor, Outcome};
use fio_entities::EntityContext;
use fio_json::Value;
use fio_physics::collision_file::PIECE_KEY;
use fio_world::{Handle, ObjectRef};

fn editor(doc: &str) -> Editor {
    let doc = fio_json::parse(doc).unwrap();
    Editor::load_doc(&doc, default_registry(None), EntityContext::deterministic(), || "2026-01-01T00:00:00".into()).unwrap()
}

const MAP: &str = r#"{"brushes": [{"id": "wall", "name": "wall", "pos": [0.0, -40.0, 0.0], "size": [256.0, 16.0, 256.0]}],
    "things": [
      {"type": "prop", "pos": [10, 0, -20], "properties": {"name": "drum", "id": "prop-1", "model_path": "Oil_Drum.obj",
        "collision_shape": "aabb", "no_collision": true, "rotation": [0, 90, 0], "scale": 2.0}},
      {"type": "prop", "pos": [0, 0, 0], "properties": {"name": "sprite", "render_mode": "billboard"}}]}"#;

fn level(ed: &Editor) -> String {
    fio_json::dumps_compact(&ed.level_data())
}

fn thing(ed: &Editor, row: usize) -> Handle {
    ed.world.things.handle(row)
}

/// A box (model space) and a wedge.
fn pieces() -> Vec<Vec<[f64; 3]>> {
    let cube: Vec<[f64; 3]> = (0..8)
        .map(|b| [if b & 4 != 0 { 8.0 } else { -8.0 }, if b & 2 != 0 { 20.0 } else { 0.0 }, if b & 1 != 0 { 8.0 } else { -8.0 }])
        .collect();
    let wedge = vec![[0.0, 20.0, 0.0], [4.0, 20.0, 0.0], [0.0, 24.0, 0.0], [0.0, 20.0, 4.0], [4.0, 24.0, 0.0], [4.0, 20.0, 4.0]];
    vec![cube, wedge]
}

#[test]
fn edit_puts_pieces_in_as_one_step_and_undo_takes_them_out() {
    let mut ed = editor(MAP);
    let before = level(&ed);
    let drum = thing(&ed, 0);
    let out = ed.apply(&Command::CollisionEdit { thing: drum, pieces: pieces() });
    assert_eq!(
        out,
        Outcome::Collision(Note::Info(
            "Editing collision: 2 piece(s). Edit them like any brush; Save or Discard on the model's Collision tab.".into()
        ))
    );
    assert_eq!(ed.world.brushes.len(), 3);
    let made = ed.collision_pieces(drum);
    assert_eq!(made.len(), 2);
    assert_eq!(ed.selection, made.iter().map(|&h| ObjectRef::Brush(h)).collect::<Vec<_>>());
    for (i, &h) in made.iter().enumerate() {
        let b = ed.world.brushes.record(h).unwrap();
        assert_eq!(b.get(PIECE_KEY), Some(&Value::Str("prop-1".into())));
        assert_eq!(b.get("name").and_then(Value::as_str), Some(format!("drum collision {}", i + 1)).as_deref());
        assert!(b.get("id").is_some_and(Value::truthy));
        let tex = b.get("textures").and_then(Value::as_object).unwrap();
        assert!(tex.iter().all(|(_, t)| t.as_str() == Some(fio_geometry::tool_textures::CLIP)));
        assert_eq!(owner_of(&ed.world, b), Some(drum));
    }
    // The box: turned 90 about y and scaled 2, at the Prop.
    let b = ed.world.brushes.record(made[0]).unwrap();
    assert_eq!(fio_json::dumps_compact(b.get("size").unwrap()), "[32.0,40.0,32.0]");
    let pos = b.get("pos").and_then(Value::as_vec3).unwrap();
    assert!((pos[0] - 10.0).abs() < 1e-9 && (pos[1] - 20.0).abs() < 1e-9 && (pos[2] + 20.0).abs() < 1e-9, "{pos:?}");
    // The wedge is no box: its brush is its hull.
    assert!(ed.world.brushes.record(made[1]).unwrap().contains_key("geometry"));
    // The Prop now collides as its pieces: Simplified, solid.
    let p = &ed.world.things.props[0];
    assert_eq!(p.get("collision_shape").and_then(Value::as_str), Some("simple"));
    assert_eq!(p.get("no_collision"), Some(&Value::Bool(false)));
    assert_eq!(edited_props(&ed.world).into_iter().collect::<Vec<_>>(), vec!["prop-1".to_string()]);

    // Edit again: selects the pieces, no step.
    let steps = ed.history.undo_len();
    ed.set_selection([ObjectRef::Thing(drum)]);
    assert_eq!(ed.apply(&Command::CollisionEdit { thing: drum, pieces: pieces() }), Outcome::Collision(Note::Quiet));
    assert_eq!(ed.history.undo_len(), steps);
    assert_eq!(ed.selection.len(), 2);

    // One step back: the scene as it was.
    let after = level(&ed);
    assert!(ed.undo());
    assert_eq!(level(&ed), before);
    assert!(ed.collision_pieces(drum).is_empty());
    assert!(ed.redo());
    assert_eq!(level(&ed), after);
    assert_eq!(ed.collision_pieces(drum).len(), 2);
}

#[test]
fn edit_refuses_what_has_nothing_to_edit() {
    let mut ed = editor(MAP);
    let sprite = thing(&ed, 1);
    assert_eq!(
        ed.collision_edit(sprite, &pieces()),
        Note::Error("Only a Prop showing a model has collision to edit".into())
    );
    let drum = thing(&ed, 0);
    assert_eq!(ed.collision_edit(drum, &[]), Note::Error("This model has no shape to make collision from".into()));
    // Points that enclose nothing.
    let flat = vec![vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 1.0]]];
    assert_eq!(ed.collision_edit(drum, &flat), Note::Error("This model's collision could not be made into brushes".into()));
    assert_eq!(ed.history.undo_len(), 0);
    assert_eq!(ed.world.brushes.len(), 1);
    // Nothing to save or discard.
    let root = std::env::temp_dir();
    assert_eq!(
        ed.collision_save(drum, &root, "x.collision.json", "x.obj"),
        Note::Error("No collision is being edited for this model".into())
    );
    assert_eq!(ed.collision_discard(drum), Note::Quiet);
}

#[test]
fn a_prop_without_an_id_gets_one() {
    let mut ed = editor(
        r#"{"brushes": [], "things": [{"type": "prop", "pos": [0, 0, 0], "properties": {"name": "crate", "model_path": "c.obj"}}]}"#,
    );
    let h = thing(&ed, 0);
    let id_before = ed.world.things.props[0].get("id").cloned();
    ed.collision_edit(h, &pieces());
    let id = ed.world.things.props[0].get("id").and_then(Value::as_str).unwrap().to_string();
    assert!(!id.is_empty());
    if let Some(Value::Str(old)) = id_before.filter(Value::truthy) {
        assert_eq!(old.as_ref() as &str, id);
    }
    assert_eq!(ed.collision_pieces(h).len(), 2);
}

#[test]
fn discard_takes_the_pieces_out_as_one_step() {
    let mut ed = editor(MAP);
    let drum = thing(&ed, 0);
    ed.collision_edit(drum, &pieces());
    let editing = level(&ed);
    assert_eq!(ed.apply(&Command::CollisionDiscard { thing: drum }), Outcome::Collision(Note::Info("Collision edit discarded".into())));
    assert_eq!(ed.world.brushes.len(), 1);
    assert_eq!(ed.selection, vec![ObjectRef::Thing(drum)]);
    // The Prop keeps Simplified (as Python's).
    assert_eq!(ed.world.things.props[0].get("collision_shape").and_then(Value::as_str), Some("simple"));
    assert!(ed.undo());
    assert_eq!(level(&ed), editing);
    assert_eq!(ed.collision_pieces(drum).len(), 2);
}

#[test]
fn save_writes_the_file_and_takes_the_pieces_out() {
    let mut ed = editor(MAP);
    let drum = thing(&ed, 0);
    ed.collision_edit(drum, &pieces());
    // Reshape the box: drag it up 8 units (a brush tool, its own step).
    let box_piece = ed.collision_pieces(drum)[0];
    ed.begin("Move");
    ed.edit_brush(box_piece, |b| {
        b.insert("pos", Value::Array(vec![Value::Float(10.0), Value::Float(28.0), Value::Float(-20.0)]));
    });
    ed.commit();
    let saved_pieces = ed.collision_save_pieces(drum).unwrap();
    assert_eq!(saved_pieces.len(), 2);
    // In model space again: the box 4 units (8 / scale 2) higher.
    let ys: Vec<f64> = saved_pieces[0].iter().map(|p| p[1]).collect();
    assert!(ys.iter().all(|y| (y - 4.0).abs() < 1e-9 || (y - 24.0).abs() < 1e-9), "{ys:?}");

    let dir = std::env::temp_dir().join(format!("fio-collision-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let editing = level(&ed);
    let out = ed.apply(&Command::CollisionSave {
        thing: drum,
        root: dir.clone(),
        rel: "assets/models/Oil_Drum.collision.json".into(),
        model_name: "Oil_Drum.obj".into(),
    });
    assert_eq!(
        out,
        Outcome::Collision(Note::Success("Saved collision (2 piece(s)): assets/models/Oil_Drum.collision.json".into()))
    );
    let text = std::fs::read_to_string(dir.join("assets/models/Oil_Drum.collision.json")).unwrap();
    assert_eq!(text, fio_physics::collision_file::pieces_text("Oil_Drum.obj", &saved_pieces));
    assert!(text.starts_with("{\n \"version\": 1,\n \"model\": \"Oil_Drum.obj\",\n \"pieces\": ["));
    assert_eq!(ed.world.brushes.len(), 1);
    assert_eq!(ed.selection, vec![ObjectRef::Thing(drum)]);
    // Undo brings the pieces back (the file stays written, as Python's).
    assert!(ed.undo());
    assert_eq!(level(&ed), editing);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Pieces are added and removed with the ordinary brush commands: a clone
/// of a piece is a piece of the same Prop, a deleted one is gone, a resized
/// one is saved at its new size; Save writes what is left.
#[test]
fn clone_delete_and_resize_add_remove_and_reshape_pieces() {
    let mut ed = editor(MAP);
    let drum = thing(&ed, 0);
    ed.collision_edit(drum, &pieces());
    let [cube, wedge] = ed.collision_pieces(drum)[..] else { panic!() };
    // Clone the box: three pieces, the copy also the drum's.
    ed.apply(&Command::Select(vec![ObjectRef::Brush(cube)]));
    ed.apply(&Command::Clone { view: None });
    let now = ed.collision_pieces(drum);
    assert_eq!(now.len(), 3);
    let copy = *now.iter().find(|h| **h != cube && **h != wedge).unwrap();
    assert_eq!(owner_of(&ed.world, ed.world.brushes.record(copy).unwrap()), Some(drum));
    // Delete the wedge: two left.
    ed.apply(&Command::Select(vec![ObjectRef::Brush(wedge)]));
    ed.apply(&Command::Delete);
    assert_eq!(ed.collision_pieces(drum), vec![cube, copy]);
    // Resize the copy (the property panel's Size): 16 deep in the world,
    // 8 in the model (scale 2), along whichever model axis the turn put there.
    ed.apply(&Command::SetBrushField {
        brush: copy,
        key: "size".into(),
        value: Value::Array(vec![Value::Float(32.0), Value::Float(40.0), Value::Float(16.0)]),
    });
    let saved = ed.collision_save_pieces(drum).unwrap();
    assert_eq!(saved.len(), 2);
    let extent = |p: &[[f64; 3]], k: usize| {
        let (lo, hi) = p.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v[k]), hi.max(v[k])));
        hi - lo
    };
    assert!((extent(&saved[0], 0) - 16.0).abs() < 1e-9 && (extent(&saved[0], 2) - 16.0).abs() < 1e-9);
    let mut flat = [extent(&saved[1], 0), extent(&saved[1], 2)];
    flat.sort_by(f64::total_cmp);
    assert!((flat[0] - 8.0).abs() < 1e-9 && (flat[1] - 16.0).abs() < 1e-9, "{:?}", saved[1]);
    assert!((extent(&saved[1], 1) - 20.0).abs() < 1e-9);
    // Undo walks back each brush edit, then the Edit itself.
    assert!(ed.undo() && ed.undo() && ed.undo());
    assert_eq!(ed.collision_pieces(drum).len(), 2);
    assert!(ed.undo());
    assert!(ed.collision_pieces(drum).is_empty());
}

/// Against Python (`diff/python/emit_collision_edit_fixtures.py`): the real
/// `collision_edit.start` and `save` on the same Prop and pieces make the
/// same brushes (ids aside), the same Prop properties and toasts, and after
/// the same reshape write the same collision file, byte for byte.
#[test]
fn edit_and_save_match_python() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/diff/fixtures/collision_edit/cases.json");
    let cases = fio_json::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    let cases = cases.as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let case = case.as_object().unwrap();
        let name = case.get("name").and_then(Value::as_str).unwrap();
        let level = fio_json::dumps_compact(case.get("level").unwrap());
        let mut ed = editor(&level);
        let thing = ed.world.things.handle(0);
        let pieces: Vec<Vec<[f64; 3]>> = case
            .get("pieces")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|p| p.as_array().unwrap().iter().map(|q| q.as_vec3().unwrap()).collect())
            .collect();
        let toasts: Vec<String> = case
            .get("toasts")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|t| t.as_array().unwrap()[1].as_str().unwrap().to_string())
            .collect();
        let note = ed.collision_edit(thing, &pieces);
        assert_eq!(note, Note::Info(toasts[0].clone()), "{name}");
        let made = ed.collision_pieces(thing);
        let want = case.get("brushes").and_then(Value::as_array).unwrap();
        assert_eq!(made.len(), want.len(), "{name}");
        let strip = |h: Handle, ed: &Editor| {
            let mut b = ed.world.brushes.record(h).unwrap().clone();
            b.remove("id");
            fio_json::dumps_compact(&Value::Object(b))
        };
        for (h, w) in made.iter().zip(want) {
            // Exact but for the hull's planes (`rebuild_brush_from_points`,
            // fio-geometry): their normals and offsets agree to 1e-9.
            let got = fio_json::parse(&strip(*h, &ed)).unwrap();
            assert_close(&got, w, &format!("{name}: piece brush"));
        }
        // The Prop after Edit: every key Python's has, as Python's (the
        // Rust Prop also holds its class's defaults, filled at load).
        for (k, v) in case.get("props_after").and_then(Value::as_object).unwrap().iter() {
            assert_eq!(ed.world.things.props[0].get(k), Some(v), "{name}: the Prop's {k} after Edit");
        }
        // The reshape, as one step of its own.
        let reshape = case.get("reshape").and_then(Value::as_object).unwrap();
        let index = reshape.get("index").and_then(Value::as_i64).unwrap() as usize;
        let size = reshape.get("size").unwrap().clone();
        assert!(ed.apply(&Command::SetBrushField { brush: made[index], key: "size".into(), value: size }) != Outcome::Done);
        assert_close(&fio_json::parse(&strip(made[index], &ed)).unwrap(), reshape.get("brush").unwrap(), &format!("{name}: reshaped"));
        // Save into a scratch root, at Python's relative path.
        let model_path = ed.world.things.props[0].get("model_path").and_then(Value::as_str).unwrap().to_string();
        let (rel, model_name) = fio_editor::collision_edit::collision_file_of(&model_path);
        assert_eq!(rel, case.get("path").and_then(Value::as_str).unwrap(), "{name}: file");
        let root = std::env::temp_dir().join(format!("fio-collision-fixture-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let note = ed.collision_save(thing, &root, &rel, &model_name);
        assert_eq!(note, Note::Success(toasts[1].clone()), "{name}");
        let text = std::fs::read_to_string(root.join(&rel)).unwrap();
        let want = case.get("text").and_then(Value::as_str).unwrap();
        if name == "drum_turned" {
            assert_eq!(text, want, "{name}: collision file, byte for byte");
        } else {
            // A tilted Prop's hull planes agree with Python's to 1e-9
            // (fio-geometry's `rebuild_brush_from_points`), so a corner
            // Python takes back to -1e-15 may come back +1e-15 here: the
            // file differs at most in the sign of a rounded zero.
            let unsigned = |t: &str| t.replace("-0.0,", "0.0,").replace("-0.0\n", "0.0\n");
            assert_eq!(unsigned(&text), unsigned(want), "{name}: collision file, up to signed zeros");
        }
        assert!(ed.collision_pieces(thing).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Equal JSON, numbers within 1e-9 (exact keys, order, strings and shapes).
fn assert_close(a: &Value, b: &Value, what: &str) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let kx: Vec<&str> = x.iter().map(|(k, _)| k.as_ref()).collect();
            let ky: Vec<&str> = y.iter().map(|(k, _)| k.as_ref()).collect();
            assert_eq!(kx, ky, "{what}: keys");
            for ((k, v), (_, w)) in x.iter().zip(y.iter()) {
                assert_close(v, w, &format!("{what}.{k}"));
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            assert_eq!(x.len(), y.len(), "{what}: length");
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                assert_close(v, w, &format!("{what}[{i}]"));
            }
        }
        (Value::Float(_) | Value::Int(_), Value::Float(_) | Value::Int(_)) => {
            let f = |v: &Value| match v {
                Value::Float(f) => *f,
                Value::Int(i) => *i as f64,
                _ => unreachable!(),
            };
            assert!((f(a) - f(b)).abs() <= 1e-9, "{what}: {a:?} vs {b:?}");
            assert_eq!(matches!(a, Value::Int(_)), matches!(b, Value::Int(_)), "{what}: int or float");
        }
        _ => assert_eq!(a, b, "{what}"),
    }
}

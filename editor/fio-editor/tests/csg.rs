//! Subtract, Hollow and Room against the Python editor
//! (`diff/python/emit_csg_fixtures.py` -> `tests/diff/fixtures/csg`).

use fio_editor::{default_registry, Editor};
use fio_json::{Map, Value};
use fio_world::ObjectRef;

fn editor(brushes: &Value) -> Editor {
    let mut ed = Editor::new_map(default_registry(None), fio_entities::EntityContext::deterministic()).unwrap();
    let old: Vec<ObjectRef> = (0..ed.world.brushes.len()).map(|r| ObjectRef::Brush(ed.world.brushes.handle(r))).collect();
    ed.remove_objects("clear", &old);
    for b in brushes.as_array().unwrap() {
        ed.add_brush(b.as_object().unwrap().clone());
    }
    ed
}

fn records(ed: &Editor) -> Vec<Map> {
    ed.world.brushes.records.iter().map(|r| r.iter().filter(|(k, _)| *k != "id" && !k.starts_with('_')).map(|(k, v)| (k.clone(), v.clone())).collect()).collect()
}

#[test]
fn boxes_are_cut_as_in_python() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/diff/fixtures/csg/cases.json");
    let fx = fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap();
    for (name, case) in fx.as_object().unwrap().iter() {
        let mut ed = editor(case.get("before").unwrap());
        let things = ed.world.things.len();
        let before = records(&ed);
        let h = ed.world.brushes.handle(0);
        ed.set_selection([ObjectRef::Brush(h)]);
        let thickness = case.get("thickness").unwrap().as_f64().unwrap();
        match case.get("what").unwrap().as_str().unwrap() {
            "perform_subtraction" => {
                ed.subtract(h).unwrap();
            }
            "hollow_selected_brush" => {
                ed.hollow(h, thickness).unwrap();
            }
            _ => {
                ed.make_room(h, thickness).unwrap();
            }
        }
        let want = case.get("after").unwrap();
        let bs = want.get("brushes").unwrap().as_array().unwrap();
        let got = records(&ed);
        assert_eq!(got.len(), bs.len(), "{name}");
        for (g, w) in got.iter().zip(bs) {
            // The first piece is the brush still, by name as by UUID (Rust
            // only): Python calls it "wall_left".
            let mut g = g.clone();
            let theirs = w.get("name").and_then(Value::as_str).unwrap_or("");
            let ours = g.get("name").and_then(Value::as_str).unwrap_or("");
            if !ours.is_empty() && theirs.strip_prefix(ours).is_some_and(|s| s.starts_with('_')) {
                g.insert("name", Value::Str(theirs.into()));
            }
            assert_eq!(fio_json::dumps_compact(&Value::Object(g)), fio_json::dumps_compact(w), "{name}");
        }
        let lights: Vec<Value> = (things..ed.world.things.len())
            .map(|r| {
                let p = ed.world.things.pos[r];
                Value::vec3([p.x, p.y, p.z])
            })
            .collect();
        assert_eq!(Value::Array(lights), *want.get("lights").unwrap(), "{name}");
        let selected: Vec<Value> = ed
            .selection
            .iter()
            .map(|o| match o {
                ObjectRef::Brush(h) => Value::Int(ed.world.brushes.row(*h).unwrap() as i64),
                ObjectRef::Thing(_) => Value::Null,
            })
            .collect();
        assert_eq!(Value::Array(selected), *want.get("selected").unwrap(), "{name}");
        // One step, and back as it was.
        assert!(ed.undo());
        assert_eq!(records(&ed), before, "{name}");
        assert_eq!(ed.world.things.len(), things, "{name}");
    }
}

#[test]
fn special_brushes_are_not_flattened_and_refusals_say_why() {
    let scene = r#"[{"id":"c","pos":[0,0,0],"size":[64,64,64]},
        {"id":"t","pos":[10,0,0],"size":[64,64,64],"is_trigger":true},
        {"id":"w","pos":[-10,0,0],"size":[64,64,64]},
        {"id":"l","pos":[0,900,0],"size":[64,64,64],"lock":true}]"#;
    let mut ed = editor(&fio_json::parse(scene).unwrap());
    let h = ed.world.brushes.handle(0);
    assert_eq!(ed.subtract_leaves(h), 1);
    let done = ed.subtract(h).unwrap();
    assert_eq!((done.cut, done.left), (1, 1));
    assert!(ed.world.brushes.records.iter().any(|r| r.get("is_trigger").is_some()));
    let locked = (0..ed.world.brushes.len()).find(|&r| ed.world.brushes.records[r].contains_key("lock")).unwrap();
    let locked = ed.world.brushes.handle(locked);
    assert!(ed.hollow(locked, 8.0).unwrap_err().contains("locked"));
    assert!(ed.hollow(ed.world.brushes.handle(1), 32.0).unwrap_err().contains("too small"));
}

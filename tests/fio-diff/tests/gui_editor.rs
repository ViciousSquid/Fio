//! The GUI Editor's edits against Python's window
//! (`diff/python/emit_gui_editor_fixtures.py`): the layout after every step
//! as the same JSON text, the selection and the page looked at; and the
//! helpers' answers.

use fio_json::{dumps_compact, parse, Map, Value};
use fio_sim::gui;
use fio_sim::gui_edit::{self as ed, Design};

fn obj(v: &Value) -> Map {
    match v {
        Value::Str(s) => parse(s).unwrap().as_object().unwrap().clone(),
        v => v.as_object().unwrap().clone(),
    }
}

fn fixture() -> Value {
    let p = fio_diff::workspace_root().join("tests/diff/fixtures/gui_editor.json");
    parse(&std::fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn every_edit_leaves_pythons_layout() {
    let doc = fixture();
    let solver = fio_geometry::brush::GeoCache::default();
    let mut steps = 0;
    for sc in doc.get("scenarios").unwrap().as_array().unwrap() {
        let name = sc.get("name").unwrap().as_str().unwrap();
        let brush = obj(sc.get("brush").unwrap());
        let face = sc.get("face").unwrap().as_str().unwrap();
        let size = |layout: Option<&Map>| {
            let f = gui::brush_face_frame(&brush, face, layout, &solver, None).unwrap();
            (f.width, f.height)
        };
        let mut d = Design::new(ed::blank_layout(Some(size(None)), false));
        for (n, st) in sc
            .get("steps")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let op = st.get("op").unwrap().as_array().unwrap();
            let arg = |i: usize| &op[i];
            let text = |i: usize| arg(i).as_str().unwrap();
            let index = |v: &Value| v.as_i64().map(|i| i as usize);
            match text(0) {
                "open" => {}
                "add" => d.add(text(1)),
                "dup" => drop(d.duplicate()),
                "delete" => drop(d.delete()),
                "order" => drop(d.order(arg(1).as_i64().unwrap())),
                "select" => d.select(index(arg(1))),
                "grid" => d.grid = arg(1).as_i64().unwrap(),
                "snap" => d.snap = arg(1).truthy(),
                "drag" => {
                    let start = gui::element_rect(d.element().unwrap());
                    d.drag(
                        text(1),
                        start,
                        (arg(2).as_f64().unwrap(), arg(3).as_f64().unwrap()),
                    );
                }
                "set" => drop(d.set(text(1), arg(2).clone())),
                "screen" => drop(d.set_screen(text(1), arg(2).clone())),
                "page+" => drop(d.add_page(&ed::page_name(text(1)))),
                "page=" => drop(d.rename_page(&ed::page_name(text(1)))),
                "page-" => drop(d.delete_page()),
                "view" => d.look_at(text(1)),
                "match" => {
                    let (w, h) = size(Some(&d.layout));
                    d.match_face(w, h);
                }
                "new" => d.replace(ed::blank_layout(Some(size(None)), false)),
                other => panic!("{other}"),
            }
            let want = parse(st.get("layout").unwrap().as_str().unwrap()).unwrap();
            let got = Value::Object(d.layout.clone());
            assert_eq!(
                dumps_compact(&got),
                dumps_compact(&want),
                "{name}, step {n}: {op:?}"
            );
            assert_eq!(
                d.selected,
                st.get("selected").and_then(index),
                "{name}, step {n}: {op:?}"
            );
            if let Some(p) = st.get("page") {
                assert_eq!(d.page(), p.as_str().unwrap(), "{name}, step {n}: {op:?}");
            }
            steps += 1;
        }
    }
    assert!(steps > 200, "{steps}");
}

#[test]
fn the_helpers_answer_as_python() {
    let doc = fixture();
    let solver = fio_geometry::brush::GeoCache::default();
    let nums = |v: &[f64]| Value::Array(v.iter().map(|&x| Value::Float(x)).collect());
    let mut seen = std::collections::BTreeMap::<String, usize>::new();
    for c in doc.get("calls").unwrap().as_array().unwrap() {
        let name = c.get("fn").unwrap().as_str().unwrap();
        let a = c.get("args").unwrap().as_array().unwrap();
        let want = c.get("answer").unwrap();
        let f = |i: usize| a[i].as_f64().unwrap();
        let t = |i: usize| a[i].as_str().unwrap();
        *seen.entry(name.into()).or_default() += 1;
        let got = match name {
            "canvas_for" => {
                let [w, h] = ed::canvas_for(f(0), f(1), a[2].as_i64().unwrap());
                Value::Array(vec![Value::Int(w), Value::Int(h)])
            }
            "unique_name" => Value::Str(ed::unique_name(&obj(&a[0]), t(1))),
            "animation_offset" => {
                let (u, v, al) = ed::animation_offset(&obj(&a[0]), f(1));
                // -(x % 1.0) at 0 is -0.0 on both sides.
                nums(&[u, v, al])
            }
            "fitted_box" => match ed::fitted_box(&obj(&a[0]), t(1), &obj(&a[2]), &solver) {
                Some((p, s, _)) => Value::Array(vec![nums(&p), nums(&s)]),
                None => Value::Null,
            },
            "gui_file_text" => Value::Str(ed::gui_file_text(&obj(&a[0])).unwrap()),
            "layout_from_gui_file" => match ed::layout_from_gui_file(t(0).as_bytes()) {
                Ok(m) => Value::Object(m),
                Err(e) => Value::Str(e.split(':').next().unwrap().into()),
            },
            other => panic!("{other}"),
        };
        assert_eq!(dumps_compact(&got), dumps_compact(want), "{name} {a:?}");
    }
    assert_eq!(seen.len(), 6, "{seen:?}");
}
